//! OAuth tokeni: interaktivna prijava, čuvanje refresh tokena u keyring-u, osvežavanje.

use crate::config::LibrespotConfig;
use duckify_domain::ports::{AccessToken, SecretStore};
use duckify_domain::AuthError;
use librespot_oauth::{OAuthClient, OAuthClientBuilder, OAuthError, OAuthToken};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::Mutex;

/// Ključ pod kojim se refresh token sesije čuva u `SecretStore`.
pub(crate) const REFRESH_TOKEN_KEY: &str = "spotify-refresh-token";
/// Ključ za refresh token sopstvene Web API aplikacije.
/// The `-v2` suffix asks for one new login when scopes change (Connect control).
pub(crate) const WEB_REFRESH_TOKEN_KEY: &str = "spotify-webapi-refresh-token-v2";

/// Stored instead of a refresh token when this account may not use the app (403),
/// so later starts skip its browser consent. Logout removes it.
const FORBIDDEN_MARK: &str = "forbidden";

/// Token se osvežava ovoliko pre isteka.
const REFRESH_MARGIN: Duration = Duration::from_secs(60);

/// Ovlašćenja potrebna za puštanje (librespot) i Web API (katalog, biblioteka).
const SCOPES: &[&str] = &[
    "streaming",
    "user-read-private",
    "user-read-email",
    "playlist-read-private",
    "playlist-read-collaborative",
    "playlist-modify-private",
    "playlist-modify-public",
    "user-library-read",
    "user-library-modify",
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-recently-played",
    "user-top-read",
];

pub(crate) struct TokenManager {
    client_id: String,
    secret_key: &'static str,
    redirect_uri: String,
    secrets: Arc<dyn SecretStore>,
    current: Mutex<Option<OAuthToken>>,
    /// Only one refresh or login at a time. Spotify rotates refresh tokens, so two
    /// parallel refreshes with the same token can revoke the login.
    flight: Mutex<()>,
}

impl TokenManager {
    /// Tokeni za librespot sesiju (podrazumevani ili zadati client ID).
    pub(crate) fn for_session(config: &LibrespotConfig, secrets: Arc<dyn SecretStore>) -> Self {
        let client_id = config
            .client_id
            .clone()
            .unwrap_or_else(|| librespot_core::SessionConfig::default().client_id);
        Self::new(client_id, REFRESH_TOKEN_KEY, config, secrets)
    }

    /// Tokeni za Web API sa sopstvenim client ID-jem, ako je zadat.
    pub(crate) fn for_web_api(
        config: &LibrespotConfig,
        secrets: Arc<dyn SecretStore>,
    ) -> Option<Self> {
        let id = config.web_api_client_id.clone()?;
        Some(Self::new(id, WEB_REFRESH_TOKEN_KEY, config, secrets))
    }

    fn new(
        client_id: String,
        secret_key: &'static str,
        config: &LibrespotConfig,
        secrets: Arc<dyn SecretStore>,
    ) -> Self {
        Self {
            client_id,
            secret_key,
            redirect_uri: config.redirect_uri(),
            secrets,
            current: Mutex::new(None),
            flight: Mutex::new(()),
        }
    }

    fn client(&self, browser: bool) -> Result<OAuthClient, AuthError> {
        // Bez dijakritika: librespot-ova strana ne šalje charset, pa bi UTF-8 izašao iskrivljen.
        let mut b = OAuthClientBuilder::new(&self.client_id, &self.redirect_uri, SCOPES.to_vec())
            .with_custom_message("Duckify: login successful, you can close this window.");
        if browser {
            b = b.open_in_browser();
        }
        b.build().map_err(map_oauth)
    }

    /// The current token, else the saved refresh token, else a browser login.
    ///
    /// The browser opens only when there is no saved login or Spotify rejected it.
    /// A network error is returned as is, so starting offline does not open the browser.
    pub(crate) async fn obtain(&self) -> Result<OAuthToken, AuthError> {
        let _flight = self.flight.lock().await;
        if let Some(t) = self.fresh().await {
            return Ok(t);
        }
        match self.restore().await {
            Ok(Some(t)) => return Ok(t),
            Ok(None) => tracing::info!(key = self.secret_key, "no saved login, opening browser"),
            Err(AuthError::InvalidCredentials) => {
                tracing::warn!(
                    key = self.secret_key,
                    "saved login was rejected, opening browser"
                )
            }
            Err(e) => {
                tracing::warn!(key = self.secret_key, error = %e, "saved login not refreshed");
                return Err(e);
            }
        }
        let token = self
            .client(true)?
            .get_access_token_async()
            .await
            .map_err(map_oauth)?;
        tracing::info!(key = self.secret_key, "browser login done");
        self.store(token.clone()).await;
        Ok(token)
    }

