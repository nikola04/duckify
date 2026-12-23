//! Artist page: header with the picture, best known songs, albums.

use super::home::{section, section_title, tile, tile_title, TILE};
use super::{load_failed, loading_indicator, track_list};
use crate::shell_vm::ShellVm;
use crate::vm::{AlbumCard, ArtistVm, PartStatus, Route};
use duckify_app::{AppHandle, PlayContext};
use duckify_components::{Cover, IconName, PillButton, PillStyle};
use duckify_theme::Theme;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Div, Entity, FontWeight,
    Hsla, Pixels, SharedString,
};

fn header(vm: &ArtistVm, shell: &Entity<ShellVm>, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    let context = PlayContext::Artist(vm.id.clone());
    let (s1, s2) = (shell.clone(), shell.clone());
    let (tr1, tr2) = (vm.tracks.clone(), vm.tracks.clone());
    let (ctx1, ctx2) = (context.clone(), context);
    let tint = |a| Hsla { a, ..c.header_tint };
    div()
        .relative()
        .flex()
        .items_center()
        .gap(m.space_6 + m.space_3)
        .p(m.space_6)
        .rounded(m.radius_xl)
        .bg(c.card)
        // The same soft wash as behind a playlist's cover.
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(m.radius_xl)
                .bg(linear_gradient(
                    110.,
                    linear_color_stop(tint(0.82), 0.),
                    linear_color_stop(tint(0.12), 1.),
                )),
        )
        .child(
            div().relative().child(
                Cover::new(vm.id.to_string(), m.header_cover)
                    .url(vm.image_url.clone())
                    .radius(m.header_cover / 2.),
            ),
        )
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(Pixels::ZERO)
                .gap(m.space_2 + m.space_1)
                .child(
                    div()
                        .text_size(m.text_xs)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text_muted)
                        .child(duckify_i18n::t("artist.kind")),
                )
                .child(
                    div()
                        .text_size(m.text_display)
                        .font_weight(FontWeight::BOLD)
                        .text_color(c.text)
                        .truncate()
                        .child(vm.name.clone()),
                )
                .when(!vm.tracks.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .gap(m.space_3)
                            .mt(m.space_4)
                            .child(
                                PillButton::new("artist-play", duckify_i18n::t("list.play"))
                                    .icon(IconName::Play)
                                    .style(PillStyle::Primary)
                                    .on_click(move |_, cx| {
                                        s1.read(cx).play_from_start(&tr1, ctx1.clone())
                                    }),
                            )
                            .child(
                                PillButton::new("artist-shuffle", duckify_i18n::t("list.shuffle"))
                                    .icon(IconName::Shuffle)
                                    .on_click(move |_, cx| {
                                        let s = s2.read(cx);
                                        s.app().shuffle_on();
                                        s.play_from_start(&tr2, ctx2.clone());
                                    }),
                            ),
                    )
                }),
        )
}

fn album_tile(a: &AlbumCard, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let (open, id) = (shell.clone(), a.id.clone());
    tile(
        SharedString::from(format!("album-{}", a.id)),
        Cover::new(a.id.to_string(), TILE)
            .url(a.cover_url.clone())
            .radius(t.metrics.radius_lg + px(2.)),
        tile_title(a.name.clone(), t),
        a.subtitle.clone(),
        false,
        t,
    )
    .on_click(move |_, _, cx| open.update(cx, |s, cx| s.navigate(Route::Album(id.clone()), cx)))
    .into_any_element()
}

fn albums(vm: &ArtistVm, shell: &Entity<ShellVm>, t: &Theme) -> Div {
    let m = t.metrics.clone();
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(m.space_2)
                .px(m.space_4)
                .children(vm.album_cards.iter().map(|a| album_tile(a, shell, t))),
        )
        .children(show_more(
            "artist-more-albums",
            vm.more_albums,
            vm.loading_albums,
            shell,
            t,
            AppHandle::more_artist_albums,
        ))
}

/// "Show more" below a list, or a spinner while more is loading.
fn show_more(
    id: &'static str,
    more: bool,
    loading: bool,
    shell: &Entity<ShellVm>,
    t: &Theme,
    load: fn(&AppHandle),
) -> Option<AnyElement> {
    if loading {
        return Some(loading_indicator(t, id).into_any_element());
    }
    let shell = shell.clone();
    more.then(|| {
        div()
            .flex()
            .justify_center()
            .pt(t.metrics.space_4)
            .child(
                PillButton::new(id, duckify_i18n::t("artist.more"))
                    .on_click(move |_, cx| load(shell.read(cx).app())),
            )
            .into_any_element()
    })
}

/// What a section shows until its content is here.
fn part(
    status: PartStatus,
    loading_id: &'static str,
    t: &Theme,
    ready: impl FnOnce() -> AnyElement,
) -> AnyElement {
    match status {
        PartStatus::Loading => loading_indicator(t, loading_id).into_any_element(),
        PartStatus::Failed => load_failed(t).px(t.metrics.space_6).into_any_element(),
        PartStatus::Ready => ready(),
    }
}

pub fn render(vm: &ArtistVm, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    // An artist can have no songs or no albums of their own: no empty section then.
    let songs = vm.songs != PartStatus::Ready || !vm.rows.is_empty();
    let has_albums = vm.albums != PartStatus::Ready || !vm.album_cards.is_empty();
    div()
        .flex()
        .flex_col()
        .gap(m.space_6)
        .px(m.space_6)
        .pt(m.space_3)
        .child(header(vm, shell, t))
        .when(songs, |d| {
            let body = part(vm.songs, "artist-songs-loading", t, || {
                div()
                    .px(m.space_4)
                    .child(track_list::rows(
                        "artist-song",
                        &vm.rows,
                        &vm.tracks,
                        PlayContext::Artist(vm.id.clone()),
                        shell,
                        t,
                    ))
                    .children(show_more(
                        "artist-more-songs",
                        vm.more_songs,
                        vm.loading_songs,
                        shell,
                        t,
                        AppHandle::more_artist_songs,
                    ))
                    .into_any_element()
            });
            d.child(section(
                section_title(duckify_i18n::t("artist.songs"), t),
                body,
                t,
            ))
        })
        .when(has_albums, |d| {
            let title = section_title(duckify_i18n::t("artist.albums"), t).when(
                vm.albums == PartStatus::Ready,
                |d| {
                    d.child(
                        div()
                            .text_size(m.text_title)
                            .text_color(c.text_muted)
                            .child(format!("({})", vm.total_albums)),
                    )
                },
            );
            let body = part(vm.albums, "artist-albums-loading", t, || {
                albums(vm, shell, t).into_any_element()
            });
            d.child(section(title, body, t))
        })
}
