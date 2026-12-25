//! `ShellVm`: GPUI Entity koji drži poslednji `AppState` i UI stanje (ruta, panel reda,
//! omiljene, šema). Jedan most task sluša `watch::Receiver<AppState>` i javlja promene.

use crate::cover_colors::CoverColors;
use crate::vm::{
    AuthAction, AuthDialog, AuthDialogVm, EqMatch, EqNameProblem, EqProfiles, History,
    LibraryLayout, PlayerChoiceVm, Route, SetupAction, SetupDialogVm, SoloistSetup, UpdateAction,
    UpdateDialogVm, UpdatePrompt,
};
use crate::{EngineStatus, UpdateStatus};
use duckify_app::{AppHandle, AppState, PlayContext, PlaybackStatus, QueueLocation, SessionStatus};
use duckify_components::{TextField, TextFieldEvent};
use duckify_domain::ports::OutputSelector;
use duckify_domain::{AuthError, PlaylistId, Track, TrackId};
use duckify_theme::{AccentPalette, Appearance, Theme};
use gpui::{
    AppContext, ClipboardItem, Context, Entity, Focusable, Pixels, Point, Subscription, Task,
    Window,
};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// Korak za ← / →.
pub const SEEK_STEP: Duration = Duration::from_secs(5);

pub struct ShellVm {
    app: AppHandle,
    state: AppState,
    history: History,
    queue_open: bool,
    /// Fresh for every opening of the queue, so it opens at what comes next.
    queue_scroll: crate::ui::queue_scroll::QueueScroll,
    /// Side panels covered by the currently open panel, newest last.
    side_panel_stack: Vec<SidePanel>,
    /// Language dropdown in Settings is open.
    lang_menu_open: bool,
    palette_menu_open: bool,
    normalization_menu_open: bool,
    /// Device picker above the volume is open, with the list read when opened.
    devices: Option<DevicesMenu>,
    /// Name of the other device that plays. Kept while the device list is read again.
    playing_on: Option<String>,
    /// Library folders (kept on this computer).
    layout: LibraryLayout,
    layout_path: Option<std::path::PathBuf>,
    /// Folder whose name is being edited in the sidebar.
    renaming: Option<u64>,
    /// Open context or create menu.
    menu: Option<Menu>,
    /// Lyrics fetched this run, per song.
    lyrics: std::collections::HashMap<TrackId, LyricsState>,
    /// Lyrics fill the whole window (sidebar and panels hidden).
    lyrics_full: bool,
    /// Pending write of equalizer settings (replaced on every change).
    eq_save: Option<Task<()>>,
    eq_transition_id: u64,
    /// An equalizer profile is being named.
    eq_naming: Option<EqNaming>,
    cache_bytes: Option<u64>,
    /// The cache is being deleted right now.
    clearing_cache: bool,
    /// Mouse is over the collapsed volume in the bottom bar (the slider shows).
    volume_hover: bool,
    /// The volume slider is being dragged (it stays open until the button is let go).
    volume_drag: bool,
    /// Volume opening/closing animation: openness when it started, and when.
    volume_anim: (f32, Instant),
    /// List to start playing as soon as its tracks arrive (play button on a home card).
    play_when_loaded: Option<Route>,
    /// Open login or logout dialog.
    auth_dialog: Option<AuthDialog>,
    /// The login link was just copied (its button says so).
    link_copied: bool,
    /// This login sent the user to the browser, so its end brings the window back.
    from_browser: bool,
    setup: SoloistSetup,
    /// Runs while Soloist waits to be paired, until the user is asked to do it.
    setup_wait: Option<Task<()>>,
    /// When Settings was opened from the setup guide (its Soloist section is marked).
    setup_marked: Option<Instant>,
    update: UpdatePrompt,
    pub(crate) cover_colors: CoverColors,
    _engine: Subscription,
    _covers: Subscription,
    _bridge: Task<()>,
}

/// Length of the volume slider's open/close animation.
const VOLUME_ANIM_SECS: f32 = 0.2;

/// Soloist may say "not paired" for a moment before it reads who it is paired with.
const PAIR_WAIT: Duration = Duration::from_secs(2);

/// Name of an equalizer profile being typed, until it is saved.
pub struct EqNaming {
    /// The profile that gets another name; `None` = the bands become a new one.
    renamed: Option<String>,
    pub field: Entity<TextField>,
    pub problem: Option<String>,
    _sub: Subscription,
}

/// Lyrics of one song.
#[derive(Clone, Debug, PartialEq)]
pub enum LyricsState {
    Loading,
    Ready(duckify_lyrics::Lyrics),
    /// LRCLIB does not know the song.
    Missing,
    Failed(String),
}

/// A popup menu and where it opened (window coordinates).
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub kind: MenuKind,
    pub position: Point<Pixels>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    /// "+" in the library: new playlist or folder.
    Create,
    Playlist(PlaylistId),
    /// "Delete playlist?" asked in place of the playlist menu.
    DeletePlaylist(PlaylistId),
    Folder(u64),
    /// One of the user's equalizer profiles, by name.
    EqProfile(String),
    /// "Delete profile?" asked in place of its menu.
    DeleteEqProfile(String),
    Track {
        track: Box<Track>,
        /// The playlist the row belongs to (offers "Remove from this playlist").
        from_playlist: Option<PlaylistId>,
        /// The queue position, if this track came from the queue panel.
        queue_location: Option<QueueLocation>,
        /// Showing the playlist picker of "Add to playlist".
        picking: bool,
    },
    /// A queue item whose metadata is not loaded; it can still be removed.
    QueueTrack {
        location: QueueLocation,
    },
}

/// Local outputs as last read from the system.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevicesMenu {
    pub outputs: Vec<String>,
    /// The system default output. Not the device of the stream: a switch happens in
    /// the background, so right after a choice that is still the previous one.
    pub system_default: Option<String>,
    /// The user's choice (`None` = system default).
    pub selected: Option<String>,
    /// Spotify Connect devices on the account (filled from app state at render).
    pub connect: duckify_app::Loadable<Vec<duckify_domain::ConnectDevice>>,
    /// Duckify is playing (filled from app state at render).
    pub playing: bool,
    /// Another device of the account plays (filled from app state at render).
    pub elsewhere: bool,
    /// Local outputs can be switched (false in demo mode).
    pub local: bool,
    pub tab: DevicesTab,
}

