//! Jedinstveno stanje aplikacije. UI ga samo čita.

use duckify_domain::ports::BrowserPrompt;
use duckify_domain::{
    Album, AlbumId, Artist, ArtistId, AudioQuality, AuthError, PageReq, Playlist, PlaylistId,
    SearchResults, Track, TrackId, UserId, UserProfile,
};
use duckify_player::{QueueSnapshot, RepeatMode, ShuffleMode};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Most tracks of the last session's queue sent to another device.
const MAX_RESTORED: usize = 100;

/// UI dobija kopiju posle svake promene (dok pesma svira i 4 puta u sekundi), pa su
/// velike kolekcije u `Arc`: kopija je tada jeftina bez obzira na broj pesama.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppState {
    pub session: SessionStatus,
    /// What plays now, here or on another device of the account.
    pub playback: PlaybackState,
    /// This computer's own playback while `playback` shows another device's.
    pub local: Option<Box<PlaybackState>>,
    pub queue: QueueSnapshot,
    /// What follows the track of the last session, until the player gets a queue.
    pub restored_next: Vec<TrackId>,
    pub search: SearchState,
    pub library: LibraryState,
    /// Poznati metapodaci pesama (za prikaz reda i "now playing").
    pub tracks: Arc<HashMap<TrackId, Track>>,
    /// Poruke za korisnika (najnovije na kraju, najviše `MAX_NOTICES`).
    pub notices: Vec<Notice>,
    /// Brojač za ID poruka (raste stalno, i kad se sve poruke uklone).
    pub notice_seq: u64,
}

impl AppState {
    /// `playback` is that of another device of the account.
    pub fn plays_elsewhere(&self) -> bool {
        self.local.is_some()
    }

    /// `track` and what follows it in Duckify's queue, for another device.
    pub(crate) fn queue_from(&self, track: TrackId) -> Vec<TrackId> {
        let mut tracks = self.queue.from_track(track);
        if self.queue.current.is_none() {
            tracks.extend(self.restored_next.iter().cloned());
            tracks.truncate(MAX_RESTORED);
        }
        tracks
    }

    /// Playback of the player on this computer.
    pub(crate) fn local_mut(&mut self) -> &mut PlaybackState {
        self.local.as_deref_mut().unwrap_or(&mut self.playback)
    }

    /// Metapodaci trenutne pesme, ako su poznati.
    pub fn current_track(&self) -> Option<&Track> {
        self.playback
            .track
            .as_ref()
            .and_then(|id| self.tracks.get(id))
    }
}