    /// The token in memory, if it is not about to expire.
    async fn fresh(&self) -> Option<OAuthToken> {
        self.current
            .lock()
            .await
            .clone()
            .filter(|t| t.expires_at > Instant::now() + REFRESH_MARGIN)
    }

    async fn restore(&self) -> Result<Option<OAuthToken>, AuthError> {
        // An unreadable keyring must not lock the user out: log in again instead.
        let refresh = self.secrets.get(self.secret_key).unwrap_or_else(|e| {
            tracing::warn!(key = self.secret_key, error = %e, "saved login not readable");
            None
        });
        let Some(refresh) = refresh.filter(|r| r != FORBIDDEN_MARK) else {
            return Ok(None);
        };
        let token = self.refresh(&refresh).await?;
        Ok(Some(token))
    }

    async fn refresh(&self, refresh_token: &str) -> Result<OAuthToken, AuthError> {
        let token = self
            .client(false)?
            .refresh_token_async(refresh_token)
            .await
            .map_err(map_refresh)?;
        tracing::debug!(key = self.secret_key, "token refreshed");
        self.store(token.clone()).await;
        Ok(token)
    }

    /// A valid token; refreshes it if it is about to expire.
    pub(crate) async fn valid(&self) -> Result<OAuthToken, AuthError> {
        if let Some(t) = self.fresh().await {
            return Ok(t);
        }
        let _flight = self.flight.lock().await;
        // Another caller may have refreshed it while this one waited.
        if let Some(t) = self.fresh().await {
            return Ok(t);
        }
        let current = self.current.lock().await.clone();
        match current {
            Some(t) if !t.refresh_token.is_empty() => self.refresh(&t.refresh_token).await,
            _ => self.restore().await?.ok_or(AuthError::InvalidCredentials),
        }
    }

    async fn store(&self, mut token: OAuthToken) {
        // Ako Spotify pri osvežavanju ne vrati novi refresh token, zadrži stari.
        if token.refresh_token.is_empty() {
            if let Some(old) = self.current.lock().await.as_ref() {
                token.refresh_token = old.refresh_token.clone();
            }
        }
        if !token.refresh_token.is_empty() {
            if let Err(e) = self.secrets.set(self.secret_key, &token.refresh_token) {
                tracing::warn!(error = %e, "refresh token not saved; login will not survive a restart");
            }
        }
        *self.current.lock().await = Some(token);
    }

    /// Whether an earlier login found that this account may not use the app.
    pub(crate) fn is_forbidden(&self) -> bool {
        matches!(self.secrets.get(self.secret_key), Ok(Some(v)) if v == FORBIDDEN_MARK)
    }

    /// Remembers that this account may not use the app (one keyring write).
    pub(crate) async fn mark_forbidden(&self) {
        *self.current.lock().await = None;
        if let Err(e) = self.secrets.set(self.secret_key, FORBIDDEN_MARK) {
            tracing::warn!(error = %e, "403 not remembered; the next login will check again");
        }
    }

    pub(crate) async fn clear(&self) -> Result<(), AuthError> {
        *self.current.lock().await = None;
        self.secrets
            .delete(self.secret_key)
            .map_err(|e| AuthError::Other(e.to_string()))
    }
}

/// `OAuthToken` → domain `AccessToken`.
pub(crate) fn to_access_token(t: &OAuthToken) -> AccessToken {
    let left = t.expires_at.saturating_duration_since(Instant::now());
    AccessToken {
        value: t.access_token.clone(),
        expires_at: SystemTime::now() + left,
    }
}

