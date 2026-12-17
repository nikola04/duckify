//! Biblioteka: plejliste, albumi, omiljene pesme. Liste se pune po stranicama.

use crate::bus::EventBus;
use crate::store::{Action, ListSource, SessionStatus};
use duckify_domain::ports::{AlbumReader, PlaylistReader, PlaylistWriter, SavedTracks};
use duckify_domain::{AlbumId, CatalogError, Page, PageReq, Playlist, PlaylistId, Track, TrackId};
use std::future::Future;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const PAGE: u32 = 50;
/// Zaštita od beskonačnih lista.
const MAX_PAGES: usize = 400;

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
}

impl<C> LibraryService<C>
where
    C: PlaylistReader + PlaylistWriter + SavedTracks + AlbumReader + 'static,
{
    pub fn new(
        inbox: mpsc::UnboundedReceiver<LibraryRequest>,
        catalog: Arc<C>,
        bus: EventBus,
    ) -> Self {
        let events = bus.subscribe();
        Self {
            inbox,
            catalog,
            bus,
            events,
            open_task: None,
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
                let title = self
                    .catalog
                    .playlist(&id)
                    .await
                    .ok()
                    .map(|p: Playlist| p.name);
                let c = self.catalog.clone();
                let pid = id.clone();
                self.open(ListSource::Playlist(id), title, move |p| {
                    let c = c.clone();
                    let id = pid.clone();
                    async move { PlaylistReader::tracks(&*c, &id, p).await }
                });
            }
            LibraryRequest::OpenAlbum(id) => {
                let title = self.catalog.album(&id).await.ok().map(|a| a.name);
                let c = self.catalog.clone();
                let aid = id.clone();
                self.open(ListSource::Album(id), title, move |p| {
                    let c = c.clone();
                    let id = aid.clone();
                    async move { c.album_tracks(&id, p).await }
                });
            }
            LibraryRequest::OpenSaved => {
                let c = self.catalog.clone();
                self.open(ListSource::Saved, Some("Omiljene pesme".into()), move |p| {
                    let c = c.clone();
                    async move { c.saved(p).await }
                });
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

    fn open<F, Fut>(&mut self, source: ListSource, title: Option<String>, fetch: F)
    where
        F: Fn(PageReq) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Page<Track>, CatalogError>> + Send,
    {
        if let Some(t) = self.open_task.take() {
            t.abort();
        }
        self.bus.publish(Action::ListOpened {
            source: source.clone(),
            title,
        });
        let bus = self.bus.clone();
        self.open_task = Some(tokio::spawn(async move {
            let mut req = PageReq::first(PAGE);
            for _ in 0..MAX_PAGES {
                let page = fetch(req).await;
                let next = page.as_ref().ok().and_then(Page::next);
                bus.publish(Action::ListPage {
                    source: source.clone(),
                    page,
                });
                match next {
                    Some(n) => req = n,
                    None => break,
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
