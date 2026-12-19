//! Small reusable loading indicator.

use crate::IconName;
use duckify_theme::ActiveTheme;
use gpui::{
    prelude::*, svg, Animation, AnimationExt, App, Pixels, Radians, RenderOnce, SharedString,
    Transformation, Window,
};

#[derive(IntoElement)]
pub struct Spinner {
    id: SharedString,
    size: Option<Pixels>,
}

impl Spinner {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            size: None,
        }
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size.unwrap_or(cx.theme().metrics.icon_md);
        let color = cx.theme().colors.text_muted;
        svg()
            .path(IconName::Loading.path())
            .size(size)
            .text_color(color)
            .with_animation(
                SharedString::from(format!("spinner-{}", self.id)),
                Animation::new(std::time::Duration::from_millis(800)).repeat_synced(),
                |spinner, progress| {
                    spinner.with_transformation(Transformation::rotate(Radians(
                        progress * std::f32::consts::TAU,
                    )))
                },
            )
    }
}
