//! View modeli: čiste projekcije `AppState` + UI stanja u podatke za crtanje.
//!
//! Nemaju GPUI zavisnost, pa se testiraju bez prozora. `ShellVm` (Entity) ih pravi
//! pri svakom crtanju iz poslednjeg stanja.

mod now_playing;
mod queue;
mod route;
mod search;
mod settings;
mod sidebar;
mod track_list;

pub use now_playing::NowPlayingVm;
pub use queue::{QueueEntry, QueueVm};
pub use route::{History, Route};
pub use search::{SearchItem, SearchVm};
pub use settings::SettingsVm;
pub use sidebar::{NavEntry, NavSection, PlaylistEntry, SidebarVm};
pub use track_list::{track_row, TrackListVm};
