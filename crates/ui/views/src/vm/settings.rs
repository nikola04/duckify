//! Ekran podešavanja.

use duckify_app::{AppState, SessionStatus};
use duckify_i18n::{t, tf};
use duckify_theme::{AccentPalette, Appearance};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsVm {
    pub account: String,
    pub logged_in: bool,
    pub busy: bool,
    pub premium: Option<bool>,
    pub device: String,
    pub appearance: Appearance,
    pub accent_palette: AccentPalette,
}

impl SettingsVm {
    pub fn from_state(s: &AppState, appearance: Appearance, accent_palette: AccentPalette) -> Self {
        let (account, logged_in, busy, premium) = match &s.session {
            SessionStatus::LoggedOut => (t("settings.logged_out"), false, false, None),
            SessionStatus::LoggingIn => (t("settings.logging_in"), false, true, None),
            SessionStatus::LoggedIn(u) => (
                u.display_name.clone().unwrap_or_else(|| u.id.to_string()),
                true,
                false,
                Some(u.premium),
            ),
            SessionStatus::Failed(e) => (
                tf("settings.login_failed", &[("error", e)]),
                false,
                false,
                None,
            ),
        };
        Self {
            account,
            logged_in,
            busy,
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
        assert!(!vm.logged_in);
        assert_eq!(vm.device, t("settings.default_output"));
        s.session = SessionStatus::LoggedIn(UserProfile {
            id: UserId::new("u1"),
            display_name: Some("Nikola".into()),
            premium: true,
        });
        let vm = SettingsVm::from_state(&s, Appearance::Light, AccentPalette::Green);
        assert!(vm.logged_in);
        assert_eq!(vm.account, "Nikola");
        assert_eq!(vm.premium, Some(true));
    }
}
