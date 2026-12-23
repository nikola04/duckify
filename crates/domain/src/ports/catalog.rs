//! Katalog: pretraga i čitanje albuma, izvođača i pesama.

use crate::{
    Album, AlbumDetails, AlbumId, AlbumRef, Artist, ArtistId, ArtistSongs, CatalogError, Page,
    PageReq, SearchKinds, SearchResults, Track, TrackId,
};
use std::future::Future;

pub trait CatalogSearch: Send + Sync {
    fn search(
        &self,
        query: &str,
        kinds: SearchKinds,
        page: PageReq,
    ) -> impl Future<Output = Result<SearchResults, CatalogError>> + Send;
}

pub trait TrackReader: Send + Sync {
    /// Metapodaci za više pesama; redosled odgovara `ids`, nepostojeće se izostavljaju.
    fn tracks(
        &self,
        ids: &[TrackId],
    ) -> impl Future<Output = Result<Vec<Track>, CatalogError>> + Send;
}

pub trait AlbumReader: Send + Sync {
    /// The album and the first page of its tracks.
    fn album(
        &self,
        id: &AlbumId,
    ) -> impl Future<Output = Result<AlbumDetails, CatalogError>> + Send;
    /// A later page of tracks. They carry `album`, which the service leaves out here.
    fn album_tracks(
        &self,
        album: &AlbumRef,
        page: PageReq,
    ) -> impl Future<Output = Result<Page<Track>, CatalogError>> + Send;
}

pub trait ArtistReader: Send + Sync {
    fn artist(&self, id: &ArtistId) -> impl Future<Output = Result<Artist, CatalogError>> + Send;
    /// The artist's songs, the best known first. Takes the whole artist, because an
    /// adapter may have to look the songs up by name.
    fn top_tracks(
        &self,
        artist: &Artist,
        page: PageReq,
    ) -> impl Future<Output = Result<ArtistSongs, CatalogError>> + Send;
    fn artist_albums(
        &self,
        id: &ArtistId,
        page: PageReq,
    ) -> impl Future<Output = Result<Page<Album>, CatalogError>> + Send;
}
