//! Home: a greeting, a large hero card (what plays now, or Liked Songs), a row
//! of large playlist cards, and the library as a horizontal strip (Liked Songs,
//! folders, playlists). Playlists drag onto folders; right click opens menus.

use super::{links, load_failed, loading_indicator};
use crate::shell_vm::{MenuKind, ShellVm};
use crate::vm::{ArtistCard, LibraryEntry, PlaylistEntry, Route, SidebarVm};
use duckify_components::{Cover, Icon, IconButton, IconName, PillButton, PillStyle, TextField};
use duckify_domain::{ArtistRef, PlaylistId};
use duckify_theme::{ActiveTheme, Theme};
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Context, Div, Entity,
    FontWeight, Hsla, MouseButton, Pixels, SharedString, Stateful, Window,
};

/// Height of the hero card.
const HERO: Pixels = px(280.);
/// Side of a "for you" card.
const FEATURE: Pixels = px(210.);
/// How many playlists the "for you" row shows.
const FEATURE_COUNT: usize = 10;
/// Cover of a library strip card.
pub(super) const TILE: Pixels = px(148.);

/// What the hero card shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Hero {
    /// The song that plays (or is paused) now.
    NowPlaying {
        title: String,
        artists: Vec<ArtistRef>,
        seed: String,
        cover_url: Option<String>,
        playing: bool,
        /// Page of the album.
        album: Option<Route>,
    },
    /// Nothing plays: Liked Songs.
    Saved,
}

/// A playlist being dragged on the home screen.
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
            .rounded(m.radius_lg)
            .bg(c.card_hover)
            .border_1()
            .border_color(c.separator)
            .text_size(m.text_small)
            .text_color(c.text)
            .child(self.0.clone())
    }
}

/// A rounded section panel with a title row.
pub(super) fn section(title: Div, body: impl IntoElement, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .flex_col()
        .gap(m.space_4)
        .py(m.space_6)
        .rounded(m.radius_xl)
        .bg(c.card)
        .child(title.px(m.space_6))
        .child(body)
}

pub(super) fn section_title(text: impl Into<SharedString>, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div().flex().items_center().gap(m.space_3).child(
        div()
            .text_size(m.text_title)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c.text)
            .child(text.into()),
    )
}

/// Round white play button laid over a cover.
fn play_disc(id: impl Into<gpui::ElementId>, size: Pixels) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size)
        .rounded(size / 2.)
        .bg(gpui::white())
        .cursor_pointer()
        .shadow_md()
        .hover(|s| s.opacity(0.9))
        .child(
            Icon::new(IconName::Play)
                .size(size * 0.45)
                .color(gpui::black()),
        )
}

