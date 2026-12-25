//! Where the full window was when it closed: one opened later goes on from there.

use crate::vm::{History, Route};
use duckify_app::{KeptPage, ListSource};
use gpui::{App, Global, ListOffset, Pixels, Point};

#[derive(Clone, Debug)]
pub struct LastPage {
    pub history: History,
    pub scroll: PageScroll,
}

impl Global for LastPage {}

/// How far down the page was. The song list is virtual and counts by rows.
#[derive(Clone, Copy, Debug)]
pub enum PageScroll {
    List(ListOffset),
    Page(Point<Pixels>),
}

impl LastPage {
    /// The scroll, if `route` is the page it belongs to.
    pub fn scroll_of(self, route: &Route) -> Option<PageScroll> {
        (self.history.current() == route).then_some(self.scroll)
    }

    /// What of the app's data the page shows.
    pub fn kept(&self) -> Option<KeptPage> {
        match self.history.current() {
            Route::Saved => Some(KeptPage::List(ListSource::Saved)),
            Route::Playlist(id) => Some(KeptPage::List(ListSource::Playlist(id.clone()))),
            Route::Album(id) => Some(KeptPage::List(ListSource::Album(id.clone()))),
            Route::Artist(id) => Some(KeptPage::Artist(id.clone())),
            Route::Search => Some(KeptPage::Search),
            Route::Home
            | Route::Library
            | Route::Lyrics
            | Route::Settings
            | Route::SettingsEqualizer
            | Route::SettingsCrossfade
            | Route::SettingsProxy => None,
        }
    }
}

/// For the window that opens; the next one gets what this one leaves.
pub fn take(cx: &mut App) -> Option<LastPage> {
    cx.has_global::<LastPage>()
        .then(|| cx.remove_global::<LastPage>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    fn at(route: Route) -> LastPage {
        let mut history = History::default();
        history.push(Route::Library);
        history.push(route);
        LastPage {
            history,
            scroll: PageScroll::Page(point(px(0.), px(-300.))),
        }
    }

    #[test]
    fn scroll_comes_back_only_on_its_page() {
        let last = at(Route::Artist("a".into()));
        assert!(last.clone().scroll_of(&Route::Home).is_none());
        assert!(last.clone().scroll_of(&Route::Artist("b".into())).is_none());
        assert!(last.scroll_of(&Route::Artist("a".into())).is_some());
    }

    #[test]
    fn only_the_data_of_the_open_page_is_kept() {
        assert_eq!(
            at(Route::Playlist("p".into())).kept(),
            Some(KeptPage::List(ListSource::Playlist("p".into())))
        );
        assert_eq!(at(Route::Search).kept(), Some(KeptPage::Search));
        // Home and the library show what is never freed.
        assert_eq!(at(Route::Home).kept(), None);
    }
}
