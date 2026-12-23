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

/// Spotify Connect: the account's other devices and moving playback to them.
pub trait ConnectDevices: Send + Sync {
    fn devices(
        &self,
    ) -> impl Future<Output = Result<Vec<crate::ConnectDevice>, CatalogError>> + Send;
    /// Starts playing on `device_id`: `track` from `position` if given (continues
    /// what Duckify was playing), otherwise moves the account's current playback.
    fn play_on(
        &self,
        device_id: &str,
        track: Option<&crate::TrackId>,
        position: std::time::Duration,
    ) -> impl Future<Output = Result<(), CatalogError>> + Send;
}
