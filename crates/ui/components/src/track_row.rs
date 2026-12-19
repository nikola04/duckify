//! Red u listi pesama: broj, omot, naslov + izvođač, album, srce, trajanje.

use crate::{Cover, IconButton, IconName};
use duckify_theme::ActiveTheme;
use gpui::{div, prelude::*, px, App, ElementId, FontWeight, Pixels, SharedString, Window};
use std::rc::Rc;

/// Podaci za prikaz jednog reda (view model ih pravi iz domena).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackRowData {
    /// Redni broj od 1.
    pub number: usize,
    /// Seme za omot (ID pesme ili albuma).
    pub cover_seed: SharedString,
    /// URL omota (ako ga ima).
    pub cover_url: Option<SharedString>,
    pub title: SharedString,
    pub artist: SharedString,
    pub album: SharedString,
    pub duration: SharedString,
    /// Ova pesma trenutno svira.
    pub active: bool,
    pub liked: bool,
    pub playable: bool,
}

type RowHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct TrackRow {
    id: ElementId,
    data: TrackRowData,
    show_album: bool,
    on_play: Option<RowHandler>,
    on_like: Option<RowHandler>,
    on_menu: Option<MenuHandler>,
}

/// Right-click on a row, with the click position in the window.
type MenuHandler = Rc<dyn Fn(gpui::Point<Pixels>, &mut Window, &mut App)>;

impl TrackRow {
    pub fn new(id: impl Into<ElementId>, data: TrackRowData) -> Self {
        Self {
            id: id.into(),
            data,
            show_album: true,
            on_play: None,
            on_like: None,
            on_menu: None,
        }
    }

    pub fn show_album(mut self, show: bool) -> Self {
        self.show_album = show;
        self
    }

    /// Dupli klik na red ili jedan klik na dugme „Pusti“ (umesto broja).
    pub fn on_play(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_play = Some(Rc::new(f));
        self
    }

    /// Right-click: context menu at the given window position.
    pub fn on_menu(
        mut self,
        f: impl Fn(gpui::Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_menu = Some(Rc::new(f));
        self
    }

    pub fn on_like(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_like = Some(Rc::new(f));
        self
    }
}

/// Ime grupe reda (za prikaz dugmeta „Pusti“ na prelaz mišem).
const ROW_GROUP: &str = "track-row";

/// Širine kolona; zaglavlje liste koristi iste vrednosti.
pub mod columns {
    use gpui::{px, Pixels};
    pub const NUMBER: Pixels = px(32.);
    pub const LIKE: Pixels = px(34.);
    pub const DURATION: Pixels = px(60.);
    /// Udeo naslova naspram albuma (3 : 2).
    pub const TITLE_GROW: f32 = 3.;
    pub const ALBUM_GROW: f32 = 2.;
}

impl RenderOnce for TrackRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (t.colors, t.metrics.clone());
        let d = self.data;
        let title_color = if d.active { c.accent_text } else { c.text };
        let muted = if d.playable {
            c.text_muted
        } else {
            c.text_muted.opacity(0.5)
        };
        let hover = c.hover;
        let number: SharedString = if d.active {
            "♪".into()
        } else {
            d.number.to_string().into()
        };

        // Na prelaz mišem redni broj se menja u dugme „Pusti“ (jedan klik pušta).
        let play_btn = self.on_play.clone().map(|f| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .flex()
                .items_center()
                .invisible()
                .group_hover(ROW_GROUP, |s| s.visible())
                .child(
                    IconButton::new("row-play", IconName::Play)
                        .size(columns::NUMBER)
                        .icon_size(m.icon_sm)
                        .color(c.text)
                        .on_click(move |w, cx| f(w, cx)),
                )
        });
        let has_play = play_btn.is_some();
        let mut row = div()
            .id(self.id)
            .group(ROW_GROUP)
            .flex()
            .items_center()
            .gap(m.space_3)
            .h(m.row_height)
            .px(m.space_3)
            .rounded(m.radius_md + px(2.))
            .text_size(m.text_base)
            .text_color(muted)
            .hover(move |s| s.bg(hover))
            .when(d.active, |r| r.bg(c.selected))
            .child(
                div()
                    .relative()
                    .w(columns::NUMBER)
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .text_color(if d.active { c.accent_text } else { muted })
                    .child(
                        div()
                            .when(has_play, |d| d.group_hover(ROW_GROUP, |s| s.invisible()))
                            .child(number),
                    )
                    .children(play_btn),
            )
            .child(
                div()
                    .flex()
                    .flex_grow(columns::TITLE_GROW)
                    .flex_basis(Pixels::ZERO)
                    .min_w(Pixels::ZERO)
                    .items_center()
                    .gap(m.space_4 - m.space_1)
                    .child(Cover::new(d.cover_seed, m.row_cover).url(d.cover_url))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .min_w(Pixels::ZERO)
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if d.playable { title_color } else { muted })
                                    .child(d.title),
                            )
                            .child(div().truncate().text_size(m.text_small).child(d.artist)),
                    ),
            );
        if self.show_album {
            row = row.child(
                div()
                    .flex_grow(columns::ALBUM_GROW)
                    .flex_basis(Pixels::ZERO)
                    .min_w(Pixels::ZERO)
                    .truncate()
                    .child(d.album),
            );
        }
        let mut like = IconButton::new(
            "like",
            if d.liked {
                IconName::HeartFilled
            } else {
                IconName::Heart
            },
        )
        .size(columns::LIKE)
        .icon_size(m.icon_sm)
        .pressed(d.liked);
        if let Some(f) = self.on_like {
            like = like.on_click(move |w, cx| f(w, cx));
        }
        row = row.child(div().flex_none().child(like)).child(
            div()
                .w(columns::DURATION)
                .flex_none()
                .flex()
                .justify_end()
                .child(d.duration),
        );
        if let Some(f) = self.on_menu {
            row = row.on_mouse_down(gpui::MouseButton::Right, move |e, w, cx| {
                f(e.position, w, cx)
            });
        }
        if let Some(f) = self.on_play {
            row = row.on_click(move |e, w, cx| {
                if e.click_count() >= 2 {
                    f(w, cx)
                }
            });
        }
        row
    }
}
