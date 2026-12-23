//! Servisi (Actor model): svaki je tokio task sa svojim `mpsc` inbox-om.
//! Nema deljenog `Mutex<State>`; rezultati idu na `EventBus` kao `Action`.

pub mod artist_service;
pub mod autoplay_service;
pub mod library_service;
pub mod player_service;
pub mod search_service;
pub mod session_service;
mod smart_shuffle;

pub use artist_service::{ArtistRequest, ArtistService};
pub use autoplay_service::AutoplayService;
pub use library_service::{LibraryRequest, LibraryService, ListCache};
pub use player_service::PlayerService;
pub use search_service::SearchService;
pub use session_service::{SessionRequest, SessionService, SignOutHook};
