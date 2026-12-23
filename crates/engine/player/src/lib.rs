//! Plejer: stanje, red i komande.
//!
//! Odgovornost: prima `PlayerCommand`, vodi `Queue` i `PlayerState`, otvara pesme
//! preko `TrackSource` (u posebnoj niti, da mreža ne zaustavi zvuk), hrani `Mixer`
//! i piše u `AudioSink`. Javlja `PlayerEvent`.
//!
//! NE radi: dekodiranje (to je `TrackSource`), mešanje (to je `duckify-mixer`),
//! rad sa uređajem (to je `AudioSink`), async, mrežu, katalog.
//!
//! Sinhron je: radi u sopstvenoj niti, komunikacija ide kroz `std::sync::mpsc`.
//! Aplikacioni sloj pravi most ka tokio-u.

pub mod command;
mod elsewhere;
pub mod event;
pub mod player;
pub mod policy;
pub mod queue;
mod remote;
mod smart;
pub mod state;

pub use command::{PlayContext, PlayerCommand, QueueItem, QueueLocation};
pub use event::{Elsewhere, PlayerEvent, QueueSnapshot};
pub use player::{Player, PlayerConfig, PlayerHandle};
pub use policy::repeat::RepeatMode;
pub use policy::shuffle::{
    BalancedShuffle, RandomShuffle, ShuffleMode, ShuffleStrategy, SmartShuffle,
};
pub use queue::{Queue, RECENT_LIMIT};
pub use state::{transition, Effect, Input, PlaybackError, PlayerState};
