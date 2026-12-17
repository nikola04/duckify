//! Biblioteka korisnika: plejliste i omiljene pesme.

use crate::{CatalogError, Page, PageReq, Playlist, PlaylistId, Track, TrackId};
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
