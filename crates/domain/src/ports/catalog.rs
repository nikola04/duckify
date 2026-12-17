//! Katalog: pretraga i čitanje albuma, izvođača i pesama.

use crate::{
    Album, AlbumId, Artist, ArtistId, CatalogError, Page, PageReq, SearchKinds, SearchResults,
    Track, TrackId,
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
    fn album(&self, id: &AlbumId) -> impl Future<Output = Result<Album, CatalogError>> + Send;
    fn album_tracks(
        &self,
        id: &AlbumId,
        page: PageReq,
    ) -> impl Future<Output = Result<Page<Track>, CatalogError>> + Send;
}

pub trait ArtistReader: Send + Sync {
    fn artist(&self, id: &ArtistId) -> impl Future<Output = Result<Artist, CatalogError>> + Send;
    fn top_tracks(
        &self,
        id: &ArtistId,
    ) -> impl Future<Output = Result<Vec<Track>, CatalogError>> + Send;
    fn artist_albums(
        &self,
        id: &ArtistId,
        page: PageReq,
    ) -> impl Future<Output = Result<Page<Album>, CatalogError>> + Send;
}
