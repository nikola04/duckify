//! Dugmad prozora za Windows (minimizuj, uvećaj, zatvori), desno u naslovnoj traci.
//!
//! Sistem prepoznaje zone preko `WindowControlArea`, pa klikove obrađuje sam
//! (uključujući Snap Layouts na dugmetu "uvećaj").

use crate::{Icon, IconName};
use duckify_theme::ActiveTheme;
use gpui::{div, prelude::*, App, Window, WindowControlArea};

#[derive(IntoElement, Default)]
pub struct WindowCaption;

impl WindowCaption {
    pub fn new() -> Self {
        Self
    }
}

impl RenderOnce for WindowCaption {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (t.colors, t.metrics.clone());
        let button = |id: &'static str, icon: IconName, area: WindowControlArea| {
            let close = area == WindowControlArea::Close;
            let (hover_bg, hover_fg) = if close {
                (c.caption_close_hover, gpui::white())
            } else {
                (c.hover, c.text)
            };
            let button = div()
                .id(id)
                .group(id)
                .flex()
                .items_center()
                .justify_center()
                .w(m.caption_button_width)
                .h_full()
                .hover(move |s| s.bg(hover_bg))
                .child(
                    div()
                        .text_color(c.text)
                        .group_hover(id, move |s| s.text_color(hover_fg))
                        .child(Icon::new(icon).size(m.icon_md).color(c.text)),
                );
            match area {
                WindowControlArea::Min => button.on_click(|_, window, _| window.minimize_window()),
                WindowControlArea::Close => button.on_click(|_, window, _| window.remove_window()),
                // Keep the native hit-test zone for maximize and Snap Layouts.
                WindowControlArea::Max => button.window_control_area(area),
                WindowControlArea::Drag => button,
            }
        };
        div()
            .flex()
            .h_full()
            .flex_none()
            .child(button(
                "win-min",
                IconName::WinMinimize,
                WindowControlArea::Min,
            ))
            .child(button(
                "win-max",
                IconName::WinMaximize,
                WindowControlArea::Max,
            ))
            .child(button(
                "win-close",
                IconName::WinClose,
                WindowControlArea::Close,
            ))
    }
}
