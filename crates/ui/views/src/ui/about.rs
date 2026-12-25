//! Settings: what this program is, its version and where it comes from.

use super::section_label;
use duckify_components::{PillButton, PillStyle};
use duckify_i18n::{t as t_, tf};
use duckify_theme::Theme;
use gpui::{div, prelude::*, Div, FontWeight};

pub const REPOSITORY: &str = "https://github.com/nikola04/duckify";

pub fn render(t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    let version = tf("about.version", &[("version", &env!("CARGO_PKG_VERSION"))]);
    div()
        .flex()
        .flex_col()
        .child(
            section_label(t, t_("about.title"))
                .mt(m.space_8)
                .px(m.space_3),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(m.space_3)
                .px(m.space_3)
                .py(m.space_2)
                .child(
                    div()
                        .flex_1()
                        .child(
                            div()
                                .text_size(m.text_base)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c.text)
                                .child("Duckify"),
                        )
                        .child(
                            div()
                                .text_size(m.text_small)
                                .text_color(c.text_muted)
                                .child(version),
                        ),
                )
                .child(
                    PillButton::new("about-source", t_("about.source"))
                        .compact()
                        .style(PillStyle::Secondary)
                        .on_click(|_, cx| cx.open_url(REPOSITORY)),
                ),
        )
}
