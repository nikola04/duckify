//! Otvorena lista pesama (plejlista, album, omiljene).

use super::Route;
use duckify_app::{AppState, ListSource, PlayContext, TrackList};
use duckify_components::{format_duration, format_total, TrackRowData};
use duckify_domain::{ArtistRef, Track, TrackId};
use duckify_i18n::t;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct TrackListVm {
    /// „Playlist“, „Album“, „Liked Songs“ (prevedeno).
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    /// Whose album it is (empty for other lists).
    pub artists: Vec<ArtistRef>,
    pub cover_seed: String,
    pub cover_url: Option<String>,
    pub rows: Vec<TrackRowData>,
    pub tracks: Arc<Vec<Track>>,
    pub context: PlayContext,
    pub loading: bool,
    pub error: Option<String>,
    /// More pages on the server: the next one loads when the user scrolls near the end.
    pub more: Option<ListSource>,
}

/// Red za prikaz iz pesme.
pub fn track_row(
    number: usize,
    t: &Track,
    current: Option<&TrackId>,
    liked: &HashSet<TrackId>,
) -> TrackRowData {
    TrackRowData {
        number,
        cover_seed: t
            .album
            .as_ref()
            .map_or_else(|| t.id.to_string(), |a| a.id.to_string())
            .into(),
        cover_url: super::track_cover(t, super::COVER_SMALL).map(Into::into),
        title: t.name.clone().into(),
        artist: t.artist_names().into(),
        album: t
            .album
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default()
            .into(),
        duration: format_duration(t.duration).into(),
        active: current == Some(&t.id),
        liked: liked.contains(&t.id),
        playable: t.playable,
    }
}

fn matches(route: &Route, src: &ListSource) -> bool {
    match (route, src) {
        (Route::Saved, ListSource::Saved) => true,
        (Route::Playlist(a), ListSource::Playlist(b)) => a == b,
        (Route::Album(a), ListSource::Album(b)) => a == b,
        _ => false,
    }
}

impl TrackListVm {
    /// `None` ako ruta nije lista pesama.
    pub fn from_state(s: &AppState, route: &Route, liked: &HashSet<TrackId>) -> Option<Self> {
        let (kind, context, fallback_title, seed) = match route {
            Route::Saved => (
                t("list.kind_saved"),
                PlayContext::SavedTracks,
                t("list.saved_title"),
                "saved".to_string(),
            ),
            Route::Playlist(id) => {
                let name = s
                    .library
                    .playlists
                    .loaded()
                    .and_then(|ps| ps.iter().find(|p| &p.id == id))
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                (
                    t("list.kind_playlist"),
                    PlayContext::Playlist(id.clone()),
                    name,
                    id.to_string(),
                )
            }
            Route::Album(id) => (
                t("list.kind_album"),
                PlayContext::Album(id.clone()),
                String::new(),
                id.to_string(),
            ),
            _ => return None,
        };
        let open: Option<&TrackList> = s
            .library
            .open
            .as_ref()
            .filter(|l| matches(route, &l.source));
        let current = s.playback.track.as_ref();
        let Some(list) = open else {
            return Some(Self {
                kind,
                title: fallback_title,
                subtitle: String::new(),
                artists: Vec::new(),
                cover_seed: seed,
                cover_url: None,
                rows: Vec::new(),
                tracks: Arc::default(),
                context,
                loading: true,
                error: None,
                more: None,
            });
        };
        let total: Duration = list.tracks.iter().map(|t| t.duration).sum();
        let count = list.total.max(list.tracks.len() as u32);
        let mut subtitle = format!("{} · {}", pesme(count), format_total(total));
        let album = list.album.as_ref();
        if let Some(year) = album.and_then(|a| a.year()) {
            subtitle = format!("{year} · {subtitle}");
        }
        Some(Self {
            kind: album.map_or(kind, |a| super::artist::album_kind(a.kind)),
            artists: album.map(|a| a.artists.clone()).unwrap_or_default(),
            // Omiljene uvek nose prevedeni naslov (keš može da čuva stari).
            title: if *route == Route::Saved {
                fallback_title
            } else {
                list.title
                    .clone()
                    .filter(|t| !t.is_empty())
                    .unwrap_or(fallback_title)
            },
            subtitle,
            cover_url: match route {
                Route::Playlist(id) => s
                    .library
                    .playlists
                    .loaded()
                    .and_then(|ps| ps.iter().find(|p| &p.id == id))
                    .and_then(|p| super::image_url(&p.images, super::COVER_LARGE)),
                Route::Album(_) => list
                    .tracks
                    .first()
                    .and_then(|t| super::track_cover(t, super::COVER_LARGE)),
                _ => None,
            },
            cover_seed: seed,
            rows: list
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| track_row(i + 1, t, current, liked))
                .collect(),
            tracks: list.tracks.clone(),
            context,
            loading: !list.complete && list.tracks.is_empty(),
            error: list.error.clone(),
            more: (!list.complete && !list.tracks.is_empty() && list.error.is_none())
                .then(|| list.source.clone()),
        })
    }
}

