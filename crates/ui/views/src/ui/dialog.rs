//! Dialog: a rounded card over the dimmed window.

use duckify_components::PillButton;
use duckify_theme::{PlatformChrome, Theme};
use gpui::{
    deferred, div, hsla, point, prelude::*, px, Animation, AnimationExt, AnyElement, App,
    BoxShadow, Div, FontWeight, Pixels, SharedString,
};

pub struct Dialog {
    /// Spinner or icon in front of the title.
    pub sign: Option<AnyElement>,
    pub title: String,
    pub text: String,
    /// From left to right; the main one is last.
    pub buttons: Vec<PillButton>,
}

/// `closing`: how far the fade-out is (0..1), `None` while the dialog is open.
pub fn render(dialog: Dialog, closing: Option<f32>, t: &Theme, cx: &App) -> AnyElement {
    let (c, m) = (t.colors, &t.metrics);
    let title = SharedString::from(dialog.title);
    let content = [
        div()
            .flex()
            .items_center()
            .gap(m.space_4)
            .children(dialog.sign)
            .child(self::title(title.clone(), t).flex_1().min_w(Pixels::ZERO)),
        div()
            .text_size(m.text_small + px(1.))
            .text_color(c.text_muted)
            .whitespace_normal()
            .child(dialog.text),
        div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(m.space_3)
            .pt(m.space_3)
            .children(dialog.buttons),
    ];
    card(&title, px(400.), content, closing, t, cx)
}

pub fn title(title: SharedString, t: &Theme) -> Div {
    div()
        .text_size(t.metrics.text_title)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.colors.text)
        .child(title)
}

/// The card with anything in it, from top to bottom. `name` tells dialogs apart, so a
/// new one pops in also right after another.
pub fn card(
    name: &str,
    width: Pixels,
    content: impl IntoIterator<Item = Div>,
    closing: Option<f32>,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let enter = SharedString::from(format!("dialog-in-{name}"));
    let card = div()
        .id("dialog")
        .relative()
        .w(width)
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
        .children(content);
    // Pops in like the menus; fades out when closed.
    let card = match closing {
        Some(p) => card.top(px(6. * p)).into_any_element(),
        None if cx.reduce_motion() => card.into_any_element(),
        None => card
            .with_animation(
                enter,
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
