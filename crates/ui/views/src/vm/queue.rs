//! Desni panel: šta svira i šta sledi.

use super::Route;
use duckify_app::AppState;
use duckify_domain::{ArtistRef, TrackId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueEntry {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub artists: Vec<ArtistRef>,
    /// Page of the album.
    pub album: Option<Route>,
    pub cover_seed: String,
    pub cover_url: Option<String>,
    /// Veliki omot (za pesmu koja svira).
    pub cover_url_large: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueVm {
    pub current: Option<QueueEntry>,
    /// Ručno dodate.
    pub up_next: Vec<QueueEntry>,
    /// Sledeće iz konteksta.
    pub next_in_context: Vec<QueueEntry>,
}

/// Koliko stavki iz konteksta panel prikazuje.
pub const CONTEXT_LIMIT: usize = 20;

fn entry(s: &AppState, id: &TrackId) -> QueueEntry {
    match s.tracks.get(id) {
        Some(t) => QueueEntry {
            id: id.clone(),
            title: t.name.clone(),
            artist: t.artist_names(),
            artists: t.artists.clone(),
            album: super::album_route(t),
            cover_seed: t
                .album
                .as_ref()
                .map_or_else(|| id.to_string(), |a| a.id.to_string()),
            cover_url: super::track_cover(t, super::COVER_SMALL),
            cover_url_large: super::track_cover(t, super::COVER_LARGE),
        },
        None => QueueEntry {
            id: id.clone(),
            title: id.to_string(),
            artist: String::new(),
            artists: Vec::new(),
            album: None,
            cover_seed: id.to_string(),
            cover_url: None,
            cover_url_large: None,
        },
    }
}

impl QueueVm {
    pub fn from_state(s: &AppState) -> Self {
        let q = &s.queue;
        Self {
            current: q
                .current
                .as_ref()
                .or(s.playback.track.as_ref())
                .map(|id| entry(s, id)),
            up_next: q.up_next.iter().map(|id| entry(s, id)).collect(),
            next_in_context: q
                .next_in_context
                .iter()
                .take(CONTEXT_LIMIT)
                .map(|id| entry(s, id))
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.current.is_none() && self.up_next.is_empty() && self.next_in_context.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::fake_track;

    #[test]
    fn resolves_metadata_and_limits() {
        let mut s = AppState::default();
        let t = fake_track("t1", "Prva", "A", "al1");
        std::sync::Arc::make_mut(&mut s.tracks).insert(t.id.clone(), t);
        s.queue.current = Some(TrackId::new("t1"));
        s.queue.up_next = vec![TrackId::new("x")];
        s.queue.next_in_context = (0..50).map(|i| TrackId::new(format!("c{i}"))).collect();
        let vm = QueueVm::from_state(&s);
        assert_eq!(vm.current.as_ref().unwrap().title, "Prva");
        assert_eq!(vm.up_next[0].title, "x", "nepoznata pesma prikazuje ID");
        assert_eq!(vm.next_in_context.len(), CONTEXT_LIMIT);
        assert!(!vm.is_empty());
        assert!(QueueVm::from_state(&AppState::default()).is_empty());
    }
}
