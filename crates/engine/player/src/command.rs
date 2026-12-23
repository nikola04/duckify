//! Komande plejera (Command pattern).

use crate::policy::repeat::RepeatMode;
use crate::policy::shuffle::ShuffleMode;
use duckify_domain::{AlbumId, ArtistId, PlaylistId, TrackId};
use std::time::Duration;

/// Pesma u redu, sa podacima koji trebaju politikama (gapless, smart shuffle).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueItem {
    pub id: TrackId,
    pub album: Option<AlbumId>,
    pub artist: Option<ArtistId>,
    /// Suggested by smart shuffle: not a part of the album or playlist.
    pub mixed_in: bool,
}

impl QueueItem {
    pub fn new(id: TrackId) -> Self {
        Self {
            id,
            album: None,
            artist: None,
            mixed_in: false,
        }
    }
}

impl From<TrackId> for QueueItem {
    fn from(id: TrackId) -> Self {
        Self::new(id)
    }
}

impl From<&duckify_domain::Track> for QueueItem {
    fn from(t: &duckify_domain::Track) -> Self {
        Self {
            id: t.id.clone(),
            album: t.album.as_ref().map(|a| a.id.clone()),
            artist: t.artists.first().map(|a| a.id.clone()),
            mixed_in: false,
        }
    }
}

/// Stable location of an upcoming item in the queue snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueLocation {
    /// Position in the manually queued items, including play-next items.
    Manual { index: usize, track_id: TrackId },
    /// Position in the upcoming items from the current album or playlist.
    Context { index: usize, track_id: TrackId },
    /// Position in the tracks that follow the context.
    Suggested { index: usize, track_id: TrackId },
}

/// Odakle dolaze pesme koje se puštaju.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PlayContext {
    #[default]
    None,
    Album(AlbumId),
    Playlist(PlaylistId),
    Artist(ArtistId),
    SavedTracks,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerCommand {
    /// Zamenjuje kontekst reda i pušta `tracks[start]`.
    PlayTracks {
        tracks: Vec<QueueItem>,
        start: usize,
        context: PlayContext,
    },
    /// Replaces the context and plays it from the beginning: its first song, or any
    /// with shuffle on.
    PlayFromStart {
        tracks: Vec<QueueItem>,
        context: PlayContext,
    },
    /// Songs heard before this run of the app, the newest first. Shuffle puts them late.
    SetRecent(Vec<TrackId>),
    Pause,
    Resume,
    TogglePause,
    Stop,
    Next,
    /// Na početak pesme ako je prošlo više od 3 s, inače prethodna.
    Previous,
    /// Povratak na pesmu iz istorije, `back`-tu unazad (1 = poslednja puštena).
    BackTo {
        back: usize,
        track_id: TrackId,
    },
    Seek(Duration),
    /// 0.0 ..= 1.0
    SetVolume(f32),
    SetShuffle(ShuffleMode),
    /// Suggested songs to spread between the upcoming ones (only in smart shuffle).
    MixIn(Vec<QueueItem>),
    /// The suggested song became a part of the playlist.
    KeepMixedIn(TrackId),
    SetRepeat(RepeatMode),
    /// Na kraj ručnog reda.
    Enqueue(Vec<QueueItem>),
    /// Odmah posle trenutne pesme.
    PlayNext(Vec<QueueItem>),
    /// Pesme za posle konteksta; važe samo za `QueueSnapshot::context_id` za koji su
    /// nađene.
    Suggest {
        context_id: u64,
        tracks: Vec<QueueItem>,
    },
    /// Briše ručni red.
    ClearQueue,
    /// Uklanja jednu stavku iz ručnog reda ili trenutnog konteksta.
    RemoveFromQueue(QueueLocation),
    /// Skok na pesmu iz reda (ručnog ili konteksta); preskočene idu u istoriju.
    SkipTo(TrackId),
    /// The other device that was playing is gone: control this player again.
    ForgetElsewhere,
    /// Another device was given these tracks of our queue, the current one first.
    SentElsewhere(Vec<TrackId>),
    /// Fills the queue without playing: `tracks[start]` waits, paused at `position`.
    Load {
        tracks: Vec<QueueItem>,
        start: usize,
        context: PlayContext,
        position: Duration,
    },
}

impl PlayerCommand {
    /// Goes to the device that plays now, whichever that is.
    pub fn controls_playback(&self) -> bool {
        matches!(
            self,
            Self::Pause
                | Self::Resume
                | Self::TogglePause
                | Self::Stop
                | Self::Next
                | Self::Previous
                | Self::Seek(_)
                | Self::SetVolume(_)
        )
    }
}
