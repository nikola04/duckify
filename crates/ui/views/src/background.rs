//! Frees memory while Duckify only plays in the background, with no window open. What
//! the last window showed stays, so that it opens again as it was.

use crate::last_page::LastPage;
use duckify_app::AppHandle;
use duckify_components::release_cover_images;
use gpui::App;
use std::time::Duration;

/// A window opened again this soon finds everything still loaded.
const GRACE: Duration = Duration::from_secs(5);

/// Watches for the last window to close. The mini player counts as a window.
pub(crate) fn install(app: AppHandle, cx: &mut App) {
    cx.on_window_closed(move |cx, _| {
        if !cx.windows().is_empty() {
            return;
        }
        let app = app.clone();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(GRACE).await;
            cx.update(|cx| {
                if cx.windows().is_empty() {
                    release_cover_images(cx);
                    app.free_memory(cx.try_global::<LastPage>().and_then(LastPage::kept));
                    tracing::debug!("memory freed in the background");
                }
            });
        })
        .detach();
    })
    .detach();
}
