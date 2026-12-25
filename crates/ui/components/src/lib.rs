//! Generičke UI komponente (ne znaju za `AppHandle`).
//!
//! Svaka komponenta dobija podatke i callback-ove spolja; boje i mere uzima iz
//! `duckify_theme::Theme` (globalno u GPUI aplikaciji). Ikone su ugrađeni SVG-ovi
//! koje GPUI čita kroz [`IconAssets`].
//!
//! NE radi: ne zna za stanje aplikacije, plejer ni mrežu. Ne bira šta se dešava na klik.

mod button;
mod caption;
mod cover;
mod cover_images;
mod format;
mod horizontal_list;
mod icon;
mod slider;
mod spinner;
mod text_edit;
mod text_field;
mod track_row;

pub use button::{IconButton, PillButton, PillStyle, Switch};
pub use caption::WindowCaption;
pub use cover::{Cover, Covers};
pub use cover_images::release_cover_images;
pub use format::{format_duration, format_total};
pub use horizontal_list::HorizontalList;
pub use icon::{Icon, IconAssets, IconName, SPOTIFY_ICON_PATH};
pub use slider::ThinSlider;
pub use spinner::Spinner;
pub use text_field::{
    text_field_key_bindings, Copy, Cut, Paste, SelectAll, TextField, TextFieldEvent,
    TEXT_FIELD_CONTEXT,
};
pub use track_row::{columns, TrackRow, TrackRowData};

use gpui::{App, Window};
use std::rc::Rc;

/// Callback bez argumenata (klik).
pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Callback sa vrednošću 0.0..=1.0 (slajder).
pub type ValueHandler = Rc<dyn Fn(f32, &mut Window, &mut App)>;
