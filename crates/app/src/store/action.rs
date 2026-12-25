//! Akcije: jedini način da se promeni `AppState`.

use super::state::{ArtistPage, CachedList, KeptPage, ListSource, SessionStatus};
use duckify_domain::{Album, Artist, CatalogError, Page, Playlist, SearchResults, Track};
use duckify_player::PlayerEvent;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Player(PlayerEvent),
    /// The device that was playing elsewhere is not active any more.
    ElsewhereGone,
    Session(SessionStatus),
    /// The user logged out: everything that belongs to the account goes away.
    SignedOut,
    /// The player has stopped after a logout and holds no track any more.
    PlaybackCleared,
    SearchStarted {
        query: String,
    },
    SearchFinished {
        query: String,
        result: Result<SearchResults, CatalogError>,
    },
    PlaylistsLoading,
    /// The playlist list saved by the last run, shown until the fresh one arrives.
    PlaylistsCached(Vec<Playlist>),
    /// Another account logged in: the lists on screen are not its own.
    LibraryCleared,
    ConnectLoading,
    ConnectLoaded(Result<Vec<duckify_domain::ConnectDevice>, CatalogError>),
    PlaylistsLoaded(Result<Vec<Playlist>, CatalogError>),
    /// Tracks taken out of a list on the server (the open list drops them).
    TracksRemoved {
        source: ListSource,
        tracks: Vec<duckify_domain::TrackId>,
    },
    /// A playlist the user just created (shown at the top of the library).
    PlaylistCreated(Playlist),
    /// A playlist taken out of the library (gone from the sidebar and Home).
    PlaylistDeleted(duckify_domain::PlaylistId),
    ListOpened {
        source: ListSource,
        title: Option<String>,
        /// Poslednja cela verzija liste: prikazuje se odmah.
        cached: Option<CachedList>,
        /// Da li sveža verzija stiže iza keširane (keš je stariji od roka).
        refresh: bool,
    },
    /// The server reports the list has not changed: the cached version stays.
    ListUnchanged(ListSource),
    /// Naslov liste (i podaci o albumu) stigao posle otvaranja.
    ListTitle {
        source: ListSource,
        title: String,
        album: Option<Album>,
    },
    /// The artist page as it stands now (opened, or another part of it arrived).
    ArtistPage(ArtistPage),
    /// The artists the user listens to the most.
    TopArtists(Arc<Vec<Artist>>),
    ListPage {
        source: ListSource,
        /// Starts the list over; the others go after what is there.
        first: bool,
        page: Result<Page<Track>, CatalogError>,
    },
    /// Prikazuje poslednju pesmu iz prošle sesije (ne pušta se dok korisnik ne pritisne).
    Restored {
        track: duckify_domain::TrackId,
        position: std::time::Duration,
        /// The rest of its queue.
        next: Vec<duckify_domain::TrackId>,
    },
    /// Da li su pesme omiljene: posle izmene (odmah, pre odgovora servera),
    /// provere na serveru ili vraćanja izmene koja nije uspela.
    LikedState(Vec<(duckify_domain::TrackId, bool)>),
    /// Ceo skup omiljenih (iz liste omiljenih); zamenjuje dosadašnji.
    LikedAll(Vec<duckify_domain::TrackId>),
    /// Novi metapodaci pesama (za keš u stanju).
    TracksKnown(Vec<Track>),
    Notice(String),
    /// Short confirmation shown as a small toast.
    Toast(String),
    DismissNotice(u64),
    /// No window is open: what the closed screens showed is let go, except this page.
    ScreensClosed(Option<KeptPage>),
}
