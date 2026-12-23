//! The network proxy: from the saved settings to everyone who uses the network, and back
//! from Settings to disk.

use duckify_domain::ports::SecretStore;
use duckify_net::{Proxy, ProxyError};
use duckify_storage::{ConfigStore, ProxyConfig, ProxyKind, UnreadableProxy, PROXY_PASSWORD_KEY};
use duckify_views::{ProxyProblem, ProxySettings};
use std::sync::{Arc, Mutex};

/// The proxy this run uses, and the settings for the next one.
pub struct ProxyControl {
    store: Option<ConfigStore>,
    secrets: Arc<dyn SecretStore>,
    running: Option<Proxy>,
    next: Mutex<Next>,
}

struct Next {
    settings: ProxySettings,
    /// [`Proxy::unreachable`] when there is a problem.
    proxy: Option<Proxy>,
    problem: Option<ProxyProblem>,
}

impl ProxyControl {
    /// With settings that cannot be used everything stays offline: connecting directly
    /// would show the user's address, which the proxy may be there to hide.
    pub fn new(
        config: Result<ProxyConfig, UnreadableProxy>,
        store: Option<ConfigStore>,
        secrets: Arc<dyn SecretStore>,
    ) -> Self {
        let (settings, unreadable) = match config {
            Ok(c) => (from_config(&c), None),
            Err(e) => (from_config(&e.readable), Some(e.error.to_string())),
        };
        // The keychain may ask the user, so it is read only when there is a use for it.
        let password = if settings.enabled {
            read_password(secrets.as_ref())
        } else {
            String::new()
        };
        let built = match unreadable {
            Some(e) => Err(ProxyProblem::NotRead(e)),
            None => build(&settings, &password),
        };
        let (running, problem) = match built {
            Ok(proxy) => (proxy, None),
            Err(problem) => {
                tracing::error!(
                    ?problem,
                    "proxy in config.toml is not valid, staying offline"
                );
                (Some(Proxy::unreachable()), Some(problem))
            }
        };
        if let (Some(p), None) = (&running, &problem) {
            tracing::info!(proxy = ?p, "using a network proxy");
        }
        Self {
            store,
            secrets,
            next: Mutex::new(Next {
                settings,
                proxy: running.clone(),
                problem,
            }),
            running,
        }
    }

    /// For the `reqwest` clients; `None` = no proxy is set.
    pub fn for_requests(&self) -> anyhow::Result<Option<reqwest::Proxy>> {
        Ok(self.running.as_ref().map(Proxy::for_requests).transpose()?)
    }

    /// For librespot; `None` = no proxy is set.
    pub fn relay(&self) -> std::io::Result<Option<String>> {
        self.running.as_ref().map(Proxy::relay).transpose()
    }

    fn next(&self) -> std::sync::MutexGuard<'_, Next> {
        self.next.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// `None` = turned off.
fn build(s: &ProxySettings, password: &str) -> Result<Option<Proxy>, ProxyProblem> {
    let kind = match s.kind {
        duckify_views::ProxyKind::Http => duckify_net::ProxyKind::Http,
        duckify_views::ProxyKind::Socks5 => duckify_net::ProxyKind::Socks5,
    };
    s.enabled
        .then(|| Proxy::new(kind, &s.host, s.port, &s.user, password))
        .transpose()
        .map_err(|e| match e {
            ProxyError::Address => ProxyProblem::Address,
            ProxyError::Login => ProxyProblem::Login,
        })
}

fn read_password(secrets: &dyn SecretStore) -> String {
    let saved = secrets.get(PROXY_PASSWORD_KEY).unwrap_or_else(|e| {
        // The proxy then refuses the login; going around it would be worse.
        tracing::warn!(error = %e, "proxy password not readable");
        None
    });
    saved.unwrap_or_default()
}

fn from_config(c: &ProxyConfig) -> ProxySettings {
    ProxySettings {
        enabled: c.enabled,
        kind: match c.kind {
            ProxyKind::Http => duckify_views::ProxyKind::Http,
            ProxyKind::Socks5 => duckify_views::ProxyKind::Socks5,
        },
        host: c.host.clone(),
        port: c.port,
        user: c.user.clone(),
    }
}

fn to_config(s: &ProxySettings) -> ProxyConfig {
    ProxyConfig {
        enabled: s.enabled,
        kind: match s.kind {
            duckify_views::ProxyKind::Http => ProxyKind::Http,
            duckify_views::ProxyKind::Socks5 => ProxyKind::Socks5,
        },
        host: s.host.clone(),
        port: s.port,
        user: s.user.clone(),
    }
}

impl duckify_views::ProxyHook for ProxyControl {
    fn saved(&self) -> ProxySettings {
        self.next().settings.clone()
    }

    fn problem(&self) -> Option<ProxyProblem> {
        self.next().problem.clone()
    }

    fn password(&self) -> String {
        read_password(self.secrets.as_ref())
    }

    fn save(&self, settings: ProxySettings, password: &str) -> Result<(), ProxyProblem> {
        let proxy = build(&settings, password)?;
        let failed = |e: duckify_domain::StorageError| {
            tracing::warn!(error = %e, "proxy settings not saved");
            ProxyProblem::NotSaved(e.to_string())
        };
        // An unchanged password is not written, so a proxy without one can be saved
        // even when the keychain does not work.
        if password != self.password() {
            if password.is_empty() {
                self.secrets.delete(PROXY_PASSWORD_KEY)
            } else {
                self.secrets.set(PROXY_PASSWORD_KEY, password)
            }
            .map_err(failed)?;
        }
        if let Some(store) = &self.store {
            store.set_proxy(to_config(&settings)).map_err(failed)?;
        }
        *self.next() = Next {
            settings,
            proxy,
            problem: None,
        };
        Ok(())
    }

