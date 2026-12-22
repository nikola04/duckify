//! Biblioteka: plejliste, albumi, omiljene pesme. Liste se pune po stranicama.

use crate::bus::EventBus;
use crate::store::{Action, CachedList, ListSource, SessionStatus};
use duckify_domain::ports::{
    AlbumReader, ConnectDevices, KeyValueStore, PlaylistReader, PlaylistWriter, SavedTracks,
};
use duckify_domain::{AlbumId, CatalogError, Page, PageReq, Playlist, PlaylistId, Track, TrackId};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const PAGE: u32 = 50;
/// A playlist list load this recent is reused instead of loading again.
const PLAYLISTS_DEDUPE: std::time::Duration = std::time::Duration::from_secs(30);
/// Zaštita od beskonačnih lista.
const MAX_PAGES: usize = 400;
/// Koliko dugo keširana lista važi na disku (posle toga se ne prikazuje).
const LIST_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

/// Ključ liste u kešu (memorija i disk).
fn cache_key(source: &ListSource) -> String {
    match source {
        ListSource::Saved => "list:saved".into(),
        ListSource::Playlist(id) => format!("list:playlist:{id}"),
        ListSource::Album(id) => format!("list:album:{id}"),
    }
}

/// Keš celih lista: u memoriji, i (ako je dat) na disku da preživi restart.
#[derive(Clone, Default)]
pub struct ListCache {
    memory: Arc<Mutex<HashMap<String, CachedList>>>,
    disk: Option<Arc<dyn KeyValueStore>>,
}

impl ListCache {
    pub fn new(disk: Option<Arc<dyn KeyValueStore>>) -> Self {
        Self {
            memory: Arc::default(),
            disk,
        }
    }

    pub fn get(&self, source: &ListSource) -> Option<CachedList> {
        let key = cache_key(source);
        if let Some(l) = self.memory.lock().ok()?.get(&key) {
            return Some(l.clone());
        }
        let bytes = self.disk.as_ref()?.get(&key).ok()??;
        let list: CachedList = serde_json::from_slice(&bytes)
            .map_err(|e| tracing::debug!(error = %e, "list cache unreadable"))
            .ok()?;
        if let Ok(mut m) = self.memory.lock() {
            m.insert(key, list.clone());
        }
        Some(list)
    }

    /// Označava listu zastarelom (posle izmene), pa se sledeći put preuzima ponovo.
    pub fn mark_stale(&self, source: &ListSource) {
        if let Some(mut l) = self.get(source) {
            l.fetched_at_ms = 0;
            l.version = None;
            self.put(source, l);
        }
    }

    /// The cached list was confirmed current: restart its freshness window.
    pub fn touch(&self, source: &ListSource) {
        if let Some(mut l) = self.get(source) {
            l.fetched_at_ms = now_ms();
            self.put(source, l);
        }
    }

    /// Forgets every cached list (memory and disk).
    pub fn clear(&self) {
        let keys: Vec<String> = self
            .memory
            .lock()
            .map(|mut m| m.drain().map(|(k, _)| k).collect())
            .unwrap_or_default();
        if let Some(disk) = &self.disk {
            for k in keys.iter().map(String::as_str).chain(["list:saved"]) {
                let _ = disk.delete(k);
            }
        }
    }

    pub fn put(&self, source: &ListSource, list: CachedList) {
        let key = cache_key(source);
        if let Some(disk) = &self.disk {
            match serde_json::to_vec(&list) {
                Ok(bytes) => {
                    if let Err(e) = disk.put(&key, &bytes, Some(LIST_CACHE_TTL)) {
                        tracing::warn!(error = %e, "list cache not saved");
                    }
                }
                Err(e) => tracing::warn!(error = %e, "list cache not serialized"),
            }
        }
        if let Ok(mut m) = self.memory.lock() {
            m.insert(key, list);
        }
    }
}

/// How to tell whether a cached list changed on the server.
enum Probe {
    /// Version known without a request (playlist `snapshot_id` from the playlist list).
    Known(Option<String>),
    /// One small request returns the current version (liked songs: first page of one).
    Remote(Pin<Box<dyn Future<Output = Option<String>> + Send>>),
}

