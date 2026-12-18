//! Sidebar: sekcije i plejliste. Uvek je izabrana najviše jedna stavka.

use super::Route;
use duckify_app::{AppState, Loadable};
use duckify_domain::PlaylistId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavSection {
    Home,
    Saved,
    Search,
    Settings,
}

impl NavSection {
    pub fn route(self) -> Route {
        match self {
            Self::Home => Route::Home,
            Self::Saved => Route::Saved,
            Self::Search => Route::Search,
            Self::Settings => Route::Settings,
        }
    }

    pub fn label(self) -> String {
        duckify_i18n::t(match self {
            Self::Home => "nav.home",
            Self::Saved => "nav.saved",
            Self::Search => "nav.search",
            Self::Settings => "nav.settings",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavEntry {
    pub section: NavSection,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistEntry {
    pub id: PlaylistId,
    pub name: String,
    pub selected: bool,
    pub cover_url: Option<String>,
    pub cover_url_large: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarVm {
    pub nav: Vec<NavEntry>,
    pub playlists: Vec<PlaylistEntry>,
    pub loading: bool,
    pub error: Option<String>,
}

impl SidebarVm {
    /// `settings_in_nav`: Windows drži Podešavanja dole u navigaciji.
    pub fn from_state(s: &AppState, route: &Route, settings_in_nav: bool) -> Self {
        let mut sections = vec![NavSection::Home, NavSection::Saved, NavSection::Search];
        if settings_in_nav {
            sections.push(NavSection::Settings);
        }
        let nav = sections
            .into_iter()
            .map(|section| NavEntry {
                section,
                selected: &section.route() == route,
            })
            .collect();
        let (playlists, loading, error) = match &s.library.playlists {
            Loadable::Loaded(ps) => (
                ps.iter()
                    .map(|p| PlaylistEntry {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        selected: matches!(route, Route::Playlist(id) if *id == p.id),
                        cover_url: super::image_url(&p.images, super::COVER_SMALL),
                        cover_url_large: super::image_url(&p.images, super::COVER_MEDIUM),
                    })
                    .collect(),
                false,
                None,
            ),
            Loadable::Loading | Loadable::NotLoaded => (Vec::new(), true, None),
            Loadable::Failed(e) => (Vec::new(), false, Some(e.clone())),
        };
        Self {
            nav,
            playlists,
            loading,
            error,
        }
    }

    pub fn selected_count(&self) -> usize {
        self.nav.iter().filter(|n| n.selected).count()
            + self.playlists.iter().filter(|p| p.selected).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::fake_playlist;

    #[test]
    fn only_one_selected() {
        let mut s = AppState::default();
        s.library.playlists =
            Loadable::Loaded(vec![fake_playlist("p1", "A"), fake_playlist("p2", "B")]);
        for route in [
            Route::Home,
            Route::Saved,
            Route::Playlist(PlaylistId::new("p2")),
            Route::Settings,
        ] {
            let vm = SidebarVm::from_state(&s, &route, true);
            assert_eq!(vm.selected_count(), 1, "{route:?}");
        }
        let vm = SidebarVm::from_state(&s, &Route::Playlist(PlaylistId::new("p2")), false);
        assert!(vm.playlists[1].selected && !vm.playlists[0].selected);
        assert_eq!(vm.nav.len(), 3);
    }
}
