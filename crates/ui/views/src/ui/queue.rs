//! Desni panel: sada svira + sledeće.

use super::{links, section_label};
use crate::shell_vm::{MenuKind, ShellVm};
use crate::vm::{QueueEntry, QueueVm};
use duckify_app::{AppHandle, QueueLocation};
use duckify_components::{Cover, IconButton, IconName};
use duckify_theme::Theme;
use gpui::{div, prelude::*, App, Div, Entity, FontWeight, MouseButton, Pixels, Stateful};

/// Red u panelu; klik pušta tu pesmu (skok kroz red).
fn entry_row(
    e: &QueueEntry,
    location: QueueLocation,
    app: &AppHandle,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> Stateful<Div> {
    let (c, m) = (t.colors, t.metrics.clone());
    let (app, id) = (app.clone(), e.id.clone());
    let (menu_shell, menu_track_id) = (shell.clone(), e.id.clone());
    let row_id = gpui::ElementId::Name(format!("queue-{}-{location:?}", e.id).into());
    let hover = c.hover;
    div()
        .id(row_id)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, _, _| app.skip_to(id.clone()))
        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
            let position = event.position;
            let track = menu_shell
                .read(cx)
                .state()
                .tracks
                .get(&menu_track_id)
                .cloned();
            let kind = match track {
                Some(track) => MenuKind::Track {
                    track: Box::new(track),
                    from_playlist: None,
                    queue_location: Some(location.clone()),
                    picking: false,
                },
                None => MenuKind::QueueTrack {
                    location: location.clone(),
                },
            };
            menu_shell.update(cx, |s, cx| s.open_menu(kind, position, cx));
        })
        .flex()
        .items_center()
        .gap(m.space_4 - m.space_1)
        .px(m.space_2)
        .py(m.space_2)
        .rounded(m.radius_md + gpui::px(2.))
        .child(Cover::new(e.cover_seed.clone(), m.row_cover).url(e.cover_url.clone()))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(Pixels::ZERO)
                .child(
                    div()
                        .truncate()
                        .text_size(m.text_base)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c.text)
                        .child(e.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(m.text_small)
                        .text_color(c.text_muted)
                        .child(e.artist.clone()),
                ),
        )
}

/// A rounded section card of the side panel.
fn card(t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .flex_col()
        .gap(m.space_4)
        .p(m.space_6)
        .rounded(m.radius_xl)
        .bg(c.card)
}

pub fn render(
    vm: &QueueVm,
    shell: &Entity<ShellVm>,
    t: &Theme,
    show_now_playing: bool,
    cx: &App,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let app = shell.read(cx).app().clone();
    let shell = shell.clone();
    let now_close_shell = shell.clone();
    let queue_header_shell = shell.clone();
    let inner = m.queue_width - m.space_4 - m.space_6 * 2.;
    let mut now = card(t).flex_none().child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(m.text_title - gpui::px(2.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.text)
                    .child(duckify_i18n::t("queue.now_playing")),
            )
            .child(
                IconButton::new("queue-close", IconName::Close)
                    .on_click(move |_, cx| now_close_shell.update(cx, |s, cx| s.toggle_queue(cx))),
            ),
    );
    if show_now_playing {
        match &vm.current {
            Some(cur) => {
                now = now
                    .child(
                        Cover::new(cur.cover_seed.clone(), inner)
                            .url(cur.cover_url_large.clone())
                            .radius(m.radius_lg + gpui::px(2.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(m.space_1)
                            .child(
                                div()
                                    .text_size(m.text_title - gpui::px(2.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.text)
                                    .child(links::title(
                                        "queue-title",
                                        cur.title.clone(),
                                        cur.album.clone(),
                                        &shell,
                                    )),
                            )
                            .child(
                                links::artists("queue-artists", &cur.artists, &shell, t)
                                    .text_size(m.text_base)
                                    .text_color(c.text_muted),
                            ),
                    );
            }
            None => {
                now = now.child(
                    div()
                        .text_size(m.text_base)
                        .text_color(c.text_muted)
                        .child(duckify_i18n::t("queue.empty")),
                );
            }
        }
    }
    let has_next = !vm.up_next.is_empty() || !vm.next_in_context.is_empty();
    let mut next = div()
        .id("queue-next")
        .flex()
        .flex_col()
        .flex_1()
        .min_h(gpui::px(260.))
        .gap(m.space_2)
        .p(m.space_4)
        .rounded(m.radius_xl)
        .bg(c.card);
    if !show_now_playing {
        next =
            next.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(m.text_title - gpui::px(2.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.text)
                            .child(duckify_i18n::t("queue.title")),
                    )
                    .child(IconButton::new("queue-close", IconName::Close).on_click(
                        move |_, cx| queue_header_shell.update(cx, |s, cx| s.toggle_queue(cx)),
                    )),
            );
    }
    let mut list = div()
        .id("queue-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h(Pixels::ZERO)
        .gap(m.space_2)
        .overflow_y_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation());
    if !vm.up_next.is_empty() {
        list = list
            .child(
                section_label(t, duckify_i18n::t("queue.up_next_manual"))
                    .px(m.space_3)
                    .pt(m.space_2),
            )
            .children(vm.up_next.iter().enumerate().map(|(index, e)| {
                entry_row(
                    e,
                    QueueLocation::Manual {
                        index,
                        track_id: e.id.clone(),
                    },
                    &app,
                    &shell,
                    t,
                )
            }));
    }
    if !vm.next_in_context.is_empty() {
        list = list
            .child(
                section_label(t, duckify_i18n::t("queue.up_next"))
                    .px(m.space_3)
                    .pt(m.space_2),
            )
            .children(vm.next_in_context.iter().enumerate().map(|(index, e)| {
                entry_row(
                    e,
                    QueueLocation::Context {
                        index,
                        track_id: e.id.clone(),
                    },
                    &app,
                    &shell,
                    t,
                )
            }));
    }
    if !has_next && !show_now_playing {
        list = list.child(
            div().flex().flex_1().items_center().justify_center().child(
                div()
                    .text_size(m.text_base)
                    .text_color(c.text_muted)
                    .child(duckify_i18n::t("queue.no_up_next")),
            ),
        );
    }
    next = next.child(list);
    div()
        .id("queue-panel")
        .flex()
        .flex_col()
        .flex_none()
        .w(m.queue_width)
        .h_full()
        .gap(m.space_4)
        .pr(m.space_4)
        .pt(m.space_3)
        .pb(m.bar_clearance())
        .overflow_y_scroll()
        .when(show_now_playing, |d| d.child(now))
        .when(has_next || !show_now_playing, |d| d.child(next))
}
