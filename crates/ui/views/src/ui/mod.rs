//! Prikazi: samo crtaju iz view modela i prosleđuju radnje u `ShellVm` / `AppHandle`.

pub mod about;
pub mod artist;
pub mod auth;
pub mod crossfade;
mod devices;
mod dialog;
pub mod engine;
pub mod equalizer;
pub mod home;
pub mod links;
pub mod lyrics;
pub mod menu;
pub mod mini_player;
pub mod notices;
pub mod player_bar;
mod player_choice;
pub mod proxy;
pub mod queue;
pub mod queue_scroll;
pub mod search;
pub mod settings;
pub mod shell;
pub mod sidebar;
pub mod soloist_setup;
pub mod track_list;
pub mod update;

#[cfg(any(target_os = "macos", test))]
pub use about::REPOSITORY;
#[cfg(any(target_os = "macos", test))]
pub use shell::{
    in_main_window, FocusSearch, GoBack, GoForward, NextTrack, OpenSaved, OpenSettings,
    PreviousTrack, Quit, ToggleMiniPlayer,
};

use duckify_components::Spinner;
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

/// Small "couldn't load" line with a red warning sign; the error itself is a toast.
pub(crate) fn load_failed(t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .items_center()
        .gap(m.space_3)
        .text_size(m.text_small)
        .text_color(c.text_muted)
        .child(
            duckify_components::Icon::new(duckify_components::IconName::Warning)
                .size(m.icon_sm)
                .color(c.danger),
        )
        .child(duckify_i18n::t("common.load_failed"))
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

/// Compact centered loading state for content sections.
pub(crate) fn loading_indicator(t: &Theme, id: &'static str) -> Div {
    div()
        .flex()
        .justify_center()
        .items_center()
        .py(t.metrics.space_4)
        .child(Spinner::new(id).size(t.metrics.icon_sm))
}
