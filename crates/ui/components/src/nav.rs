//! Stavka navigacije u sidebaru (sekcija ili plejlista).

use crate::{Cover, Handler, Icon, IconName};
use duckify_theme::ActiveTheme;
use gpui::{div, prelude::*, App, ElementId, Pixels, SharedString, Window};
use std::rc::Rc;

/// Šta stoji levo od naziva.
pub enum NavLeading {
    Icon(IconName),
    /// Mali omot plejliste: seme za gradijent i URL slike.
    Cover(SharedString, Option<SharedString>),
}

#[derive(IntoElement)]
pub struct NavItem {
    id: ElementId,
    label: SharedString,
    leading: NavLeading,
    selected: bool,
    on_click: Option<Handler>,
}

impl NavItem {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        leading: NavLeading,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            leading,
            selected: false,
            on_click: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for NavItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (t.colors, t.metrics.clone());
        let windows = t.is_windows();
        // Idle items are quiet (muted icon and text); the selected one is lit.
        let leading = match self.leading {
            NavLeading::Icon(i) => Icon::new(i)
                .size(m.icon_md)
                .color(if self.selected {
                    c.accent_text
                } else {
                    c.text_muted
                })
                .into_any_element(),
            NavLeading::Cover(seed, url) => Cover::new(seed, m.nav_cover)
                .url(url)
                .radius(m.radius_sm)
                .into_any_element(),
        };
        let (hover, text) = (c.hover, c.text);
        let mut el = div()
            .id(self.id)
            .relative()
            .flex()
            .items_center()
            .gap(m.space_3)
            .w_full()
            .h(m.nav_item_height)
            .px(m.space_3)
            .rounded(m.radius_md)
            .text_size(m.text_base - gpui::px(1.))
            .text_color(if self.selected { c.text } else { c.text_muted })
            .cursor_pointer()
            .hover(move |s| s.bg(hover).text_color(text))
            .child(leading)
            .child(
                div()
                    .flex_1()
                    .min_w(Pixels::ZERO)
                    .truncate()
                    .child(self.label),
            );
        if self.selected {
            el = if windows {
                // Windows 11: blaga pozadina + obojena traka levo.
                el.bg(c.hover).child(
                    div()
                        .absolute()
                        .left_0()
                        .top(m.nav_item_height / 4.)
                        .h(m.nav_item_height / 2.)
                        .w(m.nav_indicator_width)
                        .rounded(m.nav_indicator_width)
                        .bg(c.accent),
                )
            } else {
                el.bg(c.selected)
            };
        }
        if let Some(f) = self.on_click {
            el = el.on_click(move |_, w, cx| f(w, cx));
        }
        el
    }
}