pub const MAX_NOTICES: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: u64,
    pub text: String,
    /// Short confirmation (liked, added to playlist): a small toast that leaves quickly.
    pub brief: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SessionStatus {
    #[default]
    LoggedOut,
    /// `Some` while the login waits for the user in the browser.
    LoggingIn(Option<BrowserPrompt>),
    LoggedIn(UserProfile),
    /// Logged out because the login failed or expired.
    Failed(AuthError),
    LoggingOut,
    /// Logged out here, but the saved login could not be removed: the next start
    /// would log in again.
    LogoutFailed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PlaybackStatus {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Buffering,
    Error(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaybackState {
    pub status: PlaybackStatus,
    pub track: Option<TrackId>,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub volume: f32,
    pub shuffle: ShuffleMode,
    pub repeat: RepeatMode,
    pub device: Option<String>,
    /// Kvalitet trenutne pesme (format i protok), ako je poznat.
    pub quality: Option<AudioQuality>,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Idle,
            track: None,
            position: Duration::ZERO,
            duration: None,
            volume: 1.0,
            shuffle: ShuffleMode::Off,
            repeat: RepeatMode::Off,
            device: None,
            quality: None,
        }
    }
}

impl PlaybackState {
    pub fn is_playing(&self) -> bool {
        matches!(
            self.status,
            PlaybackStatus::Playing | PlaybackStatus::Buffering | PlaybackStatus::Loading
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchState {
    pub query: String,
    pub loading: bool,
    pub results: Option<SearchResults>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Loadable<T> {
    #[default]
    NotLoaded,
    Loading,
    Loaded(T),
    Failed(String),
}

impl<T> Loadable<T> {
    pub fn loaded(&self) -> Option<&T> {
        match self {
            Self::Loaded(t) => Some(t),
            _ => None,
        }
    }
}

/// Odakle dolazi otvorena lista pesama.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListSource {
    Playlist(PlaylistId),
    Album(AlbumId),
    Saved,
}

/// The page a closed window showed. Its data stays when memory is freed, so the window
/// opens again as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptPage {
    List(ListSource),
    Artist(ArtistId),
    Search,
}

/// Lista pesama otvorena na ekranu (plejlista, album, omiljene). Puni se po stranicama.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackList {
    pub source: ListSource,
    pub title: Option<String>,
    /// The album itself, when the list is one (known once it is read from the server).
    pub album: Option<Album>,
    pub tracks: Arc<Vec<Track>>,
    pub total: u32,
    pub complete: bool,
    pub error: Option<String>,
    /// Prikazuje se keširana verzija dok se sveža učitava u pozadini.
    pub refreshing: bool,
}

impl TrackList {
    /// Prazna lista koja se tek učitava.
    pub fn empty(source: ListSource, title: Option<String>) -> Self {
        Self {
            source,
            title,
            album: None,
            tracks: Arc::default(),
            total: 0,
            complete: false,
            error: None,
            refreshing: false,
        }
    }
}

/// An artist's page. Its parts load separately, so each has its own state.
#[derive(Clone, Debug, PartialEq)]
pub struct ArtistPage {
    pub id: ArtistId,
    pub artist: Loadable<Artist>,
    /// Songs loaded so far.
    pub songs: Loadable<Arc<Vec<Track>>>,
    /// Where to look for more songs (`None` = all are here).
    pub more_songs: Option<PageReq>,
    pub loading_songs: bool,
    /// Albums loaded so far.
    pub albums: Loadable<Arc<Vec<Album>>>,
    /// How many albums the artist has on the server.
    pub total_albums: u32,
    /// Where the next page of albums starts (`None` = all are here).
    pub more_albums: Option<PageReq>,
    pub loading_albums: bool,
}

impl ArtistPage {
    /// Nothing is known yet; everything is being loaded.
    pub fn loading(id: ArtistId) -> Self {
        Self {
            id,
            artist: Loadable::Loading,
            songs: Loadable::Loading,
            more_songs: None,
            loading_songs: false,
            albums: Loadable::Loading,
            total_albums: 0,
            more_albums: None,
            loading_albums: false,
        }
    }
}

/// Poslednja cela verzija liste (u memoriji i na disku), za trenutni prikaz.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CachedList {
    pub title: Option<String>,
    #[serde(default)]
    pub album: Option<Album>,
    pub tracks: Arc<Vec<Track>>,
    pub total: u32,
    /// Dokle je lista pročitana na serveru. Više od `tracks.len()` kad je servis
    /// preskočio stavke koje nisu pesme (npr. epizode).
    #[serde(default)]
    pub scanned: u32,
    /// Kad je lista poslednji put cela preuzeta (ms od UNIX epohe); 0 = zastarela.
    #[serde(default)]
    pub fetched_at_ms: u64,
    /// Server version of the list when it was fetched (playlist `snapshot_id`,
    /// or total + newest track for liked songs). Same version = no refetch.
    #[serde(default)]
    pub version: Option<String>,
}

/// The playlist list as saved on disk.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CachedPlaylists {
    /// Account it belongs to, if known.
    pub owner: Option<UserId>,
    pub list: Vec<Playlist>,
}

impl CachedList {
    /// Odakle kreće sledeća stranica.
    pub fn next_offset(&self) -> u32 {
        self.scanned.max(self.tracks.len() as u32)
    }

    pub fn is_complete(&self) -> bool {
        self.next_offset() >= self.total
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryState {
    pub playlists: Loadable<Vec<Playlist>>,
    pub open: Option<TrackList>,
    /// The artist opened last.
    pub artist: Option<ArtistPage>,
    /// Most listened first; empty until known.
    pub top_artists: Arc<Vec<Artist>>,
    /// Omiljene pesme za koje znamo (iz liste omiljenih, provere ili izmene).
    pub liked: Arc<HashSet<TrackId>>,
    /// Spotify Connect devices on the account (read when the device picker opens).
    pub connect: Loadable<Vec<duckify_domain::ConnectDevice>>,
}
