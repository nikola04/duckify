//! `App` i `AppBuilder`: sastavljanje servisa (Dependency Injection preko konstruktora).

use crate::bus::EventBus;
use crate::error::AppError;
use crate::handle::AppHandle;
use crate::services::{
    ArtistService, AutoplayService, ClearHook, LibraryService, ListCache, PlayerService,
    SearchService, SessionService,
};
use crate::store::spawn_store;
use duckify_domain::ports::{
    AlbumReader, ArtistReader, AudioCapture, AudioSink, AuthProvider, CatalogSearch,
    ConnectDevices, KeyValueStore, PlaylistReader, PlaylistWriter, Recommendations, RemotePlayer,
    SavedTracks, TopArtists, TrackReader, TrackSource,
};
use duckify_player::{Player, PlayerConfig};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Svi portovi kataloga zajedno. Svaki servis ipak traži samo ono što mu treba.
pub trait Catalog:
    CatalogSearch
    + TrackReader
    + AlbumReader
    + ArtistReader
    + PlaylistReader
    + PlaylistWriter
    + SavedTracks
    + TopArtists
    + ConnectDevices
    + 'static
{
}

impl<T> Catalog for T where
    T: CatalogSearch
        + TrackReader
        + AlbumReader
        + ArtistReader
        + PlaylistReader
        + PlaylistWriter
        + SavedTracks
        + TopArtists
        + ConnectDevices
        + 'static
{
}

pub struct AppBuilder<S, O, C, A> {
    source: S,
    output: O,
    catalog: Arc<C>,
    auth: Arc<A>,
    player: PlayerConfig,
    search_debounce: Duration,
    store: Option<Arc<dyn KeyValueStore>>,
    remote: Option<Remote>,
    recommendations: Option<Arc<dyn Recommendations>>,
    clear_api_cache: Option<ClearHook>,
}

/// Another program that plays instead of the `TrackSource`.
struct Remote {
    player: Box<dyn RemotePlayer>,
    capture: Option<Box<dyn AudioCapture>>,
    device_name: String,
}

impl<S, O, C, A> AppBuilder<S, O, C, A>
where
    S: TrackSource + 'static,
    O: AudioSink + 'static,
    C: Catalog,
    A: AuthProvider + 'static,
{
    pub fn player_config(mut self, cfg: PlayerConfig) -> Self {
        self.player = cfg;
        self
    }

    pub fn search_debounce(mut self, d: Duration) -> Self {
        self.search_debounce = d;
        self
    }

    /// Trajni keš (disk): liste za trenutni prikaz i sesija plejera.
    pub fn store(mut self, store: Arc<dyn KeyValueStore>) -> Self {
        self.store = Some(store);
        self
    }

    /// Plays through another program; the source is then not used. `device_name` is
    /// its name in Spotify Connect: it is this computer, so it is not listed as
    /// another device.
    pub fn remote_player(
        mut self,
        player: Box<dyn RemotePlayer>,
        capture: Option<Box<dyn AudioCapture>>,
        device_name: impl Into<String>,
    ) -> Self {
        self.remote = Some(Remote {
            player,
            capture,
            device_name: device_name.into(),
        });
        self
    }

    /// Where suggested songs come from; without it nothing is suggested.
    pub fn recommendations(mut self, source: Arc<dyn Recommendations>) -> Self {
        self.recommendations = Some(source);
        self
    }

    /// Clears the Web API cache, which the app can't see: after a logout, and when
    /// memory is freed.
    pub fn clear_api_cache(mut self, f: ClearHook) -> Self {
        self.clear_api_cache = Some(f);
        self
    }

    /// Pokreće plejer i servise. Mora se zvati unutar tokio runtime-a.
    pub fn build(self) -> Result<App, AppError> {
        tokio::runtime::Handle::try_current().map_err(|_| AppError::NoRuntime)?;
        let bus = EventBus::new();
        let (state, store_task) = spawn_store(&bus);

        let own_device = self.remote.as_ref().map(|r| r.device_name.clone());
        let (player, player_events) = match self.remote {
            Some(r) => Player::spawn_remote(r.player, r.capture, self.output, self.player)?,
            None => Player::spawn(self.source, self.output, self.player)?,
        };
        let (player_tx, player_rx) = mpsc::unbounded_channel();
        let (search_tx, search_rx) = mpsc::unbounded_channel();
        let (library_tx, library_rx) = mpsc::unbounded_channel();
        let (artist_tx, artist_rx) = mpsc::unbounded_channel();
        let (session_tx, session_rx) = mpsc::unbounded_channel();

        let player_service = PlayerService::new(
            player_rx,
            player.handle(),
            player_events,
            self.catalog.clone(),
            bus.clone(),
            self.store.clone(),
        )?
        .recommendations(self.recommendations.clone());
        // Before the player's events start to flow.
        let autoplay = AutoplayService::new(
            player_tx.clone(),
            state.clone(),
            bus.clone(),
            self.catalog.clone(),
            self.recommendations.clone(),
            own_device.is_some(),
        );
        let tasks = vec![
            store_task,
            tokio::spawn(autoplay.run()),
            tokio::spawn(player_service.run()),
            tokio::spawn(
                SearchService::new(
                    search_rx,
                    self.catalog.clone(),
                    bus.clone(),
                    self.search_debounce,
                )
                .run(),
            ),
            tokio::spawn(
                LibraryService::new(
                    library_rx,
                    self.catalog.clone(),
                    bus.clone(),
                    ListCache::new(self.store.clone()),
                )
                .own_device(own_device)
                .run(),
            ),
            tokio::spawn(
                ArtistService::new(
                    artist_rx,
                    self.catalog.clone(),
                    bus.clone(),
                    self.store.clone(),
                )
                .run(),
            ),
            tokio::spawn(
                SessionService::new(
                    session_rx,
                    self.auth,
                    bus.clone(),
                    self.clear_api_cache.clone(),
                )
                .run(),
            ),
        ];

        let handle = AppHandle {
            player: player_tx,
            search: search_tx,
            library: library_tx,
            artist: artist_tx,
            session: session_tx,
            state,
            bus,
            suggests: self.recommendations.is_some(),
            clear_api_cache: self.clear_api_cache,
            mute_volume: Arc::default(),
        };
        Ok(App {
            handle,
            player: Some(player),
            tasks,
        })
    }
}

/// Pokrenuta aplikacija. Kad se ispusti, gase se servisi i plejer.
pub struct App {
    handle: AppHandle,
    player: Option<Player>,
    tasks: Vec<JoinHandle<()>>,
}

impl App {
    pub fn builder<S, O, C, A>(
        source: S,
        output: O,
        catalog: Arc<C>,
        auth: Arc<A>,
    ) -> AppBuilder<S, O, C, A> {
        AppBuilder {
            source,
            output,
            catalog,
            auth,
            player: PlayerConfig::default(),
            search_debounce: Duration::from_millis(450),
            store: None,
            remote: None,
            recommendations: None,
            clear_api_cache: None,
        }
    }

    pub fn handle(&self) -> AppHandle {
        self.handle.clone()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        drop(self.player.take());
    }
}
