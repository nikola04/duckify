//! Player engine over a [`RemotePlayer`] (a program that streams by itself).
//!
//! The queue, shuffle and repeat stay Duckify's own: the remote player is told one
//! track at a time, and the next one shortly before the end so there is no gap.
//! When its audio is captured, it goes through Duckify's equalizer and output, so
//! those work as with a `TrackSource`.

use crate::command::PlayerCommand;
use crate::elsewhere::{Other, Sent};
use crate::event::PlayerEvent;
use crate::player::{Msg, PlayerConfig, MAX_CONSECUTIVE_FAILURES, RESTART_THRESHOLD};
use crate::queue::Queue;
use crate::state::{PlaybackError, PlayerState};
use duckify_domain::ports::{
    AudioCapture, AudioSink, CaptureState, ConnectCommand, RemoteCommand, RemoteEvent,
    RemotePlayer, RemoteStatus, SinkEvent,
};
use duckify_domain::{AudioQuality, SourceError, TrackId};
use duckify_mixer::Equalizer;
use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// The next track is handed over this long before the current one ends.
const ENQUEUE_BEFORE_END: Duration = Duration::from_secs(10);
/// A track change with at most this much left is the natural end, not a choice
/// made in another Spotify app.
const NEAR_END: Duration = Duration::from_secs(6);
/// The player may stop slightly before the duration it reported.
const END_SLACK: Duration = Duration::from_millis(1500);
const START_TIMEOUT: Duration = Duration::from_secs(15);
/// Status reported this soon after our own pause/resume may be from before it.
const SETTLE: Duration = Duration::from_secs(1);
/// Players take over the volume of a freshly opened audio stream: a level reported
/// this soon after a start is not the listener's.
const FRESH_STREAM: Duration = Duration::from_millis(2500);
const VOLUME_RETRY: Duration = Duration::from_secs(1);
/// Another device gets the next track, if it does not have it, this long before the
/// end of the current one. Not earlier: it would stay in that device's queue if
/// something else is chosen.
const FEED_BEFORE_END: Duration = Duration::from_secs(15);
const RELEASE_TIMEOUT: Duration = Duration::from_millis(1500);
/// A restart the player announced takes a few seconds at most.
const RESTART_TIMEOUT: Duration = Duration::from_secs(30);

/// Players keep the volume in steps, so what they report back is rounded. The steps
/// are even in loudness, thus smaller in gain at low volumes.
fn same_volume(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.04 * a.max(b) + 0.0004
}

struct Pending {
    track: TrackId,
    since: Instant,
    seek: Option<Duration>,
    /// Reached by skipping in the player's own queue, not by naming the track.
    skipped: bool,
}

/// Position known at a moment; runs on by itself while playing.
#[derive(Clone, Copy)]
struct Anchor {
    position: Duration,
    at: Instant,
    running: bool,
}

impl Anchor {
    fn now(&self) -> Duration {
        if self.running {
            self.position + self.at.elapsed()
        } else {
            self.position
        }
    }
}

pub(crate) struct RemoteEngine<R: RemotePlayer, O: AudioSink> {
    remote: R,
    capture: Option<Box<dyn AudioCapture>>,
    sink: O,
    eq: Equalizer,
    queue: Queue,
    state: PlayerState,
    events: Sender<PlayerEvent>,
    /// Asked to play, not reported as started yet.
    pending: Option<Pending>,
    /// Earlier requests whose late "started" must not count for the pending one.
    superseded: Vec<TrackId>,
    /// Track ID the player reports for the current track (Spotify may substitute
    /// an equivalent track with another ID).
    heard: Option<TrackId>,
    duration: Option<Duration>,
    /// Last track the player reported, ours or not.
    loaded: Option<(TrackId, Option<Duration>)>,
    /// Quality of `loaded`.
    quality: Option<AudioQuality>,
    anchor: Anchor,
    /// What we put in the player's own queue, and whether it was accepted.
    ahead: VecDeque<(TrackId, bool)>,
    enqueue_tried: bool,
    /// Taken as playing although the player reported another ID: a substitute, or a
    /// track left in its queue from earlier. `Waiting` tells which.
    unsure: Option<TrackId>,
    /// The player no longer holds our track: resuming means starting it again.
    away: bool,
    /// The player is starting again, since then. What should play waits for `Ready`.
    restarting: Option<Instant>,
    /// The current track was started from another Spotify app, and the player has
    /// what follows it there.
    foreign: bool,
    /// What the player would go on to by itself after the last track it was given.
    suggested: HashSet<TrackId>,
    /// Another device of the account is the active one: what the player is told now
    /// could reach that device.
    inactive: bool,
    elsewhere: Other,
    /// What the other device has of our queue; `None` = it plays its own.
    sent: Option<Sent>,
    /// Position reported for `loaded` while it was not ours, and when.
    loaded_at: Option<(Duration, Instant)>,
    want_paused: bool,
    settle_until: Instant,
    started_at: Instant,
    volume: f32,
    volume_sent: Instant,
    routed: bool,
    releasing: Option<Instant>,
    failures: usize,
    buf: Vec<f32>,
    position_interval: Duration,
    last_position: Instant,
}

