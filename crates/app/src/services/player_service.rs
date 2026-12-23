//! Most između aplikacije i plejera (koji radi u svojoj niti).
//!
//! Prosleđuje komande, objavljuje događaje plejera na bus i dohvata metapodatke
//! za pesme koje se pojave u redu. Pamti i sesiju (poslednja pesma, pozicija,
//! jačina, shuffle, repeat) da se posle pokretanja nastavi gde se stalo.

use super::smart_shuffle::{Suggested, Suggestions};
use crate::bus::EventBus;
use crate::store::Action;
use duckify_domain::ports::{KeyValueStore, Recommendations, TrackReader};
use duckify_domain::{AlbumId, ArtistId, CatalogError, PlaylistId, Track, TrackId};
use duckify_player::{
    PlayContext, PlayerCommand, PlayerEvent, PlayerHandle, PlayerState, QueueItem, RepeatMode,
    ShuffleMode, RECENT_LIMIT,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// Ključ sesije u trajnom skladištu.
const SESSION_KEY: &str = "player:session";
/// Pozicija ide pod svoj ključ: cela sesija nosi i podatke o pesmama iz reda, pa
/// bi se inače stotine kilobajta upisivale na svakih nekoliko sekundi.
const POSITION_KEY: &str = "player:position";
/// Most track metadata entries kept with the session (current + queue).
const MAX_SAVED_METAS: usize = 500;
/// Pozicija se upisuje najčešće ovoliko često.
const SAVE_POSITION_EVERY: Duration = Duration::from_secs(5);
/// Uzastopne promene (povlačenje jačine) upisuju se najčešće ovoliko često.
const SAVE_SESSION_EVERY: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SavedItem {
    id: TrackId,
    album: Option<AlbumId>,
    artist: Option<ArtistId>,
}

impl From<&QueueItem> for SavedItem {
    fn from(i: &QueueItem) -> Self {
        Self {
            id: i.id.clone(),
            album: i.album.clone(),
            artist: i.artist.clone(),
        }
    }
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
    /// Together with `shuffle`; apart from it, so older versions can read the file.
    #[serde(default)]
    smart_shuffle: bool,
    /// `track` was suggested by smart shuffle, so it is not in `queue`.
    #[serde(default)]
    mixed_in: bool,
    /// Songs heard lately, the newest first, so shuffle avoids them after a restart too.
    #[serde(default)]
    recent: Vec<TrackId>,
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
            smart_shuffle: false,
            mixed_in: false,
            recent: Vec::new(),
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

    fn shuffle_mode(&self) -> ShuffleMode {
        match (self.shuffle, self.smart_shuffle) {
            (false, _) => ShuffleMode::Off,
            (true, false) => ShuffleMode::On,
            (true, true) => ShuffleMode::Smart,
        }
    }

    fn set_shuffle(&mut self, mode: ShuffleMode) {
        self.shuffle = mode.is_on();
        self.smart_shuffle = mode == ShuffleMode::Smart;
        self.mixed_in &= self.smart_shuffle;
    }

    fn in_queue(&self, track: &TrackId) -> bool {
        self.queue.iter().any(|i| &i.id == track)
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
        let mut tracks: Vec<QueueItem> = Vec::new();
        if start.is_some() || self.mixed_in {
            tracks.extend(self.queue.iter().map(|i| QueueItem {
                id: i.id.clone(),
                album: i.album.clone(),
                artist: i.artist.clone(),
                mixed_in: false,
            }));
        }
        let start = start.unwrap_or_else(|| {
            tracks.push(QueueItem {
                mixed_in: self.mixed_in,
                ..QueueItem::new(track.clone())
            });
            tracks.len() - 1
        });
        Some(PlayerCommand::PlayTracks {
            tracks,
            start,
            context: self.context(),
        })
    }
}

/// Poslednja pozicija; važi samo za pesmu uz koju je upisana.
#[derive(Serialize, Deserialize)]
struct SavedPosition {
    track: TrackId,
    position_ms: u64,
}

/// Čuvanje sesije u trajnom skladištu.
struct SessionStore {
    store: Option<Arc<dyn KeyValueStore>>,
    session: SavedSession,
    last_save: Option<Instant>,
    last_position: Instant,
}

fn read<T: serde::de::DeserializeOwned>(store: &dyn KeyValueStore, key: &str) -> Option<T> {
    let bytes = store.get(key).ok().flatten()?;
    serde_json::from_slice(&bytes).ok()
}

impl SessionStore {
    fn load(store: Option<Arc<dyn KeyValueStore>>) -> (Self, Option<SavedSession>) {
        let loaded = store.as_deref().and_then(|store| {
            let mut session = read::<SavedSession>(store, SESSION_KEY)?;
            if let Some(saved) = read::<SavedPosition>(store, POSITION_KEY) {
                if session.track.as_ref() == Some(&saved.track) {
                    session.position_ms = saved.position_ms;
                }
            }
            Some(session)
        });
        (
            Self {
                store,
                session: loaded.clone().unwrap_or_default(),
                last_save: None,
                last_position: Instant::now(),
            },
            loaded,
        )
    }

    fn save(&mut self) {
        self.last_save = Some(Instant::now());
        self.put(SESSION_KEY, &self.session);
        self.save_position();
    }

    fn save_position(&mut self) {
        self.last_position = Instant::now();
        if let Some(track) = self.session.track.clone() {
            let position_ms = self.session.position_ms;
            self.put(POSITION_KEY, &SavedPosition { track, position_ms });
        }
    }

    fn put(&self, key: &str, value: &impl Serialize) {
        let Some(store) = &self.store else { return };
        match serde_json::to_vec(value) {
            Ok(b) => {
                if let Err(e) = store.put(key, &b, None) {
                    tracing::debug!(error = %e, key, "player session not saved");
                }
            }
            Err(e) => tracing::debug!(error = %e, key, "player session not serialized"),
        }
    }
}

/// Koliko pesama iz konteksta unapred dohvatamo za prikaz reda.
const PREFETCH_CONTEXT: usize = 20;

/// Rezultat dohvatanja metapodataka: tražene pesme i odgovor.
type Fetched = (Vec<TrackId>, Result<Vec<Track>, CatalogError>);

pub struct PlayerService<T: TrackReader> {
    inbox: mpsc::UnboundedReceiver<PlayerCommand>,
    events: mpsc::UnboundedReceiver<PlayerEvent>,
    player: PlayerHandle,
    tracks: Arc<T>,
    bus: EventBus,
    known: HashSet<TrackId>,
    /// Dohvatanja u toku. Rade sa strane, da spora mreža ne zadrži komande.
    fetches: JoinSet<Fetched>,
    /// Pesme koje se upravo dohvataju.
    fetching: HashSet<TrackId>,
    /// Metadata fetched by this service (for the saved session).
    metas: HashMap<TrackId, Track>,
    /// App actions: tracks other parts already loaded (lists, search) are reused.
    actions: tokio::sync::broadcast::Receiver<Action>,
    session: SessionStore,
    suggestions: Suggestions,
    /// Promena sesije čeka upis.
    save_at: Option<tokio::time::Instant>,
    /// Plejer je stao (kraj reda ili greška), a pesma je i dalje prikazana.
    stopped: bool,
    /// Sačuvana pesma koja čeka prvi „Pusti“ (ne pušta se sama pri pokretanju).
    restore: Option<SavedSession>,
    /// `restore.track` is what the player plays now, started from another app.
    restore_plays: bool,
    /// Posle nastavka sačuvane pesme: skok na sačuvanu poziciju kad krene.
    pending_seek: Option<(TrackId, Duration)>,
    /// Logged out, and the player has not confirmed the empty queue yet. Events it
    /// sent before that still carry the old track.
    signing_out: bool,
    /// Track on another device of the account, while that is the active one.
    elsewhere: Option<TrackId>,
}

impl<T: TrackReader> PlayerService<T> {
    /// Saves the session with the metadata of the current track and queue.
    fn save_session(&mut self) {
        self.save_at = None;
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
            fetches: JoinSet::new(),
            fetching: HashSet::new(),
            metas: HashMap::new(),
            actions,
            session,
            suggestions: Suggestions::new(None),
            save_at: None,
            // Nothing is loaded yet.
            stopped: true,
            restore,
            restore_plays: false,
            pending_seek: None,
            signing_out: false,
            elsewhere: None,
        })
    }

    /// Where smart shuffle gets its songs.
    pub fn recommendations(mut self, source: Option<Arc<dyn Recommendations>>) -> Self {
        self.suggestions = Suggestions::new(source);
        self
    }

    /// Vraća jačinu, shuffle i repeat, i prikazuje poslednju pesmu (bez puštanja).
    fn restore_session(&mut self) {
        let Some(s) = self.restore.clone() else {
            return;
        };
        self.player.send(PlayerCommand::SetVolume(s.volume));
        self.player.send(PlayerCommand::SetRecent(s.recent.clone()));
        self.player
            .send(PlayerCommand::SetShuffle(s.shuffle_mode()));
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
                let next = s.queue.iter().skip_while(|i| i.id != track).skip(1);
                self.bus.publish(Action::Restored {
                    next: next.map(|i| i.id.clone()).collect(),
                    track: track.clone(),
                    position: Duration::from_millis(s.position_ms),
                });
                self.fetch_missing(vec![track]);
            }
            None => self.restore = None,
        }
    }

    /// Pušta sačuvanu pesmu sa njenim redom; `false` ako nema šta da se pusti ili
    /// plejer više ne radi. `at` je pozicija od koje kreće.
    fn play_saved(&mut self, saved: &SavedSession, at: Duration) -> bool {
        let (Some(play), Some(track)) = (saved.resume_command(), saved.track.clone()) else {
            return false;
        };
        self.stopped = false;
        self.suggestions.list_changed();
        self.pending_seek = (!at.is_zero()).then_some((track, at));
        self.player.send(play)
    }

    /// The saved queue goes to the player without playing: another device plays, and
    /// that queue is what "next" plays there.
    fn load_saved(&mut self) {
        let Some(saved) = self.restore.take() else {
            return;
        };
        if let Some(PlayerCommand::PlayTracks {
            tracks,
            start,
            context,
        }) = saved.resume_command()
        {
            self.restore_plays = false;
            self.suggestions.list_changed();
            self.player.send(PlayerCommand::Load {
                tracks,
                start,
                context,
                position: Duration::from_millis(saved.position_ms),
            });
        }
    }

    /// Komanda korisnika; dok čeka sačuvana pesma, „Pusti“ nju nastavlja.
    fn command(&mut self, cmd: PlayerCommand) -> bool {
        if self.elsewhere.is_some() && cmd.controls_playback() {
            // For the other device: the saved track here stays as it is.
            return self.player.send(cmd);
        }
        if let Some(mut saved) = self.restore.take() {
            match &cmd {
                PlayerCommand::TogglePause | PlayerCommand::Resume if self.stopped => {
                    let at = Duration::from_millis(saved.position_ms);
                    if self.play_saved(&saved, at) {
                        return true;
                    }
                }
                // Sačuvani red mora prvo da stigne u plejer da bi imao šta da preskoči.
                PlayerCommand::Next | PlayerCommand::Previous | PlayerCommand::SkipTo(_) => {
                    self.play_saved(&saved, Duration::ZERO);
                }
                PlayerCommand::PlayTracks { .. } | PlayerCommand::PlayFromStart { .. } => {}
                PlayerCommand::Seek(pos) => {
                    // Pomeranje pre puštanja: zapamti, pusti se odatle.
                    saved.position_ms = pos.as_millis() as u64;
                    if let Some(track) = saved.track.clone() {
                        self.bus.publish(Action::Player(PlayerEvent::Position {
                            track,
                            position: *pos,
                        }));
                    }
                    self.restore = Some(saved);
                    return true;
                }
                _ => self.restore = Some(saved),
            }
        } else if self.stopped && matches!(cmd, PlayerCommand::TogglePause | PlayerCommand::Resume)
        {
            // Plejer više nema pesmu, a traka je i dalje prikazuje: pusti nju opet.
            let saved = self.session.session.clone();
            let at = Duration::from_millis(saved.position_ms);
            if self.play_saved(&saved, at) {
                return true;
            }
        }
        if let PlayerCommand::PlayTracks {
            tracks, context, ..
        }
        | PlayerCommand::PlayFromStart { tracks, context } = &cmd
        {
            self.session.session.queue = tracks.iter().map(SavedItem::from).collect();
            self.session.session.set_context(context);
            self.stopped = false;
            self.suggestions.list_changed();
        }
        if let PlayerCommand::KeepMixedIn(id) = &cmd {
            self.keep(id);
        }
        self.player.send(cmd)
    }

    /// A suggested song became a part of the list, so the saved list has it too.
    fn keep(&mut self, id: &TrackId) {
        let s = &mut self.session.session;
        if s.in_queue(id) {
            return;
        }
        let item = self
            .metas
            .get(id)
            .map_or_else(|| QueueItem::new(id.clone()), QueueItem::from);
        s.queue.push(SavedItem::from(&item));
        s.mixed_in &= s.track.as_ref() != Some(id);
        self.save_session_soon();
    }

    /// Hands suggested songs over to the queue.
    fn suggested(&mut self, answer: Suggested) {
        let mut tracks = answer.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "no suggested songs");
            Vec::new()
        });
        // The same song from another release has a different ID.
        let title = |t: &Track| Some((t.name.to_lowercase(), t.artists.first()?.id.clone()));
        let queue = self.session.session.queue.iter();
        let mut present: HashSet<_> = queue
            .filter_map(|i| self.metas.get(&i.id).and_then(title))
            .collect();
        tracks.retain(|t| title(t).map_or(true, |k| present.insert(k)));
        let mut items: Vec<QueueItem> = tracks.iter().map(QueueItem::from).collect();
        if items.is_empty() {
            let spare = self.suggestions.spare();
            items.extend(spare.into_iter().map(QueueItem::new));
        }
        let ids: Vec<TrackId> = items.iter().map(|i| i.id.clone()).collect();
        if self.suggestions.answered(&ids) {
            let text = duckify_i18n::t("notice.no_suggestions");
            self.bus.publish(Action::Notice(text));
        }
        if items.is_empty() {
            return;
        }
        self.learn(tracks.clone());
        self.bus.publish(Action::TracksKnown(tracks));
        self.player.send(PlayerCommand::MixIn(items));
    }

    /// Upisuje promenu odmah, a brze uzastopne promene spaja u jedan upis.
    fn save_session_soon(&mut self) {
        match self.session.last_save {
            Some(last) if last.elapsed() < SAVE_SESSION_EVERY => {
                self.save_at
                    .get_or_insert_with(|| (last + SAVE_SESSION_EVERY).into());
            }
            _ => self.save_session(),
        }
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
                s.mixed_in = self.suggestions.offered(track) && !s.in_queue(track);
                s.recent.retain(|t| t != track);
                s.recent.insert(0, track.clone());
                s.recent.truncate(RECENT_LIMIT);
            }
            // Izabrana pesma koja ne uspe da se otvori i dalje je na traci: „Pusti“
            // treba nju da proba ponovo, a ne prethodnu.
            PlayerEvent::StateChanged(
                PlayerState::Loading { track } | PlayerState::Paused { track, .. },
            ) => {
                let changed = s.track.as_ref() != Some(track);
                if changed {
                    s.track = Some(track.clone());
                    s.meta = self.metas.get(track).cloned();
                    s.position_ms = 0;
                    s.mixed_in = self.suggestions.offered(track) && !s.in_queue(track);
                }
                match e {
                    PlayerEvent::StateChanged(PlayerState::Loading { .. }) => {}
                    // Our queue went on while another device played it.
                    _ if changed => self.save_session_soon(),
                    _ => self.session.save_position(),
                }
                return;
            }
            PlayerEvent::Position { track, position } => {
                // Another song can play while the restored one waits.
                if s.track.as_ref() != Some(track) {
                    return;
                }
                s.position_ms = position.as_millis() as u64;
                if self.session.last_position.elapsed() >= SAVE_POSITION_EVERY {
                    self.session.save_position();
                }
                return;
            }
            // Sledeći put kreće od početka, ne od poslednje sekunde.
            PlayerEvent::EndOfQueue => {
                s.position_ms = 0;
                self.session.save_position();
                return;
            }
            PlayerEvent::VolumeChanged(v) => s.volume = *v,
            PlayerEvent::ShuffleChanged(mode) => s.set_shuffle(*mode),
            PlayerEvent::RepeatChanged(r) => s.set_repeat(*r),
            _ => return,
        }
        self.save_session_soon();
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
        self.player.send(PlayerCommand::SetRecent(Vec::new()));
        self.session.session.recent.clear();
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
        s.mixed_in = false;
        s.set_context(&PlayContext::None);
        self.save_session();
    }

    pub async fn run(mut self) {
        self.restore_session();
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
                    Some(e) => self.on_event(e),
                    None => break,
                },
                Some(fetched) = self.fetches.join_next() => match fetched {
                    Ok(fetched) => self.fetched(fetched),
                    Err(e) => tracing::debug!(error = %e, "metadata task failed"),
                },
                answer = self.suggestions.next() => self.suggested(answer),
                () = wait_until(self.save_at) => self.save_session(),
                a = self.actions.recv() => match a {
                    Ok(Action::TracksKnown(ts)) => self.learn(ts),
                    Ok(Action::SignedOut) => self.sign_out(),
                    Ok(Action::ElsewhereGone) => {
                        self.player.send(PlayerCommand::ForgetElsewhere);
                    }
                    Ok(Action::ListPage { page: Ok(p), .. }) => self.learn(p.items),
                    Ok(Action::ListOpened { cached: Some(c), .. }) => self.learn(c.tracks.iter().cloned()),
                    Ok(Action::SearchFinished { result: Ok(r), .. }) => self.learn(r.tracks.items),
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
            }
        }
    }

    fn on_event(&mut self, e: PlayerEvent) {
        if let PlayerEvent::StateChanged(state) = &e {
            self.stopped = matches!(state, PlayerState::Idle | PlayerState::Error(_));
        }
        if let PlayerEvent::TrackChanged { track, .. } = &e {
            if let Some((t, pos)) = self.pending_seek.take() {
                if &t == track {
                    self.player.send(PlayerCommand::Seek(pos));
                }
            }
        }
        // Moved here from another app before anything was played: the saved queue goes
        // on from that track, if it is in there.
        if let Some(saved) = &mut self.restore {
            let in_queue = |t: &TrackId| saved.queue.iter().any(|i| i.id == *t);
            match &e {
                PlayerEvent::TrackChanged { track, .. } if in_queue(track) => {
                    saved.track = Some(track.clone());
                    self.restore_plays = true;
                }
                PlayerEvent::TrackChanged { .. } => self.restore_plays = false,
                PlayerEvent::EndOfQueue if std::mem::take(&mut self.restore_plays) => {
                    self.command(PlayerCommand::Next);
                    return;
                }
                _ => {}
            }
        }
        // Dok čeka sačuvana pesma, početne vrednosti plejera ne brišu njenu poziciju.
        if self.restore.is_none() || !matches!(e, PlayerEvent::TrackChanged { .. }) {
            self.remember(&e);
        }
        match &e {
            PlayerEvent::ShuffleChanged(mode) => self.suggestions.set_mode(*mode),
            PlayerEvent::Suggestions(tracks) => self.suggestions.player_suggests(tracks.clone()),
            PlayerEvent::QueueChanged(q) => {
                let list = self.session.session.queue.iter().map(|i| i.id.clone());
                self.suggestions.follow(q, list);
            }
            _ => {}
        }
        let wanted: Vec<TrackId> = match &e {
            PlayerEvent::TrackChanged { track, .. } => vec![track.clone()],
            PlayerEvent::Elsewhere(e) => {
                let track = e.as_ref().map(|e| e.track.clone());
                if self.elsewhere == track {
                    Vec::new()
                } else {
                    self.elsewhere = track.clone();
                    if track.is_some() {
                        self.load_saved();
                    }
                    track.into_iter().collect()
                }
            }
            PlayerEvent::QueueChanged(q) => q
                .current
                .iter()
                .chain(q.up_next.iter())
                .chain(q.next_in_context.iter().take(PREFETCH_CONTEXT))
                .chain(q.suggested.iter())
                .chain(q.history.iter())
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
        self.fetch_missing(wanted);
    }

    /// Dohvata u pozadini metapodatke pesama koje još nisu poznate.
    fn fetch_missing(&mut self, ids: Vec<TrackId>) {
        let missing: Vec<TrackId> = ids
            .into_iter()
            .filter(|id| !self.known.contains(id) && self.fetching.insert(id.clone()))
            .collect();
        for chunk in missing.chunks(50) {
            let (tracks, chunk) = (self.tracks.clone(), chunk.to_vec());
            self.fetches.spawn(async move {
                let result = tracks.tracks(&chunk).await;
                (chunk, result)
            });
        }
    }

    fn fetched(&mut self, (ids, result): Fetched) {
        for id in &ids {
            self.fetching.remove(id);
        }
        let tracks = match result {
            Ok(tracks) => tracks,
            // Pokušaće se ponovo kad se pesma sledeći put pojavi.
            Err(e) => {
                tracing::debug!(error = %e, "failed to fetch track metadata");
                return;
            }
        };
        // I one kojih nema u odgovoru: ne postoje, pa ih ne vredi opet tražiti.
        self.known.extend(ids);
        self.learn(tracks.iter().cloned());
        let s = &mut self.session.session;
        if s.meta.is_none() {
            s.meta = s.track.as_ref().and_then(|id| self.metas.get(id)).cloned();
            if s.meta.is_some() {
                self.save_session_soon();
            }
        }
        self.bus.publish(Action::TracksKnown(tracks));
    }
}