impl DevicesMenu {
    fn read(o: &dyn OutputSelector, tab: DevicesTab) -> Self {
        let menu = Self {
            outputs: o.devices(),
            system_default: o.system_default(),
            selected: o.selected(),
            connect: duckify_app::Loadable::Loading,
            playing: false,
            elsewhere: false,
            local: true,
            tab,
        };
        tracing::info!(
            target: "audio_devices",
            devices = ?menu.outputs,
            current = ?o.current(),
            system_default = ?menu.system_default,
            selected = ?menu.selected,
            "devices panel read"
        );
        menu
    }

    /// The device under "System default", while that is the choice.
    pub fn default_detail(&self) -> Option<String> {
        self.system_default
            .clone()
            .filter(|_| self.selected.is_none())
    }

    /// The other device that plays, once the account's devices are known.
    pub fn active_elsewhere(&self) -> Option<&str> {
        self.connect
            .loaded()
            .filter(|_| self.elsewhere)
            .and_then(|d| active_name(d))
    }
}

/// The device that plays, other than Duckify's own.
fn active_name(devices: &[duckify_domain::ConnectDevice]) -> Option<&str> {
    let active = devices.iter().find(|d| d.active && !d.own)?;
    Some(active.name.as_str()).filter(|n| !n.is_empty())
}

/// Name of the other device that plays; `last` stands until the list is read again.
fn playing_on(s: &AppState, last: Option<String>) -> Option<String> {
    if !s.plays_elsewhere() {
        return None;
    }
    match s.library.connect.loaded() {
        Some(devices) => active_name(devices).map(String::from),
        None => last,
    }
}

/// A panel that can be restored after another side panel is closed.
#[derive(Clone, Debug)]
enum SidePanel {
    Queue,
    Devices(DevicesMenu),
}

/// The two tabs of the devices panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DevicesTab {
    /// Speakers and headphones on this computer.
    #[default]
    Local,
    /// The account's other devices (phone, watch, speakers).
    Connect,
}

impl DevicesTab {
    /// The tab the panel opens on: the one with the device that plays.
    fn opening(elsewhere: bool) -> Self {
        if elsewhere {
            Self::Connect
        } else {
            Self::Local
        }
    }
}

/// Koliko dugo poruka stoji pre nego što se sama skloni.
const NOTICE_TTL: std::time::Duration = std::time::Duration::from_secs(6);
/// Short confirmations leave sooner.
const TOAST_TTL: std::time::Duration = std::time::Duration::from_millis(2500);

/// Bytes of all files in a folder and its subfolders.
fn dir_size(path: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };

    entries
        .filter_map(Result::ok)
        .map(|entry| {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| meta.len()),
                Ok(kind) if kind.is_dir() => dir_size(&path),
                _ => 0,
            }
        })
        .sum()
}

fn eq_not_saved(error: String) -> String {
    duckify_i18n::tf("eq.not_saved", &[("error", &error)])
}

