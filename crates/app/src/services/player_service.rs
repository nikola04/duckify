//! Most između aplikacije i plejera (koji radi u svojoj niti).
//!
//! Prosleđuje komande, objavljuje događaje plejera na bus i dohvata metapodatke
//! za pesme koje se pojave u redu. Pamti i sesiju (poslednja pesma, pozicija,
//! jačina, shuffle, repeat) da se posle pokretanja nastavi gde se stalo.

use crate::bus::EventBus;
use crate::store::Action;
use duckify_domain::ports::{KeyValueStore, TrackReader};
use duckify_domain::{AlbumId, ArtistId, PlaylistId, Track, TrackId};
use duckify_player::{
    PlayContext, PlayerCommand, PlayerEvent, PlayerHandle, QueueItem, RepeatMode,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Ključ sesije u trajnom skladištu.
const SESSION_KEY: &str = "player:session";
/// Pozicija se upisuje najčešće ovoliko često (ostale promene odmah).
/// Most track metadata entries kept with the session (current + queue).
const MAX_SAVED_METAS: usize = 500;

const SAVE_POSITION_EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SavedItem {
    id: TrackId,
    album: Option<AlbumId>,
    artist: Option<ArtistId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum SavedContext {
    None,
    Album(AlbumId),
    Playlist(PlaylistId),
    Artist(ArtistId),
    SavedTracks,
}

/// Sačuvana sesija plejera (nije tajna, pa ide u običan keš).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SavedSession {
    track: Option<TrackId>,
    /// Title, artists and cover of `track`, so the bar shows them at startup
    /// without a request (and never a bare track ID).
    #[serde(default)]
    meta: Option<Track>,
    /// Metadata of the current track and the queue, so the bar and the queue
    /// panel show names and covers at startup without waiting for the Web API.
    #[serde(default)]
    metas: Vec<Track>,
    position_ms: u64,
    queue: Vec<SavedItem>,
    context: SavedContext,
    volume: f32,
    shuffle: bool,
    /// 0 = isključeno, 1 = sve, 2 = jedna.
    repeat: u8,
}

impl Default for SavedSession {
    fn default() -> Self {
        Self {
            track: None,
            meta: None,
            metas: Vec::new(),
            position_ms: 0,
            queue: Vec::new(),
            context: SavedContext::None,
            volume: 1.0,
            shuffle: false,
            repeat: 0,
        }
    }
}

impl SavedSession {
    fn set_context(&mut self, c: &PlayContext) {
        self.context = match c {
            PlayContext::None => SavedContext::None,
            PlayContext::Album(a) => SavedContext::Album(a.clone()),
            PlayContext::Playlist(p) => SavedContext::Playlist(p.clone()),
            PlayContext::Artist(a) => SavedContext::Artist(a.clone()),
            PlayContext::SavedTracks => SavedContext::SavedTracks,
        };
    }

    fn context(&self) -> PlayContext {
        match &self.context {
            SavedContext::None => PlayContext::None,
            SavedContext::Album(a) => PlayContext::Album(a.clone()),
            SavedContext::Playlist(p) => PlayContext::Playlist(p.clone()),
            SavedContext::Artist(a) => PlayContext::Artist(a.clone()),
            SavedContext::SavedTracks => PlayContext::SavedTracks,
        }
    }

    fn repeat_mode(&self) -> RepeatMode {
        match self.repeat {
            1 => RepeatMode::All,
            2 => RepeatMode::One,
            _ => RepeatMode::Off,
        }
    }

    fn set_repeat(&mut self, r: RepeatMode) {
        self.repeat = match r {
            RepeatMode::Off => 0,
            RepeatMode::All => 1,
            RepeatMode::One => 2,
        };
    }

    /// Komanda koja nastavlja sačuvanu pesmu, ako je ima u redu.
    fn resume_command(&self) -> Option<PlayerCommand> {
        let track = self.track.as_ref()?;
        let start = self.queue.iter().position(|i| &i.id == track);
        let (tracks, start) = match start {
            Some(s) => (
                self.queue
                    .iter()
                    .map(|i| QueueItem {
                        id: i.id.clone(),
                        album: i.album.clone(),
                        artist: i.artist.clone(),
                    })
                    .collect(),
                s,
            ),
            None => (vec![QueueItem::new(track.clone())], 0),
        };
        Some(PlayerCommand::PlayTracks {
            tracks,
            start,
            context: self.context(),
        })
    }
}

/// Čuvanje sesije u trajnom skladištu.
struct SessionStore {
    store: Option<Arc<dyn KeyValueStore>>,
    session: SavedSession,
    last_save: Instant,
}

impl SessionStore {
    fn load(store: Option<Arc<dyn KeyValueStore>>) -> (Self, Option<SavedSession>) {
        let loaded = store
            .as_ref()
            .and_then(|s| s.get(SESSION_KEY).ok().flatten())
            .and_then(|b| serde_json::from_slice::<SavedSession>(&b).ok());
        (
            Self {
                store,
                session: loaded.clone().unwrap_or_default(),
                last_save: Instant::now(),
            },
            loaded,
        )
    }

    fn save(&mut self) {
        self.last_save = Instant::now();
        let Some(store) = &self.store else { return };
        match serde_json::to_vec(&self.session) {
            Ok(b) => {
                if let Err(e) = store.put(SESSION_KEY, &b, None) {
                    tracing::debug!(error = %e, "player session not saved");
                }
            }
            Err(e) => tracing::debug!(error = %e, "player session not serialized"),
        }
    }
}

/// Koliko pesama iz konteksta unapred dohvatamo za prikaz reda.
const PREFETCH_CONTEXT: usize = 20;

pub struct PlayerService<T: TrackReader> {
    inbox: mpsc::UnboundedReceiver<PlayerCommand>,
    events: mpsc::UnboundedReceiver<PlayerEvent>,
    player: PlayerHandle,
    tracks: Arc<T>,
    bus: EventBus,
    known: HashSet<TrackId>,
    /// Metadata fetched by this service (for the saved session).
    metas: HashMap<TrackId, Track>,
    /// App actions: tracks other parts already loaded (lists, search) are reused.
    actions: tokio::sync::broadcast::Receiver<Action>,
    session: SessionStore,
    /// Sačuvana pesma koja čeka prvi „Pusti“ (ne pušta se sama pri pokretanju).
    restore: Option<SavedSession>,
    /// Posle nastavka sačuvane pesme: skok na sačuvanu poziciju kad krene.
    pending_seek: Option<(TrackId, Duration)>,
    /// Logged out, and the player has not confirmed the empty queue yet. Events it
    /// sent before that still carry the old track.
    signing_out: bool,
}

impl<T: TrackReader + 'static> PlayerService<T> {
    /// `player_events` je kanal plejera; prebacuje se u tokio preko posebne niti.
    pub fn new(
        inbox: mpsc::UnboundedReceiver<PlayerCommand>,
        player: PlayerHandle,
        player_events: std::sync::mpsc::Receiver<PlayerEvent>,
        tracks: Arc<T>,
        bus: EventBus,
        store: Option<Arc<dyn KeyValueStore>>,
    ) -> std::io::Result<Self> {
        let (tx, events) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("duckify-player-events".into())
            .spawn(move || {
                while let Ok(e) = player_events.recv() {
                    if tx.send(e).is_err() {
                        break;
                    }
                }
            })?;
        let (session, restore) = SessionStore::load(store);
        let actions = bus.subscribe();
        Ok(Self {
            inbox,
            events,
            player,
            tracks,
            bus,
            known: HashSet::new(),
            metas: HashMap::new(),
            actions,
            session,
            restore,
            pending_seek: None,
            signing_out: false,
        })
    }

    /// Vraća jačinu, shuffle i repeat, i prikazuje poslednju pesmu (bez puštanja).
    async fn restore_session(&mut self) {
        let Some(s) = self.restore.clone() else {
            return;
        };
        self.player.send(PlayerCommand::SetVolume(s.volume));
        self.player.send(PlayerCommand::SetShuffle(s.shuffle));
        self.player.send(PlayerCommand::SetRepeat(s.repeat_mode()));
        match s.track.clone() {
            Some(track) => {
                let mut saved = s.metas.clone();
                if let Some(meta) = s.meta.clone().filter(|m| m.id == track) {
                    saved.push(meta);
                }
                if !saved.is_empty() {
                    self.learn(saved.clone());
                    self.bus.publish(Action::TracksKnown(saved));
                }
                self.bus.publish(Action::Player(PlayerEvent::Position {
                    track: track.clone(),
                    position: Duration::from_millis(s.position_ms),
                }));
                self.bus.publish(Action::Restored {
                    track: track.clone(),
                    position: Duration::from_millis(s.position_ms),
                });
                self.fetch_missing(vec![track]).await;
            }
            None => self.restore = None,
        }
    }

    /// Komanda korisnika; dok čeka sačuvana pesma, „Pusti“ nju nastavlja.
    fn command(&mut self, cmd: PlayerCommand) -> bool {
        if let Some(r) = self.restore.take() {
            match &cmd {
                PlayerCommand::TogglePause | PlayerCommand::Resume => {
                    if let (Some(play), Some(track)) = (r.resume_command(), r.track.clone()) {
                        if r.position_ms > 0 {
                            self.pending_seek = Some((track, Duration::from_millis(r.position_ms)));
                        }
                        return self.player.send(play);
                    }
                }
                PlayerCommand::Seek(pos) => {
                    // Pomeranje pre puštanja: zapamti, pusti se odatle.
                    let mut r = r;
                    r.position_ms = pos.as_millis() as u64;
                    if let Some(track) = r.track.clone() {
                        self.bus.publish(Action::Player(PlayerEvent::Position {
                            track,
                            position: *pos,
                        }));
                    }
                    self.restore = Some(r);
                    return true;
                }
                PlayerCommand::SetVolume(_)
                | PlayerCommand::SetShuffle(_)
                | PlayerCommand::SetRepeat(_)
                | PlayerCommand::Pause => self.restore = Some(r),
                _ => {}
            }
        }
        if let PlayerCommand::PlayTracks {
            tracks, context, ..
        } = &cmd
        {
            self.session.session.queue = tracks
                .iter()
                .map(|i| SavedItem {
                    id: i.id.clone(),
                    album: i.album.clone(),
                    artist: i.artist.clone(),
                })
                .collect();
            self.session.session.set_context(context);
        }
        self.player.send(cmd)
    }

    /// Saves the session with the metadata of the current track and queue.
    fn save_session(&mut self) {
        let s = &mut self.session.session;
        let ids = s.track.iter().chain(s.queue.iter().map(|i| &i.id));
        let mut seen = HashSet::new();
        s.metas = ids
            .filter(|id| seen.insert((*id).clone()))
            .filter_map(|id| self.metas.get(id).cloned())
            .take(MAX_SAVED_METAS)
            .collect();
        self.session.save();
    }

    /// Remembers tracks loaded elsewhere, so they are not fetched again.
    fn learn(&mut self, tracks: impl IntoIterator<Item = Track>) {
        for t in tracks {
            self.known.insert(t.id.clone());
            self.metas.insert(t.id.clone(), t);
        }
    }

    /// Ažurira sačuvanu sesiju iz događaja plejera.
    fn remember(&mut self, e: &PlayerEvent) {
        let s = &mut self.session.session;
        match e {
            PlayerEvent::TrackChanged { track, .. } => {
                s.track = Some(track.clone());
                s.meta = self.metas.get(track).cloned();
                s.position_ms = 0;
            }
            PlayerEvent::Position { position, .. } => {
                s.position_ms = position.as_millis() as u64;
                if self.session.last_save.elapsed() < SAVE_POSITION_EVERY {
                    return;
                }
            }
            PlayerEvent::VolumeChanged(v) => s.volume = *v,
            PlayerEvent::ShuffleChanged(on) => s.shuffle = *on,
            PlayerEvent::RepeatChanged(r) => s.set_repeat(*r),
            _ => return,
        }
        self.save_session();
    }

    /// Stops playback and empties the queue; volume, shuffle and repeat stay.
    fn sign_out(&mut self) {
        self.restore = None;
        self.pending_seek = None;
        self.player.send(PlayerCommand::ClearQueue);
        // An empty context stops playback and clears what comes next.
        self.player.send(PlayerCommand::PlayTracks {
            tracks: Vec::new(),
            start: 0,
            context: PlayContext::None,
        });
        self.signing_out = true;
        self.forget_track();
    }

    /// Removes the track and the queue from the saved session.
    fn forget_track(&mut self) {
        let s = &mut self.session.session;
        s.track = None;
        s.meta = None;
        s.position_ms = 0;
        s.queue.clear();
        s.set_context(&PlayContext::None);
        self.save_session();
    }

    pub async fn run(mut self) {
        self.restore_session().await;
        loop {
            tokio::select! {
                cmd = self.inbox.recv() => match cmd {
                    Some(cmd) => {
                        if !self.command(cmd) {
                            tracing::error!("player is not running");
                            break;
                        }
                    }
                    None => break,
                },
                ev = self.events.recv() => match ev {
                    Some(e) => self.on_event(e).await,
                    None => break,
                },
                a = self.actions.recv() => match a {
                    Ok(Action::TracksKnown(ts)) => self.learn(ts),
                    Ok(Action::SignedOut) => self.sign_out(),
                    Ok(Action::ListPage { page: Ok(p), .. }) => self.learn(p.items),
                    Ok(Action::ListOpened { cached: Some(c), .. }) => self.learn(c.tracks),
                    Ok(Action::SearchFinished { result: Ok(r), .. }) => self.learn(r.tracks.items),
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
            }
        }
        self.save_session();
    }

    async fn on_event(&mut self, e: PlayerEvent) {
        if let PlayerEvent::TrackChanged { track, .. } = &e {
            if let Some((t, pos)) = self.pending_seek.take() {
                if &t == track {
                    self.player.send(PlayerCommand::Seek(pos));
                }
            }
        }
        // Dok čeka sačuvana pesma, početne vrednosti plejera ne brišu njenu poziciju.
        if self.restore.is_none() || !matches!(e, PlayerEvent::TrackChanged { .. }) {
            self.remember(&e);
        }
        let wanted: Vec<TrackId> = match &e {
            PlayerEvent::TrackChanged { track, .. } => vec![track.clone()],
            PlayerEvent::QueueChanged(q) => q
                .current
                .iter()
                .chain(q.up_next.iter())
                .chain(q.next_in_context.iter().take(PREFETCH_CONTEXT))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        let emptied = self.signing_out
            && matches!(&e, PlayerEvent::QueueChanged(q)
                if q.current.is_none() && q.up_next.is_empty() && q.next_in_context.is_empty());
        self.bus.publish(Action::Player(e));
        if emptied {
            self.signing_out = false;
            self.forget_track();
            self.bus.publish(Action::PlaybackCleared);
        }
        self.fetch_missing(wanted).await;
    }

    async fn fetch_missing(&mut self, ids: Vec<TrackId>) {
        let missing: Vec<TrackId> = ids
            .into_iter()
            .filter(|id| !self.known.contains(id))
            .collect();
        if missing.is_empty() {
            return;
        }
        for chunk in missing.chunks(50) {
            match self.tracks.tracks(chunk).await {
                Ok(tracks) => {
                    self.known.extend(chunk.iter().cloned());
                    let current = self.session.session.track.clone();
                    let mut save = false;
                    for t in &tracks {
                        if Some(&t.id) == current.as_ref() && self.session.session.meta.is_none() {
                            self.session.session.meta = Some(t.clone());
                            save = true;
                        }
                        self.metas.insert(t.id.clone(), t.clone());
                    }
                    if save {
                        self.save_session();
                    }
                    self.bus.publish(Action::TracksKnown(tracks));
                }
                Err(e) => tracing::debug!(error = %e, "failed to fetch track metadata"),
            }
        }
    }
}
