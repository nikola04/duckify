//! Događaji plejera (Observer: app sloj ih prosleđuje na EventBus).

use crate::command::PlayContext;
use crate::policy::repeat::RepeatMode;
use crate::policy::shuffle::ShuffleMode;
use crate::state::{PlaybackError, PlayerState};
use duckify_domain::ports::ConnectCommand;
use duckify_domain::{AudioQuality, TrackId};
use std::time::Duration;

/// Pogled na red za UI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueueSnapshot {
    pub current: Option<TrackId>,
    /// Ručno dodate pesme.
    pub up_next: Vec<TrackId>,
    /// Sledeće iz konteksta (najviše 50), već u redosledu puštanja.
    pub next_in_context: Vec<TrackId>,
    /// Predlozi koji dolaze posle konteksta (najviše 50).
    pub suggested: Vec<TrackId>,
    /// Puštene pesme (najviše 50), od najstarije do poslednje.
    pub history: Vec<TrackId>,
    /// Drugačiji za svaki novi kontekst.
    pub context_id: u64,
    pub context: PlayContext,
    /// Those of `current` and `next_in_context` that smart shuffle suggested.
    pub mixed_in: Vec<TrackId>,
}

/// What another device of the account plays while it is the active one.
#[derive(Clone, Debug, PartialEq)]
pub struct Elsewhere {
    pub track: TrackId,
    pub duration: Option<Duration>,
    pub playing: bool,
    pub position: Duration,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEvent {
    StateChanged(PlayerState),
    /// Počela je nova pesma.
    TrackChanged {
        track: TrackId,
        duration: Option<Duration>,
        /// Kvalitet izvora, ako ga izvor zna.
        quality: Option<AudioQuality>,
    },
    /// Corrected while the track plays.
    DurationChanged {
        track: TrackId,
        duration: Duration,
    },
    /// Learned, or changed, while the track plays.
    QualityChanged {
        track: TrackId,
        quality: Option<AudioQuality>,
    },
    /// Periodično (oko 4 puta u sekundi) dok se pušta.
    Position {
        track: TrackId,
        position: Duration,
    },
    QueueChanged(QueueSnapshot),
    /// What the player itself would go on with, best first (only from a remote player).
    Suggestions(Vec<TrackId>),
    VolumeChanged(f32),
    ShuffleChanged(ShuffleMode),
    RepeatChanged(RepeatMode),
    /// Pesma nije mogla da se otvori ili dekodira; pri grešci dekodiranja plejer staje.
    TrackFailed {
        track: TrackId,
        error: PlaybackError,
    },
    /// Izlaz je ostao bez podataka (zastoj).
    Underrun,
    /// Izlaz je prešao na drugi uređaj.
    DeviceChanged {
        name: Option<String>,
    },
    /// Red je završen.
    EndOfQueue,
    /// Another device plays (repeated as its position moves); `None` = no longer.
    /// The other events keep describing the player on this computer.
    Elsewhere(Option<Elsewhere>),
    /// The user controls that device; it has to be told over the Web API.
    ControlElsewhere(ConnectCommand),
}
