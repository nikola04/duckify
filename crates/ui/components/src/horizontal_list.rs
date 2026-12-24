//! A row of cards that scrolls sideways, with a mouse as well as a touchpad.
//!
//! While the pointer is over the row, round arrows show on the sides that have
//! more cards; a click glides about one row width and stops at the start of a
//! card. The row can also be dragged with the mouse. A card that has its own
//! `on_drag` keeps it: dragging such a card moves the card, not the row.
//!
//! A plain wheel still scrolls the page. Shift + wheel arrives from macOS and
//! Windows as sideways scrolling, so it needs nothing here.

use crate::{Icon, IconName};
use duckify_theme::{ActiveTheme, Theme};
use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, App, DispatchPhase, Div, ElementId, Entity,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, ScrollHandle,
    Stateful, Window,
};
use std::time::Instant;

const GROUP: &str = "duckify-horizontal-list";

/// How long the row glides after a click on an arrow.
const GLIDE_SECS: f32 = 0.35;

/// How far the pointer moves before a press becomes a drag. More than the
/// distance at which GPUI starts a card's own drag, so that one wins.
const DRAG_START: Pixels = px(5.);

/// Part of the row width to move when no card starts at a good place.
const STEP: f32 = 0.8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// Where to scroll from `current` for one click on an arrow, 0 being the start.
/// `starts` are the scroll positions that put each card at the left edge.
fn next_position(side: Side, current: f32, max: f32, width: f32, starts: &[f32]) -> f32 {
    let half = width / 2.;
    let target = match side {
        // The card that is cut off on the right becomes the first one.
        Side::Right => starts
            .iter()
            .copied()
            .filter(|s| (current + half..=current + width).contains(s))
            .reduce(f32::max)
            .unwrap_or(current + width * STEP),
        // As far back as the cards on screen now stay just out of view.
        Side::Left => starts
            .iter()
            .copied()
            .filter(|s| (current - width..=current - half).contains(s))
            .reduce(f32::min)
            .unwrap_or(current - width * STEP),
    };
    target.clamp(0., max.max(0.))
}

/// Which arrows have somewhere to go: (left, right).
fn arrows(position: f32, max: f32) -> (bool, bool) {
    (position > 1., position < max - 1.)
}

struct Glide {
    from: f32,
    to: f32,
    start: Instant,
}

struct Press {
    pointer: Pixels,
    position: f32,
    dragging: bool,
}

#[derive(Default)]
struct ListState {
    scroll: ScrollHandle,
    glide: Option<Glide>,
    press: Option<Press>,
    /// What [`arrows`] said after the last layout.
    arrows: (bool, bool),
}

impl ListState {
    fn position(&self) -> f32 {
        -f32::from(self.scroll.offset().x)
    }

    fn max(&self) -> f32 {
        f32::from(self.scroll.max_offset().x)
    }

    fn set_position(&self, position: f32) {
        let y = self.scroll.offset().y;
        let x = position.clamp(0., self.max());
        self.scroll.set_offset(point(px(-x), y));
    }

    fn step(&mut self, side: Side, motion: bool) {
        let first = self.scroll.bounds_for_item(0).map(|b| b.left());
        let starts: Vec<f32> = (0..self.scroll.children_count())
            .filter_map(|i| Some(f32::from(self.scroll.bounds_for_item(i)?.left() - first?)))
            .collect();
        let from = self.position();
        // A second click during a glide goes on from where the first one leads.
        let base = self.glide.as_ref().map_or(from, |g| g.to);
        let width = f32::from(self.scroll.bounds().size.width);
        let to = next_position(side, base, self.max(), width, &starts);
        if motion {
            self.glide = Some(Glide {
                from,
                to,
                start: Instant::now(),
            });
        } else {
            self.set_position(to);
        }
    }

    /// Moves the row along its glide; `true` while there is more to go.
    fn advance_glide(&mut self) -> bool {
        let Some(g) = &self.glide else {
            return false;
        };
        let t = (g.start.elapsed().as_secs_f32() / GLIDE_SECS).min(1.);
        let eased = 1. - (1. - t).powi(3);
        self.set_position(g.from + (g.to - g.from) * eased);
        if t >= 1. {
            self.glide = None;
        }
        self.glide.is_some()
    }
}

#[derive(IntoElement)]
pub struct HorizontalList {
    id: ElementId,
    gap: Pixels,
    padding: Pixels,
    arrow_center: Option<Pixels>,
    children: Vec<AnyElement>,
}

impl HorizontalList {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            gap: Pixels::ZERO,
            padding: Pixels::ZERO,
            arrow_center: None,
            children: Vec::new(),
        }
    }

    /// Space between the cards.
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap;
        self
    }

    /// Space before the first and after the last card.
    pub fn padding(mut self, padding: Pixels) -> Self {
        self.padding = padding;
        self
    }

    /// Distance from the top of the row to the middle of the arrows, e.g. the
    /// middle of the covers (without it, the middle of the row).
    pub fn arrow_center(mut self, y: Pixels) -> Self {
        self.arrow_center = Some(y);
        self
    }
}

