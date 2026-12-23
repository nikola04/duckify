//! Događaji plejera (Observer: app sloj ih prosleđuje na EventBus).

use crate::command::PlayContext;
use crate::policy::repeat::RepeatMode;
use crate::policy::shuffle::ShuffleMode;
use crate::queue::SNAPSHOT_LIMIT;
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

/// Most tracks another device is given at once.
const MAX_SENT: usize = 100;

impl QueueSnapshot {
    /// `track` and what follows it, for a device that has to play on by itself.
    pub fn from_track(&self, track: TrackId) -> Vec<TrackId> {
        // Suggestions follow the whole context, so not after one that is cut short.
        let cut = self.next_in_context.len() >= SNAPSHOT_LIMIT;
        let suggested = if cut { &[][..] } else { &self.suggested };
        std::iter::once(&track)
            .chain(&self.up_next)
            .chain(&self.next_in_context)
            .chain(suggested)
            .take(MAX_SENT)
            .cloned()
            .collect()
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_device_gets_the_suggestions_too() {
        let ids = |n: usize| (0..n).map(|i| TrackId::new(format!("c{i}"))).collect();
        let mut q = QueueSnapshot {
            suggested: vec!["s".into()],
            ..QueueSnapshot::default()
        };
        assert_eq!(q.from_track("a".into()), ["a".into(), "s".into()]);
        // More of the context follows than the snapshot shows.
        q.next_in_context = ids(SNAPSHOT_LIMIT);
        assert!(!q.from_track("a".into()).contains(&"s".into()));
    }
}
