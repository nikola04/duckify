//! `ShellVm`: GPUI Entity koji drži poslednji `AppState` i UI stanje (ruta, panel reda,
//! omiljene, šema). Jedan most task sluša `watch::Receiver<AppState>` i javlja promene.

use crate::vm::{History, Route};
use duckify_app::{AppHandle, AppState, ListSource, PlayContext};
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
    liked: HashSet<TrackId>,
    /// Jačina pre utišavanja (za vraćanje klikom na ikonu).
    volume_before_mute: Option<f32>,
    _bridge: Task<()>,
}

/// Usklađuje lokalni skup omiljenih sa otvorenom listom "Omiljene pesme".
pub(crate) fn sync_liked(liked: &mut HashSet<TrackId>, state: &AppState) {
    if let Some(list) = state
        .library
        .open
        .as_ref()
        .filter(|l| l.source == ListSource::Saved)
    {
        liked.extend(list.tracks.iter().map(|t| t.id.clone()));
    }
}

/// Uključuje/isključuje omiljenu pesmu lokalno. Vraća novo stanje (`true` = omiljena).
pub(crate) fn toggle_in(liked: &mut HashSet<TrackId>, id: &TrackId) -> bool {
    if liked.remove(id) {
        false
    } else {
        liked.insert(id.clone());
        true
    }
}

impl ShellVm {
    pub fn new(app: AppHandle, cx: &mut Context<Self>) -> Self {
        let mut rx = app.subscribe();
        let state = rx.borrow_and_update().clone();
        let bridge = cx.spawn(async move |this, cx| {
            while rx.changed().await.is_ok() {
                let next = rx.borrow_and_update().clone();
                let alive = this.update(cx, |vm, cx| {
                    vm.apply(next);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        app.load_playlists();
        let mut liked = HashSet::new();
        sync_liked(&mut liked, &state);
        Self {
            app,
            state,
            history: History::default(),
            queue_open: true,
            liked,
            volume_before_mute: None,
            _bridge: bridge,
        }
    }

    fn apply(&mut self, state: AppState) {
        sync_liked(&mut self.liked, &state);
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

    pub fn liked(&self) -> &HashSet<TrackId> {
        &self.liked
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
        if toggle_in(&mut self.liked, &id) {
            self.app.save_tracks(vec![id]);
        } else {
            self.app.unsave_tracks(vec![id]);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_app::TrackList;
    use duckify_domain::testing::fake_track;

    #[test]
    fn liked_syncs_from_saved_list() {
        let mut liked = HashSet::new();
        let mut s = AppState::default();
        s.library.open = Some(TrackList {
            source: ListSource::Saved,
            title: None,
            tracks: vec![fake_track("t1", "A", "a", "al")],
            total: 1,
            complete: true,
            error: None,
            refreshing: false,
            pending: Vec::new(),
        });
        sync_liked(&mut liked, &s);
        assert!(liked.contains(&TrackId::new("t1")));
    }

    #[test]
    fn toggle_like_locally() {
        let mut liked = HashSet::new();
        let id = TrackId::new("t1");
        assert!(toggle_in(&mut liked, &id));
        assert!(!toggle_in(&mut liked, &id));
        assert!(liked.is_empty());
    }
}