impl ParentElement for HorizontalList {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

fn arrow(side: Side, center: Option<Pixels>, state: &Entity<ListState>, t: &Theme) -> Div {
    let m = &t.metrics;
    let size = m.icon_button + m.space_3;
    let state = state.clone();
    let (id, icon) = match side {
        Side::Left => ("scroll-left", IconName::Back),
        Side::Right => ("scroll-right", IconName::Forward),
    };
    let button: Stateful<Div> = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(size)
        .rounded(m.control_radius(size))
        .bg(gpui::white())
        .shadow_md()
        .cursor_pointer()
        .opacity(0.)
        .group_hover(GROUP, |s| s.opacity(0.95))
        .hover(|s| s.opacity(1.))
        // The card under the arrow must not be pressed too.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let motion = !cx.reduce_motion();
            state.update(cx, |s, cx| {
                s.step(side, motion);
                cx.notify();
            });
        })
        .child(Icon::new(icon).size(m.icon_md).color(gpui::black()));
    let holder = div().absolute().flex().items_center();
    let holder = match side {
        Side::Left => holder.left(m.space_4),
        Side::Right => holder.right(m.space_4),
    };
    match center {
        Some(y) => holder.top(y - size / 2.),
        None => holder.top_0().bottom_0(),
    }
    .child(button)
}

impl RenderOnce for HorizontalList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| ListState::default());
        if state.update(cx, |s, _| s.advance_glide()) {
            window.request_animation_frame();
        }
        let (left, right) = state.read(cx).arrows;
        let t = cx.theme();

        let (pressed, wheeled) = (state.clone(), state.clone());
        let row = div()
            .id("row")
            .flex()
            .items_start()
            .gap(self.gap)
            .px(self.padding)
            .overflow_x_scroll()
            // A vertical swipe must not move the row sideways.
            .restrict_scroll_to_axis()
            .track_scroll(&state.read(cx).scroll)
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
                pressed.update(cx, |s, _| {
                    s.glide = None;
                    s.press = Some(Press {
                        pointer: e.position.x,
                        position: s.position(),
                        dragging: false,
                    });
                });
            })
            .on_scroll(move |e: &ScrollEvent, window, cx| {
                let delta = e.delta.pixel_delta(window.line_height());
                if delta.x.abs() > delta.y.abs() {
                    wheeled.update(cx, |s, _| s.glide = None);
                }
            })
            .children(self.children);

        // Mouse listeners run from the last painted to the first. This one is
        // painted before the cards, so a card's own drag comes first.
        let moved = state.clone();
        let drag = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble || moved.read(cx).press.is_none() {
                        return;
                    }
                    let held = e.pressed_button == Some(MouseButton::Left);
                    let card_drag = cx.has_active_drag();
                    moved.update(cx, |s, cx| {
                        if !held || card_drag {
                            s.press = None;
                            return;
                        }
                        let Some(press) = &mut s.press else { return };
                        let by = e.position.x - press.pointer;
                        if !press.dragging && by.abs() < DRAG_START {
                            return;
                        }
                        press.dragging = true;
                        let position = press.position - f32::from(by);
                        s.set_position(position);
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .size_full();

        // Painted after the cards: ends a drag before the card under the
        // pointer takes the release for a click.
        let (measured, released) = (state.clone(), state.clone());
        let release = canvas(
            move |_, window, cx| {
                // The row was just laid out, so its size is known only now.
                let s = measured.read(cx);
                let now = arrows(s.position(), s.max());
                if now != s.arrows {
                    window.on_next_frame(move |_, cx| {
                        measured.update(cx, |s, cx| {
                            s.arrows = now;
                            cx.notify();
                        });
                    });
                }
            },
            move |_, (), window, _| {
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    let press = released.update(cx, |s, _| s.press.take());
                    if press.is_some_and(|p| p.dragging) {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full();

        div()
            .id(self.id)
            .group(GROUP)
            .relative()
            .child(drag)
            .child(row)
            .child(release)
            .when(left, |d| {
                d.child(arrow(Side::Left, self.arrow_center, &state, t))
            })
            .when(right, |d| {
                d.child(arrow(Side::Right, self.arrow_center, &state, t))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{arrows, next_position, Side};

    /// Ten cards of 100, seen through a row of 350: up to 650 to scroll.
    fn starts() -> Vec<f32> {
        (0..10).map(|i| i as f32 * 100.).collect()
    }

    #[test]
    fn right_puts_the_cut_card_first() {
        assert_eq!(next_position(Side::Right, 0., 650., 350., &starts()), 300.);
        assert_eq!(
            next_position(Side::Right, 600., 650., 350., &starts()),
            650.
        );
    }

    #[test]
    fn left_goes_back_without_skipping_cards() {
        assert_eq!(next_position(Side::Left, 650., 650., 350., &starts()), 300.);
        assert_eq!(next_position(Side::Left, 100., 650., 350., &starts()), 0.);
    }

    #[test]
    fn a_wide_item_is_crossed_in_steps() {
        // An open folder is one item wider than the row.
        let starts = [0., 2000.];
        assert_eq!(next_position(Side::Right, 0., 1900., 500., &starts), 400.);
        assert_eq!(next_position(Side::Left, 1000., 1900., 500., &starts), 600.);
    }

    #[test]
    fn arrows_show_only_where_there_is_more() {
        assert_eq!(arrows(0., 0.), (false, false));
        assert_eq!(arrows(0., 500.), (false, true));
        assert_eq!(arrows(200., 500.), (true, true));
        assert_eq!(arrows(500., 500.), (true, false));
    }
}
