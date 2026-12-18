//! Prikazi: samo crtaju iz view modela i prosleđuju radnje u `ShellVm` / `AppHandle`.

pub mod devices;
pub mod equalizer;
pub mod home;
pub mod lyrics;
pub mod menu;
pub mod notices;
pub mod player_bar;
pub mod queue;
pub mod search;
pub mod settings;
pub mod shell;
pub mod sidebar;
pub mod track_list;

use duckify_theme::Theme;
use gpui::{div, prelude::*, Div, FontWeight, SharedString};

/// Naslov sekcije (sitna, sekundarna slova).
pub(crate) fn section_label(t: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(t.metrics.text_xs)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.colors.text_muted)
        .child(text.into())
}

/// Centrirana poruka (prazno stanje, greška, učitavanje).
pub(crate) fn message(t: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .justify_center()
        .py(t.metrics.space_8)
        .text_size(t.metrics.text_base)
        .text_color(t.colors.text_muted)
        .child(text.into())
}
