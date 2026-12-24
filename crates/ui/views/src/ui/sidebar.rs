//! Thin icon rail on the left: Home, Search and Liked Songs on top, Settings at
//! the bottom. The library itself lives on the home screen.

use crate::shell_vm::ShellVm;
use crate::vm::{NavSection, SidebarVm};
use duckify_components::{Icon, IconName};
use duckify_theme::Theme;
use gpui::{deferred, div, prelude::*, px, AnyElement, Entity, Pixels, SharedString};

/// Size of a rail button and its icon.
const BUTTON: Pixels = px(44.);
const ICON: Pixels = px(20.);
/// Height of the label shown next to a rail button.
const TOOLTIP: Pixels = px(28.);

fn icon(s: NavSection, selected: bool) -> IconName {
    match s {
        NavSection::Home if selected => IconName::HomeFilled,
        NavSection::Home => IconName::Home,
        NavSection::Saved if selected => IconName::HeartFilled,
        NavSection::Saved => IconName::Heart,
        NavSection::Library => IconName::Library,
        NavSection::Search => IconName::Search,
        NavSection::Settings => IconName::Settings,
    }
}

/// One icon button; the label shows as a tooltip to the right on hover.
fn rail_button(
    section: NavSection,
    selected: bool,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let shell = shell.clone();
    let group: SharedString = format!("rail-{section:?}").into();
    let hover = c.card_hover;
    div()
        .id(SharedString::from(format!("rail-btn-{section:?}")))
        .group(group.clone())
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(BUTTON)
        .rounded(m.control_radius(BUTTON))
        .cursor_pointer()
        .when(selected, |d| d.bg(c.accent))
        .when(!selected, |d| d.hover(move |s| s.bg(hover)))
        .child(
            Icon::new(icon(section, selected))
                .size(ICON)
                .color(if selected { c.on_accent } else { c.text_muted }),
        )
        .child(
            deferred(
                div()
                    .absolute()
                    .left(BUTTON + m.space_3)
                    .top((BUTTON - TOOLTIP) / 2.)
                    .h(TOOLTIP)
                    .px(m.space_4)
                    .flex()
                    .items_center()
                    .rounded(m.control_radius(TOOLTIP))
                    .bg(c.card_hover)
                    .border_1()
                    .border_color(c.separator)
                    .text_size(m.text_small)
                    .text_color(c.text)
                    .whitespace_nowrap()
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .child(section.label()),
            )
            .with_priority(1),
        )
        .on_click(move |_, _, cx| shell.update(cx, |s, cx| s.navigate(section.route(), cx)))
        .into_any_element()
}

/// A rounded column holding rail buttons.
fn pill(children: Vec<AnyElement>, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(m.space_3)
        .p(m.space_2)
        .rounded(m.control_radius(BUTTON) + m.space_2)
        .bg(c.card)
        .children(children)
}

pub fn render(vm: &SidebarVm, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let m = t.metrics.clone();
    let (main_nav, bottom_nav): (Vec<_>, Vec<_>) = vm
        .nav
        .iter()
        .partition(|n| n.section != NavSection::Settings);
    let buttons = |v: Vec<&crate::vm::NavEntry>| -> Vec<AnyElement> {
        v.into_iter()
            .map(|n| rail_button(n.section, n.selected, shell, t))
            .collect()
    };

    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .w(m.sidebar_width)
        .h_full()
        .pb(m.space_4)
        // macOS: room for the traffic lights; also a drag area for the window.
        .child(
            div()
                .w_full()
                .h(if m.traffic_light_inset > Pixels::ZERO {
                    m.titlebar_height
                } else {
                    m.space_3
                })
                .flex_none()
                .window_control_area(gpui::WindowControlArea::Drag),
        )
        .child(pill(buttons(main_nav), t))
        .child(
            div()
                .flex_1()
                .w_full()
                .window_control_area(gpui::WindowControlArea::Drag),
        )
        .when(!bottom_nav.is_empty(), |d| {
            d.child(pill(buttons(bottom_nav), t))
        })
}
