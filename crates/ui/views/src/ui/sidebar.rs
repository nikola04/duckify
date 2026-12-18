//! Sidebar: sekcije i plejliste.

use super::section_label;
use crate::shell_vm::ShellVm;
use crate::vm::{NavSection, Route, SidebarVm};
use duckify_components::{IconName, NavItem, NavLeading};
use duckify_theme::Theme;
use gpui::{div, prelude::*, Entity};

fn icon(s: NavSection) -> IconName {
    match s {
        NavSection::Home => IconName::Home,
        NavSection::Saved => IconName::Heart,
        NavSection::Search => IconName::Search,
        NavSection::Settings => IconName::Settings,
    }
}

pub fn render(vm: &SidebarVm, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let nav_item = |section: NavSection, selected: bool| {
        let shell = shell.clone();
        NavItem::new(
            section.label(),
            section.label(),
            NavLeading::Icon(icon(section)),
        )
        .selected(selected)
        .on_click(move |_, cx| shell.update(cx, |s, cx| s.navigate(section.route(), cx)))
    };

    let (main_nav, bottom_nav): (Vec<_>, Vec<_>) = vm
        .nav
        .iter()
        .partition(|n| n.section != NavSection::Settings);

    let playlists = div()
        .id("sidebar-playlists")
        .flex()
        .flex_col()
        .flex_1()
        .gap(m.space_1 / 2.)
        .px(m.space_3 + m.space_1)
        .pb(m.space_4)
        .overflow_y_scroll()
        .children(vm.playlists.iter().map(|p| {
            let shell = shell.clone();
            let id = p.id.clone();
            NavItem::new(
                gpui::SharedString::from(format!("pl-{}", p.id)),
                p.name.clone(),
                NavLeading::Cover(p.id.to_string().into(), p.cover_url.clone().map(Into::into)),
            )
            .selected(p.selected)
            .on_click(move |_, cx| {
                shell.update(cx, |s, cx| s.navigate(Route::Playlist(id.clone()), cx))
            })
        }))
        .when(vm.loading, |d| {
            d.child(
                div()
                    .px(m.space_3)
                    .text_size(m.text_small)
                    .text_color(c.text_muted)
                    .child(duckify_i18n::t("common.loading")),
            )
        })
        .when_some(vm.error.clone(), |d, e| {
            d.child(
                div()
                    .px(m.space_3)
                    .text_size(m.text_small)
                    .text_color(c.danger)
                    .child(e),
            )
        });

    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(m.sidebar_width)
        .h_full()
        .bg(c.sidebar)
        .when(!t.is_windows(), |d| {
            d.border_r_1().border_color(c.separator)
        })
        // macOS: prostor za semafor; ujedno zona za prevlačenje prozora.
        .when(m.traffic_light_inset > gpui::Pixels::ZERO, |d| {
            d.child(
                div()
                    .h(m.titlebar_height)
                    .flex_none()
                    .window_control_area(gpui::WindowControlArea::Drag),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(m.space_1 / 2.)
                .px(m.space_3 + m.space_1)
                .py(m.space_2)
                .children(
                    main_nav
                        .into_iter()
                        .map(|n| nav_item(n.section, n.selected)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .pt(m.space_6)
                .pb(m.space_2)
                .px(m.space_6)
                .child(section_label(t, duckify_i18n::t("sidebar.playlists"))),
        )
        .child(playlists)
        .when(!bottom_nav.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .px(m.space_3 + m.space_1)
                    .py(m.space_3)
                    .children(
                        bottom_nav
                            .into_iter()
                            .map(|n| nav_item(n.section, n.selected)),
                    ),
            )
        })
}