impl<R: RemotePlayer, O: AudioSink> RemoteEngine<R, O> {
    pub(crate) fn new(
        remote: R,
        capture: Option<Box<dyn AudioCapture>>,
        mut sink: O,
        config: PlayerConfig,
        events: Sender<PlayerEvent>,
    ) -> Self {
        let volume = config.mixer.initial_volume;
        sink.set_volume_immediately(volume);
        let format = sink.input_format();
        let now = Instant::now();
        Self {
            remote,
            capture,
            eq: Equalizer::new(
                config.mixer.eq,
                format.sample_rate.get(),
                usize::from(format.channels.get()),
            ),
            sink,
            queue: Queue::new(config.shuffle),
            state: PlayerState::Idle,
            events,
            pending: None,
            superseded: Vec::new(),
            heard: None,
            duration: None,
            loaded: None,
            quality: None,
            anchor: Anchor {
                position: Duration::ZERO,
                at: now,
                running: false,
            },
            ahead: VecDeque::new(),
            enqueue_tried: false,
            unsure: None,
            away: false,
            restarting: None,
            foreign: false,
            suggested: HashSet::new(),
            inactive: false,
            elsewhere: Other::new(),
            sent: None,
            loaded_at: None,
            want_paused: false,
            settle_until: now,
            started_at: now,
            volume,
            volume_sent: now,
            routed: false,
            releasing: None,
            failures: 0,
            buf: Vec::new(),
            position_interval: config.position_interval,
            last_position: now,
        }
    }

