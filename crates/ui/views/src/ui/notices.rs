//! Poruke za korisnika (greške, obaveštenja) iznad donje trake.

use duckify_app::{AppHandle, Notice};
use duckify_components::{IconButton, IconName};
use duckify_theme::Theme;
use gpui::{div, prelude::*, px, relative, SharedString};

pub fn render(notices: &[Notice], app: &AppHandle, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    // Spoljni sloj zauzima širinu sadržaja (minus margine) i gura poruke desno;
    // poruke su 360 px, a u uskom prozoru nikad šire od tog prostora.
    let column = div()
        .flex()
        .flex_col()
        .gap(m.space_3)
        .w(px(360.))
        .max_w(relative(1.))
        .children(notices.iter().map(|n| {
            let (app, id) = (app.clone(), n.id);
            let app2 = app.clone();
            div()
                .id(SharedString::from(format!("notice-box-{id}")))
                .occlude()
                .cursor_pointer()
                // Klik bilo gde na poruku je sklanja.
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    app2.dismiss_notice(id);
                })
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
                .child(
                    // Dug tekst se prelama u više redova umesto da izađe van prozora.
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .whitespace_normal()
                        .child(n.text.clone()),
                )
                .child(
                    IconButton::new(SharedString::from(format!("notice-{id}")), IconName::Close)
                        .size(m.bar_button)
                        .icon_size(m.bar_icon)
                        .on_click(move |_, _| app.dismiss_notice(id)),
                )
        }));
    div()
        .absolute()
        .left(m.bar_margin_x)
        .right(m.bar_margin_x)
        .bottom(m.bar_clearance())
        .flex()
        .justify_end()
        .child(column)
}
