//! Spotify Soloist: Spotify's own headless player, run and controlled by Duckify.
//!
//! Soloist gets the audio from Spotify by itself, so it does not need the audio keys
//! librespot asks for. Duckify starts it as a child process and talks to its local
//! WebSocket API. The API gives no audio; on macOS 14.2+ the child's output is taken
//! over with a Core Audio process tap, so the equalizer and the output device picker
//! keep working (`capture`).
//!
//! Every user needs their own API key (Premium), and pairs once by picking the device
//! in a Spotify app. The program is downloaded from Spotify's server; Spotify does not
//! allow shipping it with Duckify.
//!
//! Does NOT: keep a queue or decide what plays next (that is `duckify-player`).
//!
//! Approach learned from Spotifast (MIT, <https://github.com/crmne/spotifast>).

mod capture;
mod install;
mod process;
mod protocol;
// Only captured audio needs it; tests run everywhere.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod rate;
mod runner;

use duckify_domain::ports::{AudioCapture, RemoteCommand, RemoteEvent, RemotePlayer};
use duckify_domain::{Normalization, SourceError};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

/// Name of the device in Spotify's device list.
pub const DEVICE_NAME: &str = "Duckify";

/// Longer than Soloist may take to start: the cache is cleared after that.
const CLEAR_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Whether Spotify publishes Soloist for this computer.
pub fn supported() -> bool {
    install::archive().is_some()
}

/// Whether Soloist in this folder (`SoloistConfig::dir`) was given an API key.
pub fn has_key(dir: &std::path::Path) -> bool {
    key_marker(dir).is_file()
}

/// Says that Soloist has a key; the key itself is only in Soloist's own file.
fn key_marker(dir: &std::path::Path) -> PathBuf {
    dir.join("key-saved")
}

/// Whether this system can hand Soloist's audio over to Duckify.
pub fn can_capture() -> bool {
    capture::available()
}

// No `Debug`: the proxy holds a password.
#[derive(Clone)]
pub struct SoloistConfig {
    /// Program, pairing and settings.
    pub dir: PathBuf,
    /// Streamed audio.
    pub cache_dir: PathBuf,
    /// For downloading Soloist; `None` = the system's, if it has one. Soloist has no
    /// proxy setting, so its own connections do not use it.
    pub proxy: Option<reqwest::Proxy>,
    /// Where Soloist plays by itself; `None` = always the system default output.
    pub output: Option<OutputDevice>,
    pub normalization: Normalization,
}

/// Gives the system's identifier of the output to play on, `None` for the system
/// default. Asked every second, so a new choice and a device that is gone or back
/// are both noticed.
pub type OutputDevice = Arc<dyn Fn() -> Option<String> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    NeedsKey,
    Downloading,
    Starting,
    /// Running; waits for the user to pick it in a Spotify app.
    Pairing,
    Ready,
    Failed(String),
}

impl Status {
    /// Why nothing can be played, for the user.
    fn reason(&self) -> String {
        match self {
            Self::NeedsKey => "Soloist has no API key, add it in Settings".into(),
            Self::Downloading => "Soloist is still downloading".into(),
            Self::Starting => "Soloist is still starting".into(),
            Self::Pairing => {
                format!("open Spotify on this network and pick \u{201c}{DEVICE_NAME}\u{201d} in its device list")
            }
            Self::Ready => "Soloist is not connected".into(),
            Self::Failed(e) => e.clone(),
        }
    }
}

type OnChange = Box<dyn Fn() + Send + Sync>;

/// State shared by the runner thread, the player and Settings.
#[derive(Default)]
struct Shared {
    status: Mutex<Option<Status>>,
    on_change: Mutex<Option<OnChange>>,
}

impl Shared {
    fn status(&self) -> Status {
        let status = self.status.lock().unwrap_or_else(|p| p.into_inner());
        status.clone().unwrap_or(Status::Starting)
    }

    fn set(&self, new: Status) {
        {
            let mut status = self.status.lock().unwrap_or_else(|p| p.into_inner());
            if status.as_ref() == Some(&new) {
                return;
            }
            tracing::info!(status = ?new, "Soloist");
            *status = Some(new);
        }
        let on_change = self.on_change.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(f) = on_change.as_ref() {
            f();
        }
    }
}

