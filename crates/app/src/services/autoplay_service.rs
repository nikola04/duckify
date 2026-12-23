//! Autoplay: when the queue runs low, adds similar tracks so the music goes on.
//!
//! Sources, in this order: what the player itself would go on with (Soloist reports
//! it, so it costs no request), the `Recommendations` port, and more from the same
//! artists. Repeating the whole context never runs low, so nothing is added then.

use crate::bus::EventBus;
use crate::store::{Action, AppState};
use duckify_domain::ports::{
    ArtistReader, RecommendationRequest, RecommendationSource, Recommendations,
};
use duckify_domain::{ArtistId, PageReq, Track, TrackId};
use duckify_player::{
    PlayContext, PlayerCommand, PlayerEvent, PlayerState, QueueItem, QueueSnapshot, RepeatMode,
};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;

/// With this many tracks left, or fewer, new ones are added.
const LOW: usize = 5;
const BATCH: usize = 20;
const MAX_SEEDS: usize = 5;
/// Artists asked for more tracks when nothing else has any (two requests each).
const MAX_ARTISTS: usize = 2;
/// A remote player reports its suggestions soon after a track starts.
const WAIT_FOR_PLAYER: Duration = Duration::from_secs(4);
const RETRY: Duration = Duration::from_secs(30);
/// Tracks found this soon after the queue ended still continue the music. Later it
/// would start by itself out of the blue.
const RESUME_WITHIN: Duration = Duration::from_secs(10);

pub struct AutoplayService<C> {
    actions: Receiver<Action>,
    player: mpsc::UnboundedSender<PlayerCommand>,
    state: watch::Receiver<AppState>,
    bus: EventBus,
    catalog: Arc<C>,
    recommendations: Option<Arc<dyn Recommendations>>,
    /// Zero unless the player has suggestions of its own.
    wait_for_player: Duration,
    queue: QueueSnapshot,
    repeat: RepeatMode,
    /// The player's own suggestions for this context, best first.
    from_player: Vec<TrackId>,
    /// Everything that was in the queue since the context started; not added again.
    used: HashSet<TrackId>,
    /// At most one; replaced to give up on the search in progress.
    search: JoinSet<Vec<Track>>,
    search_at: Option<Instant>,
    playing: bool,
    /// Our queue may be playing on another device.
    playing_elsewhere: bool,
    ended_at: Option<Instant>,
}

