//! Navigacija između ekrana sa istorijom (nazad / napred).

use duckify_domain::{AlbumId, ArtistId, PlaylistId};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Route {
    #[default]
    Home,
    Saved,
    Playlist(PlaylistId),
    Album(AlbumId),
    Artist(ArtistId),
    Search,
    Settings,
    /// Equalizer settings, nested under the Settings screen.
    SettingsEqualizer,
    /// Crossfade settings, nested under the Settings screen.
    SettingsCrossfade,
    /// Proxy settings, nested under the Settings screen.
    SettingsProxy,
    /// Everything in the library (Liked Songs, folders, playlists).
    Library,
    /// Lyrics of the playing song, filling the main view.
    Lyrics,
}

/// Istorija ekrana kao u pregledaču.
#[derive(Clone, Debug, Default)]
pub struct History {
    back: Vec<Route>,
    forward: Vec<Route>,
    current: Route,
}

impl History {
    pub fn current(&self) -> &Route {
        &self.current
    }

    /// Ide na novi ekran. Vraća `false` ako smo već tu.
    pub fn push(&mut self, route: Route) -> bool {
        if route == self.current {
            return false;
        }
        let prev = std::mem::replace(&mut self.current, route);
        self.back.push(prev);
        self.forward.clear();
        true
    }

    pub fn back(&mut self) -> bool {
        match self.back.pop() {
            Some(r) => {
                let cur = std::mem::replace(&mut self.current, r);
                self.forward.push(cur);
                true
            }
            None => false,
        }
    }

    pub fn forward(&mut self) -> bool {
        match self.forward.pop() {
            Some(r) => {
                let cur = std::mem::replace(&mut self.current, r);
                self.back.push(cur);
                true
            }
            None => false,
        }
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_and_forward() {
        let mut h = History::default();
        assert!(h.push(Route::Saved));
        assert!(!h.push(Route::Saved));
        assert!(h.push(Route::Search));
        assert!(h.back());
        assert_eq!(h.current(), &Route::Saved);
        assert!(h.can_forward());
        assert!(h.forward());
        assert_eq!(h.current(), &Route::Search);
        h.back();
        h.push(Route::Settings);
        assert!(!h.can_forward(), "novi ekran briše 'napred'");
        assert!(h.back() && h.back());
        assert_eq!(h.current(), &Route::Home);
        assert!(!h.back());
    }

    #[test]
    fn equalizer_subscreen_participates_in_global_history() {
        let mut h = History::default();
        assert!(h.push(Route::Settings));
        assert!(h.push(Route::SettingsEqualizer));
        assert!(h.back());
        assert_eq!(h.current(), &Route::Settings);
        assert!(h.forward());
        assert_eq!(h.current(), &Route::SettingsEqualizer);
    }
}
