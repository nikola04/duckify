//! Glavni prozor: sidebar + sadržaj + desni panel + tanka donja traka, i prečice.

use super::{
    artist, auth, devices, home, lyrics, menu, mini_player, notices, player_bar, player_choice,
    queue, search, settings, sidebar, soloist_setup, track_list, update,
};
use crate::last_page::{LastPage, PageScroll};
use crate::shell_vm::{LyricsState, ShellVm, SEEK_STEP};
use crate::vm::{
    ArtistCard, ArtistVm, NowPlayingVm, QueueVm, Route, SearchVm, SettingsVm, SidebarVm,
    TrackListVm,
};
use duckify_app::{AppHandle, AppState};
use duckify_components::{
    text_field_key_bindings, IconButton, IconName, TextField, TextFieldEvent, WindowCaption,
    TEXT_FIELD_CONTEXT,
};
use duckify_domain::{Track, TrackId};
use duckify_theme::{ActiveTheme, PlatformChrome, Theme};
use gpui::{
    actions, div, ease_out_quint, prelude::*, px, Animation, AnimationExt, App, Context, Entity,
    FocusHandle, Focusable, FontWeight, KeyBinding, ListAlignment, ListOffset, ListState, Pixels,
    SharedString, Subscription, Window, WindowControlArea,
};
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

actions!(
    duckify,
    [
        TogglePlayback,
        SeekForward,
        SeekBackward,
        NextTrack,
        PreviousTrack,
        FocusSearch,
        OpenSaved,
        OpenSettings,
        ToggleMiniPlayer,
        GoBack,
        GoForward,
        DialogConfirm,
        DialogCancel,
        Quit,
    ]
);

/// Key context glavnog prozora.
pub const SHELL_CONTEXT: &str = "DuckifyShell";

