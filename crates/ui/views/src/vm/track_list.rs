//! Otvorena lista pesama (plejlista, album, omiljene).

use super::Route;
use duckify_app::{AppState, ListSource, PlayContext, TrackList};
use duckify_components::{format_duration, format_total, TrackRowData};
use duckify_domain::{Track, TrackId};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct TrackListVm {
    /// "Plejlista", "Album", "Omiljene pesme".
    pub kind: &'static str,
    pub title: String,
    pub subtitle: String,
    pub cover_seed: String,
    pub cover_url: Option<String>,
    pub rows: Vec<TrackRowData>,
    pub tracks: Vec<Track>,
    pub context: PlayContext,
    pub loading: bool,
    pub error: Option<String>,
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
                "Omiljene pesme",
                PlayContext::SavedTracks,
                "Omiljene pesme".to_string(),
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
                    "Plejlista",
                    PlayContext::Playlist(id.clone()),
                    name,
                    id.to_string(),
                )
            }
            Route::Album(id) => (
                "Album",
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
                cover_seed: seed,
                cover_url: None,
                rows: Vec::new(),
                tracks: Vec::new(),
                context,
                loading: true,
                error: None,
            });
        };
        let total: Duration = list.tracks.iter().map(|t| t.duration).sum();
        let count = list.total.max(list.tracks.len() as u32);
        let subtitle = format!("{} · {}", pesme(count), format_total(total));
        Some(Self {
            kind,
            title: list
                .title
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or(fallback_title),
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
        })
    }
}

/// "1 pesma", "3 pesme", "10 pesama" (srpska množina).
pub(crate) fn pesme(n: u32) -> String {
    let word = match (n % 10, n % 100) {
        (1, r) if r != 11 => "pesma",
        (2..=4, r) if !(12..=14).contains(&r) => "pesme",
        _ => "pesama",
    };
    format!("{n} {word}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_app::TrackList;
    use duckify_domain::testing::fake_track;
    use duckify_domain::PlaylistId;

    fn state_with_list() -> AppState {
        let mut s = AppState::default();
        s.library.open = Some(TrackList {
            source: ListSource::Playlist(PlaylistId::new("p1")),
            title: Some("Noćna vožnja".into()),
            tracks: vec![
                fake_track("t1", "Prva", "A", "al1"),
                fake_track("t2", "Druga", "B", "al1"),
            ],
            total: 2,
            complete: true,
            error: None,
            refreshing: false,
            pending: Vec::new(),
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
        assert_eq!(vm.subtitle, "2 pesme · 6 min");
        assert_eq!(vm.rows.len(), 2);
        assert!(vm.rows[0].liked && !vm.rows[0].active);
        assert!(vm.rows[1].active);
        assert!(!vm.loading);
    }

    #[test]
    fn other_route_shows_loading() {
        let s = state_with_list();
        let vm = TrackListVm::from_state(&s, &Route::Saved, &HashSet::new()).unwrap();
        assert!(vm.loading && vm.rows.is_empty());
        assert!(TrackListVm::from_state(&s, &Route::Home, &HashSet::new()).is_none());
    }

    #[test]
    fn serbian_plural() {
        assert_eq!(pesme(1), "1 pesma");
        assert_eq!(pesme(3), "3 pesme");
        assert_eq!(pesme(11), "11 pesama");
        assert_eq!(pesme(21), "21 pesma");
        assert_eq!(pesme(12), "12 pesama");
        assert_eq!(pesme(10), "10 pesama");
    }
}
