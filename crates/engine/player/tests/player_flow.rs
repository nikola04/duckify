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
                mixed_in: false,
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

/// Izvor kod koga test odlučuje kada se koja pesma otvori i kako čitanje prolazi.
struct GatedSource {
    opened: std::sync::mpsc::Sender<String>,
    /// Ishod svakog otvaranja, redom: `true` = uspeh.
    outcomes: Mutex<Receiver<bool>>,
}

impl duckify_domain::ports::TrackSource for GatedSource {
    fn open(
        &self,
        id: &TrackId,
    ) -> Result<Box<dyn duckify_domain::ports::PcmStream>, duckify_domain::SourceError> {
        let _ = self.opened.send(id.to_string());
        match self.outcomes.lock().unwrap().recv() {
            Ok(true) => FakeTrackSource::new()
                .with_track(id.clone(), 440.0, Duration::from_secs(60))
                .open(id),
            _ => Err(duckify_domain::SourceError::Network("offline".into())),
        }
    }
}

struct Gated {
    player: Player,
    events: Receiver<PlayerEvent>,
    opened: Receiver<String>,
    outcomes: std::sync::mpsc::Sender<bool>,
}

impl Gated {
    fn new() -> Self {
        let (opened_tx, opened) = std::sync::mpsc::channel();
        let (outcomes, outcomes_rx) = std::sync::mpsc::channel();
        let source = GatedSource {
            opened: opened_tx,
            outcomes: Mutex::new(outcomes_rx),
        };
        let sink = SharedSink::new(AudioFormat::CD.samples_for(Duration::from_millis(300)));
        sink.start_device();
        let (player, events) = Player::spawn(source, sink, PlayerConfig::default()).unwrap();
        Self {
            player,
            events,
            opened,
            outcomes,
        }
    }

    fn play(&self, ids: &[&str]) {
        self.player.send(PlayerCommand::PlayTracks {
            tracks: items(ids),
            start: 0,
            context: PlayContext::None,
        });
    }

