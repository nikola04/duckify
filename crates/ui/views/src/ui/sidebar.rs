//! Sidebar: Home and Search on top, then the library (Liked Songs, folders,
//! playlists) with larger covers. Playlists drag into and out of folders.

use crate::shell_vm::{MenuKind, ShellVm};
use crate::vm::{LibraryEntry, NavSection, PlaylistEntry, Route, SidebarVm};
use duckify_components::{Cover, Icon, IconButton, IconName, NavItem, NavLeading, TextField};
use duckify_domain::PlaylistId;
use duckify_theme::{ActiveTheme, Theme};
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Context, Div, Entity,
    FontWeight, MouseButton, Pixels, SharedString, Stateful, Window,
};

/// Height of a library row and its cover.
const ROW: Pixels = px(56.);
const COVER: Pixels = px(44.);
/// Indent of playlists inside an open folder.
const INDENT: Pixels = px(14.);

fn icon(s: NavSection) -> IconName {
    match s {
        NavSection::Home => IconName::Home,
        NavSection::Saved => IconName::Heart,
        NavSection::Search => IconName::Search,
        NavSection::Settings => IconName::Settings,
    }
}

/// A playlist being dragged in the sidebar.
#[derive(Clone)]
pub struct DraggedPlaylist {
    pub id: PlaylistId,
    pub name: SharedString,
}

/// What follows the pointer while a playlist is dragged.
struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (t.colors, t.metrics.clone());
        div()
            .px(m.space_4)
            .py(m.space_2)
            .rounded(m.radius_md)
            .bg(c.panel)
            .border_1()
            .border_color(c.separator)
            .text_size(m.text_small)
            .text_color(c.text)
            .child(self.0.clone())
    }
}

/// One library row: cover, name, muted subtitle.
fn row_base(id: impl Into<gpui::ElementId>, selected: bool, t: &Theme) -> Stateful<Div> {
    let (c, m) = (t.colors, t.metrics.clone());
    let hover = c.hover;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(m.space_4)
        .w_full()
        .h(ROW)
        .px(m.space_3)
        .rounded(m.radius_md)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .when(selected, |d| d.bg(c.selected))
}

fn labels(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    selected: bool,
    t: &Theme,
) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(Pixels::ZERO)
        .gap(px(1.))
        .child(
            div()
                .truncate()
                .text_size(m.text_base - px(1.))
                .text_color(if selected { c.accent_text } else { c.text })
                .child(title.into()),
        )
        .child(
            div()
                .truncate()
                .text_size(m.text_xs)
                .text_color(c.text_muted)
                .child(subtitle.into()),
        )
}

fn playlist_row(p: &PlaylistEntry, indent: bool, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let m = t.metrics.clone();
    let (open, menu) = (shell.clone(), shell.clone());
    let (id, id2) = (p.id.clone(), p.id.clone());
    let drag = DraggedPlaylist {
        id: p.id.clone(),
        name: p.name.clone().into(),
    };
    row_base(
        SharedString::from(format!("lib-pl-{}", p.id)),
        p.selected,
        t,
    )
    .when(indent, |d| d.pl(m.space_3 + INDENT))
    .child(
        Cover::new(p.id.to_string(), COVER)
            .url(p.cover_url.clone())
            .radius(m.radius_sm + px(1.)),
    )
    .child(labels(p.name.clone(), p.subtitle.clone(), p.selected, t))
    .on_click(move |_, _, cx| open.update(cx, |s, cx| s.navigate(Route::Playlist(id.clone()), cx)))
    .on_mouse_down(MouseButton::Right, move |e, _, cx| {
        let pos = e.position;
        menu.update(cx, |s, cx| {
            s.open_menu(MenuKind::Playlist(id2.clone()), pos, cx)
        });
    })
    .on_drag(drag, |d, _, _, cx| cx.new(|_| DragPreview(d.name.clone())))
    .into_any_element()
}

