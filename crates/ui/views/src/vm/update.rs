//! New version of Duckify: when the user is asked about it, and what the dialog says.

use crate::{NewVersion, UpdateStatus};
use duckify_i18n::{t, tf};

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateAction {
    Install,
    /// Opens the page of the release.
    OpenPage,
    CancelDownload,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateDialogVm {
    pub waiting: bool,
    pub title: String,
    pub text: String,
    /// Also what Escape does.
    pub cancel: Option<(String, UpdateAction)>,
    /// Also what Enter does.
    pub primary: Option<(String, UpdateAction)>,
}

/// Remembers which version the user does not want now, so each is asked for once.
#[derive(Debug, Default)]
pub struct UpdatePrompt {
    closed: Option<String>,
}

impl UpdatePrompt {
    pub fn close(&mut self, status: &UpdateStatus) {
        if let UpdateStatus::Available(v) | UpdateStatus::Failed(v) = status {
            self.closed = Some(v.version.clone());
        }
    }

    pub fn open(&mut self) {
        self.closed = None;
    }

    pub fn dialog(&self, status: &UpdateStatus) -> Option<UpdateDialogVm> {
        let asks = |v: &NewVersion| self.closed.as_ref() != Some(&v.version);
        let button = |key: &str, action| Some((t(key), action));
        let page = || button("update.open_page", UpdateAction::OpenPage);
        let text = |key: &str, v: &NewVersion| tf(key, &[("version", &v.version)]);
        let (waiting, title, text, cancel, primary) = match status {
            UpdateStatus::Available(v) if asks(v) => {
                let (hint, primary) = if v.automatic {
                    let install = button("update.install", UpdateAction::Install);
                    ("update.available_hint", install)
                } else {
                    ("update.manual_hint", page())
                };
                let later = button("setup.later", UpdateAction::Close);
                (false, "update.available", text(hint, v), later, primary)
            }
            UpdateStatus::Downloading(_, percent) => (
                true,
                "update.downloading",
                tf("update.downloading_hint", &[("percent", percent)]),
                button("update.cancel", UpdateAction::CancelDownload),
                None,
            ),
            UpdateStatus::Installing(_) | UpdateStatus::Installed => (
                true,
                "update.installing",
                t("update.installing_hint"),
                None,
                None,
            ),
            UpdateStatus::Failed(v) if asks(v) => (
                false,
                "update.failed",
                text("update.failed_hint", v),
                button("setup.later", UpdateAction::Close),
                page(),
            ),
            _ => return None,
        };
        Some(UpdateDialogVm {
            waiting,
            title: t(title),
            text,
            cancel,
            primary,
        })
    }
}

/// What Settings says about new versions, and its button.
pub fn update_line(status: &UpdateStatus) -> (String, Option<(String, UpdateLine)>) {
    let check = Some((t("update.check"), UpdateLine::Check));
    match status {
        UpdateStatus::Unknown => (
            tf("about.version", &[("version", &env!("CARGO_PKG_VERSION"))]),
            check,
        ),
        UpdateStatus::Checking => (t("update.checking"), None),
        UpdateStatus::UpToDate => (t("update.up_to_date"), check),
        UpdateStatus::CheckFailed => (t("update.check_failed"), check),
        UpdateStatus::Available(v) | UpdateStatus::Failed(v) => (
            tf("update.found", &[("version", &v.version)]),
            Some((t("update.show"), UpdateLine::Show)),
        ),
        UpdateStatus::Downloading(..) => (t("update.downloading"), None),
        UpdateStatus::Installing(_) | UpdateStatus::Installed => (t("update.installing"), None),
    }
}

/// What the button in Settings does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateLine {
    Check,
    /// Opens the dialog that was closed.
    Show,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(version: &str, automatic: bool) -> NewVersion {
        NewVersion {
            version: version.into(),
            page: String::new(),
            automatic,
        }
    }

    #[test]
    fn asks_once_for_each_version() {
        let mut p = UpdatePrompt::default();
        let found = UpdateStatus::Available(new("1.1.0", true));
        let primary = |d: Option<UpdateDialogVm>| d.unwrap().primary.unwrap().1;
        assert_eq!(primary(p.dialog(&found)), UpdateAction::Install);
        p.close(&found);
        assert_eq!(p.dialog(&found), None);
        assert!(p
            .dialog(&UpdateStatus::Available(new("1.2.0", true)))
            .is_some());
        p.open();
        assert!(p.dialog(&found).is_some(), "asked for in Settings");
    }

    #[test]
    fn offers_the_page_when_it_cannot_install() {
        let p = UpdatePrompt::default();
        for status in [
            UpdateStatus::Available(new("1.1.0", false)),
            UpdateStatus::Failed(new("1.1.0", true)),
        ] {
            let primary = p.dialog(&status).unwrap().primary.unwrap();
            assert_eq!(primary.1, UpdateAction::OpenPage);
        }
    }

    #[test]
    fn everything_has_its_words() {
        let v = || new("1.1.0", true);
        let p = UpdatePrompt::default();
        for status in [
            UpdateStatus::Unknown,
            UpdateStatus::Checking,
            UpdateStatus::UpToDate,
            UpdateStatus::CheckFailed,
            UpdateStatus::Available(v()),
            UpdateStatus::Available(new("1.1.0", false)),
            UpdateStatus::Downloading(v(), 40),
            UpdateStatus::Installing(v()),
            UpdateStatus::Installed,
            UpdateStatus::Failed(v()),
        ] {
            let mut said = Vec::new();
            if let Some(d) = p.dialog(&status) {
                said.extend([d.title, d.text]);
                said.extend(d.cancel.into_iter().chain(d.primary).map(|b| b.0));
            }
            let (text, button) = update_line(&status);
            said.push(text);
            said.extend(button.map(|b| b.0));
            // A missing translation comes back as its key.
            for s in said {
                assert!(!s.starts_with("update.") && !s.contains('{'), "{s}");
            }
        }
    }
}
