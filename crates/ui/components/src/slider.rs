//! Tanak slajder (3 px linija) za napredak pesme i jačinu zvuka.
//!
//! Klik postavlja vrednost, prevlačenje je menja. Kružić se vidi samo pod mišem.
//!
//! Kružić se kreće unutar linije (centar od `r` do `širina − r`), pa nikad ne
//! izlazi van nje; ista „staza“ se koristi i za preračun pozicije miša, tako da
//! kružić, popunjeni deo i vrednost uvek odgovaraju jedno drugom.

use crate::ValueHandler;
use duckify_theme::ActiveTheme;
use gpui::{
    canvas, div, prelude::*, relative, App, Bounds, DispatchPhase, ElementId, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, Window,
};
use std::cell::Cell;
use std::rc::Rc;

const GROUP: &str = "duckify-thin-slider";

/// Vrednost 0..=1 iz x koordinate u odnosu na liniju.
pub(crate) fn fraction(x: f32, left: f32, width: f32) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    ((x - left) / width).clamp(0.0, 1.0)
}

#[derive(IntoElement)]
pub struct ThinSlider {
    id: ElementId,
    value: f32,
    width: Option<Pixels>,
    on_change: Option<ValueHandler>,
}

impl ThinSlider {
    pub fn new(id: impl Into<ElementId>, value: f32) -> Self {
        Self {
            id: id.into(),
            value: if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            },
            width: None,
            on_change: None,
        }
    }

    /// Fiksna širina (bez nje slajder zauzima ostatak reda).
    pub fn width(mut self, w: Pixels) -> Self {
        self.width = Some(w);
        self
    }

    pub fn on_change(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ThinSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (t.colors, t.metrics.clone());
        let dragging = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        // (levo, širina) linije u koordinatama prozora, iz poslednjeg crtanja.
        let geom: Rc<Cell<(f32, f32)>> = Rc::new(Cell::new((0.0, 0.0)));

        let mut el = div()
            .id(self.id)
            .group(GROUP)
            .relative()
            .flex()
            .items_center()
            .h(m.slider_hit_height)
            .cursor_pointer();
        el = match self.width {
            Some(w) => el.w(w).flex_none(),
            None => el.flex_1().min_w(Pixels::ZERO),
        };

        let r = m.thumb_size / 2.;
        // Cela linija (pozadina).
        let track = div()
            .absolute()
            .left_0()
            .right_0()
            .h(m.track_thickness)
            .rounded(m.track_thickness)
            .bg(c.fill);
        // Popunjeni deo: od leve ivice linije do centra kružića.
        let fill = div()
            .absolute()
            .left(-r)
            .right(relative(1.0 - self.value))
            .h(m.track_thickness)
            .rounded(m.track_thickness)
            .bg(c.slider_fill);
        let thumb = div()
            .absolute()
            .left(relative(self.value))
            .ml(-r)
            .size(m.thumb_size)
            .rounded(m.thumb_size)
            .bg(c.slider_thumb)
            .opacity(if *dragging.read(cx) { 1. } else { 0. })
            .group_hover(GROUP, |s| s.opacity(1.));

        let g = geom.clone();
        let geom_down = geom.clone();
        let drag_down = dragging.clone();
        let on_change = self.on_change.clone();
        let drag = dragging.clone();
        let tracker = canvas(
            move |bounds: Bounds<Pixels>, _, _| {
                g.set((f32::from(bounds.origin.x), f32::from(bounds.size.width)));
            },
            move |_, _, window, _| {
                let Some(on_change) = on_change else { return };
                let (g2, d2) = (geom.clone(), drag.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !*d2.read(cx) {
                        return;
                    }
                    if e.pressed_button != Some(MouseButton::Left) {
                        d2.update(cx, |d, _| *d = false);
                        return;
                    }
                    let (left, width) = g2.get();
                    on_change(fraction(f32::from(e.position.x), left, width), window, cx);
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    if *drag.read(cx) {
                        drag.update(cx, |d, cx| {
                            *d = false;
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
        .size_full();

        // Staza kružića: linija umanjena za poluprečnik sa obe strane.
        let travel = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(r)
            .right(r)
            .flex()
            .items_center()
            .child(tracker)
            .child(fill)
            .child(thumb);
        el = el.child(track).child(travel);
        if let Some(f) = self.on_change {
            el = el.on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                drag_down.update(cx, |d, cx| {
                    *d = true;
                    cx.notify();
                });
                let (left, width) = geom_down.get();
                f(fraction(f32::from(e.position.x), left, width), w, cx);
            });
        }
        el
    }
}

#[cfg(test)]
mod tests {
    use super::fraction;

    #[test]
    fn fraction_clamps() {
        assert_eq!(fraction(50.0, 0.0, 100.0), 0.5);
        assert_eq!(fraction(-5.0, 0.0, 100.0), 0.0);
        assert_eq!(fraction(500.0, 0.0, 100.0), 1.0);
        assert_eq!(fraction(10.0, 0.0, 0.0), 0.0);
    }
}