fn saved_row(selected: bool, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let open = shell.clone();
    row_base("lib-saved", selected, t)
        .child(
            div()
                .flex_none()
                .size(COVER)
                .rounded(m.radius_sm + px(1.))
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(c.accent, 0.),
                    linear_color_stop(c.accent_text, 1.),
                ))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::HeartFilled)
                        .size(m.icon_md)
                        .color(gpui::white()),
                ),
        )
        .child(labels(
            duckify_i18n::t("nav.saved"),
            duckify_i18n::t("sidebar.kind_playlist"),
            selected,
            t,
        ))
        .on_click(move |_, _, cx| open.update(cx, |s, cx| s.navigate(Route::Saved, cx)))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn folder_rows(
    id: u64,
    name: &str,
    open: bool,
    children: &[PlaylistEntry],
    rename: Option<&Entity<TextField>>,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> Vec<AnyElement> {
    let (c, m) = (t.colors, t.metrics.clone());
    let (toggle, menu, drop) = (shell.clone(), shell.clone(), shell.clone());
    let accent = c.selected;
    let title: AnyElement = match rename {
        Some(field) => {
            // Clicking elsewhere keeps what was typed.
            let (f, done) = (field.clone(), shell.clone());
            div()
                .flex_1()
                .min_w(Pixels::ZERO)
                .child(field.clone())
                .on_mouse_down_out(move |_, _, cx| {
                    let text = f.read(cx).text().to_string();
                    done.update(cx, |s, cx| s.finish_rename(Some(text), cx));
                })
                .into_any_element()
        }
        None => labels(
            name.to_string(),
            duckify_i18n::tf("sidebar.folder_count", &[("n", &children.len())]),
            false,
            t,
        )
        .into_any_element(),
    };
    let header = row_base(SharedString::from(format!("lib-folder-{id}")), false, t)
        .child(
            div()
                .flex_none()
                .size(COVER)
                .rounded(m.radius_sm + px(1.))
                .bg(c.hover)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Folder)
                        .size(m.icon_md)
                        .color(c.text_muted),
                ),
        )
        .child(title)
        .child(
            div().flex_none().when(!open, |d| d.opacity(0.6)).child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(m.icon_sm)
                .color(c.text_muted),
            ),
        )
        .on_click(move |_, _, cx| toggle.update(cx, |s, cx| s.toggle_folder(id, cx)))
        .on_mouse_down(MouseButton::Right, move |e, _, cx| {
            let pos = e.position;
            menu.update(cx, |s, cx| s.open_menu(MenuKind::Folder(id), pos, cx));
        })
        .drag_over::<DraggedPlaylist>(move |s, _, _, _| s.bg(accent))
        .on_drop(move |d: &DraggedPlaylist, _, cx| {
            drop.update(cx, |s, cx| s.move_playlist(d.id.clone(), Some(id), cx))
        })
        .into_any_element();
    let mut rows = vec![header];
    if open {
        rows.extend(children.iter().map(|p| playlist_row(p, true, shell, t)));
    }
    rows
}

pub fn render(
    vm: &SidebarVm,
    shell: &Entity<ShellVm>,
    rename: Option<(u64, &Entity<TextField>)>,
    t: &Theme,
) -> impl IntoElement {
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

    let root_drop = shell.clone();
    let rows: Vec<AnyElement> = vm
        .library
        .iter()
        .flat_map(|e| match e {
            LibraryEntry::Saved { selected } => vec![saved_row(*selected, shell, t)],
            LibraryEntry::Folder {
                id,
                name,
                open,
                children,
            } => folder_rows(
                *id,
                name,
                *open,
                children,
                rename.filter(|(r, _)| r == id).map(|(_, f)| f),
                shell,
                t,
            ),
            LibraryEntry::Playlist(p) => vec![playlist_row(p, false, shell, t)],
        })
        .collect();

    let library = div()
        .id("sidebar-library")
        .flex()
        .flex_col()
        .flex_1()
        .px(m.space_3)
        .pb(m.space_4)
        .overflow_y_scroll()
        .children(rows)
        .when(vm.loading, |d| {
            d.child(
                div()
                    .px(m.space_3)
                    .py(m.space_3)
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
        })
        // Dropped anywhere outside a folder: back to the top level.
        .on_drop(move |d: &DraggedPlaylist, _, cx| {
            root_drop.update(cx, |s, cx| s.move_playlist(d.id.clone(), None, cx))
        });

    let create = shell.clone();
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .pt(m.space_4)
        .pb(m.space_2)
        .pl(m.space_6)
        .pr(m.space_4)
        .child(
            div()
                .flex()
                .items_center()
                .gap(m.space_3)
                .text_size(m.text_small)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.text_muted)
                .child(
                    Icon::new(IconName::Library)
                        .size(m.icon_md)
                        .color(c.text_muted),
                )
                .child(duckify_i18n::t("sidebar.library")),
        )
        .child(
            IconButton::new("library-create", IconName::Plus)
                .size(m.icon_button - px(4.))
                .icon_size(m.icon_sm)
                .color(c.text_muted)
                .on_click(move |w, cx| {
                    let pos = w.mouse_position();
                    create.update(cx, |s, cx| s.open_menu(MenuKind::Create, pos, cx));
                }),
        );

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
        .when(m.traffic_light_inset > Pixels::ZERO, |d| {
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
        .child(div().mx(m.space_6).mt(m.space_3).h(px(1.)).bg(c.separator))
        .child(header)
        .child(library)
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
