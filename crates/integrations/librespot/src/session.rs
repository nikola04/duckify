//! Jedna deljena librespot `Session`, sa automatskim ponovnim povezivanjem.

use crate::config::LibrespotConfig;
use crate::error::LibrespotError;
use crate::token::TokenManager;
use duckify_domain::{AuthError, SourceError};
use librespot_core::authentication::Credentials;
use librespot_core::cache::Cache;
use librespot_core::{Session, SessionConfig};
use librespot_oauth::OAuthToken;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// A server that accepts the connection and says nothing must not hold the login.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct Backoff {
    next_try: Option<Instant>,
    delay: Duration,
}

impl Backoff {
    fn new() -> Self {
        Self {
            next_try: None,
            delay: BACKOFF_START,
        }
    }

    fn failed(&mut self) {
        self.next_try = Some(Instant::now() + self.delay);
        self.delay = (self.delay * 2).min(BACKOFF_MAX);
    }

    fn succeeded(&mut self) {
        *self = Self::new();
    }

    fn wait_left(&self) -> Option<Duration> {
        self.next_try
            .and_then(|t| t.checked_duration_since(Instant::now()))
    }
}

/// Vodi život sesije. Deli se između `LibrespotAuth` i `LibrespotSource`.
pub struct SessionManager {
    config: LibrespotConfig,
    tokens: Arc<TokenManager>,
    current: Mutex<Option<Session>>,
    backoff: Mutex<Backoff>,
    /// Samo jedno povezivanje u isto vreme.
    connecting: tokio::sync::Mutex<()>,
}

impl SessionManager {
    pub(crate) fn new(
        config: LibrespotConfig,
        tokens: Arc<TokenManager>,
    ) -> Result<Self, LibrespotError> {
        // Proveri keš odmah, da greška u putanji izađe pri pokretanju.
        Self::make_cache(&config)?;
        Ok(Self {
            config,
            tokens,
            current: Mutex::new(None),
            backoff: Mutex::new(Backoff::new()),
            connecting: tokio::sync::Mutex::new(()),
        })
    }

    fn make_cache(config: &LibrespotConfig) -> Result<Option<Cache>, LibrespotError> {
        let Some(dir) = &config.audio_cache else {
            return Ok(None);
        };
        // Kredencijali se NE čuvaju u kešu (idu u keyring preko TokenManager-a).
        Cache::new(None, None, Some(dir.as_path()), config.audio_cache_limit)
            .map(Some)
            .map_err(|e| LibrespotError::Cache(e.to_string()))
    }

    fn live(&self) -> Option<Session> {
        let g = self.current.lock().ok()?;
        g.as_ref().filter(|s| !s.is_invalid()).cloned()
    }

    /// Nova sesija sa datim tokenom.
    pub(crate) async fn start(&self, token: &OAuthToken) -> Result<Session, AuthError> {
        let _guard = self.connecting.lock().await;
        let cache = Self::make_cache(&self.config).map_err(|e| AuthError::Other(e.to_string()))?;
        let session = Session::new(SessionConfig::default(), cache);
        let connect = session.connect(
            Credentials::with_access_token(token.access_token.clone()),
            false,
        );
        tokio::time::timeout(CONNECT_TIMEOUT, connect)
            .await
            .map_err(|_| AuthError::Network("no answer from Spotify".into()))?
            .map_err(|e| {
                let msg = e.to_string();
                if msg.to_lowercase().contains("premium") {
                    AuthError::PremiumRequired
                } else if msg.contains("BadCredentials") || msg.contains("credentials") {
                    AuthError::InvalidCredentials
                } else {
                    AuthError::Network(msg)
                }
            })?;
        tracing::info!(
            country = %session.country(),
            "Spotify playback session authenticated"
        );
        if let Ok(mut g) = self.current.lock() {
            if let Some(old) = g.replace(session.clone()) {
                old.shutdown();
            }
        }
        if let Ok(mut b) = self.backoff.lock() {
            b.succeeded();
        }
        Ok(session)
    }

    /// Živa sesija; ako je veza pukla, pravi novu (uz backoff).
    pub(crate) async fn get(&self) -> Result<Session, SourceError> {
        if let Some(s) = self.live() {
            return Ok(s);
        }
        if let Some(left) = self.backoff.lock().ok().and_then(|b| b.wait_left()) {
            return Err(SourceError::Network(format!(
                "ponovno povezivanje za {} s",
                left.as_secs() + 1
            )));
        }
        let token = self.tokens.valid().await.map_err(|e| match e {
            AuthError::InvalidCredentials => SourceError::NotAuthenticated,
            other => SourceError::Network(other.to_string()),
        })?;
        match self.start(&token).await {
            Ok(s) => {
                tracing::info!("librespot session reconnected");
                Ok(s)
            }
            Err(e) => {
                if let Ok(mut b) = self.backoff.lock() {
                    b.failed();
                }
                Err(match e {
                    AuthError::InvalidCredentials => SourceError::NotAuthenticated,
                    other => SourceError::Network(other.to_string()),
                })
            }
        }
    }

    pub(crate) fn username(&self) -> Option<String> {
        self.live().map(|s| s.username())
    }

    /// Tip naloga iz `ProductInfo` paketa. Paket stiže posle `connect`, pa se čeka
    /// najviše `wait`. `None` = još nije stigao.
    pub(crate) async fn account_type(&self, wait: Duration) -> Option<String> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(t) = self.live().and_then(|s| s.get_user_attribute("type")) {
                return Some(t);
            }
            if Instant::now() >= deadline {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub(crate) fn shutdown(&self) {
        if let Ok(mut g) = self.current.lock() {
            if let Some(s) = g.take() {
                s.shutdown();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_resets() {
        let mut b = Backoff::new();
        assert!(b.wait_left().is_none());
        b.failed();
        assert!(b.wait_left().is_some());
        assert_eq!(b.delay, Duration::from_secs(2));
        for _ in 0..10 {
            b.failed();
        }
        assert_eq!(b.delay, BACKOFF_MAX);
        b.succeeded();
        assert!(b.wait_left().is_none());
        assert_eq!(b.delay, BACKOFF_START);
    }
}