/// „3 songs“ / „3 pesme“ (množina po jeziku).
pub(crate) fn pesme(n: u32) -> String {
    duckify_i18n::tn("list.tracks", u64::from(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_app::TrackList;
    use duckify_domain::testing::fake_track;
    use duckify_domain::{Album, AlbumKind, PlaylistId};

    fn state_with_list() -> AppState {
        let mut s = AppState::default();
        s.library.open = Some(TrackList {
            source: ListSource::Playlist(PlaylistId::new("p1")),
            title: Some("Noćna vožnja".into()),
            album: None,
            tracks: Arc::new(vec![
                fake_track("t1", "Prva", "A", "al1"),
                fake_track("t2", "Druga", "B", "al1"),
            ]),
            total: 2,
            complete: true,
            error: None,
            refreshing: false,
        });
        s.playback.track = Some(TrackId::new("t2"));
        s
    }

    #[test]
    fn list_for_matching_route() {
        let s = state_with_list();
        let liked: HashSet<_> = [TrackId::new("t1")].into();
        let vm =
            TrackListVm::from_state(&s, &Route::Playlist(PlaylistId::new("p1")), &liked).unwrap();
        assert_eq!(vm.title, "Noćna vožnja");
        assert_eq!(vm.subtitle, format!("{} · 6 min", pesme(2)));
        assert_eq!(vm.rows.len(), 2);
        assert!(vm.rows[0].liked && !vm.rows[0].active);
        assert!(vm.rows[1].active);
        assert!(!vm.loading);
    }

    #[test]
    fn album_shows_its_kind_year_and_artists() {
        let mut s = state_with_list();
        let open = s.library.open.as_mut().unwrap();
        open.source = ListSource::Album("al1".into());
        open.album = Some(Album {
            id: "al1".into(),
            name: "Noćna vožnja".into(),
            kind: AlbumKind::Single,
            artists: open.tracks[0].artists.clone(),
            images: vec![],
            release_date: Some("2021-03".into()),
            total_tracks: 2,
        });
        let vm = TrackListVm::from_state(&s, &Route::Album("al1".into()), &HashSet::new()).unwrap();
        assert_eq!(vm.kind, t("list.kind_single"));
        assert_eq!(vm.subtitle, format!("2021 · {} · 6 min", pesme(2)));
        assert_eq!(vm.artists[0].name, "A");
    }

    #[test]
    fn other_route_shows_loading() {
        let s = state_with_list();
        let vm = TrackListVm::from_state(&s, &Route::Saved, &HashSet::new()).unwrap();
        assert!(vm.loading && vm.rows.is_empty());
        assert!(TrackListVm::from_state(&s, &Route::Home, &HashSet::new()).is_none());
    }
}