    fn next_opened(&self) -> String {
        self.opened.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    fn wait_paused(&self) {
        wait_for(&self.events, |e| {
            matches!(
                e,
                PlayerEvent::StateChanged(duckify_player::PlayerState::Paused { .. })
            )
        });
    }

    fn wait_position(&self, id: &str) {
        wait_for(
            &self.events,
            |e| matches!(e, PlayerEvent::Position { track, .. } if track.as_str() == id),
        );
    }
}

#[test]
fn skipping_fast_opens_only_the_chosen_track() {
    let g = Gated::new();
    g.play(&["a", "b", "c", "d"]);
    assert_eq!(g.next_opened(), "a");
    for _ in 0..3 {
        g.player.send(PlayerCommand::Next);
    }
    wait_for(
        &g.events,
        |e| matches!(e, PlayerEvent::StateChanged(s) if s.track().is_some_and(|t| t.as_str() == "d")),
    );
    g.outcomes.send(true).unwrap();
    assert_eq!(g.next_opened(), "d");
    g.outcomes.send(true).unwrap();
    g.wait_position("d");
}

#[test]
fn resume_while_still_opening_waits_for_the_same_open() {
    let g = Gated::new();
    g.play(&["a", "b"]);
    assert_eq!(g.next_opened(), "a");
    g.player.send(PlayerCommand::Pause);
    g.wait_paused();
    g.player.send(PlayerCommand::TogglePause);
    wait_for(&g.events, |e| {
        matches!(
            e,
            PlayerEvent::StateChanged(duckify_player::PlayerState::Loading { .. })
        )
    });
    // Neuspeh posle nastavka ide na sledeću pesmu, kao i bez pauze.
    g.outcomes.send(false).unwrap();
    assert_eq!(g.next_opened(), "b");
    g.outcomes.send(true).unwrap();
    g.wait_position("b");
}

#[test]
fn resume_after_a_failed_open_tries_again() {
    let g = Gated::new();
    g.play(&["a"]);
    assert_eq!(g.next_opened(), "a");
    g.player.send(PlayerCommand::Pause);
    g.wait_paused();
    g.outcomes.send(false).unwrap();
    wait_for(&g.events, |e| matches!(e, PlayerEvent::TrackFailed { .. }));
    g.player.send(PlayerCommand::Resume);
    assert_eq!(g.next_opened(), "a");
    g.outcomes.send(true).unwrap();
    g.wait_position("a");
}

#[test]
fn failure_of_the_fading_track_does_not_stop_the_new_one() {
    use duckify_domain::ports::{PcmStream, TrackSource};
    use duckify_domain::testing::SineStream;
    use duckify_domain::SourceError;
    use duckify_mixer::{EqualPower, FadePolicy};

    /// Puca u poslednjoj polovini sekunde, dakle usred prelaza.
    struct Breaking {
        inner: SineStream,
        left: usize,
    }
    impl PcmStream for Breaking {
        fn read(&mut self, out: &mut [f32]) -> Result<usize, SourceError> {
            let n = out.len().min(self.left);
            if n == 0 {
                return Err(SourceError::Decode("broken".into()));
            }
            self.left -= n;
            self.inner.read(&mut out[..n])
        }
        fn seek(&mut self, pos: Duration) -> Result<(), SourceError> {
            self.inner.seek(pos)
        }
        fn format(&self) -> AudioFormat {
            self.inner.format()
        }
        fn duration(&self) -> Option<Duration> {
            self.inner.duration()
        }
    }
    struct Source;
    impl TrackSource for Source {
        fn open(&self, id: &TrackId) -> Result<Box<dyn PcmStream>, SourceError> {
            let inner = SineStream::new(AudioFormat::CD, 440.0, Duration::from_secs(2));
            Ok(if id.as_str() == "a" {
                Box::new(Breaking {
                    inner,
                    left: AudioFormat::CD.samples_for(Duration::from_millis(1500)),
                })
            } else {
                Box::new(inner)
            })
        }
    }

    let sink = SharedSink::new(AudioFormat::CD.samples_for(Duration::from_millis(300)));
    sink.start_device();
    let mut cfg = PlayerConfig {
        fade: FadePolicy::new(Duration::from_secs(1), Arc::new(EqualPower)),
        ..Default::default()
    };
    cfg.mixer.preload_ahead = Duration::from_millis(1800);
    let (p, rx) = Player::spawn(Source, sink, cfg).unwrap();
    p.send(PlayerCommand::PlayTracks {
        tracks: items(&["a", "b"]),
        start: 0,
        context: PlayContext::None,
    });
    let seen = wait_for(&rx, |e| matches!(e, PlayerEvent::EndOfQueue));
    assert!(!seen
        .iter()
        .any(|e| matches!(e, PlayerEvent::TrackFailed { .. })));
}

#[test]
fn smart_crossfade_leaves_out_silence_between_tracks() {
    use duckify_domain::ports::{PcmStream, TrackSource};
    use duckify_domain::testing::SineStream;
    use duckify_domain::SourceError;
    use duckify_mixer::{EqualPower, FadeControl, FadePolicy};

    /// Six seconds, with silence outside of `from..to`.
    struct Padded {
        inner: SineStream,
        pos: usize,
        from: usize,
        to: usize,
        /// Runs when the player takes the stream over.
        taken: Option<Box<dyn Fn() + Send>>,
    }
    impl PcmStream for Padded {
        fn read(&mut self, out: &mut [f32]) -> Result<usize, SourceError> {
            let n = self.inner.read(out)?;
            for (i, s) in out[..n].iter_mut().enumerate() {
                if !(self.from..self.to).contains(&(self.pos + i)) {
                    *s = 0.0;
                }
            }
            self.pos += n;
            Ok(n)
        }
        fn seek(&mut self, pos: Duration) -> Result<(), SourceError> {
            self.pos = AudioFormat::CD.samples_for(pos);
            self.inner.seek(pos)
        }
        fn format(&self) -> AudioFormat {
            AudioFormat::CD
        }
        fn duration(&self) -> Option<Duration> {
            self.inner.duration()
        }
        /// Asked for only on the player's own thread, right before the stream goes to
        /// the mixer, so nothing is played in between.
        fn quality(&self) -> Option<String> {
            if let Some(taken) = &self.taken {
                taken();
            }
            None
        }
    }
    struct Source(SharedSink);
    impl TrackSource for Source {
        fn open(&self, id: &TrackId) -> Result<Box<dyn PcmStream>, SourceError> {
            let (from, to) = if id.as_str() == "a" { (0, 4) } else { (1, 6) };
            let at = |s| AudioFormat::CD.samples_for(Duration::from_secs(s));
            let sink = self.0.clone();
            let start: Box<dyn Fn() + Send> = Box::new(move || sink.start_device());
            Ok(Box::new(Padded {
                inner: SineStream::new(AudioFormat::CD, 440.0, Duration::from_secs(6)),
                pos: 0,
                from: at(from),
                to: at(to),
                taken: (id.as_str() == "b").then_some(start),
            }))
        }
    }

    // The device starts only when "b" is measured. It takes the 2.5 s up to the overlap
    // in about 0.1 s, and on a busy computer the measurement is not done by then. The
    // app starts to measure 40 s before the end, in real time.
    let sink = SharedSink::new(AudioFormat::CD.samples_for(Duration::from_millis(300)));
    let fade = FadeControl::new(true, Duration::from_secs(5));
    fade.set_smart(true);
    let mut cfg = PlayerConfig {
        fade: FadePolicy::controlled(fade, Arc::new(EqualPower)),
        ..Default::default()
    };
    cfg.mixer.preload_ahead = Duration::from_secs(6);
    let (p, rx) = Player::spawn(Source(sink.clone()), sink.clone(), cfg).unwrap();
    p.send(PlayerCommand::PlayTracks {
        tracks: items(&["a", "b"]),
        start: 0,
        context: PlayContext::None,
    });
    wait_for(&rx, |e| matches!(e, PlayerEvent::EndOfQueue));
    // 4 s of "a" and 5 s of "b" are sound; both have hard edges, so the overlap is
    // the shortest one, 1.5 s.
    let written = sink.0.lock().unwrap().written.len();
    let expected = AudioFormat::CD.samples_for(Duration::from_millis(7500));
    let slack = AudioFormat::CD.samples_for(Duration::from_millis(120));
    assert!(
        written.abs_diff(expected) < slack,
        "{written} vs {expected}"
    );
}