impl<C: ArtistReader + 'static> AutoplayService<C> {
    pub fn new(
        player: mpsc::UnboundedSender<PlayerCommand>,
        state: watch::Receiver<AppState>,
        bus: EventBus,
        catalog: Arc<C>,
        recommendations: Option<Arc<dyn Recommendations>>,
        player_suggests: bool,
    ) -> Self {
        Self {
            actions: bus.subscribe(),
            player,
            state,
            bus,
            catalog,
            recommendations,
            wait_for_player: if player_suggests {
                WAIT_FOR_PLAYER
            } else {
                Duration::ZERO
            },
            queue: QueueSnapshot::default(),
            repeat: RepeatMode::Off,
            from_player: Vec::new(),
            used: HashSet::new(),
            search: JoinSet::new(),
            search_at: None,
            playing: false,
            playing_elsewhere: false,
            ended_at: None,
        }
    }

    pub async fn run(mut self) {
        loop {
            let search_at = self.search_at;
            tokio::select! {
                action = self.actions.recv() => match action {
                    Ok(Action::Player(event)) => self.on_event(event),
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                },
                Some(found) = self.search.join_next() => {
                    if let Ok(found) = found {
                        self.found(found);
                    }
                }
                () = async {
                    match search_at {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => self.start_search(),
            }
        }
    }

    fn on_event(&mut self, event: PlayerEvent) {
        match event {
            PlayerEvent::QueueChanged(queue) => {
                if queue.context_id != self.queue.context_id {
                    self.from_player.clear();
                    self.used.clear();
                    self.search = JoinSet::new();
                    self.search_at = None;
                    self.ended_at = None;
                }
                self.used.extend(
                    queue
                        .current
                        .iter()
                        .chain(&queue.up_next)
                        .chain(&queue.next_in_context)
                        .chain(&queue.suggested)
                        .chain(&queue.history)
                        .cloned(),
                );
                self.queue = queue;
            }
            PlayerEvent::RepeatChanged(repeat) => self.repeat = repeat,
            // The list may be shorter than an earlier one, which is still good.
            PlayerEvent::Suggestions(mut tracks) => {
                let new: HashSet<TrackId> = tracks.iter().cloned().collect();
                self.from_player.retain(|id| !new.contains(id));
                tracks.append(&mut self.from_player);
                self.from_player = tracks;
            }
            PlayerEvent::EndOfQueue => self.ended_at = Some(Instant::now()),
            PlayerEvent::StateChanged(state) => {
                self.playing = matches!(state, PlayerState::Loading { .. }) || state.is_rendering();
                if self.playing {
                    self.ended_at = None;
                }
            }
            PlayerEvent::Elsewhere(e) => {
                let playing = e.is_some_and(|e| e.playing);
                if playing == self.playing_elsewhere {
                    return;
                }
                self.playing_elsewhere = playing;
            }
            // A new track: worth another try even if the last search found nothing.
            PlayerEvent::TrackChanged { .. } if self.search_at.is_some() => self.search_at = None,
            _ => return,
        }
        self.refill();
    }

    fn just_ended(&self) -> bool {
        self.ended_at.is_some_and(|at| at.elapsed() < RESUME_WITHIN)
    }

    fn runs_low(&self) -> bool {
        let q = &self.queue;
        let left = q.up_next.len() + q.next_in_context.len() + q.suggested.len();
        self.repeat != RepeatMode::All && left <= LOW && (q.current.is_some() || self.just_ended())
    }

    fn refill(&mut self) {
        if !self.runs_low() {
            self.search_at = None;
            return;
        }
        let wanted_now = self.playing || self.playing_elsewhere || self.just_ended();
        let used = &self.used;
        self.from_player.retain(|id| !used.contains(id));
        if !self.from_player.is_empty() {
            let batch = self.from_player.len().min(BATCH);
            let items = self
                .from_player
                .drain(..batch)
                .map(QueueItem::new)
                .collect();
            tracing::info!(
                added = batch,
                "queue continued with the player's suggestions"
            );
            self.add(items);
        } else if !wanted_now {
            // Paused: a search can wait, and must not be repeated all night.
            self.search_at = None;
        } else if self.search.is_empty() && self.search_at.is_none() {
            self.search_at = Some(Instant::now() + self.wait_for_player);
        }
    }

    fn add(&mut self, tracks: Vec<QueueItem>) {
        self.search_at = None;
        self.search = JoinSet::new();
        // Until the player confirms them, so they are not added twice.
        self.used.extend(tracks.iter().map(|t| t.id.clone()));
        self.queue
            .suggested
            .extend(tracks.iter().map(|t| t.id.clone()));
        let _ = self.player.send(PlayerCommand::Suggest {
            context_id: self.queue.context_id,
            tracks,
        });
        if self.just_ended() {
            let _ = self.player.send(PlayerCommand::Next);
        }
        self.ended_at = None;
    }

    /// The current track sets the direction, then what comes next, then the past.
    fn seeds(&self) -> Vec<TrackId> {
        let q = &self.queue;
        let mut seen = HashSet::new();
        q.current
            .iter()
            .chain(&q.up_next)
            .chain(&q.next_in_context)
            .chain(q.history.iter().rev())
            .filter(|id| seen.insert(*id))
            .take(MAX_SEEDS)
            .cloned()
            .collect()
    }

    fn start_search(&mut self) {
        self.search_at = None;
        let seeds = self.seeds();
        if seeds.is_empty() || !self.runs_low() {
            return;
        }
        let artists = {
            let state = self.state.borrow();
            let mut artists: Vec<ArtistId> = Vec::new();
            for artist in seeds
                .iter()
                .filter_map(|id| state.tracks.get(id)?.artists.first())
            {
                if artists.len() < MAX_ARTISTS && !artists.contains(&artist.id) {
                    artists.push(artist.id.clone());
                }
            }
            artists
        };
        let request = RecommendationRequest {
            source: match &self.queue.context {
                PlayContext::None => RecommendationSource::Tracks,
                PlayContext::Album(id) => RecommendationSource::Album(id.clone()),
                PlayContext::Playlist(id) => RecommendationSource::Playlist(id.clone()),
                PlayContext::Artist(id) => RecommendationSource::Artist(id.clone()),
                PlayContext::SavedTracks => RecommendationSource::SavedTracks,
            },
            seeds,
            exclude: self.used.clone(),
            limit: BATCH,
        };
        let (catalog, source) = (self.catalog.clone(), self.recommendations.clone());
        self.search
            .spawn(async move { similar(&*catalog, source.as_deref(), request, artists).await });
    }

    fn found(&mut self, tracks: Vec<Track>) {
        if !self.runs_low() {
            return;
        }
        if tracks.is_empty() {
            self.search_at = Some(Instant::now() + RETRY);
            return;
        }
        tracing::info!(added = tracks.len(), "queue continued with similar tracks");
        let items = tracks.iter().map(QueueItem::from).collect();
        self.bus.publish(Action::TracksKnown(tracks));
        self.add(items);
    }
}

async fn similar(
    catalog: &impl ArtistReader,
    source: Option<&dyn Recommendations>,
    request: RecommendationRequest,
    artists: Vec<ArtistId>,
) -> Vec<Track> {
    let mut used = request.exclude.clone();
    if let Some(source) = source {
        match source.recommend(request).await {
            Ok(tracks) if !tracks.is_empty() => return tracks,
            Ok(_) => tracing::debug!("no recommendations"),
            Err(error) => tracing::info!(%error, "recommendations not available"),
        }
    }
    let mut tracks = Vec::new();
    for id in &artists {
        let top = match catalog.artist(id).await {
            Ok(artist) => catalog.top_tracks(&artist, PageReq::first(10)).await,
            Err(error) => Err(error),
        };
        match top {
            Ok(top) => tracks.extend(
                top.items
                    .into_iter()
                    .filter(|t| t.playable && used.insert(t.id.clone())),
            ),
            Err(error) => tracing::info!(%error, "no more tracks of the artist"),
        }
    }
    tracks.truncate(BATCH);
    tracks
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::{fake_track, FakeCatalog, FakeRecommendations};
    use duckify_domain::CatalogError;

    struct Rig {
        bus: EventBus,
        commands: mpsc::UnboundedReceiver<PlayerCommand>,
        _state: watch::Sender<AppState>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    fn rig(recommendations: FakeRecommendations, player_suggests: bool) -> Rig {
        let mut state = AppState::default();
        let known = fake_track("a", "A", "artist", "al");
        Arc::make_mut(&mut state.tracks).insert(known.id.clone(), known);
        let (state_tx, state) = watch::channel(state);
        let bus = EventBus::new();
        let (tx, commands) = mpsc::unbounded_channel();
        let mut catalog = FakeCatalog::with_tracks(vec![
            fake_track("a", "A", "artist", "al"),
            fake_track("more", "More", "artist", "al"),
        ]);
        catalog.artists = vec![duckify_domain::Artist {
            id: "artist".into(),
            name: "Artist".into(),
            images: vec![],
            genres: vec![],
        }];
        let catalog = Arc::new(catalog);
        let service = AutoplayService::new(
            tx,
            state,
            bus.clone(),
            catalog,
            Some(Arc::new(recommendations)),
            player_suggests,
        );
        Rig {
            bus,
            commands,
            _state: state_tx,
            task: tokio::spawn(service.run()),
        }
    }

    fn found(ids: &[&str]) -> FakeRecommendations {
        FakeRecommendations::with_tracks(
            ids.iter()
                .map(|id| fake_track(id, id, "other", "al"))
                .collect(),
        )
    }

    fn queue(context_id: u64, current: Option<&str>, left: usize) -> QueueSnapshot {
        QueueSnapshot {
            context_id,
            current: current.map(TrackId::new),
            next_in_context: (0..left).map(|i| TrackId::new(format!("n{i}"))).collect(),
            ..QueueSnapshot::default()
        }
    }

    impl Rig {
        fn event(&self, e: PlayerEvent) {
            self.bus.publish(Action::Player(e));
        }

        fn queue(&self, q: QueueSnapshot) {
            self.event(PlayerEvent::QueueChanged(q));
        }

        async fn suggested(&mut self) -> (u64, Vec<String>) {
            match self.next().await {
                Some(PlayerCommand::Suggest { context_id, tracks }) => (
                    context_id,
                    tracks.iter().map(|t| t.id.to_string()).collect(),
                ),
                other => panic!("{other:?}"),
            }
        }

        fn play(&self, q: QueueSnapshot) {
            let track = q.current.clone().unwrap();
            self.event(PlayerEvent::StateChanged(PlayerState::Loading { track }));
            self.queue(q);
        }

        /// `None` when nothing comes in the next seconds (of paused time).
        async fn next(&mut self) -> Option<PlayerCommand> {
            tokio::time::timeout(Duration::from_secs(5), self.commands.recv())
                .await
                .ok()
                .flatten()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn refills_only_when_the_queue_runs_low() {
        let mut r = rig(found(&["a", "n1", "s1", "s2"]), false);
        r.play(queue(3, Some("a"), LOW + 1));
        assert_eq!(r.next().await, None);
        r.queue(queue(3, Some("a"), LOW));
        assert_eq!(r.suggested().await, (3, vec!["s1".into(), "s2".into()]));
        assert_eq!(r.next().await, None, "added once");
    }

    #[tokio::test(start_paused = true)]
    async fn repeating_everything_needs_no_more_tracks() {
        let mut r = rig(found(&["s1"]), false);
        r.event(PlayerEvent::RepeatChanged(RepeatMode::All));
        r.play(queue(1, Some("a"), 0));
        assert_eq!(r.next().await, None);
        r.event(PlayerEvent::RepeatChanged(RepeatMode::Off));
        assert_eq!(r.suggested().await.1, ["s1"]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_players_own_suggestions_come_first() {
        let mut r = rig(found(&["s1"]), true);
        r.play(queue(1, Some("a"), 1));
        r.event(PlayerEvent::Suggestions(vec!["n0".into(), "p1".into()]));
        assert_eq!(r.suggested().await.1, ["p1"]);
        // It went silent: the other source steps in.
        r.play(queue(2, Some("b"), 0));
        assert_eq!(r.suggested().await, (2, vec!["s1".into()]));
    }

    #[tokio::test(start_paused = true)]
    async fn without_recommendations_the_artist_goes_on() {
        let source = FakeRecommendations {
            fail: Some(CatalogError::Network("offline".into())),
            ..FakeRecommendations::default()
        };
        let mut r = rig(source, false);
        r.play(queue(1, Some("a"), 0));
        assert_eq!(r.suggested().await.1, ["more"]);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_searched_for_while_paused() {
        let mut r = rig(found(&["s1"]), false);
        r.queue(queue(1, Some("a"), 0));
        assert_eq!(r.next().await, None);
        r.play(queue(1, Some("a"), 0));
        assert_eq!(r.suggested().await.1, ["s1"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_context_gets_its_own_search() {
        let mut r = rig(found(&["s1"]), false);
        for context in 1..=3 {
            r.play(queue(context, Some("a"), 0));
        }
        assert_eq!(r.suggested().await.0, 3);
    }

    #[tokio::test(start_paused = true)]
    async fn tracks_found_just_after_the_end_continue_the_music() {
        let mut r = rig(found(&[]), true);
        r.play(queue(1, Some("x"), 0));
        r.event(PlayerEvent::EndOfQueue);
        r.queue(QueueSnapshot {
            history: vec!["x".into()],
            ..queue(1, None, 0)
        });
        r.event(PlayerEvent::Suggestions(vec!["p".into()]));
        assert_eq!(r.suggested().await.1, ["p"]);
        assert_eq!(r.next().await, Some(PlayerCommand::Next));

        // Much later it stays quiet.
        r.play(queue(2, Some("y"), 0));
        r.event(PlayerEvent::EndOfQueue);
        r.queue(queue(2, None, 0));
        tokio::time::sleep(RESUME_WITHIN * 2).await;
        r.event(PlayerEvent::Suggestions(vec!["q".into()]));
        assert_eq!(r.next().await, None);
    }
}
