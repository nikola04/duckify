//! Aplikacioni sloj: use-case-ovi, koordinacija i jedinstveno stanje aplikacije.
//!
//! Tok podataka je jednosmeran:
//! ```text
//! UI → AppHandle (Facade) → servis (actor, mpsc inbox) → Player / katalog
//!    → Action na EventBus (Observer) → reduce(AppState, Action) → watch<AppState> → UI
//! ```
//! Stanje se menja samo kroz `store::reduce`.
//!
//! NE radi: crtanje, rad sa uređajem, mrežu direktno (sve ide kroz portove iz
//! `duckify-domain`), izbor konkretnih adaptera (to radi `bin/duckify`).

pub mod app;
pub mod bus;
pub mod error;
pub mod handle;
pub mod services;
pub mod store;

pub use app::{App, AppBuilder, Catalog};
pub use bus::EventBus;
pub use error::AppError;
pub use handle::AppHandle;
pub use store::{
    reduce, Action, AppState, ArtistPage, KeptPage, ListSource, Loadable, Notice, PlaybackState,
    PlaybackStatus, SearchState, SessionStatus, TrackList,
};

pub use duckify_player::{
    PlayContext, PlayerCommand, PlayerConfig, QueueItem, QueueLocation, QueueSnapshot, RepeatMode,
    ShuffleMode,
};
