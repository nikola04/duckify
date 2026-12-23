//! `Cached<T>`: keš u memoriji sa rokom trajanja (TTL) i ograničenim brojem stavki.
//!
//! Katalog (pretraga, albumi, izvođači, pesme) se kešira duže; biblioteka
//! korisnika (plejliste, omiljene) kraće, i briše se posle izmena kroz isti
//! dekorator (`add`/`remove`, `save`/`unsave`). Greške se ne keširaju.
//!
//! NE radi: trajni keš na disku (to je `storage`), spajanje istovremenih
//! identičnih zahteva.

use duckify_domain::ports::{
    AlbumReader, ArtistReader, CatalogSearch, PlaylistReader, PlaylistWriter, SavedTracks,
    TopArtists, TrackReader,
};
use duckify_domain::{
    Album, AlbumDetails, AlbumId, AlbumRef, Artist, ArtistId, ArtistSongs, CatalogError, Page,
    PageReq, Playlist, PlaylistId, SearchKinds, SearchResults, Track, TrackId,
};
use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheConfig {
    /// TTL za katalog (ne menja se često).
    pub catalog_ttl: Duration,
    /// TTL za biblioteku korisnika (može da se promeni iz drugog klijenta).
    pub library_ttl: Duration,
    /// Najviše stavki; posle toga izbacuje se najstarija.
    pub capacity: usize,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            catalog_ttl: Duration::from_secs(10 * 60),
            library_ttl: Duration::from_secs(60),
            capacity: 512,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Search(String, SearchKinds, PageReq),
    Tracks(Vec<TrackId>),
    Album(AlbumId),
    AlbumTracks(AlbumId, PageReq),
    Artist(ArtistId),
    TopTracks(ArtistId, PageReq),
    ArtistAlbums(ArtistId, PageReq),
    MyPlaylists(PageReq),
    Playlist(PlaylistId),
    PlaylistTracks(PlaylistId, PageReq),
    Saved(PageReq),
    Contains(Vec<TrackId>),
}

#[derive(Clone)]
enum Value {
    Search(SearchResults),
    TrackList(Vec<Track>),
    ArtistSongs(ArtistSongs),
    Album(AlbumDetails),
    TrackPage(Page<Track>),
    Artist(Artist),
    AlbumPage(Page<Album>),
    PlaylistPage(Page<Playlist>),
    Playlist(Playlist),
    Bools(Vec<bool>),
}

struct Entry {
    value: Value,
    inserted: Instant,
    expires: Instant,
}

pub struct Cached<T> {
    inner: T,
    config: CacheConfig,
    map: Mutex<HashMap<Key, Entry>>,
}

impl<T> Cached<T> {
    pub fn new(inner: T) -> Self {
        Self::with_config(inner, CacheConfig::default())
    }

    pub fn with_config(inner: T, config: CacheConfig) -> Self {
        Self {
            inner,
            config,
            map: Mutex::new(HashMap::new()),
        }
    }

    pub fn inner(&self) -> &T {
        &self.inner
    }

