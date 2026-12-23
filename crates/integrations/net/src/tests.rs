//! Both ways through a proxy, against small proxies that also play the server behind it.

use crate::{relay, Proxy, ProxyKind};
use base64::Engine;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const USER: &str = "nikola";
/// Everything that a URL would have to escape.
const PASSWORD: &str = "p@s:s/ š%41#?";

/// What a fake proxy was asked for, such as `CONNECT host:443`.
type Asked = Arc<Mutex<Vec<String>>>;

async fn read_head(s: &mut TcpStream) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let Ok(b) = s.read_u8().await else { break };
        head.push(b);
    }
    String::from_utf8(head).unwrap()
}

/// Answers one HTTP request, as the server behind the proxy.
async fn answer(s: &mut TcpStream) {
    let _ = s
        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: close\r\n\r\nmuzika")
        .await;
}

async fn http_proxy(mut s: TcpStream, asked: Asked) {
    let head = read_head(&mut s).await;
    let login = base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASSWORD}"));
    let expected = format!("proxy-authorization: basic {login}").to_lowercase();
    if !head.to_lowercase().contains(&expected) {
        let _ = s
            .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\ncontent-length: 0\r\n\r\n")
            .await;
        return;
    }
    let line = head.lines().next().unwrap().replace(" HTTP/1.1", "");
    let tunnel = line.starts_with("CONNECT");
    asked.lock().unwrap().push(line);
    if tunnel {
        s.write_all(b"HTTP/1.1 200 Connected\r\nvia: test\r\n\r\n")
            .await
            .unwrap();
        read_head(&mut s).await;
    }
    answer(&mut s).await;
}

async fn socks_proxy(mut s: TcpStream, asked: Asked) {
    let mut methods = [0; 2];
    s.read_exact(&mut methods).await.unwrap();
    let mut offered = vec![0; methods[1].into()];
    s.read_exact(&mut offered).await.unwrap();
    // 2 = user name and password.
    if !offered.contains(&2) {
        s.write_all(&[5, 0xff]).await.unwrap();
        return;
    }
    s.write_all(&[5, 2]).await.unwrap();
    s.read_u8().await.unwrap();
    let mut login = Vec::new();
    for _ in 0..2 {
        let n = s.read_u8().await.unwrap();
        let mut part = vec![0; n.into()];
        s.read_exact(&mut part).await.unwrap();
        login.push(String::from_utf8(part).unwrap());
    }
    let ok = login == [USER, PASSWORD];
    s.write_all(&[1, u8::from(!ok)]).await.unwrap();
    if !ok {
        return;
    }
    let mut head = [0; 5];
    s.read_exact(&mut head).await.unwrap();
    // 3 = the name comes as it is, not resolved by the client.
    assert_eq!(head[..4], [5, 1, 0, 3]);
    let mut host = vec![0; head[4].into()];
    s.read_exact(&mut host).await.unwrap();
    let port = s.read_u16().await.unwrap();
    let host = String::from_utf8(host).unwrap();
    asked.lock().unwrap().push(format!("{host}:{port}"));
    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
    read_head(&mut s).await;
    answer(&mut s).await;
}

/// Starts a fake proxy and returns its port.
async fn fake(kind: ProxyKind) -> (u16, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Asked::default();
    let log = asked.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            match kind {
                ProxyKind::Http => tokio::spawn(http_proxy(s, log.clone())),
                ProxyKind::Socks5 => tokio::spawn(socks_proxy(s, log.clone())),
            };
        }
    });
    (port, asked)
}

fn proxy(kind: ProxyKind, port: u16, password: &str) -> Proxy {
    Proxy::new(kind, "127.0.0.1", port, USER, password).unwrap()
}

/// One request the way librespot makes them: CONNECT, then its own bytes.
async fn through_relay(proxy: Proxy, target: &str) -> String {
    let url = relay::start(proxy, |host| host.ends_with(".test")).unwrap();
    let address = url.strip_prefix("http://").unwrap();
    let mut s = TcpStream::connect(address).await.unwrap();
    s.write_all(format!("CONNECT {target} HTTP/1.1\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let head = read_head(&mut s).await;
    if !head.starts_with("HTTP/1.1 200") {
        return head;
    }
    s.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    let mut body = String::new();
    s.read_to_string(&mut body).await.unwrap();
    body
}

#[tokio::test]
async fn relay_logs_in_to_both_kinds_of_proxy() {
    for (kind, expected) in [
        (ProxyKind::Http, "CONNECT ap.test:443"),
        (ProxyKind::Socks5, "ap.test:443"),
    ] {
        let (port, asked) = fake(kind).await;
        let body = through_relay(proxy(kind, port, PASSWORD), "ap.test:443").await;
        assert!(body.ends_with("muzika"), "{kind:?}: {body}");
        assert_eq!(*asked.lock().unwrap(), [expected]);
    }
}

#[tokio::test]
async fn relay_reports_failure_and_never_connects_directly() {
    // A server that would answer if anything went around the proxy.
    let direct = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = format!("localhost.test:{}", direct.local_addr().unwrap().port());
    for kind in [ProxyKind::Http, ProxyKind::Socks5] {
        let (port, asked) = fake(kind).await;
        let wrong = through_relay(proxy(kind, port, "wrong"), &target).await;
        assert!(wrong.starts_with("HTTP/1.1 502"), "{kind:?}: {wrong}");
        assert!(asked.lock().unwrap().is_empty());

        // Nothing listens there any more.
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let gone = through_relay(proxy(kind, port, PASSWORD), &target).await;
        assert!(gone.starts_with("HTTP/1.1 502"), "{kind:?}: {gone}");
    }
    let refused = through_relay(proxy(ProxyKind::Http, 1, PASSWORD), "other.example:443").await;
    assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
}

#[tokio::test]
async fn requests_log_in_to_both_kinds_of_proxy() {
    for (kind, expected) in [
        (ProxyKind::Http, "GET http://lyrics.test/a"),
        (ProxyKind::Socks5, "lyrics.test:80"),
    ] {
        let (port, asked) = fake(kind).await;
        let get = |password: &str| {
            let proxy = proxy(kind, port, password).for_requests().unwrap();
            let client = reqwest::Client::builder().proxy(proxy).build().unwrap();
            client.get("http://lyrics.test/a").send()
        };
        let body = get(PASSWORD).await.unwrap().text().await.unwrap();
        assert_eq!(body, "muzika");
        assert_eq!(*asked.lock().unwrap(), [expected]);
        let wrong = get("wrong").await;
        assert!(wrong.map_or(true, |r| r.status() == 407));
    }
}
