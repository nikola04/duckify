//! Where the login reports what happens on the way ([`AuthEvent`]).

use duckify_domain::ports::{AuthEvent, AuthObserver};
use std::sync::Mutex;
use tokio::sync::Notify;

#[derive(Default)]
pub(crate) struct Events {
    observer: Mutex<Option<AuthObserver>>,
    /// "Open the browser again" for the login that waits now.
    pub(crate) reopen: Notify,
}

impl Events {
    pub(crate) fn set(&self, observer: AuthObserver) {
        *self.observer.lock().unwrap_or_else(|e| e.into_inner()) = Some(observer);
    }

    pub(crate) fn emit(&self, event: AuthEvent) {
        let observer = self
            .observer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(f) = observer {
            f(event);
        }
    }
}
