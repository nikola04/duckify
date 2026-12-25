//! Equalizer card in Settings: on/off, presets, and a slider per band.

use crate::shell_vm::{MenuKind, ShellVm};
use crate::vm::{EqMatch, EqProfiles, EQ_PRESETS};
use duckify_components::{
    IconButton, IconName, PillButton, PillStyle, Switch, TextField, ThinSlider,
};
use duckify_theme::Theme;
use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, App, Context, Div, Entity,
    FontWeight, MouseButton, Pixels, Point, SharedString, Stateful, Window,
};

/// What Settings shows of the equalizer.
#[derive(Clone, Debug, PartialEq)]
pub struct EqView {
    pub enabled: bool,
    pub transition_id: u64,
    pub bands: Vec<f32>,
    pub gains: Vec<f32>,
    pub max_db: f32,
    pub profiles: EqProfiles,
    /// Name being typed for a profile, and why it could not be saved.
    pub naming: Option<(Entity<TextField>, Option<String>)>,
}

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

/// Height of a preset chip.
const PRESET: Pixels = px(30.);
/// A longer name of a profile is cut in its chip.
const MAX_CHIP_LABEL: Pixels = px(200.);

#[derive(Clone, Copy, PartialEq)]
enum Chip {
    Other,
    Chosen,
    /// Picked, but the bands were moved since.
    Changed,
}

impl Chip {
    fn state(chosen: bool, changed: bool) -> Self {
        match (chosen, changed) {
            (true, _) => Self::Chosen,
            (_, true) => Self::Changed,
            _ => Self::Other,
        }
    }
}

