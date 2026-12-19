//! Integracioni testovi: ceo plejer sa lažnim izvorom i lažnim izlazom.
//! Bez interneta i bez zvučne kartice.

use duckify_domain::ports::{AudioSink, SinkEvent};
use duckify_domain::testing::{FakeSink, FakeTrackSource};
use duckify_domain::{AudioFormat, TrackId};
use duckify_player::{PlayContext, Player, PlayerCommand, PlayerConfig, PlayerEvent, QueueItem};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Sink koji test može da pregleda dok ga plejer koristi.
#[derive(Clone)]
struct SharedSink(Arc<Mutex<FakeSink>>);

impl SharedSink {
    fn new(capacity: usize) -> Self {
        let mut s = FakeSink::new(AudioFormat::CD);
        s.capacity = Some(capacity);
        Self(Arc::new(Mutex::new(s)))
    }

    /// Simulira uređaj koji troši bafer u realnom vremenu.
    fn start_device(&self) {
        let s = self.0.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(5));
            let Ok(mut g) = s.lock() else { break };
            if !g.paused {
                g.consume(AudioFormat::CD.samples_for(Duration::from_millis(5)) * 20);
            }
        });
    }
}

impl AudioSink for SharedSink {
    fn input_format(&self) -> AudioFormat {
        self.0.lock().unwrap().input_format()
    }
    fn write(&mut self, samples: &[f32]) -> usize {
        self.0.lock().unwrap().write(samples)
    }
    fn free_space(&self) -> usize {
        self.0.lock().unwrap().free_space()
    }
    fn buffered(&self) -> usize {
        self.0.lock().unwrap().buffered()
    }
    fn clear(&mut self) {
        self.0.lock().unwrap().clear()
    }
    fn set_volume(&mut self, volume: f32) {
        self.0.lock().unwrap().set_volume(volume)
    }
    fn set_volume_immediately(&mut self, volume: f32) {
        self.0.lock().unwrap().set_volume_immediately(volume)
    }
    fn set_paused(&mut self, paused: bool) {
        self.0.lock().unwrap().set_paused(paused)
    }
    fn drain_events(&mut self) -> Vec<SinkEvent> {
        self.0.lock().unwrap().drain_events()
    }
}

fn items(ids: &[&str]) -> Vec<QueueItem> {
    ids.iter()
        .map(|i| QueueItem::new(TrackId::new(*i)))
        .collect()
}

fn wait_for(
    rx: &Receiver<PlayerEvent>,
    mut pred: impl FnMut(&PlayerEvent) -> bool,
) -> Vec<PlayerEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        if let Ok(e) = rx.recv_timeout(Duration::from_millis(100)) {
            let done = pred(&e);
            seen.push(e);
            if done {
                return seen;
            }
        }
    }
    panic!("događaj nije stigao; viđeno: {seen:?}");
}

fn setup(tracks: &[(&str, u64)]) -> (Player, Receiver<PlayerEvent>, SharedSink) {
    let mut src = FakeTrackSource::new();
    for (id, ms) in tracks {
        src = src.with_track(*id, 440.0, Duration::from_millis(*ms));
    }
    // Simulirani uređaj troši ~20x brže od realnog vremena da testovi budu kratki.
    let sink = SharedSink::new(AudioFormat::CD.samples_for(Duration::from_millis(300)));
    sink.start_device();
    let (p, rx) = Player::spawn(src, sink.clone(), PlayerConfig::default()).unwrap();
    (p, rx, sink)
}

#[test]
fn plays_whole_queue_then_ends() {
    let (p, rx, sink) = setup(&[("a", 500), ("b", 500)]);
    p.send(PlayerCommand::PlayTracks {
        tracks: items(&["a", "b"]),
        start: 0,
        context: PlayContext::None,
    });
    let seen = wait_for(&rx, |e| matches!(e, PlayerEvent::EndOfQueue));
    let changed: Vec<_> = seen
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::TrackChanged { track, .. } => Some(track.as_str().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(changed, vec!["a", "b"]);
    let total = sink.0.lock().unwrap().written.len();
    let expected = AudioFormat::CD.samples_for(Duration::from_millis(1000));
    assert!(
        total.abs_diff(expected) < 4096,
        "upisano {total}, očekivano ~{expected}"
    );
}

#[test]
fn skips_missing_track() {
    let (p, rx, _sink) = setup(&[("a", 200)]);
    p.send(PlayerCommand::PlayTracks {
        tracks: items(&["missing-x", "a"]),
        start: 0,
        context: PlayContext::None,
    });
    let seen = wait_for(
        &rx,
        |e| matches!(e, PlayerEvent::TrackChanged { track, .. } if track.as_str() == "a"),
    );
    assert!(seen
        .iter()
        .any(|e| matches!(e, PlayerEvent::TrackFailed { .. })));
}

#[test]
fn pause_stops_writing_and_next_jumps() {
    let (p, rx, sink) = setup(&[("a", 60_000), ("b", 60_000)]);
    p.send(PlayerCommand::PlayTracks {
        tracks: items(&["a", "b"]),
        start: 0,
        context: PlayContext::None,
    });
    wait_for(&rx, |e| matches!(e, PlayerEvent::Position { .. }));
    p.send(PlayerCommand::Pause);
    wait_for(&rx, |e| {
        matches!(
            e,
            PlayerEvent::StateChanged(duckify_player::PlayerState::Paused { .. })
        )
    });
    std::thread::sleep(Duration::from_millis(50));
    let before = sink.0.lock().unwrap().written.len();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        sink.0.lock().unwrap().written.len(),
        before,
        "nema upisa dok je pauzirano"
    );
    p.send(PlayerCommand::Next);
    wait_for(
        &rx,
        |e| matches!(e, PlayerEvent::TrackChanged { track, .. } if track.as_str() == "b"),
    );
}

