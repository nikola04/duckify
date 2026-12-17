//! Ekran liste pesama: zaglavlje sa omotom i dugmićima, zatim redovi.

use super::message;
use crate::shell_vm::ShellVm;
use crate::vm::TrackListVm;
use duckify_components::{columns, Cover, IconName, PillButton, PillStyle, TrackRow, TrackRowData};
use duckify_domain::Track;
use duckify_theme::Theme;
use gpui::{div, prelude::*, AnyElement, Entity, FontWeight, Pixels};
use std::rc::Rc;

/// Redovi pesama sa zaglavljem kolona; deli ga i pretraga.
pub fn rows(
    id_prefix: &'static str,
    rows: &[TrackRowData],
    tracks: Rc<Vec<Track>>,
    context: duckify_app::PlayContext,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let header = div()
        .flex()
        .items_center()
        .gap(m.space_3)
        .h(m.row_height - m.space_3 * 1.5)
        .px(m.space_3)
        .mb(m.space_2)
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
                .child("Naslov"),
        )
        .child(
            div()
                .flex_grow(columns::ALBUM_GROW)
                .flex_basis(Pixels::ZERO)
                .child("Album"),
        )
        .child(div().w(columns::LIKE).flex_none())
        .child(
            div()
                .w(columns::DURATION)
                .flex_none()
                .flex()
                .justify_end()
                .child("Trajanje"),
        );

    div()
        .flex()
        .flex_col()
        .child(header)
        .children(rows.iter().enumerate().map(|(i, row)| {
            let (s1, s2) = (shell.clone(), shell.clone());
            let (tr, ctx) = (tracks.clone(), context.clone());
            let id = tracks.get(i).map(|t| t.id.clone());
            TrackRow::new((id_prefix, i), row.clone())
                .on_play(move |_, cx| s1.read(cx).play(&tr, i, ctx.clone()))
                .on_like(move |_, cx| {
                    if let Some(id) = id.clone() {
                        s2.update(cx, |s, cx| s.toggle_like(id, cx));
                    }
                })
        }))
        .into_any_element()
}

pub fn render(vm: &TrackListVm, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let tracks = Rc::new(vm.tracks.clone());

    let (s_play, s_shuffle) = (shell.clone(), shell.clone());
    let (tr1, tr2) = (tracks.clone(), tracks.clone());
    let (ctx1, ctx2) = (vm.context.clone(), vm.context.clone());
    let header = div()
        .flex()
        .items_end()
        .gap(m.space_6 + m.space_3)
        .px(m.space_8)
        .pt(m.space_8)
        .pb(m.space_6 + m.space_2)
        .bg(c.header_tint)
        .child(Cover::new(vm.cover_seed.clone(), m.header_cover).radius(m.radius_lg))
        .child(
            div()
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
                        .child(vm.kind),
                )
                .child(
                    div()
                        .text_size(m.text_display)
                        .font_weight(FontWeight::BOLD)
                        .text_color(c.text)
                        .truncate()
                        .child(vm.title.clone()),
                )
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
                            PillButton::new("list-play", "Pusti")
                                .icon(IconName::Play)
                                .style(PillStyle::Primary)
                                .on_click(move |_, cx| s_play.read(cx).play(&tr1, 0, ctx1.clone())),
                        )
                        .child(
                            PillButton::new("list-shuffle", "Nasumično")
                                .icon(IconName::Shuffle)
                                .on_click(move |_, cx| {
                                    let s = s_shuffle.read(cx);
                                    s.app().set_shuffle(true);
                                    s.play(&tr2, 0, ctx2.clone());
                                }),
                        ),
                ),
        );

    let body = if let Some(e) = &vm.error {
        message(t, format!("Greška: {e}")).into_any_element()
    } else if vm.loading {
        message(t, "Učitavanje…").into_any_element()
    } else if vm.rows.is_empty() {
        message(t, "Lista je prazna.").into_any_element()
    } else {
        rows("track", &vm.rows, tracks, vm.context.clone(), shell, t)
    };

    div()
        .flex()
        .flex_col()
        .child(header)
        .child(div().px(m.space_6).pt(m.space_6 - m.space_2).child(body))
}
