//! The player over a fake remote player: queue, hand-over, capture, failures.

use duckify_domain::ports::{
    AudioCapture, AudioSink, CaptureState, RemoteCommand, RemoteEvent, RemotePlayer, SinkEvent,
};
use duckify_domain::testing::FakeSink;
use duckify_domain::{AudioFormat, AudioQuality, SourceError, TrackId};
use duckify_player::{
    PlayContext, Player, PlayerCommand, PlayerConfig, PlayerEvent, PlayerState, QueueItem,
    RepeatMode,
};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct FakeRemote {
    sent: Sender<RemoteCommand>,
    events: Receiver<RemoteEvent>,
    refuse: Arc<Mutex<Option<SourceError>>>,
}

impl RemotePlayer for FakeRemote {
    fn send(&mut self, command: RemoteCommand) -> Result<(), SourceError> {
        if let Some(e) = self.refuse.lock().unwrap().clone() {
            return Err(e);
        }
        let _ = self.sent.send(command);
        Ok(())
    }
    fn poll(&mut self) -> Vec<RemoteEvent> {
        self.events.try_iter().collect()
    }
}

#[derive(Clone)]
struct FakeCapture {
    state: Arc<Mutex<CaptureState>>,
    released: Arc<Mutex<bool>>,
}

impl AudioCapture for FakeCapture {
    fn state(&self) -> CaptureState {
        *self.state.lock().unwrap()
    }
    fn read(&mut self, _: AudioFormat, _: f32, out: &mut Vec<f32>) {
        out.extend([0.5; 128]);
    }
    fn discard(&mut self) {}
    fn release(&mut self) {
        *self.released.lock().unwrap() = true;
        *self.state.lock().unwrap() = CaptureState::Direct;
    }
}

#[derive(Clone)]
struct SharedSink(Arc<Mutex<FakeSink>>);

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

struct Rig {
    player: Player,
    events: Receiver<PlayerEvent>,
    commands: Receiver<RemoteCommand>,
    remote: Sender<RemoteEvent>,
    refuse: Arc<Mutex<Option<SourceError>>>,
    capture: FakeCapture,
    sink: SharedSink,
}

fn id(s: &str) -> TrackId {
    TrackId::new(s)
}

fn rig() -> Rig {
    let (sent, commands) = mpsc::channel();
    let (remote, events) = mpsc::channel();
    let refuse = Arc::new(Mutex::new(None));
    let capture = FakeCapture {
        state: Arc::new(Mutex::new(CaptureState::Direct)),
        released: Arc::default(),
    };
    let mut sink = FakeSink::new(AudioFormat::CD);
    sink.capacity = Some(AudioFormat::CD.samples_for(Duration::from_millis(200)));
    let sink = SharedSink(Arc::new(Mutex::new(sink)));
    let (player, player_events) = Player::spawn_remote(
        FakeRemote {
            sent,
            events,
            refuse: refuse.clone(),
        },
        Some(Box::new(capture.clone())),
        sink.clone(),
        PlayerConfig::default(),
    )
    .unwrap();
    Rig {
        player,
        events: player_events,
        commands,
        remote,
        refuse,
        capture,
        sink,
    }
}

impl Rig {
    fn play(&self, ids: &[&str]) {
        self.player.send(PlayerCommand::PlayTracks {
            tracks: ids.iter().map(|i| QueueItem::new(id(i))).collect(),
            start: 0,
            context: PlayContext::None,
        });
    }

    fn expect(&self, wanted: RemoteCommand) {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut seen = Vec::new();
        while Instant::now() < deadline {
            if let Ok(c) = self.commands.recv_timeout(Duration::from_millis(50)) {
                if c == wanted {
                    return;
                }
                seen.push(c);
            }
        }
        panic!("{wanted:?} not sent; sent {seen:?}");
    }

    fn wait(&self, mut pred: impl FnMut(&PlayerEvent) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut seen = Vec::new();
        while Instant::now() < deadline {
            if let Ok(e) = self.events.recv_timeout(Duration::from_millis(50)) {
                if pred(&e) {
                    return;
                }
                seen.push(e);
            }
        }
        panic!("event did not come; seen {seen:?}");
    }

