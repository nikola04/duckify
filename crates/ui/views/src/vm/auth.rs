//! Login and logout dialogs: which one is due and what it says.

use duckify_app::{AppState, SessionStatus};
use duckify_domain::AuthError;
use duckify_i18n::{t, tf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthDialog {
    /// The login waits for the user in the browser.
    Browser,
    Failed,
    /// "Log out?", asked before anything happens.
    ConfirmLogout,
    LogoutFailed,
}

impl AuthDialog {
    /// The dialog a new session status calls for.
    pub fn for_status(s: &SessionStatus) -> Option<Self> {
        match s {
            SessionStatus::LoggingIn(Some(_)) => Some(Self::Browser),
            SessionStatus::Failed(_) => Some(Self::Failed),
            SessionStatus::LogoutFailed(_) => Some(Self::LogoutFailed),
            SessionStatus::LoggedOut
            | SessionStatus::LoggingIn(None)
            | SessionStatus::LoggedIn(_)
            | SessionStatus::LoggingOut => None,
        }
    }
}

/// What a dialog button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthAction {
    Login,
    CancelLogin,
    ReopenBrowser,
    CopyLink(String),
    Logout,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthTone {
    Waiting,
    Warning,
    Question,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthDialogVm {
    pub tone: AuthTone,
    pub title: String,
    pub text: String,
    /// Also what Escape does.
    pub cancel: (String, AuthAction),
    pub extra: Option<(String, AuthAction)>,
    /// Also what Enter does.
    pub primary: (String, AuthAction),
}

impl AuthDialogVm {
    /// `None` when the session has moved on from what `dialog` is about.
    pub fn from_state(dialog: AuthDialog, s: &AppState, link_copied: bool) -> Option<Self> {
        Some(match (dialog, &s.session) {
            (AuthDialog::Browser, SessionStatus::LoggingIn(Some(p))) => {
                let (tone, title, text) = if p.open_failed {
                    (AuthTone::Warning, "auth.no_browser", "auth.no_browser_hint")
                } else if p.second_step {
                    (AuthTone::Waiting, "auth.second", "auth.second_hint")
                } else {
                    (AuthTone::Waiting, "auth.browser", "auth.browser_hint")
                };
                Self {
                    tone,
                    title: t(title),
                    text: t(text),
                    cancel: (t("auth.cancel"), AuthAction::CancelLogin),
                    extra: Some((
                        t(if link_copied {
                            "auth.link_copied"
                        } else {
                            "auth.copy_link"
                        }),
                        AuthAction::CopyLink(p.url.clone()),
                    )),
                    primary: (
                        t(if p.open_failed {
                            "auth.retry"
                        } else {
                            "auth.open_again"
                        }),
                        AuthAction::ReopenBrowser,
                    ),
                }
            }
            (AuthDialog::Failed, SessionStatus::Failed(e)) => Self {
                tone: AuthTone::Warning,
                title: failure_title(e),
                text: failure_text(e),
                cancel: (t("auth.close"), AuthAction::Close),
                extra: None,
                primary: (retry_label(e), AuthAction::Login),
            },
            (AuthDialog::ConfirmLogout, SessionStatus::LoggedIn(_)) => Self {
                tone: AuthTone::Question,
                title: t("auth.logout_confirm"),
                text: t(if s.playback.is_playing() {
                    "auth.logout_confirm_playing"
                } else {
                    "auth.logout_confirm_hint"
                }),
                cancel: (t("auth.cancel"), AuthAction::Close),
                extra: None,
                primary: (t("settings.logout"), AuthAction::Logout),
            },
            (AuthDialog::LogoutFailed, SessionStatus::LogoutFailed(e)) => Self {
                tone: AuthTone::Warning,
                title: t("auth.logout_failed"),
                text: tf("auth.logout_failed_hint", &[("error", e)]),
                cancel: (t("auth.close"), AuthAction::Close),
                extra: None,
                primary: (t("auth.retry"), AuthAction::Logout),
            },
            _ => return None,
        })
    }
}

/// One line about a failed login (dialog title and the account row in Settings).
pub fn failure_title(e: &AuthError) -> String {
    t(match e {
        AuthError::Denied => "auth.denied",
        AuthError::TimedOut => "auth.timed_out",
        AuthError::PortBusy(_) => "auth.port_busy",
        AuthError::Expired => "auth.expired",
        AuthError::PremiumRequired => "auth.premium",
        AuthError::Network(_) => "auth.offline",
        AuthError::Cancelled | AuthError::InvalidCredentials | AuthError::Other(_) => "auth.failed",
    })
}

fn failure_text(e: &AuthError) -> String {
    match e {
        AuthError::Denied => t("auth.denied_hint"),
        AuthError::TimedOut => t("auth.timed_out_hint"),
        AuthError::PortBusy(port) => tf("auth.port_busy_hint", &[("port", port)]),
        AuthError::Expired => t("auth.expired_hint"),
        AuthError::PremiumRequired => t("auth.premium_hint"),
        AuthError::Network(_) => t("auth.offline_hint"),
        AuthError::Cancelled | AuthError::InvalidCredentials => t("auth.rejected_hint"),
        AuthError::Other(e) => tf("auth.failed_hint", &[("error", e)]),
    }
}

/// Label of the button that logs in again after `e`.
pub fn retry_label(e: &AuthError) -> String {
    t(match e {
        AuthError::PremiumRequired => "auth.other_account",
        AuthError::Expired => "settings.login",
        _ => "auth.retry",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::ports::BrowserPrompt;
    use duckify_domain::{UserId, UserProfile};

    fn state(session: SessionStatus) -> AppState {
        AppState {
            session,
            ..AppState::default()
        }
    }

    fn vm(session: SessionStatus) -> AuthDialogVm {
        let d = AuthDialog::for_status(&session).expect("has a dialog");
        AuthDialogVm::from_state(d, &state(session), false).expect("dialog fits its status")
    }

    #[test]
    fn every_failure_explains_itself_and_offers_login() {
        let all = [
            AuthError::Cancelled,
            AuthError::Denied,
            AuthError::TimedOut,
            AuthError::PortBusy(8898),
            AuthError::Expired,
            AuthError::InvalidCredentials,
            AuthError::PremiumRequired,
            AuthError::Network("dns".into()),
            AuthError::Other("odd".into()),
        ];
        for e in all {
            let v = vm(SessionStatus::Failed(e));
            assert_eq!(v.primary.1, AuthAction::Login);
            assert_eq!(v.cancel.1, AuthAction::Close);
            // A missing translation comes back as its key.
            for s in [&v.title, &v.text, &v.primary.0] {
                assert!(!s.starts_with("auth.") && !s.contains('{'), "{s}");
            }
        }
    }

    #[test]
    fn waiting_dialog_offers_the_link_and_a_way_out() {
        let prompt = |open_failed| {
            vm(SessionStatus::LoggingIn(Some(BrowserPrompt {
                url: "http://x".into(),
                open_failed,
                second_step: false,
            })))
        };
        let v = prompt(false);
        assert_eq!(v.tone, AuthTone::Waiting);
        assert_eq!(v.cancel.1, AuthAction::CancelLogin);
        assert_eq!(v.primary.1, AuthAction::ReopenBrowser);
        assert_eq!(v.extra.unwrap().1, AuthAction::CopyLink("http://x".into()));
        assert_eq!(prompt(true).tone, AuthTone::Warning);
    }

    #[test]
    fn dialogs_close_when_the_session_moves_on() {
        let user = SessionStatus::LoggedIn(UserProfile {
            id: UserId::new("u"),
            display_name: None,
            premium: true,
        });
        assert_eq!(AuthDialog::for_status(&user), None);
        let s = state(user);
        assert!(AuthDialogVm::from_state(AuthDialog::ConfirmLogout, &s, false).is_some());
        assert!(AuthDialogVm::from_state(AuthDialog::Browser, &s, false).is_none());
        let s = state(SessionStatus::LoggingOut);
        assert!(AuthDialogVm::from_state(AuthDialog::ConfirmLogout, &s, false).is_none());
    }
}
