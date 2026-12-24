//! Login and logout dialog: a rounded card over the dimmed window.

use crate::shell_vm::ShellVm;
use crate::vm::{AuthDialogVm, AuthTone};
use duckify_components::{Icon, IconName, PillButton, PillStyle, Spinner};
use duckify_theme::{PlatformChrome, Theme};
use gpui::{
    deferred, div, hsla, point, prelude::*, px, Animation, AnimationExt, AnyElement, App,
    BoxShadow, Entity, FontWeight, Pixels, SharedString,
};

/// `closing`: how far the fade-out is (0..1), `None` while the dialog is open.
pub fn render(
    vm: &AuthDialogVm,
    closing: Option<f32>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let button = |id: &'static str, (label, action): &(String, _), style| {
        let (shell, action) = (shell.clone(), crate::vm::AuthAction::clone(action));
        PillButton::new(id, label.clone())
            .compact()
            .style(style)
            .on_click(move |_, cx| shell.update(cx, |s, cx| s.auth_action(action.clone(), cx)))
    };
    let sign = match vm.tone {
        AuthTone::Waiting => Some(
            Spinner::new("auth-waiting")
                .size(m.icon_md)
                .into_any_element(),
        ),
        AuthTone::Warning => Some(
            Icon::new(IconName::Warning)
                .size(m.icon_md)
                .color(c.danger)
                .into_any_element(),
        ),
        AuthTone::Question => None,
    };
    let card = div()
        .id("auth-dialog")
        .relative()
        .w(px(400.))
        .p(m.space_6 + m.space_2)
        .flex()
        .flex_col()
        .gap(m.space_4)
        .rounded(m.radius_xl)
        .border(px(0.5))
        .border_color(c.bar_border)
        .bg(c.card)
        .shadow(vec![BoxShadow {
            color: c.bar_shadow,
            offset: point(px(0.), px(12.)),
            blur_radius: px(36.),
            spread_radius: px(0.),
            inset: false,
        }])
        .child(
            div()
                .flex()
                .items_center()
                .gap(m.space_4)
                .children(sign)
                .child(
                    div()
                        .flex_1()
                        .min_w(Pixels::ZERO)
                        .text_size(m.text_title)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text)
                        .child(vm.title.clone()),
                ),
        )
        .child(
            div()
                .text_size(m.text_small + px(1.))
                .text_color(c.text_muted)
                .whitespace_normal()
                .child(vm.text.clone()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(m.space_3)
                .pt(m.space_3)
                .child(button("auth-cancel", &vm.cancel, PillStyle::Secondary))
                .children(
                    vm.extra
                        .as_ref()
                        .map(|b| button("auth-extra", b, PillStyle::Secondary)),
                )
                .child(button("auth-primary", &vm.primary, PillStyle::Primary)),
        );
    // Pops in like the menus; fades out when closed.
    let card = match closing {
        Some(p) => card.top(px(6. * p)).into_any_element(),
        None if cx.reduce_motion() => card.into_any_element(),
        None => card
            .with_animation(
                SharedString::from(format!("auth-in-{}", vm.title)),
                Animation::new(std::time::Duration::from_millis(200))
                    .with_easing(gpui::ease_out_quint()),
                |d, v| d.opacity(v).top(px(10. * (1. - v))),
            )
            .into_any_element(),
    };
    // On Windows the title bar stays free, so the window can be moved and closed.
    let top = if m.chrome == PlatformChrome::WindowsCaption {
        m.titlebar_height
    } else {
        Pixels::ZERO
    };
    deferred(
        div()
            .absolute()
            .top(top)
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0., 0., 0., 0.45))
            .opacity(1. - closing.unwrap_or(0.))
            .when(closing.is_none(), |d| d.occlude())
            .child(card),
    )
    .with_priority(3)
    .into_any_element()
}