    fn changed_to(&self, t: &str) {
        self.wait(|e| matches!(e, PlayerEvent::TrackChanged { track, .. } if *track == id(t)));
    }

    fn report(&self, events: impl IntoIterator<Item = RemoteEvent>) {
        for e in events {
            self.remote.send(e).unwrap();
        }
    }

    fn track(&self, t: &str) {
        self.report([RemoteEvent::Track {
            id: id(t),
            duration: Some(Duration::from_secs(100)),
        }]);
    }

    fn start(&self, t: &str) {
        self.expect(RemoteCommand::Play(id(t)));
        self.track(t);
        self.changed_to(t);
    }

    fn near_end(&self) {
        self.report([RemoteEvent::Position(Duration::from_secs(96))]);
    }

    fn silent(&self) {
        std::thread::sleep(Duration::from_millis(100));
        let extra: Vec<_> = self.commands.try_iter().collect();
        assert!(extra.is_empty(), "unexpected {extra:?}");
    }
}

#[test]
fn next_track_is_handed_over_and_follows_without_a_new_play() {
    let r = rig();
    r.play(&["a", "b", "c"]);
    r.start("a");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("b")));
    r.report([RemoteEvent::Enqueued]);
    r.track("b");
    r.changed_to("b");
    r.silent();
}

#[test]
fn queue_changed_after_hand_over_still_plays_the_right_track() {
    let r = rig();
    r.play(&["a", "b"]);
    r.start("a");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("b")));
    r.report([RemoteEvent::Enqueued]);
    r.player
        .send(PlayerCommand::PlayNext(vec![QueueItem::new(id("x"))]));
    std::thread::sleep(Duration::from_millis(50));
    r.track("b");
    r.start("x");
}

#[test]
fn skipping_to_the_handed_over_track_uses_it_up() {
    let r = rig();
    r.play(&["a", "b"]);
    r.start("a");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("b")));
    r.report([RemoteEvent::Enqueued]);
    std::thread::sleep(Duration::from_millis(50));
    r.player.send(PlayerCommand::Next);
    r.expect(RemoteCommand::SkipNext);
    r.track("b");
    r.changed_to("b");
}

#[test]
fn end_of_queue_stops_the_players_own_suggestions() {
    let r = rig();
    r.play(&["a"]);
    r.start("a");
    r.near_end();
    r.track("suggested");
    r.expect(RemoteCommand::Pause);
    r.wait(|e| matches!(e, PlayerEvent::EndOfQueue));
}

#[test]
fn suggestions_continue_the_music_after_the_last_track() {
    let r = rig();
    r.play(&["a"]);
    // Still about the track that played before.
    r.report([RemoteEvent::Suggestions(vec![id("old")])]);
    r.start("a");
    r.report([RemoteEvent::Suggestions(vec![id("s")])]);
    r.wait(|e| {
        assert_ne!(*e, PlayerEvent::Suggestions(vec![id("old")]));
        *e == PlayerEvent::Suggestions(vec![id("s")])
    });
    r.player.send(PlayerCommand::Suggest {
        context_id: 1,
        tracks: vec![QueueItem::new(id("s"))],
    });
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("s")));
    r.report([RemoteEvent::Enqueued]);
    r.track("s");
    r.changed_to("s");
    r.silent();
}

#[test]
fn going_back_in_the_history_starts_that_track() {
    let r = rig();
    r.play(&["a", "b", "c"]);
    r.start("a");
    for next in ["b", "c"] {
        r.player.send(PlayerCommand::Next);
        r.start(next);
    }
    r.player.send(PlayerCommand::BackTo {
        back: 2,
        track_id: id("a"),
    });
    r.start("a");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("b")));
}

