//! Akcije: jedini način da se promeni `AppState`.

use super::state::{CachedList, ListSource, SessionStatus};
use duckify_domain::{CatalogError, Page, Playlist, SearchResults, Track};
use duckify_player::PlayerEvent;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Player(PlayerEvent),
    Session(SessionStatus),
    SearchStarted {
        query: String,
    },
    SearchFinished {
        query: String,
        result: Result<SearchResults, CatalogError>,
    },
    PlaylistsLoading,
    PlaylistsLoaded(Result<Vec<Playlist>, CatalogError>),
    ListOpened {
        source: ListSource,
        title: Option<String>,
        /// Poslednja cela verzija liste: prikazuje se odmah, sveža stiže iza nje.
        cached: Option<CachedList>,
    },
    /// Naslov liste stigao posle otvaranja.
    ListTitle {
        source: ListSource,
        title: String,
    },
    ListPage {
        source: ListSource,
        page: Result<Page<Track>, CatalogError>,
    },
    /// Prikazuje poslednju pesmu iz prošle sesije (ne pušta se dok korisnik ne pritisne).
    Restored {
        track: duckify_domain::TrackId,
        position: std::time::Duration,
    },
    /// Novi metapodaci pesama (za keš u stanju).
    TracksKnown(Vec<Track>),
    Notice(String),
    DismissNotice(u64),
}
