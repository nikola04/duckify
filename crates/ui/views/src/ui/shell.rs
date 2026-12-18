//! Glavni prozor: sidebar + sadržaj + desni panel + tanka donja traka, i prečice.

use super::{home, notices, player_bar, queue, search, settings, sidebar, track_list};
use crate::shell_vm::{ShellVm, SEEK_STEP};
use crate::vm::{NowPlayingVm, QueueVm, Route, SearchVm, SettingsVm, SidebarVm, TrackListVm};
use duckify_components::{
    IconButton, IconName, TextField, TextFieldEvent, WindowCaption, TEXT_FIELD_CONTEXT,
};
use duckify_theme::{ActiveTheme, PlatformChrome, Theme};
use gpui::{
    actions, div, prelude::*, App, Context, Entity, FocusHandle, Focusable, FontWeight, KeyBinding,
    Pixels, Subscription, Window, WindowControlArea,
};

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
        GoBack,
        GoForward,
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
        KeyBinding::new("space", TogglePlayback, Some(&no_input)),
        KeyBinding::new("right", SeekForward, Some(&no_input)),
        KeyBinding::new("left", SeekBackward, Some(&no_input)),
        KeyBinding::new(sec!("right"), NextTrack, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("left"), PreviousTrack, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("f"), FocusSearch, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("l"), OpenSaved, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("["), GoBack, Some(SHELL_CONTEXT)),
        KeyBinding::new(sec!("]"), GoForward, Some(SHELL_CONTEXT)),
    ]
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(key_bindings());
}

pub struct Shell {
    vm: Entity<ShellVm>,
    search: Entity<TextField>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl Shell {
    pub fn new(vm: Entity<ShellVm>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = format!("{}F", cx.theme().platform.shortcut_prefix());
        let search = cx.new(|cx| TextField::new(cx, "Pesme, albumi, izvođači").with_hint(hint));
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
        Self {
            vm,
            search,
            focus,
            _subs: subs,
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
        let (v1, v2, v3, v4) = (
            self.vm.clone(),
            self.vm.clone(),
            self.vm.clone(),
            self.vm.clone(),
        );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(m.space_2)
            .h(m.titlebar_height)
            .px(m.space_4)
            .border_b_1()
            .border_color(c.separator)
            .window_control_area(WindowControlArea::Drag)
            .child(
                IconButton::new("nav-back", IconName::Back)
                    .color(if can_back { c.text } else { c.text_muted })
                    .on_click(move |_, cx| v1.update(cx, |s, cx| s.back(cx))),
            )
            .child(
                IconButton::new("nav-forward", IconName::Forward)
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
                    .pressed(queue_open)
                    .on_click(move |_, cx| v3.update(cx, |s, cx| s.toggle_queue(cx))),
            )
            .child(
                IconButton::new("open-settings", IconName::Settings)
                    .on_click(move |_, cx| v4.update(cx, |s, cx| s.navigate(Route::Settings, cx))),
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
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(m.space_3)
                    .w(m.sidebar_width - m.space_3)
                    .child(
                        IconButton::new("nav-back", IconName::Back)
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
            .child(div().flex_1())
            .child(
                div()
                    .w(m.search_width)
                    .min_w(Pixels::ZERO)
                    .child(self.search.clone()),
            )
            .child(div().flex_1())
            .child(WindowCaption::new())
    }

    fn focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.update(cx, |s, cx| s.navigate(Route::Search, cx));
        let handle = self.search.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let (c, m) = (t.colors, t.metrics.clone());
        let vm = self.vm.read(cx);
        let state = vm.state();
        let route = vm.route().clone();
        let liked = vm.liked();
        let windows = t.metrics.chrome == PlatformChrome::WindowsCaption;
        let queue_open = vm.queue_open();
        let (can_back, can_fwd) = (vm.history().can_back(), vm.history().can_forward());
        let app = vm.app().clone();

        let sidebar_vm = SidebarVm::from_state(state, &route, windows);
        let now = NowPlayingVm::from_state(state, liked);
        let queue_vm = queue_open.then(|| QueueVm::from_state(state));
        let notices = state.notices.clone();

        let content = match &route {
            Route::Home => {
                let name = match &state.session {
                    duckify_app::SessionStatus::LoggedIn(u) => u.display_name.clone(),
                    _ => None,
                };
                let greeting =
                    name.map_or_else(|| "Dobro došao".to_string(), |n| format!("Zdravo, {n}"));
                home::render(&sidebar_vm, &greeting, &self.vm, &t).into_any_element()
            }
            Route::Search => {
                search::render(&SearchVm::from_state(state, liked), &self.vm, &t).into_any_element()
            }
            Route::Settings => {
                settings::render(&SettingsVm::from_state(state, t.appearance), &self.vm, &t)
                    .into_any_element()
            }
            Route::Saved | Route::Playlist(_) | Route::Album(_) => {
                match TrackListVm::from_state(state, &route, liked) {
                    Some(list) => track_list::render(&list, &self.vm, &t).into_any_element(),
                    None => div().into_any_element(),
                }
            }
        };

        let main_scroll = div()
            .id("content")
            .flex_1()
            .min_w(Pixels::ZERO)
            .h_full()
            .overflow_y_scroll()
            .child(div().pb(m.bar_clearance()).child(content));

        let body = div()
            .flex()
            .flex_1()
            .min_h(Pixels::ZERO)
            .child(main_scroll)
            .when_some(queue_vm, |d, q| d.child(queue::render(&q, &self.vm, &t)));

        let content_column = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(Pixels::ZERO)
            .h_full()
            .when(!windows, |d| {
                d.child(self.header_mac(&t, can_back, can_fwd, queue_open))
            })
            .child(body)
            .child(notices::render(&notices, &app, &t))
            .child(player_bar::render(&now, &self.vm, &app, &t, queue_open));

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
                .on_action(cx.listener(|this, _: &OpenSaved, _, cx| {
                    this.vm.update(cx, |s, cx| s.navigate(Route::Saved, cx))
                }))
                .on_action(
                    cx.listener(|this, _: &GoBack, _, cx| this.vm.update(cx, |s, cx| s.back(cx))),
                )
                .on_action(cx.listener(|this, _: &GoForward, _, cx| {
                    this.vm.update(cx, |s, cx| s.forward(cx))
                }))
                .on_click(cx.listener(|this, _, window, cx| this.focus.focus(window, cx)));

        if windows {
            // Mica pozadina, naslovna traka gore, zaobljen panel sadržaja.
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
                                .bg(c.panel)
                                .rounded_tl(m.radius_lg)
                                .border_t_1()
                                .border_l_1()
                                .border_color(c.separator)
                                .overflow_hidden()
                                .child(content_column),
                        ),
                )
        } else {
            root.child(sidebar::render(&sidebar_vm, &self.vm, &t))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(Pixels::ZERO)
                        .h_full()
                        .bg(c.panel)
                        .child(content_column),
                )
        }
        .font_weight(FontWeight::NORMAL)
    }
}

#[cfg(test)]
mod key_tests {
    /// `KeyBinding::new` panikuje na neispravnoj prečici; ovaj test to hvata pre pokretanja.
    #[test]
    fn all_bindings_parse() {
        assert_eq!(super::key_bindings().len(), 9);
    }
}