#[test]
fn repeat_one_restarts_the_same_track() {
    let r = rig();
    r.player.send(PlayerCommand::SetRepeat(RepeatMode::One));
    r.play(&["a", "b"]);
    r.start("a");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("a")));
    r.report([
        RemoteEvent::Enqueued,
        RemoteEvent::Position(Duration::from_millis(200)),
    ]);
    r.changed_to("a");
    r.silent();
}

#[test]
fn late_start_of_a_skipped_track_is_ignored_and_substitutes_count() {
    let r = rig();
    r.play(&["a", "b", "c"]);
    r.start("a");
    r.player.send(PlayerCommand::Next);
    r.expect(RemoteCommand::Play(id("b")));
    r.player.send(PlayerCommand::Next);
    r.expect(RemoteCommand::Play(id("c")));
    // "b" starts late, then Spotify plays "c" under another ID.
    r.track("b");
    r.track("c-relinked");
    r.wait(|e| {
        assert!(!matches!(e, PlayerEvent::TrackChanged { track, .. } if *track == id("b")));
        matches!(e, PlayerEvent::TrackChanged { track, .. } if *track == id("c"))
    });
}

#[test]
fn pause_while_loading_stays_paused() {
    let r = rig();
    r.play(&["a"]);
    r.expect(RemoteCommand::Play(id("a")));
    r.player.send(PlayerCommand::Pause);
    r.expect(RemoteCommand::Pause);
    r.track("a");
    r.expect(RemoteCommand::Pause);
    r.wait(|e| matches!(e, PlayerEvent::StateChanged(PlayerState::Paused { .. })));
}

#[test]
fn track_that_fails_while_paused_does_not_start_the_next_one() {
    let r = rig();
    r.play(&["a", "b"]);
    r.expect(RemoteCommand::Play(id("a")));
    r.player.send(PlayerCommand::Pause);
    r.expect(RemoteCommand::Pause);
    r.report([RemoteEvent::PlayFailed(SourceError::NotFound)]);
    r.expect(RemoteCommand::Play(id("b")));
    r.track("b");
    r.expect(RemoteCommand::Pause);
    r.wait(|e| {
        matches!(e, PlayerEvent::StateChanged(PlayerState::Paused { track, .. }) if *track == id("b"))
    });
}

#[test]
fn unavailable_player_keeps_the_track_for_the_next_try() {
    let r = rig();
    *r.refuse.lock().unwrap() = Some(SourceError::NotAuthenticated);
    r.play(&["a", "b"]);
    r.wait(|e| matches!(e, PlayerEvent::TrackFailed { .. }));
    r.wait(|e| {
        matches!(e, PlayerEvent::StateChanged(PlayerState::Paused { track, .. }) if *track == id("a"))
    });
    *r.refuse.lock().unwrap() = None;
    r.player.send(PlayerCommand::Resume);
    r.start("a");
}

#[test]
fn playback_moved_away_resumes_here_at_the_same_position() {
    let r = rig();
    r.play(&["a"]);
    r.start("a");
    r.report([
        RemoteEvent::Position(Duration::from_secs(40)),
        RemoteEvent::Inactive,
    ]);
    r.wait(|e| matches!(e, PlayerEvent::StateChanged(PlayerState::Paused { .. })));
    r.player.send(PlayerCommand::Resume);
    r.expect(RemoteCommand::Play(id("a")));
    r.track("a");
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        assert!(Instant::now() < deadline, "no seek");
        if let Ok(RemoteCommand::Seek(p)) = r.commands.recv_timeout(Duration::from_millis(50)) {
            assert_eq!(p.as_secs(), 40);
            break;
        }
    }
}

