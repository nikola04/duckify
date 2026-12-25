//! Updates of Duckify itself: from GitHub to the dialog.

use crate::wiring::Args;
use duckify_app::{AppHandle, PlaybackStatus, SessionStatus};
use duckify_storage::{AppPaths, ConfigStore, KeyringSecretStore, UpdatesConfig};
use duckify_update::{Available, Status, UpdateConfig, Updater};
use duckify_views::{NewVersion, UpdateHook, UpdateStatus};
use std::sync::Arc;
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedSender;

struct Updates(Updater);

/// Set at build time, and only by `scripts/try-update.sh`.
const SOURCE: Option<&str> = option_env!("DUCKIFY_UPDATE_SOURCE");

/// `None` in the demo, which stays off the network.
pub fn hook(
    args: &Args,
    rt: Handle,
    app: AppHandle,
    proxy: Option<reqwest::Proxy>,
    secrets: Arc<KeyringSecretStore>,
    changed: UnboundedSender<()>,
) -> Option<Arc<dyn UpdateHook>> {
    if args.demo && SOURCE.is_none() {
        return None;
    }
    let saved = ConfigStore::system()
        .and_then(|s| s.load())
        .map(|c| c.updates)
        .unwrap_or_default();
    let config = UpdateConfig {
        current: env!("CARGO_PKG_VERSION"),
        // Set by the release workflow; without it a new version is only announced.
        key: option_env!("DUCKIFY_UPDATE_KEY").filter(|k| !k.is_empty()),
        source: SOURCE,
        dir: AppPaths::system().ok()?.cache_dir.join("update"),
        proxy,
        automatic: saved.automatic,
        at_start: Box::new(move |version| {
            saved.attempted.as_deref() != Some(version)
                && idle(&app)
                // Not written down means it could repeat at every start.
                && save(|u| u.attempted = Some(version.to_owned()))
        }),
        installed: Box::new(move || crate::handover::give(&secrets)),
    };
    let updater = Updater::new(config, rt);
    updater.on_change(move || {
        let _ = changed.send(());
    });
    // Whoever runs a debug build is working on the next version.
    if !cfg!(debug_assertions) {
        updater.check_regularly();
    }
    Some(Arc::new(Updates(updater)))
}

/// A restart now would not get in the way of the music or of a sign-in.
fn idle(app: &AppHandle) -> bool {
    let state = app.state();
    let playing = matches!(
        state.playback.status,
        PlaybackStatus::Loading | PlaybackStatus::Playing | PlaybackStatus::Buffering
    );
    !playing && !matches!(state.session, SessionStatus::LoggingIn(Some(_)))
}

fn save(change: impl FnOnce(&mut UpdatesConfig)) -> bool {
    let r = ConfigStore::system().and_then(|s| s.update(|c| change(&mut c.updates)));
    if let Err(e) = &r {
        tracing::warn!(error = %e, "update settings not saved");
    }
    r.is_ok()
}

fn new_version(a: Available) -> NewVersion {
    NewVersion {
        version: a.version,
        page: a.page,
        automatic: a.automatic,
    }
}

impl UpdateHook for Updates {
    fn status(&self) -> UpdateStatus {
        use UpdateStatus as U;
        match self.0.status() {
            Status::Unknown => U::Unknown,
            Status::Checking => U::Checking,
            Status::UpToDate => U::UpToDate,
            Status::CheckFailed => U::CheckFailed,
            Status::Available(a) => U::Available(new_version(a)),
            Status::Downloading(a, percent) => U::Downloading(new_version(a), percent),
            Status::Installing(a) => U::Installing(new_version(a)),
            Status::Installed => U::Installed,
            Status::Failed(a) => U::Failed(new_version(a)),
        }
    }

    fn check(&self) {
        self.0.check();
    }

    fn install(&self) {
        self.0.install();
    }

    fn cancel(&self) {
        self.0.cancel();
    }

    fn automatic(&self) -> bool {
        self.0.automatic()
    }

    fn set_automatic(&self, on: bool) {
        self.0.set_automatic(on);
        save(|u| u.automatic = on);
    }
}
