//! Dekoratori: svaki implementira iste portove kao ono što omotava, pa se slažu
//! po želji: `Cached::new(RateLimited::new(Retrying::new(WebApiCatalog::new(auth)?)))`.

mod cached;
mod rate_limited;
mod retrying;

pub use cached::{CacheConfig, Cached};
pub use rate_limited::{RateLimitConfig, RateLimited};
pub use retrying::{RetryPolicy, Retrying};

/// Implementira sve portove kataloga i biblioteke za dekorator koji ima metodu
/// `async fn run(&self, idempotent: bool, f: impl Fn() -> Fut) -> Result<R, CatalogError>`
/// i polje `inner`.
macro_rules! delegate_ports {
    ($ty:ident) => {
        impl<T: duckify_domain::ports::CatalogSearch> duckify_domain::ports::CatalogSearch
            for $ty<T>
        {
            async fn search(
                &self,
                query: &str,
                kinds: duckify_domain::SearchKinds,
                page: duckify_domain::PageReq,
            ) -> Result<duckify_domain::SearchResults, duckify_domain::CatalogError> {
                self.run(true, || self.inner.search(query, kinds, page)).await
            }
        }

        impl<T: duckify_domain::ports::TrackReader> duckify_domain::ports::TrackReader for $ty<T> {
            async fn tracks(
                &self,
                ids: &[duckify_domain::TrackId],
            ) -> Result<Vec<duckify_domain::Track>, duckify_domain::CatalogError> {
                self.run(true, || self.inner.tracks(ids)).await
            }
        }

        impl<T: duckify_domain::ports::AlbumReader> duckify_domain::ports::AlbumReader for $ty<T> {
            async fn album(
                &self,
                id: &duckify_domain::AlbumId,
            ) -> Result<duckify_domain::AlbumDetails, duckify_domain::CatalogError> {
                self.run(true, || self.inner.album(id)).await
            }

            async fn album_tracks(
                &self,
                album: &duckify_domain::AlbumRef,
                page: duckify_domain::PageReq,
            ) -> Result<duckify_domain::Page<duckify_domain::Track>, duckify_domain::CatalogError>
            {
                self.run(true, || self.inner.album_tracks(album, page)).await
            }
        }

        impl<T: duckify_domain::ports::ArtistReader> duckify_domain::ports::ArtistReader
            for $ty<T>
        {
            async fn artist(
                &self,
                id: &duckify_domain::ArtistId,
            ) -> Result<duckify_domain::Artist, duckify_domain::CatalogError> {
                self.run(true, || self.inner.artist(id)).await
            }

            async fn top_tracks(
                &self,
                artist: &duckify_domain::Artist,
                page: duckify_domain::PageReq,
            ) -> Result<duckify_domain::ArtistSongs, duckify_domain::CatalogError> {
                self.run(true, || self.inner.top_tracks(artist, page)).await
            }

            async fn artist_albums(
                &self,
                id: &duckify_domain::ArtistId,
                page: duckify_domain::PageReq,
            ) -> Result<duckify_domain::Page<duckify_domain::Album>, duckify_domain::CatalogError>
            {
                self.run(true, || self.inner.artist_albums(id, page)).await
            }
        }

        impl<T: duckify_domain::ports::PlaylistReader> duckify_domain::ports::PlaylistReader
            for $ty<T>
        {
            async fn my_playlists(
                &self,
                page: duckify_domain::PageReq,
            ) -> Result<
                duckify_domain::Page<duckify_domain::Playlist>,
                duckify_domain::CatalogError,
            > {
                self.run(true, || self.inner.my_playlists(page)).await
            }

            async fn playlist(
                &self,
                id: &duckify_domain::PlaylistId,
            ) -> Result<duckify_domain::Playlist, duckify_domain::CatalogError> {
                self.run(true, || self.inner.playlist(id)).await
            }

            async fn tracks(
                &self,
                id: &duckify_domain::PlaylistId,
                page: duckify_domain::PageReq,
            ) -> Result<duckify_domain::Page<duckify_domain::Track>, duckify_domain::CatalogError>
            {
                self.run(true, || {
                    duckify_domain::ports::PlaylistReader::tracks(&self.inner, id, page)
                })
                .await
            }
        }

        impl<T: duckify_domain::ports::PlaylistWriter> duckify_domain::ports::PlaylistWriter
            for $ty<T>
        {
            /// Not idempotent either: a retry could create two playlists.
            async fn create(
                &self,
                name: &str,
            ) -> Result<duckify_domain::Playlist, duckify_domain::CatalogError> {
                self.run(false, || self.inner.create(name)).await
            }

            /// Dodavanje nije idempotentno (ponavljanje bi dodalo duplikate).
            async fn add(
                &self,
                id: &duckify_domain::PlaylistId,
                tracks: &[duckify_domain::TrackId],
            ) -> Result<(), duckify_domain::CatalogError> {
                self.run(false, || self.inner.add(id, tracks)).await
            }

            async fn remove(
                &self,
                id: &duckify_domain::PlaylistId,
                tracks: &[duckify_domain::TrackId],
            ) -> Result<(), duckify_domain::CatalogError> {
                self.run(true, || self.inner.remove(id, tracks)).await
            }

            async fn unfollow(
                &self,
                id: &duckify_domain::PlaylistId,
            ) -> Result<(), duckify_domain::CatalogError> {
                self.run(true, || self.inner.unfollow(id)).await
            }
        }

        impl<T: duckify_domain::ports::TopArtists> duckify_domain::ports::TopArtists for $ty<T> {
            async fn my_top_artists(
                &self,
                page: duckify_domain::PageReq,
            ) -> Result<duckify_domain::Page<duckify_domain::Artist>, duckify_domain::CatalogError>
            {
                self.run(true, || self.inner.my_top_artists(page)).await
            }
        }

        impl<T: duckify_domain::ports::SavedTracks> duckify_domain::ports::SavedTracks for $ty<T> {
            async fn saved(
                &self,
                page: duckify_domain::PageReq,
            ) -> Result<duckify_domain::Page<duckify_domain::Track>, duckify_domain::CatalogError>
            {
                self.run(true, || self.inner.saved(page)).await
            }

            async fn save(
                &self,
                ids: &[duckify_domain::TrackId],
            ) -> Result<(), duckify_domain::CatalogError> {
                self.run(true, || self.inner.save(ids)).await
            }

            async fn unsave(
                &self,
                ids: &[duckify_domain::TrackId],
            ) -> Result<(), duckify_domain::CatalogError> {
                self.run(true, || self.inner.unsave(ids)).await
            }

            async fn contains(
                &self,
                ids: &[duckify_domain::TrackId],
            ) -> Result<Vec<bool>, duckify_domain::CatalogError> {
                self.run(true, || self.inner.contains(ids)).await
            }
        }

        impl<T: duckify_domain::ports::ConnectDevices> duckify_domain::ports::ConnectDevices
            for $ty<T>
        {
            async fn devices(
                &self,
            ) -> Result<Vec<duckify_domain::ConnectDevice>, duckify_domain::CatalogError> {
                self.run(true, || self.inner.devices()).await
            }

            async fn play_on(
                &self,
                device_id: &str,
                tracks: &[duckify_domain::TrackId],
                position: std::time::Duration,
            ) -> Result<(), duckify_domain::CatalogError> {
                self.run(true, || self.inner.play_on(device_id, tracks, position))
                    .await
            }

            async fn control(
                &self,
                command: &duckify_domain::ports::ConnectCommand,
            ) -> Result<(), duckify_domain::CatalogError> {
                self.run(command.is_idempotent(), || self.inner.control(command))
                    .await
            }
        }
    };
}

pub(crate) use delegate_ports;