fn hero(h: &Hero, shell: &Entity<ShellVm>, t: &Theme, available_width: Pixels) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let (label, title, subtitle, seed, cover, art): (String, AnyElement, Div, String, _, bool) =
        match h {
            Hero::NowPlaying {
                title,
                artists,
                seed,
                cover_url,
                album,
                ..
            } => (
                duckify_i18n::t("home.now_playing"),
                links::title("hero-title", title.clone(), album.clone(), shell).into_any_element(),
                links::artists("hero-artists", artists, shell, t),
                seed.clone(),
                cover_url.clone(),
                true,
            ),
            Hero::Saved => (
                duckify_i18n::t("home.collection"),
                duckify_i18n::t("nav.saved").into_any_element(),
                div().truncate().child(duckify_i18n::t("home.saved_hint")),
                "duckify-saved".into(),
                None,
                false,
            ),
        };
    let buttons = match h {
        Hero::NowPlaying { playing, album, .. } => {
            let (s1, s2, s3) = (shell.clone(), shell.clone(), shell.clone());
            let album = album.clone();
            div()
                .flex()
                .gap(m.space_3)
                .child(
                    PillButton::new(
                        "hero-play",
                        duckify_i18n::t(if *playing { "home.pause" } else { "home.play" }),
                    )
                    .icon(if *playing {
                        IconName::Pause
                    } else {
                        IconName::Play
                    })
                    .style(PillStyle::Primary)
                    .on_click(move |_, cx| s1.read(cx).app().toggle_pause()),
                )
                .child(
                    PillButton::new("hero-lyrics", duckify_i18n::t("home.lyrics"))
                        .icon(IconName::Lyrics)
                        .on_click(move |_, cx| s2.update(cx, |s, cx| s.toggle_lyrics(cx))),
                )
                .when_some(album, |d, route| {
                    d.child(
                        PillButton::new("hero-album", duckify_i18n::t("home.open_album"))
                            .icon(IconName::Album)
                            .on_click(move |_, cx| {
                                s3.update(cx, |s, cx| s.navigate(route.clone(), cx))
                            }),
                    )
                })
        }
        Hero::Saved => {
            let (s1, s2) = (shell.clone(), shell.clone());
            div()
                .flex()
                .gap(m.space_3)
                .child(
                    PillButton::new("hero-play", duckify_i18n::t("home.play"))
                        .icon(IconName::Play)
                        .style(PillStyle::Primary)
                        .on_click(move |_, cx| {
                            s1.update(cx, |s, cx| s.open_and_play(Route::Saved, cx))
                        }),
                )
                .child(
                    PillButton::new("hero-open", duckify_i18n::t("home.open"))
                        .on_click(move |_, cx| s2.update(cx, |s, cx| s.navigate(Route::Saved, cx))),
                )
        }
    };

    // Preserve enough room for the title and action buttons as the content
    // column narrows. The image shrinks smoothly until it reaches a compact size.
    let preferred_art_size = HERO - m.space_8;
    let width_based_art_size = available_width - m.space_6 - m.space_6 - px(420.);
    let art_size = if width_based_art_size < preferred_art_size {
        if width_based_art_size < px(140.) {
            px(140.)
        } else {
            width_based_art_size
        }
    } else {
        preferred_art_size
    };
    let compact_art = art_size < preferred_art_size;

    let artwork: AnyElement = if art {
        Cover::new(seed.clone(), art_size)
            .url(cover)
            .radius(m.radius_xl - px(6.))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(art_size)
            .rounded(m.radius_xl - px(6.))
            .bg(linear_gradient(
                135.,
                linear_color_stop(c.accent, 0.),
                linear_color_stop(c.accent_text, 1.),
            ))
            .child(
                Icon::new(IconName::HeartFilled)
                    .size(px(72.))
                    .color(gpui::white()),
            )
            .into_any_element()
    };

    div()
        .relative()
        .flex()
        .items_center()
        .when(compact_art, |d| d.items_start())
        .gap(m.space_8)
        .h(HERO)
        .p(m.space_4)
        .pl(m.space_8)
        .rounded(m.radius_xl)
        .overflow_hidden()
        .bg(c.card)
        // A soft wash from the selected palette keeps the welcome/now playing
        // banner coordinated with the rest of the interface.
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(m.radius_xl)
                .bg(linear_gradient(
                    110.,
                    linear_color_stop(
                        Hsla {
                            a: 0.82,
                            ..c.header_tint
                        },
                        0.,
                    ),
                    linear_color_stop(
                        Hsla {
                            a: 0.12,
                            ..c.header_tint
                        },
                        1.,
                    ),
                )),
        )
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .justify_between()
                .flex_1()
                .min_w(Pixels::ZERO)
                .h_full()
                .py(m.space_4)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(m.space_2)
                        .child(
                            div()
                                .text_size(m.text_small)
                                .text_color(c.text_muted)
                                .child(label),
                        )
                        .child(
                            div()
                                .line_clamp(2)
                                .text_size(px(40.))
                                .line_height(px(46.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(c.text)
                                .child(title),
                        )
                        .child(subtitle.text_size(m.text_base).text_color(c.text_muted)),
                )
                .child(buttons),
        )
        .child(
            div()
                .relative()
                .when(compact_art, |d| d.mt(m.space_4))
                .child(artwork),
        )
        .into_any_element()
}

