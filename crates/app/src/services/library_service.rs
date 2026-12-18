//! Biblioteka: plejliste, albumi, omiljene pesme. Liste se pune po stranicama.

use crate::bus::EventBus;
use crate::store::{Action, CachedList, ListSource, SessionStatus};
use duckify_domain::ports::{
    AlbumReader, KeyValueStore, PlaylistReader, PlaylistWriter, SavedTracks,
};
use duckify_domain::{AlbumId, CatalogError, Page, PageReq, Playlist, PlaylistId, Track, TrackId};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const PAGE: u32 = 50;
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
            .map_err(|e| tracing::debug!(error = %e, "keš liste nečitljiv"))
            .ok()?;
        if let Ok(mut m) = self.memory.lock() {
            m.insert(key, list.clone());
        }
        Some(list)
    }

    pub fn put(&self, source: &ListSource, list: CachedList) {
        let key = cache_key(source);
        if let Some(disk) = &self.disk {
            match serde_json::to_vec(&list) {
                Ok(bytes) => {
                    if let Err(e) = disk.put(&key, &bytes, Some(LIST_CACHE_TTL)) {
                        tracing::warn!(error = %e, "keš liste nije sačuvan");
                    }
                }
                Err(e) => tracing::warn!(error = %e, "keš liste nije serijalizovan"),
            }
        }
        if let Ok(mut m) = self.memory.lock() {
            m.insert(key, list);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryRequest {
    LoadPlaylists,
    OpenPlaylist(PlaylistId),
    OpenAlbum(AlbumId),
    OpenSaved,
    Save(Vec<TrackId>),
    Unsave(Vec<TrackId>),
    AddToPlaylist {
        playlist: PlaylistId,
        tracks: Vec<TrackId>,
    },
    RemoveFromPlaylist {
        playlist: PlaylistId,
        tracks: Vec<TrackId>,
    },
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
}

impl<C> LibraryService<C>
where
    C: PlaylistReader + PlaylistWriter + SavedTracks + AlbumReader + 'static,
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
                self.bus.publish(Action::PlaylistsLoading);
                let c = self.catalog.clone();
                let all = collect_pages(|p| {
                    let c = c.clone();
                    async move { c.my_playlists(p).await }
                })
                .await;
                self.bus.publish(Action::PlaylistsLoaded(all));
            }
            LibraryRequest::OpenPlaylist(id) => {
                let (c, c2) = (self.catalog.clone(), self.catalog.clone());
                let (pid, tid) = (id.clone(), id.clone());
                let title = async move { c2.playlist(&tid).await.ok().map(|p: Playlist| p.name) };
                self.open(ListSource::Playlist(id), None, Some(title), move |p| {
                    let c = c.clone();
                    let id = pid.clone();
                    async move { PlaylistReader::tracks(&*c, &id, p).await }
                });
            }
            LibraryRequest::OpenAlbum(id) => {
                let (c, c2) = (self.catalog.clone(), self.catalog.clone());
                let (aid, tid) = (id.clone(), id.clone());
                let title = async move { c2.album(&tid).await.ok().map(|a| a.name) };
                self.open(ListSource::Album(id), None, Some(title), move |p| {
                    let c = c.clone();
                    let id = aid.clone();
                    async move { c.album_tracks(&id, p).await }
                });
            }
            LibraryRequest::OpenSaved => {
                let c = self.catalog.clone();
                self.open(
                    ListSource::Saved,
                    Some("Omiljene pesme".into()),
                    None::<std::future::Ready<Option<String>>>,
                    move |p| {
                        let c = c.clone();
                        async move { c.saved(p).await }
                    },
                );
            }
            LibraryRequest::Save(ids) => self.report(self.catalog.save(&ids).await, "Čuvanje"),
            LibraryRequest::Unsave(ids) => {
                self.report(self.catalog.unsave(&ids).await, "Uklanjanje")
            }
            LibraryRequest::AddToPlaylist { playlist, tracks } => self.report(
                self.catalog.add(&playlist, &tracks).await,
                "Dodavanje u plejlistu",
            ),
            LibraryRequest::RemoveFromPlaylist { playlist, tracks } => self.report(
                self.catalog.remove(&playlist, &tracks).await,
                "Uklanjanje iz plejliste",
            ),
        }
    }

    fn report(&self, r: Result<(), CatalogError>, what: &str) {
        if let Err(e) = r {
            self.bus
                .publish(Action::Notice(format!("{what} nije uspelo: {e}")));
        }
    }

    /// Otvara listu: keširana verzija (ako postoji) odmah, pa sveža po stranicama.
    /// Kad stigne cela sveža lista, ona postaje nova keširana verzija.
    fn open<F, Fut, T>(
        &mut self,
        source: ListSource,
        title: Option<String>,
        fetch_title: Option<T>,
        fetch: F,
    ) where
        F: Fn(PageReq) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Page<Track>, CatalogError>> + Send,
        T: Future<Output = Option<String>> + Send + 'static,
    {
        if let Some(t) = self.open_task.take() {
            t.abort();
        }
        let cached = self.cache.get(&source);
        self.bus.publish(Action::ListOpened {
            source: source.clone(),
            title: title.clone(),
            cached,
        });
        let bus = self.bus.clone();
        let cache = self.cache.clone();
        self.open_task = Some(tokio::spawn(async move {
            let mut title = title;
            if let Some(f) = fetch_title {
                if let Some(t) = f.await {
                    bus.publish(Action::ListTitle {
                        source: source.clone(),
                        title: t.clone(),
                    });
                    title = Some(t);
                }
            }
            let mut all = Vec::new();
            let mut req = PageReq::first(PAGE);
            for _ in 0..MAX_PAGES {
                let page = fetch(req).await;
                let next = page.as_ref().ok().and_then(Page::next);
                let ok = page.is_ok();
                if let Ok(p) = &page {
                    all.extend(p.items.iter().cloned());
                }
                let total = page.as_ref().map_or(0, |p| p.total);
                bus.publish(Action::ListPage {
                    source: source.clone(),
                    page,
                });
                match next {
                    Some(n) => req = n,
                    None => {
                        if ok {
                            cache.put(
                                &source,
                                CachedList {
                                    title,
                                    tracks: all,
                                    total,
                                },
                            );
                        }
                        break;
                    }
                }
            }
        }));
    }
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
