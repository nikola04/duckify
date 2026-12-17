//! Tajne (tokeni) u sistemskom keyring-u.

use duckify_domain::ports::SecretStore;
use duckify_domain::StorageError;
use std::collections::HashMap;
use std::sync::Mutex;

/// Ime servisa pod kojim se tajne čuvaju u keyring-u.
pub const SECRET_SERVICE: &str = "duckify";

/// `SecretStore` nad sistemskim keyring-om (macOS Keychain, Windows Credential Manager,
/// Linux Secret Service). Ključ je "korisničko ime" unosa, servis je [`SECRET_SERVICE`].
#[derive(Clone, Debug)]
pub struct KeyringSecretStore {
    service: String,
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
        }
    }

    /// Da li je sistemski keyring dostupan na ovoj mašini.
    pub fn is_available() -> bool {
        keyring::Entry::store_status().is_ok()
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, StorageError> {
        keyring::Entry::new(&self.service, key).map_err(map_keyring_err)
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, StorageError> {
        match self.entry(key)?.get_password() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(map_keyring_err(e)),
        }
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), StorageError> {
        self.entry(key)?
            .set_password(secret)
            .map_err(map_keyring_err)
    }

    fn delete(&self, key: &str) -> Result<(), StorageError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_keyring_err(e)),
        }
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
            .map_err(|_| StorageError::SecretsUnavailable("zaključavanje nije uspelo".into()))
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
