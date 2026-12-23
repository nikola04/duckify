//! Ekran pretrage.

use super::track_row;
use duckify_app::AppState;
use duckify_components::TrackRowData;
use duckify_domain::{AlbumId, ArtistRef, PlaylistId, Track, TrackId};
use std::collections::HashSet;
use std::sync::Arc;

/// Album ili plejlista u rezultatima (kartica).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchItem {
    Album {
        id: AlbumId,
        name: String,
        subtitle: String,
        cover_url: Option<String>,
    },
    Playlist {
        id: PlaylistId,
        name: String,
        subtitle: String,
        cover_url: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchVm {
    pub query: String,
    pub loading: bool,
    pub error: Option<String>,
    pub rows: Vec<TrackRowData>,
    pub tracks: Arc<Vec<Track>>,
    pub artists: Vec<ArtistRef>,
    pub items: Vec<SearchItem>,
}

impl SearchVm {
    pub fn from_state(s: &AppState, liked: &HashSet<TrackId>) -> Self {
        let sr = &s.search;
        let current = s.playback.track.as_ref();
        let (tracks, artists, items) = match &sr.results {
            Some(r) => {
                let mut items: Vec<SearchItem> = r
                    .albums
                    .items
                    .iter()
                    .map(|a| SearchItem::Album {
                        id: a.id.clone(),
                        name: a.name.clone(),
                        subtitle: a
                            .artists
                            .iter()
                            .map(|x| x.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                        cover_url: super::image_url(&a.images, super::COVER_SMALL),
                    })
                    .collect();
                items.extend(r.playlists.items.iter().map(|p| SearchItem::Playlist {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    subtitle: p.owner.display_name.clone().unwrap_or_default(),
                    cover_url: super::image_url(&p.images, super::COVER_SMALL),
                }));
                (
                    Arc::new(r.tracks.items.clone()),
                    r.artists
                        .items
                        .iter()
                        .map(|a| ArtistRef {
                            id: a.id.clone(),
                            name: a.name.clone(),
                        })
                        .collect(),
                    items,
                )
            }
            None => (Arc::default(), Vec::new(), Vec::new()),
        };
        Self {
            query: sr.query.clone(),
            loading: sr.loading,
            error: sr.error.clone(),
            rows: tracks
                .iter()
                .enumerate()
                .map(|(i, t)| track_row(i + 1, t, current, liked))
                .collect(),
            tracks,
            artists,
            items,
        }
    }

    /// Poruka kad nema rezultata za prikaz.
    pub fn empty_message(&self) -> Option<String> {
        if self.loading || self.error.is_some() {
            return None;
        }
        if self.query.trim().is_empty() {
            Some(duckify_i18n::t("search.hint"))
        } else if self.rows.is_empty() && self.items.is_empty() && self.artists.is_empty() {
            Some(duckify_i18n::tf(
                "search.no_results",
                &[("query", &self.query.trim())],
            ))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::{fake_playlist, fake_track};
    use duckify_domain::{Page, SearchResults};

    #[test]
    fn empty_and_results() {
        let mut s = AppState::default();
        assert!(SearchVm::from_state(&s, &HashSet::new())
            .empty_message()
            .is_some());
        s.search.query = "pr".into();
        s.search.results = Some(SearchResults {
            tracks: Page {
                items: vec![fake_track("t1", "Prva", "A", "al")],
                offset: 0,
                limit: 10,
                total: 1,
            },
            playlists: Page {
                items: vec![fake_playlist("p1", "Lista")],
                offset: 0,
                limit: 10,
                total: 1,
            },
            ..SearchResults::default()
        });
        let vm = SearchVm::from_state(&s, &HashSet::new());
        assert_eq!(vm.rows.len(), 1);
        assert_eq!(vm.items.len(), 1);
        assert!(vm.empty_message().is_none());
        s.search.results = Some(SearchResults::default());
        let vm = SearchVm::from_state(&s, &HashSet::new());
        assert_eq!(
            vm.empty_message().unwrap(),
            duckify_i18n::tf("search.no_results", &[("query", &"pr")])
        );
    }
}