enum Msg {
    Command(RemoteCommand),
    /// New key, or try again with the current one.
    Restart(Option<String>),
    Normalization(Normalization),
    /// Answered once the cache is deleted.
    ClearCache(Sender<Result<(), String>>),
    Shutdown,
}

/// Settings' side: status, key, retry.
#[derive(Clone)]
pub struct SoloistControl {
    shared: Arc<Shared>,
    tx: Sender<Msg>,
}

impl SoloistControl {
    pub fn status(&self) -> Status {
        self.shared.status()
    }

    /// Gives Soloist this key, which it remembers, and starts over.
    pub fn set_key(&self, key: String) {
        let _ = self.tx.send(Msg::Restart(Some(key)));
    }

    pub fn retry(&self) {
        let _ = self.tx.send(Msg::Restart(None));
    }

    /// Soloist takes it only when it starts, so it starts again and goes on from there.
    pub fn set_normalization(&self, normalization: Normalization) {
        let _ = self.tx.send(Msg::Normalization(normalization));
    }

    /// Deletes the streamed audio. Soloist may have the files open, so it is stopped for
    /// that, and then goes on from where it was. Waits until the files are gone.
    pub fn clear_cache(&self) -> Result<(), String> {
        let (done, answer) = std::sync::mpsc::channel();
        let _ = self.tx.send(Msg::ClearCache(done));
        answer
            .recv_timeout(CLEAR_TIMEOUT)
            .map_err(|e| format!("Soloist's cache not cleared: {e}"))?
    }

    /// Called from the runner thread whenever `status` changes.
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *self
            .shared
            .on_change
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(Box::new(f));
    }
}

/// An API key is one line of visible characters.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 4096 && key.bytes().all(|b| b.is_ascii_graphic())
}

/// The player's side. Soloist stops when this is dropped.
pub struct SoloistPlayer {
    shared: Arc<Shared>,
    tx: Sender<Msg>,
    events: Receiver<RemoteEvent>,
    runner: Option<std::thread::JoinHandle<()>>,
}

impl RemotePlayer for SoloistPlayer {
    fn send(&mut self, command: RemoteCommand) -> Result<(), SourceError> {
        let status = self.shared.status();
        if status != Status::Ready {
            return Err(SourceError::Other(status.reason()));
        }
        self.tx
            .send(Msg::Command(command))
            .map_err(|_| SourceError::Other("Soloist is not running".into()))
    }

    fn poll(&mut self) -> Vec<RemoteEvent> {
        self.events.try_iter().collect()
    }
}

impl Drop for SoloistPlayer {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(t) = self.runner.take() {
            let _ = t.join();
        }
    }
}

pub struct Soloist {
    pub player: SoloistPlayer,
    pub control: SoloistControl,
    /// `None` where the system cannot hand over another program's audio.
    pub capture: Option<Box<dyn AudioCapture>>,
}

/// Starts the runner thread; it downloads Soloist if needed and keeps it running.
/// `runtime` is used only for the download.
pub fn start(config: SoloistConfig, runtime: tokio::runtime::Handle) -> std::io::Result<Soloist> {
    let shared = Arc::new(Shared::default());
    let (tx, rx) = std::sync::mpsc::channel();
    let (event_tx, events) = std::sync::mpsc::channel();
    let pid = capture::Pid::default();
    let capture = capture::open(pid.clone());
    let runner = runner::Runner {
        started_with: config.normalization,
        config,
        new_key: None,
        refused_output: None,
        clearing: Vec::new(),
        runtime,
        shared: shared.clone(),
        events: event_tx,
        pid,
    };
    let runner = std::thread::Builder::new()
        .name("duckify-soloist".into())
        .spawn(move || runner.run(rx))?;
    Ok(Soloist {
        control: SoloistControl {
            shared: shared.clone(),
            tx: tx.clone(),
        },
        player: SoloistPlayer {
            shared,
            tx,
            events,
            runner: Some(runner),
        },
        capture,
    })
}
