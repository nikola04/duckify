//! Ekran pretrage: pesme, albumi i plejliste, izvođači.

use super::{loading_indicator, message, section_label, track_list};
use crate::shell_vm::ShellVm;
use crate::vm::{Route, SearchItem, SearchVm};
use duckify_app::PlayContext;
use duckify_components::Cover;
use duckify_theme::Theme;
use gpui::{div, prelude::*, px, Entity, FontWeight, Pixels, SharedString};

/// Height of an artist chip.
const ARTIST_CHIP: Pixels = px(34.);

pub fn render(vm: &SearchVm, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let mut col = div().flex().flex_col().gap(m.space_4).p(m.space_6);
    if vm.loading {
        col = col.child(loading_indicator(t, "search-loading"));
    }
    if vm.error.is_some() {
        col = col.child(super::load_failed(t));
    }
    if let Some(msg) = vm.empty_message() {
        return col.child(message(t, msg));
    }
    if !vm.rows.is_empty() {
        col = col
            .child(section_label(t, duckify_i18n::t("search.tracks")))
            .child(track_list::rows(
                "search",
                &vm.rows,
                &vm.tracks,
                PlayContext::None,
                shell,
                t,
            ));
    }
    if !vm.items.is_empty() {
        let hover = c.hover;
        col = col
            .child(section_label(t, duckify_i18n::t("search.albums_playlists")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(m.space_4)
                    .children(vm.items.iter().map(|item| {
                        let (key, name, sub, route, url) = match item {
                            SearchItem::Album {
                                id,
                                name,
                                subtitle,
                                cover_url,
                            } => (
                                id.to_string(),
                                name.clone(),
                                subtitle.clone(),
                                Route::Album(id.clone()),
                                cover_url.clone(),
                            ),
                            SearchItem::Playlist {
                                id,
                                name,
                                subtitle,
                                cover_url,
                            } => (
                                id.to_string(),
                                name.clone(),
                                subtitle.clone(),
                                Route::Playlist(id.clone()),
                                cover_url.clone(),
                            ),
                        };
                        let shell = shell.clone();
                        div()
                            .id(SharedString::from(format!("res-{key}")))
                            .flex()
                            .items_center()
                            .gap(m.space_3)
                            .w(px(260.))
                            .p(m.space_3)
                            .rounded(m.radius_lg)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(move |_, _, cx| {
                                shell.update(cx, |s, cx| s.navigate(route.clone(), cx))
                            })
                            .child(Cover::new(key, m.row_cover + m.space_4).url(url))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w(px(0.))
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(c.text)
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(m.text_small)
                                            .text_color(c.text_muted)
                                            .child(sub),
                                    ),
                            )
                    })),
            );
    }
    if !vm.artists.is_empty() {
        col = col
            .child(section_label(t, duckify_i18n::t("search.artists")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(m.space_3)
                    .children(vm.artists.iter().map(|a| {
                        let (shell, id, hover) = (shell.clone(), a.id.clone(), c.card_hover);
                        div()
                            .id(SharedString::from(format!("res-artist-{}", a.id)))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(move |_, _, cx| {
                                shell.update(cx, |s, cx| s.navigate(Route::Artist(id.clone()), cx))
                            })
                            .px(m.space_4)
                            .h(ARTIST_CHIP)
                            .flex()
                            .items_center()
                            .rounded(m.control_radius(ARTIST_CHIP))
                            .bg(c.fill)
                            .text_size(m.text_base)
                            .text_color(c.text)
                            .child(a.name.clone())
                    })),
            );
    }
    col
}
