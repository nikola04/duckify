//! Artist page: name and picture, best known songs, albums.

use super::{image_url, track_row, Route, COVER_LARGE, COVER_MEDIUM};
use duckify_app::{AppState, Loadable};
use duckify_components::TrackRowData;
use duckify_domain::{Album, AlbumId, AlbumKind, Artist, ArtistId, Track, TrackId};
use std::collections::HashSet;
use std::sync::Arc;

/// An artist as a card on Home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistCard {
    pub id: ArtistId,
    pub name: String,
    pub image_url: Option<String>,
}

impl From<&Artist> for ArtistCard {
    fn from(a: &Artist) -> Self {
        Self {
            id: a.id.clone(),
            name: a.name.clone(),
            image_url: image_url(&a.images, COVER_MEDIUM),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumCard {
    pub id: AlbumId,
    pub name: String,
    /// "2001 · Album".
    pub subtitle: String,
    pub cover_url: Option<String>,
}

impl From<&Album> for AlbumCard {
    fn from(a: &Album) -> Self {
        let kind = album_kind(a.kind);
        Self {
            id: a.id.clone(),
            name: a.name.clone(),
            subtitle: match a.year() {
                Some(year) => format!("{year} · {kind}"),
                None => kind,
            },
            cover_url: image_url(&a.images, COVER_MEDIUM),
        }
    }
}

/// "Album", "Single" or "Compilation" (translated).
pub(super) fn album_kind(kind: AlbumKind) -> String {
    duckify_i18n::t(match kind {
        AlbumKind::Album => "list.kind_album",
        AlbumKind::Single => "list.kind_single",
        AlbumKind::Compilation => "list.kind_compilation",
    })
}

/// A part of the page that loads by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartStatus {
    Loading,
    Ready,
    Failed,
}

impl PartStatus {
    fn of<T>(l: &Loadable<T>) -> Self {
        match l {
            Loadable::NotLoaded | Loadable::Loading => Self::Loading,
            Loadable::Loaded(_) => Self::Ready,
            Loadable::Failed(_) => Self::Failed,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArtistVm {
    pub id: ArtistId,
    /// Empty until known.
    pub name: String,
    pub image_url: Option<String>,
    pub songs: PartStatus,
    pub rows: Vec<TrackRowData>,
    pub tracks: Arc<Vec<Track>>,
    pub more_songs: bool,
    pub loading_songs: bool,
    pub albums: PartStatus,
    pub album_cards: Vec<AlbumCard>,
    /// Albums on the server, also those not loaded yet.
    pub total_albums: u32,
    pub more_albums: bool,
    pub loading_albums: bool,
}

impl ArtistVm {
    /// `None` when the route is not an artist.
    pub fn from_state(s: &AppState, route: &Route, liked: &HashSet<TrackId>) -> Option<Self> {
        let Route::Artist(id) = route else {
            return None;
        };
        let page = s.library.artist.as_ref().filter(|p| p.id == *id);
        let current = s.playback.track.as_ref();
        let artist = page.and_then(|p| p.artist.loaded());
        let tracks = page
            .and_then(|p| p.songs.loaded().cloned())
            .unwrap_or_default();
        Some(Self {
            id: id.clone(),
            name: artist.map(|a| a.name.clone()).unwrap_or_default(),
            image_url: artist.and_then(|a| image_url(&a.images, COVER_LARGE)),
            songs: page.map_or(PartStatus::Loading, |p| PartStatus::of(&p.songs)),
            rows: tracks
                .iter()
                .enumerate()
                .map(|(i, t)| track_row(i + 1, t, current, liked))
                .collect(),
            tracks,
            more_songs: page.is_some_and(|p| p.more_songs.is_some()),
            loading_songs: page.is_some_and(|p| p.loading_songs),
            albums: page.map_or(PartStatus::Loading, |p| PartStatus::of(&p.albums)),
            album_cards: page
                .and_then(|p| p.albums.loaded())
                .map(|all| all.iter().map(AlbumCard::from).collect())
                .unwrap_or_default(),
            total_albums: page.map_or(0, |p| p.total_albums),
            more_albums: page.is_some_and(|p| p.more_albums.is_some()),
            loading_albums: page.is_some_and(|p| p.loading_albums),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_app::ArtistPage;
    use duckify_domain::testing::fake_track;

    #[test]
    fn parts_show_as_they_arrive_and_only_for_the_open_artist() {
        let route = Route::Artist("ar1".into());
        let vm = |s: &AppState, r: &Route| ArtistVm::from_state(s, r, &HashSet::new());
        let mut s = AppState::default();
        assert!(vm(&s, &Route::Home).is_none());
        assert_eq!(vm(&s, &route).unwrap().songs, PartStatus::Loading);

        let mut page = ArtistPage::loading("ar1".into());
        page.artist = Loadable::Loaded(Artist {
            id: "ar1".into(),
            name: "Prvi".into(),
            images: vec![],
            genres: vec![],
        });
        page.songs = Loadable::Loaded(Arc::new(vec![fake_track("t1", "Pesma", "ar1", "al1")]));
        page.albums = Loadable::Failed("x".into());
        s.library.artist = Some(page);
        s.playback.track = Some("t1".into());
        let ready = vm(&s, &route).unwrap();
        assert_eq!(ready.name, "Prvi");
        assert_eq!((ready.songs, ready.rows.len()), (PartStatus::Ready, 1));
        assert!(ready.rows[0].active);
        assert_eq!(ready.albums, PartStatus::Failed);

        let other = vm(&s, &Route::Artist("ar2".into())).unwrap();
        assert!(other.name.is_empty() && other.rows.is_empty());
    }

    #[test]
    fn album_card_tells_year_and_kind() {
        let mut album = Album {
            id: "al1".into(),
            name: "Ploča".into(),
            kind: AlbumKind::Single,
            artists: vec![],
            images: vec![],
            release_date: Some("2001-03-12".into()),
            total_tracks: 1,
        };
        let kind = duckify_i18n::t("list.kind_single");
        assert_eq!(AlbumCard::from(&album).subtitle, format!("2001 · {kind}"));
        album.release_date = None;
        assert_eq!(AlbumCard::from(&album).subtitle, kind);
    }
}