/// Large square card: cover, name on top, track count and a play button below.
fn feature_card(p: &PlaylistEntry, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let (open, play, menu) = (shell.clone(), shell.clone(), shell.clone());
    let (id, id2, id3) = (p.id.clone(), p.id.clone(), p.id.clone());
    let radius = m.radius_xl - px(4.);
    div()
        .id(SharedString::from(format!("feat-{}", p.id)))
        .relative()
        .flex_none()
        .size(FEATURE)
        .rounded(radius)
        .overflow_hidden()
        .cursor_pointer()
        .bg(c.card_hover)
        .child(
            Cover::new(p.id.to_string(), FEATURE)
                .url(p.cover_url_large.clone())
                .radius(radius),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(FEATURE * 0.32)
                .rounded_t(radius)
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(
                        Hsla {
                            a: 0.88,
                            ..c.header_tint
                        },
                        0.,
                    ),
                    linear_color_stop(
                        Hsla {
                            a: 0.,
                            ..c.header_tint
                        },
                        1.,
                    ),
                )),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(FEATURE * 0.32)
                .rounded_b(radius)
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(
                        Hsla {
                            a: 0.,
                            ..c.header_tint
                        },
                        0.,
                    ),
                    linear_color_stop(
                        Hsla {
                            a: 0.92,
                            ..c.header_tint
                        },
                        1.,
                    ),
                )),
        )
        .child(
            div()
                .absolute()
                .top(m.space_4)
                .left(m.space_4)
                .right(m.space_4)
                .line_clamp(2)
                .text_size(m.text_base + px(2.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(gpui::white())
                .child(p.name.clone()),
        )
        .child(
            div()
                .absolute()
                .bottom(m.space_4)
                .left(m.space_4)
                .right(m.space_4)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(m.text_small)
                        .text_color(Hsla {
                            a: 0.85,
                            ..gpui::white()
                        })
                        .child(duckify_i18n::tn("list.tracks", u64::from(p.tracks))),
                )
                .child(
                    play_disc(SharedString::from(format!("feat-play-{}", p.id)), px(40.)).on_click(
                        move |_, _, cx| {
                            cx.stop_propagation();
                            play.update(cx, |s, cx| {
                                s.open_and_play(Route::Playlist(id2.clone()), cx)
                            })
                        },
                    ),
                ),
        )
        .hover(|s| s.opacity(0.95))
        .on_click(move |_, _, cx| {
            open.update(cx, |s, cx| s.navigate(Route::Playlist(id.clone()), cx))
        })
        .on_mouse_down(MouseButton::Right, move |e, _, cx| {
            let pos = e.position;
            menu.update(cx, |s, cx| {
                s.open_menu(MenuKind::Playlist(id3.clone()), pos, cx)
            });
        })
        .into_any_element()
}

