//! `ShellVm`: GPUI Entity koji drži poslednji `AppState` i UI stanje (ruta, panel reda,
//! omiljene, šema). Jedan most task sluša `watch::Receiver<AppState>` i javlja promene.

use crate::vm::{History, Route};
use duckify_app::{AppHandle, AppState, PlayContext};
use duckify_domain::{Track, TrackId};
use duckify_theme::{Appearance, Theme};
use gpui::{Context, Task};
use std::collections::HashSet;
use std::time::Duration;

/// Korak za ← / →.
pub const SEEK_STEP: Duration = Duration::from_secs(5);

pub struct ShellVm {
    app: AppHandle,
    state: AppState,
    history: History,
    queue_open: bool,
    /// Language dropdown in Settings is open.
    lang_menu_open: bool,
    /// Device picker above the volume is open, with the list read when opened.
    devices: Option<DevicesMenu>,
    /// Jačina pre utišavanja (za vraćanje klikom na ikonu).
    volume_before_mute: Option<f32>,
    _bridge: Task<()>,
}

/// Local outputs as read when the device picker opened.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevicesMenu {
    pub outputs: Vec<String>,
    /// Device playing right now.
    pub current: Option<String>,
    /// The user's choice (`None` = system default).
    pub selected: Option<String>,
    /// Spotify Connect devices on the account (filled from app state at render).
    pub connect: duckify_app::Loadable<Vec<duckify_domain::ConnectDevice>>,
}

/// Koliko dugo poruka stoji pre nego što se sama skloni.
const NOTICE_TTL: std::time::Duration = std::time::Duration::from_secs(6);

impl ShellVm {
    pub fn new(app: AppHandle, cx: &mut Context<Self>) -> Self {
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
        app.load_playlists();
        Self {
            app,
            state,
            history: History::default(),
            queue_open: true,
            lang_menu_open: false,
            devices: None,
            volume_before_mute: None,
            _bridge: bridge,
        }
    }

    fn apply(&mut self, state: AppState, cx: &mut Context<Self>) {
        // Nove poruke se same sklanjaju posle nekoliko sekundi.
        let newest = self.state.notice_seq;
        for n in state.notices.iter().filter(|n| n.id > newest) {
            let (app, id) = (self.app.clone(), n.id);
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(NOTICE_TTL).await;
                app.dismiss_notice(id);
            })
            .detach();
        }
        self.state = state;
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

    // --- navigacija ---

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.history.push(route) {
            self.enter_current();
            cx.notify();
        }
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.history.back() {
            self.enter_current();
            cx.notify();
        }
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) {
        if self.history.forward() {
            self.enter_current();
            cx.notify();
        }
    }

    /// Učitava podatke za ekran na koji smo upravo stigli.
    fn enter_current(&self) {
        match self.history.current() {
            Route::Saved => self.app.open_saved_tracks(),
            Route::Playlist(id) => self.app.open_playlist(id.clone()),
            Route::Album(id) => self.app.open_album(id.clone()),
            Route::Home => {
                if self.state.library.playlists.loaded().is_none() {
                    self.app.load_playlists();
                }
            }
            Route::Search | Route::Settings => {}
        }
    }

    pub fn toggle_queue(&mut self, cx: &mut Context<Self>) {
        self.queue_open = !self.queue_open;
        cx.notify();
    }

    // --- radnje ---

    pub fn play(&self, tracks: &[Track], index: usize, context: PlayContext) {
        if tracks.get(index).is_some_and(|t| t.playable) {
            self.app.play(tracks, index, context);
        }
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

    /// Menja jezik UI-ja odmah i pamti izbor (ako je sastavljač dao gde).
    /// Clears cached lists and covers (via the app's hook); covers reload when shown.
    pub fn clear_cache(&mut self, cx: &mut Context<Self>) {
        self.app.clear_list_cache();
        if let Some(clear) = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.clear_cache.clone())
        {
            if let Err(e) = clear() {
                tracing::warn!(error = %e, "cache not cleared");
            }
        }
        cx.refresh_windows();
    }

    pub fn devices_menu(&self) -> Option<&DevicesMenu> {
        self.devices.as_ref()
    }

    /// Opens (reading the device list) or closes the device picker.
    pub fn toggle_devices(&mut self, cx: &mut Context<Self>) {
        self.devices = match self.devices.take() {
            Some(_) => None,
            None => {
                let sel = cx
                    .try_global::<crate::Hooks>()
                    .and_then(|h| h.outputs.clone());
                self.app.load_devices();
                sel.map(|o| {
                    let outputs = o.devices();
                    let current = o.current();
                    let selected = o.selected();
                    tracing::info!(
                        target: "audio_devices",
                        devices = ?outputs,
                        current = ?current,
                        selected = ?selected,
                        "device picker opened"
                    );
                    DevicesMenu {
                        outputs,
                        current,
                        selected,
                        connect: duckify_app::Loadable::Loading,
                    }
                })
            }
        };
        cx.notify();
    }

    pub fn close_devices(&mut self, cx: &mut Context<Self>) {
        if self.devices.take().is_some() {
            cx.notify();
        }
    }

    /// Plays on `device` (`None` = follow the system default).
    pub fn select_output(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        if let Some(o) = cx
            .try_global::<crate::Hooks>()
            .and_then(|h| h.outputs.clone())
        {
            o.select(device.clone());
        }
        self.devices = None;
        cx.notify();
    }

    /// Continues the current track on a Spotify Connect device.
    pub fn play_on_device(&mut self, id: String, cx: &mut Context<Self>) {
        self.app.play_on_device(id);
        self.devices = None;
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

    pub fn set_language(&mut self, lang: duckify_i18n::Lang, cx: &mut Context<Self>) {
        self.lang_menu_open = false;
        duckify_i18n::set_lang(lang);
        if let Some(hooks) = cx.try_global::<crate::Hooks>() {
            if let Some(save) = &hooks.save_language {
                save(lang);
            }
        }
        cx.refresh_windows();
        cx.notify();
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let vol = self.state.playback.volume;
        if vol > 0.0 {
            self.volume_before_mute = Some(vol);
            self.app.set_volume(0.0);
        } else {
            self.app
                .set_volume(self.volume_before_mute.take().unwrap_or(0.7));
        }
        cx.notify();
    }

    pub fn search(&mut self, query: String, cx: &mut Context<Self>) {
        if !query.trim().is_empty() && self.route() != &Route::Search {
            self.navigate(Route::Search, cx);
        }
        self.app.search(query);
    }

    pub fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        Theme::set_appearance(cx, appearance);
        cx.notify();
    }
}
