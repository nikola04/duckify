//! Ekran liste pesama: zaglavlje sa omotom i dugmićima, zatim redovi.

use super::{links, loading_indicator, message};
use crate::shell_vm::{MenuKind, ShellVm};
use crate::vm::TrackListVm;
use duckify_app::PlayContext;
use duckify_components::{
    columns, Cover, IconButton, IconName, PillButton, PillStyle, TrackRow, TrackRowData,
};
use duckify_domain::Track;
use duckify_theme::Theme;
use gpui::{div, list, prelude::*, px, AnyElement, Div, Entity, FontWeight, ListState, Pixels};
use std::rc::Rc;
use std::sync::Arc;

/// Na stranici albuma sve pesme imaju isti album, pa se kolona izostavlja.
fn show_album(context: &PlayContext) -> bool {
    !matches!(context, PlayContext::Album(_))
}

/// Zaglavlje kolona (#, Naslov, Album, Trajanje).
fn column_header(show_album: bool, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(m.space_3)
        .h(m.row_height - m.space_3 * 1.5)
        .px(m.space_3)
        .border_b_1()
        .border_color(c.separator)
        .text_size(m.text_xs)
        .text_color(c.text_muted)
        .child(
            div()
                .w(columns::NUMBER)
                .flex_none()
                .flex()
                .justify_end()
                .child("#"),
        )
        .child(
            div()
                .flex_grow(columns::TITLE_GROW)
                .flex_basis(Pixels::ZERO)
                .child(duckify_i18n::t("list.col_title")),
        )
        .when(show_album, |d| {
            d.child(
                div()
                    .flex_grow(columns::ALBUM_GROW)
                    .flex_basis(Pixels::ZERO)
                    .child(duckify_i18n::t("list.col_album")),
            )
        })
        .child(div().w(columns::LIKE).flex_none())
        .child(
            div()
                .w(columns::DURATION)
                .flex_none()
                .flex()
                .justify_end()
                .child(duckify_i18n::t("list.col_duration")),
        )
}

/// Jedan red sa akcijama (dupli klik pušta, srce menja omiljene).
fn track_row(
    id_prefix: &'static str,
    i: usize,
    row: &TrackRowData,
    tracks: &Arc<Vec<Track>>,
    context: &PlayContext,
    shell: &Entity<ShellVm>,
) -> TrackRow {
    let (s1, s2, s3) = (shell.clone(), shell.clone(), shell.clone());
    let (tr, ctx) = (tracks.clone(), context.clone());
    let id = tracks.get(i).map(|t| t.id.clone());
    let track = tracks.get(i).cloned();
    let from_playlist = match context {
        PlayContext::Playlist(p) => Some(p.clone()),
        _ => None,
    };
    TrackRow::new((id_prefix, i), row.clone())
        .show_album(show_album(context))
        .on_play(move |_, cx| s1.read(cx).play(&tr, i, ctx.clone()))
        .on_menu(move |pos, _, cx| {
            if let Some(track) = track.clone() {
                let kind = MenuKind::Track {
                    track: Box::new(track),
                    from_playlist: from_playlist.clone(),
                    queue_location: None,
                    picking: false,
                };
                s3.update(cx, |s, cx| s.open_menu(kind, pos, cx));
            }
        })
        .on_like(move |_, cx| {
            if let Some(id) = id.clone() {
                s2.update(cx, |s, cx| s.toggle_like(id, cx));
            }
        })
}

/// Redovi pesama sa zaglavljem kolona, svi odjednom; za kratke liste (pretraga).
pub fn rows(
    id_prefix: &'static str,
    rows: &[TrackRowData],
    tracks: &Arc<Vec<Track>>,
    context: PlayContext,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(column_header(show_album(&context), t).mb(t.metrics.space_2))
        .children(
            rows.iter()
                .enumerate()
                .map(|(i, row)| track_row(id_prefix, i, row, tracks, &context, shell)),
        )
        .into_any_element()
}

