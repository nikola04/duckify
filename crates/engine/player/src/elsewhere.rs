//! Playback on another device of the account, as the remote player reports it.
//!
//! Only followed and controlled here: Duckify's own queue and track stay as they
//! were, for when playback comes back.

use crate::command::PlayerCommand;
use crate::event::Elsewhere;
use crate::player::RESTART_THRESHOLD;
use duckify_domain::ports::{ConnectCommand, RemoteEvent, RemoteStatus};
use duckify_domain::TrackId;
use std::time::{Duration, Instant};

/// What is reported this soon after a command may be from before it.
const SETTLE: Duration = Duration::from_secs(1);
/// A track we started there shows up within this time, or it did not start.
const START_TIMEOUT: Duration = Duration::from_secs(6);

/// A track we started, not reported yet.
struct Starting {
    /// Reports of these are from before it.
    old: Vec<TrackId>,
    until: Instant,
}

pub(crate) struct Other {
    track: Option<TrackId>,
    duration: Option<Duration>,
    playing: bool,
    position: Duration,
    /// When `position` was right.
    at: Instant,
    /// It has played since it became the active device. A track left paused there
    /// long ago does not replace Duckify's own.
    shown: bool,
    settle_until: Instant,
    starting: Option<Starting>,
}

impl Other {
    pub(crate) fn new() -> Self {
        let now = Instant::now();
        Self {
            track: None,
            duration: None,
            playing: false,
            position: Duration::ZERO,
            at: now,
            shown: false,
            settle_until: now,
            starting: None,
        }
    }

    pub(crate) fn state(&self) -> Option<Elsewhere> {
        let track = self.track.clone().filter(|_| self.shown)?;
        Some(Elsewhere {
            track,
            duration: self.duration,
            playing: self.playing,
            position: self.now(),
        })
    }

    pub(crate) fn playing(&self) -> bool {
        self.playing
    }

    /// The track that plays there, as far as it is certain.
    pub(crate) fn settled_track(&self) -> Option<&TrackId> {
        let settled = self.starting.is_none() && Instant::now() >= self.settle_until;
        self.track.as_ref().filter(|_| self.shown && settled)
    }

    pub(crate) fn remaining(&self) -> Option<Duration> {
        self.duration.map(|d| d.saturating_sub(self.now()))
    }

    /// We start `track` there: shown at once, without waiting for the report.
    pub(crate) fn start(&mut self, track: TrackId) {
        let mut old = self.starting.take().map_or_else(Vec::new, |s| s.old);
        old.extend(self.track.take());
        old.retain(|t| *t != track);
        self.starting = (!old.is_empty()).then(|| Starting {
            old,
            until: Instant::now() + START_TIMEOUT,
        });
        self.track = Some(track);
        self.duration = None;
        self.playing = true;
        self.shown = true;
        self.set_position(Duration::ZERO);
        self.settle_until = Instant::now() + SETTLE;
    }

    pub(crate) fn position(&self) -> Duration {
        self.now()
    }

    fn now(&self) -> Duration {
        let position = if self.playing {
            self.position + self.at.elapsed()
        } else {
            self.position
        };
        self.duration.map_or(position, |d| position.min(d))
    }

    fn set_position(&mut self, position: Duration) {
        self.position = position;
        self.at = Instant::now();
    }

    fn set_playing(&mut self, playing: bool) {
        self.set_position(self.now());
        self.playing = playing;
    }

    pub(crate) fn on_event(&mut self, event: RemoteEvent) {
        if let Some(starting) = &self.starting {
            let old = match &event {
                RemoteEvent::Track { id, .. } => starting.old.contains(id),
                _ => true,
            };
            if old && Instant::now() < starting.until {
                return;
            }
            self.starting = None;
        }
        let settled = Instant::now() >= self.settle_until;
        match event {
            RemoteEvent::Track { id, duration } => {
                if self.track.as_ref() != Some(&id) {
                    self.track = Some(id);
                    self.duration = None;
                    self.set_position(Duration::ZERO);
                }
                self.duration = duration.or(self.duration);
            }
            RemoteEvent::Status(RemoteStatus::Idle) => *self = Self::new(),
            RemoteEvent::Status(status) if settled => {
                let playing = status != RemoteStatus::Paused;
                self.set_playing(playing);
                self.shown |= playing;
            }
            RemoteEvent::Position(position) if settled => self.set_position(position),
            _ => {}
        }
    }

