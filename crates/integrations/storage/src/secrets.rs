//! Tajne (tokeni) u sistemskom keyring-u.

use duckify_domain::ports::SecretStore;
use duckify_domain::StorageError;
use std::collections::HashMap;
use std::sync::Mutex;

/// Ime servisa pod kojim se tajne čuvaju u keyring-u.
pub const SECRET_SERVICE: &str = "duckify";

/// Ime jedinog keyring unosa u kom stoje sve tajne (JSON objekat ključ → tajna).
const BLOB_ACCOUNT: &str = "secrets";

/// `SecretStore` nad sistemskim keyring-om (macOS Keychain, Windows Credential Manager,
/// Linux Secret Service), servis [`SECRET_SERVICE`].
///
/// Sve tajne su u **jednom** unosu i čitaju se najviše jednom po pokretanju, a upis
/// se radi samo kad se vrednost promeni.
///
/// macOS: the Keychain item's access list names the binary that created it, by its
/// signature, and every build or release without a stable certificate is a new
/// signature. For such an item, reading the password asks once, and updating it in
/// place asks twice more (keyring's `set` first reads the item, then changes it).
/// Deleting an item and adding a new one asks nothing, and the new item belongs to
/// the running binary. So writes are delete + add, and after the one read at start
/// the item is re-added right away: at most one prompt per new build, never more.
#[derive(Debug)]
pub struct KeyringSecretStore {
    service: String,
    /// `None` dok se unos ne pročita.
    cache: Mutex<Option<HashMap<String, String>>>,
    /// One change at a time, so two writers do not undo each other.
    changing: Mutex<()>,
}

impl Default for KeyringSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyringSecretStore {
    pub fn new() -> Self {
        Self::with_service(SECRET_SERVICE)
    }

    /// Drugi servis (npr. odvojeni nalozi za razvoj).
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            cache: Mutex::new(None),
            changing: Mutex::new(()),
        }
    }

    /// Da li je sistemski keyring dostupan na ovoj mašini.
    pub fn is_available() -> bool {
        keyring::Entry::store_status().is_ok()
    }

    fn entry(&self, account: &str) -> Result<keyring::Entry, StorageError> {
        keyring::Entry::new(&self.service, account).map_err(map_keyring_err)
    }

    /// Čita unos jednom i drži ga u memoriji.
    fn with_cache<R>(
        &self,
        f: impl FnOnce(&mut HashMap<String, String>) -> R,
    ) -> Result<R, StorageError> {
        let mut guard = self
            .cache
            .lock()
            .map_err(|e| StorageError::Io(e.to_string()))?;
        if guard.is_none() {
            let map = match self.entry(BLOB_ACCOUNT)?.get_password() {
                // Unreadable content can never be used again; start over, or every
                // later save and logout would fail too.
                Ok(json) => serde_json::from_str(&json).unwrap_or_else(|e| {
                    tracing::warn!(error = %e, "keyring item is damaged, starting empty");
                    HashMap::new()
                }),
                Err(keyring::Error::NoEntry) => HashMap::new(),
                Err(e) => return Err(map_keyring_err(e)),
            };
            #[cfg(target_os = "macos")]
            if !map.is_empty() {
                // Take the item over, so this build's later writes and next start ask nothing.
                if let Err(e) = self.write(&map) {
                    tracing::warn!(error = %e, "keychain item not re-added");
                }
            }
            *guard = Some(map);
        }
        let map = guard.get_or_insert_with(HashMap::new);
        Ok(f(map))
    }

    /// Changes the secrets: keyring first, then memory. A failed write leaves the
    /// memory as it was, so trying again really writes again.
    fn change(
        &self,
        f: impl FnOnce(&mut HashMap<String, String>) -> bool,
    ) -> Result<(), StorageError> {
        let _one = self
            .changing
            .lock()
            .map_err(|e| StorageError::Io(e.to_string()))?;
        let mut next = self.with_cache(|m| m.clone())?;
        if !f(&mut next) {
            return Ok(());
        }
        self.write(&next)?;
        self.with_cache(|m| *m = next)
    }

    fn write(&self, map: &HashMap<String, String>) -> Result<(), StorageError> {
        let entry = self.entry(BLOB_ACCOUNT)?;
        if map.is_empty() {
            return match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(map_keyring_err(e)),
            };
        }
        let json = serde_json::to_string(map).map_err(|e| StorageError::Corrupt(e.to_string()))?;
        // macOS: delete + add instead of an update (see the type's docs).
        #[cfg(target_os = "macos")]
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => tracing::warn!(error = %e, "old keychain item not deleted, updating it"),
        }
        entry.set_password(&json).map_err(map_keyring_err)
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, StorageError> {
        self.with_cache(|m| m.get(key).cloned())
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), StorageError> {
        self.change(|m| m.insert(key.to_string(), secret.to_string()).as_deref() != Some(secret))
    }

    fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.change(|m| m.remove(key).is_some())
    }
}

fn map_keyring_err(e: keyring::Error) -> StorageError {
    match e {
        keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(..) => {
            StorageError::Corrupt(e.to_string())
        }
        other => StorageError::SecretsUnavailable(other.to_string()),
    }
}

/// `SecretStore` u memoriji: za testove i režim bez keyring-a. Ništa ne ostaje posle izlaza.
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    map: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, HashMap<String, String>>, StorageError> {
        self.map
            .lock()
            .map_err(|_| StorageError::SecretsUnavailable("lock failed".into()))
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, StorageError> {
        Ok(self.lock()?.get(key).cloned())
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), StorageError> {
        self.lock()?.insert(key.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.lock()?.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memorija_set_get_delete() {
        let s = MemorySecretStore::new();
        assert_eq!(s.get("token").unwrap(), None);
        s.set("token", "abc").unwrap();
        assert_eq!(s.get("token").unwrap().as_deref(), Some("abc"));
        s.set("token", "def").unwrap();
        assert_eq!(s.get("token").unwrap().as_deref(), Some("def"));
        s.delete("token").unwrap();
        s.delete("token").unwrap();
        assert_eq!(s.get("token").unwrap(), None);
    }

    #[test]
    fn greske_keyring_a_se_mapiraju() {
        assert!(matches!(
            map_keyring_err(keyring::Error::BadEncoding(vec![0xff])),
            StorageError::Corrupt(_)
        ));
        assert!(matches!(
            map_keyring_err(keyring::Error::NoDefaultStore),
            StorageError::SecretsUnavailable(_)
        ));
    }

    #[test]
    fn podrazumevani_servis_je_duckify() {
        assert_eq!(KeyringSecretStore::new().service, "duckify");
    }
}