/// Pri gašenju se zadaci prekidaju, pa se poslednje stanje upisuje ovde.
impl<T: TrackReader> Drop for PlayerService<T> {
    fn drop(&mut self) {
        if self.save_at.is_some() {
            self.save_session();
        } else {
            self.session.save_position();
        }
    }
}

/// Čeka zadati trenutak; bez njega čeka zauvek.
async fn wait_until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::{FakeSink, FakeTrackSource};
    use duckify_domain::{AudioFormat, StorageError};
    use duckify_player::{Player, PlayerConfig};

    #[derive(Default)]
    struct MemKv(std::sync::Mutex<HashMap<String, Vec<u8>>>);
    impl KeyValueStore for MemKv {
        fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
            Ok(self.0.lock().unwrap().get(key).cloned())
        }
        fn put(&self, key: &str, value: &[u8], _ttl: Option<Duration>) -> Result<(), StorageError> {
            self.0.lock().unwrap().insert(key.into(), value.to_vec());
            Ok(())
        }
        fn delete(&self, key: &str) -> Result<(), StorageError> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }

    /// Mreža koja nikad ne odgovori.
    struct Hanging;
    impl TrackReader for Hanging {
        async fn tracks(&self, _ids: &[TrackId]) -> Result<Vec<Track>, CatalogError> {
            std::future::pending().await
        }
    }

    async fn wait_for(
        actions: &mut tokio::sync::broadcast::Receiver<Action>,
        reached: fn(&PlayerState) -> bool,
    ) {
        loop {
            if let Action::Player(PlayerEvent::StateChanged(s)) = actions.recv().await.unwrap() {
                if reached(&s) {
                    return;
                }
            }
        }
    }

    #[tokio::test]
    async fn slow_metadata_does_not_hold_up_commands() {
        let mut sink = FakeSink::new(AudioFormat::CD);
        sink.capacity = Some(AudioFormat::CD.samples_for(Duration::from_millis(300)));
        let (player, events) =
            Player::spawn(FakeTrackSource::new(), sink, PlayerConfig::default()).unwrap();
        let (tx, inbox) = mpsc::unbounded_channel();
        let bus = EventBus::new();
        let mut seen = bus.subscribe();
        let service =
            PlayerService::new(inbox, player.handle(), events, Arc::new(Hanging), bus, None)
                .unwrap();
        let task = tokio::spawn(service.run());
        tx.send(PlayerCommand::PlayTracks {
            tracks: vec![QueueItem::new("a".into())],
            start: 0,
            context: PlayContext::None,
        })
        .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            wait_for(&mut seen, |s| matches!(s, PlayerState::Playing { .. })).await;
            tx.send(PlayerCommand::Pause).unwrap();
            wait_for(&mut seen, |s| matches!(s, PlayerState::Paused { .. })).await;
        })
        .await
        .expect("komanda je čekala metapodatke");
        task.abort();
    }

    #[tokio::test]
    async fn track_that_fails_to_open_is_the_one_play_retries() {
        let sink = FakeSink::new(AudioFormat::CD);
        let (player, events) =
            Player::spawn(FakeTrackSource::new(), sink, PlayerConfig::default()).unwrap();
        let (_tx, inbox) = mpsc::unbounded_channel();
        let bus = EventBus::new();
        let mut service =
            PlayerService::new(inbox, player.handle(), events, Arc::new(Hanging), bus, None)
                .unwrap();
        service.session.session.track = Some("a".into());
        service.session.session.position_ms = 42_000;
        // Ista pesma (nastavak posle pokretanja) zadržava poziciju, nova kreće od početka.
        for (id, position) in [("a", 42_000), ("b", 0)] {
            service.remember(&PlayerEvent::StateChanged(PlayerState::Loading {
                track: id.into(),
            }));
            assert_eq!(service.session.session.track, Some(id.into()));
            assert_eq!(service.session.session.position_ms, position);
        }
        // Where another song is says nothing about this one.
        for (id, position) in [("a", 0), ("b", 9_000)] {
            service.remember(&PlayerEvent::Position {
                track: id.into(),
                position: Duration::from_secs(9),
            });
            assert_eq!(service.session.session.position_ms, position);
        }
    }

    #[test]
    fn position_is_kept_separately_and_only_for_its_track() {
        let store: Arc<dyn KeyValueStore> = Arc::new(MemKv::default());
        let (mut session, _) = SessionStore::load(Some(store.clone()));
        session.session.track = Some("a".into());
        session.save();
        session.session.position_ms = 42_000;
        session.save_position();
        let (_, loaded) = SessionStore::load(Some(store.clone()));
        assert_eq!(loaded.unwrap().position_ms, 42_000);

        // Upis pozicije druge pesme ne sme da se primeni na ovu.
        session.session.track = Some("b".into());
        session.save_position();
        let (_, loaded) = SessionStore::load(Some(store));
        assert_eq!(loaded.unwrap().position_ms, 0);
    }
}
