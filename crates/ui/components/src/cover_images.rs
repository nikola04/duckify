//! Decoded covers, shared by all windows. GPUI's own cache would keep every one until
//! the app quits; this one lets go of those not drawn for the longest time.

use gpui::{
    App, AppContext, Entity, Global, ImageCache, ImageCacheError, ImageCacheItem, RenderImage,
    Resource, Window,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How much decoded covers may take while a window is open (a 64 px one takes 16 KB).
const LIMIT: usize = 48 * 1024 * 1024;
/// Every frame draws all covers in view again, so these were in the last one.
const ONE_FRAME: Duration = Duration::from_millis(100);
/// Many covers load at once: they are counted together, once they are decoded.
const TRIM_AFTER: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct CoverImages {
    items: HashMap<Resource, Held>,
    trim_planned: bool,
}

struct Held {
    image: ImageCacheItem,
    drawn: Instant,
}

struct Shared(Entity<CoverImages>);

impl Global for Shared {}

pub(crate) fn cover_images(cx: &mut App) -> Entity<CoverImages> {
    if let Some(images) = cx.try_global::<Shared>() {
        return images.0.clone();
    }
    let images = cx.new(|_| CoverImages::default());
    cx.set_global(Shared(images.clone()));
    images
}

/// Lets go of all decoded covers but those last on screen, so that a window opened
/// again has them at once. The others are read from the disk when shown.
pub fn release_cover_images(cx: &mut App) {
    trim(0, cx);
}

fn trim(limit: usize, cx: &mut App) {
    let Some(images) = cx.try_global::<Shared>().map(|s| s.0.clone()) else {
        return;
    };
    images.update(cx, |images, cx| {
        images.trim_planned = false;
        let held = images.items.iter();
        let held = held.map(|(key, h)| (key.clone(), h.drawn, bytes(&h.image)));
        for key in to_release(held.collect(), limit) {
            if let Some(Ok(image)) = images.items.remove(&key).and_then(|h| h.image.get()) {
                cx.drop_image(image, None);
            }
        }
    });
}

/// Zero while it loads, and for a file that is not a picture.
fn bytes(image: &ImageCacheItem) -> usize {
    let Some(Ok(image)) = image.get() else {
        return 0;
    };
    (0..image.frame_count())
        .filter_map(|i| image.as_bytes(i))
        .map(<[u8]>::len)
        .sum()
}

/// Which pictures (with the time they were last drawn and their size) have to go so that
/// less than `limit` bytes stay: the ones drawn longest ago, but none from the last frame.
fn to_release<K>(mut held: Vec<(K, Instant, usize)>, limit: usize) -> Vec<K> {
    held.sort_by_key(|(_, drawn, _)| std::cmp::Reverse(*drawn));
    let Some(last_frame) = held.first().map(|(_, drawn, _)| *drawn) else {
        return Vec::new();
    };
    let mut total = 0;
    held.into_iter()
        .filter_map(|(key, drawn, bytes)| {
            total += bytes;
            let stays = last_frame - drawn <= ONE_FRAME || total < limit;
            (!stays).then_some(key)
        })
        .collect()
}

impl ImageCache for CoverImages {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let drawn = Instant::now();
        if let Some(held) = self.items.get_mut(resource) {
            held.drawn = drawn;
            return held.image.use_image(window);
        }
        let image = ImageCacheItem::new(resource, cx);
        let result = image.use_image(window);
        self.items.insert(resource.clone(), Held { image, drawn });
        if !std::mem::replace(&mut self.trim_planned, true) {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(TRIM_AFTER).await;
                cx.update(|cx| trim(LIMIT, cx));
            })
            .detach();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pictures of 10 bytes, by how many milliseconds ago they were drawn.
    fn released(ages: &[u64], limit: usize) -> Vec<u64> {
        let now = Instant::now() + Duration::from_secs(3600);
        let held = ages
            .iter()
            .map(|&ms| (ms, now - Duration::from_millis(ms), 10))
            .collect();
        to_release(held, limit)
    }

    #[test]
    fn only_the_last_frame_stays_in_the_background() {
        assert_eq!(released(&[900, 0, 5000, 16, 101], 0), [101, 900, 5000]);
        // The window may have been still for a long time before it was closed.
        assert_eq!(released(&[60_000, 60_016, 70_000], 0), [70_000]);
        assert!(released(&[], 0).is_empty());
    }

    #[test]
    fn over_the_limit_the_ones_drawn_longest_ago_go() {
        assert_eq!(released(&[3000, 0, 1000, 2000], 25), [2000, 3000]);
        assert!(released(&[3000, 0, 1000, 2000], 100).is_empty());
    }

    #[test]
    fn covers_in_view_stay_even_over_the_limit() {
        assert_eq!(released(&[0, 1, 2, 3, 500], 15), [500]);
    }

    #[test]
    fn pictures_that_failed_do_not_stay_in_the_background() {
        let now = Instant::now() + Duration::from_secs(10);
        let old = now - Duration::from_secs(1);
        assert_eq!(
            to_release(vec![("ok", now, 10), ("bad", old, 0)], 0),
            ["bad"]
        );
    }
}
