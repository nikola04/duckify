//! `AuthProvider` nad librespot sesijom i OAuth tokenima.

use crate::session::SessionManager;
use crate::token::{to_access_token, TokenManager};
use duckify_domain::ports::{AccessToken, AuthProvider, AuthState};
use duckify_domain::{AuthError, UserId, UserProfile};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct LibrespotAuth {
    sessions: Arc<SessionManager>,
    tokens: Arc<TokenManager>,
    /// Sopstvena Web API aplikacija; `None` = Web API koristi token sesije.
    web_tokens: Option<Arc<TokenManager>>,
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
            state: Mutex::new(AuthState::LoggedOut),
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
            // Druga saglasnost u pregledaču samo pri prvoj prijavi sa sopstvenim ID-jem.
            if let Some(web) = &self.web_tokens {
                web.obtain().await?;
            }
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
        if let Some(web) = &self.web_tokens {
            web.clear().await?;
        }
        self.tokens.clear().await
    }

    async fn access_token(&self) -> Result<AccessToken, AuthError> {
        let tokens = self.web_tokens.as_ref().unwrap_or(&self.tokens);
        tokens.valid().await.map(|t| to_access_token(&t))
    }
}