    pub(crate) fn run(mut self, rx: Receiver<Msg>) {
        loop {
            let timeout = Duration::from_millis(if self.routed { 5 } else { 20 });
            match rx.recv_timeout(timeout) {
                Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Msg::Command(cmd)) => self.command(cmd),
                Ok(Msg::Loaded { .. }) | Err(RecvTimeoutError::Timeout) => {}
            }
            self.tick();
        }
        self.sink.clear();
    }

    fn tick(&mut self) {
        for event in self.remote.poll() {
            self.remote_event(event);
        }
        self.follow_capture();
        self.pump();
        self.hand_over_next();
        self.feed_elsewhere();
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.since.elapsed() > START_TIMEOUT)
        {
            self.play_failed(SourceError::Network(
                "the player did not start the track in time".into(),
            ));
        }
        if self
            .restarting
            .is_some_and(|since| since.elapsed() > RESTART_TIMEOUT)
        {
            self.lost(SourceError::Network(
                "the player did not start again in time".into(),
            ));
        }
        self.sink_events();
        self.report_position();
    }

    fn emit(&self, e: PlayerEvent) {
        let _ = self.events.send(e);
    }

    fn emit_queue(&self) {
        self.emit(PlayerEvent::QueueChanged(self.queue.snapshot()));
    }

    fn set_state(&mut self, new: PlayerState) {
        let changed = std::mem::discriminant(&self.state) != std::mem::discriminant(&new)
            || self.state.track() != new.track();
        self.state = new;
        if changed {
            self.emit(PlayerEvent::StateChanged(self.state.clone()));
        }
    }

    fn send(&mut self, command: RemoteCommand) {
        if let Err(error) = self.remote.send(command) {
            tracing::debug!(%error, "remote command not sent");
        }
    }

    // --- commands ---

    fn command(&mut self, cmd: PlayerCommand) {
        if self.elsewhere.state().is_some() && self.command_elsewhere(&cmd) {
            return;
        }
        match cmd {
            PlayerCommand::ForgetElsewhere => self.forget_elsewhere(),
            PlayerCommand::SentElsewhere(tracks) => {
                let playing = self.elsewhere.state().map(|e| e.track);
                self.sent = Some(Sent::new(tracks, playing.as_ref()));
            }
            PlayerCommand::Load {
                tracks,
                start,
                context,
                position,
            } => {
                if let Some(item) = self.queue.set_context(tracks, start, context).cloned() {
                    self.wait_with(item.id, position);
                }
                self.follow_elsewhere(false);
                self.emit_queue();
            }
            PlayerCommand::PlayTracks {
                tracks,
                start,
                context,
            } => {
                self.failures = 0;
                match self.queue.set_context(tracks, start, context).cloned() {
                    Some(item) => self.play(item.id),
                    None => self.stop(),
                }
                self.emit_queue();
            }
            PlayerCommand::PlayFromStart { tracks, context } => {
                self.failures = 0;
                match self.queue.set_context_from_start(tracks, context).cloned() {
                    Some(item) => self.play(item.id),
                    None => self.stop(),
                }
                self.emit_queue();
            }
            PlayerCommand::SetRecent(tracks) => self.queue.set_recent(tracks),
            PlayerCommand::Pause => self.pause(),
            PlayerCommand::Resume => self.resume(),
            PlayerCommand::TogglePause => match self.state {
                PlayerState::Paused { .. } => self.resume(),
                _ => self.pause(),
            },
            PlayerCommand::Stop => self.stop(),
            PlayerCommand::Next => {
                self.failures = 0;
                match self.queue.advance(true).cloned() {
                    Some(item) => self.play(item.id),
                    // Nothing in our queue: go on in the one of the other app.
                    None if self.foreign && !self.away && self.pending.is_none() => {
                        self.drop_audio();
                        self.anchor.position = Duration::ZERO;
                        self.anchor.at = Instant::now();
                        self.send(RemoteCommand::SkipNext);
                    }
                    None => {
                        self.stop();
                        self.emit(PlayerEvent::EndOfQueue);
                    }
                }
                self.emit_queue();
            }
            PlayerCommand::Previous => {
                if self.anchor.now() > RESTART_THRESHOLD && self.pending.is_none() {
                    self.seek(Duration::ZERO);
                } else if let Some(item) = self.queue.previous().cloned() {
                    self.play(item.id);
                    self.emit_queue();
                } else {
                    self.seek(Duration::ZERO);
                }
            }
            PlayerCommand::Seek(position) => self.seek(position),
            PlayerCommand::SkipTo(target) => {
                self.failures = 0;
                match self.queue.advance_to(&target).cloned() {
                    Some(item) => self.play(item.id),
                    None => tracing::warn!(%target, "track not in queue"),
                }
                self.emit_queue();
            }
            PlayerCommand::BackTo { back, track_id } => {
                match self.queue.back_to(back, &track_id).cloned() {
                    Some(item) => {
                        self.failures = 0;
                        self.play(item.id);
                        self.emit_queue();
                    }
                    None => tracing::warn!(%track_id, "track not in history"),
                }
            }
            PlayerCommand::Suggest { context_id, tracks } => {
                if self.queue.suggest(context_id, tracks) {
                    self.emit_queue();
                }
            }
            PlayerCommand::SetVolume(v) => self.set_volume(v.clamp(0.0, 1.0)),
            PlayerCommand::SetShuffle(mode) => {
                self.queue.set_shuffle(mode);
                self.emit(PlayerEvent::ShuffleChanged(mode));
                self.emit_queue();
            }
            PlayerCommand::MixIn(items) => {
                if self.queue.mix_in(items) {
                    self.emit_queue();
                }
            }
            PlayerCommand::KeepMixedIn(id) => {
                if self.queue.keep_mixed_in(&id) {
                    self.emit_queue();
                }
            }
            PlayerCommand::SetRepeat(mode) => {
                self.queue.set_repeat(mode);
                self.emit(PlayerEvent::RepeatChanged(mode));
                self.emit_queue();
            }
            PlayerCommand::Enqueue(items) => {
                self.queue.enqueue(items);
                self.emit_queue();
            }
            PlayerCommand::PlayNext(items) => {
                self.queue.play_next(items);
                self.emit_queue();
            }
            PlayerCommand::ClearQueue => {
                self.queue.clear_up_next();
                self.emit_queue();
            }
            PlayerCommand::RemoveFromQueue(location) => {
                if self.queue.remove(location) {
                    self.emit_queue();
                }
            }
        }
    }

    // --- another device ---

    /// While another device plays, our queue plays there. `false`: not for it.
    fn command_elsewhere(&mut self, cmd: &PlayerCommand) -> bool {
        let playing = self.elsewhere.state().map(|e| e.track);
        let ours = self.queue.current().map(|i| &i.id) == playing.as_ref();
        let restart = self.elsewhere.position() > RESTART_THRESHOLD;
        let track = match cmd {
            PlayerCommand::Next if self.queue.peek_skip().is_some() => self.queue.advance(true),
            PlayerCommand::Previous if ours && !restart => self.queue.previous(),
            PlayerCommand::SkipTo(target) => self.queue.advance_to(target),
            PlayerCommand::BackTo { back, track_id } => self.queue.back_to(*back, track_id),
            PlayerCommand::PlayTracks {
                tracks,
                start,
                context,
            } if !tracks.is_empty() => {
                self.queue
                    .set_context(tracks.clone(), *start, context.clone())
            }
            PlayerCommand::PlayFromStart { tracks, context } if !tracks.is_empty() => self
                .queue
                .set_context_from_start(tracks.clone(), context.clone()),
            _ => None,
        };
        if let Some(track) = track.map(|i| i.id.clone()) {
            self.play_elsewhere(track, *cmd == PlayerCommand::Next);
            self.emit_queue();
            return true;
        }
        if let Some(c) = self.elsewhere.command(cmd) {
            self.emit(PlayerEvent::ControlElsewhere(c));
            self.emit_elsewhere();
            return true;
        }
        matches!(cmd, PlayerCommand::SkipTo(_) | PlayerCommand::BackTo { .. })
    }

    /// `track`, now the current one of our queue, with what follows it.
    fn play_elsewhere(&mut self, track: TrackId, next: bool) {
        let tracks = self.queue.snapshot().from_track(track.clone());
        tracing::info!(%track, count = tracks.len(), "our queue plays on the other device");
        let command = match &mut self.sent {
            // Already the next one there; starting it by name would play it twice.
            Some(sent) if next && sent.fed() == Some(&track) => {
                sent.moved_to(&track);
                ConnectCommand::Next
            }
            _ => {
                self.sent = Some(Sent::new(tracks.clone(), Some(&track)));
                ConnectCommand::PlayTracks(tracks)
            }
        };
        self.wait_with(track.clone(), Duration::ZERO);
        self.elsewhere.start(track);
        self.emit(PlayerEvent::ControlElsewhere(command));
        self.emit_elsewhere();
    }

    /// The other device went on, or `back`, to another track of our queue: so does the
    /// queue.
    fn follow_elsewhere(&mut self, back: bool) {
        let Some(track) = self.elsewhere.state().map(|e| e.track) else {
            return;
        };
        if self.queue.current().is_some_and(|i| i.id == track) {
            return;
        }
        let followed = if back && self.queue.peek_previous().is_some_and(|i| i.id == track) {
            self.queue.previous()
        } else {
            self.queue.follow_to(&track)
        };
        if followed.is_some() {
            self.wait_with(track, Duration::ZERO);
            self.emit_queue();
        }
    }

    /// The device is about to go on to something else than our next track, because it
    /// does not have it: hand it over.
    fn feed_elsewhere(&mut self) {
        let Some(sent) = self.sent.as_mut().filter(|s| s.fed().is_none()) else {
            return;
        };
        let Some(playing) = self.elsewhere.settled_track() else {
            return;
        };
        if self.queue.current().map(|i| &i.id) != Some(playing)
            || !self.elsewhere.playing()
            || self
                .elsewhere
                .remaining()
                .map_or(true, |left| left > FEED_BEFORE_END)
        {
            return;
        }
        let Some(next) = self.queue.peek_next().map(|i| i.id.clone()) else {
            return;
        };
        if next == *playing || sent.has(&next, self.queue.next_is_manual()) {
            return;
        }
        sent.feed(next.clone());
        self.emit(PlayerEvent::ControlElsewhere(ConnectCommand::Enqueue(next)));
    }

    /// The player here holds nothing; `track` is what resuming here would start.
    fn wait_with(&mut self, track: TrackId, position: Duration) {
        self.away = true;
        self.heard = None;
        self.duration = None;
        self.anchor.position = position;
        self.anchor.running = false;
        self.set_state(PlayerState::Paused {
            track,
            pos: position,
        });
    }

    fn play(&mut self, track: TrackId) {
        self.play_from(track, None);
    }

    fn play_from(&mut self, track: TrackId, seek: Option<Duration>) {
        self.forget_elsewhere();
        if let Some(old) = self.pending.take() {
            self.superseded.push(old.track);
        }
        self.superseded.retain(|t| *t != track);
        self.want_paused = false;
        self.sink.set_paused(false);
        if self.restarting.is_some() {
            self.away = true;
            self.anchor.position = seek.unwrap_or_default();
            self.set_state(PlayerState::Loading { track });
            return;
        }
        // Our own leftover at the front of the player's queue would otherwise come
        // up again later, so use it up.
        let command = if self.ahead.front().is_some_and(|(t, ok)| *ok && *t == track) {
            self.ahead.pop_front();
            RemoteCommand::SkipNext
        } else {
            RemoteCommand::Play(track.clone())
        };
        self.pending = Some(Pending {
            track: track.clone(),
            since: Instant::now(),
            seek,
            skipped: command == RemoteCommand::SkipNext,
        });
        self.set_state(PlayerState::Loading { track });
        if let Err(error) = self.remote.send(command) {
            self.play_refused(error);
        }
    }

    fn pause(&mut self) {
        let Some(track) = self.state.track().cloned() else {
            return;
        };
        if matches!(self.state, PlayerState::Paused { .. }) {
            return;
        }
        self.want_paused = true;
        self.anchor.position = self.audible_position();
        self.anchor.at = Instant::now();
        self.anchor.running = false;
        self.silence();
        self.settle_until = Instant::now() + SETTLE;
        self.send(RemoteCommand::Pause);
        let pos = if self.pending.is_some() {
            Duration::ZERO
        } else {
            self.anchor.position
        };
        self.set_state(PlayerState::Paused { track, pos });
    }

    fn resume(&mut self) {
        let PlayerState::Paused { track, pos } = self.state.clone() else {
            return;
        };
        if self.away {
            self.play_from(track, Some(pos));
            return;
        }
        self.want_paused = false;
        self.sink.set_paused(false);
        if self.pending.is_some() {
            self.set_state(PlayerState::Loading { track });
            return;
        }
        self.settle_until = Instant::now() + SETTLE;
        self.anchor.at = Instant::now();
        self.anchor.running = true;
        self.send(RemoteCommand::Resume);
        self.set_state(PlayerState::Playing { track, pos });
    }

    fn seek(&mut self, position: Duration) {
        if let Some(p) = &mut self.pending {
            p.seek = Some(position);
            return;
        }
        let Some(track) = self.state.track().cloned() else {
            return;
        };
        let position = self.duration.map_or(position, |d| position.min(d));
        self.anchor.position = position;
        self.anchor.at = Instant::now();
        if !self.away {
            self.drop_audio();
            self.send(RemoteCommand::Seek(position));
        }
        self.update_position(position);
        self.last_position = Instant::now();
        self.emit(PlayerEvent::Position { track, position });
    }

    fn stop(&mut self) {
        if let Some(p) = self.pending.take() {
            self.superseded.push(p.track);
        }
        self.want_paused = true;
        self.silence();
        self.settle_until = Instant::now() + SETTLE;
        if !self.inactive {
            self.send(RemoteCommand::Pause);
        }
        self.go_idle();
    }

    fn go_idle(&mut self) {
        self.heard = None;
        self.duration = None;
        self.anchor.running = false;
        self.anchor.position = Duration::ZERO;
        self.set_state(PlayerState::Idle);
    }

    fn set_volume(&mut self, v: f32) {
        self.volume = v;
        if matches!(self.state, PlayerState::Playing { .. }) {
            self.sink.set_volume(v);
        } else {
            self.sink.set_volume_immediately(v);
        }
        if !self.routed {
            self.send_volume();
        }
        self.emit(PlayerEvent::VolumeChanged(v));
    }

    /// Routed: the player runs at full level and our output sets the volume.
    fn send_volume(&mut self) {
        if self.inactive {
            // Sent once this player is the active device again.
            return;
        }
        self.volume_sent = Instant::now();
        let v = self.source_volume();
        self.send(RemoteCommand::SetVolume(v));
    }

    fn source_volume(&self) -> f32 {
        if self.routed && self.releasing.is_none() {
            1.0
        } else {
            self.volume
        }
    }

    // --- what the player reports ---

    fn remote_event(&mut self, event: RemoteEvent) {
        match event {
            RemoteEvent::Ready => {
                self.send_volume();
                if self.restarting.take().is_some() {
                    self.go_on();
                }
            }
            RemoteEvent::Restarting => self.wait_for_restart(),
            RemoteEvent::Track { id, duration } => self.on_track(id, duration),
            RemoteEvent::Status(status) => self.on_status(status),
            RemoteEvent::Position(position) => self.on_position(position),
            RemoteEvent::Volume(v) => self.on_volume(v),
            RemoteEvent::Quality(quality) => self.on_quality(quality),
            RemoteEvent::Enqueued => {
                if let Some(item) = self.ahead.iter_mut().find(|(_, ok)| !ok) {
                    item.1 = true;
                }
            }
            RemoteEvent::EnqueueFailed => {
                if let Some(i) = self.ahead.iter().position(|(_, ok)| !ok) {
                    self.ahead.remove(i);
                }
            }
            RemoteEvent::Waiting(tracks) => self.on_waiting(&tracks),
            RemoteEvent::Suggestions(tracks) => {
                // While another track starts these still follow from the old one.
                if self.pending.is_none() && !self.away {
                    self.suggested.extend(tracks.iter().cloned());
                    self.emit(PlayerEvent::Suggestions(tracks));
                }
            }
            RemoteEvent::PlayFailed(error) => {
                if self.pending.is_some() {
                    self.play_failed(error);
                }
            }
            RemoteEvent::Active => {
                self.inactive = false;
                self.forget_elsewhere();
                self.send_volume();
            }
            RemoteEvent::Elsewhere(event) => {
                self.inactive = true;
                // Ours is on its way and takes the playback over.
                if self.pending.is_none() {
                    let shown = self.elsewhere.state();
                    self.elsewhere.on_event(*event);
                    let now = self.elsewhere.state();
                    if shown != now {
                        let before = shown.map(|e| e.track);
                        let track = now.map(|e| e.track).filter(|t| before.as_ref() != Some(t));
                        let back = match (&mut self.sent, &track) {
                            (Some(sent), Some(track)) => sent.moved_to(track),
                            _ => false,
                        };
                        self.emit_elsewhere();
                        self.follow_elsewhere(back);
                    }
                }
            }
            RemoteEvent::Inactive => {
                self.inactive = true;
                if self.pending.is_none() && self.restarting.is_none() {
                    self.leave();
                }
            }
            RemoteEvent::Lost(error) => self.lost(error),
        }
    }

    fn lost(&mut self, error: SourceError) {
        self.restarting = None;
        self.inactive = false;
        self.forget_elsewhere();
        self.ahead.clear();
        if self.pending.is_some() {
            self.play_refused(error);
            return;
        }
        if matches!(
            self.state,
            PlayerState::Playing { .. }
                | PlayerState::Buffering { .. }
                | PlayerState::Loading { .. }
        ) {
            if let Some(track) = self.state.track().cloned() {
                self.emit(PlayerEvent::TrackFailed {
                    track,
                    error: error.into(),
                });
            }
        }
        self.leave();
    }

    /// Keeps the track and position until the player is back. Unlike after `Lost`, a
    /// track that plays is shown as loading, not as paused, and another device that
    /// plays stays shown: it goes on without the player here.
    fn wait_for_restart(&mut self) {
        self.restarting = Some(Instant::now());
        self.inactive = false;
        self.ahead.clear();
        self.superseded.clear();
        self.loaded = None;
        self.loaded_at = None;
        let position = match self.pending.take() {
            Some(p) => p.seek.unwrap_or_default(),
            None => self.audible_position(),
        };
        self.away = true;
        self.heard = None;
        self.anchor.position = position;
        self.anchor.running = false;
        self.drop_audio();
        match self.state.clone() {
            PlayerState::Playing { track, .. } | PlayerState::Buffering { track, .. } => {
                self.set_state(PlayerState::Buffering {
                    track,
                    pos: position,
                });
            }
            PlayerState::Paused { .. } => self.update_position(position),
            _ => {}
        }
    }

    /// The player is back after `wait_for_restart`.
    fn go_on(&mut self) {
        if let PlayerState::Loading { track } | PlayerState::Buffering { track, .. } = &self.state {
            let position = self.anchor.position;
            self.play_from(track.clone(), (!position.is_zero()).then_some(position));
        }
    }

    fn emit_elsewhere(&mut self) {
        self.last_position = Instant::now();
        self.emit(PlayerEvent::Elsewhere(self.elsewhere.state()));
    }

    fn forget_elsewhere(&mut self) {
        let shown = self.elsewhere.state().is_some();
        self.elsewhere = Other::new();
        self.sent = None;
        if shown {
            self.emit_elsewhere();
        }
    }

    /// Playback is no longer here; the track and position stay for a later resume.
    fn leave(&mut self) {
        self.away = true;
        self.heard = None;
        self.ahead.clear();
        if let Some(track) = self.state.track().cloned() {
            let pos = self.audible_position();
            self.anchor.position = pos;
            self.anchor.running = false;
            self.silence();
            self.set_state(PlayerState::Paused { track, pos });
        }
    }

    fn on_track(&mut self, id: TrackId, duration: Option<Duration>) {
        if self.loaded.as_ref().map(|(loaded, _)| loaded) != Some(&id) {
            self.quality = None;
            self.loaded_at = None;
        }
        self.loaded = Some((id.clone(), duration));
        if let Some(pending) = &self.pending {
            let ours = id == pending.track
                || (self.heard.as_ref() != Some(&id) && !self.superseded.contains(&id));
            if ours {
                self.started(id, duration);
            }
            return;
        }
        if self.heard.as_ref() == Some(&id) {
            self.on_duration(duration);
            return;
        }
        if self.state.track().is_none() || self.away {
            // Shown once it plays (see `on_status`): it may be the tail of a track
            // we stopped.
            return;
        }
        let from_us = self.ahead.front().is_some_and(|(t, _)| *t == id);
        if from_us || self.remaining().map_or(true, |left| left <= NEAR_END) {
            self.natural_end(Some((id, duration)));
        } else {
            tracing::info!(track = %id, "track chosen in another Spotify app");
            self.ahead.clear();
            self.chosen_elsewhere(id, duration);
        }
    }

    /// Soloist first reports the whole length, and a moment later the one without
    /// the part that overlaps with the next track.
    fn on_duration(&mut self, duration: Option<Duration>) {
        let Some(duration) = duration.filter(|d| self.duration != Some(*d)) else {
            return;
        };
        self.duration = Some(duration);
        if self.away {
            return;
        }
        if let Some(track) = self.state.track().cloned() {
            self.emit(PlayerEvent::DurationChanged { track, duration });
        }
    }

    fn started(&mut self, id: TrackId, duration: Option<Duration>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        self.superseded.clear();
        self.failures = 0;
        let paused = self.want_paused;
        let unsure = pending.skipped && id != pending.track;
        self.now_playing(pending.track.clone(), id, duration);
        self.unsure = unsure.then_some(pending.track);
        if let Some(position) = pending.seek {
            self.seek(position);
        }
        if paused {
            self.pause();
        }
    }

    /// Started from another Spotify app. If it is a track further on in our queue
    /// (which went along to that device), our queue follows.
    fn chosen_elsewhere(&mut self, id: TrackId, duration: Option<Duration>) {
        let current = self.queue.current().is_some_and(|i| i.id == id);
        if !current && self.queue.advance_to(&id).is_some() {
            self.emit_queue();
        }
        self.now_playing(id.clone(), id, duration);
        self.foreign = true;
    }

    /// `track` is the ID in our queue, `heard` the one the player reports.
    fn now_playing(&mut self, track: TrackId, heard: TrackId, duration: Option<Duration>) {
        self.heard = Some(heard);
        self.duration = duration;
        self.away = false;
        self.foreign = false;
        self.suggested.clear();
        self.want_paused = false;
        self.enqueue_tried = false;
        self.unsure = None;
        self.started_at = Instant::now();
        self.settle_until = self.started_at + SETTLE;
        self.anchor = Anchor {
            position: Duration::ZERO,
            at: self.started_at,
            running: true,
        };
        self.set_state(PlayerState::Playing {
            track: track.clone(),
            pos: Duration::ZERO,
        });
        self.emit(PlayerEvent::TrackChanged {
            track,
            duration,
            quality: self.quality.clone(),
        });
    }

    fn on_quality(&mut self, quality: Option<AudioQuality>) {
        if self.quality == quality {
            return;
        }
        self.quality = quality.clone();
        // Otherwise it goes out with the track, once that is ours.
        let ours = self.loaded.as_ref().map(|(id, _)| id) == self.heard.as_ref();
        if self.pending.is_some() || self.away || !ours {
            return;
        }
        if let Some(track) = self.state.track().cloned() {
            self.emit(PlayerEvent::QualityChanged { track, quality });
        }
    }

    /// The current track ended. `playing` is what the player went on to, if anything.
    fn natural_end(&mut self, playing: Option<(TrackId, Option<Duration>)>) {
        let handed_over = self.ahead.pop_front();
        match self.queue.advance(false).cloned() {
            Some(next) => {
                let right = playing.filter(|(id, _)| {
                    *id == next.id || handed_over.is_some_and(|(t, ok)| ok && t == next.id)
                });
                match right {
                    Some((id, duration)) => {
                        let unsure = (id != next.id).then(|| next.id.clone());
                        self.now_playing(next.id, id, duration);
                        self.unsure = unsure;
                    }
                    None => self.play(next.id),
                }
            }
            None => {
                let theirs = |(id, _): &(TrackId, _)| self.foreign && !self.suggested.contains(id);
                match playing.filter(theirs) {
                    // Nothing in our queue: go on in the one of the other app.
                    Some((id, duration)) => self.chosen_elsewhere(id, duration),
                    None => {
                        // The player continues with its own suggestions: not wanted here.
                        self.want_paused = true;
                        self.settle_until = Instant::now() + SETTLE;
                        self.send(RemoteCommand::Pause);
                        if let Some(c) = &mut self.capture {
                            c.discard();
                        }
                        self.go_idle();
                        self.emit(PlayerEvent::EndOfQueue);
                    }
                }
            }
        }
        self.emit_queue();
    }

    /// A track that should be playing but still waits has older ones in front of it.
    /// Skip to it, or everything after it would be heard one track late.
    fn on_waiting(&mut self, tracks: &[TrackId]) {
        let Some(track) = self.unsure.take() else {
            return;
        };
        if self.pending.is_some() || self.away || self.state.track() != Some(&track) {
            return;
        }
        let Some(before) = tracks.iter().position(|t| *t == track) else {
            return;
        };
        tracing::info!(%track, before, "older tracks in the player's queue, skipping them");
        self.superseded.extend(self.heard.clone());
        self.superseded.extend_from_slice(&tracks[..before]);
        self.superseded.retain(|t| *t != track);
        self.drop_audio();
        self.pending = Some(Pending {
            track: track.clone(),
            since: Instant::now(),
            seek: None,
            skipped: true,
        });
        let paused = self.want_paused;
        if !paused {
            self.set_state(PlayerState::Loading { track });
        }
        for _ in 0..=before {
            self.send(RemoteCommand::SkipNext);
        }
    }

    fn on_status(&mut self, status: RemoteStatus) {
        if self.pending.is_some() {
            return;
        }
        if self.away || self.state.track().is_none() {
            // Started here from another Spotify app.
            if status == RemoteStatus::Playing && Instant::now() >= self.settle_until {
                if let Some((id, duration)) = self.loaded.clone() {
                    self.sink.set_paused(false);
                    self.chosen_elsewhere(id, duration);
                    if let Some((position, at)) = self.loaded_at.take() {
                        self.anchor.position = position;
                        self.anchor.at = at;
                    }
                }
            }
            return;
        }
        let Some(track) = self.state.track().cloned() else {
            return;
        };
        let pos = self.anchor.now();
        let rendering = self.state.is_rendering();
        match status {
            RemoteStatus::Paused | RemoteStatus::Idle if rendering => {
                if self.remaining().is_some_and(|left| left <= END_SLACK) {
                    self.natural_end(None);
                } else if Instant::now() >= self.settle_until {
                    self.want_paused = true;
                    self.anchor.position = pos;
                    self.anchor.running = false;
                    self.silence();
                    self.set_state(PlayerState::Paused { track, pos });
                }
            }
            RemoteStatus::Buffering if rendering => {
                self.anchor.position = pos;
                self.anchor.running = false;
                self.set_state(PlayerState::Buffering { track, pos });
            }
            RemoteStatus::Playing if rendering => {
                if !self.anchor.running {
                    self.anchor.at = Instant::now();
                    self.anchor.running = true;
                }
                self.set_state(PlayerState::Playing { track, pos });
            }
            // Resumed from another Spotify app.
            RemoteStatus::Playing if Instant::now() >= self.settle_until => {
                self.want_paused = false;
                self.sink.set_paused(false);
                self.anchor.at = Instant::now();
                self.anchor.running = true;
                self.set_state(PlayerState::Playing { track, pos });
            }
            _ => {}
        }
    }

    fn on_position(&mut self, position: Duration) {
        if self.pending.is_some() {
            return;
        }
        if self.away || self.state.track().is_none() {
            // Moved here in the middle of a track: used once that plays.
            self.loaded_at = Some((position, Instant::now()));
            return;
        }
        // Repeat one: the same track starts again, so no track change is reported.
        let again = self.ahead.front().map(|(t, _)| t) == self.state.track()
            && self.remaining().is_some_and(|left| left <= NEAR_END)
            && position < RESTART_THRESHOLD;
        if again {
            if let Some(heard) = self.heard.clone() {
                self.natural_end(Some((heard, self.duration)));
            }
        }
        self.anchor.position = position;
        self.anchor.at = Instant::now();
    }

    fn on_volume(&mut self, v: f32) {
        let wanted = self.source_volume();
        if same_volume(v, wanted) {
            if self.releasing.is_some() {
                self.release_capture();
            }
            return;
        }
        if self.volume_sent.elapsed() < VOLUME_RETRY {
            return;
        }
        if self.started_at.elapsed() < FRESH_STREAM || self.pending.is_some() {
            self.send_volume();
            return;
        }
        // Changed from another Spotify app.
        self.set_volume(v);
        if self.routed {
            self.send_volume();
        }
    }

    // --- failures ---

    /// The player cannot play at all right now: skipping tracks would not help.
    fn play_refused(&mut self, error: SourceError) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let error = PlaybackError::Source(error);
        tracing::warn!(track = %pending.track, %error, "remote player unavailable");
        self.emit(PlayerEvent::TrackFailed {
            track: pending.track.clone(),
            error,
        });
        // Paused, so "play" tries the same track again once the player is ready.
        self.away = true;
        self.heard = None;
        self.anchor.running = false;
        self.anchor.position = pending.seek.unwrap_or_default();
        self.silence();
        self.set_state(PlayerState::Paused {
            track: pending.track,
            pos: self.anchor.position,
        });
    }

    fn play_failed(&mut self, error: SourceError) {
        if matches!(
            error,
            SourceError::NotAuthenticated | SourceError::AccessDenied(_) | SourceError::Network(_)
        ) {
            self.play_refused(error);
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        tracing::warn!(track = %pending.track, %error, "remote player refused the track");
        self.failures += 1;
        self.emit(PlayerEvent::TrackFailed {
            track: pending.track,
            error: error.into(),
        });
        if self.failures >= MAX_CONSECUTIVE_FAILURES {
            self.stop();
            return;
        }
        let paused = self.want_paused;
        match self.queue.advance(false).cloned() {
            Some(next) => {
                self.play(next.id);
                if paused {
                    self.pause();
                }
            }
            None => {
                self.stop();
                self.emit(PlayerEvent::EndOfQueue);
            }
        }
        self.emit_queue();
    }

    // --- next track ---

    fn hand_over_next(&mut self) {
        if self.enqueue_tried
            || self.pending.is_some()
            || !matches!(self.state, PlayerState::Playing { .. })
            || !self.ahead.is_empty()
            || self
                .remaining()
                .map_or(true, |left| left > ENQUEUE_BEFORE_END)
        {
            return;
        }
        let Some(next) = self.queue.peek_next().map(|i| i.id.clone()) else {
            return;
        };
        self.enqueue_tried = true;
        if self
            .remote
            .send(RemoteCommand::Enqueue(next.clone()))
            .is_ok()
        {
            self.ahead.push_back((next, false));
        }
    }

    // --- audio ---

    fn follow_capture(&mut self) {
        let Some(capture) = &self.capture else {
            return;
        };
        match capture.state() {
            CaptureState::Routed if !self.routed => {
                tracing::info!("player audio goes through Duckify's equalizer and output");
                self.routed = true;
                self.sink.set_volume_immediately(self.volume);
                self.send_volume();
            }
            CaptureState::Direct if self.routed => {
                self.routed = false;
                self.releasing = None;
                self.sink.clear();
                self.send_volume();
            }
            CaptureState::Failed => match self.releasing {
                // Lower the player first: it runs at full level while routed.
                None => {
                    tracing::warn!("audio capture failed, the player uses its own output");
                    self.releasing = Some(Instant::now());
                    self.sink.clear();
                    self.send_volume();
                }
                Some(since) if since.elapsed() > RELEASE_TIMEOUT => self.release_capture(),
                Some(_) => {}
            },
            _ => {}
        }
    }

    fn release_capture(&mut self) {
        self.releasing = None;
        self.routed = false;
        if let Some(c) = &mut self.capture {
            c.release();
        }
    }

    fn pump(&mut self) {
        if !self.routed || self.releasing.is_some() {
            return;
        }
        let Some(capture) = &mut self.capture else {
            return;
        };
        let audible = matches!(
            self.state,
            PlayerState::Playing { .. }
                | PlayerState::Buffering { .. }
                | PlayerState::Loading { .. }
        );
        if !audible {
            capture.discard();
            return;
        }
        let (buffered, free) = (self.sink.buffered(), self.sink.free_space());
        let second = self.sink.input_format().samples_for(Duration::from_secs(1));
        let room = buffered.saturating_add(free).min(second);
        self.buf.clear();
        if buffered == 0 {
            // Start with a half full buffer, so late audio does not make a gap.
            let channels = usize::from(self.sink.input_format().channels.get()).max(1);
            let silence = room / 2;
            self.buf.resize(silence - silence % channels, 0.0);
        }
        let primed = self.buf.len();
        let fill = if room == 0 || primed > 0 {
            0.5
        } else {
            (buffered as f32 / room as f32).min(1.0)
        };
        capture.read(self.sink.input_format(), fill, &mut self.buf);
        if self.buf.len() == primed {
            return;
        }
        self.eq.process(&mut self.buf[primed..]);
        self.sink.write(&self.buf);
    }

    /// Stops the sound at once, without waiting for the player to react.
    fn silence(&mut self) {
        self.sink.set_paused(true);
        self.drop_audio();
    }

    fn drop_audio(&mut self) {
        self.sink.clear();
        if let Some(c) = &mut self.capture {
            c.discard();
        }
    }

    fn sink_events(&mut self) {
        for e in self.sink.drain_events() {
            match e {
                // The player simply had nothing to play.
                SinkEvent::Underrun => {}
                SinkEvent::DeviceChanged { name } => self.emit(PlayerEvent::DeviceChanged { name }),
                SinkEvent::Error(error) => tracing::warn!(%error, "output error"),
            }
        }
    }

    // --- position ---

    fn remaining(&self) -> Option<Duration> {
        self.duration.map(|d| d.saturating_sub(self.anchor.now()))
    }

    /// What the listener hears now: audio still in our buffer comes later.
    fn audible_position(&self) -> Duration {
        let position = self.anchor.now();
        let position = self.duration.map_or(position, |d| position.min(d));
        if self.routed && self.anchor.running {
            let buffered = self.sink.input_format().duration_of(self.sink.buffered());
            position.saturating_sub(buffered)
        } else {
            position
        }
    }

    fn update_position(&mut self, position: Duration) {
        if let PlayerState::Playing { pos, .. }
        | PlayerState::Paused { pos, .. }
        | PlayerState::Buffering { pos, .. } = &mut self.state
        {
            *pos = position;
        }
    }

    fn report_position(&mut self) {
        if self.elsewhere.state().is_some() {
            let due = self.last_position.elapsed() >= self.position_interval;
            if self.elsewhere.playing() && due {
                self.emit_elsewhere();
            }
            return;
        }
        if !self.state.is_rendering() || self.last_position.elapsed() < self.position_interval {
            return;
        }
        self.last_position = Instant::now();
        let Some(track) = self.state.track().cloned() else {
            return;
        };
        let position = self.audible_position();
        self.update_position(position);
        self.emit(PlayerEvent::Position { track, position });
    }
}

#[cfg(test)]
mod tests {
    use super::same_volume;

    #[test]
    fn rounded_volume_is_the_same_and_a_step_is_not() {
        let step = 10f32.powf(0.5 / 20.0);
        let half = step.sqrt();
        for v in [1.0, 0.25, 0.05] {
            assert!(same_volume(v, v / half), "{v}");
            assert!(!same_volume(v, v / step), "{v}");
        }
        assert!(same_volume(0.0, 0.0));
        assert!(!same_volume(0.0, 0.05));
    }
}
