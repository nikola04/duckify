//! Desni panel: sada svira + sledeće; pre sledećih, skrolom nagore, već puštene.

use super::section_label;
use crate::shell_vm::{MenuKind, ShellVm};
use crate::vm::{QueueEntry, QueueVm};
use duckify_app::{AppHandle, QueueLocation};
use duckify_components::{Cover, IconButton, IconName};
use duckify_domain::TrackId;
use duckify_theme::Theme;
use gpui::{
    div, prelude::*, relative, App, Div, Entity, FontWeight, MouseButton, Pixels, Stateful, Window,
};

/// Where a row of the list leads to.
#[derive(Clone)]
enum Place {
    Upcoming(QueueLocation),
    /// Counted from the last played track (1).
    Played(usize),
}

/// Red u panelu; klik pušta tu pesmu (skok kroz red, unapred ili unazad).
fn entry_row(
    e: &QueueEntry,
    place: Place,
    app: &AppHandle,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> Stateful<Div> {
    let (c, m) = (t.colors, t.metrics.clone());
    let (app, id) = (app.clone(), e.id.clone());
    let (menu_shell, menu_track_id) = (shell.clone(), e.id.clone());
    let location = match &place {
        Place::Upcoming(location) => Some(location.clone()),
        Place::Played(_) => None,
    };
    let row_id = match &place {
        Place::Upcoming(location) => format!("queue-{}-{location:?}", e.id),
        Place::Played(back) => format!("queue-{}-back-{back}", e.id),
    };
    let row_id = gpui::ElementId::Name(row_id.into());
    let hover = c.hover;
    div()
        .id(row_id)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, _, _| match place {
            Place::Upcoming(_) => app.skip_to(id.clone()),
            Place::Played(back) => app.back_to(back, id.clone()),
        })
        .on_mouse_down(MouseButton::Right, move |event, _, cx| {
            let position = event.position;
            let track = menu_shell
                .read(cx)
                .state()
                .tracks
                .get(&menu_track_id)
                .cloned();
            let kind = match (track, &location) {
                (Some(track), _) => MenuKind::Track {
                    track: Box::new(track),
                    from_playlist: None,
                    queue_location: location.clone(),
                    picking: false,
                },
                (None, Some(location)) => MenuKind::QueueTrack {
                    location: location.clone(),
                },
                (None, None) => return,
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

fn list_label(t: &Theme, key: &str) -> Div {
    section_label(t, duckify_i18n::t(key))
        .px(t.metrics.space_3)
        .pt(t.metrics.space_2)
}

pub fn render(
    vm: &QueueVm,
    shell: &Entity<ShellVm>,
    t: &Theme,
    show_now_playing: bool,
    window: &mut Window,
    cx: &App,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let app = shell.read(cx).app().clone();
    let scroll = shell.read(cx).queue_scroll().clone();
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
                                    .child(cur.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(m.text_base)
                                    .text_color(c.text_muted)
                                    .child(cur.artist.clone()),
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
    let has_next = vm.has_next();
    let has_history = !vm.history.is_empty();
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
    let section = || div().flex().flex_col().flex_none().gap(m.space_2);
    let rows = |entries: &[QueueEntry], place: &dyn Fn(usize, TrackId) -> Place| {
        entries
            .iter()
            .enumerate()
            .map(|(i, e)| entry_row(e, place(i, e.id.clone()), &app, &shell, t))
            .collect::<Vec<_>>()
    };
    let upcoming = |location: fn(usize, TrackId) -> QueueLocation| {
        move |i: usize, id: TrackId| Place::Upcoming(location(i, id))
    };
    // The track that plays next stands out a little, like a row under the pointer.
    let mut next_up = Some(c.hover.opacity(0.7));
    let mut mark_next = |row: Stateful<Div>| match next_up.take() {
        Some(bg) => row.bg(bg),
        None => row,
    };
    let mut played = section();
    if has_history {
        let count = vm.history.len();
        played = played
            .pb(m.space_4)
            .child(list_label(t, "queue.history"))
            .children(rows(&vm.history, &|i, _| Place::Played(count - i)));
    }
    // At least as high as the list, so it can always be scrolled to its top.
    let mut coming = section().min_h(relative(1.));
    if !vm.up_next.is_empty() {
        let place = upcoming(|index, track_id| QueueLocation::Manual { index, track_id });
        coming = coming
            .child(list_label(t, "queue.up_next_manual"))
            .children(rows(&vm.up_next, &place).into_iter().map(&mut mark_next));
    }
    if !vm.next_in_context.is_empty() {
        let place = upcoming(|index, track_id| QueueLocation::Context { index, track_id });
        coming = coming.child(list_label(t, "queue.up_next")).children(
            rows(&vm.next_in_context, &place)
                .into_iter()
                .map(&mut mark_next),
        );
    }
    if !vm.suggested.is_empty() {
        let place = upcoming(|index, track_id| QueueLocation::Suggested { index, track_id });
        coming = coming
            .child(list_label(t, "queue.suggested"))
            .children(rows(&vm.suggested, &place).into_iter().map(&mut mark_next));
    }
    if !has_next {
        coming = coming.child(
            div().flex().flex_1().items_center().justify_center().child(
                div()
                    .text_size(m.text_base)
                    .text_color(c.text_muted)
                    .child(duckify_i18n::t("queue.no_up_next")),
            ),
        );
    }
    let current = vm.current.as_ref().map(|cur| &cur.id);
    scroll.follow(current, !cx.reduce_motion(), window);
    let (on_scroll, on_choice) = (scroll.clone(), scroll.clone());
    let list = div()
        .id("queue-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h(Pixels::ZERO)
        .overflow_y_scroll()
        .track_scroll(scroll.handle())
        .on_scroll(move |_, _, cx| {
            on_scroll.scrolled();
            cx.stop_propagation();
        })
        .on_click(move |_, _, _| on_choice.chose())
        .child(played)
        .child(coming);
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
        .when(has_next || has_history || !show_now_playing, |d| {
            d.child(next)
        })
}
