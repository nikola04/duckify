//! Poruke za korisnika (greške, obaveštenja) iznad donje trake.

use duckify_app::{AppHandle, Notice};
use duckify_components::{IconButton, IconName};
use duckify_theme::Theme;
use gpui::{div, prelude::*, px, SharedString};

pub fn render(notices: &[Notice], app: &AppHandle, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .absolute()
        .right(m.bar_margin_x)
        .bottom(m.bar_clearance())
        .flex()
        .flex_col()
        .gap(m.space_3)
        .w(px(320.))
        .children(notices.iter().map(|n| {
            let (app, id) = (app.clone(), n.id);
            div()
                .flex()
                .items_center()
                .gap(m.space_3)
                .pl(m.space_4)
                .pr(m.space_2)
                .py(m.space_2)
                .rounded(m.radius_lg)
                .bg(c.bar)
                .border(px(0.5))
                .border_color(c.bar_border)
                .text_size(m.text_small)
                .text_color(c.text)
                .child(div().flex_1().child(n.text.clone()))
                .child(
                    IconButton::new(SharedString::from(format!("notice-{id}")), IconName::Close)
                        .size(m.bar_button)
                        .icon_size(m.bar_icon)
                        .on_click(move |_, _| app.dismiss_notice(id)),
                )
        }))
}
