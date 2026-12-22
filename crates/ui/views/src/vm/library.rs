//! Library folders. Spotify's Web API does not expose playlist folders, so they
//! are kept by Duckify on this computer (`library.json` in the config folder).
//! A playlist is in at most one folder; one not in any folder sits at the top level.

use duckify_domain::PlaylistId;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryLayout {
    #[serde(default)]
    pub folders: Vec<Folder>,
    #[serde(default)]
    next_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub playlists: Vec<PlaylistId>,
    /// Shown expanded in the sidebar.
    #[serde(default = "yes")]
    pub open: bool,
}

fn yes() -> bool {
    true
}

impl LibraryLayout {
    /// Reads the layout; a missing or unreadable file is an empty layout.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| {
                serde_json::from_slice(&b)
                    .map_err(|e| tracing::warn!(error = %e, "library layout unreadable"))
                    .ok()
            })
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let r = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
                // Prvo pored, pa preimenovanje: prekid usred upisa ne sme da obriše
                // korisnikove foldere.
                let tmp = path.with_extension("tmp");
                std::fs::write(&tmp, bytes)?;
                std::fs::rename(&tmp, path)
            });
        if let Err(e) = r {
            tracing::warn!(error = %e, "library layout not saved");
        }
    }

    /// New folder at the top; returns its id.
    pub fn create_folder(&mut self, name: String) -> u64 {
        self.next_id = self
            .next_id
            .max(self.folders.iter().map(|f| f.id).max().unwrap_or(0))
            + 1;
        let id = self.next_id;
        self.folders.insert(
            0,
            Folder {
                id,
                name,
                playlists: Vec::new(),
                open: true,
            },
        );
        id
    }

    /// Unique default name: "New folder", "New folder 2", ...
    pub fn fresh_name(&self, base: &str) -> String {
        let taken = |n: &str| self.folders.iter().any(|f| f.name == n);
        if !taken(base) {
            return base.to_string();
        }
        (2..)
            .map(|i| format!("{base} {i}"))
            .find(|n| !taken(n))
            .unwrap_or_else(|| base.to_string())
    }

    pub fn rename(&mut self, id: u64, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if let Some(f) = self.folders.iter_mut().find(|f| f.id == id) {
            f.name = name.to_string();
        }
    }

    /// Deletes a folder; its playlists go back to the top level.
    pub fn delete(&mut self, id: u64) {
        self.folders.retain(|f| f.id != id);
    }

    pub fn toggle(&mut self, id: u64) {
        if let Some(f) = self.folders.iter_mut().find(|f| f.id == id) {
            f.open = !f.open;
        }
    }

    /// Moves a playlist into `folder` (`None` = top level).
    pub fn move_playlist(&mut self, id: &PlaylistId, folder: Option<u64>) {
        for f in &mut self.folders {
            f.playlists.retain(|p| p != id);
        }
        if let Some(f) = folder.and_then(|fid| self.folders.iter_mut().find(|f| f.id == fid)) {
            f.playlists.push(id.clone());
            f.open = true;
        }
    }

    /// Folder holding the playlist, if any.
    pub fn folder_of(&self, id: &PlaylistId) -> Option<u64> {
        self.folders
            .iter()
            .find(|f| f.playlists.contains(id))
            .map(|f| f.id)
    }

    pub fn folder(&self, id: u64) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_lives_in_one_folder() {
        let mut l = LibraryLayout::default();
        let a = l.create_folder("A".into());
        let b = l.create_folder("B".into());
        let p = PlaylistId::new("p");
        l.move_playlist(&p, Some(a));
        l.move_playlist(&p, Some(b));
        assert_eq!(l.folder_of(&p), Some(b));
        assert!(l.folder(a).unwrap().playlists.is_empty());
        l.move_playlist(&p, None);
        assert_eq!(l.folder_of(&p), None);
    }

    #[test]
    fn delete_returns_playlists_and_names_are_unique() {
        let mut l = LibraryLayout::default();
        let a = l.create_folder(l.fresh_name("New folder"));
        assert_eq!(l.fresh_name("New folder"), "New folder 2");
        let p = PlaylistId::new("p");
        l.move_playlist(&p, Some(a));
        l.delete(a);
        assert_eq!(l.folder_of(&p), None);
        let b = l.create_folder("x".into());
        assert_ne!(a, b);
    }

    #[test]
    fn survives_a_round_trip() {
        let dir = std::env::temp_dir().join(format!("duckify-layout-{}", std::process::id()));
        let path = dir.join("library.json");
        let mut l = LibraryLayout::default();
        let a = l.create_folder("Rock".into());
        l.move_playlist(&PlaylistId::new("p"), Some(a));
        l.rename(a, "  Rok ");
        l.save(&path);
        let back = LibraryLayout::load(&path);
        assert_eq!(back, l);
        assert_eq!(back.folder(a).unwrap().name, "Rok");
        let _ = std::fs::remove_dir_all(dir);
    }
}