/// Shell of a library strip card: artwork on top, two lines of text below.
pub(super) fn tile(
    id: impl Into<gpui::ElementId>,
    art: impl IntoElement,
    title: AnyElement,
    subtitle: impl Into<SharedString>,
    selected: bool,
    t: &Theme,
) -> Stateful<Div> {
    let (c, m) = (t.colors, t.metrics.clone());
    let hover = c.card_hover;
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_none()
        .gap(m.space_3)
        .w(TILE + m.space_3 * 2.)
        .p(m.space_3)
        .rounded(m.radius_xl - px(6.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .when(selected, |d| d.bg(c.selected))
        .child(art)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w(Pixels::ZERO)
                .child(title)
                .child(
                    div()
                        .truncate()
                        .text_size(m.text_xs)
                        .text_color(c.text_muted)
                        .child(subtitle.into()),
                ),
        )
}

pub(super) fn tile_title(text: impl Into<SharedString>, t: &Theme) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .truncate()
        .text_size(m.text_base - px(1.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(c.text)
        .child(text.into())
        .into_any_element()
}

fn playlist_tile(p: &PlaylistEntry, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let m = t.metrics.clone();
    let (open, menu) = (shell.clone(), shell.clone());
    let (id, id2) = (p.id.clone(), p.id.clone());
    let drag = DraggedPlaylist {
        id: p.id.clone(),
        name: p.name.clone().into(),
    };
    tile(
        SharedString::from(format!("lib-pl-{}", p.id)),
        Cover::new(p.id.to_string(), TILE)
            .url(p.cover_url_large.clone())
            .radius(m.radius_lg + px(2.)),
        tile_title(p.name.clone(), t),
        p.subtitle.clone(),
        p.selected,
        t,
    )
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

fn artist_tile(a: &ArtistCard, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let (open, id) = (shell.clone(), a.id.clone());
    tile(
        SharedString::from(format!("home-artist-{}", a.id)),
        Cover::new(a.id.to_string(), TILE)
            .url(a.image_url.clone())
            .radius(TILE / 2.),
        tile_title(a.name.clone(), t),
        duckify_i18n::t("artist.kind"),
        false,
        t,
    )
    .on_click(move |_, _, cx| open.update(cx, |s, cx| s.navigate(Route::Artist(id.clone()), cx)))
    .into_any_element()
}

fn saved_tile(selected: bool, shell: &Entity<ShellVm>, t: &Theme) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let open = shell.clone();
    tile(
        "lib-saved",
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(TILE)
            .rounded(m.radius_lg + px(2.))
            .bg(linear_gradient(
                135.,
                linear_color_stop(c.accent, 0.),
                linear_color_stop(c.accent_text, 1.),
            ))
            .child(
                Icon::new(IconName::HeartFilled)
                    .size(px(44.))
                    .color(gpui::white()),
            ),
        tile_title(duckify_i18n::t("nav.saved"), t),
        duckify_i18n::t("sidebar.kind_playlist"),
        selected,
        t,
    )
    .on_click(move |_, _, cx| open.update(cx, |s, cx| s.navigate(Route::Saved, cx)))
    .into_any_element()
}

/// A folder card; open folders show their playlists right after it, on a tinted band.
#[allow(clippy::too_many_arguments)]
fn folder_tiles(
    id: u64,
    name: &str,
    open: bool,
    children: &[PlaylistEntry],
    rename: Option<&Entity<TextField>>,
    wrap: bool,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let (toggle, menu, drop) = (shell.clone(), shell.clone(), shell.clone());
    let accent = c.selected;
    let title: AnyElement = match rename {
        Some(field) => {
            // Clicking elsewhere keeps what was typed.
            let (f, done) = (field.clone(), shell.clone());
            div()
                .min_w(Pixels::ZERO)
                .child(field.clone())
                .on_mouse_down_out(move |_, _, cx| {
                    let text = f.read(cx).text().to_string();
                    done.update(cx, |s, cx| s.finish_rename(Some(text), cx));
                })
                .into_any_element()
        }
        None => tile_title(name.to_string(), t),
    };
    let art = div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(TILE)
        .rounded(m.radius_lg + px(2.))
        .bg(c.card_hover)
        .child(
            Icon::new(IconName::Folder)
                .size(px(48.))
                .color(c.text_muted),
        )
        .child(
            div().absolute().bottom(m.space_3).right(m.space_3).child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(m.icon_sm)
                .color(c.text_muted),
            ),
        );
    let card = tile(
        SharedString::from(format!("lib-folder-{id}")),
        art,
        title,
        duckify_i18n::tf("sidebar.folder_count", &[("n", &children.len())]),
        false,
        t,
    )
    .on_click(move |_, _, cx| toggle.update(cx, |s, cx| s.toggle_folder(id, cx)))
    .on_mouse_down(MouseButton::Right, move |e, _, cx| {
        let pos = e.position;
        menu.update(cx, |s, cx| s.open_menu(MenuKind::Folder(id), pos, cx));
    })
    .drag_over::<DraggedPlaylist>(move |s, _, _, _| s.bg(accent))
    .on_drop(move |d: &DraggedPlaylist, _, cx| {
        cx.stop_propagation();
        drop.update(cx, |s, cx| s.move_playlist(d.id.clone(), Some(id), cx))
    });
    if !open {
        return card.into_any_element();
    }
    div()
        .flex()
        .flex_none()
        .items_start()
        // In the full library grid an open folder takes a whole row and wraps.
        .when(wrap, |d| d.w_full().flex_wrap())
        .rounded(m.radius_xl - px(4.))
        .bg(c.hover)
        .child(card)
        .children(children.iter().map(|p| playlist_tile(p, shell, t)))
        .when(children.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .h(TILE)
                    .px(m.space_6)
                    .text_size(m.text_small)
                    .text_color(c.text_muted)
                    .child(duckify_i18n::t("home.folder_empty")),
            )
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    vm: &SidebarVm,
    greeting: &str,
    hero_vm: &Hero,
    artists: &[ArtistCard],
    rename: Option<(u64, &Entity<TextField>)>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    available_width: Pixels,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());

    let status = |d: Div| -> Div {
        if vm.loading {
            d.child(loading_indicator(t, "home-playlists-loading"))
        } else if vm.error.is_some() {
            // The error itself shows as a toast at the bottom.
            d.child(load_failed(t).px(m.space_6))
        } else {
            d
        }
    };

    let ready = !vm.loading && vm.error.is_none();

    let for_you = div()
        .id("home-for-you")
        .flex()
        .gap(m.space_4)
        .px(m.space_6)
        .overflow_x_scroll()
        // A vertical swipe must not move the row sideways.
        .restrict_scroll_to_axis()
        .children(
            vm.playlists
                .iter()
                .take(FEATURE_COUNT)
                .map(|p| feature_card(p, shell, t)),
        );

    let top_artists = div()
        .id("home-artists")
        .flex()
        .items_start()
        .gap(m.space_2)
        .px(m.space_4)
        .overflow_x_scroll()
        // A vertical swipe must not move the row sideways.
        .restrict_scroll_to_axis()
        .children(artists.iter().map(|a| artist_tile(a, shell, t)));

    let root_drop = shell.clone();
    let strip = div()
        .id("home-library")
        .flex()
        .items_start()
        .gap(m.space_2)
        .px(m.space_4)
        .overflow_x_scroll()
        // A vertical swipe must not move the row sideways.
        .restrict_scroll_to_axis()
        .children(library_items(vm, rename, false, shell, t))
        // Dropped anywhere outside a folder: back to the top level.
        .on_drop(move |d: &DraggedPlaylist, _, cx| {
            root_drop.update(cx, |s, cx| s.move_playlist(d.id.clone(), None, cx))
        });

    let all = shell.clone();
    let library_title = library_header(vm, None, shell, t).child(
        div()
            .id("library-show-all")
            .px(m.space_3)
            .py(m.space_2)
            .rounded(m.radius_lg)
            .cursor_pointer()
            .text_size(m.text_small)
            .text_color(c.text_muted)
            .hover(|s| s.opacity(0.8))
            .child(duckify_i18n::t("home.show_all"))
            .on_click(move |_, _, cx| all.update(cx, |s, cx| s.navigate(Route::Library, cx))),
    );

    div()
        .flex()
        .flex_col()
        .gap(m.space_6)
        .px(m.space_6)
        .pt(m.space_3)
        .child(
            div()
                .px(m.space_2)
                .text_size(px(28.))
                .font_weight(FontWeight::BOLD)
                .text_color(c.text)
                .child(greeting.to_string()),
        )
        .child(hero(hero_vm, shell, t, available_width))
        .when(ready && !vm.playlists.is_empty(), |d| {
            d.child(section(
                section_title(duckify_i18n::t("home.for_you"), t),
                for_you,
                t,
            ))
        })
        .when(!artists.is_empty(), |d| {
            d.child(section(
                section_title(duckify_i18n::t("home.artists"), t),
                top_artists,
                t,
            ))
        })
        .child(section(library_title, status(div()).child(strip), t))
}