/// One profile; a click applies it.
fn chip(
    id: SharedString,
    label: String,
    state: Chip,
    profile: EqMatch,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> Stateful<Div> {
    let (c, m) = (t.colors, t.metrics.clone());
    let s = shell.clone();
    let picked = state != Chip::Other;
    div()
        .id(id)
        .px(m.space_4)
        .h(PRESET)
        .flex()
        .items_center()
        .gap(m.space_2)
        .rounded(m.control_radius(PRESET))
        .border_1()
        .border_color(if picked { c.accent } else { c.separator })
        .when(state == Chip::Chosen, |d| d.bg(c.selected))
        .text_size(m.text_small)
        .text_color(if picked { c.accent_text } else { c.text })
        .cursor_pointer()
        .hover(|s| s.bg(c.hover))
        .child(div().max_w(MAX_CHIP_LABEL).truncate().child(label))
        .when(state == Chip::Changed, |d| {
            d.child(
                div()
                    .size(px(6.))
                    .flex_none()
                    .rounded(px(3.))
                    .bg(c.accent_text),
            )
        })
        .on_click(move |_, _, cx| s.update(cx, |s, cx| s.pick_eq(&profile, cx)))
}

/// Button that works on the profiles. The click ends here: the window would take the
/// focus from a name field that has just opened.
fn action(
    id: &'static str,
    label: &str,
    shell: &Entity<ShellVm>,
    f: impl Fn(&mut ShellVm, &mut Window, &mut Context<ShellVm>) + 'static,
) -> PillButton {
    let shell = shell.clone();
    PillButton::new(id, duckify_i18n::t(label))
        .compact()
        .on_click(move |window, cx| {
            cx.stop_propagation();
            shell.update(cx, |s, cx| f(s, window, cx))
        })
}

/// Field for the name of a profile, under the chips.
fn name_row(
    field: &Entity<TextField>,
    problem: Option<String>,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> Div {
    let m = t.metrics.clone();
    let cancel = shell.clone();
    div()
        .flex()
        .flex_col()
        .gap(m.space_2)
        // The field itself would only clear the text.
        .capture_key_down(move |e, _, cx| {
            if e.keystroke.key == "escape" {
                cx.stop_propagation();
                cancel.update(cx, |s, cx| s.cancel_eq_name(cx));
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(m.space_2)
                .child(div().w(px(280.)).child(field.clone()))
                .child(
                    action("eq-name-save", "eq.save", shell, |s, _, cx| {
                        s.finish_eq_name(cx)
                    })
                    .style(PillStyle::Primary),
                )
                .child(action(
                    "eq-name-cancel",
                    "menu.cancel",
                    shell,
                    |s, _, cx| s.cancel_eq_name(cx),
                )),
        )
        .when_some(problem, |d, problem| {
            d.child(
                div()
                    .px(m.space_3)
                    .text_size(m.text_small)
                    .text_color(t.colors.danger)
                    .child(problem),
            )
        })
}

pub fn render(eq: &EqView, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let max = eq.max_db.max(1.0);

    let matching = eq.profiles.matching(&eq.gains);
    let changed = eq.profiles.changed(&eq.gains).map(|p| p.name.clone());
    let presets = EQ_PRESETS.iter().enumerate().map(|(i, (key, _))| {
        let profile = EqMatch::Preset(i);
        let state = Chip::state(matching.as_ref() == Some(&profile), false);
        let id = SharedString::from(format!("eq-preset-{i}"));
        chip(id, duckify_i18n::t(key), state, profile, shell, t)
    });
    let own = eq.profiles.list.iter().enumerate().map(|(i, p)| {
        let profile = EqMatch::Own(p.name.clone());
        let state = Chip::state(
            matching.as_ref() == Some(&profile),
            changed.as_ref() == Some(&p.name),
        );
        let id = SharedString::from(format!("eq-own-{i}"));
        let open = {
            let (s, name) = (shell.clone(), p.name.clone());
            move |at: Point<Pixels>, cx: &mut App| {
                let kind = MenuKind::EqProfile(name.clone());
                s.update(cx, |s, cx| s.open_menu(kind, at, cx));
            }
        };
        let more = open.clone();
        chip(id, p.name.clone(), state, profile, shell, t)
            .pr(m.space_1)
            .on_mouse_down(MouseButton::Right, move |e, _, cx| open(e.position, cx))
            .child(
                IconButton::new(
                    SharedString::from(format!("eq-own-more-{i}")),
                    IconName::More,
                )
                .size(PRESET - px(8.))
                .on_click(move |window, cx| more(window.mouse_position(), cx)),
            )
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
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(m.space_2)
                .children(presets)
                .children(own),
        )
        .when_some(eq.naming.clone(), |d, (field, problem)| {
            d.child(name_row(&field, problem, shell, t))
        });

    // Always as high as the buttons, so the sliders stay put under the mouse.
    let mut save = div()
        .flex()
        .items_center()
        .gap(m.space_2)
        .h(m.pill_height)
        .text_size(m.text_small)
        .text_color(c.text_muted);
    if eq.naming.is_some() {
        // One thing at a time.
    } else if matching.is_none() {
        save = save
            .when(changed.is_some(), |d| {
                d.child(action(
                    "eq-save-changes",
                    "eq.save_changes",
                    shell,
                    |s, _, cx| s.save_eq_changes(cx),
                ))
            })
            .child(action(
                "eq-save-new",
                "eq.save_new",
                shell,
                |s, window, cx| s.start_eq_name(None, window, cx),
            ));
    } else if eq.profiles.list.is_empty() {
        save = save.child(duckify_i18n::t("eq.own_hint"));
    }

    let fine_tuning = div()
        .flex()
        .flex_col()
        .gap(m.space_3)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(m.space_4)
                .child(
                    div()
                        .text_size(m.text_base)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text)
                        .child(duckify_i18n::t("eq.fine_tune")),
                )
                .child(save),
        )
        .child(div().flex().flex_col().gap(m.space_1).children(bands));

    let master_toggle = shell.clone();
    let controls = if eq.enabled {
        div()
            .flex()
            .flex_col()
            .child(presets_section.mt(m.space_4))
            .child(super::settings::panel(t).mt(m.space_8).child(fine_tuning))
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
