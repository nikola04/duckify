//! Tanak slajder (3 px linija) za napredak pesme i jačinu zvuka.
//!
//! Klik postavlja vrednost, prevlačenje je menja. Sa `on_commit` vrednost se
//! samo prikazuje tokom povlačenja, pa se šalje tek na puštanje miša.
//!
//! Kružić se kreće unutar linije (centar od `r` do `širina − r`), pa nikad ne
//! izlazi van nje; ista „staza“ se koristi i za preračun pozicije miša. Popunjeni
//! deo ide celom dužinom linije: prazan je na 0 i pun na 1, a njegov kraj je uvek
//! ispod kružića.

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
    on_commit: Option<ValueHandler>,
}

#[derive(Default)]
struct SliderState {
    dragging: bool,
    preview: Option<f32>,
    /// Value before the commit and the committed one, until the model moves.
    pending_commit: Option<(f32, f32)>,
}

impl SliderState {
    /// What a slider with `on_commit` shows while the model says `model`: the value
    /// under the mouse, then the committed one until the model first moves. After that
    /// the commit is over, also when the model comes back to where it was before
    /// (the next song starts from the same place).
    fn shown(&mut self, model: f32) -> f32 {
        let near = |v: f32| (model - v).abs() < 0.001;
        if self
            .pending_commit
            .is_some_and(|(before, target)| !near(before) || near(target))
        {
            self.pending_commit = None;
        }
        self.preview
            .or(self.pending_commit.map(|(_, target)| target))
            .unwrap_or(model)
    }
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
            on_commit: None,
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

    /// Invokes once when the user releases the mouse. The slider previews its
    /// value while dragging without sending changes to the consumer.
    pub fn on_commit(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_commit = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ThinSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (t.colors, t.metrics.clone());
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| SliderState::default());
        let deferred = self.on_commit.is_some();
        let model_value = self.value;
        let value = if deferred {
            state.update(cx, |state, _| state.shown(model_value))
        } else {
            self.value
        };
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
        // Popunjeni deo, u odnosu na celu liniju.
        let fill = div()
            .absolute()
            .left_0()
            .right(relative(1.0 - value))
            .h(m.track_thickness)
            .rounded(m.track_thickness)
            .bg(c.slider_fill);
        let thumb = div()
            .absolute()
            .left(relative(value))
            .ml(-r)
            .size(m.thumb_size)
            .rounded(m.thumb_size)
            .bg(c.slider_thumb)
            .opacity(if state.read(cx).dragging { 1. } else { 0. })
            .group_hover(GROUP, |s| s.opacity(1.));

        let g = geom.clone();
        let geom_down = geom.clone();
        let drag_down = state.clone();
        let on_change = self.on_change.clone();
        let on_commit = self.on_commit.clone();
        let drag = state.clone();
        let tracker = canvas(
            move |bounds: Bounds<Pixels>, _, _| {
                g.set((f32::from(bounds.origin.x), f32::from(bounds.size.width)));
            },
            move |_, _, window, _| {
                if on_change.is_none() && on_commit.is_none() {
                    return;
                }
                let (g2, d2) = (geom.clone(), drag.clone());
                let change = on_change.clone();
                let has_commit = on_commit.is_some();
                let commit = on_commit.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !d2.read(cx).dragging {
                        return;
                    }
                    if e.pressed_button != Some(MouseButton::Left) {
                        d2.update(cx, |state, cx| {
                            state.dragging = false;
                            state.preview = None;
                            cx.notify();
                        });
                        return;
                    }
                    let (left, width) = g2.get();
                    let value = fraction(f32::from(e.position.x), left, width);
                    d2.update(cx, |state, cx| {
                        state.preview = Some(value);
                        if has_commit {
                            cx.notify();
                        }
                    });
                    if !has_commit {
                        if let Some(change) = &change {
                            change(value, window, cx);
                        }
                    }
                });
                let geom_up = geom.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, _, window, cx| {
                    if drag.read(cx).dragging {
                        let value = if commit.is_some() {
                            let (left, width) = geom_up.get();
                            Some(fraction(f32::from(e.position.x), left, width))
                        } else {
                            drag.read(cx).preview
                        };
                        drag.update(cx, |state, cx| {
                            state.dragging = false;
                            state.preview = None;
                            state.pending_commit = value
                                .filter(|_| commit.is_some())
                                .map(|value| (model_value, value));
                            cx.notify();
                        });
                        if let (Some(commit), Some(value)) = (&commit, value) {
                            commit(value, window, cx);
                        }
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
            .child(thumb);
        el = el.child(track).child(fill).child(travel);
        if self.on_change.is_some() || self.on_commit.is_some() {
            let on_change = self.on_change;
            let deferred = self.on_commit.is_some();
            el = el.on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                let (left, width) = geom_down.get();
                let value = fraction(f32::from(e.position.x), left, width);
                drag_down.update(cx, |state, cx| {
                    state.dragging = true;
                    state.preview = Some(value);
                    state.pending_commit = None;
                    cx.notify();
                });
                if !deferred {
                    if let Some(on_change) = &on_change {
                        on_change(value, w, cx);
                    }
                }
            });
        }
        el
    }
}

#[cfg(test)]
mod tests {
    use super::{fraction, SliderState};

    #[test]
    fn fraction_clamps() {
        assert_eq!(fraction(50.0, 0.0, 100.0), 0.5);
        assert_eq!(fraction(-5.0, 0.0, 100.0), 0.0);
        assert_eq!(fraction(500.0, 0.0, 100.0), 1.0);
        assert_eq!(fraction(10.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn committed_value_shows_only_until_the_model_moves() {
        let mut state = SliderState {
            preview: Some(0.7),
            ..SliderState::default()
        };
        assert_eq!(state.shown(0.0), 0.7, "under the mouse");
        state.preview = None;
        state.pending_commit = Some((0.0, 0.8));
        assert_eq!(state.shown(0.0), 0.8, "the seek is on its way");
        assert_eq!(state.shown(0.8), 0.8);
        // The next song starts at the value the seek started from.
        assert_eq!(state.shown(0.0), 0.0);
        assert_eq!(state.shown(0.1), 0.1);
    }
}
