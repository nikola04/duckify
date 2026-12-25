//! Dialog of the first start: the two players side by side.

use super::dialog;
use crate::shell_vm::ShellVm;
use crate::vm::{PlayerCard, PlayerChoiceVm};
use duckify_components::{Icon, IconName, PillButton, PillStyle};
use duckify_theme::Theme;
use gpui::{div, prelude::*, px, AnyElement, App, Div, Entity, FontWeight, Hsla, Pixels};

/// `closing`: how far the fade-out is (0..1), `None` while the dialog is open.
pub fn render(
    vm: &PlayerChoiceVm,
    closing: Option<f32>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let (c, m) = (t.colors, &t.metrics);
    let muted = |s: &String| {
        div()
            .text_size(m.text_small)
            .text_color(c.text_muted)
            .whitespace_normal()
            .child(s.clone())
    };
    let content = [
        dialog::title(vm.title.clone().into(), t),
        div()
            .flex()
            .gap(m.space_4)
            .py(m.space_3)
            .children(vm.players.iter().map(|p| player(p, shell, t))),
        muted(&vm.note),
    ];
    dialog::card(&vm.title, px(660.), content, closing, t, cx)
}

fn player(p: &PlayerCard, shell: &Entity<ShellVm>, t: &Theme) -> Div {
    let (c, m) = (t.colors, &t.metrics);
    let points = |all: &[String], icon, color| {
        let all = all.iter().map(|s| point(s, icon, color, t));
        div().flex().flex_col().gap(m.space_3).children(all)
    };
    let (shell, soloist) = (shell.clone(), p.soloist);
    let id = if soloist {
        "pick-soloist"
    } else {
        "pick-built-in"
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(Pixels::ZERO)
        .gap(m.space_4)
        .p(m.space_6)
        .rounded(m.radius_lg)
        .bg(c.fill)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(m.space_1)
                .child(
                    div()
                        .text_size(m.text_base)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(p.name.clone()),
                )
                .child(
                    div()
                        .text_size(m.text_small)
                        .text_color(c.text_muted)
                        .whitespace_normal()
                        .child(p.about.clone()),
                ),
        )
        .child(points(&p.pros, IconName::Check, c.accent_text))
        .child(points(&p.cons, IconName::Close, c.text_muted))
        // The buttons stand in one line, whichever text is longer.
        .child(div().flex_1())
        .child(
            PillButton::new(id, p.pick.clone())
                .compact()
                .style(PillStyle::Primary)
                .on_click(move |_, cx| shell.update(cx, |s, cx| s.choose_player(soloist, cx))),
        )
}

fn point(text: &str, icon: IconName, color: Hsla, t: &Theme) -> Div {
    let m = &t.metrics;
    div()
        .flex()
        .items_start()
        .gap(m.space_3)
        .text_size(m.text_small)
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(Icon::new(icon).size(m.icon_sm).color(color)),
        )
        .child(
            div()
                .flex_1()
                .min_w(Pixels::ZERO)
                .whitespace_normal()
                .child(text.to_owned()),
        )
}
