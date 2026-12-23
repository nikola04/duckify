//! The network proxy chosen in Settings: its address and login, in the forms that the
//! rest of Duckify can use.
//!
//! - [`Proxy::for_requests`]: for every `reqwest` client (Web API, covers, lyrics,
//!   Soloist's download).
//! - [`Proxy::relay`]: for librespot, which knows only HTTP proxies without a login. It
//!   talks to a relay on this computer, and the relay talks to the real proxy.
//!
//! There is never a fallback to a direct connection: a proxy that does not answer is a
//! network error.
//!
//! Does NOT: read or save settings (`storage`), or decide who uses the proxy (the
//! `duckify` binary).

mod relay;
#[cfg(test)]
mod tests;

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyKind {
    /// HTTP proxy with the CONNECT method.
    Http,
    /// SOCKS5; host names are resolved by the proxy.
    Socks5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProxyError {
    #[error("not a valid proxy address")]
    Address,
    #[error("this kind of proxy cannot take that user name or password")]
    Login,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    kind: ProxyKind,
    /// An IPv6 address is in brackets.
    host: String,
    port: u16,
    /// User name and password.
    login: Option<(String, String)>,
}

/// Without the login, so that it cannot end up in a log.
impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proxy")
            .field("kind", &self.kind)
            .field("address", &self.address())
            .field("login", &self.login.is_some())
            .finish()
    }
}

/// SOCKS5 sends the length of each in one byte.
const MAX_LOGIN: usize = 255;

impl Proxy {
    /// `host` is a name or an IP address alone. Empty `user` and `password` = no login.
    pub fn new(
        kind: ProxyKind,
        host: &str,
        port: u16,
        user: &str,
        password: &str,
    ) -> Result<Self, ProxyError> {
        let host = clean_host(host).ok_or(ProxyError::Address)?;
        if port == 0 {
            return Err(ProxyError::Address);
        }
        // HTTP sends "user:password", so the name cannot hold the separator.
        let bad = match kind {
            ProxyKind::Http => user.contains(':'),
            ProxyKind::Socks5 => user.len() > MAX_LOGIN || password.len() > MAX_LOGIN,
        };
        if bad {
            return Err(ProxyError::Login);
        }
        let login = (!user.is_empty() || !password.is_empty())
            .then(|| (user.to_owned(), password.to_owned()));
        Ok(Self {
            kind,
            host,
            port,
            login,
        })
    }

    /// A proxy that nothing can connect to (port 0 does not exist), so everything that
    /// uses it stays offline. For when the real one is not known.
    pub fn unreachable() -> Self {
        Self {
            kind: ProxyKind::Http,
            host: "127.0.0.1".into(),
            port: 0,
            login: None,
        }
    }

    fn address(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// For `reqwest::ClientBuilder::proxy`. It also turns off the system proxy.
    pub fn for_requests(&self) -> Result<reqwest::Proxy, ProxyError> {
        let scheme = match self.kind {
            ProxyKind::Http => "http",
            // `h`: the proxy resolves host names.
            ProxyKind::Socks5 => "socks5h",
        };
        let proxy = reqwest::Proxy::all(format!("{scheme}://{}", self.address()))
            .map_err(|_| ProxyError::Address)?;
        Ok(match &self.login {
            // reqwest puts both in a URL and escapes everything but `%`.
            Some((user, password)) => {
                proxy.basic_auth(&user.replace('%', "%25"), &password.replace('%', "%25"))
            }
            None => proxy,
        })
    }

    /// Starts the relay on the current tokio runtime, for as long as it runs. Returns the
    /// address to use as an HTTP proxy; only Spotify's servers can be reached through it.
    pub fn relay(&self) -> std::io::Result<String> {
        relay::start(self.clone(), relay::is_spotify)
    }
}

/// The host as it is written in a URL; `None` if this is not just a host.
fn clean_host(host: &str) -> Option<String> {
    let host = host.trim();
    let bare = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(ip) = bare.parse::<std::net::Ipv6Addr>() {
        return Some(format!("[{ip}]"));
    }
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.' | '_');
    if host.is_empty() || !host.chars().all(plain) {
        return None;
    }
    let url = reqwest::Url::parse(&format!("http://{host}")).ok()?;
    url.host_str().map(str::to_owned)
}

#[cfg(test)]
mod address_tests {
    use super::*;

    fn http(host: &str) -> Result<Proxy, ProxyError> {
        Proxy::new(ProxyKind::Http, host, 8080, "", "")
    }

    #[test]
    fn only_a_host_is_accepted() {
        for (given, kept) in [
            ("proxy.example.com", "proxy.example.com"),
            (" 10.0.0.1 ", "10.0.0.1"),
            ("::1", "[::1]"),
            ("[fe80::1]", "[fe80::1]"),
        ] {
            assert_eq!(http(given).unwrap().host, kept);
        }
        for bad in [
            "",
            "  ",
            "http://proxy",
            "proxy:8080",
            "user@proxy",
            "proxy/path",
            "a b",
            "1.2.3.999",
        ] {
            assert_eq!(http(bad), Err(ProxyError::Address), "{bad:?}");
        }
        let no_port = Proxy::new(ProxyKind::Http, "proxy", 0, "", "");
        assert_eq!(no_port, Err(ProxyError::Address));
    }

    #[test]
    fn login_that_the_proxy_cannot_take_is_refused() {
        let new = |kind, user: &str| Proxy::new(kind, "proxy", 1, user, "p");
        assert_eq!(new(ProxyKind::Http, "a:b"), Err(ProxyError::Login));
        assert!(new(ProxyKind::Socks5, "a:b").is_ok());
        let long = "x".repeat(256);
        assert_eq!(new(ProxyKind::Socks5, &long), Err(ProxyError::Login));
        assert!(new(ProxyKind::Http, &long).is_ok());
    }

    #[test]
    fn debug_output_has_no_login() {
        let p = Proxy::new(ProxyKind::Socks5, "proxy", 1080, "nikola", "tajna").unwrap();
        let shown = format!("{p:?}");
        assert!(shown.contains("proxy:1080"), "{shown}");
        assert!(!shown.contains("tajna") && !shown.contains("nikola"));
    }
}
