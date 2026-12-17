//! Sistemske putanje aplikacije (preko `directories` crate-a).
//!
//! - macOS: `~/Library/Application Support/duckify/` i `~/Library/Caches/duckify/`
//! - Linux: `$XDG_CONFIG_HOME/duckify/` i `$XDG_CACHE_HOME/duckify/`
//! - Windows: `%APPDATA%\duckify\config\` i `%LOCALAPPDATA%\duckify\cache\`

use directories::ProjectDirs;
use duckify_domain::StorageError;
use std::path::{Path, PathBuf};

/// Ime fajla konfiguracije unutar konfiguracionog foldera.
pub const CONFIG_FILE: &str = "config.toml";
/// Ime fajla keša unutar keš foldera.
pub const CACHE_FILE: &str = "cache.redb";

/// Folderi u kojima aplikacija drži svoje fajlove.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    /// Sistemski folderi za Duckify.
    pub fn system() -> Result<Self, StorageError> {
        let dirs = ProjectDirs::from("", "", "duckify")
            .ok_or_else(|| StorageError::Io("nije pronađen kućni folder korisnika".into()))?;
        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            cache_dir: dirs.cache_dir().to_path_buf(),
        })
    }

    /// Svi fajlovi ispod jednog foldera (testovi, prenosivi režim).
    pub fn under(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            config_dir: root.join("config"),
            cache_dir: root.join("cache"),
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join(CONFIG_FILE)
    }

    pub fn cache_file(&self) -> PathBuf {
        self.cache_dir.join(CACHE_FILE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_drzi_sve_ispod_korena() {
        let p = AppPaths::under("/tmp/x");
        assert_eq!(p.config_file(), PathBuf::from("/tmp/x/config/config.toml"));
        assert_eq!(p.cache_file(), PathBuf::from("/tmp/x/cache/cache.redb"));
    }
}