/// Cmd na macOS-u, Ctrl drugde. `KeyBinding::new` ne razume `secondary-`
/// (taj prefiks radi samo kroz `KeyBinding::load` sa `cx`), pa ga biramo ovde.
#[cfg(target_os = "macos")]
macro_rules! sec {
    ($k:literal) => {
        concat!("cmd-", $k)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! sec {
    ($k:literal) => {
        concat!("ctrl-", $k)
    };
}

/// Sve prečice glavnog prozora.
pub fn key_bindings() -> Vec<KeyBinding> {
    let no_input = format!("{SHELL_CONTEXT} && !{TEXT_FIELD_CONTEXT}");
    vec![
        KeyBinding::new("enter", DialogConfirm, Some(&no_input)),
        KeyBinding::new("escape", DialogCancel, Some(&no_input)),
        KeyBinding::new("space", TogglePlayback, Some(&no_input)),
        KeyBinding::new("right", SeekForward, Some(&no_input)),
        KeyBinding::new("left", SeekBackward, Some(&no_input)),
        // In a text field these move the cursor.
        KeyBinding::new(sec!("right"), NextTrack, Some(&no_input)),
        KeyBinding::new(sec!("left"), PreviousTrack, Some(&no_input)),
        KeyBinding::new(sec!("f"), FocusSearch, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("l"), OpenSaved, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("shift-m"), ToggleMiniPlayer, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("["), GoBack, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("]"), GoForward, Some(SHELL_CONTEXT)),
    ]
}

pub fn bind_keys(app: AppHandle, cx: &mut App) {
    cx.bind_keys(key_bindings());
    cx.bind_keys(text_field_key_bindings());
    // Also from the mini player, so not in the hands of the full window.
    cx.bind_keys([KeyBinding::new(sec!(","), OpenSettings, None)]);
    cx.on_action(move |_: &OpenSettings, cx| {
        in_main_window(app.clone(), cx, |shell, _, cx| {
            shell.navigate(Route::Settings, cx)
        });
    });
    cx.on_action(|_: &Quit, cx| cx.quit());

    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    #[cfg(target_os = "windows")]
    cx.bind_keys([KeyBinding::new("alt-f4", Quit, None)]);
}

/// Shows the full window, opened if needed, and runs `f` in it.
pub fn in_main_window(
    app: AppHandle,
    cx: &mut App,
    f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) {
    // A window that is handling the shortcut can be changed only once it is done with it.
    cx.defer(move |cx| {
        let opened = crate::main_window(cx);
        let opening = opened
            .is_none()
            .then(|| crate::open_main_window(app.clone(), cx));
        cx.spawn(async move |cx| {
            let window = match opening {
                Some(opening) => opening.await.ok(),
                None => opened,
            };
            if let Some(window) = window {
                let _ = window.update(cx, |shell, window, cx| {
                    window.activate_window();
                    f(shell, window, cx);
                });
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// Ista deljena kolekcija (poredi se adresa, ne sadržaj). Stanje pravi novu samo
/// kad se nešto stvarno promeni.
#[derive(Clone)]
struct Shared<T>(Arc<T>);

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Šta određuje izgled otvorene liste. Pozicija pesme se menja 4 puta u sekundi,
/// a lista od 500+ redova ne sme da se pravi iznova svaki put.
#[derive(Clone, PartialEq)]
struct ListKey {
    route: Route,
    lang: duckify_i18n::Lang,
    tracks: Option<Shared<Vec<Track>>>,
    liked: Shared<HashSet<TrackId>>,
    total: u32,
    complete: bool,
    error: bool,
    refreshing: bool,
    title: Option<String>,
    /// The album's artists, year and kind are known.
    album: bool,
    /// Ime i omot plejliste iz biblioteke.
    playlist: Option<(String, Option<String>)>,
    current: Option<TrackId>,
}

impl ListKey {
    fn new(s: &AppState, route: &Route) -> Self {
        let open = s.library.open.as_ref();
        let playlist = match route {
            Route::Playlist(id) => s
                .library
                .playlists
                .loaded()
                .and_then(|all| all.iter().find(|p| p.id == *id))
                .map(|p| {
                    let cover = crate::vm::image_url(&p.images, crate::vm::COVER_LARGE);
                    (p.name.clone(), cover)
                }),
            _ => None,
        };
        Self {
            route: route.clone(),
            lang: duckify_i18n::lang(),
            tracks: open.map(|l| Shared(l.tracks.clone())),
            liked: Shared(s.library.liked.clone()),
            total: open.map_or(0, |l| l.total),
            complete: open.is_some_and(|l| l.complete),
            error: open.is_some_and(|l| l.error.is_some()),
            refreshing: open.is_some_and(|l| l.refreshing),
            title: open.and_then(|l| l.title.clone()),
            album: open.is_some_and(|l| l.album.is_some()),
            playlist,
            current: s.playback.track.clone(),
        }
    }
}

/// Keširan model liste i stanje virtuelnog skrola.
struct ListCache {
    key: ListKey,
    vm: Rc<TrackListVm>,
}

pub struct Shell {
    vm: Entity<ShellVm>,
    search: Entity<TextField>,
    focus: FocusHandle,
    list_state: ListState,
    list_route: Option<Route>,
    /// Where the list goes back to once enough of it has loaded, unless the user scrolls.
    list_wanted: Rc<Cell<Option<ListOffset>>>,
    /// The page on screen, and the scroll of those that are not song lists or Settings.
    page: Option<Route>,
    page_scroll: gpui::ScrollHandle,
    /// Left by the window closed before, until the first page is drawn.
    last: Option<LastPage>,
    list_cache: Option<ListCache>,
    /// Name field of the folder being renamed in the sidebar.
    rename_field: Option<(u64, Entity<TextField>)>,
    _rename_sub: Option<Subscription>,
    /// Focus of the name field of an equalizer profile, while it is open.
    eq_naming: Option<FocusHandle>,
    /// The proxy screen, while it is open.
    proxy_form: Option<Entity<super::proxy::ProxyForm>>,
    /// Scroll of the lyrics view and the line it last scrolled to.
    lyrics_scroll: gpui::ScrollHandle,
    /// Song, line and full-window state the lyrics last scrolled for.
    lyrics_line: Option<(TrackId, usize, bool)>,
    /// Smooth scroll to the sung line under way.
    lyrics_glide: Option<LyricsGlide>,
    /// Right panel shown now, the one before it, and when that changed (slide in/out).
    side_shown: Option<SideKind>,
    side_prev: Option<SideKind>,
    side_changed: std::time::Instant,
    /// Devices panel as last shown, drawn while it slides out.
    side_last_devices: Option<crate::shell_vm::DevicesMenu>,
    /// Menu as last shown, and when it closed (it fades out).
    last_menu: Option<(crate::shell_vm::Menu, Option<std::time::Instant>)>,
    /// The same for the login and logout dialog.
    last_auth: Option<(crate::vm::AuthDialogVm, Option<std::time::Instant>)>,
    /// The same for the setup guide of Soloist.
    last_setup: Option<(crate::vm::SetupDialogVm, Option<std::time::Instant>)>,
    /// The same for the choice of the player.
    last_choice: Option<(crate::vm::PlayerChoiceVm, Option<std::time::Instant>)>,
    /// The same for the dialog about a new version.
    last_update: Option<(crate::vm::UpdateDialogVm, Option<std::time::Instant>)>,
    settings_scroll: gpui::ScrollHandle,
    /// The Soloist section in Settings.
    engine_anchor: gpui::ScrollAnchor,
    /// Opening of Settings by the setup guide that was already scrolled for.
    setup_scrolled: Option<std::time::Instant>,
    /// Settings are to open at "About", which is at their end.
    about_wanted: bool,
    _subs: Vec<Subscription>,
}

impl Shell {
    /// `last`: where the window closed before was.
    pub(crate) fn new(
        vm: Entity<ShellVm>,
        last: Option<LastPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = format!("{}F", cx.theme().platform.shortcut_prefix());
        // The results on screen are for this query.
        let query = match vm.read(cx) {
            vm if *vm.route() == Route::Search => vm.state().search.query.clone(),
            _ => String::new(),
        };
        let search = cx.new(|cx| {
            TextField::new(cx, duckify_i18n::t("search.placeholder"))
                .with_hint(hint)
                .with_text(query)
        });
        let vm_for_search = vm.clone();
        let subs = vec![
            cx.observe(&vm, |_, _, cx| cx.notify()),
            cx.subscribe(&search, move |_, _, e: &TextFieldEvent, cx| {
                let (TextFieldEvent::Changed(q) | TextFieldEvent::Submitted(q)) = e;
                let q = q.clone();
                vm_for_search.update(cx, |s, cx| s.search(q, cx));
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let row = cx.theme().metrics.row_height;
        let settings_scroll = gpui::ScrollHandle::new();
        let list_state =
            ListState::new(0, ListAlignment::Top, row * 10.).with_uniform_item_height(row);
        let list_wanted = Rc::new(Cell::new(None));
        let wanted = list_wanted.clone();
        list_state.set_scroll_handler(move |_, _, _| wanted.set(None));
        Self {
            vm,
            search,
            focus,
            list_state,
            list_route: None,
            list_wanted,
            page: None,
            page_scroll: gpui::ScrollHandle::new(),
            last,
            list_cache: None,
            rename_field: None,
            _rename_sub: None,
            eq_naming: None,
            proxy_form: None,
            lyrics_scroll: gpui::ScrollHandle::new(),
            lyrics_line: None,
            lyrics_glide: None,
            side_shown: None,
            side_prev: None,
            side_changed: std::time::Instant::now(),
            side_last_devices: None,
            last_menu: None,
            last_auth: None,
            last_setup: None,
            last_choice: None,
            last_update: None,
            engine_anchor: gpui::ScrollAnchor::for_handle(settings_scroll.clone()),
            settings_scroll,
            setup_scrolled: None,
            about_wanted: false,
            _subs: subs,
        }
    }

    /// Model otvorene liste; pravi se iznova samo kad se promeni nešto vidljivo.
    fn track_list(
        &mut self,
        state: &AppState,
        route: &Route,
        liked: &HashSet<TrackId>,
    ) -> Option<Rc<TrackListVm>> {
        let key = ListKey::new(state, route);
        if let Some(c) = self.list_cache.as_ref().filter(|c| c.key == key) {
            return Some(c.vm.clone());
        }
        let vm = Rc::new(TrackListVm::from_state(state, route, liked)?);
        self.list_cache = Some(ListCache {
            key,
            vm: vm.clone(),
        });
        Some(vm)
    }

    /// A page starts at its top, or where the window closed before left it.
    fn enter_page(&mut self, route: &Route) {
        if self.page.as_ref() == Some(route) {
            return;
        }
        self.page = Some(route.clone());
        let last = self.last.take().and_then(|l| l.scroll_of(route));
        self.list_wanted.set(match last {
            Some(PageScroll::List(top)) => Some(top),
            _ => None,
        });
        self.content_scroll(route).set_offset(match last {
            Some(PageScroll::Page(offset)) => offset,
            _ => gpui::Point::default(),
        });
    }

    fn content_scroll(&self, route: &Route) -> &gpui::ScrollHandle {
        if *route == Route::Settings {
            &self.settings_scroll
        } else {
            &self.page_scroll
        }
    }

    /// What the next window goes on from.
    pub(crate) fn last_page(&self, cx: &App) -> LastPage {
        let history = self.vm.read(cx).history().clone();
        let route = history.current();
        let scroll = if is_song_list(route) {
            let top = self.list_wanted.get();
            PageScroll::List(top.unwrap_or_else(|| self.list_state.logical_scroll_top()))
        } else {
            PageScroll::Page(self.content_scroll(route).offset())
        };
        LastPage { history, scroll }
    }

    /// Usklađuje broj stavki virtuelne liste; nova ruta kreće od vrha, a
    /// dodatno učitane pesme se dodaju na kraj bez skoka skrola.
    fn sync_list_state(&mut self, route: &Route, count: usize, row: Pixels) {
        let old = self.list_state.item_count();
        if self.list_route.as_ref() != Some(route) {
            self.list_route = Some(route.clone());
            self.list_state.reset_with_uniform_height(count, row);
        } else if count > old {
            self.list_state.splice(old..old, count - old);
        } else if count < old {
            // A list that changed on the server starts over with its first page.
            let top = self.list_wanted.get();
            let top = top.unwrap_or_else(|| self.list_state.logical_scroll_top());
            self.list_wanted.set(Some(top));
            self.list_state.reset_with_uniform_height(count, row);
        } else {
            return;
        }
        if let Some(top) = self.list_wanted.get() {
            // Not there yet: the end of the list, which asks for the next page.
            self.list_state.scroll_to(top);
            // The rows below it have to fill the window too, or it ends up lower down.
            if top.item_ix + ROWS_BELOW <= count {
                self.list_wanted.set(None);
            }
        }
    }

    fn header_mac(
        &self,
        t: &Theme,
        can_back: bool,
        can_fwd: bool,
        queue_open: bool,
    ) -> impl IntoElement {
        let (c, m) = (t.colors, t.metrics.clone());
        let (v1, v2, v3) = (self.vm.clone(), self.vm.clone(), self.vm.clone());
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(m.space_2)
            .h(m.titlebar_height)
            .px(m.space_4)
            .window_control_area(WindowControlArea::Drag)
            .child(
                IconButton::new("nav-back", IconName::Back)
                    .size(m.icon_button + gpui::px(6.))
                    .icon_size(m.icon_md + gpui::px(2.))
                    .color(if can_back { c.text } else { c.text_muted })
                    .on_click(move |_, cx| v1.update(cx, |s, cx| s.back(cx))),
            )
            .child(
                IconButton::new("nav-forward", IconName::Forward)
                    .size(m.icon_button + gpui::px(6.))
                    .icon_size(m.icon_md + gpui::px(2.))
                    .color(if can_fwd { c.text } else { c.text_muted })
                    .on_click(move |_, cx| v2.update(cx, |s, cx| s.forward(cx))),
            )
            .child(div().flex_1())
            .child(
                div()
                    .w(m.search_width)
                    .min_w(Pixels::ZERO)
                    .child(self.search.clone()),
            )
            .child(div().flex_1())
            .child(
                IconButton::new("toggle-queue", IconName::Queue)
                    .size(m.icon_button)
                    .icon_size(m.icon_md)
                    .pressed(queue_open)
                    .on_click(move |_, cx| v3.update(cx, |s, cx| s.toggle_queue(cx))),
            )
    }

    /// Windows: nazad, ime aplikacije, pretraga u sredini, dugmad prozora desno.
    fn titlebar_windows(&self, t: &Theme, can_back: bool) -> impl IntoElement {
        let (c, m) = (t.colors, t.metrics.clone());
        let v = self.vm.clone();
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(m.titlebar_height)
            .pl(m.space_3)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(m.space_3)
                    .flex_none()
                    .child(
                        IconButton::new("nav-back", IconName::Back)
                            .size(m.icon_button + gpui::px(6.))
                            .icon_size(m.icon_md + gpui::px(2.))
                            .color(if can_back { c.text } else { c.text_muted })
                            .on_click(move |_, cx| v.update(cx, |s, cx| s.back(cx))),
                    )
                    .child(
                        div()
                            .text_size(m.text_small)
                            .text_color(c.text)
                            .child("Duckify"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .w(m.search_width)
                    .min_w(Pixels::ZERO)
                    .child(self.search.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(WindowCaption::new())
    }

    /// Keeps the folder name field in step with the folder being renamed.
    fn sync_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.vm.read(cx).renaming();
        match target {
            None => {
                self.rename_field = None;
                self._rename_sub = None;
            }
            Some(id) if self.rename_field.as_ref().map(|(r, _)| *r) != Some(id) => {
                let name = self
                    .vm
                    .read(cx)
                    .layout()
                    .folder(id)
                    .map(|f| f.name.clone())
                    .unwrap_or_default();
                let field = cx.new(|cx| {
                    let mut f = TextField::new(cx, duckify_i18n::t("sidebar.new_folder"));
                    f.set_text(name, cx);
                    f
                });
                let vm = self.vm.clone();
                self._rename_sub =
                    Some(cx.subscribe(&field, move |_, _, e: &TextFieldEvent, cx| {
                        if let TextFieldEvent::Submitted(text) = e {
                            let text = text.clone();
                            vm.update(cx, |s, cx| s.finish_rename(Some(text), cx));
                        }
                    }));
                field.read(cx).focus_handle(cx).focus(window, cx);
                self.rename_field = Some((id, field));
            }
            Some(_) => {}
        }
    }

    /// The proxy screen starts from the saved settings every time it opens.
    fn sync_proxy_form(&mut self, cx: &mut Context<Self>) {
        if *self.vm.read(cx).route() != Route::SettingsProxy {
            self.proxy_form = None;
        } else if self.proxy_form.is_none() {
            let hook = cx
                .try_global::<crate::Hooks>()
                .and_then(|h| h.proxy.clone());
            self.proxy_form = hook.map(|h| cx.new(|cx| super::proxy::ProxyForm::new(h, cx)));
        }
    }

    /// Enter or Escape in an open dialog; without one the key goes on.
    fn dialog_key(&mut self, confirm: bool, cx: &mut Context<Self>) {
        if let Some(d) = self.vm.read(cx).setup_dialog() {
            let (_, action) = d.cancel.filter(|_| !confirm).unwrap_or(d.primary);
            self.vm.update(cx, |s, cx| s.setup_action(action, cx));
            return;
        }
        if self.vm.read(cx).player_choice(cx).is_some() {
            // Neither player is the main one, so Enter picks nothing.
            if !confirm {
                self.vm.update(cx, |s, cx| s.choose_player(false, cx));
            }
            return;
        }
        if let Some(d) = self.vm.read(cx).update_dialog(cx) {
            let button = if confirm { d.primary } else { d.cancel };
            if let Some((_, action)) = button {
                self.vm.update(cx, |s, cx| s.update_action(action, cx));
            }
            return;
        }
        let Some(d) = self.vm.read(cx).auth_dialog() else {
            cx.propagate();
            return;
        };
        let (_, action) = if confirm { d.primary } else { d.cancel };
        self.vm.update(cx, |s, cx| s.auth_action(action, cx));
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        self.vm.update(cx, |s, cx| s.navigate(route, cx));
    }

    #[cfg(any(target_os = "macos", test))]
    pub fn show_about(&mut self, cx: &mut Context<Self>) {
        self.about_wanted = true;
        self.navigate(Route::Settings, cx);
        cx.notify();
    }

    fn focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.update(cx, |s, cx| s.navigate(Route::Search, cx));
        let handle = self.search.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_rename(window, cx);
        self.sync_proxy_form(cx);
        let opened = {
            let vm = self.vm.read(cx);
            (vm.auth_dialog().is_some() && !matches!(self.last_auth, Some((_, None))))
                || (vm.setup_dialog().is_some() && !matches!(self.last_setup, Some((_, None))))
                || (vm.player_choice(cx).is_some() && !matches!(self.last_choice, Some((_, None))))
                || (vm.update_dialog(cx).is_some() && !matches!(self.last_update, Some((_, None))))
        };
        if opened {
            // Enter and Escape belong to the dialog, not to the search field.
            self.focus.focus(window, cx);
        }
        let eq_naming = self.vm.read(cx).eq_naming();
        let eq_naming = eq_naming.map(|n| n.field.read(cx).focus_handle(cx));
        if let Some(closed) = self.eq_naming.take().filter(|_| eq_naming.is_none()) {
            // The shortcuts need the focus back, unless something else has it already.
            if closed.is_focused(window) {
                self.focus.focus(window, cx);
            }
        }
        self.eq_naming = eq_naming;
        let marked = self.vm.read(cx).setup_marked();
        if marked != self.setup_scrolled {
            self.setup_scrolled = marked;
            self.engine_anchor.scroll_to(window, cx);
        }
        let t = cx.theme().clone();
        let (c, m) = (t.colors, t.metrics.clone());
        let shell_vm = self.vm.clone();
        let vm = shell_vm.read(cx);
        let state = vm.state();
        let route = vm.route().clone();
        let liked = vm.liked();
        let windows = t.metrics.chrome == PlatformChrome::WindowsCaption;
        let queue_open = vm.queue_open();
        let devices_panel = vm.devices_menu().cloned().map(|mut m| {
            m.connect = state.library.connect.clone();
            m.elsewhere = state.plays_elsewhere();
            m.playing = !state.plays_elsewhere()
                && state.playback.status == duckify_app::PlaybackStatus::Playing;
            m
        });
        let (can_back, can_fwd) = (vm.history().can_back(), vm.history().can_forward());
        let app = vm.app().clone();

        let sidebar_vm = SidebarVm::from_state(state, &route, true, vm.layout());
        // A closed menu fades out for a moment instead of vanishing.
        if let Some(mn) = vm.menu() {
            self.last_menu = Some((mn.clone(), None));
        } else if let Some((_, at @ None)) = &mut self.last_menu {
            *at = Some(std::time::Instant::now());
        }
        let popup = match &self.last_menu {
            Some((mn, None)) => Some(menu::render(mn, None, &shell_vm, &t, cx)),
            Some((mn, Some(at))) if !cx.reduce_motion() => {
                let p = at.elapsed().as_secs_f32() / MENU_OUT_SECS;
                (p < 1.).then(|| {
                    window.request_animation_frame();
                    menu::render(mn, Some(p), &shell_vm, &t, cx)
                })
            }
            _ => None,
        };
        if let Some(d) = vm.auth_dialog() {
            self.last_auth = Some((d, None));
        } else if let Some((_, at @ None)) = &mut self.last_auth {
            *at = Some(std::time::Instant::now());
        }
        let auth_dialog = match &self.last_auth {
            Some((d, None)) => Some(auth::render(d, None, &shell_vm, &t, cx)),
            Some((d, Some(at))) if !cx.reduce_motion() => {
                let p = at.elapsed().as_secs_f32() / MENU_OUT_SECS;
                (p < 1.).then(|| {
                    window.request_animation_frame();
                    auth::render(d, Some(p), &shell_vm, &t, cx)
                })
            }
            _ => None,
        };
        if let Some(d) = vm.setup_dialog() {
            self.last_setup = Some((d, None));
        } else if let Some((_, at @ None)) = &mut self.last_setup {
            *at = Some(std::time::Instant::now());
        }
        let setup_dialog = match &self.last_setup {
            Some((d, None)) => Some(soloist_setup::render(d, None, &shell_vm, &t, cx)),
            Some((d, Some(at))) if !cx.reduce_motion() => {
                let p = at.elapsed().as_secs_f32() / MENU_OUT_SECS;
                (p < 1.).then(|| {
                    window.request_animation_frame();
                    soloist_setup::render(d, Some(p), &shell_vm, &t, cx)
                })
            }
            _ => None,
        };
        if let Some(d) = vm.player_choice(cx) {
            self.last_choice = Some((d, None));
        } else if let Some((_, at @ None)) = &mut self.last_choice {
            *at = Some(std::time::Instant::now());
        }
        let choice_dialog = match &self.last_choice {
            Some((d, None)) => Some(player_choice::render(d, None, &shell_vm, &t, cx)),
            Some((d, Some(at))) if !cx.reduce_motion() => {
                let p = at.elapsed().as_secs_f32() / MENU_OUT_SECS;
                (p < 1.).then(|| {
                    window.request_animation_frame();
                    player_choice::render(d, Some(p), &shell_vm, &t, cx)
                })
            }
            _ => None,
        };
        if let Some(d) = vm.update_dialog(cx) {
            self.last_update = Some((d, None));
        } else if let Some((_, at @ None)) = &mut self.last_update {
            *at = Some(std::time::Instant::now());
        }
        let update_dialog = match &self.last_update {
            Some((d, None)) => Some(update::render(d, None, &shell_vm, &t, cx)),
            Some((d, Some(at))) if !cx.reduce_motion() => {
                let p = at.elapsed().as_secs_f32() / MENU_OUT_SECS;
                (p < 1.).then(|| {
                    window.request_animation_frame();
                    update::render(d, Some(p), &shell_vm, &t, cx)
                })
            }
            _ => None,
        };
        self.enter_page(&route);
        if route == Route::Settings && std::mem::take(&mut self.about_wanted) {
            self.settings_scroll.scroll_to_bottom();
        }
        let rename_field = self.rename_field.clone();
        let rename = rename_field.as_ref().map(|(id, f)| (*id, f));
        let now = NowPlayingVm::from_state(state, liked);
        let show_now_playing_in_queue = route != Route::Home;
        let queue_vm = queue_open.then(|| QueueVm::from_state(state));
        let notices = state.notices.clone();

        let content = match &route {
            Route::Home => {
                let name = match &state.session {
                    duckify_app::SessionStatus::LoggedIn(u) => u.display_name.clone(),
                    _ => None,
                };
                let greeting = name.map_or_else(
                    || duckify_i18n::t("home.welcome"),
                    |n| duckify_i18n::tf("home.greeting", &[("name", &n)]),
                );
                let side_panel_width = if queue_open || devices_panel.is_some() {
                    m.queue_width
                } else {
                    Pixels::ZERO
                };
                let hero = match state.current_track() {
                    Some(tr) => home::Hero::NowPlaying {
                        title: tr.name.clone(),
                        artists: tr.artists.clone(),
                        seed: tr
                            .album
                            .as_ref()
                            .map_or_else(|| tr.id.to_string(), |a| a.id.to_string()),
                        cover_url: crate::vm::track_cover(tr, crate::vm::COVER_LARGE),
                        playing: now.playing,
                        album: crate::vm::album_route(tr),
                    },
                    None => home::Hero::Saved,
                };
                let artists: Vec<ArtistCard> = state
                    .library
                    .top_artists
                    .iter()
                    .map(ArtistCard::from)
                    .collect();
                home::render(
                    &sidebar_vm,
                    &greeting,
                    &hero,
                    &artists,
                    rename,
                    &self.vm,
                    &t,
                    window.viewport_size().width - m.sidebar_width - side_panel_width,
                )
                .into_any_element()
            }
            Route::Library => {
                home::render_library(&sidebar_vm, rename, &self.vm, &t).into_any_element()
            }
            Route::Artist(_) => match ArtistVm::from_state(state, &route, liked) {
                Some(vm) => artist::render(&vm, &self.vm, &t).into_any_element(),
                None => div().into_any_element(),
            },
            Route::Search => {
                search::render(&SearchVm::from_state(state, liked), &self.vm, &t).into_any_element()
            }
            Route::Settings | Route::SettingsEqualizer | Route::SettingsCrossfade => {
                let lang_open = self.vm.read(cx).lang_menu_open();
                let palette_open = self.vm.read(cx).palette_menu_open();
                let normalization_open = self.vm.read(cx).normalization_menu_open();
                let eq_screen_open = route == Route::SettingsEqualizer;
                let crossfade_screen_open = route == Route::SettingsCrossfade;
                let cache = cx
                    .try_global::<crate::Hooks>()
                    .and_then(|h| h.cache_dir.clone())
                    .map(|dir| (dir, vm.cache_bytes()));
                let eq = cx
                    .try_global::<crate::Hooks>()
                    .and_then(|h| h.equalizer.clone())
                    .map(|e| super::equalizer::EqView {
                        enabled: e.enabled(),
                        transition_id: vm.eq_transition_id(),
                        bands: e.bands(),
                        gains: e.gains(),
                        max_db: e.max_db(),
                        profiles: e.profiles(),
                        naming: vm.eq_naming().map(|n| (n.field.clone(), n.problem.clone())),
                    });
                let crossfade = cx
                    .try_global::<crate::Hooks>()
                    .and_then(|h| h.crossfade.clone());
                let engine = cx
                    .try_global::<crate::Hooks>()
                    .and_then(|h| h.engine.clone());
                let mark = soloist_setup::Mark {
                    strength: vm.setup_marked().map_or(0., soloist_setup::mark_strength),
                    anchor: self.engine_anchor.clone(),
                };
                if mark.strength > 0. {
                    window.request_animation_frame();
                }
                settings::render(
                    &SettingsVm::from_state(state, t.appearance, t.accent_palette),
                    &self.vm,
                    &t,
                    lang_open,
                    palette_open,
                    normalization_open,
                    eq_screen_open,
                    crossfade_screen_open,
                    cache,
                    eq,
                    crossfade,
                    engine,
                    mark,
                    cx.try_global::<crate::Hooks>()
                        .and_then(|h| h.proxy.clone()),
                    cx.try_global::<crate::Hooks>()
                        .and_then(|h| h.updates.clone()),
                )
            }
            Route::SettingsProxy => div().children(self.proxy_form.clone()).into_any_element(),
            Route::Saved | Route::Playlist(_) | Route::Album(_) | Route::Lyrics => {
                div().into_any_element()
            }
        };
        let lyrics_on = vm.lyrics_visible();
        let lyrics_full = vm.lyrics_full();
        let lyrics_view = lyrics_on.then(|| {
            let header = state.current_track().map(|tr| lyrics::LyricsHeader {
                title: tr.name.clone(),
                artist: tr.artist_names(),
                cover_seed: tr
                    .album
                    .as_ref()
                    .map_or_else(|| tr.id.to_string(), |a| a.id.to_string()),
                cover_url: crate::vm::track_cover(tr, crate::vm::COVER_SMALL),
            });
            let lyr = vm.current_lyrics();
            let pos = state.playback.position;
            // The sung line glides to a third of the way down (a bit lower in
            // the full window); a new song or layout jumps there at once.
            if let (Some(id), Some(LyricsState::Ready(l))) = (state.playback.track.clone(), lyr) {
                // Before the first line, and for lyrics without times: the top.
                let ix = l.line_at(pos).unwrap_or(0);
                let key = (id, ix, lyrics_full);
                if self.lyrics_line.as_ref() != Some(&key) {
                    let same = self
                        .lyrics_line
                        .as_ref()
                        .is_some_and(|(t, _, f)| *t == key.0 && *f == lyrics_full);
                    self.lyrics_line = Some(key);
                    self.lyrics_glide = None;
                    match lyrics_target(&self.lyrics_scroll, ix, lyrics_full) {
                        Some(to) if same && !cx.reduce_motion() => {
                            self.lyrics_glide = Some(LyricsGlide {
                                from: self.lyrics_scroll.offset().y,
                                to,
                                start: std::time::Instant::now(),
                            })
                        }
                        _ => self
                            .lyrics_scroll
                            .scroll_to_top_of_item(ix.saturating_sub(3)),
                    }
                }
            }
            if let Some(g) = &self.lyrics_glide {
                let t = (g.start.elapsed().as_secs_f32() / LYRICS_GLIDE_SECS).min(1.);
                let e = 1. - (1. - t).powi(3);
                let y = g.from + (g.to - g.from) * e;
                let x = self.lyrics_scroll.offset().x;
                self.lyrics_scroll.set_offset(gpui::point(x, y));
                if t >= 1. {
                    self.lyrics_glide = None;
                }
            }
            let body_key = format!(
                "{}-{}",
                state
                    .playback
                    .track
                    .as_ref()
                    .map_or_else(String::new, |t| t.to_string()),
                match lyr {
                    None | Some(LyricsState::Loading) => "loading",
                    Some(LyricsState::Ready(_)) => "ready",
                    _ => "other",
                }
            );
            lyrics::render(
                header,
                lyr,
                body_key,
                pos,
                lyrics_full,
                &self.lyrics_scroll,
                &self.vm,
                &t,
            )
            .into_any_element()
        });
        if self.lyrics_glide.is_some() || self.vm.read(cx).volume_animating() {
            window.request_animation_frame();
        }
        let list = if is_song_list(&route) {
            self.track_list(state, &route, liked)
        } else {
            self.list_route = None;
            None
        };

        let main_scroll = match (lyrics_view, list) {
            (Some(view), _) => view,
            // Lista pesama ima svoj (virtuelni) skrol.
            (None, Some(list_vm)) => {
                self.sync_list_state(&route, track_list::item_count(&list_vm), m.row_height);
                div()
                    .flex_1()
                    .min_w(Pixels::ZERO)
                    .h_full()
                    .child(track_list::render(list_vm, &self.list_state, &self.vm, &t))
                    .into_any_element()
            }
            (None, None) => div()
                .id("content")
                .flex_1()
                .min_w(Pixels::ZERO)
                .h_full()
                .overflow_y_scroll()
                .track_scroll(self.content_scroll(&route))
                // A sideways swipe on a card row must not move the page.
                .restrict_scroll_to_axis()
                .child(div().pb(m.bar_clearance()).child(content))
                .into_any_element(),
        };

        // A new page fades in and rises a little; side panels slide in from the right.
        let motion = !cx.reduce_motion();
        let page = div()
            .relative()
            .flex()
            .flex_1()
            .min_w(Pixels::ZERO)
            .h_full()
            .child(main_scroll);
        let page = if motion {
            page.with_animation(
                SharedString::from(format!("page-{route:?}")),
                Animation::new(Duration::from_millis(260)).with_easing(ease_out_quint()),
                |d, v| d.opacity(v).top(px(14. * (1. - v))),
            )
            .into_any_element()
        } else {
            page.into_any_element()
        };
        // Right panel: slides in from the right (its width grows, so the page
        // makes room smoothly) and slides back out when closed.
        let current = match (&devices_panel, &queue_vm) {
            _ if lyrics_full => None,
            (Some(_), _) => Some(SideKind::Devices),
            (None, Some(_)) => Some(SideKind::Queue),
            (None, None) => None,
        };
        if current != self.side_shown {
            self.side_prev = self.side_shown;
            self.side_shown = current;
            self.side_changed = std::time::Instant::now();
        }
        if let Some(d) = &devices_panel {
            self.side_last_devices = Some(d.clone());
        }
        let p = if motion {
            (self.side_changed.elapsed().as_secs_f32() / SIDE_SECS).min(1.)
        } else {
            1.
        };
        let e = 1. - (1. - p).powi(3);
        let (kind, width, shown) = match (current, self.side_prev) {
            (Some(k), None) => (Some(k), e, e),
            (Some(k), Some(_)) => (Some(k), 1., e),
            (None, Some(k)) if p < 1. => (Some(k), 1. - e, 1. - e),
            _ => (None, 0., 0.),
        };
        if p < 1. && kind.is_some() {
            window.request_animation_frame();
        }
        let side_panel = kind.and_then(|k| {
            let panel = match k {
                SideKind::Queue => queue::render(
                    &queue_vm
                        .clone()
                        .unwrap_or_else(|| QueueVm::from_state(state)),
                    &self.vm,
                    &t,
                    show_now_playing_in_queue,
                    window,
                    cx,
                )
                .into_any_element(),
                SideKind::Devices => {
                    let menu = devices_panel.clone().or(self.side_last_devices.clone())?;
                    devices::render(&menu, &self.vm, &t).into_any_element()
                }
            };
            Some(
                div()
                    .flex_none()
                    .h_full()
                    .w(m.queue_width * width)
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .w(m.queue_width)
                            .h_full()
                            .opacity(shown)
                            .left(px(56. * (1. - shown)))
                            .child(panel),
                    ),
            )
        });
        let body = div()
            .flex()
            .flex_1()
            .min_h(Pixels::ZERO)
            .child(page)
            .children(side_panel);

        let content_column = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(Pixels::ZERO)
            .h_full()
            .when(!windows && !lyrics_full, |d| {
                d.child(self.header_mac(&t, can_back, can_fwd, queue_open))
            })
            .child(body)
            .child(notices::render(&notices, &app, &t))
            .child(player_bar::render(
                &now,
                &self.vm,
                &app,
                &t,
                queue_open,
                // Traka je široka koliko kolona sadržaja (bočna traka se krije
                // u punom prikazu teksta).
                window.viewport_size().width
                    - if windows || !lyrics_full {
                        m.sidebar_width
                    } else {
                        Pixels::ZERO
                    },
                devices_panel.is_some() || state.plays_elsewhere(),
                state.plays_elsewhere().then(|| match vm.playing_on() {
                    Some(name) => duckify_i18n::tf("player.playing_on", &[("name", &name)]),
                    None => duckify_i18n::t("player.playing_elsewhere"),
                }),
                lyrics_on,
                self.vm.read(cx).volume_openness(),
            ));

        let root =
            div()
                .id("duckify")
                .key_context(SHELL_CONTEXT)
                .track_focus(&self.focus)
                .size_full()
                .flex()
                .bg(c.window_bg)
                .text_color(c.text)
                .text_size(m.text_base)
                .font_family(m.font_family.clone())
                .on_action(cx.listener(|this, _: &TogglePlayback, _, cx| {
                    this.vm.read(cx).app().toggle_pause()
                }))
                .on_action(cx.listener(|this, _: &SeekForward, _, cx| {
                    this.vm.read(cx).app().seek_by(SEEK_STEP, true)
                }))
                .on_action(cx.listener(|this, _: &SeekBackward, _, cx| {
                    this.vm.read(cx).app().seek_by(SEEK_STEP, false)
                }))
                .on_action(cx.listener(|this, _: &NextTrack, _, cx| this.vm.read(cx).app().next()))
                .on_action(
                    cx.listener(|this, _: &PreviousTrack, _, cx| this.vm.read(cx).app().previous()),
                )
                .on_action(cx.listener(Self::focus_search))
                .on_action(cx.listener(|this, _: &ToggleMiniPlayer, window, cx| {
                    mini_player::open(&this.vm, window, cx)
                }))
                .on_action(cx.listener(|this, _: &DialogConfirm, _, cx| this.dialog_key(true, cx)))
                .on_action(cx.listener(|this, _: &DialogCancel, _, cx| this.dialog_key(false, cx)))
                .on_action(cx.listener(|this, _: &OpenSaved, _, cx| {
                    this.vm.update(cx, |s, cx| s.navigate(Route::Saved, cx))
                }))
                .on_action(
                    cx.listener(|this, _: &GoBack, _, cx| this.vm.update(cx, |s, cx| s.back(cx))),
                )
                .on_action(cx.listener(|this, _: &GoForward, _, cx| {
                    this.vm.update(cx, |s, cx| s.forward(cx))
                }))
                .on_click(cx.listener(|this, _, window, cx| {
                    // Klik na polje za pretragu ne sme da mu vrati fokus nazad na
                    // prozor (fokus je dobilo na pritisak, klik stiže na otpuštanje).
                    let search = this.search.read(cx).focus_handle(cx);
                    if !search.contains_focused(window, cx) {
                        this.focus.focus(window, cx)
                    }
                }));

        if windows {
            // The title bar on top; below it the icon rail and the page, on one background.
            root.flex_col()
                .child(self.titlebar_windows(&t, can_back))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h(Pixels::ZERO)
                        .child(sidebar::render(&sidebar_vm, &self.vm, &t))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w(Pixels::ZERO)
                                .h_full()
                                .child(content_column),
                        ),
                )
        } else {
            root.when(!lyrics_full, |d| {
                d.child(sidebar::render(&sidebar_vm, &self.vm, &t))
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(Pixels::ZERO)
                    .h_full()
                    .child(content_column),
            )
        }
        .font_weight(FontWeight::NORMAL)
        .children(popup)
        .children(auth_dialog)
        .children(setup_dialog)
        .children(choice_dialog)
        .children(update_dialog)
    }
}

/// More rows than fit in a window.
const ROWS_BELOW: usize = 50;

/// Pages with a virtual list, which has a scroll of its own.
fn is_song_list(route: &Route) -> bool {
    matches!(route, Route::Saved | Route::Playlist(_) | Route::Album(_))
}

#[cfg(test)]
mod key_tests {
    /// `KeyBinding::new` panikuje na neispravnoj prečici; ovaj test to hvata pre pokretanja.
    #[test]
    fn all_bindings_parse() {
        assert_eq!(super::key_bindings().len(), 12);
    }
}

/// The right panel shown beside the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SideKind {
    Queue,
    Devices,
}

/// How long a closed menu takes to fade out.
const MENU_OUT_SECS: f32 = 0.12;

/// How long the right panel takes to slide in or out.
const SIDE_SECS: f32 = 0.3;

/// How long the lyrics take to glide to the next line.
const LYRICS_GLIDE_SECS: f32 = 0.45;

struct LyricsGlide {
    from: Pixels,
    to: Pixels,
    start: std::time::Instant,
}

/// Scroll offset that puts line `ix` a third of the way down the lyrics view
/// (40% in the full window); `None` before the lines have been laid out.
fn lyrics_target(h: &gpui::ScrollHandle, ix: usize, full: bool) -> Option<Pixels> {
    let item = h.bounds_for_item(ix)?;
    let view = h.bounds();
    if view.size.height <= Pixels::ZERO {
        return None;
    }
    let anchor = view.size.height * if full { 0.4 } else { 0.3 };
    let y = view.top() + anchor - item.top();
    Some(y.clamp(-h.max_offset().y, Pixels::ZERO))
}
