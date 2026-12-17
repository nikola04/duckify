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
pub(crate) const WEB_REFRESH_TOKEN_KEY: &str = "spotify-webapi-refresh-token";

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
    "user-read-recently-played",
    "user-top-read",
];

pub(crate) struct TokenManager {
    client_id: String,
    secret_key: &'static str,
    redirect_uri: String,
    secrets: Arc<dyn SecretStore>,
    current: Mutex<Option<OAuthToken>>,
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
        }
    }

    fn client(&self, browser: bool) -> Result<OAuthClient, AuthError> {
        // Bez dijakritika: librespot-ova strana ne šalje charset, pa bi UTF-8 izašao iskrivljen.
        let mut b = OAuthClientBuilder::new(&self.client_id, &self.redirect_uri, SCOPES.to_vec())
            .with_custom_message("Duckify: prijava je uspela, mozes da zatvoris ovaj prozor.");
        if browser {
            b = b.open_in_browser();
        }
        b.build().map_err(map_oauth)
    }

    /// Prvo sačuvani refresh token, pa (ako ga nema ili ne važi) prijava u pregledaču.
    pub(crate) async fn obtain(&self) -> Result<OAuthToken, AuthError> {
        match self.restore().await {
            Ok(Some(t)) => return Ok(t),
            Ok(None) => {}
            Err(e) => tracing::info!(error = %e, "sačuvana prijava ne važi, tražim novu"),
        }
        let token = self
            .client(true)?
            .get_access_token_async()
            .await
            .map_err(map_oauth)?;
        self.store(token.clone()).await;
        Ok(token)
    }

    async fn restore(&self) -> Result<Option<OAuthToken>, AuthError> {
        let refresh = self
            .secrets
            .get(REFRESH_TOKEN_KEY)
            .map_err(|e| AuthError::Other(e.to_string()))?;
        let Some(refresh) = refresh else {
            return Ok(None);
        };
        let token = self
            .client(false)?
            .refresh_token_async(&refresh)
            .await
            .map_err(map_oauth)?;
        self.store(token.clone()).await;
        Ok(Some(token))
    }

    /// Važeći token; osvežava ga ako ističe.
    pub(crate) async fn valid(&self) -> Result<OAuthToken, AuthError> {
        let current = self.current.lock().await.clone();
        match current {
            Some(t) if t.expires_at > Instant::now() + REFRESH_MARGIN => Ok(t),
            Some(t) => {
                let fresh = self
                    .client(false)?
                    .refresh_token_async(&t.refresh_token)
                    .await
                    .map_err(map_oauth)?;
                self.store(fresh.clone()).await;
                Ok(fresh)
            }
            None => self.restore().await?.ok_or(AuthError::InvalidCredentials),
        }
    }

    async fn store(&self, token: OAuthToken) {
        if !token.refresh_token.is_empty() {
            if let Err(e) = self.secrets.set(self.secret_key, &token.refresh_token) {
                tracing::warn!(error = %e, "refresh token nije sačuvan; prijava neće preživeti restart");
            }
        }
        *self.current.lock().await = Some(token);
    }

    pub(crate) async fn clear(&self) -> Result<(), AuthError> {
        *self.current.lock().await = None;
        self.secrets
            .delete(REFRESH_TOKEN_KEY)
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

fn map_oauth(e: OAuthError) -> AuthError {
    match e {
        OAuthError::ExchangeCode { .. } => AuthError::InvalidCredentials,
        OAuthError::AuthCodeListenerTerminated => AuthError::Cancelled,
        other => AuthError::Other(other.to_string()),
    }
}