#[test]
fn crossfade_overlaps_tracks_and_same_album_is_gapless() {
    use duckify_domain::AlbumId;
    use duckify_mixer::{EqualPower, FadePolicy};
    let run = |same_album: bool| {
        let src = FakeTrackSource::new()
            .with_track("a", 440.0, Duration::from_millis(2000))
            .with_track("b", 660.0, Duration::from_millis(2000));
        let sink = SharedSink::new(AudioFormat::CD.samples_for(Duration::from_millis(300)));
        sink.start_device();
        let mut cfg = PlayerConfig {
            fade: FadePolicy::new(Duration::from_millis(500), Arc::new(EqualPower)),
            ..Default::default()
        };
        cfg.mixer.preload_ahead = Duration::from_millis(1500);
        let (p, rx) = Player::spawn(src, sink.clone(), cfg).unwrap();
        let album = same_album.then(|| AlbumId::new("x"));
        let tracks = ["a", "b"]
            .iter()
            .map(|i| QueueItem {
                id: TrackId::new(*i),
                album: album.clone(),
                artist: None,
            })
            .collect();
        p.send(PlayerCommand::PlayTracks {
            tracks,
            start: 0,
            context: PlayContext::None,
        });
        wait_for(&rx, |e| matches!(e, PlayerEvent::EndOfQueue));
        let written = sink.0.lock().unwrap().written.len();
        written
    };
    let full = AudioFormat::CD.samples_for(Duration::from_millis(4000));
    let faded = AudioFormat::CD.samples_for(Duration::from_millis(3500));
    let gapless = run(true);
    let crossfaded = run(false);
    assert!(gapless.abs_diff(full) < 4096, "gapless {gapless} vs {full}");
    assert!(
        crossfaded.abs_diff(faded) < 4096,
        "crossfade {crossfaded} vs {faded}"
    );
}

#[test]
fn seek_while_paused_reports_position_at_once() {
    let (p, rx, _sink) = setup(&[("a", 60_000)]);
    p.send(PlayerCommand::PlayTracks {
        tracks: items(&["a"]),
        start: 0,
        context: PlayContext::None,
    });
    wait_for(&rx, |e| matches!(e, PlayerEvent::Position { .. }));
    p.send(PlayerCommand::Pause);
    wait_for(&rx, |e| {
        matches!(
            e,
            PlayerEvent::StateChanged(duckify_player::PlayerState::Paused { .. })
        )
    });
    p.send(PlayerCommand::Seek(Duration::from_secs(30)));
    wait_for(
        &rx,
        |e| matches!(e, PlayerEvent::Position { position, .. } if *position == Duration::from_secs(30)),
    );
}

#[test]
fn skip_to_jumps_to_track_in_queue() {
    let (p, rx, _sink) = setup(&[("a", 60_000), ("b", 60_000), ("c", 60_000)]);
    p.send(PlayerCommand::PlayTracks {
        tracks: items(&["a", "b", "c"]),
        start: 0,
        context: PlayContext::None,
    });
    wait_for(
        &rx,
        |e| matches!(e, PlayerEvent::TrackChanged { track, .. } if track.as_str() == "a"),
    );
    p.send(PlayerCommand::SkipTo(TrackId::new("c")));
    let seen = wait_for(
        &rx,
        |e| matches!(e, PlayerEvent::TrackChanged { track, .. } if track.as_str() == "c"),
    );
    assert!(!seen
        .iter()
        .any(|e| matches!(e, PlayerEvent::TrackChanged { track, .. } if track.as_str() == "b")));
}