/// Gornji deo ekrana: veliki omot, naslov, Pusti / Nasumično.
fn hero(vm: &TrackListVm, shell: &Entity<ShellVm>, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());

    let (s_play, s_shuffle) = (shell.clone(), shell.clone());
    let (tr1, tr2) = (vm.tracks.clone(), vm.tracks.clone());
    let (ctx1, ctx2) = (vm.context.clone(), vm.context.clone());
    let playlist = match &vm.context {
        PlayContext::Playlist(p) => Some(p.clone()),
        _ => None,
    };
    let s_menu = shell.clone();
    let cover_radius = m.radius_xl - px(6.);
    let cover: gpui::AnyElement = if vm.context == PlayContext::SavedTracks {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(m.header_cover)
            .rounded(cover_radius)
            .bg(gpui::linear_gradient(
                135.,
                gpui::linear_color_stop(c.accent, 0.),
                gpui::linear_color_stop(c.accent_text, 1.),
            ))
            .child(
                duckify_components::Icon::new(IconName::HeartFilled)
                    .size(px(72.))
                    .color(gpui::white()),
            )
            .into_any_element()
    } else {
        Cover::new(vm.cover_seed.clone(), m.header_cover)
            .url(vm.cover_url.clone())
            .radius(cover_radius)
            .into_any_element()
    };
    let card = div()
        .relative()
        .flex()
        .items_end()
        .gap(m.space_6 + m.space_3)
        .p(m.space_6)
        .rounded(m.radius_xl)
        .bg(c.card)
        // Soft palette wash behind the playlist cover and title.
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(m.radius_xl)
                .bg(gpui::linear_gradient(
                    110.,
                    gpui::linear_color_stop(
                        gpui::Hsla {
                            a: 0.82,
                            ..c.header_tint
                        },
                        0.,
                    ),
                    gpui::linear_color_stop(
                        gpui::Hsla {
                            a: 0.12,
                            ..c.header_tint
                        },
                        1.,
                    ),
                )),
        )
        .child(div().relative().child(cover))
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
                        .child(vm.kind.clone()),
                )
                .child(
                    div()
                        .text_size(m.text_display)
                        .font_weight(FontWeight::BOLD)
                        .text_color(c.text)
                        .truncate()
                        .child(vm.title.clone()),
                )
                .when(!vm.artists.is_empty(), |d| {
                    d.child(
                        links::artists("list-artists", &vm.artists, shell, t)
                            .text_size(m.text_base)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.text_muted),
                    )
                })
                .child(
                    div()
                        .text_size(m.text_base)
                        .text_color(c.text_muted)
                        .child(vm.subtitle.clone()),
                )
                .child(
                    div()
                        .flex()
                        .gap(m.space_3)
                        .mt(m.space_4)
                        .child(
                            PillButton::new("list-play", duckify_i18n::t("list.play"))
                                .icon(IconName::Play)
                                .style(PillStyle::Primary)
                                .on_click(move |_, cx| {
                                    s_play.read(cx).play_from_start(&tr1, ctx1.clone())
                                }),
                        )
                        .child(
                            PillButton::new("list-shuffle", duckify_i18n::t("list.shuffle"))
                                .icon(IconName::Shuffle)
                                .on_click(move |_, cx| {
                                    let s = s_shuffle.read(cx);
                                    s.app().set_shuffle(true);
                                    s.play_from_start(&tr2, ctx2.clone());
                                }),
                        )
                        .when_some(playlist, |d, id| {
                            d.child(
                                IconButton::new("list-more", IconName::More)
                                    .size(m.pill_height)
                                    .icon_size(m.icon_md)
                                    .color(c.text_muted)
                                    .on_click(move |w, cx| {
                                        let pos = w.mouse_position();
                                        let kind = MenuKind::Playlist(id.clone());
                                        s_menu.update(cx, |s, cx| s.open_menu(kind, pos, cx));
                                    }),
                            )
                        }),
                ),
        );
    div().px(m.space_6).pt(m.space_3).child(card)
}

/// How many rows before the end the next page is requested.
const LOAD_AHEAD: usize = 20;

/// Broj stavki virtuelne liste: zaglavlje + jedan po redu.
pub fn item_count(vm: &TrackListVm) -> usize {
    1 + if vm.error.is_some() || vm.loading {
        0
    } else {
        vm.rows.len()
    }
}

/// Lista pesama koja crta samo vidljive redove. Stavka 0 je zaglavlje (omot,
/// naslov, kolone), ostale su redovi. Stanje (`ListState`) drži Shell.
pub fn render(
    vm: Rc<TrackListVm>,
    state: &ListState,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> impl IntoElement {
    let m = t.metrics.clone();
    let (shell, t) = (shell.clone(), t.clone());
    list(state.clone(), move |i, _, cx| {
        let m = &t.metrics;
        if i == 0 {
            let below = if vm.error.is_some() {
                super::load_failed(&t)
                    .justify_center()
                    .py(m.space_8)
                    .into_any_element()
            } else if vm.loading {
                loading_indicator(&t, "track-list-loading").into_any_element()
            } else if vm.rows.is_empty() {
                message(&t, duckify_i18n::t("list.empty")).into_any_element()
            } else {
                column_header(show_album(&vm.context), &t).into_any_element()
            };
            // Stavke liste ne dobijaju širinu same od sebe: w_full da zaglavlje
            // i kolone idu do desne ivice kao i redovi.
            // Blok (ne flex) kao i omotač reda: deca se rastežu do pune širine.
            return div()
                .w_full()
                .child(hero(&vm, &shell, &t).w_full())
                .child(
                    // Top of the rounded card that holds the rows.
                    div().w_full().px(m.space_6).pt(m.space_4).child(
                        div()
                            .w_full()
                            .px(m.space_4)
                            .pt(m.space_3)
                            .bg(t.colors.card)
                            .when(vm.rows.is_empty(), |d| d.pb(m.space_3).rounded(m.radius_xl))
                            .when(!vm.rows.is_empty(), |d| {
                                d.rounded_t(m.radius_xl).pb(m.space_2)
                            })
                            .child(below),
                    ),
                )
                .into_any_element();
        }
        let row = i - 1;
        // Near the end of what is loaded: ask for the next page (deduplicated).
        if let Some(src) = vm
            .more
            .as_ref()
            .filter(|_| row + LOAD_AHEAD >= vm.rows.len())
        {
            shell.read(cx).app().load_more(src.clone());
        }
        match vm.rows.get(row) {
            Some(data) => {
                let last = row + 1 == vm.rows.len();
                div()
                    .w_full()
                    .px(m.space_6)
                    .child(
                        div()
                            .w_full()
                            .px(m.space_4)
                            .bg(t.colors.card)
                            .when(last, |d| d.rounded_b(m.radius_xl).pb(m.space_4))
                            .child(track_row(
                                "track",
                                row,
                                data,
                                &vm.tracks,
                                &vm.context,
                                &shell,
                            )),
                    )
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    })
    .size_full()
    .pb(m.bar_clearance())
}
