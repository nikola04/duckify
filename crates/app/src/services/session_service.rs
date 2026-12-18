//! Prijava i odjava.

use crate::bus::EventBus;
use crate::store::{Action, SessionStatus};
use duckify_domain::ports::AuthProvider;
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionRequest {
    Login,
    Logout,
}

pub struct SessionService<A: AuthProvider> {
    inbox: mpsc::UnboundedReceiver<SessionRequest>,
    auth: Arc<A>,
    bus: EventBus,
}

impl<A: AuthProvider + 'static> SessionService<A> {
    pub fn new(
        inbox: mpsc::UnboundedReceiver<SessionRequest>,
        auth: Arc<A>,
        bus: EventBus,
    ) -> Self {
        Self { inbox, auth, bus }
    }

    pub async fn run(mut self) {
        while let Some(req) = self.inbox.recv().await {
            match req {
                SessionRequest::Login => {
                    self.bus.publish(Action::Session(SessionStatus::LoggingIn));
                    let status = match self.auth.login().await {
                        Ok(profile) => SessionStatus::LoggedIn(profile),
                        Err(e) => SessionStatus::Failed(e.to_string()),
                    };
                    self.bus.publish(Action::Session(status));
                }
                SessionRequest::Logout => {
                    if let Err(e) = self.auth.logout().await {
                        self.bus.publish(Action::Notice(duckify_i18n::tf(
                            "notice.logout_failed",
                            &[("error", &e)],
                        )));
                    }
                    self.bus.publish(Action::Session(SessionStatus::LoggedOut));
                }
            }
        }
    }
}
