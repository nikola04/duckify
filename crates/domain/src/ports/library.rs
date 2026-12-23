//! Biblioteka korisnika: plejliste i omiljene pesme.

use crate::{Artist, CatalogError, Page, PageReq, Playlist, PlaylistId, Track, TrackId};
use std::future::Future;

pub trait PlaylistReader: Send + Sync {
    fn my_playlists(
        &self,
        page: PageReq,
    ) -> impl Future<Output = Result<Page<Playlist>, CatalogError>> + Send;
    fn playlist(
        &self,
        id: &PlaylistId,
    ) -> impl Future<Output = Result<Playlist, CatalogError>> + Send;
    fn tracks(
        &self,
        id: &PlaylistId,
        page: PageReq,
    ) -> impl Future<Output = Result<Page<Track>, CatalogError>> + Send;
}

pub trait PlaylistWriter: Send + Sync {
    /// Creates an empty private playlist owned by the user.
    fn create(&self, name: &str) -> impl Future<Output = Result<Playlist, CatalogError>> + Send;
    fn add(
        &self,
        id: &PlaylistId,
        tracks: &[TrackId],
    ) -> impl Future<Output = Result<(), CatalogError>> + Send;
    fn remove(
        &self,
        id: &PlaylistId,
        tracks: &[TrackId],
    ) -> impl Future<Output = Result<(), CatalogError>> + Send;
    /// Takes the playlist out of the user's library (Spotify's "delete": the
    /// owner unfollows it; the server keeps it for its other followers).
    fn unfollow(&self, id: &PlaylistId) -> impl Future<Output = Result<(), CatalogError>> + Send;
}

/// Omiljene ("lajkovane") pesme.
pub trait SavedTracks: Send + Sync {
    fn saved(
        &self,
        page: PageReq,
    ) -> impl Future<Output = Result<Page<Track>, CatalogError>> + Send;
    fn save(&self, ids: &[TrackId]) -> impl Future<Output = Result<(), CatalogError>> + Send;
    fn unsave(&self, ids: &[TrackId]) -> impl Future<Output = Result<(), CatalogError>> + Send;
    /// Za svaki ID da li je sačuvan; redosled odgovara `ids`.
    fn contains(
        &self,
        ids: &[TrackId],
    ) -> impl Future<Output = Result<Vec<bool>, CatalogError>> + Send;
}

/// What the user listens to the most.
pub trait TopArtists: Send + Sync {
    /// Most played first, over about the last six months.
    fn my_top_artists(
        &self,
        page: PageReq,
    ) -> impl Future<Output = Result<Page<Artist>, CatalogError>> + Send;
}

/// What the account's active Connect device should do.
#[derive(Clone, Debug, PartialEq)]
pub enum ConnectCommand {
    Play,
    Pause,
    Next,
    Previous,
    Seek(std::time::Duration),
    /// 0.0 ..= 1.0
    SetVolume(f32),
    /// Plays these in place of what it has, from the start of the first one.
    PlayTracks(Vec<TrackId>),
    /// Plays this one after the current one.
    Enqueue(TrackId),
}

impl ConnectCommand {
    /// Whether sending it twice does the same as once.
    pub fn is_idempotent(&self) -> bool {
        !matches!(self, Self::Next | Self::Previous | Self::Enqueue(_))
    }
}

/// Spotify Connect: the account's other devices, moving playback to them and
/// controlling it there.
pub trait ConnectDevices: Send + Sync {
    fn devices(
        &self,
    ) -> impl Future<Output = Result<Vec<crate::ConnectDevice>, CatalogError>> + Send;
    /// Starts playing on `device_id`: `tracks`, the first one from `position`
    /// (continues what Duckify was playing). Without any, moves the account's current
    /// playback there.
    fn play_on(
        &self,
        device_id: &str,
        tracks: &[crate::TrackId],
        position: std::time::Duration,
    ) -> impl Future<Output = Result<(), CatalogError>> + Send;
    /// `NotFound` when no device is active any more.
    fn control(
        &self,
        command: &ConnectCommand,
    ) -> impl Future<Output = Result<(), CatalogError>> + Send;
}
