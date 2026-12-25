//! `AppHandle`: Facade za UI. UI zna samo za `AppHandle` i `AppState`.
//!
//! Sve metode su neblokirajuće i mogu da se zovu iz bilo koje niti (i iz GPUI-ja).

use crate::bus::EventBus;
use crate::services::{ArtistRequest, ClearHook, LibraryRequest, SessionRequest};
use crate::store::{Action, AppState, KeptPage};
use duckify_domain::{AlbumId, ArtistId, PlaylistId, Track, TrackId};
use duckify_player::{
    PlayContext, PlayerCommand, QueueItem, QueueLocation, RepeatMode, ShuffleMode,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch};

#[derive(Clone)]
pub struct AppHandle {
    pub(crate) player: mpsc::UnboundedSender<PlayerCommand>,
    pub(crate) search: mpsc::UnboundedSender<String>,
    pub(crate) library: mpsc::UnboundedSender<LibraryRequest>,
    pub(crate) artist: mpsc::UnboundedSender<ArtistRequest>,
    pub(crate) session: mpsc::UnboundedSender<SessionRequest>,
    pub(crate) state: watch::Receiver<AppState>,
    pub(crate) bus: EventBus,
    pub(crate) suggests: bool,
    pub(crate) clear_api_cache: Option<ClearHook>,
    /// Volume to unmute to: on this computer, and on the other device that plays.
    pub(crate) mute_volume: Arc<Mutex<[Option<f32>; 2]>>,
}

impl AppHandle {
    // --- stanje ---

    /// Prijava na promene stanja (UI most čita odavde).
    pub fn subscribe(&self) -> watch::Receiver<AppState> {
        self.state.clone()
    }

    /// Kopija trenutnog stanja.
    pub fn state(&self) -> AppState {
        self.state.borrow().clone()
    }

    /// Whether there is a source of suggested songs.
    pub fn can_suggest(&self) -> bool {
        self.suggests
    }

    // --- puštanje ---

    /// Pušta listu pesama od `start`; metapodaci se koriste za gapless i smart shuffle.
    pub fn play(&self, tracks: &[Track], start: usize, context: PlayContext) {
        self.bus.publish(Action::TracksKnown(tracks.to_vec()));
        let tracks = tracks.iter().map(QueueItem::from).collect();
        self.cmd(PlayerCommand::PlayTracks {
            tracks,
            start,
            context,
        });
    }

    /// Plays a list from its beginning: the first song, or any with shuffle on. Songs
    /// that cannot be played are left out.
    pub fn play_from_start(&self, tracks: &[Track], context: PlayContext) {
        let tracks: Vec<Track> = tracks.iter().filter(|t| t.playable).cloned().collect();
        if tracks.is_empty() {
            return;
        }
        let items = tracks.iter().map(QueueItem::from).collect();
        self.bus.publish(Action::TracksKnown(tracks));
        self.cmd(PlayerCommand::PlayFromStart {
            tracks: items,
            context,
        });
    }

    /// Pušta pesme samo po ID-ju.
    pub fn play_ids(&self, ids: Vec<TrackId>, start: usize) {
        let tracks = ids.into_iter().map(QueueItem::new).collect();
        self.cmd(PlayerCommand::PlayTracks {
            tracks,
            start,
            context: PlayContext::None,
        });
    }

    pub fn toggle_pause(&self) {
        self.cmd(PlayerCommand::TogglePause);
    }

    pub fn pause(&self) {
        self.cmd(PlayerCommand::Pause);
    }

    pub fn resume(&self) {
        self.cmd(PlayerCommand::Resume);
    }

    pub fn stop(&self) {
        self.cmd(PlayerCommand::Stop);
    }

    pub fn next(&self) {
        self.cmd(PlayerCommand::Next);
    }

    /// Skok na pesmu iz reda.
    pub fn skip_to(&self, id: TrackId) {
        self.cmd(PlayerCommand::SkipTo(id));
    }

    pub fn previous(&self) {
        self.cmd(PlayerCommand::Previous);
    }

    pub fn seek(&self, pos: Duration) {
        self.cmd(PlayerCommand::Seek(pos));
    }

    /// Pomeraj od trenutne pozicije (← / →).
    pub fn seek_by(&self, delta: Duration, forward: bool) {
        let pos = self.state.borrow().playback.position;
        let target = if forward {
            pos + delta
        } else {
            pos.saturating_sub(delta)
        };
        self.seek(target);
    }

