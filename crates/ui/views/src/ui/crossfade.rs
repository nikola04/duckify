//! Settings: overlap between tracks, on/off and its duration.

use super::settings::row;
use crate::CrossfadeHook;
use duckify_components::{Switch, ThinSlider};
use duckify_i18n::{t as t_, tf};
use duckify_theme::Theme;
use gpui::{div, prelude::*, px, Div};
use std::sync::Arc;

/// Whole seconds from 1 to `max` over the slider's 0..=1.
fn to_seconds(fraction: f32, max: u32) -> u32 {
    1 + (fraction.clamp(0.0, 1.0) * max.saturating_sub(1) as f32).round() as u32
}

fn to_fraction(seconds: u32, max: u32) -> f32 {
    seconds.saturating_sub(1) as f32 / max.saturating_sub(1).max(1) as f32
}

/// `None` = the player in use cannot overlap tracks.
pub fn render(crossfade: Option<&Arc<dyn CrossfadeHook>>, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    let muted = |s: String| {
        div()
            .text_color(c.text_muted)
            .text_size(m.text_small)
            .child(s)
    };
    let Some(hook) = crossfade else {
        return row(
            t,
            &t_("settings.crossfade"),
            muted(t_("settings.crossfade_unavailable")),
        );
    };
    let (on, seconds, max) = (hook.enabled(), hook.seconds(), hook.max_seconds());
    let toggle = hook.clone();
    let switch = Switch::new("crossfade-switch", on).on_toggle(move |on, _, cx| {
        toggle.set_enabled(on);
        cx.refresh_windows();
    });
    let smart = hook.smart();
    let fit = hook.clone();
    let smart_switch = Switch::new("crossfade-smart-switch", smart).on_toggle(move |on, _, cx| {
        fit.set_smart(on);
        cx.refresh_windows();
    });
    let slide = hook.clone();
    div()
        .flex()
        .flex_col()
        .child(row(t, &t_("settings.crossfade"), switch))
        .when(on, |d| {
            d.child(row(t, &t_("settings.crossfade_smart"), smart_switch))
        })
        .when(on && !smart, |d| {
            d.child(row(
                t,
                &t_("settings.crossfade_duration"),
                div()
                    .flex()
                    .items_center()
                    .gap(m.space_3)
                    .child(
                        ThinSlider::new("crossfade-seconds", to_fraction(seconds, max))
                            .width(px(180.))
                            .on_change(move |f, _, cx| {
                                slide.set_seconds(to_seconds(f, max));
                                cx.refresh_windows();
                            }),
                    )
                    .child(
                        muted(tf(
                            "settings.crossfade_seconds",
                            &[("n", &seconds.to_string())],
                        ))
                        .w(px(40.))
                        .flex()
                        .justify_end(),
                    ),
            ))
        })
        .when(on, |d| {
            d.child(
                div()
                    .px(m.space_3)
                    .pb(m.space_2)
                    .text_size(m.text_small)
                    .text_color(c.text_muted)
                    .child(t_(if smart {
                        "settings.crossfade_smart_about"
                    } else {
                        "settings.crossfade_about"
                    })),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_covers_one_second_to_the_maximum() {
        assert_eq!(to_seconds(0.0, 12), 1);
        assert_eq!(to_seconds(1.0, 12), 12);
        for s in 1..=12 {
            assert_eq!(to_seconds(to_fraction(s, 12), 12), s);
        }
    }
}
