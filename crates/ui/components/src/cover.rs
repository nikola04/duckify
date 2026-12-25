//! Omot: prava slika kad je na disku, a do tada neutralni sivi gradijent
//! (on ostaje i ispod slike dok se učitava).

use duckify_theme::{cover_gradient, ActiveTheme};
use gpui::{
    div, hsla, img, linear_color_stop, linear_gradient, prelude::*, App, Entity, Global, ObjectFit,
    Pixels, RetainAllImageCache, SharedString, Window,
};
use std::path::PathBuf;
use std::sync::Arc;

/// Odakle omoti dolaze: URL → putanja na disku (ili `None` dok se ne preuzme).
/// Postavlja ga sastavljač aplikacije; bez njega se crtaju samo gradijenti.
#[derive(Clone)]
pub struct Covers(pub Arc<CoverLookup>);

/// URL → lokalna putanja omota.
pub type CoverLookup = dyn Fn(&str) -> Option<PathBuf> + Send + Sync;

impl Global for Covers {}

/// Decoded covers, shared by all windows. GPUI's own cache would keep them until the
/// app quits; this one can be let go.
struct CoverImages(Entity<RetainAllImageCache>);

impl Global for CoverImages {}

fn cover_images(cx: &mut App) -> Entity<RetainAllImageCache> {
    if let Some(images) = cx.try_global::<CoverImages>() {
        return images.0.clone();
    }
    let images = RetainAllImageCache::new(cx);
    cx.set_global(CoverImages(images.clone()));
    images
}

/// Lets go of the decoded covers; they are read from the disk again when shown.
pub fn release_cover_images(cx: &mut App) {
    if cx.has_global::<CoverImages>() {
        cx.remove_global::<CoverImages>();
    }
}

#[derive(IntoElement)]
pub struct Cover {
    seed: SharedString,
    url: Option<SharedString>,
    size: Pixels,
    radius: Option<Pixels>,
}

impl Cover {
    pub fn new(seed: impl Into<SharedString>, size: Pixels) -> Self {
        Self {
            seed: seed.into(),
            url: None,
            size,
            radius: None,
        }
    }

    /// URL slike (Spotify CDN).
    pub fn url(mut self, url: Option<impl Into<SharedString>>) -> Self {
        self.url = url.map(Into::into);
        self
    }

    pub fn radius(mut self, r: Pixels) -> Self {
        self.radius = Some(r);
        self
    }
}

impl RenderOnce for Cover {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = &cx.theme().metrics;
        let radius = self.radius.unwrap_or(m.radius_sm);
        let (from, to) = cover_gradient(&self.seed);
        let from = hsla(0., 0., from.l, from.a);
        let to = hsla(0., 0., to.l, to.a);
        let path = self
            .url
            .as_ref()
            .zip(cx.try_global::<Covers>())
            .and_then(|(url, covers)| (covers.0)(url));
        div()
            .flex_none()
            .size(self.size)
            .rounded(radius)
            .overflow_hidden()
            .bg(linear_gradient(
                135.,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            ))
            .when_some(path, |d, p| {
                d.child(
                    img(p)
                        .image_cache(&cover_images(cx))
                        .size_full()
                        .rounded(radius)
                        .object_fit(ObjectFit::Cover),
                )
            })
    }
}
