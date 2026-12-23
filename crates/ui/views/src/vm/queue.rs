//! Desni panel: šta svira, šta sledi i šta je već pušteno.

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
    /// Suggested by smart shuffle.
    pub mixed_in: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueVm {
    pub current: Option<QueueEntry>,
    /// Ručno dodate.
    pub up_next: Vec<QueueEntry>,
    /// Sledeće iz konteksta.
    pub next_in_context: Vec<QueueEntry>,
    /// Added by Duckify to go on after the context.
    pub suggested: Vec<QueueEntry>,
    /// Already played, the most recent one last.
    pub history: Vec<QueueEntry>,
}

/// Koliko stavki iz konteksta panel prikazuje.
pub const CONTEXT_LIMIT: usize = 20;

fn entry(s: &AppState, id: &TrackId) -> QueueEntry {
    let mixed_in = s.queue.mixed_in.contains(id);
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
            mixed_in,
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
            mixed_in,
        },
    }
}

impl QueueVm {
    pub fn from_state(s: &AppState) -> Self {
        let q = &s.queue;
        // They follow the whole context, so not after a list that is cut short.
        let cut = q.next_in_context.len() > CONTEXT_LIMIT;
        let suggested = if cut { &[][..] } else { &q.suggested };
        Self {
            current: q
                .current
                .as_ref()
                .or(s.playback.track.as_ref())
                .map(|id| entry(s, id)),
            up_next: q
                .up_next
                .iter()
                .map(|id| QueueEntry {
                    mixed_in: false,
                    ..entry(s, id)
                })
                .collect(),
            next_in_context: q
                .next_in_context
                .iter()
                .take(CONTEXT_LIMIT)
                .map(|id| entry(s, id))
                .collect(),
            suggested: suggested.iter().map(|id| entry(s, id)).collect(),
            history: q.history.iter().map(|id| entry(s, id)).collect(),
        }
    }

    pub fn has_next(&self) -> bool {
        !self.up_next.is_empty() || !self.next_in_context.is_empty() || !self.suggested.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.current.is_none() && !self.has_next() && self.history.is_empty()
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
        s.queue.mixed_in = vec![TrackId::new("c1"), TrackId::new("x")];
        let vm = QueueVm::from_state(&s);
        assert_eq!(vm.current.as_ref().unwrap().title, "Prva");
        assert_eq!(vm.up_next[0].title, "x", "nepoznata pesma prikazuje ID");
        assert_eq!(vm.next_in_context.len(), CONTEXT_LIMIT);
        let marked = |list: &[QueueEntry]| list.iter().filter(|e| e.mixed_in).count();
        assert_eq!(marked(&vm.next_in_context), 1);
        assert_eq!(marked(&vm.up_next), 0, "added by hand");
        assert!(!vm.is_empty());

        s.queue.suggested = vec![TrackId::new("s")];
        assert!(QueueVm::from_state(&s).suggested.is_empty());
        s.queue.next_in_context.truncate(CONTEXT_LIMIT);
        assert_eq!(QueueVm::from_state(&s).suggested.len(), 1);
        assert!(QueueVm::from_state(&AppState::default()).is_empty());
    }
}