    /// Does the command at once here, and says what to tell the device.
    pub(crate) fn command(&mut self, command: &PlayerCommand) -> Option<ConnectCommand> {
        let wanted = match command {
            PlayerCommand::Pause | PlayerCommand::Stop => ConnectCommand::Pause,
            PlayerCommand::Resume => ConnectCommand::Play,
            PlayerCommand::TogglePause if self.playing => ConnectCommand::Pause,
            PlayerCommand::TogglePause => ConnectCommand::Play,
            PlayerCommand::Previous if self.now() > RESTART_THRESHOLD => {
                ConnectCommand::Seek(Duration::ZERO)
            }
            // The track that follows is known only once the device reports it.
            PlayerCommand::Previous => return Some(ConnectCommand::Previous),
            PlayerCommand::Next => return Some(ConnectCommand::Next),
            PlayerCommand::Seek(p) => {
                ConnectCommand::Seek(self.duration.map_or(*p, |d| (*p).min(d)))
            }
            PlayerCommand::SetVolume(v) => ConnectCommand::SetVolume(v.clamp(0.0, 1.0)),
            _ => return None,
        };
        match &wanted {
            ConnectCommand::Play => self.set_playing(true),
            ConnectCommand::Pause => self.set_playing(false),
            ConnectCommand::Seek(p) => self.set_position(*p),
            ConnectCommand::SetVolume(_) => return Some(wanted),
            _ => {}
        }
        self.settle_until = Instant::now() + SETTLE;
        Some(wanted)
    }
}

/// Tracks of our queue that the other device has.
pub(crate) struct Sent {
    /// Given at once; it plays them one after another.
    tracks: Vec<TrackId>,
    /// Which of `tracks` it goes on to.
    next: usize,
    /// Put in that device's own queue, so it plays before `tracks` go on.
    fed: Option<TrackId>,
}

impl Sent {
    /// `playing` is what that device plays now, as far as it is known.
    pub(crate) fn new(tracks: Vec<TrackId>, playing: Option<&TrackId>) -> Self {
        let next = usize::from(playing.is_some() && playing == tracks.first());
        Self {
            tracks,
            next,
            fed: None,
        }
    }

    pub(crate) fn fed(&self) -> Option<&TrackId> {
        self.fed.as_ref()
    }

    pub(crate) fn feed(&mut self, track: TrackId) {
        self.fed = Some(track);
    }

    /// The device plays `track` now; `true` = it went back to it.
    pub(crate) fn moved_to(&mut self, track: &TrackId) -> bool {
        if self.fed.as_ref() == Some(track) {
            self.fed = None;
            return false;
        }
        let (before, after) = self.tracks.split_at(self.next);
        if before.last() == Some(track) {
            return true;
        }
        let ahead = after.iter().position(|t| t == track);
        let back = ahead.is_none();
        let at = ahead
            .map(|i| self.next + i)
            .or_else(|| before.iter().rposition(|t| t == track));
        let Some(at) = at else {
            // A track of its own.
            return false;
        };
        self.next = at + 1;
        // Its own queue comes first, so what we put there did not arrive.
        self.fed = None;
        back
    }

    /// Whether the device plays `track` without being told: right after the current
    /// one, or for one that is not `urgent` also later.
    pub(crate) fn has(&self, track: &TrackId, urgent: bool) -> bool {
        let ahead = &self.tracks[self.next..];
        if urgent {
            ahead.first() == Some(track)
        } else {
            ahead.contains(track)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(t: &str) -> TrackId {
        t.into()
    }

    fn sent(tracks: &[&str]) -> Sent {
        Sent::new(tracks.iter().map(|t| id(t)).collect(), None)
    }

    #[test]
    fn sent_tracks_are_followed_forward_and_back() {
        let mut s = sent(&["a", "b", "c", "a"]);
        assert!(s.has(&id("a"), true), "not started yet");
        assert!(!s.moved_to(&id("a")));
        assert!(s.has(&id("b"), true));
        // Reported again: still the first "a", not the last.
        s.moved_to(&id("a"));
        assert!(s.has(&id("b"), true));
        assert!(!s.moved_to(&id("c")), "skipped one");
        assert!(!s.has(&id("b"), false));
        assert!(s.moved_to(&id("b")), "went back");
        assert!(s.has(&id("c"), true));
        assert!(!s.moved_to(&id("own")));
        assert!(s.has(&id("c"), true));
        assert!(s.has(&id("a"), false) && !s.has(&id("a"), true));
    }

    #[test]
    fn track_that_was_fed_comes_before_the_rest() {
        let mut s = Sent::new(vec![id("a"), id("b"), id("c")], Some(&id("a")));
        s.feed(id("x"));
        s.moved_to(&id("x"));
        assert!(s.fed().is_none());
        assert!(s.has(&id("b"), true));
        // Never arrived there: the device went on without it.
        s.feed(id("y"));
        s.moved_to(&id("b"));
        assert!(s.fed().is_none());
        assert!(s.has(&id("c"), true));
    }
}
