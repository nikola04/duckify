//! Guide through the setup of Soloist: which dialog is due and what it says.

use crate::EngineStatus;
use duckify_i18n::{t, tf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupDialog {
    /// "Restart?", asked when the setup is still to be done after it.
    Restart,
    NeedsKey,
    /// Has to be picked in a Spotify app, under this name.
    Pair(String),
    Paired,
}

/// What a dialog button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupAction {
    Restart,
    OpenSettings,
    OpenSpotify,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupDialogVm {
    /// Goes on by itself once the user has done their part elsewhere.
    pub waiting: bool,
    pub done: bool,
    pub title: String,
    pub text: String,
    /// Also what Escape does.
    pub cancel: Option<(String, SetupAction)>,
    /// Also what Enter does.
    pub primary: (String, SetupAction),
}

impl From<&SetupDialog> for SetupDialogVm {
    fn from(d: &SetupDialog) -> Self {
        let later = || Some((t("setup.later"), SetupAction::Close));
        let (title, text, cancel, primary) = match d {
            SetupDialog::Restart => (
                "setup.restart",
                t("setup.restart_hint"),
                later(),
                ("engine.restart", SetupAction::Restart),
            ),
            SetupDialog::NeedsKey => (
                "setup.key",
                t("setup.key_hint"),
                later(),
                ("setup.open_settings", SetupAction::OpenSettings),
            ),
            SetupDialog::Pair(name) => (
                "setup.pair",
                tf("setup.pair_hint", &[("name", name)]),
                later(),
                ("setup.open_spotify", SetupAction::OpenSpotify),
            ),
            SetupDialog::Paired => (
                "setup.paired",
                t("setup.paired_hint"),
                None,
                ("setup.done", SetupAction::Close),
            ),
        };
        Self {
            waiting: matches!(d, SetupDialog::Pair(_)),
            done: *d == SetupDialog::Paired,
            title: t(title),
            text,
            cancel,
            primary: (t(primary.0), primary.1),
        }
    }
}

/// Follows Soloist's status in this run. Each step is asked for once, so a dialog
/// that the user closed does not come back.
#[derive(Debug, Default)]
pub struct SoloistSetup {
    dialog: Option<SetupDialog>,
    key_asked: bool,
    pair_asked: bool,
}

impl SoloistSetup {
    pub fn dialog(&self) -> Option<&SetupDialog> {
        self.dialog.as_ref()
    }

    pub fn ask_restart(&mut self) {
        self.dialog = Some(SetupDialog::Restart);
    }

    pub fn close(&mut self) {
        self.dialog = None;
    }

    /// Takes the current status. `true` = the user was sent to Spotify and is done
    /// there, so the window should come back to the front.
    pub fn status(&mut self, status: &EngineStatus) -> bool {
        match status {
            EngineStatus::NeedsKey => {
                if !std::mem::replace(&mut self.key_asked, true) {
                    self.dialog = Some(SetupDialog::NeedsKey);
                }
            }
            // Asked for by `still_pairing`.
            EngineStatus::Pairing(_) => {}
            EngineStatus::Ready => {
                let sent = matches!(self.dialog, Some(SetupDialog::Pair(_)));
                self.dialog = std::mem::take(&mut self.pair_asked).then_some(SetupDialog::Paired);
                return sent;
            }
            EngineStatus::Downloading | EngineStatus::Starting | EngineStatus::Failed(_) => {
                match self.dialog {
                    // Not closed by the user: it is due again when Soloist is back.
                    Some(SetupDialog::Pair(_)) => {
                        self.dialog = None;
                        self.pair_asked = false;
                    }
                    Some(SetupDialog::NeedsKey) => self.dialog = None,
                    _ => {}
                }
            }
        }
        false
    }

    /// Soloist has been waiting to be paired for a while.
    pub fn still_pairing(&mut self, name: &str) {
        if !std::mem::replace(&mut self.pair_asked, true) {
            self.dialog = Some(SetupDialog::Pair(name.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> SetupDialog {
        SetupDialog::Pair("Duckify".into())
    }

    #[test]
    fn leads_from_the_key_to_the_pairing() {
        let mut s = SoloistSetup::default();
        s.status(&EngineStatus::NeedsKey);
        assert_eq!(s.dialog(), Some(&SetupDialog::NeedsKey));
        s.close();
        s.status(&EngineStatus::NeedsKey);
        assert_eq!(s.dialog(), None, "asked once");
        s.status(&EngineStatus::Downloading);
        s.status(&EngineStatus::Starting);
        s.still_pairing("Duckify");
        assert_eq!(s.dialog(), Some(&pair()));
        assert!(s.status(&EngineStatus::Ready));
        assert_eq!(s.dialog(), Some(&SetupDialog::Paired));
    }

    #[test]
    fn says_nothing_when_soloist_was_paired_before() {
        let mut s = SoloistSetup::default();
        s.status(&EngineStatus::Starting);
        s.status(&EngineStatus::Pairing("Duckify".into()));
        assert!(!s.status(&EngineStatus::Ready));
        assert_eq!(s.dialog(), None);
    }

    #[test]
    fn paired_is_said_also_after_the_dialog_was_closed() {
        let mut s = SoloistSetup::default();
        s.still_pairing("Duckify");
        s.close();
        s.still_pairing("Duckify");
        assert_eq!(s.dialog(), None, "asked once");
        assert!(!s.status(&EngineStatus::Ready), "does not take the focus");
        assert_eq!(s.dialog(), Some(&SetupDialog::Paired));
    }

    #[test]
    fn pairing_is_asked_again_after_soloist_started_over() {
        let mut s = SoloistSetup::default();
        s.still_pairing("Duckify");
        s.status(&EngineStatus::Failed("x".into()));
        assert_eq!(s.dialog(), None);
        s.still_pairing("Duckify");
        assert_eq!(s.dialog(), Some(&pair()));
    }

    #[test]
    fn every_dialog_has_its_words() {
        for d in [
            SetupDialog::Restart,
            SetupDialog::NeedsKey,
            pair(),
            SetupDialog::Paired,
        ] {
            let v = SetupDialogVm::from(&d);
            // A missing translation comes back as its key.
            for s in [&v.title, &v.text, &v.primary.0] {
                assert!(!s.starts_with("setup.") && !s.contains('{'), "{s}");
            }
        }
    }
}
