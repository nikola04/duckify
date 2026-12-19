//! Dugmad: ikonica i "pilula" sa tekstom.

use crate::{Handler, Icon, IconName};
use duckify_theme::ActiveTheme;
use gpui::{div, prelude::*, px, App, ElementId, FontWeight, Hsla, Pixels, SharedString, Window};
use std::rc::Rc;

/// Kvadratno dugme sa ikonicom (bez teksta). `pressed` boji ikonu akcentom.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: IconName,
    size: Option<Pixels>,
    icon_size: Option<Pixels>,
    color: Option<Hsla>,
    pressed: bool,
    on_click: Option<Handler>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: IconName) -> Self {
        Self {
            id: id.into(),
            icon,
            size: None,
            icon_size: None,
            color: None,
            pressed: false,
            on_click: None,
        }
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    pub fn icon_size(mut self, size: Pixels) -> Self {
        self.icon_size = Some(size);
        self
    }

    /// Boja ikone kad nije pritisnuto (podrazumevano sekundarni tekst).
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (&t.colors, &t.metrics);
        let size = self.size.unwrap_or(m.icon_button);
        let icon_color = if self.pressed {
            c.accent_text
        } else {
            self.color.unwrap_or(c.text_muted)
        };
        let hover = c.hover;
        let mut el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size)
            .rounded(size / 2.)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(
                Icon::new(self.icon)
                    .size(self.icon_size.unwrap_or(m.icon_sm))
                    .color(icon_color),
            );
        if let Some(f) = self.on_click {
            el = el.on_click(move |_, w, cx| {
                cx.stop_propagation();
                f(w, cx)
            });
        }
        el
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillStyle {
    /// Akcent pozadina (glavna radnja, npr. "Pusti").
    Primary,
    /// Siva pozadina (sporedna radnja).
    Secondary,
}

/// Zaobljeno dugme sa ikonicom i tekstom.
#[derive(IntoElement)]
pub struct PillButton {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    style: PillStyle,
    compact: bool,
    on_click: Option<Handler>,
}

impl PillButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            style: PillStyle::Secondary,
            compact: false,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn style(mut self, style: PillStyle) -> Self {
        self.style = style;
        self
    }

    /// Smaller pill for secondary actions in dense settings rows.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for PillButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (&t.colors, &t.metrics);
        let (bg, fg) = match self.style {
            PillStyle::Primary => (c.accent, c.on_accent),
            PillStyle::Secondary => (c.fill, c.text),
        };
        let radius = if t.is_windows() {
            m.radius_md
        } else {
            m.pill_height / 2.
        };
        let mut el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(if self.compact {
                m.space_2
            } else {
                m.space_2 + m.space_1
            })
            .h(if self.compact {
                m.pill_height - px(2.)
            } else {
                m.pill_height + px(4.)
            })
            .rounded(radius)
            .bg(bg)
            .text_color(fg)
            .text_size(if self.compact {
                m.text_small
            } else {
                m.text_base
            })
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|s| s.opacity(0.9));
        // With an icon the right side gets a little more room (optical balance);
        // plain text is centred with equal padding.
        el = if self.icon.is_some() {
            if self.compact {
                el.pl(m.space_4).pr(m.space_4 + m.space_2)
            } else {
                el.pl(m.space_4).pr(m.space_4 + m.space_2)
            }
        } else {
            el.px(if self.compact {
                m.space_4 + m.space_1
            } else {
                m.space_4 + m.space_1
            })
        };
        if let Some(icon) = self.icon {
            el = el.child(Icon::new(icon).size(m.icon_sm).color(fg));
        }
        el = el.child(self.label);
        if let Some(f) = self.on_click {
            el = el.on_click(move |_, w, cx| f(w, cx));
        }
        el
    }
}

type ToggleHandler = Box<dyn Fn(bool, &mut Window, &mut App) + 'static>;

/// On/off switch (track with a sliding knob).
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    on_toggle: Option<ToggleHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self {
            id: id.into(),
            on,
            on_toggle: None,
        }
    }

    /// Called with the new value.
    pub fn on_toggle(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = cx.theme().colors;
        let (w, h, pad) = (px(40.), px(24.), px(3.));
        let knob = h - pad * 2.;
        let on = self.on;
        let mut el = div()
            .id(self.id)
            .flex_none()
            .relative()
            .w(w)
            .h(h)
            .rounded(h / 2.)
            .bg(if on { c.accent } else { c.fill })
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .top(pad)
                    .left(if on { w - pad - knob } else { pad })
                    .size(knob)
                    .rounded(knob / 2.)
                    .bg(if on { c.on_accent } else { c.slider_thumb })
                    .shadow_sm(),
            );
        if let Some(f) = self.on_toggle {
            el = el.on_click(move |_, w, cx| f(!on, w, cx));
        }
        el
    }
}
