//! Ekran podešavanja.

use super::auth::{failure_title, retry_label};
use duckify_app::{AppState, SessionStatus};
use duckify_i18n::t;
use duckify_theme::{AccentPalette, Appearance};

/// What the account row offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountAction {
    LogIn,
    /// Logging in; can be cancelled.
    Cancel,
    LogOut,
    /// Logging out; nothing to click.
    Wait,
    /// The login failed: button that starts it again, with this label.
    RetryLogin(String),
    /// Logged out, but the saved login is still there.
    RetryLogout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsVm {
    pub account: String,
    pub action: AccountAction,
    pub premium: Option<bool>,
    pub device: String,
    pub appearance: Appearance,
    pub accent_palette: AccentPalette,
}

impl SettingsVm {
    pub fn from_state(s: &AppState, appearance: Appearance, accent_palette: AccentPalette) -> Self {
        let (account, action, premium) = match &s.session {
            SessionStatus::LoggedOut => (t("settings.logged_out"), AccountAction::LogIn, None),
            SessionStatus::LoggingIn(browser) => (
                t(if browser.is_some() {
                    "settings.waiting_browser"
                } else {
                    "settings.logging_in"
                }),
                AccountAction::Cancel,
                None,
            ),
            SessionStatus::LoggedIn(u) => (
                u.display_name.clone().unwrap_or_else(|| u.id.to_string()),
                AccountAction::LogOut,
                Some(u.premium),
            ),
            SessionStatus::Failed(e) => (
                failure_title(e),
                AccountAction::RetryLogin(retry_label(e)),
                None,
            ),
            SessionStatus::LoggingOut => (t("settings.logging_out"), AccountAction::Wait, None),
            SessionStatus::LogoutFailed(_) => {
                (t("auth.logout_failed"), AccountAction::RetryLogout, None)
            }
        };
        Self {
            account,
            action,
            premium,
            device: s
                .playback
                .device
                .clone()
                .unwrap_or_else(|| t("settings.default_output")),
            appearance,
            accent_palette,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::{UserId, UserProfile};

    #[test]
    fn session_labels() {
        let mut s = AppState::default();
        let vm = SettingsVm::from_state(&s, Appearance::Dark, AccentPalette::Indigo);
        assert_eq!(vm.action, AccountAction::LogIn);
        assert_eq!(vm.device, t("settings.default_output"));
        s.session = SessionStatus::LoggedIn(UserProfile {
            id: UserId::new("u1"),
            display_name: Some("Nikola".into()),
            premium: true,
        });
        let vm = SettingsVm::from_state(&s, Appearance::Light, AccentPalette::Green);
        assert_eq!(vm.action, AccountAction::LogOut);
        assert_eq!(vm.account, "Nikola");
        assert_eq!(vm.premium, Some(true));
    }
}