/// Version of the liked-songs list: total count plus the most recently added track.
/// Any like or unlike changes at least one of them.
fn saved_version(total: u32, newest: Option<&Track>) -> String {
    format!("{total}:{}", newest.map_or("", |t| t.id.as_str()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryRequest {
    LoadPlaylists,
    OpenPlaylist(PlaylistId),
    OpenAlbum(AlbumId),
    OpenSaved,
    /// Next page of the open list (the user scrolled near its end).
    LoadMore(ListSource),
    Save(Vec<TrackId>),
    Unsave(Vec<TrackId>),
    ClearCache,
    LoadDevices,
    /// Continue `track` at `position` on a Connect device (`None` = move the
    /// account's current playback there).
    PlayOn {
        device: String,
        track: Option<TrackId>,
        position: std::time::Duration,
    },
    AddToPlaylist {
        playlist: PlaylistId,
        tracks: Vec<TrackId>,
    },
    /// New empty private playlist; `tracks` are added to it right away.
    CreatePlaylist {
        name: String,
        tracks: Vec<TrackId>,
    },
    RemoveFromPlaylist {
        playlist: PlaylistId,
        tracks: Vec<TrackId>,
    },
    /// Takes the playlist out of the library (unfollow).
    DeletePlaylist(PlaylistId),
}

pub struct LibraryService<C> {
    inbox: mpsc::UnboundedReceiver<LibraryRequest>,
    catalog: Arc<C>,
    bus: EventBus,
    /// Pretplata se pravi u `new`, da se ne propusti prijava pre starta taska.
    events: tokio::sync::broadcast::Receiver<Action>,
    /// Učitavanje otvorene liste; novo otvaranje prekida staro.
    open_task: Option<JoinHandle<()>>,
    cache: ListCache,
    /// Playlist `snapshot_id`s from the last playlist list load.
    snapshots: HashMap<PlaylistId, String>,
    /// Paging state of the open list, shared with page fetches.
    cursor: Arc<Mutex<Option<Cursor>>>,
    cursor_gen: u64,
    /// When the playlist list last loaded (a repeat request soon after is dropped).
    playlists_at: Option<std::time::Instant>,
    playlist_names: HashMap<PlaylistId, String>,
}

impl<C> LibraryService<C>
where
    C: PlaylistReader + PlaylistWriter + SavedTracks + AlbumReader + ConnectDevices + 'static,
{
    pub fn new(
        inbox: mpsc::UnboundedReceiver<LibraryRequest>,
        catalog: Arc<C>,
        bus: EventBus,
        cache: ListCache,
    ) -> Self {
        let events = bus.subscribe();
        Self {
            inbox,
            catalog,
            bus,
            events,
            open_task: None,
            cache,
            snapshots: HashMap::new(),
            cursor: Arc::default(),
            cursor_gen: 0,
            playlists_at: None,
            playlist_names: HashMap::new(),
        }
    }

    pub async fn run(mut self) {
        loop {
            tokio::select! {
                req = self.inbox.recv() => match req {
                    Some(r) => self.handle(r).await,
                    None => break,
                },
                ev = self.events.recv() => match ev {
                    // Posle prijave odmah učitaj plejliste.
                    Ok(Action::Session(SessionStatus::LoggedIn(_))) => {
                        self.handle(LibraryRequest::LoadPlaylists).await;
                        self.sync_liked();
                    }
                    // The next account must not see this one's lists, and its
                    // playlists load at once, not after the repeat window.
                    Ok(Action::SignedOut) => {
                        if let Some(t) = self.open_task.take() {
                            t.abort();
                        }
                        self.cache.clear();
                        self.snapshots.clear();
                        self.playlist_names.clear();
                        self.playlists_at = None;
                        if let Ok(mut c) = self.cursor.lock() {
                            *c = None;
                        }
                    }
                    // Srce u traci: proveri pesmu koja je upravo krenula.
                    Ok(Action::Player(duckify_player::PlayerEvent::TrackChanged { track, .. })) => {
                        self.check_liked(vec![track]);
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
            }
        }
        if let Some(t) = self.open_task.take() {
            t.abort();
        }
    }

    async fn handle(&mut self, req: LibraryRequest) {
        match req {
            LibraryRequest::LoadPlaylists => {
                // Window start and login both ask at once: one load is enough.
                if self
                    .playlists_at
                    .is_some_and(|t| t.elapsed() < PLAYLISTS_DEDUPE)
                {
                    return;
                }
                self.bus.publish(Action::PlaylistsLoading);
                let c = self.catalog.clone();
                let all = collect_pages(|p| {
                    let c = c.clone();
                    async move { c.my_playlists(p).await }
                })
                .await;
                if let Ok(list) = &all {
                    self.playlists_at = Some(std::time::Instant::now());
                    self.playlist_names = list
                        .iter()
                        .map(|p| (p.id.clone(), p.name.clone()))
                        .collect();
                    self.snapshots = list
                        .iter()
                        .filter_map(|p| Some((p.id.clone(), p.snapshot_id.clone()?)))
                        .collect();
                }
                self.bus.publish(Action::PlaylistsLoaded(all));
            }
            LibraryRequest::OpenPlaylist(id) => {
                let (c, c2) = (self.catalog.clone(), self.catalog.clone());
                let (pid, tid) = (id.clone(), id.clone());
                let title = async move { c2.playlist(&tid).await.ok().map(|p: Playlist| p.name) };
                let probe = Probe::Known(self.snapshots.get(&id).cloned());
                self.open(
                    ListSource::Playlist(id),
                    None,
                    Some(title),
                    probe,
                    move |p| {
                        let c = c.clone();
                        let id = pid.clone();
                        async move { PlaylistReader::tracks(&*c, &id, p).await }
                    },
                );
            }
            LibraryRequest::OpenAlbum(id) => {
                let (c, c2) = (self.catalog.clone(), self.catalog.clone());
                let (aid, tid) = (id.clone(), id.clone());
                let title = async move { c2.album(&tid).await.ok().map(|a| a.name) };
                // An album's track list does not change once released.
                let probe = Probe::Known(Some("album".into()));
                self.open(ListSource::Album(id), None, Some(title), probe, move |p| {
                    let c = c.clone();
                    let id = aid.clone();
                    async move { c.album_tracks(&id, p).await }
                });
            }
            LibraryRequest::OpenSaved => {
                let c = self.catalog.clone();
                let probe = Probe::Remote(Box::pin(probe_saved(self.catalog.clone())));
                self.open(
                    ListSource::Saved,
                    None,
                    None::<std::future::Ready<Option<String>>>,
                    probe,
                    move |p| {
                        let c = c.clone();
                        async move { c.saved(p).await }
                    },
                );
            }
            LibraryRequest::LoadMore(source) => self.load_more(source),
            LibraryRequest::ClearCache => self.cache.clear(),
            LibraryRequest::LoadDevices => {
                self.bus.publish(Action::ConnectLoading);
                let (c, bus) = (self.catalog.clone(), self.bus.clone());
                tokio::spawn(async move {
                    bus.publish(Action::ConnectLoaded(c.devices().await));
                });
            }
            LibraryRequest::PlayOn {
                device,
                track,
                position,
            } => {
                let (c, bus) = (self.catalog.clone(), self.bus.clone());
                tokio::spawn(async move {
                    let r = c.play_on(&device, track.as_ref(), position).await;
                    if let Err(e) = r {
                        bus.publish(Action::Notice(duckify_i18n::tf(
                            "notice.failed",
                            &[
                                ("action", &duckify_i18n::t("notice.action_play_on_device")),
                                ("error", &e),
                            ],
                        )));
                    }
                    // Refresh which device is active.
                    bus.publish(Action::ConnectLoaded(c.devices().await));
                });
            }
            LibraryRequest::Save(ids) => self.set_liked(ids, true).await,
            LibraryRequest::Unsave(ids) => self.set_liked(ids, false).await,
            LibraryRequest::AddToPlaylist { playlist, tracks } => {
                let r = self.catalog.add(&playlist, &tracks).await;
                if r.is_ok() {
                    self.cache
                        .mark_stale(&ListSource::Playlist(playlist.clone()));
                    self.playlists_at = None;
                    let name = self.playlist_name(&playlist);
                    self.bus.publish(Action::Toast(duckify_i18n::tf(
                        "notice.added_to_playlist",
                        &[("name", &name)],
                    )));
                }
                self.report(r, "notice.action_add_to_playlist")
            }
            LibraryRequest::CreatePlaylist { name, tracks } => {
                match self.catalog.create(&name).await {
                    Ok(p) => {
                        let id = p.id.clone();
                        self.bus.publish(Action::PlaylistCreated(p));
                        if !tracks.is_empty() {
                            let r = self.catalog.add(&id, &tracks).await;
                            self.report(r, "notice.action_add_to_playlist");
                        }
                        self.bus.publish(Action::Toast(duckify_i18n::tf(
                            "notice.playlist_created",
                            &[("name", &name)],
                        )));
                        self.playlists_at = None;
                    }
                    Err(e) => self.report(Err(e), "notice.action_create_playlist"),
                }
            }
            LibraryRequest::RemoveFromPlaylist { playlist, tracks } => {
                let r = self.catalog.remove(&playlist, &tracks).await;
                if r.is_ok() {
                    let source = ListSource::Playlist(playlist);
                    self.cache.mark_stale(&source);
                    self.playlists_at = None;
                    if let Ok(mut c) = self.cursor.lock() {
                        if let Some(cur) = c.as_mut().filter(|c| c.source == source) {
                            cur.tracks.retain(|t| !tracks.contains(&t.id));
                        }
                    }
                    self.bus.publish(Action::TracksRemoved { source, tracks });
                }
                self.report(r, "notice.action_remove_from_playlist")
            }
            LibraryRequest::DeletePlaylist(playlist) => {
                let r = self.catalog.unfollow(&playlist).await;
                if r.is_ok() {
                    self.cache
                        .mark_stale(&ListSource::Playlist(playlist.clone()));
                    self.playlists_at = None;
                    self.snapshots.remove(&playlist);
                    let name = self.playlist_name(&playlist);
                    self.playlist_names.remove(&playlist);
                    self.bus.publish(Action::PlaylistDeleted(playlist));
                    self.bus.publish(Action::Toast(duckify_i18n::tf(
                        "notice.playlist_deleted",
                        &[("name", &name)],
                    )));
                }
                self.report(r, "notice.action_delete_playlist")
            }
        }
    }

    /// Omiljene: prikaz se menja odmah, a ako server odbije, vraća se nazad.
    async fn set_liked(&self, ids: Vec<TrackId>, liked: bool) {
        let state = |v: bool| ids.iter().map(|id| (id.clone(), v)).collect::<Vec<_>>();
        self.bus.publish(Action::LikedState(state(liked)));
        let r = if liked {
            self.catalog.save(&ids).await
        } else {
            self.catalog.unsave(&ids).await
        };
        self.cache.mark_stale(&ListSource::Saved);
        if r.is_ok() {
            let key = if liked {
                "notice.liked"
            } else {
                "notice.unliked"
            };
            self.bus.publish(Action::Toast(duckify_i18n::t(key)));
        }
        if let Err(e) = r {
            self.bus.publish(Action::LikedState(state(!liked)));
            let what = if liked {
                "notice.action_save"
            } else {
                "notice.action_remove"
            };
            self.bus.publish(Action::Notice(duckify_i18n::tf(
                "notice.failed",
                &[("action", &duckify_i18n::t(what)), ("error", &e)],
            )));
        }
    }

    /// Skup omiljenih: iz keša liste omiljenih, pa jedan mali zahtev (limit=1)
    /// da se vidi da li se nešto promenilo. Cela lista se nikad ne preuzima ovde.
    fn sync_liked(&self) {
        if let Some(c) = self.cache.get(&ListSource::Saved) {
            self.bus.publish(Action::LikedAll(
                c.tracks.iter().map(|t| t.id.clone()).collect(),
            ));
            if is_fresh(&c) {
                return;
            }
        }
        let cached_version = self.cache.get(&ListSource::Saved).and_then(|c| c.version);
        let (catalog, bus, cache) = (self.catalog.clone(), self.bus.clone(), self.cache.clone());
        tokio::spawn(async move {
            // One tiny request first: if nothing changed, the cached set stays.
            let version = probe_saved(catalog.clone()).await;
            if version.is_some() && version == cached_version {
                cache.touch(&ListSource::Saved);
                return;
            }
            // Changed: only the newest page (likes since last time). Older liked
            // tracks elsewhere are checked when their list is shown.
            match catalog.saved(PageReq::first(PAGE)).await {
                Ok(page) => bus.publish(Action::LikedState(
                    page.items.iter().map(|t| (t.id.clone(), true)).collect(),
                )),
                Err(e) => tracing::warn!(error = %e, "failed to load liked tracks"),
            }
            let _ = cache;
        });
    }

    /// Pita server koje od ovih pesama su omiljene (u pozadini, po 50).
    fn check_liked(&self, ids: Vec<TrackId>) {
        check_liked(self.catalog.clone(), self.bus.clone(), ids);
    }

    fn playlist_name(&self, id: &PlaylistId) -> String {
        self.playlist_names
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    fn report(&self, r: Result<(), CatalogError>, what: &str) {
        if let Err(e) = r {
            self.bus.publish(Action::Notice(duckify_i18n::tf(
                "notice.failed",
                &[("action", &duckify_i18n::t(what)), ("error", &e)],
            )));
        }
    }

    /// Otvara listu: keširana verzija (ako postoji) odmah, a sveža samo prva
    /// stranica. Ostale stranice stižu tek kad korisnik skroluje (`LoadMore`), da
    /// otvaranje velike liste ne bi bilo nalet zahteva (Spotify tada vraća 429).
    fn open<F, Fut, T>(
        &mut self,
        source: ListSource,
        title: Option<String>,
        fetch_title: Option<T>,
        probe: Probe,
        fetch: F,
    ) where
        F: Fn(PageReq) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Page<Track>, CatalogError>> + Send + 'static,
        T: Future<Output = Option<String>> + Send + 'static,
    {
        if let Some(t) = self.open_task.take() {
            t.abort();
        }
        let fetch: PageFetch = Arc::new(move |p| Box::pin(fetch(p)));
        let mut cached = self.cache.get(&source);
        // Sveža keširana lista se ne preuzima ponovo.
        let mut refresh = !cached.as_ref().is_some_and(is_fresh);
        // Older cache with the same server version is still valid: no refetch.
        let mut known_version = None;
        let mut remote = None;
        match probe {
            Probe::Known(v) => {
                if refresh
                    && v.is_some()
                    && cached.as_ref().and_then(|c| c.version.as_ref()) == v.as_ref()
                {
                    refresh = false;
                    self.cache.touch(&source);
                    if let Some(c) = cached.as_mut() {
                        c.fetched_at_ms = now_ms();
                    }
                }
                known_version = v;
            }
            Probe::Remote(f) => remote = Some(f),
        }
        let cached_version = cached.as_ref().and_then(|c| c.version.clone());
        self.cursor_gen += 1;
        let gen = self.cursor_gen;
        let cursor = match (&cached, refresh) {
            (Some(c), false) => Cursor::from_cache(gen, source.clone(), c, fetch.clone()),
            _ => Cursor {
                gen,
                source: source.clone(),
                title: title
                    .clone()
                    .or_else(|| cached.as_ref().and_then(|c| c.title.clone())),
                tracks: Vec::new(),
                total: 0,
                next: Some(PageReq::first(PAGE)),
                loading: true,
                failed_at: None,
                version: known_version.clone(),
                fetch: fetch.clone(),
            },
        };
        if let Ok(mut c) = self.cursor.lock() {
            *c = Some(cursor);
        }
        // Liked state for what is visible at once (one request, not the whole list).
        if source != ListSource::Saved {
            if let Some(c) = &cached {
                self.check_liked(
                    c.tracks
                        .iter()
                        .take(PAGE as usize)
                        .map(|t| t.id.clone())
                        .collect(),
                );
            }
        }
        let fallback = cached.clone();
        self.bus.publish(Action::ListOpened {
            source: source.clone(),
            title: title.clone(),
            cached,
            refresh,
        });
        if !refresh {
            return;
        }
        let ctx = self.page_ctx();
        self.open_task = Some(tokio::spawn(async move {
            if let Some(f) = remote {
                let version = f.await;
                if let Ok(mut c) = ctx.cursor.lock() {
                    if let Some(cur) = c.as_mut().filter(|c| c.gen == gen) {
                        cur.version = version.clone();
                    }
                }
                if let Some(cached) = fallback
                    .as_ref()
                    .filter(|_| version.is_some() && version == cached_version)
                {
                    ctx.cache.touch(&source);
                    if let Ok(mut c) = ctx.cursor.lock() {
                        if c.as_ref().is_some_and(|c| c.gen == gen) {
                            *c = Some(Cursor::from_cache(
                                gen,
                                source.clone(),
                                cached,
                                fetch.clone(),
                            ));
                        }
                    }
                    ctx.bus.publish(Action::ListUnchanged(source));
                    return;
                }
            }
            if let Some(f) = fetch_title {
                if let Some(t) = f.await {
                    if let Ok(mut c) = ctx.cursor.lock() {
                        if let Some(cur) = c.as_mut().filter(|c| c.gen == gen) {
                            cur.title = Some(t.clone());
                        }
                    }
                    ctx.bus.publish(Action::ListTitle {
                        source: source.clone(),
                        title: t,
                    });
                }
            }
            fetch_page(ctx, gen, PageReq::first(PAGE), fetch).await;
        }));
    }

    /// Sledeća stranica otvorene liste (skrol do kraja). Ako se stranica već
    /// učitava, lista je cela ili je nedavno pala, zahtev se ignoriše.
    fn load_more(&mut self, source: ListSource) {
        let job = {
            let Ok(mut c) = self.cursor.lock() else {
                return;
            };
            let Some(cur) = c.as_mut().filter(|c| c.source == source) else {
                return;
            };
            let backoff = cur
                .failed_at
                .is_some_and(|t| t.elapsed() < LOAD_MORE_BACKOFF);
            match cur.next {
                Some(req) if !cur.loading && !backoff => {
                    cur.loading = true;
                    Some((cur.gen, req, cur.fetch.clone()))
                }
                _ => None,
            }
        };
        if let Some((gen, req, fetch)) = job {
            tokio::spawn(fetch_page(self.page_ctx(), gen, req, fetch));
        }
    }

    fn page_ctx(&self) -> PageCtx {
        PageCtx {
            bus: self.bus.clone(),
            cache: self.cache.clone(),
            cursor: self.cursor.clone(),
            catalog_liked: {
                let c = self.catalog.clone();
                let bus = self.bus.clone();
                Arc::new(move |ids| check_liked(c.clone(), bus.clone(), ids))
            },
        }
    }
}

type PageFuture = Pin<Box<dyn Future<Output = Result<Page<Track>, CatalogError>> + Send>>;
type PageFetch = Arc<dyn Fn(PageReq) -> PageFuture + Send + Sync>;

/// Back off after a failed page so scrolling does not retry every frame.
const LOAD_MORE_BACKOFF: std::time::Duration = std::time::Duration::from_secs(10);

/// Where the open list stands: what is loaded and which page comes next.
struct Cursor {
    /// Changes with every open; a page for an older open is dropped.
    gen: u64,
    source: ListSource,
    title: Option<String>,
    tracks: Vec<Track>,
    total: u32,
    next: Option<PageReq>,
    loading: bool,
    failed_at: Option<std::time::Instant>,
    version: Option<String>,
    fetch: PageFetch,
}

impl Cursor {
    fn from_cache(gen: u64, source: ListSource, c: &CachedList, fetch: PageFetch) -> Self {
        let len = c.tracks.len() as u32;
        Self {
            gen,
            source,
            title: c.title.clone(),
            tracks: c.tracks.clone(),
            total: c.total,
            next: (len < c.total).then(|| PageReq::new(len, PAGE)),
            loading: false,
            failed_at: None,
            version: c.version.clone(),
            fetch,
        }
    }
}

/// What a page fetch needs from the service.
#[derive(Clone)]
struct PageCtx {
    bus: EventBus,
    cache: ListCache,
    cursor: Arc<Mutex<Option<Cursor>>>,
    catalog_liked: Arc<dyn Fn(Vec<TrackId>) + Send + Sync>,
}

/// Loads one page of the open list, updates the cursor and the (partial) cache.
async fn fetch_page(ctx: PageCtx, gen: u64, req: PageReq, fetch: PageFetch) {
    let page = fetch(req).await;
    let saved = {
        let Ok(mut c) = ctx.cursor.lock() else {
            return;
        };
        let Some(cur) = c.as_mut().filter(|c| c.gen == gen) else {
            return;
        };
        cur.loading = false;
        match &page {
            Ok(p) => {
                if req.offset == 0 {
                    cur.tracks.clear();
                }
                cur.tracks.extend(p.items.iter().cloned());
                cur.total = p.total;
                cur.next = p.next();
                cur.failed_at = None;
                ctx.cache.put(
                    &cur.source,
                    CachedList {
                        title: cur.title.clone(),
                        tracks: cur.tracks.clone(),
                        total: p.total,
                        fetched_at_ms: now_ms(),
                        version: cur.version.clone(),
                    },
                );
            }
            Err(e) => {
                tracing::warn!(error = %e, offset = req.offset, "list page failed");
                cur.failed_at = Some(std::time::Instant::now());
            }
        }
        (cur.source.clone(), cur.source == ListSource::Saved)
    };
    let (source, is_saved) = saved;
    if let (Ok(p), false) = (&page, is_saved) {
        (ctx.catalog_liked)(p.items.iter().map(|t| t.id.clone()).collect());
    }
    // Only the newest open gets here: an older one returned above.
    ctx.bus.publish(Action::ListPage { source, page });
}

/// Koliko dugo se keširana lista smatra svežom (bez ponovnog preuzimanja).
const LIST_FRESH: std::time::Duration = std::time::Duration::from_secs(15 * 60);

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn is_fresh(c: &CachedList) -> bool {
    c.fetched_at_ms > 0 && now_ms().saturating_sub(c.fetched_at_ms) < LIST_FRESH.as_millis() as u64
}

/// Current version of liked songs from one single-item page.
async fn probe_saved<C: SavedTracks>(catalog: Arc<C>) -> Option<String> {
    let page = catalog.saved(PageReq::first(1)).await.ok()?;
    Some(saved_version(page.total, page.items.first()))
}

/// Proverava na serveru da li su pesme omiljene i javlja rezultat.
fn check_liked<C: SavedTracks + 'static>(catalog: Arc<C>, bus: EventBus, ids: Vec<TrackId>) {
    if ids.is_empty() {
        return;
    }
    tokio::spawn(async move {
        for chunk in ids.chunks(50) {
            match catalog.contains(chunk).await {
                Ok(flags) => bus.publish(Action::LikedState(
                    chunk.iter().cloned().zip(flags).collect(),
                )),
                Err(e) => {
                    tracing::debug!(error = %e, "liked check failed");
                    break;
                }
            }
        }
    });
}

/// Učitava sve stranice i spaja ih.
async fn collect_pages<T, F, Fut>(fetch: F) -> Result<Vec<T>, CatalogError>
where
    F: Fn(PageReq) -> Fut,
    Fut: Future<Output = Result<Page<T>, CatalogError>>,
{
    let mut all = Vec::new();
    let mut req = PageReq::first(PAGE);
    for _ in 0..MAX_PAGES {
        let page = fetch(req).await?;
        let next = page.next();
        all.extend(page.items);
        match next {
            Some(n) => req = n,
            None => break,
        }
    }
    Ok(all)
}
