//! Početna: tvoje plejliste kao kartice.

use super::{message, section_label};
use crate::shell_vm::ShellVm;
use crate::vm::{Route, SidebarVm};
use duckify_components::Cover;
use duckify_theme::Theme;
use gpui::{div, prelude::*, px, Entity, FontWeight, SharedString};

const CARD_COVER: f32 = 184.;

pub fn render(
    vm: &SidebarVm,
    greeting: &str,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let cards = div()
        .flex()
        .flex_wrap()
        .gap(m.space_6)
        .children(vm.playlists.iter().map(|p| {
            let shell = shell.clone();
            let id = p.id.clone();
            let hover = c.hover;
            div()
                .id(SharedString::from(format!("card-{}", p.id)))
                .flex()
                .flex_col()
                .gap(m.space_3)
                .w(px(CARD_COVER) + m.space_4 * 2.)
                .p(m.space_4)
                .rounded(m.radius_lg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, _, cx| {
                    shell.update(cx, |s, cx| s.navigate(Route::Playlist(id.clone()), cx))
                })
                .child(
                    Cover::new(p.id.to_string(), px(CARD_COVER))
                        .url(p.cover_url_large.clone())
                        .radius(m.radius_lg),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(m.text_base)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.text)
                        .child(p.name.clone()),
                )
        }));
    div()
        .flex()
        .flex_col()
        .gap(m.space_4)
        .p(m.space_8)
        .child(
            div()
                .text_size(m.text_display * 0.7)
                .font_weight(FontWeight::BOLD)
                .text_color(c.text)
                .child(greeting.to_string()),
        )
        .child(section_label(t, duckify_i18n::t("home.your_playlists")))
        .map(|d| {
            if vm.loading {
                d.child(message(t, duckify_i18n::t("common.loading")))
            } else if let Some(e) = &vm.error {
                d.child(message(
                    t,
                    duckify_i18n::tf("common.error", &[("error", e)]),
                ))
            } else if vm.playlists.is_empty() {
                d.child(message(t, duckify_i18n::t("home.no_playlists")))
            } else {
                d.child(cards)
            }
        })
}
