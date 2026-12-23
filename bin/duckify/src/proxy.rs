//! The network proxy: from the saved settings to everyone who uses the network, and back
//! from Settings to disk.

use duckify_domain::ports::SecretStore;
use duckify_net::{Proxy, ProxyError};
use duckify_storage::{ConfigStore, ProxyConfig, ProxyKind, PROXY_PASSWORD_KEY};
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
    proxy: Option<Proxy>,
}

impl ProxyControl {
    pub fn new(
        config: &ProxyConfig,
        store: Option<ConfigStore>,
        secrets: Arc<dyn SecretStore>,
    ) -> Self {
        let settings = from_config(config);
        // The keychain may ask the user, so it is read only when there is a use for it.
        let password = if settings.enabled {
            read_password(secrets.as_ref())
        } else {
            String::new()
        };
        let running = build(&settings, &password).unwrap_or_else(|e| {
            tracing::error!(error = %e, "proxy in config.toml is not valid, it is not used");
            None
        });
        if let Some(p) = &running {
            tracing::info!(proxy = ?p, "using a network proxy");
        }
        Self {
            store,
            secrets,
            next: Mutex::new(Next {
                settings,
                proxy: running.clone(),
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
fn build(s: &ProxySettings, password: &str) -> Result<Option<Proxy>, ProxyError> {
    let kind = match s.kind {
        duckify_views::ProxyKind::Http => duckify_net::ProxyKind::Http,
        duckify_views::ProxyKind::Socks5 => duckify_net::ProxyKind::Socks5,
    };
    s.enabled
        .then(|| Proxy::new(kind, &s.host, s.port, &s.user, password))
        .transpose()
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

    fn password(&self) -> String {
        read_password(self.secrets.as_ref())
    }

    fn save(&self, settings: ProxySettings, password: &str) -> Result<(), ProxyProblem> {
        let proxy = build(&settings, password).map_err(|e| match e {
            ProxyError::Address => ProxyProblem::Address,
            ProxyError::Login => ProxyProblem::Login,
        })?;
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
            store
                .update(|c| c.proxy = to_config(&settings))
                .map_err(failed)?;
        }
        *self.next() = Next { settings, proxy };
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
        let start =
            |config: &ProxyConfig| ProxyControl::new(config, Some(store.clone()), secrets.clone());
        let first = start(&ProxyConfig::default());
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

        let second = start(&store.load().unwrap().proxy);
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
        let third = start(&store.load().unwrap().proxy);
        assert!(third.for_requests().unwrap().is_none());
        assert_eq!(third.saved().host, "proxy.example.com");
        assert_eq!(third.password(), "tajna");
        third.save(third.saved(), "").unwrap();
        assert_eq!(secrets.get(PROXY_PASSWORD_KEY).unwrap(), None);
    }
}
