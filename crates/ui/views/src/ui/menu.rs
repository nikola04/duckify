//! Popup menus: "+" in the library, right-click on a playlist, folder or track.
//! One menu at a time; it closes on a pick or a click outside it.

use crate::shell_vm::{Menu, MenuKind, ShellVm};
use crate::vm::Route;
use duckify_app::QueueLocation;
use duckify_components::{Icon, IconName};
use duckify_theme::Theme;
use gpui::{
    anchored, deferred, div, point, prelude::*, px, Anchor, Animation, AnimationExt, AnyElement,
    App, BoxShadow, Entity, SharedString, Window,
};
use std::rc::Rc;

/// How many artists of one song the menu offers to open.
const MAX_ARTISTS: usize = 4;

type Pick = Rc<dyn Fn(&mut Window, &mut App)>;

struct Item {
    icon: Option<IconName>,
    label: String,
    hint: Option<String>,
    danger: bool,
    /// Keeps the menu open (it changes the menu itself).
    keep: bool,
    pick: Pick,
}

impl Item {
    fn new(label: String, pick: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self {
            icon: None,
            label,
            hint: None,
            danger: false,
            keep: false,
            pick: Rc::new(pick),
        }
    }

    fn icon(mut self, i: IconName) -> Self {
        self.icon = Some(i);
        self
    }

    fn hint(mut self, h: String) -> Self {
        self.hint = Some(h);
        self
    }

    fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    fn keep(mut self) -> Self {
        self.keep = true;
        self
    }
}

enum Entry {
    Item(Item),
    Separator,
    Note(String),
}

fn t(key: &str) -> String {
    duckify_i18n::t(key)
}

fn remove_queue_item(shell: &Entity<ShellVm>, location: QueueLocation) -> Entry {
    let shell = shell.clone();
    Entry::Item(
        Item::new(t("menu.remove_from_queue"), move |_, cx| {
            shell.update(cx, |s, cx| s.remove_from_queue(location.clone(), cx))
        })
        .icon(IconName::Trash)
        .danger(),
    )
}