    /// Goes back to a played track: `back` counts from the last one (1).
    pub fn back_to(&self, back: usize, track_id: TrackId) {
        self.cmd(PlayerCommand::BackTo { back, track_id });
    }

    pub fn set_volume(&self, volume: f32) {
        self.cmd(PlayerCommand::SetVolume(volume));
    }

    /// Remembers the volume for unmuting, before a mute or a drag of the slider that may
    /// end at zero. `false` = it is silent already and what was remembered stays.
    pub fn keep_volume(&self) -> bool {
        let volume = self.state.borrow().playback.volume;
        if volume > 0.0 {
            self.with_mute_volume(|v| *v = Some(volume));
        }
        volume > 0.0
    }

    /// Utišava ili vraća prethodnu jačinu zvuka. Deljeno je između glavnog UI-ja
    /// i status/tray menija, da oba mesta imaju isto ponašanje.
    pub fn toggle_mute(&self) {
        if self.keep_volume() {
            self.set_volume(0.0);
        } else {
            let previous = self.with_mute_volume(Option::take).unwrap_or(0.7);
            self.set_volume(previous);
        }
    }

    /// Of the place where the music plays now.
    fn with_mute_volume<R>(&self, f: impl FnOnce(&mut Option<f32>) -> R) -> R {
        let place = usize::from(self.state.borrow().plays_elsewhere());
        let mut volumes = self.mute_volume.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut volumes[place])
    }

    pub fn set_shuffle(&self, mode: ShuffleMode) {
        self.cmd(PlayerCommand::SetShuffle(mode));
    }

    /// Shuffles what plays next; smart shuffle stays if it is already on.
    pub fn shuffle_on(&self) {
        if !self.state.borrow().playback.shuffle.is_on() {
            self.set_shuffle(ShuffleMode::On);
        }
    }

    /// Off → on → smart → off.
    pub fn cycle_shuffle(&self) {
        let mode = self.state.borrow().playback.shuffle;
        let next = mode.cycle(self.can_suggest());
        if next == ShuffleMode::Smart {
            let text = duckify_i18n::t("notice.smart_shuffle_on");
            self.bus.publish(Action::Toast(text));
        }
        self.set_shuffle(next);
    }

    /// The song suggested by smart shuffle was added to the list that plays.
    pub fn keep_suggested(&self, id: TrackId) {
        self.cmd(PlayerCommand::KeepMixedIn(id));
    }

    pub fn set_repeat(&self, mode: RepeatMode) {
        self.cmd(PlayerCommand::SetRepeat(mode));
    }

    pub fn cycle_repeat(&self) {
        let mode = self.state.borrow().playback.repeat;
        self.set_repeat(mode.cycle());
    }

    pub fn enqueue(&self, tracks: &[Track]) {
        self.bus.publish(Action::TracksKnown(tracks.to_vec()));
        self.cmd(PlayerCommand::Enqueue(
            tracks.iter().map(QueueItem::from).collect(),
        ));
    }

    pub fn play_next(&self, tracks: &[Track]) {
        self.bus.publish(Action::TracksKnown(tracks.to_vec()));
        self.cmd(PlayerCommand::PlayNext(
            tracks.iter().map(QueueItem::from).collect(),
        ));
    }

    pub fn clear_queue(&self) {
        self.cmd(PlayerCommand::ClearQueue);
    }

    pub fn remove_from_queue(&self, location: QueueLocation) {
        self.cmd(PlayerCommand::RemoveFromQueue(location));
    }

    // --- pretraga i biblioteka ---

    /// Pretraga sa debounce-om; prazan upit briše rezultate.
    pub fn search(&self, query: impl Into<String>) {
        let _ = self.search.send(query.into());
    }

    pub fn load_playlists(&self) {
        self.lib(LibraryRequest::LoadPlaylists);
    }

    pub fn open_playlist(&self, id: PlaylistId) {
        self.lib(LibraryRequest::OpenPlaylist(id));
    }

    pub fn open_album(&self, id: AlbumId) {
        self.lib(LibraryRequest::OpenAlbum(id));
    }

    pub fn open_artist(&self, id: ArtistId) {
        let _ = self.artist.send(ArtistRequest::Open(id));
    }

    /// More songs of the open artist; ignored while they are loading.
    pub fn more_artist_songs(&self) {
        let _ = self.artist.send(ArtistRequest::MoreSongs);
    }

    /// Next page of the open artist's albums; ignored while one is loading.
    pub fn more_artist_albums(&self) {
        let _ = self.artist.send(ArtistRequest::MoreAlbums);
    }

    pub fn open_saved_tracks(&self) {
        self.lib(LibraryRequest::OpenSaved);
    }

    /// Next page of the open list; ignored while one is loading or when complete.
    pub fn load_more(&self, source: crate::store::ListSource) {
        self.lib(LibraryRequest::LoadMore(source));
    }

    /// Shows a message to the user.
    pub fn notice(&self, message: String) {
        self.bus.publish(crate::store::Action::Notice(message));
    }

    /// Reads the account's Spotify Connect devices.
    pub fn load_devices(&self) {
        self.lib(LibraryRequest::LoadDevices);
    }

    /// Moves playback to a Connect device: pauses here and continues the current
    /// track at the same position there, followed by what is next in the queue.
    pub fn play_on_device(&self, device: String) {
        let s = self.state();
        if s.plays_elsewhere() {
            // From one device to another, with the queue it has there.
            self.lib(LibraryRequest::PlayOn {
                device,
                tracks: Vec::new(),
                position: Duration::ZERO,
            });
            return;
        }
        let track = s.playback.track.clone();
        let tracks = track.map_or_else(Vec::new, |t| s.queue_from(t));
        let position = s.playback.position;
        self.pause();
        if !tracks.is_empty() {
            self.cmd(PlayerCommand::SentElsewhere(tracks.clone()));
        }
        self.lib(LibraryRequest::PlayOn {
            device,
            tracks,
            position,
        });
    }

    /// Forgets cached lists and artists (memory and disk); they are fetched again when opened.
    pub fn clear_list_cache(&self) {
        self.lib(LibraryRequest::ClearCache);
        let _ = self.artist.send(ArtistRequest::ClearCache);
    }

    /// For when no window is open: lets go of everything that was only shown, except the
    /// page `kept`, which has to be opened again before it can load more. The queue and
    /// what is on disk stay, so lists open again without a request.
    pub fn free_memory(&self, kept: Option<KeptPage>) {
        let (list, artist) = match kept.clone() {
            Some(KeptPage::List(source)) => (Some(source), None),
            Some(KeptPage::Artist(id)) => (None, Some(id)),
            Some(KeptPage::Search) | None => (None, None),
        };
        self.bus.publish(Action::ScreensClosed(kept));
        self.lib(LibraryRequest::FreeMemory(list));
        let _ = self.artist.send(ArtistRequest::FreeMemory(artist));
        if let Some(clear) = &self.clear_api_cache {
            clear();
        }
    }

    pub fn save_tracks(&self, ids: Vec<TrackId>) {
        self.lib(LibraryRequest::Save(ids));
    }

    pub fn unsave_tracks(&self, ids: Vec<TrackId>) {
        self.lib(LibraryRequest::Unsave(ids));
    }

    pub fn add_to_playlist(&self, playlist: PlaylistId, tracks: Vec<TrackId>) {
        self.lib(LibraryRequest::AddToPlaylist { playlist, tracks });
    }

    /// Creates a private playlist named `name` and adds `tracks` to it.
    pub fn create_playlist(&self, name: String, tracks: Vec<TrackId>) {
        self.lib(LibraryRequest::CreatePlaylist { name, tracks });
    }

    pub fn delete_playlist(&self, playlist: PlaylistId) {
        self.lib(LibraryRequest::DeletePlaylist(playlist));
    }

    pub fn remove_from_playlist(&self, playlist: PlaylistId, tracks: Vec<TrackId>) {
        self.lib(LibraryRequest::RemoveFromPlaylist { playlist, tracks });
    }

    // --- sesija ---

    pub fn login(&self) {
        let _ = self.session.send(SessionRequest::Login);
    }

    /// Stops the login in progress.
    pub fn cancel_login(&self) {
        let _ = self.session.send(SessionRequest::CancelLogin);
    }

    /// Opens the login page again while the login waits for it.
    pub fn reopen_browser(&self) {
        let _ = self.session.send(SessionRequest::ReopenBrowser);
    }

    /// Also stops playback and forgets the account's lists and queue.
    pub fn logout(&self) {
        let _ = self.session.send(SessionRequest::Logout);
    }

    pub fn dismiss_notice(&self, id: u64) {
        self.bus.publish(Action::DismissNotice(id));
    }

    fn cmd(&self, c: PlayerCommand) {
        let _ = self.player.send(c);
    }

    fn lib(&self, r: LibraryRequest) {
        let _ = self.library.send(r);
    }
}
