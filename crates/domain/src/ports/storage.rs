//! Skladišta (Repository pattern).

use crate::StorageError;
use std::time::Duration;

/// Keš ključ → bajtovi (metapodaci, omoti).
pub trait KeyValueStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError>;
    /// `ttl = None` znači bez isteka.
    fn put(&self, key: &str, value: &[u8], ttl: Option<Duration>) -> Result<(), StorageError>;
    fn delete(&self, key: &str) -> Result<(), StorageError>;
}

/// Bezbedno skladište tajni (sistemski keyring). Nikad običan fajl.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, StorageError>;
    fn set(&self, key: &str, secret: &str) -> Result<(), StorageError>;
    fn delete(&self, key: &str) -> Result<(), StorageError>;
}