#[test]
fn captured_audio_reaches_the_output_and_owns_the_volume() {
    let r = rig();
    r.player.send(PlayerCommand::SetVolume(0.3));
    r.expect(RemoteCommand::SetVolume(0.3));
    r.play(&["a"]);
    r.start("a");
    *r.capture.state.lock().unwrap() = CaptureState::Routed;
    r.expect(RemoteCommand::SetVolume(1.0));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !r.sink.0.lock().unwrap().written.contains(&(0.5 * 0.3)) {
        assert!(Instant::now() < deadline, "no audio");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Volume is now ours: the player is not told.
    r.player.send(PlayerCommand::SetVolume(0.6));
    r.silent();

    // Capture breaks: the player is turned down before it is heard directly.
    *r.capture.state.lock().unwrap() = CaptureState::Failed;
    r.expect(RemoteCommand::SetVolume(0.6));
    assert!(!*r.capture.released.lock().unwrap());
    r.report([RemoteEvent::Volume(0.6)]);
    let deadline = Instant::now() + Duration::from_secs(1);
    while !*r.capture.released.lock().unwrap() {
        assert!(Instant::now() < deadline, "not released");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn quality_follows_the_track_that_plays() {
    let lossless = |bits| {
        Some(AudioQuality::Lossless {
            bit_depth: Some(bits),
        })
    };
    let r = rig();
    r.play(&["a", "b"]);
    r.start("a");
    r.report([RemoteEvent::Quality(lossless(24))]);
    r.wait(|e| {
        matches!(e, PlayerEvent::QualityChanged { track, quality }
            if *track == id("a") && *quality == lossless(24))
    });
    // The next track does not inherit it.
    r.player.send(PlayerCommand::Next);
    r.expect(RemoteCommand::Play(id("b")));
    r.track("b");
    r.wait(|e| {
        matches!(e, PlayerEvent::TrackChanged { track, quality: None, .. } if *track == id("b"))
    });
    r.report([RemoteEvent::Quality(lossless(16))]);
    r.wait(
        |e| matches!(e, PlayerEvent::QualityChanged { quality, .. } if *quality == lossless(16)),
    );
}

#[test]
fn tracks_left_in_the_players_queue_are_skipped() {
    let r = rig();
    r.play(&["a", "b", "c"]);
    r.start("a");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("b")));
    r.report([RemoteEvent::Enqueued]);
    // Two tracks from an earlier run come before ours.
    r.track("old1");
    r.report([RemoteEvent::Waiting(vec![id("old2"), id("b")])]);
    r.expect(RemoteCommand::SkipNext);
    r.expect(RemoteCommand::SkipNext);
    r.track("old2");
    r.track("b");
    r.report([RemoteEvent::Waiting(vec![])]);
    r.changed_to("b");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("c")));
    r.report([RemoteEvent::Enqueued]);
    r.track("c");
    r.changed_to("c");
    r.silent();
}

#[test]
fn skip_that_lands_on_an_old_track_goes_on_to_the_right_one() {
    let r = rig();
    r.play(&["a", "b"]);
    r.start("a");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("b")));
    r.report([RemoteEvent::Enqueued]);
    std::thread::sleep(Duration::from_millis(50));
    r.player.send(PlayerCommand::Next);
    r.expect(RemoteCommand::SkipNext);
    r.track("old");
    r.report([RemoteEvent::Waiting(vec![id("b")])]);
    r.expect(RemoteCommand::SkipNext);
    r.silent();
}

#[test]
fn substitute_for_the_handed_over_track_is_left_playing() {
    let r = rig();
    r.play(&["a", "b", "c"]);
    r.start("a");
    r.near_end();
    r.expect(RemoteCommand::Enqueue(id("b")));
    r.report([RemoteEvent::Enqueued]);
    r.track("b2");
    r.report([RemoteEvent::Waiting(vec![])]);
    r.changed_to("b");
    r.silent();
}

#[test]
fn length_corrected_after_the_start_is_passed_on() {
    let r = rig();
    r.play(&["a", "b"]);
    r.start("a");
    r.report([RemoteEvent::Track {
        id: id("a"),
        duration: Some(Duration::from_secs(93)),
    }]);
    r.wait(|e| {
        matches!(e, PlayerEvent::DurationChanged { track, duration }
            if *track == id("a") && *duration == Duration::from_secs(93))
    });
    // A seek past it goes to the end that the player knows.
    r.player.send(PlayerCommand::Seek(Duration::from_secs(99)));
    r.expect(RemoteCommand::Seek(Duration::from_secs(93)));
}
