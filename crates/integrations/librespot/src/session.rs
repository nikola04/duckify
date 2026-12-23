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
        self.connect(token).await
    }

    /// Connects and replaces the current session; the caller holds `connecting`.
    async fn connect(&self, token: &OAuthToken) -> Result<Session, AuthError> {
        let cache = Self::make_cache(&self.config).map_err(|e| AuthError::Other(e.to_string()))?;
        let proxy = self.config.proxy.as_deref().map(str::parse).transpose();
        let session_config = SessionConfig {
            proxy: proxy.map_err(|_| AuthError::Other("not a valid proxy address".into()))?,
            ..SessionConfig::default()
        };
        let session = Session::new(session_config, cache);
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
        let _guard = self.connecting.lock().await;
        // Another caller may have reconnected while this one waited. A second session
        // would shut down the one that already plays.
        if let Some(s) = self.live() {
            return Ok(s);
        }
        if let Some(left) = self.backoff.lock().ok().and_then(|b| b.wait_left()) {
            return Err(SourceError::Network(format!(
                "reconnecting in {} s",
                left.as_secs() + 1
            )));
        }
        let token = self.tokens.valid().await.map_err(|e| match e {
            AuthError::InvalidCredentials => SourceError::NotAuthenticated,
            other => SourceError::Network(other.to_string()),
        })?;
        match self.connect(&token).await {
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

    struct NoSecrets;

    impl duckify_domain::ports::SecretStore for NoSecrets {
        fn get(&self, _: &str) -> Result<Option<String>, duckify_domain::StorageError> {
            Ok(None)
        }
        fn set(&self, _: &str, _: &str) -> Result<(), duckify_domain::StorageError> {
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<(), duckify_domain::StorageError> {
            Ok(())
        }
    }

    fn sessions(config: LibrespotConfig) -> SessionManager {
        let tokens = TokenManager::for_session(&config, Arc::new(NoSecrets), Arc::default());
        SessionManager::new(config, Arc::new(tokens)).unwrap()
    }

    /// The player and the recommendations both ask for the session when it is lost.
    #[tokio::test]
    async fn waiting_callers_share_the_new_session() {
        let sessions = sessions(LibrespotConfig::default());
        let connecting = sessions.connecting.lock().await;
        let mut waiting = std::pin::pin!(sessions.get());
        // Runs until it waits for the connection that is being made.
        let early = tokio::time::timeout(Duration::from_millis(50), waiting.as_mut()).await;
        assert!(early.is_err(), "did not wait");
        let made = Session::new(SessionConfig::default(), None);
        *sessions.current.lock().unwrap() = Some(made.clone());
        drop(connecting);
        let shared = waiting.await.expect("the session that was just made");
        assert_eq!(shared.session_id(), made.session_id());
        assert!(!made.is_invalid());
    }

    /// Both ways out of librespot, HTTP and the access point, go through the proxy.
    #[tokio::test]
    async fn session_uses_the_proxy() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        // The program does the same at its start.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let config = LibrespotConfig {
            proxy: Some(format!("http://{}", proxy.local_addr().unwrap())),
            ..LibrespotConfig::default()
        };
        let sessions = sessions(config);
        let token = OAuthToken {
            access_token: "a".into(),
            refresh_token: "r".into(),
            expires_at: Instant::now() + Duration::from_secs(3600),
            token_type: "Bearer".into(),
            scopes: vec![],
        };
        let asked = async {
            loop {
                let (stream, _) = proxy.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                assert!(line.starts_with("CONNECT "), "{line}");
                if line.starts_with("CONNECT ap.") {
                    return;
                }
                assert!(line.starts_with("CONNECT apresolve."), "{line}");
                let refusal = b"HTTP/1.1 502 Bad Gateway\r\n\r\n";
                stream.get_mut().write_all(refusal).await.unwrap();
            }
        };
        tokio::select! {
            () = asked => {}
            r = sessions.start(&token) => panic!("ended early: {:?}", r.err()),
        }
    }
}