/// The menu's entries for what was right-clicked.
fn entries(kind: &MenuKind, shell: &Entity<ShellVm>, cx: &App) -> Vec<Entry> {
    let s = shell.clone();
    let vm = shell.read(cx);
    match kind {
        MenuKind::Create => {
            let s2 = s.clone();
            vec![
                Entry::Item(
                    Item::new(t("sidebar.create_playlist"), move |_, cx| {
                        s.update(cx, |s, cx| s.create_playlist(Vec::new(), cx))
                    })
                    .icon(IconName::Plus)
                    .hint(t("sidebar.create_playlist_hint")),
                ),
                Entry::Item(
                    Item::new(t("sidebar.create_folder"), move |_, cx| {
                        s2.update(cx, |s, cx| s.create_folder(cx))
                    })
                    .icon(IconName::Folder)
                    .hint(t("sidebar.create_folder_hint")),
                ),
            ]
        }
        MenuKind::Playlist(id) => {
            let layout = vm.layout();
            let current = layout.folder_of(id);
            let mut out = Vec::new();
            // On the playlist's own page "Open" would do nothing.
            if *vm.route() != Route::Playlist(id.clone()) {
                let (s, id) = (s.clone(), id.clone());
                out.push(Entry::Item(
                    Item::new(t("sidebar.open"), move |_, cx| {
                        s.update(cx, |s, cx| {
                            s.close_menu(cx);
                            s.navigate(Route::Playlist(id.clone()), cx)
                        })
                    })
                    .icon(IconName::Play),
                ));
            }
            let folders: Vec<_> = layout
                .folders
                .iter()
                .filter(|f| Some(f.id) != current)
                .map(|f| (f.id, f.name.clone()))
                .collect();
            if !folders.is_empty() || current.is_some() {
                out.push(Entry::Separator);
            }
            for (fid, name) in folders {
                let (s, id) = (s.clone(), id.clone());
                out.push(Entry::Item(
                    Item::new(
                        duckify_i18n::tf("sidebar.move_to", &[("name", &name)]),
                        move |_, cx| {
                            s.update(cx, |s, cx| s.move_playlist(id.clone(), Some(fid), cx))
                        },
                    )
                    .icon(IconName::Folder),
                ));
            }
            if current.is_some() {
                let (s, id) = (s.clone(), id.clone());
                out.push(Entry::Item(Item::new(
                    t("sidebar.remove_from_folder"),
                    move |_, cx| s.update(cx, |s, cx| s.move_playlist(id.clone(), None, cx)),
                )));
            }
            if !out.is_empty() {
                out.push(Entry::Separator);
            }
            {
                let (s, id) = (s.clone(), id.clone());
                let own = owns_playlist(vm, &id);
                out.push(Entry::Item(
                    Item::new(
                        t(if own {
                            "menu.delete_playlist"
                        } else {
                            "menu.remove_from_library"
                        }),
                        move |_, cx| s.update(cx, |s, cx| s.ask_delete_playlist(id.clone(), cx)),
                    )
                    .icon(IconName::Trash)
                    .danger()
                    .keep(),
                ));
            }
            out
        }
        MenuKind::DeletePlaylist(id) => {
            let name = vm
                .state()
                .library
                .playlists
                .loaded()
                .and_then(|ps| ps.iter().find(|p| &p.id == id))
                .map_or_else(|| id.to_string(), |p| p.name.clone());
            let own = owns_playlist(vm, id);
            let question = if own {
                duckify_i18n::tf("menu.delete_confirm", &[("name", &name)])
            } else {
                duckify_i18n::tf("menu.remove_confirm", &[("name", &name)])
            };
            let (s2, id2) = (s.clone(), id.clone());
            let mut out = vec![Entry::Note(question)];
            out.push(Entry::Item(
                Item::new(
                    t(if own { "menu.delete" } else { "menu.remove" }),
                    move |_, cx| s.update(cx, |s, cx| s.delete_playlist(id2.clone(), cx)),
                )
                .icon(IconName::Trash)
                .hint(t("menu.delete_confirm_hint"))
                .danger(),
            ));
            out.push(Entry::Item(Item::new(t("menu.cancel"), move |_, cx| {
                s2.update(cx, |s, cx| s.close_menu(cx))
            })));
            out
        }
        MenuKind::Folder(id) => {
            let (id, s2) = (*id, s.clone());
            vec![
                Entry::Item(
                    Item::new(t("sidebar.rename"), move |_, cx| {
                        s.update(cx, |s, cx| s.start_rename(id, cx))
                    })
                    .icon(IconName::Pencil),
                ),
                Entry::Item(
                    Item::new(t("sidebar.delete_folder"), move |_, cx| {
                        s2.update(cx, |s, cx| s.delete_folder(id, cx))
                    })
                    .icon(IconName::Trash)
                    .danger(),
                ),
            ]
        }
        MenuKind::EqProfile(name) => {
            let (s2, old, name) = (s.clone(), name.clone(), name.clone());
            vec![
                Entry::Item(
                    Item::new(t("sidebar.rename"), move |window, cx| {
                        s.update(cx, |s, cx| s.start_eq_name(Some(old.clone()), window, cx))
                    })
                    .icon(IconName::Pencil),
                ),
                Entry::Item(
                    Item::new(t("eq.delete"), move |_, cx| {
                        s2.update(cx, |s, cx| s.ask_delete_eq_profile(name.clone(), cx))
                    })
                    .icon(IconName::Trash)
                    .danger()
                    .keep(),
                ),
            ]
        }
        MenuKind::DeleteEqProfile(name) => {
            let (s2, name) = (s.clone(), name.clone());
            vec![
                Entry::Note(duckify_i18n::tf("menu.delete_confirm", &[("name", &name)])),
                Entry::Item(
                    Item::new(t("menu.delete"), move |_, cx| {
                        s.update(cx, |s, cx| s.delete_eq_profile(&name, cx))
                    })
                    .icon(IconName::Trash)
                    .hint(t("eq.delete_hint"))
                    .danger(),
                ),
                Entry::Item(Item::new(t("menu.cancel"), move |_, cx| {
                    s2.update(cx, |s, cx| s.close_menu(cx))
                })),
            ]
        }
        MenuKind::QueueTrack { location } => vec![remove_queue_item(&s, location.clone())],
        MenuKind::Track {
            track,
            from_playlist,
            queue_location,
            picking,
        } => {
            let me = match &vm.state().session {
                duckify_app::SessionStatus::LoggedIn(u) => Some(u.id.clone()),
                _ => None,
            };
            // Only playlists the user can change.
            let own: Vec<_> = vm
                .state()
                .library
                .playlists
                .loaded()
                .map(|ps| {
                    ps.iter()
                        .filter(|p| p.collaborative || Some(&p.owner.id) == me.as_ref())
                        .map(|p| (p.id.clone(), p.name.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let id = track.id.clone();
            if *picking {
                let mut out = vec![Entry::Item(
                    Item::new(t("menu.back"), {
                        let s = s.clone();
                        move |_, cx| s.update(cx, |s, cx| s.pick_playlist(cx))
                    })
                    .icon(IconName::Back)
                    .keep(),
                )];
                {
                    let (s, id) = (s.clone(), id.clone());
                    out.push(Entry::Item(
                        Item::new(t("menu.new_playlist"), move |_, cx| {
                            s.update(cx, |s, cx| s.create_playlist(vec![id.clone()], cx))
                        })
                        .icon(IconName::Plus),
                    ));
                }
                out.push(Entry::Separator);
                if own.is_empty() {
                    out.push(Entry::Note(t("menu.no_playlists")));
                }
                for (pid, name) in own {
                    let (s, id) = (s.clone(), id.clone());
                    out.push(Entry::Item(Item::new(name, move |_, cx| {
                        s.update(cx, |s, cx| s.add_to_playlist(pid.clone(), id.clone(), cx))
                    })));
                }
                return out;
            }
            let liked = vm.liked().contains(&id);
            let tr = (**track).clone();
            let mut out = Vec::new();
            {
                let (s, tr) = (s.clone(), tr.clone());
                out.push(Entry::Item(
                    Item::new(t("menu.play"), move |_, cx| {
                        s.update(cx, |s, cx| {
                            s.close_menu(cx);
                            s.play(std::slice::from_ref(&tr), 0, duckify_app::PlayContext::None);
                        })
                    })
                    .icon(IconName::Play),
                ));
            }
            {
                let (s, tr) = (s.clone(), tr.clone());
                out.push(Entry::Item(
                    Item::new(t("menu.play_next"), move |_, cx| {
                        s.update(cx, |s, cx| {
                            s.close_menu(cx);
                            s.app().play_next(std::slice::from_ref(&tr));
                        })
                    })
                    .icon(IconName::Next),
                ));
            }
            if let Some(location) = queue_location {
                out.push(remove_queue_item(&s, location.clone()));
            } else {
                let (s, tr) = (s.clone(), tr.clone());
                out.push(Entry::Item(
                    Item::new(t("menu.add_to_queue"), move |_, cx| {
                        s.update(cx, |s, cx| {
                            s.close_menu(cx);
                            s.app().enqueue(std::slice::from_ref(&tr));
                        })
                    })
                    .icon(IconName::Queue),
                ));
            }
            out.push(Entry::Separator);
            {
                let s = s.clone();
                out.push(Entry::Item(
                    Item::new(t("menu.add_to_playlist"), move |_, cx| {
                        s.update(cx, |s, cx| s.pick_playlist(cx))
                    })
                    .icon(IconName::Plus)
                    .keep(),
                ));
            }
            {
                let (s, id) = (s.clone(), id.clone());
                out.push(Entry::Item(
                    Item::new(
                        t(if liked { "menu.unlike" } else { "menu.like" }),
                        move |_, cx| {
                            s.update(cx, |s, cx| {
                                s.close_menu(cx);
                                s.toggle_like(id.clone(), cx);
                            })
                        },
                    )
                    .icon(if liked {
                        IconName::HeartFilled
                    } else {
                        IconName::Heart
                    }),
                ));
            }
            if let Some(pid) = from_playlist
                .as_ref()
                .filter(|p| own.iter().any(|(o, _)| o == *p))
            {
                let (s, id, pid) = (s.clone(), id.clone(), pid.clone());
                out.push(Entry::Item(
                    Item::new(t("menu.remove_from_this"), move |_, cx| {
                        s.update(cx, |s, cx| {
                            s.remove_from_playlist(pid.clone(), id.clone(), cx)
                        })
                    })
                    .icon(IconName::Trash)
                    .danger(),
                ));
            }
            // Local files name artists and an album without a page (empty ID).
            let artists: Vec<_> = tr
                .artists
                .iter()
                .filter(|a| !a.id.as_str().is_empty())
                .take(MAX_ARTISTS)
                .collect();
            let album = crate::vm::album_route(&tr);
            if album.is_some() || !artists.is_empty() {
                out.push(Entry::Separator);
            }
            for a in &artists {
                let label = if artists.len() == 1 {
                    t("menu.go_to_artist")
                } else {
                    duckify_i18n::tf("menu.go_to_artist_named", &[("name", &a.name)])
                };
                let (s, route) = (s.clone(), Route::Artist(a.id.clone()));
                out.push(Entry::Item(
                    Item::new(label, move |_, cx| {
                        s.update(cx, |s, cx| s.follow(route.clone(), cx))
                    })
                    .icon(IconName::Artist),
                ));
            }
            if let Some(album) = album {
                let s = s.clone();
                out.push(Entry::Item(
                    Item::new(t("menu.go_to_album"), move |_, cx| {
                        s.update(cx, |s, cx| s.follow(album.clone(), cx))
                    })
                    .icon(IconName::Album),
                ));
            }
            out
        }
    }
}

/// Whether the signed-in user owns the playlist (Delete vs Remove from library).
fn owns_playlist(vm: &ShellVm, id: &duckify_domain::PlaylistId) -> bool {
    let duckify_app::SessionStatus::LoggedIn(u) = &vm.state().session else {
        return false;
    };
    vm.state()
        .library
        .playlists
        .loaded()
        .and_then(|ps| ps.iter().find(|p| &p.id == id))
        .is_some_and(|p| p.owner.id == u.id)
}

/// The open menu, drawn above everything at the click position.
/// `closing`: `None` while open (it pops in once), or how far the fade-out
/// after closing has gone, 0..=1.
pub fn render(
    menu: &Menu,
    closing: Option<f32>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let close = shell.clone();
    let rows = entries(&menu.kind, shell, cx)
        .into_iter()
        .enumerate()
        .map(|(i, e)| match e {
            Entry::Separator => div()
                .my(m.space_2)
                .mx(m.space_3)
                .h(px(1.))
                .bg(c.separator)
                .into_any_element(),
            Entry::Note(text) => div()
                .px(m.space_4)
                .py(m.space_3)
                .text_size(m.text_small)
                .text_color(c.text_muted)
                .child(text)
                .into_any_element(),
            Entry::Item(item) => {
                let pick = item.pick.clone();
                let keep = item.keep;
                let close = shell.clone();
                let color = if item.danger { c.danger } else { c.text };
                div()
                    .id(SharedString::from(format!("menu-item-{i}")))
                    .flex()
                    .items_center()
                    .gap(m.space_4)
                    .px(m.space_3)
                    .py(m.space_2 + px(2.))
                    .rounded(m.radius_inner - m.space_2)
                    .cursor_pointer()
                    .text_size(m.text_small + px(0.5))
                    .text_color(color)
                    .hover(|s| s.bg(c.hover))
                    .child(div().w(m.icon_sm).flex_none().when_some(item.icon, |d, i| {
                        d.child(Icon::new(i).size(m.icon_sm).color(if item.danger {
                            c.danger
                        } else {
                            c.text_muted
                        }))
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().truncate().child(item.label))
                            .when_some(item.hint, |d, h| {
                                d.child(
                                    div().text_size(m.text_xs).text_color(c.text_muted).child(h),
                                )
                            }),
                    )
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        pick(w, cx);
                        if !keep {
                            close.update(cx, |s, cx| s.close_menu(cx));
                        }
                    })
                    .into_any_element()
            }
        });
    let panel = div()
        .id("popup-menu")
        .occlude()
        .min_w(px(220.))
        .max_w(px(320.))
        .max_h(px(420.))
        .overflow_y_scroll()
        .p(m.space_2)
        .rounded(m.radius_inner)
        .border(px(0.5))
        .border_color(c.bar_border)
        .bg(c.card)
        .shadow(vec![BoxShadow {
            color: c.bar_shadow,
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
            inset: false,
        }])
        .when(closing.is_none(), |d| {
            d.on_mouse_down_out(move |_, _, cx| close.update(cx, |s, cx| s.close_menu(cx)))
        })
        .children(rows);
    // Pops in: fades and drops a few pixels into place; fades out when closed.
    let panel = match closing {
        Some(p) => div()
            .relative()
            .opacity(1. - p)
            .top(px(-6. * p))
            .child(panel)
            .into_any_element(),
        None if cx.reduce_motion() => panel.into_any_element(),
        None => div()
            .relative()
            .child(panel)
            .with_animation(
                SharedString::from(format!(
                    "menu-in-{:?}-{:?}",
                    menu.position,
                    std::mem::discriminant(&menu.kind)
                )),
                Animation::new(std::time::Duration::from_millis(160))
                    .with_easing(gpui::ease_out_quint()),
                |d, v| d.opacity(v).top(px(-6. * (1. - v))),
            )
            .into_any_element(),
    };
    deferred(
        anchored()
            .position(menu.position)
            .anchor(Anchor::TopLeft)
            .snap_to_window_with_margin(px(8.))
            .child(panel),
    )
    .with_priority(2)
    .into_any_element()
}
