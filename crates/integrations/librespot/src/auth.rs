//! `AuthProvider` nad librespot sesijom i OAuth tokenima.

use crate::session::SessionManager;
use crate::token::{to_access_token, TokenManager};
use duckify_domain::ports::{AccessToken, AuthProvider, AuthState};
use duckify_domain::{AuthError, UserId, UserProfile};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Cheapest Web API call that every account may make; 403 = not on the app's list.
const PROBE_URL: &str = "https://api.spotify.com/v1/me";

pub struct LibrespotAuth {
    sessions: Arc<SessionManager>,
    tokens: Arc<TokenManager>,
    /// Sopstvena Web API aplikacija; `None` = Web API koristi token sesije.
    web_tokens: Option<Arc<TokenManager>>,
    /// Whether the Web API uses `web_tokens` (false after a 403 from the own app).
    use_web: AtomicBool,
    state: Mutex<AuthState>,
}

impl LibrespotAuth {
    pub(crate) fn new(
        sessions: Arc<SessionManager>,
        tokens: Arc<TokenManager>,
        web_tokens: Option<Arc<TokenManager>>,
    ) -> Self {
        Self {
            sessions,
            tokens,
            web_tokens,
            use_web: AtomicBool::new(false),
            state: Mutex::new(AuthState::LoggedOut),
        }
    }

    /// Logs in to the own Web API app and checks that this account may use it.
    /// Returns whether the Web API should use it; otherwise the playback token is used.
    async fn connect_web_api(&self, web: &TokenManager) -> Result<bool, AuthError> {
        if web.is_forbidden() {
            tracing::info!(
                "this account may not use Duckify's Web API app, using the playback token"
            );
            return Ok(false);
        }
        let token = web.obtain().await?;
        match probe(&token.access_token).await {
            Some(403) => {
                tracing::warn!(
                    "Web API app answered 403: the account is not on the app's user list; \
                     using the playback token (may hit 429 sooner)"
                );
                web.mark_forbidden().await;
                Ok(false)
            }
            status => {
                tracing::info!(?status, "Web API app checked");
                Ok(true)
            }
        }
    }

    fn set(&self, s: AuthState) {
        if let Ok(mut g) = self.state.lock() {
            *g = s;
        }
    }
}

impl AuthProvider for LibrespotAuth {
    fn state(&self) -> AuthState {
        self.state
            .lock()
            .map(|g| g.clone())
            .unwrap_or(AuthState::LoggedOut)
    }

    async fn login(&self) -> Result<UserProfile, AuthError> {
        self.set(AuthState::LoggingIn);
        let result = async {
            let token = self.tokens.obtain().await?;
            self.sessions.start(&token).await?;
            // "premium" pokriva i Student/Family/Duo. Ako podatak ne stigne na vreme,
            // ne odbijamo prijavu: puštanje će samo javiti grešku ako nalog nije Premium.
            let premium = match self.sessions.account_type(Duration::from_secs(3)).await {
                Some(t) if t == "premium" => true,
                Some(t) => {
                    tracing::warn!(account_type = %t, "account is not Premium");
                    return Err(AuthError::PremiumRequired);
                }
                None => {
                    tracing::warn!("account type not received, continuing");
                    true
                }
            };
            // Second browser consent only on the first login with the own app.
            let use_web = match &self.web_tokens {
                Some(web) => self.connect_web_api(web).await?,
                None => false,
            };
            self.use_web.store(use_web, Ordering::SeqCst);
            let id = self.sessions.username().unwrap_or_default();
            Ok(UserProfile {
                id: UserId::new(id),
                display_name: None,
                premium,
            })
        }
        .await;
        match &result {
            Ok(p) => self.set(AuthState::LoggedIn(p.clone())),
            Err(_) => {
                self.sessions.shutdown();
                self.set(AuthState::LoggedOut);
            }
        }
        result
    }

    async fn logout(&self) -> Result<(), AuthError> {
        self.sessions.shutdown();
        self.set(AuthState::LoggedOut);
        self.use_web.store(false, Ordering::SeqCst);
        if let Some(web) = &self.web_tokens {
            web.clear().await?;
        }
        self.tokens.clear().await
    }

    async fn access_token(&self) -> Result<AccessToken, AuthError> {
        let tokens = match &self.web_tokens {
            Some(web) if self.use_web.load(Ordering::SeqCst) => web,
            _ => &self.tokens,
        };
        tokens.valid().await.map(|t| to_access_token(&t))
    }
}

/// HTTP status of `GET /v1/me` with this token; `None` if the request failed.
async fn probe(access_token: &str) -> Option<u16> {
    let resp = reqwest::Client::new()
        .get(PROBE_URL)
        .bearer_auth(access_token)
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    match resp {
        Ok(r) => Some(r.status().as_u16()),
        Err(e) => {
            tracing::warn!(error = %e, "Web API check failed, keeping the app");
            None
        }
    }
}