    fn restart_needed(&self) -> bool {
        self.next().proxy != self.running
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_storage::MemorySecretStore;
    use duckify_views::ProxyHook;

    fn settings(host: &str) -> ProxySettings {
        ProxySettings {
            enabled: true,
            kind: duckify_views::ProxyKind::Socks5,
            host: host.into(),
            port: 1080,
            user: "nikola".into(),
        }
    }

    #[test]
    fn password_goes_to_the_secrets_and_the_rest_to_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("config.toml"));
        let secrets = Arc::new(MemorySecretStore::new());
        let start = || ProxyControl::new(store.proxy(), Some(store.clone()), secrets.clone());
        let first = start();
        assert!(first.for_requests().unwrap().is_none());
        assert!(!first.restart_needed());

        let bad = first.save(settings("http://proxy"), "tajna");
        assert_eq!(bad, Err(ProxyProblem::Address));
        assert_eq!(first.password(), "", "nothing is saved with a bad address");

        first.save(settings("proxy.example.com"), "tajna").unwrap();
        assert!(first.restart_needed());
        assert!(
            first.for_requests().unwrap().is_none(),
            "only after a restart"
        );
        let file = std::fs::read_to_string(store.path()).unwrap();
        assert!(file.contains("proxy.example.com") && !file.contains("tajna"));

        let second = start();
        assert_eq!(second.saved(), settings("proxy.example.com"));
        assert_eq!(second.password(), "tajna");
        assert!(second.for_requests().unwrap().is_some());
        assert!(!second.restart_needed());

        // Turned off, the address and the password wait for the next time.
        let off = ProxySettings {
            enabled: false,
            ..second.saved()
        };
        second.save(off, "tajna").unwrap();
        assert!(second.restart_needed());
        let third = start();
        assert!(third.for_requests().unwrap().is_none());
        assert_eq!(third.saved().host, "proxy.example.com");
        assert_eq!(third.password(), "tajna");
        third.save(third.saved(), "").unwrap();
        assert_eq!(secrets.get(PROXY_PASSWORD_KEY).unwrap(), None);
    }

    /// Whether a request, sent the way the app sends them, gets to a server.
    async fn connects(control: &ProxyControl) -> bool {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        // As in `main`, because reqwest is built without a default one.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let mut client = reqwest::Client::builder();
        if let Some(proxy) = control.for_requests().unwrap() {
            client = client.proxy(proxy);
        }
        let request = client.build().unwrap().get(url).send();
        tokio::select! {
            _ = server.accept() => true,
            answer = request => {
                assert!(answer.is_err());
                false
            }
        }
    }

    #[tokio::test]
    async fn a_mistake_in_the_file_means_offline_and_not_direct() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("config.toml"));
        let start = || {
            let secrets = Arc::new(MemorySecretStore::new());
            ProxyControl::new(store.proxy(), Some(store.clone()), secrets)
        };
        assert!(connects(&start()).await, "no proxy");

        let not_read = |p: &ProxyProblem| matches!(p, ProxyProblem::NotRead(_));
        let address = |p: &ProxyProblem| *p == ProxyProblem::Address;
        let login = |p: &ProxyProblem| *p == ProxyProblem::Login;
        type Expected<'a> = &'a dyn Fn(&ProxyProblem) -> bool;
        let cases: [(&str, Expected); 7] = [
            ("enabled = true", &address),
            ("enabled = true\nhost = \"http://a.b\"", &address),
            ("enabled = true\nhost = \"a.b\"\nport = 0", &address),
            ("enabled = true\nhost = \"a.b\"\nuser = \"a:b\"", &login),
            // These would each become a default value on their own.
            ("enabled = true\nhost = \"a.b\"\nport = 99999", &not_read),
            ("enabled = true\nhost = \"a.b\"\nkind = \"ftp\"", &not_read),
            ("enabled = \"yes\"\nhost = \"a.b\"", &not_read),
        ];
        for (section, expected) in cases {
            std::fs::write(store.path(), format!("version = 1\n[proxy]\n{section}\n")).unwrap();
            let control = start();
            let problem = control.problem().expect(section);
            assert!(expected(&problem), "{section}: {problem:?}");
            assert!(control.saved().enabled, "{section}");
            assert!(!connects(&control).await, "{section}");

            // librespot's way.
            let relay = control.relay().unwrap().expect(section);
            let relay = relay.strip_prefix("http://").unwrap();
            let mut s = tokio::net::TcpStream::connect(relay).await.unwrap();
            s.write_all(b"CONNECT ap.spotify.com:443 HTTP/1.1\r\n\r\n")
                .await
                .unwrap();
            let mut answer = String::new();
            s.read_to_string(&mut answer).await.unwrap();
            assert!(answer.starts_with("HTTP/1.1 502"), "{section}: {answer}");

            // Turning it off in Settings is a clear answer.
            let off = ProxySettings {
                enabled: false,
                ..control.saved()
            };
            control.save(off, "").unwrap();
            assert_eq!(control.problem(), None);
            assert!(control.restart_needed());
            assert!(!connects(&control).await, "only after a restart");
            let next = start();
            assert_eq!(next.problem(), None, "{section}");
            assert!(connects(&next).await, "{section}");
        }
    }
}
