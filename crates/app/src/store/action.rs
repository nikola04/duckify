//! Akcije: jedini način da se promeni `AppState`.

use super::state::{ListSource, SessionStatus};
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
    },
    ListPage {
        source: ListSource,
        page: Result<Page<Track>, CatalogError>,
    },
    /// Novi metapodaci pesama (za keš u stanju).
    TracksKnown(Vec<Track>),
    Notice(String),
    DismissNotice(u64),
}