/// Liked Songs, folders and top-level playlists as cards.
fn library_items(
    vm: &SidebarVm,
    rename: Option<(u64, &Entity<TextField>)>,
    wrap: bool,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> Vec<AnyElement> {
    vm.library
        .iter()
        .map(|e| match e {
            LibraryEntry::Saved { selected } => saved_tile(*selected, shell, t),
            LibraryEntry::Folder {
                id,
                name,
                open,
                children,
            } => folder_tiles(
                *id,
                name,
                *open,
                children,
                rename.filter(|(r, _)| r == id).map(|(_, f)| f),
                wrap,
                shell,
                t,
            ),
            LibraryEntry::Playlist(p) => playlist_tile(p, shell, t),
        })
        .collect()
}

/// "Library (n)" with the create button.
fn library_header(
    vm: &SidebarVm,
    // `None` leaves out the create button (home shows only "Show all").
    create_id: Option<&'static str>,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    let create = shell.clone();
    section_title(duckify_i18n::t("home.library"), t)
        .child(
            div()
                .text_size(m.text_title)
                .text_color(c.text_muted)
                .child(format!("({})", vm.playlists.len() + 1)),
        )
        .child(div().flex_1())
        .when_some(create_id, |d, create_id| {
            d.child(
                IconButton::new(create_id, IconName::Plus)
                    .size(m.icon_button + px(4.))
                    .icon_size(m.icon_md)
                    .color(c.text)
                    .on_click(move |w, cx| {
                        let pos = w.mouse_position();
                        create.update(cx, |s, cx| s.open_menu(MenuKind::Create, pos, cx));
                    }),
            )
        })
}

/// The full library page: everything as a wrapping grid of cards.
pub fn render_library(
    vm: &SidebarVm,
    rename: Option<(u64, &Entity<TextField>)>,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> impl IntoElement {
    let m = t.metrics.clone();
    let root_drop = shell.clone();
    let grid = div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap(m.space_2)
        .px(m.space_4)
        .children(library_items(vm, rename, true, shell, t))
        .on_drop(move |d: &DraggedPlaylist, _, cx| {
            root_drop.update(cx, |s, cx| s.move_playlist(d.id.clone(), None, cx))
        });
    let body = if vm.loading {
        div().child(loading_indicator(t, "library-loading"))
    } else if vm.error.is_some() {
        div().child(load_failed(t).px(m.space_6).pb(m.space_4))
    } else {
        div()
    }
    .child(grid);
    div()
        .flex()
        .flex_col()
        .px(m.space_6)
        .pt(m.space_3)
        .child(section(
            library_header(vm, Some("library-page-create"), shell, t),
            body,
            t,
        ))
}
