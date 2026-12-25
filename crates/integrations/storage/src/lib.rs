//! Skladište: keš (`KeyValueStore`), tajne (`SecretStore`), konfiguracija (`ConfigStore`).
//!
//! Odgovornost:
//! - [`RedbStore`]: keš ključ → bajtovi u jednom `redb` fajlu, sa TTL-om po unosu.
//! - [`KeyringSecretStore`]: tokeni u sistemskom keyring-u (servis `"duckify"`), nikad u fajlu.
//!   [`MemorySecretStore`] je zamena za testove i režim bez keyring-a.
//! - [`ConfigStore`]: `config.toml` u sistemskom konfiguracionom folderu, verzionisan
//!   (`version = 1`) sa migracijom starijih formata.
//! - [`paths`]: gde na disku žive konfiguracija i keš ([`AppPaths`]).
//!
//! Šta NE radi: ne zna za stanje aplikacije, Spotify ni UI. Ne odlučuje *šta* se kešira
//! ni koliko dugo (to radi pozivalac preko `ttl`). Ne prati promene fajla na disku.

mod config;
mod kv;
pub mod paths;
mod secrets;

pub use config::{
    AccentPalette, AudioConfig, Backend, Config, ConfigStore, CrossfadeConfig, CrossfadeCurve,
    EqProfile, ProxyConfig, ProxyKind, SpotifyConfig, Theme, UiConfig, UnreadableProxy,
    UpdatesConfig, BASS_BOOST, CONFIG_VERSION, PROXY_PASSWORD_KEY,
};
pub use kv::RedbStore;
pub use paths::AppPaths;
pub use secrets::{KeyringSecretStore, MemorySecretStore, SECRET_SERVICE};
