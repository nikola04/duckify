//! Sistemske integracije: medijski tasteri, "Now Playing", obaveštenja.

use crate::SystemError;
use std::time::Duration;

/// Šta OS prikazuje kao "trenutno se pušta".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NowPlayingInfo {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    pub duration: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing { position: Duration },
    Paused { position: Duration },
    Stopped,
}

/// Pritisak medijskog tastera ili komanda iz OS-a. Aplikacioni sloj ih prevodi u
/// komande plejera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    SeekBy { forward: bool, by: Duration },
    SetPosition(Duration),
}

pub trait MediaControls: Send {
    /// Registruje obradu tastera; zove se iz niti integracije.
    fn attach(&mut self, on_key: Box<dyn Fn(MediaKey) + Send + Sync>) -> Result<(), SystemError>;
    fn set_metadata(&mut self, info: &NowPlayingInfo) -> Result<(), SystemError>;
    fn set_status(&mut self, status: PlaybackStatus) -> Result<(), SystemError>;
}

pub trait Notifier: Send + Sync {
    fn notify(&self, title: &str, body: &str) -> Result<(), SystemError>;
}
