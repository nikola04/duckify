//! Prijava korisnika.

use crate::{AuthError, UserProfile};
use std::future::Future;
use std::sync::Arc;
use std::time::SystemTime;

/// Kratkotrajni pristupni token za Web API.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessToken {
    pub value: String,
    pub expires_at: SystemTime,
}

impl AccessToken {
    pub fn is_expired(&self, now: SystemTime) -> bool {
        now >= self.expires_at
    }
}

impl std::fmt::Debug for AccessToken {
    // Token se nikad ne loguje.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccessToken")
            .field("value", &"***")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthState {
    LoggedOut,
    LoggingIn,
    LoggedIn(UserProfile),
}

/// The login page waiting for the user in the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserPrompt {
    /// Address of the page, for opening it by hand.
    pub url: String,
    /// The system could not open the browser; the login still waits for the page.
    pub open_failed: bool,
    /// Second consent of one login (own Web API app), so the user knows why the
    /// browser opened again.
    pub second_step: bool,
}

/// What happens outside a direct answer to `login` / `logout`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthEvent {
    /// The login waits for the user in the browser (sent again when it changes).
    Browser(BrowserPrompt),
    /// The browser part is done; the login goes on without the user.
    BrowserDone,
    /// The login works but could not be saved, so it ends with this run.
    NotSaved,
    /// Spotify rejected the login while it was in use.
    Expired,
}

pub type AuthObserver = Arc<dyn Fn(AuthEvent) + Send + Sync>;

pub trait AuthProvider: Send + Sync {
    /// Trenutno stanje (bez mreže).
    fn state(&self) -> AuthState;

    /// Where to report [`AuthEvent`]s. Providers without a browser step may ignore it.
    fn observe(&self, _observer: AuthObserver) {}

    /// Opens the page of the login in progress again (does nothing without one).
    fn reopen_browser(&self) {}

    /// Prijava: prvo pokušava sačuvane kredencijale, pa interaktivni OAuth.
    /// Dropping the future cancels the login.
    fn login(&self) -> impl Future<Output = Result<UserProfile, AuthError>> + Send;

    /// Odjava i brisanje sačuvanih kredencijala.
    fn logout(&self) -> impl Future<Output = Result<(), AuthError>> + Send;

    /// Važeći token za Web API (osvežava ga ako je istekao).
    fn access_token(&self) -> impl Future<Output = Result<AccessToken, AuthError>> + Send;
}

/// Deljenje jednog provajdera između više adaptera (npr. Web API i aplikacija).
impl<T: AuthProvider> AuthProvider for Arc<T> {
    fn state(&self) -> AuthState {
        (**self).state()
    }

    fn observe(&self, observer: AuthObserver) {
        (**self).observe(observer)
    }

    fn reopen_browser(&self) {
        (**self).reopen_browser()
    }

    fn login(&self) -> impl Future<Output = Result<UserProfile, AuthError>> + Send {
        (**self).login()
    }

    fn logout(&self) -> impl Future<Output = Result<(), AuthError>> + Send {
        (**self).logout()
    }

    fn access_token(&self) -> impl Future<Output = Result<AccessToken, AuthError>> + Send {
        (**self).access_token()
    }
}
