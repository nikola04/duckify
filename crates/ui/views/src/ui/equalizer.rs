//! Equalizer card in Settings: on/off, presets, and a slider per band.

use crate::shell_vm::ShellVm;
use duckify_components::{Switch, ThinSlider};
use duckify_theme::Theme;
use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, Entity, FontWeight, SharedString,
};

/// What Settings shows of the equalizer.
#[derive(Clone, Debug, PartialEq)]
pub struct EqView {
    pub enabled: bool,
    pub transition_id: u64,
    pub bands: Vec<f32>,
    pub gains: Vec<f32>,
    pub max_db: f32,
}

/// Named curves (dB per band, 32 Hz … 16 kHz).
const PRESETS: [(&str, [f32; 10]); 6] = [
    ("eq.flat", [0.0; 10]),
    (
        "eq.bass",
        [6.0, 5.0, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "eq.treble",
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 2.0, 3.5, 5.0, 6.0],
    ),
    (
        "eq.vocal",
        [-2.0, -2.0, -1.0, 1.0, 3.0, 3.5, 3.0, 1.5, 0.0, -1.0],
    ),
    (
        "eq.rock",
        [4.5, 3.5, 2.0, 0.0, -1.0, -0.5, 1.5, 3.0, 4.0, 4.5],
    ),
    (
        "eq.electronic",
        [5.0, 4.0, 1.0, 0.0, -2.0, 1.0, 0.5, 1.5, 4.0, 5.0],
    ),
];

fn band_label(hz: f32) -> String {
    if hz >= 1000.0 {
        format!("{}k", (hz / 1000.0).round() as u32)
    } else {
        format!("{}", hz.round() as u32)
    }
}

fn db_label(db: f32) -> String {
    if db.abs() < 0.05 {
        "0 dB".into()
    } else {
        format!("{db:+.1} dB")
    }
}

pub fn render(eq: &EqView, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let max = eq.max_db.max(1.0);

    let presets = PRESETS.iter().enumerate().map(|(i, (key, curve))| {
        let s = shell.clone();
        let chosen = eq
            .gains
            .iter()
            .zip(curve.iter())
            .all(|(a, b)| (a - b).abs() < 0.05);
        let curve = *curve;
        div()
            .id(SharedString::from(format!("eq-preset-{i}")))
            .px(m.space_4)
            .py(m.space_1 + px(2.))
            .rounded(px(999.))
            .border_1()
            .border_color(if chosen { c.accent } else { c.separator })
            .when(chosen, |d| d.bg(c.selected))
            .text_size(m.text_small)
            .text_color(if chosen { c.accent_text } else { c.text })
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .child(duckify_i18n::t(key))
            .on_click(move |_, _, cx| {
                let all: Vec<_> = curve.iter().copied().enumerate().collect();
                s.update(cx, |s, cx| {
                    s.set_eq_gains(&all, cx);
                    s.set_eq_enabled(true, cx);
                })
            })
    });

    let bands = eq.bands.iter().enumerate().map(|(i, hz)| {
        let s = shell.clone();
        let db = eq.gains.get(i).copied().unwrap_or(0.0);
        let frac = (db + max) / (2.0 * max);
        div()
            .flex()
            .items_center()
            .gap(m.space_4)
            .child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .text_size(m.text_small)
                    .text_color(c.text_muted)
                    .child(band_label(*hz)),
            )
            .child(
                ThinSlider::new(SharedString::from(format!("eq-band-{i}")), frac).on_change(
                    move |f, _, cx| {
                        // Snap to half a decibel; 0 is easy to hit.
                        let db = ((f * 2.0 - 1.0) * max * 2.0).round() / 2.0;
                        s.update(cx, |s, cx| s.set_eq_gains(&[(i, db)], cx));
                    },
                ),
            )
            .child(
                div()
                    .w(px(64.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .text_size(m.text_small)
                    .text_color(if db.abs() < 0.05 {
                        c.text_muted
                    } else {
                        c.text
                    })
                    .child(db_label(db)),
            )
    });

    let presets_section = div()
        .flex()
        .flex_col()
        .gap(m.space_3)
        .child(
            div()
                .text_size(m.text_base)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.text)
                .child(duckify_i18n::t("eq.presets")),
        )
        .child(div().flex().flex_wrap().gap(m.space_2).children(presets));

    let fine_tuning = div()
        .flex()
        .flex_col()
        .gap(m.space_3)
        .child(
            div()
                .text_size(m.text_base)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.text)
                .child(duckify_i18n::t("eq.fine_tune")),
        )
        .child(div().flex().flex_col().gap(m.space_1).children(bands));

    let master_toggle = shell.clone();
    let controls = if eq.enabled {
        div()
            .flex()
            .flex_col()
            .child(presets_section.mt(m.space_4))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(m.space_3)
                    .mt(m.space_8)
                    .p(m.space_4)
                    .rounded(m.radius_lg)
                    .bg(c.card)
                    .child(fine_tuning),
            )
    } else {
        div()
            .mt(m.space_2)
            .text_size(m.text_small)
            .text_color(c.text_muted)
            .child(duckify_i18n::t("eq.disabled_hint"))
    }
    .with_animation(
        SharedString::from(format!("eq-controls-{}", eq.transition_id)),
        Animation::new(std::time::Duration::from_millis(220)).with_easing(gpui::ease_out_quint()),
        |d, progress| d.opacity(progress).top(px(6. * (1. - progress))),
    );

    div()
        .flex()
        .flex_col()
        .gap(m.space_4)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(m.text_title)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text)
                        .child(duckify_i18n::t("eq.title")),
                )
                .child(
                    Switch::new("eq-switch", eq.enabled).on_toggle(move |on, _, cx| {
                        master_toggle.update(cx, |s, cx| s.set_eq_enabled(on, cx))
                    }),
                ),
        )
        .child(controls)
        .p(m.space_8)
        .max_w(px(720.))
        .into_any_element()
}