impl ShellVm {
    /// `history`: from the window closed before, to go on with its page.
    pub fn new(app: AppHandle, history: Option<History>, cx: &mut Context<Self>) -> Self {
        let mut rx = app.subscribe();
        let state = rx.borrow_and_update().clone();
        let bridge = cx.spawn(async move |this, cx| {
            while rx.changed().await.is_ok() {
                let next = rx.borrow_and_update().clone();
                let alive = this.update(cx, |vm, cx| {
                    vm.apply(next, cx);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        // Before the login ends there is nothing to ask with; the login itself loads them.
        if matches!(state.session, SessionStatus::LoggedIn(_)) {
            app.load_playlists();
        }
        let auth_dialog = AuthDialog::for_status(&state.session);
        let layout_path = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.library_layout.clone());
        let layout = layout_path
            .as_deref()
            .map(LibraryLayout::load)
            .unwrap_or_default();
        let mut vm = Self {
            layout,
            layout_path,
            renaming: None,
            menu: None,
            lyrics: std::collections::HashMap::new(),
            lyrics_full: false,
            eq_save: None,
            eq_transition_id: 0,
            eq_naming: None,
            cache_bytes: None,
            clearing_cache: false,
            volume_hover: false,
            volume_drag: false,
            volume_anim: (0.0, Instant::now()),
            app,
            state: AppState::default(),
            history: History::default(),
            queue_open: true,
            queue_scroll: Default::default(),
            side_panel_stack: Vec::new(),
            lang_menu_open: false,
            palette_menu_open: false,
            normalization_menu_open: false,
            devices: None,
            playing_on: None,
            play_when_loaded: None,
            auth_dialog,
            link_copied: false,
            from_browser: auth_dialog == Some(AuthDialog::Browser),
            setup: SoloistSetup::default(),
            setup_wait: None,
            setup_marked: None,
            update: UpdatePrompt::default(),
            cover_colors: CoverColors::default(),
            _engine: cx.observe_global::<crate::Hooks>(Self::follow_setup),
            _covers: cx.observe_global::<crate::Covers>(Self::sync_cover_colors),
            _bridge: bridge,
        };
        // Kao i svako sledeće stanje: i zatečene poruke moraju da se sklone.
        vm.apply(state, cx);
        vm.follow_setup(cx);
        let logged_in = matches!(vm.state.session, SessionStatus::LoggedIn(_));
        if let Some(history) = history.filter(|_| logged_in) {
            vm.history = history;
            // The page may still be in the state, but only opening it loads more of it.
            vm.enter_current(cx);
        }
        vm
    }

    fn apply(&mut self, state: AppState, cx: &mut Context<Self>) {
        // Nove poruke se same sklanjaju posle nekoliko sekundi.
        let newest = self.state.notice_seq;
        for n in state.notices.iter().filter(|n| n.id > newest) {
            let (app, id) = (self.app.clone(), n.id);
            let ttl = if n.brief { TOAST_TTL } else { NOTICE_TTL };
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(ttl).await;
                app.dismiss_notice(id);
            })
            .detach();
        }
        if self.state.session != state.session {
            self.session_changed(&state.session, cx);
        }
        let output_changed = self.state.playback.device != state.playback.device;
        self.state = state;
        self.playing_on = playing_on(&self.state, self.playing_on.take());
        if output_changed && self.devices.is_some() {
            self.devices = Some(self.read_outputs(cx));
        }
        self.ensure_lyrics(cx);
        self.sync_cover_colors(cx);
        self.try_pending_play();
    }

    // --- login and logout ---

    fn session_changed(&mut self, s: &SessionStatus, cx: &mut Context<Self>) {
        self.auth_dialog = AuthDialog::for_status(s);
        self.link_copied = false;
        match s {
            SessionStatus::LoggingIn(Some(_)) => self.from_browser = true,
            // Between the browser and the end of the login.
            SessionStatus::LoggingIn(None) => {}
            s => {
                let back = match s {
                    SessionStatus::LoggedIn(_) => true,
                    // Nobody is at the browser any more: do not steal the focus.
                    SessionStatus::Failed(e) => *e != AuthError::TimedOut,
                    _ => false,
                };
                if std::mem::take(&mut self.from_browser) && back {
                    cx.activate(true);
                }
            }
        }
    }

    pub fn auth_dialog(&self) -> Option<AuthDialogVm> {
        AuthDialogVm::from_state(self.auth_dialog?, &self.state, self.link_copied)
    }

    pub fn ask_logout(&mut self, cx: &mut Context<Self>) {
        self.auth_dialog = Some(AuthDialog::ConfirmLogout);
        cx.notify();
    }

    /// A button of the login or logout dialog.
    pub fn auth_action(&mut self, action: AuthAction, cx: &mut Context<Self>) {
        match action {
            // These change the session, and that changes the dialog.
            AuthAction::Login => self.app.login(),
            AuthAction::CancelLogin => self.app.cancel_login(),
            AuthAction::ReopenBrowser => self.app.reopen_browser(),
            AuthAction::Logout => self.app.logout(),
            AuthAction::CopyLink(url) => {
                cx.write_to_clipboard(ClipboardItem::new_string(url));
                self.link_copied = true;
            }
            AuthAction::Close => self.auth_dialog = None,
        }
        cx.notify();
    }

    // --- setup of Soloist ---

    fn engine_hook(cx: &Context<Self>) -> Option<std::sync::Arc<dyn crate::EngineHook>> {
        cx.try_global::<crate::Hooks>()
            .and_then(|h| h.engine.clone())
    }

    /// Soloist's status may have changed.
    fn follow_setup(&mut self, cx: &mut Context<Self>) {
        let Some(status) = Self::engine_hook(cx).and_then(|e| e.status()) else {
            return;
        };
        if self.setup.status(&status) {
            cx.activate(true);
        }
        if !matches!(status, EngineStatus::Pairing(_)) {
            self.setup_wait = None;
        } else if self.setup_wait.is_none() {
            self.setup_wait = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PAIR_WAIT).await;
                let _ = this.update(cx, |vm, cx| {
                    if let Some(EngineStatus::Pairing(name)) =
                        Self::engine_hook(cx).and_then(|e| e.status())
                    {
                        vm.setup.still_pairing(&name);
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }

    /// The login dialog goes first.
    pub fn setup_dialog(&self) -> Option<SetupDialogVm> {
        if self.auth_dialog().is_some() {
            return None;
        }
        self.setup.dialog().map(SetupDialogVm::from)
    }

    /// Restarts for another player; first says so if Soloist is still to be set up.
    pub fn restart_for_engine(&mut self, cx: &mut Context<Self>) {
        if Self::engine_hook(cx).is_some_and(|e| e.selected() && !e.key_saved()) {
            self.setup.ask_restart();
            cx.notify();
        } else {
            cx.restart();
        }
    }

    /// A button of the setup dialog.
    pub fn setup_action(&mut self, action: SetupAction, cx: &mut Context<Self>) {
        match action {
            SetupAction::Restart => cx.restart(),
            // The dialog stays with its instructions until Soloist is paired.
            SetupAction::OpenSpotify => Self::open_spotify(cx),
            SetupAction::OpenSettings => {
                self.setup.close();
                self.setup_marked = Some(Instant::now());
                self.navigate(Route::Settings, cx);
            }
            SetupAction::Close => self.setup.close(),
        }
        cx.notify();
    }

    fn open_spotify(cx: &mut Context<Self>) {
        // Another player may have taken over `spotify:` links, and only Spotify can pair.
        #[cfg(target_os = "macos")]
        cx.spawn(async move |_, cx| {
            let open = || {
                std::process::Command::new("/usr/bin/open")
                    .args(["-b", "com.spotify.client"])
                    .status()
                    .is_ok_and(|s| s.success())
            };
            let opened = cx.background_executor().spawn(async move { open() }).await;
            if !opened {
                cx.update(|cx| cx.open_url("spotify:"));
            }
        })
        .detach();
        #[cfg(not(target_os = "macos"))]
        cx.open_url("spotify:");
    }

    // --- choice of the player on the first start ---

    /// Asked after the login. An update under way goes first: it ends in a restart.
    pub fn player_choice(&self, cx: &gpui::App) -> Option<PlayerChoiceVm> {
        let engine = cx.try_global::<crate::Hooks>()?.engine.clone()?;
        let updating = Self::update_hook(cx).is_some_and(|u| {
            matches!(
                u.status(),
                UpdateStatus::Downloading(..)
                    | UpdateStatus::Installing(_)
                    | UpdateStatus::Installed
            )
        });
        let due = engine.undecided()
            && matches!(self.state.session, SessionStatus::LoggedIn(_))
            && self.auth_dialog().is_none()
            && self.setup_dialog().is_none()
            && !updating;
        due.then(|| PlayerChoiceVm::new(engine.captures_audio()))
    }

    /// The answer. Soloist needs a restart, and its setup guide goes on after it.
    pub fn choose_player(&mut self, soloist: bool, cx: &mut Context<Self>) {
        if let Some(engine) = Self::engine_hook(cx) {
            engine.select(soloist);
            if soloist {
                cx.restart();
            }
        }
        cx.notify();
    }

    // --- new version of Duckify ---

    fn update_hook(cx: &gpui::App) -> Option<std::sync::Arc<dyn crate::UpdateHook>> {
        cx.try_global::<crate::Hooks>()
            .and_then(|h| h.updates.clone())
    }

    /// The other dialogs go first.
    pub fn update_dialog(&self, cx: &gpui::App) -> Option<UpdateDialogVm> {
        if self.auth_dialog().is_some()
            || self.setup_dialog().is_some()
            || self.player_choice(cx).is_some()
        {
            return None;
        }
        self.update.dialog(&Self::update_hook(cx)?.status())
    }

    /// A button of the dialog about the new version.
    pub fn update_action(&mut self, action: UpdateAction, cx: &mut Context<Self>) {
        let Some(updates) = Self::update_hook(cx) else {
            return;
        };
        let status = updates.status();
        match action {
            UpdateAction::Install => updates.install(),
            UpdateAction::CancelDownload => {
                updates.cancel();
                self.update.close(&updates.status());
            }
            UpdateAction::OpenPage => {
                if let UpdateStatus::Available(v) | UpdateStatus::Failed(v) = &status {
                    cx.open_url(&v.page);
                }
                self.update.close(&status);
            }
            UpdateAction::Close => self.update.close(&status),
        }
        cx.notify();
    }

    /// Asks again about a version whose dialog was closed.
    pub fn show_update(&mut self, cx: &mut Context<Self>) {
        self.update.open();
        cx.notify();
    }

    pub fn setup_marked(&self) -> Option<Instant> {
        self.setup_marked
    }

    /// Opens a list and plays it from the first playable track once it loads.
    pub fn open_and_play(&mut self, route: Route, cx: &mut Context<Self>) {
        self.play_when_loaded = Some(route.clone());
        self.navigate(route, cx);
        self.try_pending_play();
    }

    fn try_pending_play(&mut self) {
        let Some(route) = self.play_when_loaded.clone() else {
            return;
        };
        if self.history.current() != &route {
            self.play_when_loaded = None;
            return;
        }
        let Some(open) = self.state.library.open.as_ref() else {
            return;
        };
        let context = match (&route, &open.source) {
            (Route::Playlist(a), duckify_app::ListSource::Playlist(b)) if a == b => {
                PlayContext::Playlist(a.clone())
            }
            (Route::Saved, duckify_app::ListSource::Saved) => PlayContext::SavedTracks,
            // Still showing the previous list.
            _ => return,
        };
        if open.tracks.is_empty() && open.error.is_none() && !open.complete {
            return;
        }
        self.play_when_loaded = None;
        self.play_from_start(&open.tracks, context);
    }

    // --- čitanje ---

    pub fn app(&self) -> &AppHandle {
        &self.app
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    pub fn route(&self) -> &Route {
        self.history.current()
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// Omiljene pesme; izvor istine je stanje aplikacije (server + izmene).
    pub fn liked(&self) -> &HashSet<TrackId> {
        &self.state.library.liked
    }

    pub fn queue_open(&self) -> bool {
        self.queue_open
    }

    pub fn queue_scroll(&self) -> &crate::ui::queue_scroll::QueueScroll {
        &self.queue_scroll
    }

    // --- navigacija ---

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.history.push(route) {
            self.enter_current(cx);
            cx.notify();
        }
    }

    /// A name was clicked somewhere on screen: its page opens, also from a menu or
    /// from the lyrics that fill the window.
    pub fn follow(&mut self, route: Route, cx: &mut Context<Self>) {
        self.menu = None;
        self.navigate(route, cx);
        cx.notify();
    }

    // --- equalizer ---

    fn eq_hook(cx: &Context<Self>) -> Option<std::sync::Arc<dyn crate::EqualizerHook>> {
        cx.try_global::<crate::Hooks>()
            .and_then(|h| h.equalizer.clone())
    }

    pub fn set_eq_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(eq) = Self::eq_hook(cx) {
            if eq.enabled() != on {
                self.eq_transition_id = self.eq_transition_id.wrapping_add(1);
                self.eq_naming = None;
            }
            eq.set_enabled(on);
        }
        cx.notify();
    }

    pub fn eq_transition_id(&self) -> u64 {
        self.eq_transition_id
    }

    /// Sets bands; written to disk once changes stop for a moment.
    pub fn set_eq_gains(&mut self, gains: &[(usize, f32)], cx: &mut Context<Self>) {
        let Some(eq) = Self::eq_hook(cx) else {
            return;
        };
        for &(band, db) in gains {
            eq.set_gain(band, db);
        }
        self.eq_save = Some(cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            eq.save();
        }));
        cx.notify();
    }

    /// Applies a profile and turns the equalizer on.
    pub fn pick_eq(&mut self, profile: &EqMatch, cx: &mut Context<Self>) {
        let Some(eq) = Self::eq_hook(cx) else {
            return;
        };
        let (gains, own) = match profile {
            EqMatch::Preset(i) => (crate::vm::EQ_PRESETS[*i].1.to_vec(), None),
            EqMatch::Own(name) => match eq.profiles().get(name) {
                Some(p) => (p.gains.clone(), Some(name.clone())),
                None => return,
            },
        };
        self.eq_naming = None;
        eq.select_profile(own);
        let gains: Vec<_> = gains.into_iter().enumerate().collect();
        self.set_eq_gains(&gains, cx);
        self.set_eq_enabled(true, cx);
    }

    pub fn eq_naming(&self) -> Option<&EqNaming> {
        self.eq_naming.as_ref()
    }

    /// Asks for the name of a new profile, or another one for `renamed`.
    pub fn start_eq_name(
        &mut self,
        renamed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        let field = cx.new(|cx| {
            let mut f = TextField::new(cx, duckify_i18n::t("eq.name_hint")).without_icon();
            f.set_text(renamed.clone().unwrap_or_default(), cx);
            f
        });
        let sub = cx.subscribe(&field, |vm, _, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Changed(_) => {
                if let Some(n) = &mut vm.eq_naming {
                    n.problem = None;
                }
                cx.notify();
            }
            TextFieldEvent::Submitted(_) => vm.finish_eq_name(cx),
        });
        field.read(cx).focus_handle(cx).focus(window, cx);
        self.eq_naming = Some(EqNaming {
            renamed,
            field,
            problem: None,
            _sub: sub,
        });
        cx.notify();
    }

    pub fn cancel_eq_name(&mut self, cx: &mut Context<Self>) {
        self.eq_naming = None;
        cx.notify();
    }

    /// Saves the typed name; if that is not possible, says why and keeps the field.
    pub fn finish_eq_name(&mut self, cx: &mut Context<Self>) {
        let (Some(eq), Some(naming)) = (Self::eq_hook(cx), &mut self.eq_naming) else {
            return;
        };
        let name = naming.field.read(cx).text().to_string();
        let mut profiles = eq.profiles();
        let named = match &naming.renamed {
            Some(old) => profiles.rename(old, &name),
            None => profiles.add(&name, eq.gains()),
        };
        let saved = named
            .map_err(|problem| {
                duckify_i18n::t(match problem {
                    EqNameProblem::Empty => "eq.name_empty",
                    EqNameProblem::Taken => "eq.name_taken",
                })
            })
            .and_then(|()| eq.set_profiles(profiles).map_err(eq_not_saved));
        match saved {
            Ok(()) => self.eq_naming = None,
            Err(problem) => naming.problem = Some(problem),
        }
        cx.notify();
    }

    /// Puts the moved bands into the picked profile.
    pub fn save_eq_changes(&mut self, cx: &mut Context<Self>) {
        self.edit_eq_profiles(cx, |profiles, gains| {
            if let Some(name) = profiles.changed(&gains).map(|p| p.name.clone()) {
                profiles.set_gains(&name, gains);
            }
        });
    }

    /// Turns the open profile menu into the "Delete profile?" question.
    pub fn ask_delete_eq_profile(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(m) = self.menu.as_mut() {
            m.kind = MenuKind::DeleteEqProfile(name);
            cx.notify();
        }
    }

    pub fn delete_eq_profile(&mut self, name: &str, cx: &mut Context<Self>) {
        self.menu = None;
        self.eq_naming = None;
        self.edit_eq_profiles(cx, |profiles, _| profiles.remove(name));
    }

    fn edit_eq_profiles(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut EqProfiles, Vec<f32>),
    ) {
        if let Some(eq) = Self::eq_hook(cx) {
            let mut profiles = eq.profiles();
            edit(&mut profiles, eq.gains());
            if let Err(e) = eq.set_profiles(profiles) {
                self.app.notice(eq_not_saved(e));
            }
        }
        cx.notify();
    }

    // --- lyrics ---

    pub fn lyrics_visible(&self) -> bool {
        self.lyrics_full || *self.route() == Route::Lyrics
    }

    pub fn lyrics_full(&self) -> bool {
        self.lyrics_full
    }

    /// The volume in the bottom bar is open (under the mouse or being dragged).
    pub fn volume_open(&self) -> bool {
        self.volume_hover || self.volume_drag
    }

    /// How far the volume slider is open, 0..=1, eased (animates after hover changes).
    pub fn volume_openness(&self) -> f32 {
        let (from, start) = self.volume_anim;
        let to = if self.volume_open() { 1.0 } else { 0.0 };
        let t = (start.elapsed().as_secs_f32() / VOLUME_ANIM_SECS).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        from + (to - from) * eased
    }

    /// The volume slider is still opening or closing (keep drawing frames).
    pub fn volume_animating(&self) -> bool {
        self.volume_anim.1.elapsed().as_secs_f32() < VOLUME_ANIM_SECS
    }

    fn set_volume_state(&mut self, hover: bool, drag: bool, cx: &mut Context<Self>) {
        let was = self.volume_open();
        let from = self.volume_openness();
        self.volume_hover = hover;
        self.volume_drag = drag;
        if self.volume_open() != was {
            self.volume_anim = (from, Instant::now());
        }
        cx.notify();
    }

    pub fn set_volume_hover(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.volume_hover != on {
            self.set_volume_state(on, self.volume_drag, cx);
        }
    }

    pub fn set_volume_drag(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.volume_drag != on {
            if on {
                self.app.keep_volume();
            }
            self.set_volume_state(self.volume_hover, on, cx);
        }
    }

    /// Lyrics of the playing song, if asked for.
    pub fn current_lyrics(&self) -> Option<&LyricsState> {
        self.state
            .playback
            .track
            .as_ref()
            .and_then(|id| self.lyrics.get(id))
    }

    /// Lyrics button: opens the lyrics view, or goes back from it.
    pub fn toggle_lyrics(&mut self, cx: &mut Context<Self>) {
        if self.lyrics_visible() {
            self.lyrics_full = false;
            if *self.route() == Route::Lyrics {
                self.back(cx);
            }
            cx.notify();
        } else {
            self.navigate(Route::Lyrics, cx);
        }
    }

    pub fn set_lyrics_full(&mut self, full: bool, cx: &mut Context<Self>) {
        self.lyrics_full = full;
        if full {
            self.menu = None;
            self.retry_lyrics();
        }
        self.ensure_lyrics(cx);
        cx.notify();
    }

    /// A failed lookup is tried again when the lyrics are opened again.
    fn retry_lyrics(&mut self) {
        if let Some(id) = &self.state.playback.track {
            if matches!(self.lyrics.get(id), Some(LyricsState::Failed(_))) {
                self.lyrics.remove(id);
            }
        }
    }

    /// Starts fetching the playing song's lyrics when they are shown.
    fn ensure_lyrics(&mut self, cx: &mut Context<Self>) {
        if !self.lyrics_visible() {
            return;
        }
        let Some(track) = self.state.current_track().cloned() else {
            return;
        };
        if self.lyrics.contains_key(&track.id) {
            return;
        }
        let Some(lookup) = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.lyrics.clone())
        else {
            self.lyrics.insert(track.id, LyricsState::Missing);
            return;
        };
        let query = duckify_lyrics::LyricsQuery {
            artist: track
                .artists
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default(),
            title: track.name.clone(),
            album: track.album.as_ref().map(|a| a.name.clone()),
            duration: track.duration,
        };
        let id = track.id.clone();
        self.lyrics.insert(id.clone(), LyricsState::Loading);
        let rx = lookup(query);
        cx.spawn(async move |this, cx| {
            let state = match rx.await {
                Ok(Ok(Some(l))) => LyricsState::Ready(l),
                Ok(Ok(None)) => LyricsState::Missing,
                Ok(Err(e)) => LyricsState::Failed(e),
                Err(_) => LyricsState::Failed("cancelled".into()),
            };
            let _ = this.update(cx, |vm, cx| {
                vm.lyrics.insert(id, state);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.history.back() {
            self.enter_current(cx);
            cx.notify();
        }
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) {
        if self.history.forward() {
            self.enter_current(cx);
            cx.notify();
        }
    }

    /// Učitava podatke za ekran na koji smo upravo stigli.
    fn enter_current(&mut self, cx: &mut Context<Self>) {
        // Lyrics that fill the window would hide the new screen.
        self.lyrics_full = false;
        self.eq_naming = None;
        self.retry_lyrics();
        self.ensure_lyrics(cx);
        match self.history.current() {
            Route::Saved => self.app.open_saved_tracks(),
            Route::Playlist(id) => self.app.open_playlist(id.clone()),
            Route::Album(id) => self.app.open_album(id.clone()),
            Route::Artist(id) => self.app.open_artist(id.clone()),
            Route::Home | Route::Library => {
                if self.state.library.playlists.loaded().is_none() {
                    self.app.load_playlists();
                }
            }
            Route::Settings => self.measure_cache(cx),
            Route::Search
            | Route::SettingsEqualizer
            | Route::SettingsCrossfade
            | Route::SettingsProxy
            | Route::Lyrics => {}
        }
    }

    /// Size of the cache folder for Settings; `None` until it is measured.
    pub fn cache_bytes(&self) -> Option<u64> {
        self.cache_bytes
    }

    /// Thousands of files may have to be read: done in the background.
    fn measure_cache(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.cache_dir.clone())
        else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let size = cx
                .background_executor()
                .spawn(async move { dir_size(&dir) });
            let bytes = size.await;
            let _ = this.update(cx, |vm, cx| {
                vm.cache_bytes = Some(bytes);
                cx.notify();
            });
        })
        .detach();
    }

    /// Toggle the queue, remembering an open devices panel underneath it. Lyrics that
    /// fill the window make room for it.
    pub fn toggle_queue(&mut self, cx: &mut Context<Self>) {
        let hidden = std::mem::take(&mut self.lyrics_full);
        if hidden && self.queue_open {
            cx.notify();
            return;
        }
        if self.queue_open {
            self.restore_side_panel();
            // The output may have changed while the queue covered the panel.
            if self.devices.is_some() {
                self.devices = Some(self.read_outputs(cx));
            }
        } else {
            // Only the panel closed now can lie under this one.
            self.side_panel_stack.clear();
            if let Some(devices) = self.devices.take() {
                self.side_panel_stack.push(SidePanel::Devices(devices));
            }
            self.show_queue();
        }
        cx.notify();
    }

    fn show_queue(&mut self) {
        self.queue_open = true;
        self.queue_scroll = Default::default();
    }

    /// Restore the panel below the active one, or close the side panel area.
    fn restore_side_panel(&mut self) {
        self.queue_open = false;
        self.devices = None;

        match self.side_panel_stack.pop() {
            Some(SidePanel::Queue) => self.show_queue(),
            Some(SidePanel::Devices(devices)) => self.devices = Some(devices),
            None => {}
        }
    }

    // --- radnje ---

    pub fn play(&self, tracks: &[Track], index: usize, context: PlayContext) {
        if tracks.get(index).is_some_and(|t| t.playable) {
            self.app.play(tracks, index, context);
        }
    }

    /// Plays a list from its beginning, or shuffled if shuffle is on.
    pub fn play_from_start(&self, tracks: &[Track], context: PlayContext) {
        self.app.play_from_start(tracks, context);
    }

    pub fn toggle_like(&mut self, id: TrackId, cx: &mut Context<Self>) {
        // Prikaz menja servis (odmah, pa vraća ako server odbije); ovde samo šaljemo.
        if self.liked().contains(&id) {
            self.app.unsave_tracks(vec![id]);
        } else {
            self.app.save_tracks(vec![id]);
        }
        cx.notify();
    }

    /// Clears cached lists, covers and songs (the last two via the app's hook, in the
    /// background); covers reload when shown.
    pub fn clear_cache(&mut self, cx: &mut Context<Self>) {
        if self.clearing_cache {
            return;
        }
        self.app.clear_list_cache();
        let Some(clear) = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.clear_cache.clone())
        else {
            return;
        };
        self.clearing_cache = true;
        self.cache_bytes = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let cleared = cx.background_executor().spawn(async move { clear() });
            if let Err(e) = cleared.await {
                tracing::warn!(error = %e, "cache not cleared");
            }
            let _ = this.update(cx, |vm, cx| {
                vm.clearing_cache = false;
                vm.measure_cache(cx);
                cx.refresh_windows();
            });
        })
        .detach();
    }

    pub fn devices_menu(&self) -> Option<&DevicesMenu> {
        self.devices.as_ref()
    }

    /// Toggle devices, remembering an open queue panel underneath it. Lyrics that fill
    /// the window make room for it.
    pub fn toggle_devices(&mut self, cx: &mut Context<Self>) {
        let hidden = std::mem::take(&mut self.lyrics_full);
        if self.devices.is_some() {
            if !hidden {
                self.restore_side_panel();
            }
            cx.notify();
            return;
        }
        self.side_panel_stack.clear();
        if self.queue_open {
            self.side_panel_stack.push(SidePanel::Queue);
        }
        self.queue_open = false;
        self.app.load_devices();
        self.devices = Some(self.read_outputs(cx));
        cx.notify();
    }

    /// Opens the devices panel on the Connect tab, or moves the open one there.
    pub fn show_connect_devices(&mut self, cx: &mut Context<Self>) {
        if self.devices.is_none() || self.lyrics_full {
            self.toggle_devices(cx);
        }
        if self.devices.as_ref().map(|d| d.tab) != Some(DevicesTab::Connect) {
            self.set_devices_tab(DevicesTab::Connect, cx);
        }
    }

    /// Name of the other device that plays, if it is known.
    pub fn playing_on(&self) -> Option<&str> {
        self.playing_on.as_deref()
    }

    /// Local outputs as the system reports them now.
    fn read_outputs(&self, cx: &Context<Self>) -> DevicesMenu {
        let tab = self.devices.as_ref().map_or_else(
            || DevicesTab::opening(self.state.plays_elsewhere()),
            |d| d.tab,
        );
        let Some(o) = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.outputs.clone())
        else {
            return DevicesMenu {
                tab,
                ..DevicesMenu::default()
            };
        };
        DevicesMenu::read(o.as_ref(), tab)
    }

    pub fn close_devices(&mut self, cx: &mut Context<Self>) {
        if self.devices.is_some() {
            self.restore_side_panel();
            cx.notify();
        }
    }

    pub fn set_devices_tab(&mut self, tab: DevicesTab, cx: &mut Context<Self>) {
        if let Some(d) = self.devices.as_mut() {
            d.tab = tab;
            if tab == DevicesTab::Connect {
                self.app.load_devices();
            }
            cx.notify();
        }
    }

    /// Plays on `device` (`None` = follow the system default); the panel stays open.
    pub fn select_output(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        if let Some(o) = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.outputs.clone())
        {
            o.select(device.clone());
        }
        if self.devices.is_some() {
            let mut fresh = self.read_outputs(cx);
            // The switch happens in the background: show the choice at once.
            fresh.selected = device;
            self.devices = Some(fresh);
        }
        cx.notify();
    }

    /// Continues the current track on a Spotify Connect device.
    pub fn play_on_device(&mut self, id: String, cx: &mut Context<Self>) {
        self.app.play_on_device(id);
        cx.notify();
    }

    /// Duckify's own row in the Connect list: takes over what another device plays,
    /// or continues the paused track. `id` is our own device.
    pub fn play_here(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.state.plays_elsewhere() {
            if let Some(id) = id {
                self.app.play_on_device(id);
            }
        } else if !matches!(
            self.state.playback.status,
            PlaybackStatus::Playing | PlaybackStatus::Loading | PlaybackStatus::Buffering
        ) {
            self.app.resume();
        }
        cx.notify();
    }

    /// Reads the account's Connect devices again.
    pub fn refresh_devices(&mut self, cx: &mut Context<Self>) {
        self.app.load_devices();
        if self.devices.is_some() {
            self.devices = Some(self.read_outputs(cx));
        }
        cx.notify();
    }

    // --- library folders and menus ---

    pub fn layout(&self) -> &LibraryLayout {
        &self.layout
    }

    fn edit_layout(&mut self, f: impl FnOnce(&mut LibraryLayout), cx: &mut Context<Self>) {
        f(&mut self.layout);
        if let Some(p) = &self.layout_path {
            self.layout.save(p);
        }
        cx.notify();
    }

    pub fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    pub fn open_menu(&mut self, kind: MenuKind, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = Some(Menu { kind, position });
        cx.notify();
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// "Add to playlist" in a track menu: shows the playlist picker in place.
    pub fn pick_playlist(&mut self, cx: &mut Context<Self>) {
        if let Some(Menu {
            kind: MenuKind::Track { picking, .. },
            ..
        }) = self.menu.as_mut()
        {
            *picking = !*picking;
            cx.notify();
        }
    }

    pub fn renaming(&self) -> Option<u64> {
        self.renaming
    }

    /// New folder at the top of the library, with its name ready to edit.
    pub fn create_folder(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        let mut id = 0;
        self.edit_layout(
            |l| {
                let name = l.fresh_name(&duckify_i18n::t("sidebar.new_folder"));
                id = l.create_folder(name);
            },
            cx,
        );
        self.renaming = Some(id);
    }

    pub fn start_rename(&mut self, id: u64, cx: &mut Context<Self>) {
        self.menu = None;
        self.renaming = Some(id);
        cx.notify();
    }

    pub fn finish_rename(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if let Some(id) = self.renaming.take() {
            match name {
                Some(n) => self.edit_layout(|l| l.rename(id, &n), cx),
                None => cx.notify(),
            }
        }
    }

    pub fn delete_folder(&mut self, id: u64, cx: &mut Context<Self>) {
        self.menu = None;
        self.edit_layout(|l| l.delete(id), cx);
    }

    pub fn toggle_folder(&mut self, id: u64, cx: &mut Context<Self>) {
        self.edit_layout(|l| l.toggle(id), cx);
    }

    /// Moves a playlist into a folder (`None` = top level).
    pub fn move_playlist(&mut self, id: PlaylistId, folder: Option<u64>, cx: &mut Context<Self>) {
        self.menu = None;
        if self.layout.folder_of(&id) != folder {
            self.edit_layout(|l| l.move_playlist(&id, folder), cx);
        } else {
            cx.notify();
        }
    }

    /// New private playlist named "My Playlist #n", with `tracks` in it.
    pub fn create_playlist(&mut self, tracks: Vec<TrackId>, cx: &mut Context<Self>) {
        self.menu = None;
        let n = self.state.library.playlists.loaded().map_or(0, Vec::len) + 1;
        let name = duckify_i18n::tf("sidebar.new_playlist", &[("n", &n)]);
        self.app.create_playlist(name, tracks);
        cx.notify();
    }

    pub fn add_to_playlist(
        &mut self,
        playlist: PlaylistId,
        track: TrackId,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.app.add_to_playlist(playlist, vec![track]);
        cx.notify();
    }

    /// "Add" on a song suggested by smart shuffle: into the playlist (or liked songs)
    /// that plays; if that is not possible, asks which playlist.
    pub fn add_suggested(&mut self, id: TrackId, at: Point<Pixels>, cx: &mut Context<Self>) {
        match self.state().queue.context.clone() {
            PlayContext::Playlist(p) if self.can_edit(&p) => {
                self.app.add_to_playlist(p, vec![id.clone()]);
                self.app.keep_suggested(id);
            }
            PlayContext::SavedTracks => {
                self.app.save_tracks(vec![id.clone()]);
                self.app.keep_suggested(id);
            }
            _ => {
                let Some(track) = self.state().tracks.get(&id).cloned() else {
                    return;
                };
                let kind = MenuKind::Track {
                    track: Box::new(track),
                    from_playlist: None,
                    queue_location: None,
                    picking: true,
                };
                self.open_menu(kind, at, cx);
            }
        }
        cx.notify();
    }

    /// Whether the user may add songs to the playlist.
    pub fn can_edit(&self, id: &PlaylistId) -> bool {
        let SessionStatus::LoggedIn(me) = &self.state().session else {
            return false;
        };
        let playlists = self.state().library.playlists.loaded();
        playlists
            .and_then(|all| all.iter().find(|p| &p.id == id))
            .is_some_and(|p| p.collaborative || p.owner.id == me.id)
    }

    /// Turns the open playlist menu into the "Delete playlist?" question.
    pub fn ask_delete_playlist(&mut self, id: PlaylistId, cx: &mut Context<Self>) {
        if let Some(m) = self.menu.as_mut() {
            m.kind = MenuKind::DeletePlaylist(id);
            cx.notify();
        }
    }

    /// Takes the playlist out of the library; leaves its page if it is open.
    pub fn delete_playlist(&mut self, id: PlaylistId, cx: &mut Context<Self>) {
        self.menu = None;
        if self.layout.folder_of(&id).is_some() {
            self.edit_layout(|l| l.move_playlist(&id, None), cx);
        }
        if *self.route() == Route::Playlist(id.clone()) {
            self.navigate(Route::Home, cx);
        }
        self.app.delete_playlist(id);
        cx.notify();
    }

    pub fn remove_from_playlist(
        &mut self,
        playlist: PlaylistId,
        track: TrackId,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.app.remove_from_playlist(playlist, vec![track]);
        cx.notify();
    }

    pub fn remove_from_queue(&mut self, location: QueueLocation, cx: &mut Context<Self>) {
        self.menu = None;
        self.app.remove_from_queue(location);
        cx.notify();
    }

    pub fn lang_menu_open(&self) -> bool {
        self.lang_menu_open
    }

    pub fn set_lang_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.lang_menu_open != open {
            self.lang_menu_open = open;
            cx.notify();
        }
    }

    pub fn palette_menu_open(&self) -> bool {
        self.palette_menu_open
    }

    pub fn set_palette_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.palette_menu_open != open {
            self.palette_menu_open = open;
            cx.notify();
        }
    }

    pub fn normalization_menu_open(&self) -> bool {
        self.normalization_menu_open
    }

    pub fn set_normalization_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.normalization_menu_open != open {
            self.normalization_menu_open = open;
            cx.notify();
        }
    }

    /// Menja jezik UI-ja odmah i pamti izbor (ako je sastavljač dao gde).
    pub fn set_language(&mut self, lang: duckify_i18n::Lang, cx: &mut Context<Self>) {
        self.lang_menu_open = false;
        duckify_i18n::set_lang(lang);
        #[cfg(target_os = "macos")]
        crate::app_menu::refresh(cx);
        if let Some(hooks) = cx.try_global::<crate::Hooks>() {
            if let Some(save) = &hooks.save_language {
                save(lang);
            }
        }
        cx.refresh_windows();
        cx.notify();
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.app.toggle_mute();
        cx.notify();
    }

    pub fn search(&mut self, query: String, cx: &mut Context<Self>) {
        if !query.trim().is_empty() && self.route() != &Route::Search {
            self.navigate(Route::Search, cx);
        } else if query.is_empty() && self.route() == &Route::Search {
            // Search cleared: back to the page the user came from.
            if self.history.can_back() {
                self.back(cx);
            } else {
                self.navigate(Route::Home, cx);
            }
        }
        self.app.search(query);
    }

    pub fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        self.cover_colors.stop_fade();
        Theme::set_appearance(cx, appearance);
        cx.notify();
    }

    pub fn set_accent_palette(&mut self, palette: AccentPalette, cx: &mut Context<Self>) {
        self.palette_menu_open = false;
        self.cover_colors = CoverColors::default();
        if palette == AccentPalette::Cover {
            self.follow_cover(cx);
        } else {
            Theme::set_accent_palette(cx, palette);
        }
        if let Some(save) = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.save_accent_palette.clone())
        {
            save(palette);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The stream stays on `current`: the switch has not happened yet.
    struct SlowSwitch {
        default: Mutex<&'static str>,
        selected: Mutex<Option<String>>,
    }

    impl OutputSelector for SlowSwitch {
        fn devices(&self) -> Vec<String> {
            vec!["Speakers".into(), "Headphones".into(), "DAC".into()]
        }
        fn current(&self) -> Option<String> {
            Some("DAC".into())
        }
        fn system_default(&self) -> Option<String> {
            Some(self.default.lock().unwrap().to_string())
        }
        fn selected(&self) -> Option<String> {
            self.selected.lock().unwrap().clone()
        }
        fn select(&self, device: Option<String>) {
            *self.selected.lock().unwrap() = device;
        }
    }

    #[test]
    fn system_default_names_the_default_and_not_the_previous_choice() {
        let o = SlowSwitch {
            default: Mutex::new("Speakers"),
            selected: Mutex::new(Some("DAC".into())),
        };
        let detail = || DevicesMenu::read(&o, DevicesTab::Local).default_detail();
        assert_eq!(detail(), None);

        o.select(None);
        assert_eq!(detail().as_deref(), Some("Speakers"));

        *o.default.lock().unwrap() = "Headphones";
        assert_eq!(detail().as_deref(), Some("Headphones"));
    }

    #[test]
    fn panel_opens_where_the_music_plays() {
        assert_eq!(DevicesTab::opening(false), DevicesTab::Local);
        assert_eq!(DevicesTab::opening(true), DevicesTab::Connect);
    }

    #[test]
    fn active_device_is_named_only_while_it_plays() {
        let device = |name: &str, own, active| duckify_domain::ConnectDevice {
            id: Some(name.into()),
            name: name.into(),
            kind: "Smartphone".into(),
            active,
            restricted: false,
            volume: None,
            own,
        };
        let mut menu = DevicesMenu {
            connect: duckify_app::Loadable::Loaded(vec![
                device("Duckify", true, true),
                device("TV", false, false),
                device("iPhone", false, true),
            ]),
            ..DevicesMenu::default()
        };
        assert_eq!(menu.active_elsewhere(), None);
        menu.elsewhere = true;
        assert_eq!(menu.active_elsewhere(), Some("iPhone"));

        let mut s = AppState::default();
        s.library.connect = menu.connect;
        assert_eq!(playing_on(&s, Some("iPhone".into())), None);
        s.local = Some(Default::default());
        let name = playing_on(&s, None);
        assert_eq!(name.as_deref(), Some("iPhone"));
        // Reading the list again does not take the name off the bar.
        s.library.connect = duckify_app::Loadable::Loading;
        assert_eq!(playing_on(&s, name).as_deref(), Some("iPhone"));
    }
}
