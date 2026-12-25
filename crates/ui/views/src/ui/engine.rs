//! Settings: which player plays, and the setup of Spotify Soloist.

use super::section_label;
use super::settings::{row, settings_dropdown};
use crate::shell_vm::ShellVm;
use crate::{EngineHook, EngineStatus};
use duckify_components::{PillButton, PillStyle, Switch};
use duckify_domain::Normalization;
use duckify_i18n::{t as t_, tf};
use duckify_theme::Theme;
use gpui::{div, prelude::*, Div, Entity};
use std::sync::Arc;

const KEY_PAGE: &str = "https://developer.spotify.com/dashboard/soloist";

/// `mark`: how strongly the section is highlighted (0..1).
pub fn render(
    engine: &Arc<dyn EngineHook>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    mark: f32,
    normalization_open: bool,
) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    let note = |s: String| {
        div()
            .px(m.space_3)
            .pb(m.space_2)
            .text_size(m.text_small)
            .text_color(c.text_muted)
            .child(s)
    };
    let selected = engine.selected();
    let status = engine.status();
    let choice = {
        let engine = engine.clone();
        Switch::new("soloist-switch", selected).on_toggle(move |on, _, cx| {
            engine.select(on);
            cx.refresh_windows();
        })
    };
    div()
        .flex()
        .flex_col()
        // The highlight reaches a little above the title.
        .mt(m.space_8 - m.space_3)
        .pt(m.space_3)
        .rounded(m.radius_lg)
        .when(mark > 0., |d| d.bg(c.accent.opacity(0.22 * mark)))
        .child(section_label(t, t_("engine.title")).px(m.space_3))
        .child(row(t, &t_("engine.use_soloist"), choice))
        .child(note(t_("engine.about")))
        .when(!engine.captures_audio(), |d| {
            d.child(note(t_("engine.no_audio_control")))
        })
        .when(selected != status.is_some(), |d| {
            let shell = shell.clone();
            d.child(row(
                t,
                &t_("engine.restart_needed"),
                PillButton::new("engine-restart", t_("engine.restart"))
                    .compact()
                    .style(PillStyle::Primary)
                    .on_click(move |_, cx| shell.update(cx, |s, cx| s.restart_for_engine(cx))),
            ))
        })
        .when(selected, |d| {
            d.child(row(
                t,
                &t_("engine.normalization"),
                normalization(engine, shell, t, normalization_open),
            ))
            .child(note(t_("engine.normalization_about")))
        })
        .when_some(status.filter(|_| selected), |d, status| {
            let (label, help) = describe(&status);
            let failed = matches!(status, EngineStatus::Failed(_));
            d.child(row(
                t,
                &t_("engine.status"),
                div().text_color(c.text_muted).child(label),
            ))
            .when_some(help, |d, help| d.child(note(help)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(m.space_3)
                    .px(m.space_3)
                    .py(m.space_2)
                    .when(failed, |d| {
                        let engine = engine.clone();
                        d.child(
                            PillButton::new("engine-retry", t_("engine.retry"))
                                .compact()
                                .on_click(move |_, _| engine.retry()),
                        )
                    })
                    .child(
                        PillButton::new("engine-key-page", t_("engine.get_key"))
                            .compact()
                            .on_click(|_, cx| cx.open_url(KEY_PAGE)),
                    )
                    .child(paste_key(engine, shell, status == EngineStatus::NeedsKey)),
            )
        })
}

fn normalization(
    engine: &Arc<dyn EngineHook>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    open: bool,
) -> Div {
    let label = |n: Normalization| {
        t_(match n {
            Normalization::Off => "engine.normalization_off",
            Normalization::Quiet => "engine.normalization_quiet",
            Normalization::Normal => "engine.normalization_normal",
            Normalization::Loud => "engine.normalization_loud",
        })
    };
    let chosen = engine.normalization();
    let (toggle, pick, engine) = (shell.clone(), shell.clone(), engine.clone());
    settings_dropdown(
        "normalization",
        label(chosen),
        Normalization::ALL.map(label).into(),
        Normalization::ALL
            .iter()
            .position(|n| *n == chosen)
            .unwrap_or_default(),
        open,
        t,
        move |open, _, cx| toggle.update(cx, |s, cx| s.set_normalization_menu(open, cx)),
        move |index, _, cx| {
            if let Some(n) = Normalization::ALL.get(index).filter(|n| **n != chosen) {
                engine.set_normalization(*n);
            }
            pick.update(cx, |s, cx| s.set_normalization_menu(false, cx));
        },
    )
}

/// Keys are long and copied from a page, so there is no text field for them.
fn paste_key(engine: &Arc<dyn EngineHook>, shell: &Entity<ShellVm>, needed: bool) -> PillButton {
    let (engine, shell) = (engine.clone(), shell.clone());
    PillButton::new("engine-paste-key", t_("engine.paste_key"))
        .compact()
        .style(if needed {
            PillStyle::Primary
        } else {
            PillStyle::Secondary
        })
        .on_click(move |_, cx| {
            let text = cx.read_from_clipboard().and_then(|c| c.text());
            if !engine.set_key(&text.unwrap_or_default()) {
                shell.read(cx).app().notice(t_("engine.bad_key"));
            }
        })
}

fn describe(status: &EngineStatus) -> (String, Option<String>) {
    match status {
        EngineStatus::NeedsKey => (t_("engine.needs_key"), Some(t_("engine.key_help"))),
        EngineStatus::Downloading => (t_("engine.downloading"), None),
        EngineStatus::Starting => (t_("engine.starting"), None),
        EngineStatus::Pairing(name) => (
            t_("engine.pairing"),
            Some(tf("engine.pairing_help", &[("name", name)])),
        ),
        EngineStatus::Ready => (t_("engine.ready"), None),
        EngineStatus::Failed(e) => (t_("engine.failed"), Some(e.clone())),
    }
}
