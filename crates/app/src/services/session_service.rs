//! Prijava i odjava.

use crate::bus::EventBus;
use crate::store::{Action, SessionStatus};
use duckify_domain::ports::{AuthEvent, AuthProvider};
use duckify_domain::AuthError;
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionRequest {
    Login,
    /// Stops the login in progress.
    CancelLogin,
    /// Opens the login page again while the login waits for it.
    ReopenBrowser,
    Logout,
}

/// Clears caches the app can't see. After a logout it runs before the state changes.
pub type ClearHook = Arc<dyn Fn() + Send + Sync>;

pub struct SessionService<A: AuthProvider> {
    inbox: mpsc::UnboundedReceiver<SessionRequest>,
    auth: Arc<A>,
    bus: EventBus,
    events: mpsc::UnboundedReceiver<AuthEvent>,
    clear_api_cache: Option<ClearHook>,
    logged_in: bool,
}

impl<A: AuthProvider + 'static> SessionService<A> {
    pub fn new(
        inbox: mpsc::UnboundedReceiver<SessionRequest>,
        auth: Arc<A>,
        bus: EventBus,
        clear_api_cache: Option<ClearHook>,
    ) -> Self {
        let (tx, events) = mpsc::unbounded_channel();
        auth.observe(Arc::new(move |e| {
            let _ = tx.send(e);
        }));
        Self {
            inbox,
            auth,
            bus,
            events,
            clear_api_cache,
            logged_in: false,
        }
    }

    pub async fn run(mut self) {
        loop {
            tokio::select! {
                req = self.inbox.recv() => match req {
                    Some(SessionRequest::Login) => self.login().await,
                    Some(SessionRequest::Logout) => self.logout().await,
                    // The login ended just before the click.
                    Some(SessionRequest::CancelLogin | SessionRequest::ReopenBrowser) => {}
                    None => break,
                },
                Some(e) = self.events.recv() => self.outside_login(e),
            }
        }
    }

    fn status(&self, s: SessionStatus) {
        self.bus.publish(Action::Session(s));
    }

    /// Events outside a login; leftovers of an ended one say nothing any more.
    fn outside_login(&mut self, e: AuthEvent) {
        match e {
            AuthEvent::NotSaved => self.not_saved(),
            AuthEvent::Expired if self.logged_in => {
                self.logged_in = false;
                self.status(SessionStatus::Failed(AuthError::Expired));
            }
            AuthEvent::Expired | AuthEvent::Browser(_) | AuthEvent::BrowserDone => {}
        }
    }

    fn not_saved(&self) {
        self.bus
            .publish(Action::Notice(duckify_i18n::t("notice.login_not_saved")));
    }

    /// Logs in while still listening, so the login can be cancelled at any moment.
    /// Another `Login` meanwhile (a second click) changes nothing.
    async fn login(&mut self) {
        self.logged_in = false;
        self.status(SessionStatus::LoggingIn(None));
        let auth = self.auth.clone();
        let mut login = Box::pin(auth.login());
        let end = loop {
            tokio::select! {
                r = &mut login => break Ok(r),
                Some(e) = self.events.recv() => match e {
                    AuthEvent::Browser(p) => self.status(SessionStatus::LoggingIn(Some(p))),
                    AuthEvent::BrowserDone => self.status(SessionStatus::LoggingIn(None)),
                    AuthEvent::NotSaved => self.not_saved(),
                    AuthEvent::Expired => {}
                },
                req = self.inbox.recv() => match req {
                    Some(SessionRequest::Login) => {}
                    Some(SessionRequest::ReopenBrowser) => self.auth.reopen_browser(),
                    Some(r @ (SessionRequest::CancelLogin | SessionRequest::Logout)) => {
                        break Err(r)
                    }
                    None => return,
                },
            }
        };
        // Dropping it stops the login and frees the local port.
        drop(login);
        match end {
            Ok(Ok(profile)) => {
                self.logged_in = true;
                self.status(SessionStatus::LoggedIn(profile));
            }
            Ok(Err(AuthError::Cancelled)) => self.status(SessionStatus::LoggedOut),
            Ok(Err(e)) => self.status(SessionStatus::Failed(e)),
            Err(SessionRequest::Logout) => self.logout().await,
            Err(_) => self.status(SessionStatus::LoggedOut),
        }
    }

    async fn logout(&mut self) {
        self.logged_in = false;
        self.status(SessionStatus::LoggingOut);
        let r = self.auth.logout().await;
        if let Some(f) = &self.clear_api_cache {
            f();
        }
        self.bus.publish(Action::SignedOut);
        self.status(match r {
            Ok(()) => SessionStatus::LoggedOut,
            Err(e) => SessionStatus::LogoutFailed(e.to_string()),
        });
    }
}
