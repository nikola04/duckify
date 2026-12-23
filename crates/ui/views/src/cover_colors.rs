//! Keeps the theme in the colors of the current song's cover, while that palette is
//! chosen in Settings. The colors change with a short fade (at once if the system asks for
//! less motion).

use crate::shell_vm::ShellVm;
use crate::vm::{track_cover, COVER_SMALL};
use duckify_components::Covers;
use duckify_theme::{AccentPalette, ActiveTheme, CoverColor, Theme};
use gpui::{ease_in_out, AppContext, BorrowAppContext, Context, Task};
use std::path::Path;
use std::time::{Duration, Instant};

const FADE: Duration = Duration::from_millis(700);
const FRAME: Duration = Duration::from_millis(16);
/// How long the colors of the previous song stay while the new cover is on its way.
const COVER_WAIT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(crate) struct CoverColors {
    /// Cover followed now; the inner `None` = the song has no cover.
    url: Option<Option<String>>,
    /// The picture was found on the disk.
    found: bool,
    /// Waiting for the picture, or reading it.
    pending: Option<Task<()>>,
    fade: Option<Task<()>>,
}

impl CoverColors {
    pub(crate) fn stop_fade(&mut self) {
        self.fade = None;
    }
}

/// Leading color of a picture file.
fn read_color(path: &Path) -> Option<CoverColor> {
    let picture = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .map_err(|e| tracing::debug!(error = %e, "cover not readable"))
        .ok()?
        .into_rgb8();
    CoverColor::from_rgb(&picture, picture.width() as usize)
}

impl ShellVm {
    /// Starts following the cover from whatever colors are shown now.
    pub(crate) fn follow_cover(&mut self, cx: &mut Context<Self>) {
        cx.update_global::<Theme, _>(|theme, _| theme.accent_palette = AccentPalette::Cover);
        self.sync_cover_colors(cx);
    }

    /// Called on every change of state and whenever a cover arrives.
    pub(crate) fn sync_cover_colors(&mut self, cx: &mut Context<Self>) {
        if cx.theme().accent_palette != AccentPalette::Cover {
            return;
        }
        let track = self.state().current_track();
        if track.is_none() && self.state().playback.track.is_some() {
            // The song is not known yet; its cover follows in a moment.
            return;
        }
        let url = track.and_then(|t| track_cover(t, COVER_SMALL));
        if self.cover_colors.url.as_ref() != Some(&url) {
            self.cover_colors.url = Some(url.clone());
            self.cover_colors.found = false;
            self.cover_colors.pending = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(COVER_WAIT).await;
                let _ = this.update(cx, |vm, cx| vm.fade_to_cover(None, cx));
            }));
        }
        if self.cover_colors.found {
            return;
        }
        let path = url
            .zip(cx.try_global::<Covers>())
            .and_then(|(url, covers)| (covers.0)(&url));
        if let Some(path) = path {
            self.cover_colors.found = true;
            let color = cx.background_spawn(async move { read_color(&path) });
            self.cover_colors.pending = Some(cx.spawn(async move |this, cx| {
                let color = color.await;
                let _ = this.update(cx, |vm, cx| vm.fade_to_cover(color, cx));
            }));
        }
    }

    fn fade_to_cover(&mut self, cover: Option<CoverColor>, cx: &mut Context<Self>) {
        let from = cx.theme().colors;
        let target = cx.theme().with_cover(cover);
        let to = target.colors;
        if from == to {
            self.cover_colors.fade = None;
            return;
        }
        if cx.reduce_motion() {
            self.cover_colors.fade = None;
            cx.set_global(target);
            cx.notify();
            return;
        }
        // The new cover is remembered at once, so light/dark can change mid-fade.
        cx.set_global(Theme {
            colors: from,
            ..target
        });
        let start = Instant::now();
        self.cover_colors.fade = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(FRAME).await;
            let progress = (start.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.);
            let alive = this.update(cx, |_, cx| {
                let colors = if progress < 1. {
                    from.blend(&to, ease_in_out(progress))
                } else {
                    to
                };
                cx.update_global::<Theme, _>(|theme, _| theme.colors = colors);
                cx.notify();
            });
            if alive.is_err() || progress >= 1. {
                break;
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_is_read_from_a_picture_whatever_its_name_says() {
        let path = std::env::temp_dir().join(format!("duckify-cover-{}.jpg", std::process::id()));
        let save = |rgb| {
            image::RgbImage::from_pixel(64, 64, image::Rgb(rgb))
                .save_with_format(&path, image::ImageFormat::Png)
                .unwrap();
        };
        save([200, 40, 40]);
        assert!(read_color(&path).is_some());
        save([90, 90, 90]);
        assert_eq!(read_color(&path), None);
        std::fs::write(&path, b"not a picture").unwrap();
        assert_eq!(read_color(&path), None);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read_color(&path), None);
    }
}