/// A refresh error: Spotify's answer means the login is no longer valid; anything
/// else (no network, timeout) is a network error and the saved login stays.
fn map_refresh(e: OAuthError) -> AuthError {
    match e {
        OAuthError::ExchangeCode { e } if e.starts_with("Server returned error response") => {
            tracing::warn!(error = %e, "Spotify rejected the refresh token");
            AuthError::InvalidCredentials
        }
        OAuthError::ExchangeCode { e } => AuthError::Network(e),
        other => AuthError::Other(other.to_string()),
    }
}

fn map_oauth(e: OAuthError) -> AuthError {
    match e {
        OAuthError::ExchangeCode { .. } => AuthError::InvalidCredentials,
        OAuthError::AuthCodeListenerTerminated => AuthError::Cancelled,
        other => AuthError::Other(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::StorageError;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Mem(std::sync::Mutex<HashMap<String, String>>);

    impl SecretStore for Mem {
        fn get(&self, key: &str) -> Result<Option<String>, StorageError> {
            Ok(self.0.lock().unwrap().get(key).cloned())
        }
        fn set(&self, key: &str, secret: &str) -> Result<(), StorageError> {
            self.0.lock().unwrap().insert(key.into(), secret.into());
            Ok(())
        }
        fn delete(&self, key: &str) -> Result<(), StorageError> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }

    fn token(refresh: &str) -> OAuthToken {
        OAuthToken {
            access_token: "a".into(),
            refresh_token: refresh.into(),
            expires_at: Instant::now() + Duration::from_secs(3600),
            token_type: "Bearer".into(),
            scopes: vec![],
        }
    }

    /// Regresija: Web API tokeni su čitani i brisani pod ključem sesije.
    #[tokio::test]
    async fn session_and_web_tokens_use_their_own_keys() {
        let store: Arc<dyn SecretStore> = Arc::new(Mem::default());
        let cfg = LibrespotConfig::default();
        let session = TokenManager::for_session(&cfg, store.clone());
        let web = TokenManager::for_web_api(&cfg, store.clone()).unwrap();
        session.store(token("s")).await;
        web.store(token("w")).await;
        assert_eq!(store.get(REFRESH_TOKEN_KEY).unwrap().as_deref(), Some("s"));
        assert_eq!(
            store.get(WEB_REFRESH_TOKEN_KEY).unwrap().as_deref(),
            Some("w")
        );
        assert_eq!(store.get(web.secret_key).unwrap().as_deref(), Some("w"));
        web.clear().await.unwrap();
        assert_eq!(store.get(REFRESH_TOKEN_KEY).unwrap().as_deref(), Some("s"));
        assert_eq!(store.get(WEB_REFRESH_TOKEN_KEY).unwrap(), None);
    }

    #[test]
    fn refresh_errors_keep_the_login_when_offline() {
        let rejected = OAuthError::ExchangeCode {
            e: "Server returned error response: invalid_grant: Refresh token revoked".into(),
        };
        assert_eq!(map_refresh(rejected), AuthError::InvalidCredentials);
        let offline = OAuthError::ExchangeCode {
            e: "Request failed".into(),
        };
        assert!(matches!(map_refresh(offline), AuthError::Network(_)));
    }

    #[tokio::test]
    async fn forbidden_mark_is_not_a_refresh_token() {
        let store: Arc<dyn SecretStore> = Arc::new(Mem::default());
        let web = TokenManager::for_web_api(&LibrespotConfig::default(), store.clone()).unwrap();
        assert!(!web.is_forbidden());
        web.store(token("w")).await;
        web.mark_forbidden().await;
        assert!(web.is_forbidden());
        assert!(web.current.lock().await.is_none());
        assert!(web.restore().await.unwrap().is_none());
        web.clear().await.unwrap();
        assert!(!web.is_forbidden());
    }

    #[tokio::test]
    async fn empty_refresh_token_keeps_old_one() {
        let store: Arc<dyn SecretStore> = Arc::new(Mem::default());
        let m = TokenManager::for_session(&LibrespotConfig::default(), store.clone());
        m.store(token("old")).await;
        m.store(token("")).await;
        assert_eq!(
            m.current.lock().await.as_ref().unwrap().refresh_token,
            "old"
        );
        assert_eq!(
            store.get(REFRESH_TOKEN_KEY).unwrap().as_deref(),
            Some("old")
        );
    }
}
