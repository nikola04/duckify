//! Mini player: a small window above all others, also those of other apps, with the
//! current song, its progress and the playback buttons.

use super::shell::{
    NextTrack, PreviousTrack, SeekBackward, SeekForward, ToggleMiniPlayer, TogglePlayback,
    SHELL_CONTEXT,
};
use crate::shell_vm::{ShellVm, SEEK_STEP};
use crate::vm::{track_cover, NowPlayingVm, COVER_MEDIUM};
use duckify_components::{Cover, IconButton, IconName, ThinSlider};
use duckify_theme::ActiveTheme;
use gpui::{
    div, point, prelude::*, px, App, Bounds, Context, DisplayId, Entity, FocusHandle, FontWeight,
    Global, MouseButton, Pixels, Point, Size, Subscription, Window, WindowControlArea, WindowKind,
    WindowOptions,
};

const SIZE: Size<Pixels> = Size {
    width: px(340.),
    height: px(124.),
};
/// From the edges of the screen, where it opens the first time.
const MARGIN: Pixels = px(20.);
const COVER: Pixels = px(72.);
const TIME_WIDTH: Pixels = px(38.);

/// Where the user left the mini player, for the next time it opens in this run.
#[derive(Clone, Copy)]
struct LastPlace {
    display: Option<DisplayId>,
    origin: Point<Pixels>,
}

impl Global for LastPlace {}

/// Origin inside `screen`: the remembered one, or the bottom right corner.
fn place(screen: Bounds<Pixels>, last: Option<Point<Pixels>>) -> Point<Pixels> {
    let limit = screen.bottom_right() - point(SIZE.width, SIZE.height);
    let at = last.unwrap_or(limit - point(MARGIN, MARGIN));
    point(
        at.x.min(limit.x).max(screen.left()),
        at.y.min(limit.y).max(screen.top()),
    )
}

fn options(main: &Window, cx: &App) -> WindowOptions {
    let last = cx.try_global::<LastPlace>().and_then(|last| {
        let display = cx
            .displays()
            .into_iter()
            .find(|d| Some(d.id()) == last.display)?;
        Some((display, Some(last.origin)))
    });
    let spot = last
        .or_else(|| Some((main.display(cx)?, None)))
        .or_else(|| Some((cx.primary_display()?, None)));
    WindowOptions {
        window_bounds: spot.as_ref().map(|(display, origin)| {
            gpui::WindowBounds::Windowed(Bounds::new(
                place(display.visible_bounds(), *origin),
                SIZE,
            ))
        }),
        display_id: spot.map(|(display, _)| display.id()),
        // No system title bar; the whole window can be dragged.
        titlebar: None,
        app_owns_titlebar_drag: true,
        // The only kind that stays above other apps on both macOS and Windows.
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("duckify".into()),
        ..Default::default()
    }
}

/// Opens the mini player and minimizes the full window (`main`).
pub fn open(shell: &Entity<ShellVm>, main: &mut Window, cx: &mut App) {
    let opened = cx.windows().iter().find_map(|w| w.downcast::<MiniPlayer>());
    if let Some(mini) = opened {
        if mini
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            main.minimize_window();
            return;
        }
    }
    let vm = shell.clone();
    let opening = cx.open_window(options(main, cx), move |window, cx| {
        cx.new(|cx| MiniPlayer::new(vm, window, cx))
    });
    let main = main.window_handle();
    cx.spawn(async move |cx| match opening.await {
        Ok(_) => {
            let _ = main.update(cx, |_, window, _| window.minimize_window());
        }
        Err(error) => tracing::warn!(%error, "could not open the mini player"),
    })
    .detach();
}

pub struct MiniPlayer {
    vm: Entity<ShellVm>,
    focus: FocusHandle,
    _subs: [Subscription; 2],
}

impl MiniPlayer {
    fn new(vm: Entity<ShellVm>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let subs = [
            cx.observe(&vm, |_, _, cx| cx.notify()),
            cx.observe_window_bounds(window, |_, window, cx| {
                let display = window.display(cx).map(|d| d.id());
                let origin = window.bounds().origin;
                cx.set_global(LastPlace { display, origin });
            }),
        ];
        Self {
            vm,
            focus,
            _subs: subs,
        }
    }

    /// Back to the full window.
    fn expand(vm: &Entity<ShellVm>, window: &mut Window, cx: &mut App) {
        let app = vm.read(cx).app().clone();
        crate::show_or_open_main_window(app, cx);
        window.remove_window();
    }
}

