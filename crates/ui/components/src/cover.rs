//! Omot: plavo-ljubičasti gradijent izveden iz ID-ja (dok slike ne stignu).

use duckify_theme::{cover_gradient, ActiveTheme};
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, App, Pixels, SharedString, Window,
};

#[derive(IntoElement)]
pub struct Cover {
    seed: SharedString,
    size: Pixels,
    radius: Option<Pixels>,
}

impl Cover {
    pub fn new(seed: impl Into<SharedString>, size: Pixels) -> Self {
        Self {
            seed: seed.into(),
            size,
            radius: None,
        }
    }

    pub fn radius(mut self, r: Pixels) -> Self {
        self.radius = Some(r);
        self
    }
}

impl RenderOnce for Cover {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = &cx.theme().metrics;
        let (from, to) = cover_gradient(&self.seed);
        div()
            .flex_none()
            .size(self.size)
            .rounded(self.radius.unwrap_or(m.radius_sm))
            .bg(linear_gradient(
                135.,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            ))
    }
}
