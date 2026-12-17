//! `AuthProvider` nad librespot sesijom i OAuth tokenima.

use crate::session::SessionManager;
use crate::token::{to_access_token, TokenManager};
use duckify_domain::ports::{AccessToken, AuthProvider, AuthState};
use duckify_domain::{AuthError, UserId, UserProfile};
use std::sync::{Arc, Mutex};

pub struct LibrespotAuth {
    sessions: Arc<SessionManager>,
    tokens: Arc<TokenManager>,
    state: Mutex<AuthState>,
}

impl LibrespotAuth {
    pub(crate) fn new(sessions: Arc<SessionManager>, tokens: Arc<TokenManager>) -> Self {
        Self {
            sessions,
            tokens,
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
            let premium = self.sessions.is_premium();
            if !premium {
                return Err(AuthError::PremiumRequired);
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
        self.tokens.clear().await
    }

    async fn access_token(&self) -> Result<AccessToken, AuthError> {
        self.tokens.valid().await.map(|t| to_access_token(&t))
    }
}
