//! `render` ne sme da alocira (poziva se iz dekoder niti koja hrani real-time bafer).

#![allow(unsafe_code)]

mod common;

use common::{TestStream, FMT};
use duckify_domain::TrackId;
use duckify_mixer::{EqualPower, FadePlan, Mixer, MixerConfig};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

struct Counting;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.with(|c| c.set(c.get() + 1));
        // SAFETY: prosleđuje se sistemskom alokatoru sa istim layout-om.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: ptr je dobijen od System.alloc sa istim layout-om.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.with(|c| c.set(c.get() + 1));
        // SAFETY: isti ugovor kao System.realloc.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn allocs() -> usize {
    ALLOCS.with(Cell::get)
}

#[test]
fn render_ne_alocira() {
    let mut m = Mixer::new(MixerConfig {
        format: FMT,
        preload_ahead: Duration::from_millis(800),
        volume_ramp: Duration::from_millis(20),
        initial_volume: 0.8,
        eq: Default::default(),
    });
    m.play_now(
        TrackId::new("a"),
        TestStream::counting(0.0, 1500).chunky(13).boxed(),
    )
    .unwrap();
    m.preload(
        TrackId::new("b"),
        TestStream::constant(0.3, 1500).boxed(),
        FadePlan {
            curve: Arc::new(EqualPower),
            duration: Duration::from_millis(300),
            ..FadePlan::gapless()
        },
    )
    .unwrap();
    m.set_volume(0.2);
    let mut buf = vec![0.0f32; 97 * 2];
    let mut events = Vec::with_capacity(64);

    let before = allocs();
    for _ in 0..100 {
        let info = m.render(&mut buf);
        for ev in info.events.into_iter().flatten() {
            if events.len() < events.capacity() {
                events.push(ev);
            }
        }
    }
    let after = allocs();
    assert_eq!(after - before, 0, "render je alocirao");
    assert!(
        events.len() >= 4,
        "prelaz, kraj i Drained su prošli: {events:?}"
    );
}
