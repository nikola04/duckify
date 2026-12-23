//! Smart shuffle: asks for songs that go with the list that plays, and says when the
//! queue needs more of them. Putting them in place is the queue's job.

use duckify_domain::ports::{RecommendationRequest, RecommendationSource, Recommendations};
use duckify_domain::{CatalogError, Track, TrackId};
use duckify_player::{PlayContext, QueueSnapshot, ShuffleMode};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::Instant;

/// Suggested songs asked for at once; enough for about 40 songs of the list.
const BATCH: usize = 10;
/// Songs that show what the list is like.
const SEEDS: usize = 10;
/// With fewer songs left there may be no place for a suggested one.
const MIN_UPCOMING: usize = 4;
/// More are asked for when this many songs follow the last suggested one.
const REFILL_AFTER: usize = 20;
/// The queue needs a moment to show what was just mixed in.
const SETTLE: Duration = Duration::from_secs(2);
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

pub(super) type Suggested = Result<Vec<Track>, CatalogError>;

pub(super) struct Suggestions {
    source: Option<Arc<dyn Recommendations>>,
    mode: ShuffleMode,
    /// Offered for this list; not offered again, even if the user removed them.
    offered: HashSet<TrackId>,
    /// What the player itself would go on with (Soloist), used if the source has nothing.
    from_player: Vec<TrackId>,
    /// Not to be suggested, as of the last request.
    excluded: HashSet<TrackId>,
    /// At most one request; replaced when its answer is no longer wanted.
    request: JoinSet<Suggested>,
    not_before: Option<Instant>,
    /// The user already knows that there are no suggestions.
    reported: bool,
}

impl Suggestions {
    pub fn new(source: Option<Arc<dyn Recommendations>>) -> Self {
        Self {
            source,
            mode: ShuffleMode::Off,
            offered: HashSet::new(),
            from_player: Vec::new(),
            excluded: HashSet::new(),
            request: JoinSet::new(),
            not_before: None,
            reported: false,
        }
    }

    pub fn offered(&self, id: &TrackId) -> bool {
        self.offered.contains(id)
    }

    /// Another list plays: what was asked for the previous one does not count.
    pub fn list_changed(&mut self) {
        self.from_player.clear();
        self.start_over();
    }

    fn start_over(&mut self) {
        self.offered.clear();
        self.request = JoinSet::new();
        self.not_before = None;
    }

    pub fn set_mode(&mut self, mode: ShuffleMode) {
        if self.mode != mode {
            self.mode = mode;
            self.reported = false;
            self.start_over();
        }
    }

    /// Asks for more songs if the queue needs them. `list` is the whole list.
    pub fn follow(&mut self, queue: &QueueSnapshot, list: impl Iterator<Item = TrackId>) {
        let Some(source) = &self.source else { return };
        if self.mode != ShuffleMode::Smart
            || !self.request.is_empty()
            || self.not_before.is_some_and(|t| Instant::now() < t)
            || !needs_more(queue)
        {
            return;
        }
        // `suggested` play after the list, so they would be heard twice.
        self.excluded = list
            .chain(self.offered.iter().cloned())
            .chain(queue.suggested.iter().cloned())
            .chain(queue.up_next.iter().cloned())
            .collect();
        let own = |id: &&TrackId| !queue.mixed_in.contains(id);
        let request = RecommendationRequest {
            source: source_of(&queue.context),
            seeds: queue
                .current
                .iter()
                .chain(&queue.next_in_context)
                .filter(own)
                .take(SEEDS)
                .cloned()
                .collect(),
            exclude: self.excluded.clone(),
            limit: BATCH,
        };
        let source = source.clone();
        self.request
            .spawn(async move { source.recommend(request).await });
    }

    /// The answer to the last request; waits forever when there is none.
    pub async fn next(&mut self) -> Suggested {
        match self.request.join_next().await {
            Some(Ok(answer)) => answer,
            Some(Err(e)) => Err(CatalogError::Other(e.to_string())),
            None => std::future::pending().await,
        }
    }

    pub fn player_suggests(&mut self, tracks: Vec<TrackId>) {
        // The source may have failed before the player had anything.
        if self.from_player.is_empty() && self.reported {
            self.not_before = None;
        }
        self.from_player = tracks;
    }

    /// The player's own suggestions, for when the source has none.
    pub fn spare(&self) -> Vec<TrackId> {
        self.from_player
            .iter()
            .filter(|id| !self.excluded.contains(id))
            .take(BATCH)
            .cloned()
            .collect()
    }

    /// Notes what is about to be mixed in. `true` if there is nothing and the user
    /// should hear about it.
    pub fn answered(&mut self, tracks: &[TrackId]) -> bool {
        let wait = if tracks.is_empty() {
            RETRY_AFTER
        } else {
            SETTLE
        };
        self.not_before = Some(Instant::now() + wait);
        self.offered.extend(tracks.iter().cloned());
        tracks.is_empty() && !std::mem::replace(&mut self.reported, true)
    }
}

fn needs_more(queue: &QueueSnapshot) -> bool {
    let upcoming = &queue.next_in_context;
    let after_last = upcoming
        .iter()
        .rev()
        .take_while(|id| !queue.mixed_in.contains(id))
        .count();
    let needed = if after_last == upcoming.len() {
        MIN_UPCOMING
    } else {
        REFILL_AFTER
    };
    after_last >= needed
}

fn source_of(context: &PlayContext) -> RecommendationSource {
    use RecommendationSource as S;
    match context {
        PlayContext::Playlist(id) => S::Playlist(id.clone()),
        PlayContext::Album(id) => S::Album(id.clone()),
        PlayContext::Artist(id) => S::Artist(id.clone()),
        PlayContext::SavedTracks => S::SavedTracks,
        PlayContext::None => S::Tracks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(songs: &str) -> QueueSnapshot {
        let mut q = QueueSnapshot::default();
        for (i, c) in songs.chars().enumerate() {
            let id = TrackId::new(format!("{c}{i}"));
            if c == 's' {
                q.mixed_in.push(id.clone());
            }
            q.next_in_context.push(id);
        }
        q
    }

    #[test]
    fn asks_when_none_are_left_or_the_list_goes_on_long_after() {
        assert!(needs_more(&queue("tttt")));
        assert!(!needs_more(&queue("ttt")));
        assert!(!needs_more(&queue("")));
        assert!(!needs_more(&queue("tttstttttt")));
        assert!(needs_more(&queue(&format!("ts{}", "t".repeat(20)))));
    }
}
