//! Playback done by another program (e.g. Spotify Soloist) that Duckify controls.
//!
//! Such a player decodes and streams by itself, so it is not a `TrackSource`: it
//! only takes commands and reports what it is doing. What it plays may be routed
//! back through Duckify by an [`AudioCapture`].

use crate::{AudioFormat, AudioQuality, SourceError, TrackId};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum RemoteCommand {
    /// Start this track now.
    Play(TrackId),
    Pause,
    Resume,
    Seek(Duration),
    /// Gain, 0.0 ..= 1.0. An adapter converts it if its player uses another scale.
    SetVolume(f32),
    /// Play this track after the current one, without a gap.
    Enqueue(TrackId),
    /// Go to the track that `Enqueue` added.
    SkipNext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteStatus {
    Idle,
    Playing,
    Paused,
    Buffering,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RemoteEvent {
    /// Connected and signed in; commands work from now on.
    Ready,
    /// The track loaded in the player; may repeat for the same track.
    Track {
        id: TrackId,
        duration: Option<Duration>,
    },
    Status(RemoteStatus),
    /// Position at the moment the event is read.
    Position(Duration),
    /// Gain, like in `SetVolume`.
    Volume(f32),
    /// Quality of the loaded track; `None` = not known (yet).
    Quality(Option<AudioQuality>),
    Enqueued,
    EnqueueFailed,
    /// Tracks waiting in the player's own queue; follows every `Track` that changes
    /// what plays. Some may be from an earlier run or another Spotify app.
    Waiting(Vec<TrackId>),
    /// What the player would go on with by itself, best first.
    Suggestions(Vec<TrackId>),
    PlayFailed(SourceError),
    /// Playback moved to another device of the account.
    Inactive,
    /// This player is the account's active device again.
    Active,
    /// What another device of the account does while it is the active one: `Track`,
    /// `Status` or `Position`. `Idle` = nothing there that can be shown.
    Elsewhere(Box<RemoteEvent>),
    /// The player starts again on purpose, e.g. to use another output; `Ready` follows
    /// and what played goes on.
    Restarting,
    /// The player stopped or lost its connection; `Ready` follows if it recovers.
    Lost(SourceError),
}

/// Commands are asynchronous: the outcome comes from `poll`.
pub trait RemotePlayer: Send {
    /// `Err` when the player cannot take the command at all (not signed in, stopped).
    fn send(&mut self, command: RemoteCommand) -> Result<(), SourceError>;

    /// Events since the last call. Never blocks.
    fn poll(&mut self) -> Vec<RemoteEvent>;
}

impl<T: RemotePlayer + ?Sized> RemotePlayer for Box<T> {
    fn send(&mut self, command: RemoteCommand) -> Result<(), SourceError> {
        (**self).send(command)
    }
    fn poll(&mut self) -> Vec<RemoteEvent> {
        (**self).poll()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureState {
    /// The player is heard through its own output.
    Direct,
    /// The player's own output is silent; its audio has to be read and played.
    Routed,
    /// Capture broke while routed. The player stays silent until `release`, so its
    /// volume can be set back first.
    Failed,
}

/// Audio of a [`RemotePlayer`], taken over from the operating system.
pub trait AudioCapture: Send {
    fn state(&self) -> CaptureState;

    /// Appends the audio that arrived, converted to `format`. `fill` (0.0 ..= 1.0)
    /// is how full the output buffer is; the implementation keeps it near the
    /// middle, since the two devices do not share a clock.
    fn read(&mut self, format: AudioFormat, fill: f32, out: &mut Vec<f32>);

    /// Throws away audio that arrived but was not read.
    fn discard(&mut self);

    /// After `Failed`: gives the player its own output back.
    fn release(&mut self);
}
