//! `AuthProvider` nad librespot sesijom i OAuth tokenima.

use crate::events::Events;
use crate::session::SessionManager;
use crate::token::{to_access_token, TokenManager};
use duckify_domain::ports::{AccessToken, AuthObserver, AuthProvider, AuthState};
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
    events: Arc<Events>,
}

/// Undoes a login that did not finish: failed, or cancelled by dropping its future.
struct Unfinished<'a>(Option<&'a LibrespotAuth>);

impl Drop for Unfinished<'_> {
    fn drop(&mut self) {
        if let Some(auth) = self.0 {
            auth.sessions.shutdown();
            auth.set(AuthState::LoggedOut);
        }
    }
}

impl LibrespotAuth {
    pub(crate) fn new(
        sessions: Arc<SessionManager>,
        tokens: Arc<TokenManager>,
        web_tokens: Option<Arc<TokenManager>>,
        events: Arc<Events>,
    ) -> Self {
        Self {
            sessions,
            tokens,
            web_tokens,
            use_web: AtomicBool::new(false),
            state: Mutex::new(AuthState::LoggedOut),
            events,
        }
    }

    /// Logs in to the own Web API app and checks that this account may use it.
    /// Returns whether the Web API should use it; otherwise the playback token is used.
    async fn connect_web_api(
        &self,
        web: &TokenManager,
        playback_account: &str,
    ) -> Result<bool, AuthError> {
        if web.is_forbidden() {
            tracing::info!(
                "this account may not use Duckify's Web API app, using the playback token"
            );
            return Ok(false);
        }
        let token = web.obtain().await?;
        match probe(&token.access_token).await {
            Some((403, _)) => {
                tracing::warn!(
                    "Web API app answered 403: the account is not on the app's user list; \
                     using the playback token (may hit 429 sooner)"
                );
                web.mark_forbidden().await;
                Ok(false)
            }
            Some((status, Some(web_account)))
                if status < 400
                    && !playback_account.is_empty()
                    && web_account != playback_account =>
            {
                tracing::warn!(
                    "playback and Web API logins are different accounts; using the playback account for catalog requests"
                );
                Ok(false)
            }
            Some((status, Some(web_account)))
                if status < 400
                    && !playback_account.is_empty()
                    && web_account == playback_account =>
            {
                tracing::info!(status, account_match = true, "Web API app checked");
                Ok(true)
            }
            Some((status, _)) if status < 400 => {
                tracing::warn!(
                    status,
                    "Web API login succeeded, but account matching could not be checked"
                );
                Ok(true)
            }
            result => {
                let status = result.map(|(status, _)| status);
                tracing::info!(?status, "Web API app checked");
                Ok(true)
            }
        }
    }

    /// This account can't be used: without this, "try again" would silently take the
    /// same saved login instead of letting the user pick another account.
    async fn forget_rejected(&self) {
        if let Err(e) = self.forget().await {
            tracing::warn!(error = %e, "rejected login not removed");
        }
    }

    /// Forgets both logins, so the next one asks in the browser. Tries both even if
    /// one fails.
    async fn forget(&self) -> Result<(), AuthError> {
        self.use_web.store(false, Ordering::SeqCst);
        let web = match &self.web_tokens {
            Some(web) => web.clear().await,
            None => Ok(()),
        };
        self.tokens.clear().await.and(web)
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

    fn observe(&self, observer: AuthObserver) {
        self.events.set(observer);
    }

    fn reopen_browser(&self) {
        self.events.reopen.notify_waiters();
    }

    async fn login(&self) -> Result<UserProfile, AuthError> {
        self.set(AuthState::LoggingIn);
        let mut unfinished = Unfinished(Some(self));
        let result = async {
            let token = self.tokens.obtain().await?;
            if let Err(e) = self.sessions.start(&token).await {
                if matches!(
                    e,
                    AuthError::InvalidCredentials | AuthError::PremiumRequired
                ) {
                    self.forget_rejected().await;
                }
                return Err(e);
            }
            // "premium" pokriva i Student/Family/Duo. Ako podatak ne stigne na vreme,
            // ne odbijamo prijavu: puštanje će samo javiti grešku ako nalog nije Premium.
            let premium = match self.sessions.account_type(Duration::from_secs(3)).await {
                Some(t) if t == "premium" => {
                    tracing::info!(account_type = %t, "Spotify playback account type received");
                    true
                }
                Some(t) => {
                    tracing::warn!(account_type = %t, "account is not Premium");
                    self.forget_rejected().await;
                    return Err(AuthError::PremiumRequired);
                }
                None => {
                    tracing::warn!(
                        "Spotify playback account type was not received within 3 seconds"
                    );
                    true
                }
            };
            // Second browser consent only on the first login with the own app.
            let playback_account = self.sessions.username().unwrap_or_default();
            let use_web = match &self.web_tokens {
                Some(web) => self.connect_web_api(web, &playback_account).await?,
                None => false,
            };
            self.use_web.store(use_web, Ordering::SeqCst);
            let id = playback_account;
            Ok(UserProfile {
                id: UserId::new(id),
                display_name: None,
                premium,
            })
        }
        .await;
        if let Ok(p) = &result {
            unfinished.0 = None;
            self.set(AuthState::LoggedIn(p.clone()));
        }
        result
    }

    async fn logout(&self) -> Result<(), AuthError> {
        self.sessions.shutdown();
        self.set(AuthState::LoggedOut);
        self.forget().await
    }

    async fn access_token(&self) -> Result<AccessToken, AuthError> {
        let tokens = match &self.web_tokens {
            Some(web) if self.use_web.load(Ordering::SeqCst) => web,
            _ => &self.tokens,
        };
        tokens.valid().await.map(|t| to_access_token(&t))
    }
}

/// HTTP status and, when available, account ID from `GET /v1/me`.
async fn probe(access_token: &str) -> Option<(u16, Option<String>)> {
    let resp = reqwest::Client::new()
        .get(PROBE_URL)
        .bearer_auth(access_token)
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    match resp {
        Ok(r) => {
            let status = r.status().as_u16();
            let account_id = if (200..300).contains(&status) {
                r.bytes()
                    .await
                    .ok()
                    .and_then(|body| serde_json::from_slice::<serde_json::Value>(&body).ok())
                    .and_then(|body| body.get("id")?.as_str().map(str::to_owned))
            } else {
                None
            };
            Some((status, account_id))
        }
        Err(e) => {
            tracing::warn!(error = %e, "Web API check failed, keeping the app");
            None
        }
    }
}
