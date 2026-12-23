//! An HTTP proxy on this computer that passes connections on to the real one.
//!
//! It needs no login, so any program on this computer could use it. That is why it
//! connects only to Spotify's servers.

use crate::{Proxy, ProxyKind};
use base64::Engine;
use hyper_util::client::legacy::connect::proxy::{SocksV5, Tunnel};
use hyper_util::client::legacy::connect::HttpConnector;
use std::error::Error;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tower_service::Service;

/// Time for a program to say where it wants to go.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Time for the proxy to connect to it.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_REQUEST: usize = 8 * 1024;

/// Web API, login, access points and every CDN that librespot takes audio from.
const SPOTIFY: [&str; 4] = ["spotify.com", "spotifycdn.com", "scdn.co", "akamaized.net"];

pub(crate) fn is_spotify(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    SPOTIFY.iter().any(|domain| {
        host.strip_suffix(domain)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

/// Listens until the runtime ends; `allowed` decides by host name.
pub(crate) fn start(proxy: Proxy, allowed: fn(&str) -> bool) -> std::io::Result<String> {
    // Bound here and not in the task: connections wait in line until it runs.
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let listener = TcpListener::from_std(listener)?;
    let proxy = Arc::new(proxy);
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((client, _)) => {
                    tokio::spawn(serve(client, proxy.clone(), allowed));
                }
                Err(e) => {
                    tracing::warn!(error = %e, "proxy relay: connection failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    });
    Ok(format!("http://{address}"))
}

async fn serve(mut client: TcpStream, proxy: Arc<Proxy>, allowed: fn(&str) -> bool) {
    let request = tokio::time::timeout(REQUEST_TIMEOUT, read_request(&mut client)).await;
    let Ok(Ok(request)) = request else {
        return;
    };
    let target = match target(&request) {
        Some(t) if t.host().is_some_and(allowed) => t,
        t => {
            tracing::warn!(target = ?t, "proxy relay: refused");
            let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await;
            return;
        }
    };
    let connecting = tokio::time::timeout(CONNECT_TIMEOUT, connect(&proxy, target.clone()));
    let result = connecting
        .await
        .unwrap_or_else(|_| Err("no answer from the proxy".into()));
    let mut server = match result {
        Ok(s) => s,
        Err(e) => {
            let reason = describe(e.as_ref());
            tracing::warn!(%target, error = %reason, "proxy did not connect");
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").await;
            return;
        }
    };
    if client.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.is_ok() {
        let _ = client.set_nodelay(true);
        let _ = server.set_nodelay(true);
        // Ends with an error when either side goes away, which is how they usually end.
        let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
    }
}

/// Request line and headers; the client sends nothing more until it gets an answer.
async fn read_request(client: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut request = Vec::new();
    let mut chunk = [0; 1024];
    while !request.ends_with(b"\r\n\r\n") {
        let n = client.read(&mut chunk).await?;
        if n == 0 || request.len() + n > MAX_REQUEST {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        request.extend_from_slice(&chunk[..n]);
    }
    Ok(request)
}

/// Where a `CONNECT host:port HTTP/1.1` request wants to go.
fn target(request: &[u8]) -> Option<http::Uri> {
    let line = request.split(|b| *b == b'\r').next()?;
    let mut words = std::str::from_utf8(line).ok()?.split(' ');
    if words.next()? != "CONNECT" {
        return None;
    }
    let authority: http::uri::Authority = words.next()?.parse().ok()?;
    authority.port_u16()?;
    http::Uri::builder()
        .scheme("https")
        .authority(authority)
        .path_and_query("/")
        .build()
        .ok()
}

async fn connect(
    proxy: &Proxy,
    target: http::Uri,
) -> Result<TcpStream, Box<dyn Error + Send + Sync>> {
    let mut tcp = HttpConnector::new();
    tcp.set_connect_timeout(Some(CONNECT_TIMEOUT));
    let address: http::Uri = format!("http://{}", proxy.address()).parse()?;
    let stream = match proxy.kind {
        ProxyKind::Http => {
            let mut tunnel = Tunnel::new(address, tcp);
            if let Some((user, password)) = &proxy.login {
                let login = format!("{user}:{password}");
                let login = base64::engine::general_purpose::STANDARD.encode(login);
                tunnel = tunnel.with_auth(format!("Basic {login}").parse()?);
            }
            std::future::poll_fn(|cx| tunnel.poll_ready(cx)).await?;
            tunnel.call(target).await?
        }
        ProxyKind::Socks5 => {
            let mut socks = SocksV5::new(address, tcp);
            if let Some((user, password)) = &proxy.login {
                socks = socks.with_auth(user.clone(), password.clone());
            }
            std::future::poll_fn(|cx| socks.poll_ready(cx)).await?;
            socks.call(target).await?
        }
    };
    Ok(stream.into_inner())
}

/// The whole chain of causes: the outer ones only say that a tunnel failed.
fn describe(e: &(dyn Error + 'static)) -> String {
    let mut text = e.to_string();
    let mut cause = e.source();
    while let Some(e) = cause {
        text = format!("{text}: {e}");
        cause = e.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_spotify_is_reachable() {
        for host in [
            "api.spotify.com",
            "spotify.com",
            "AP-gew1.spotify.com",
            "audio-ak-spotify-com.akamaized.net",
            "audio4-fa.scdn.co",
            "audio-cf.spotifycdn.com",
        ] {
            assert!(is_spotify(host), "{host}");
        }
        for host in [
            "example.com",
            "notspotify.com",
            "spotify.com.evil.net",
            "127.0.0.1",
        ] {
            assert!(!is_spotify(host), "{host}");
        }
    }

    #[test]
    fn only_connect_requests_have_a_target() {
        let t = target(b"CONNECT ap.spotify.com:443 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(
            (t.host(), t.port_u16()),
            (Some("ap.spotify.com"), Some(443))
        );
        for bad in [
            &b"GET http://api.spotify.com/ HTTP/1.1\r\n\r\n"[..],
            b"CONNECT ap.spotify.com HTTP/1.1\r\n\r\n",
            b"CONNECT",
            b"",
        ] {
            assert!(target(bad).is_none());
        }
    }
}
