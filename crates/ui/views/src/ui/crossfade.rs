//! Settings: overlap between tracks. A row in Settings opens the screen, where the
//! user picks a fixed length or smart crossfade.

use super::settings::{nav_row, row};
use crate::shell_vm::ShellVm;
use crate::vm::Route;
use crate::CrossfadeHook;
use duckify_components::{Switch, ThinSlider};
use duckify_i18n::{t as t_, tf};
use duckify_theme::Theme;
use gpui::{div, prelude::*, px, AnyElement, Entity, FontWeight, Pixels};
use std::sync::Arc;

/// Whole seconds from 1 to `max` over the slider's 0..=1.
fn to_seconds(fraction: f32, max: u32) -> u32 {
    1 + (fraction.clamp(0.0, 1.0) * max.saturating_sub(1) as f32).round() as u32
}

fn to_fraction(seconds: u32, max: u32) -> f32 {
    seconds.saturating_sub(1) as f32 / max.saturating_sub(1).max(1) as f32
}

fn seconds_label(seconds: u32) -> String {
    tf("crossfade.seconds", &[("n", &seconds.to_string())])
}

/// Row in Settings. `None` = the player in use cannot overlap tracks.
pub fn entry(
    crossfade: Option<&Arc<dyn CrossfadeHook>>,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> AnyElement {
    let title = t_("crossfade.title");
    let Some(hook) = crossfade else {
        let note = div()
            .text_size(t.metrics.text_small)
            .text_color(t.colors.text_muted)
            .child(t_("crossfade.unavailable"));
        return row(t, &title, note).into_any_element();
    };
    let value = if !hook.enabled() {
        t_("crossfade.off")
    } else if hook.smart() {
        t_("crossfade.smart")
    } else {
        seconds_label(hook.seconds())
    };
    let route = Route::SettingsCrossfade;
    nav_row("settings-crossfade", &title, Some(value), route, shell, t).into_any_element()
}

/// The screen: on/off, fixed or smart, and the length when it is fixed.
pub fn render(hook: &Arc<dyn CrossfadeHook>, t: &Theme) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let (on, smart) = (hook.enabled(), hook.smart());
    let toggle = hook.clone();
    let switch = Switch::new("crossfade-switch", on).on_toggle(move |on, _, cx| {
        toggle.set_enabled(on);
        cx.refresh_windows();
    });
    let muted = |s: String| {
        div()
            .text_size(m.text_small)
            .text_color(c.text_muted)
            .child(s)
    };

    let option = |id: &'static str, title: &str, about: &str, value: bool| {
        let chosen = smart == value;
        let pick = hook.clone();
        div()
            .id(id)
            .flex()
            .flex_1()
            .min_w(Pixels::ZERO)
            .flex_col()
            .gap(m.space_1)
            .p(m.space_4)
            .rounded(m.radius_lg)
            .border_1()
            .border_color(if chosen { c.accent } else { c.separator })
            .when(chosen, |d| d.bg(c.selected))
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .child(
                div()
                    .text_size(m.text_base)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if chosen { c.accent_text } else { c.text })
                    .child(t_(title)),
            )
            .child(muted(t_(about)))
            .on_click(move |_, _, cx| {
                pick.set_smart(value);
                cx.refresh_windows();
            })
    };

    let length = || {
        let (seconds, max) = (hook.seconds(), hook.max_seconds());
        let slide = hook.clone();
        div()
            .flex()
            .flex_col()
            .gap(m.space_3)
            .p(m.space_4)
            .rounded(m.radius_lg)
            .bg(c.card)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(m.text_base)
                    .text_color(c.text)
                    .child(t_("crossfade.length"))
                    .child(seconds_label(seconds)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(m.space_3)
                    .child(muted(seconds_label(1)))
                    .child(
                        ThinSlider::new("crossfade-seconds", to_fraction(seconds, max)).on_change(
                            move |f, _, cx| {
                                slide.set_seconds(to_seconds(f, max));
                                cx.refresh_windows();
                            },
                        ),
                    )
                    .child(muted(seconds_label(max))),
            )
    };

    div()
        .flex()
        .flex_col()
        .gap(m.space_4)
        .p(m.space_8)
        .max_w(px(720.))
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
                        .child(t_("crossfade.title")),
                )
                .child(switch),
        )
        .when(!on, |d| d.child(muted(t_("crossfade.disabled_hint"))))
        .when(on, |d| {
            d.child(
                div()
                    .flex()
                    .gap(m.space_3)
                    .child(option(
                        "crossfade-fixed",
                        "crossfade.fixed",
                        "crossfade.fixed_about",
                        false,
                    ))
                    .child(option(
                        "crossfade-smart",
                        "crossfade.smart",
                        "crossfade.smart_about",
                        true,
                    )),
            )
            .when(!smart, |d| d.child(length()))
            .child(muted(t_("crossfade.album_note")))
        })
        .into_any_element()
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