impl Render for MiniPlayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let (c, m) = (t.colors, t.metrics.clone());
        let shell = self.vm.read(cx);
        let now = NowPlayingVm::from_state(shell.state(), shell.liked());
        // The small one is too coarse for this size.
        let cover = shell
            .state()
            .current_track()
            .and_then(|t| track_cover(t, COVER_MEDIUM));
        let app = shell.app().clone();
        let artists = now
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");

        let expand = self.vm.clone();
        let window_buttons = div()
            .flex()
            .flex_none()
            // The buttons do not drag the window.
            .occlude()
            .mr(px(-5.))
            .child(
                IconButton::new("mini-expand", IconName::Expand)
                    .size(px(24.))
                    .icon_size(px(14.))
                    .on_click(move |window, cx| Self::expand(&expand, window, cx)),
            )
            .child(
                IconButton::new("mini-close", IconName::Close)
                    .size(px(24.))
                    .icon_size(px(14.))
                    .on_click(|window, _| window.remove_window()),
            );

        let (previous, toggle, next, seek) = (app.clone(), app.clone(), app.clone(), app);
        let controls = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(m.space_2)
            // The icon, not the button around it, lines up with the title.
            .ml(px(-7.))
            .occlude()
            .child(
                IconButton::new("mini-prev", IconName::Previous)
                    .size(px(30.))
                    .icon_size(m.icon_sm)
                    .color(c.text)
                    .on_click(move |_, _| previous.previous()),
            )
            .child(
                IconButton::new(
                    "mini-play",
                    if now.playing {
                        IconName::Pause
                    } else {
                        IconName::Play
                    },
                )
                .size(px(34.))
                .icon_size(px(20.))
                .color(c.text)
                .on_click(move |_, _| toggle.toggle_pause()),
            )
            .child(
                IconButton::new("mini-next", IconName::Next)
                    .size(px(30.))
                    .icon_size(m.icon_sm)
                    .color(c.text)
                    .on_click(move |_, _| next.next()),
            );

        let time = |text: String| {
            div()
                .flex()
                .flex_none()
                .w(TIME_WIDTH)
                .whitespace_nowrap()
                .text_size(m.text_xs)
                .text_color(c.text_muted)
                .child(text)
        };
        let seek_vm = now.clone();
        let progress = div()
            .flex()
            .items_center()
            .gap(m.space_2)
            .child(time(now.position_text.clone()))
            .child(div().flex().flex_1().min_w_0().occlude().child(
                ThinSlider::new("mini-progress", now.progress).on_commit(move |f, _, _| {
                    if let Some(position) = seek_vm.seek_target(f) {
                        seek.seek(position);
                    }
                }),
            ))
            .child(time(now.duration_text.clone()).justify_end());

        let song = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(m.space_2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(now.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(m.text_small)
                                    .text_color(c.text_muted)
                                    .child(artists),
                            ),
                    )
                    .child(window_buttons),
            )
            .child(div().flex().child(controls));

        div()
            .id("mini-player")
            // The same shortcuts as in the full window.
            .key_context(SHELL_CONTEXT)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &TogglePlayback, _, cx| {
                    this.vm.read(cx).app().toggle_pause()
                }),
            )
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
            .on_action(cx.listener(|this, _: &ToggleMiniPlayer, window, cx| {
                Self::expand(&this.vm, window, cx)
            }))
            // Dragging: Windows asks for the area, macOS wants to be told.
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .p(m.space_4)
            .bg(c.window_bg)
            .border_1()
            .border_color(c.separator)
            .text_color(c.text)
            .text_size(m.text_base)
            .line_height(gpui::relative(1.3))
            .font_family(m.font_family.clone())
            .child(
                div()
                    .flex()
                    .gap(m.space_4)
                    .h(COVER)
                    .child(
                        Cover::new(now.cover_seed.clone(), COVER)
                            .url(cover)
                            .radius(m.radius_lg),
                    )
                    .child(song),
            )
            .child(progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn opens_in_the_corner_or_where_it_was() {
        let screen = Bounds::new(point(px(0.), px(25.)), size(px(1440.), px(800.)));
        assert_eq!(place(screen, None), point(px(1080.), px(681.)));
        let last = point(px(200.), px(300.));
        assert_eq!(place(screen, Some(last)), last);
    }

    #[test]
    fn stays_on_the_screen() {
        // The second screen of Windows, left of the first one.
        let screen = Bounds::new(point(px(-1000.), px(0.)), size(px(1000.), px(700.)));
        let at = |x: f32, y: f32| place(screen, Some(point(px(x), px(y))));
        assert_eq!(at(900., 900.), point(px(-340.), px(576.)));
        assert_eq!(at(-3000., -50.), point(px(-1000.), px(0.)));
    }
}
