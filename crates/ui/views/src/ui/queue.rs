//! Desni panel (248 px): sada svira + sledeće.

use super::section_label;
use crate::shell_vm::ShellVm;
use crate::vm::{QueueEntry, QueueVm};
use duckify_components::{Cover, IconButton, IconName};
use duckify_theme::Theme;
use gpui::{div, prelude::*, Div, Entity, FontWeight, Pixels};

fn entry_row(e: &QueueEntry, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .items_center()
        .gap(m.space_4 - m.space_1)
        .px(m.space_3)
        .py(m.space_2)
        .rounded(m.radius_md)
        .child(Cover::new(e.cover_seed.clone(), m.row_cover))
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

pub fn render(vm: &QueueVm, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let shell = shell.clone();
    let inner = m.queue_width - m.space_6 * 2.;
    let mut col = div()
        .id("queue-panel")
        .flex()
        .flex_col()
        .flex_none()
        .w(m.queue_width)
        .h_full()
        .gap(m.space_4)
        .px(m.space_6)
        .pt(m.space_6)
        .pb(m.bar_clearance())
        .border_l_1()
        .border_color(c.separator)
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(m.text_title - gpui::px(2.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text)
                        .child("Sada svira"),
                )
                .child(
                    IconButton::new("queue-close", IconName::Close)
                        .on_click(move |_, cx| shell.update(cx, |s, cx| s.toggle_queue(cx))),
                ),
        );
    match &vm.current {
        Some(cur) => {
            col = col
                .child(Cover::new(cur.cover_seed.clone(), inner).radius(m.radius_lg))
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
            col = col.child(
                div()
                    .text_size(m.text_base)
                    .text_color(c.text_muted)
                    .child("Pusti pesmu da bi se pojavila ovde."),
            );
        }
    }
    if !vm.up_next.is_empty() {
        col = col
            .child(section_label(t, "Sledeće u redu").mt(m.space_3))
            .children(vm.up_next.iter().map(|e| entry_row(e, t)));
    }
    if !vm.next_in_context.is_empty() {
        col = col
            .child(section_label(t, "Sledeće").mt(m.space_3))
            .children(vm.next_in_context.iter().map(|e| entry_row(e, t)));
    }
    col
}
