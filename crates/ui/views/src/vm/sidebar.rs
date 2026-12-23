//! Sidebar: sekcije i plejliste. Uvek je izabrana najviše jedna stavka.

use super::{LibraryLayout, Route};
use duckify_app::{AppState, Loadable};
use duckify_domain::PlaylistId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavSection {
    Home,
    Saved,
    Library,
    Search,
    Settings,
}

impl NavSection {
    pub fn route(self) -> Route {
        match self {
            Self::Home => Route::Home,
            Self::Saved => Route::Saved,
            Self::Library => Route::Library,
            Self::Search => Route::Search,
            Self::Settings => Route::Settings,
        }
    }

    pub fn label(self) -> String {
        duckify_i18n::t(match self {
            Self::Home => "nav.home",
            Self::Saved => "nav.saved",
            Self::Library => "nav.library",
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
    /// "Playlist · owner".
    pub subtitle: String,
    pub selected: bool,
    /// Number of tracks (as Spotify reports it).
    pub tracks: u32,
    pub cover_url: Option<String>,
    pub cover_url_large: Option<String>,
    /// Folder holding it (`None` = top level).
    pub folder: Option<u64>,
}

/// One row of the library in the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryEntry {
    Saved {
        selected: bool,
    },
    Folder {
        id: u64,
        name: String,
        open: bool,
        children: Vec<PlaylistEntry>,
    },
    Playlist(PlaylistEntry),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarVm {
    pub nav: Vec<NavEntry>,
    /// Every playlist in Spotify's order (home screen, menus).
    pub playlists: Vec<PlaylistEntry>,
    /// Liked Songs, folders, then top-level playlists.
    pub library: Vec<LibraryEntry>,
    pub loading: bool,
    pub error: Option<String>,
}

impl SidebarVm {
    /// `settings_in_nav`: Settings sits at the bottom of the icon rail.
    pub fn from_state(
        s: &AppState,
        route: &Route,
        settings_in_nav: bool,
        layout: &LibraryLayout,
    ) -> Self {
        let mut sections = vec![NavSection::Home, NavSection::Saved, NavSection::Library];
        if settings_in_nav {
            sections.push(NavSection::Settings);
        }
        let nav = sections
            .into_iter()
            .map(|section| NavEntry {
                section,
                selected: &section.route() == route
                    || (section == NavSection::Settings
                        && matches!(
                            route,
                            Route::SettingsEqualizer
                                | Route::SettingsCrossfade
                                | Route::SettingsProxy
                        )),
            })
            .collect();
        let (playlists, loading, error) = match &s.library.playlists {
            Loadable::Loaded(ps) => (
                ps.iter()
                    .map(|p| PlaylistEntry {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        subtitle: duckify_i18n::tf(
                            "sidebar.by",
                            &[(
                                "owner",
                                &p.owner
                                    .display_name
                                    .clone()
                                    .unwrap_or_else(|| p.owner.id.to_string()),
                            )],
                        ),
                        folder: layout.folder_of(&p.id),
                        tracks: p.total_tracks,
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
        let mut library = vec![LibraryEntry::Saved {
            selected: *route == Route::Saved,
        }];
        library.extend(layout.folders.iter().map(|f| {
            LibraryEntry::Folder {
                id: f.id,
                name: f.name.clone(),
                open: f.open,
                // Spotify's order inside a folder too; deleted playlists drop out.
                children: playlists
                    .iter()
                    .filter(|p| p.folder == Some(f.id))
                    .cloned()
                    .collect(),
            }
        }));
        library.extend(
            playlists
                .iter()
                .filter(|p| p.folder.is_none())
                .cloned()
                .map(LibraryEntry::Playlist),
        );
        Self {
            nav,
            playlists,
            library,
            loading,
            error,
        }
    }

    pub fn selected_count(&self) -> usize {
        let lib = self
            .library
            .iter()
            .map(|e| match e {
                // Liked Songs is also a rail button; count it once.
                LibraryEntry::Saved { .. } => 0,
                LibraryEntry::Folder { children, .. } => {
                    children.iter().filter(|p| p.selected).count()
                }
                LibraryEntry::Playlist(p) => usize::from(p.selected),
            })
            .sum::<usize>();
        self.nav.iter().filter(|n| n.selected).count() + lib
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
            Route::SettingsEqualizer,
            Route::SettingsCrossfade,
            Route::SettingsProxy,
        ] {
            let vm = SidebarVm::from_state(&s, &route, true, &LibraryLayout::default());
            assert_eq!(vm.selected_count(), 1, "{route:?}");
        }
        let vm = SidebarVm::from_state(
            &s,
            &Route::Playlist(PlaylistId::new("p2")),
            false,
            &LibraryLayout::default(),
        );
        assert!(vm.playlists[1].selected && !vm.playlists[0].selected);
        assert_eq!(vm.nav.len(), 3);
    }

    #[test]
    fn folders_hold_their_playlists() {
        let mut s = AppState::default();
        s.library.playlists =
            Loadable::Loaded(vec![fake_playlist("p1", "A"), fake_playlist("p2", "B")]);
        let mut layout = LibraryLayout::default();
        let f = layout.create_folder("F".into());
        layout.move_playlist(&PlaylistId::new("p2"), Some(f));
        let vm = SidebarVm::from_state(&s, &Route::Home, false, &layout);
        assert!(matches!(vm.library[0], LibraryEntry::Saved { .. }));
        let LibraryEntry::Folder { children, .. } = &vm.library[1] else {
            panic!("folder expected");
        };
        assert_eq!(children.len(), 1);
        assert!(matches!(&vm.library[2], LibraryEntry::Playlist(p) if p.id.as_str() == "p1"));
        assert_eq!(vm.library.len(), 3);
    }
}