    /// Briše ceo keš (npr. posle odjave).
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Entry>> {
        self.map.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn lookup(&self, key: &Key) -> Option<Value> {
        let now = Instant::now();
        let mut map = self.lock();
        match map.get(key) {
            Some(e) if e.expires > now => Some(e.value.clone()),
            Some(_) => {
                map.remove(key);
                None
            }
            None => None,
        }
    }

    fn store(&self, key: Key, value: Value, ttl: Duration) {
        if self.config.capacity == 0 {
            return;
        }
        let now = Instant::now();
        let mut map = self.lock();
        map.retain(|_, e| e.expires > now);
        if map.len() >= self.config.capacity && !map.contains_key(&key) {
            if let Some(oldest) = map
                .iter()
                .min_by_key(|(_, e)| e.inserted)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        map.insert(
            key,
            Entry {
                value,
                inserted: now,
                expires: now + ttl,
            },
        );
    }

    fn invalidate(&self, pred: impl Fn(&Key) -> bool) {
        self.lock().retain(|k, _| !pred(k));
    }

    async fn cached<R: Clone>(
        &self,
        key: Key,
        ttl: Duration,
        wrap: fn(R) -> Value,
        unwrap: fn(Value) -> Option<R>,
        fut: impl Future<Output = Result<R, CatalogError>>,
    ) -> Result<R, CatalogError> {
        if let Some(v) = self.lookup(&key).and_then(unwrap) {
            return Ok(v);
        }
        let r = fut.await?;
        self.store(key, wrap(r.clone()), ttl);
        Ok(r)
    }
}

macro_rules! unwrap_as {
    ($variant:ident) => {
        |v| match v {
            Value::$variant(x) => Some(x),
            _ => None,
        }
    };
}

impl<T: CatalogSearch> CatalogSearch for Cached<T> {
    async fn search(
        &self,
        query: &str,
        kinds: SearchKinds,
        page: PageReq,
    ) -> Result<SearchResults, CatalogError> {
        let key = Key::Search(query.trim().to_lowercase(), kinds, page);
        self.cached(
            key,
            self.config.catalog_ttl,
            Value::Search,
            unwrap_as!(Search),
            self.inner.search(query, kinds, page),
        )
        .await
    }
}

impl<T: TrackReader> TrackReader for Cached<T> {
    async fn tracks(&self, ids: &[TrackId]) -> Result<Vec<Track>, CatalogError> {
        self.cached(
            Key::Tracks(ids.to_vec()),
            self.config.catalog_ttl,
            Value::TrackList,
            unwrap_as!(TrackList),
            self.inner.tracks(ids),
        )
        .await
    }
}

impl<T: AlbumReader> AlbumReader for Cached<T> {
    async fn album(&self, id: &AlbumId) -> Result<AlbumDetails, CatalogError> {
        self.cached(
            Key::Album(id.clone()),
            self.config.catalog_ttl,
            Value::Album,
            unwrap_as!(Album),
            self.inner.album(id),
        )
        .await
    }

    async fn album_tracks(
        &self,
        album: &AlbumRef,
        page: PageReq,
    ) -> Result<Page<Track>, CatalogError> {
        self.cached(
            Key::AlbumTracks(album.id.clone(), page),
            self.config.catalog_ttl,
            Value::TrackPage,
            unwrap_as!(TrackPage),
            self.inner.album_tracks(album, page),
        )
        .await
    }
}

impl<T: ArtistReader> ArtistReader for Cached<T> {
    async fn artist(&self, id: &ArtistId) -> Result<Artist, CatalogError> {
        self.cached(
            Key::Artist(id.clone()),
            self.config.catalog_ttl,
            Value::Artist,
            unwrap_as!(Artist),
            self.inner.artist(id),
        )
        .await
    }

    async fn top_tracks(
        &self,
        artist: &Artist,
        page: PageReq,
    ) -> Result<ArtistSongs, CatalogError> {
        self.cached(
            Key::TopTracks(artist.id.clone(), page),
            self.config.catalog_ttl,
            Value::ArtistSongs,
            unwrap_as!(ArtistSongs),
            self.inner.top_tracks(artist, page),
        )
        .await
    }

    async fn artist_albums(
        &self,
        id: &ArtistId,
        page: PageReq,
    ) -> Result<Page<Album>, CatalogError> {
        self.cached(
            Key::ArtistAlbums(id.clone(), page),
            self.config.catalog_ttl,
            Value::AlbumPage,
            unwrap_as!(AlbumPage),
            self.inner.artist_albums(id, page),
        )
        .await
    }
}

impl<T: PlaylistReader> PlaylistReader for Cached<T> {
    async fn my_playlists(&self, page: PageReq) -> Result<Page<Playlist>, CatalogError> {
        self.cached(
            Key::MyPlaylists(page),
            self.config.library_ttl,
            Value::PlaylistPage,
            unwrap_as!(PlaylistPage),
            self.inner.my_playlists(page),
        )
        .await
    }

    async fn playlist(&self, id: &PlaylistId) -> Result<Playlist, CatalogError> {
        self.cached(
            Key::Playlist(id.clone()),
            self.config.library_ttl,
            Value::Playlist,
            unwrap_as!(Playlist),
            self.inner.playlist(id),
        )
        .await
    }

    async fn tracks(&self, id: &PlaylistId, page: PageReq) -> Result<Page<Track>, CatalogError> {
        self.cached(
            Key::PlaylistTracks(id.clone(), page),
            self.config.library_ttl,
            Value::TrackPage,
            unwrap_as!(TrackPage),
            PlaylistReader::tracks(&self.inner, id, page),
        )
        .await
    }
}

impl<T> Cached<T> {
    fn invalidate_playlist(&self, id: &PlaylistId) {
        self.invalidate(|k| match k {
            Key::Playlist(p) | Key::PlaylistTracks(p, _) => p == id,
            // Broj pesama u listi plejlista se promenio.
            Key::MyPlaylists(_) => true,
            _ => false,
        });
    }

    fn invalidate_saved(&self) {
        self.invalidate(|k| matches!(k, Key::Saved(_) | Key::Contains(_)));
    }
}

impl<T: PlaylistWriter> PlaylistWriter for Cached<T> {
    async fn create(&self, name: &str) -> Result<Playlist, CatalogError> {
        let r = self.inner.create(name).await;
        self.invalidate(|k| matches!(k, Key::MyPlaylists(_)));
        r
    }

    async fn add(&self, id: &PlaylistId, tracks: &[TrackId]) -> Result<(), CatalogError> {
        // Briše se i posle greške: deo pesama je možda već dodat.
        let r = self.inner.add(id, tracks).await;
        self.invalidate_playlist(id);
        r
    }

    async fn remove(&self, id: &PlaylistId, tracks: &[TrackId]) -> Result<(), CatalogError> {
        let r = self.inner.remove(id, tracks).await;
        self.invalidate_playlist(id);
        r
    }

    async fn unfollow(&self, id: &PlaylistId) -> Result<(), CatalogError> {
        let r = self.inner.unfollow(id).await;
        self.invalidate_playlist(id);
        self.invalidate(|k| matches!(k, Key::MyPlaylists(_)));
        r
    }
}

/// Not cached here: asked for once a day, and the answer is then kept on disk.
impl<T: TopArtists> TopArtists for Cached<T> {
    async fn my_top_artists(&self, page: PageReq) -> Result<Page<Artist>, CatalogError> {
        self.inner.my_top_artists(page).await
    }
}

/// Devices change all the time: never cached.
impl<T: duckify_domain::ports::ConnectDevices> duckify_domain::ports::ConnectDevices for Cached<T> {
    async fn devices(&self) -> Result<Vec<duckify_domain::ConnectDevice>, CatalogError> {
        self.inner.devices().await
    }

    async fn play_on(
        &self,
        device_id: &str,
        tracks: &[TrackId],
        position: Duration,
    ) -> Result<(), CatalogError> {
        self.inner.play_on(device_id, tracks, position).await
    }

    async fn control(
        &self,
        command: &duckify_domain::ports::ConnectCommand,
    ) -> Result<(), CatalogError> {
        self.inner.control(command).await
    }
}

impl<T: SavedTracks> SavedTracks for Cached<T> {
    async fn saved(&self, page: PageReq) -> Result<Page<Track>, CatalogError> {
        self.cached(
            Key::Saved(page),
            self.config.library_ttl,
            Value::TrackPage,
            unwrap_as!(TrackPage),
            self.inner.saved(page),
        )
        .await
    }

    async fn save(&self, ids: &[TrackId]) -> Result<(), CatalogError> {
        let r = self.inner.save(ids).await;
        self.invalidate_saved();
        r
    }

    async fn unsave(&self, ids: &[TrackId]) -> Result<(), CatalogError> {
        let r = self.inner.unsave(ids).await;
        self.invalidate_saved();
        r
    }

    async fn contains(&self, ids: &[TrackId]) -> Result<Vec<bool>, CatalogError> {
        self.cached(
            Key::Contains(ids.to_vec()),
            self.config.library_ttl,
            Value::Bools,
            unwrap_as!(Bools),
            self.inner.contains(ids),
        )
        .await
    }
}
