//! Ekran podešavanja.

use duckify_app::{AppState, SessionStatus};
use duckify_theme::Appearance;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsVm {
    pub account: String,
    pub logged_in: bool,
    pub busy: bool,
    pub premium: Option<bool>,
    pub device: String,
    pub appearance: Appearance,
}

impl SettingsVm {
    pub fn from_state(s: &AppState, appearance: Appearance) -> Self {
        let (account, logged_in, busy, premium) = match &s.session {
            SessionStatus::LoggedOut => ("Nisi prijavljen".to_string(), false, false, None),
            SessionStatus::LoggingIn => ("Prijavljivanje…".to_string(), false, true, None),
            SessionStatus::LoggedIn(u) => (
                u.display_name.clone().unwrap_or_else(|| u.id.to_string()),
                true,
                false,
                Some(u.premium),
            ),
            SessionStatus::Failed(e) => (format!("Prijava nije uspela: {e}"), false, false, None),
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
                .unwrap_or_else(|| "Podrazumevani izlaz".into()),
            appearance,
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
        let vm = SettingsVm::from_state(&s, Appearance::Dark);
        assert!(!vm.logged_in);
        assert_eq!(vm.device, "Podrazumevani izlaz");
        s.session = SessionStatus::LoggedIn(UserProfile {
            id: UserId::new("u1"),
            display_name: Some("Nikola".into()),
            premium: true,
        });
        let vm = SettingsVm::from_state(&s, Appearance::Light);
        assert!(vm.logged_in);
        assert_eq!(vm.account, "Nikola");
        assert_eq!(vm.premium, Some(true));
    }
}
