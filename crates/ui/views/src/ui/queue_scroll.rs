//! Scroll of the queue list: rests at what comes next and glides back there when the
//! track changes, without taking the list from a listener who is looking through it.

use duckify_domain::TrackId;
use gpui::{point, px, Pixels, ScrollHandle, Window};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Child of the scrolled list that holds what comes next; the one before it holds
/// what was played.
const NEXT: usize = 1;
/// How long after the last scroll the list is left alone.
const IDLE: Duration = Duration::from_secs(5);
const GLIDE: Duration = Duration::from_millis(420);
/// Closer than this counts as being there.
const NEAR: Pixels = px(2.);

/// What the list does in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Stays where the listener left it.
    Leave,
    /// Stays for this frame; the next one knows the new layout.
    Measure,
    /// On its way to what comes next.
    Glide(Pixels),
    /// At what comes next, whatever is added above it.
    Rest,
}

#[derive(Default)]
struct Follow {
    /// Track of the last frame (`None` before the first one).
    seen: Option<Option<TrackId>>,
    /// The track changed and the list is not back at what comes next yet.
    returning: bool,
    scrolled_at: Option<Instant>,
    /// Start of the glide and where it started from.
    glide: Option<(Instant, Pixels)>,
}

impl Follow {
    /// `offset` is where the list is, `next` where it has to be for what comes next
    /// to be on top (unknown before the first layout).
    fn step(
        &mut self,
        now: Instant,
        current: Option<&TrackId>,
        offset: Pixels,
        next: Option<Pixels>,
        motion: bool,
    ) -> Step {
        let changed = self.seen.as_ref().is_some_and(|s| s.as_ref() != current);
        if changed || self.seen.is_none() {
            self.seen = Some(current.cloned());
        }
        let Some(next) = next else {
            return Step::Rest;
        };
        if changed {
            self.returning = true;
            self.glide = None;
        }
        if !self.returning {
            let there = (offset - next).abs() <= NEAR;
            return if there { Step::Rest } else { Step::Leave };
        }
        if self.scrolled_at.is_some_and(|at| now - at < IDLE) {
            return Step::Leave;
        }
        if changed && motion {
            return Step::Measure;
        }
        let (started, from) = *self.glide.get_or_insert((now, offset));
        let p = (now - started).as_secs_f32() / GLIDE.as_secs_f32();
        if !motion || p >= 1. || (from - next).abs() <= NEAR {
            self.returning = false;
            self.glide = None;
            return Step::Rest;
        }
        Step::Glide(from + (next - from) * (1. - (1. - p).powi(3)))
    }

    /// The listener scrolled: a glide gives way, a return still to come waits.
    fn scrolled(&mut self, now: Instant) {
        self.scrolled_at = Some(now);
        if self.glide.take().is_some() {
            self.returning = false;
        }
    }

    /// The listener chose a row, so the look through the list is over.
    fn chose(&mut self) {
        self.scrolled_at = None;
    }
}

#[derive(Clone, Default)]
pub struct QueueScroll {
    handle: ScrollHandle,
    follow: Rc<RefCell<Follow>>,
}

impl QueueScroll {
    pub fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    /// Puts the list where it belongs in this frame.
    pub fn follow(&self, current: Option<&TrackId>, motion: bool, window: &mut Window) {
        let bounds = |ix| self.handle.bounds_for_item(ix);
        let next = bounds(0)
            .zip(bounds(NEXT))
            .map(|(first, next)| first.top() - next.top());
        let offset = self.handle.offset();
        let mut follow = self.follow.borrow_mut();
        match follow.step(Instant::now(), current, offset.y, next, motion) {
            Step::Leave => {}
            Step::Measure => window.request_animation_frame(),
            Step::Glide(y) => {
                self.handle.set_offset(point(offset.x, y));
                window.request_animation_frame();
            }
            Step::Rest => self.handle.scroll_to_top_of_item(NEXT),
        }
    }

    pub fn scrolled(&self) {
        self.follow.borrow_mut().scrolled(Instant::now());
    }

    pub fn chose(&self) {
        self.follow.borrow_mut().chose();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list already drawn with track "a", resting at what comes next (-100).
    fn drawn(now: Instant) -> Follow {
        let mut f = Follow::default();
        assert_eq!(step(&mut f, now, "a", 0., None), Step::Rest, "opens there");
        assert_eq!(step(&mut f, now, "a", -100., Some(-100.)), Step::Rest);
        f
    }

    fn step(f: &mut Follow, now: Instant, id: &str, offset: f32, next: Option<f32>) -> Step {
        let id = TrackId::new(id);
        f.step(now, Some(&id), px(offset), next.map(px), true)
    }

    #[test]
    fn glides_to_the_next_track_and_rests_there() {
        let now = Instant::now();
        let mut f = drawn(now);
        assert_eq!(
            step(&mut f, now, "b", -100., Some(-100.)),
            Step::Measure,
            "the layout is still the old one"
        );
        assert_eq!(
            step(&mut f, now, "b", -100., Some(-150.)),
            Step::Glide(px(-100.))
        );
        let Step::Glide(y) = step(&mut f, now + GLIDE / 2, "b", -100., Some(-150.)) else {
            panic!("halfway it still moves");
        };
        assert!(y < px(-100.) && y > px(-150.));
        let after = now + GLIDE;
        assert_eq!(step(&mut f, after, "b", -149., Some(-150.)), Step::Rest);
        assert_eq!(step(&mut f, after, "b", -150., Some(-150.)), Step::Rest);
    }

    #[test]
    fn waits_until_the_listener_stops_scrolling() {
        let now = Instant::now();
        let mut f = drawn(now);
        f.scrolled(now);
        assert_eq!(step(&mut f, now, "a", -20., Some(-100.)), Step::Leave);
        assert_eq!(step(&mut f, now, "b", -20., Some(-100.)), Step::Leave);
        let later = now + IDLE;
        assert_eq!(
            step(&mut f, later, "b", -20., Some(-150.)),
            Step::Glide(px(-20.))
        );
        // Taking the list back during the glide ends it until the next track.
        f.scrolled(later);
        let much_later = later + IDLE * 2;
        assert_eq!(
            step(&mut f, much_later, "b", -40., Some(-150.)),
            Step::Leave
        );
        assert_eq!(
            step(&mut f, much_later, "c", -40., Some(-150.)),
            Step::Measure
        );
    }

    #[test]
    fn a_chosen_row_brings_the_list_back_at_once() {
        let now = Instant::now();
        let mut f = drawn(now);
        f.scrolled(now);
        f.chose();
        assert_eq!(step(&mut f, now, "b", -20., Some(-100.)), Step::Measure);
    }

    #[test]
    fn reduced_motion_jumps() {
        let now = Instant::now();
        let mut f = drawn(now);
        let id = TrackId::new("b");
        let step = f.step(now, Some(&id), px(-20.), Some(px(-100.)), false);
        assert_eq!(step, Step::Rest);
    }
}
