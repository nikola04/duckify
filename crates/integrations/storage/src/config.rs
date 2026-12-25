//! Konfiguracija aplikacije u `config.toml`, verzionisana, sa migracijom.
//!
//! Format (verzija 1):
//! ```toml
//! version = 1
//! backend = "librespot"               # librespot | soloist
//! # ask_player = true                 # a new user has not picked the player yet
//!
//! [audio]
//! buffer_ms = 200
//! normalization = "off"               # off | quiet | normal | loud (Soloist only)
//! # device = "MacBook Air Speakers"   # bez ovoga: podrazumevani uređaj sistema
//! # eq_profile = "Car"                # the user's equalizer profile picked last
//!
//! [[audio.eq_profiles]]               # one for each profile the user saved
//! name = "Car"
//! gains = [3.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0]
//!
//! [crossfade]
//! seconds = 0.0
//! curve = "equal_power"               # none | linear | equal_power
//!
//! [ui]
//! theme = "system"                    # system | dark | light
//!
//! [proxy]
//! enabled = false
//! kind = "http"                       # http | socks5
//! host = "proxy.example.com"
//! port = 8080
//! # user = "name"                     # the password is in the keyring, never here
//!
//! [updates]
//! automatic = true
//! ```
//! Nepoznati ključevi se ignorišu, a polja koja fale dobijaju podrazumevane vrednosti.
//! A value this build cannot read (e.g. written by a newer one) resets only its own
//! field, and stays in the file until that field is changed. The proxy is the exception:
//! [`ConfigStore::proxy`] never turns a mistake into "no proxy".

use crate::paths::AppPaths;
use duckify_domain::{Normalization, StorageError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Verzija formata koju ovaj kod piše.
pub const CONFIG_VERSION: u32 = 1;

/// Izvor zvuka.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    #[default]
    Librespot,
    /// Spotify's own player as a separate process (`duckify-soloist`).
    Soloist,
}

/// Oblik prelaza između pesama.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossfadeCurve {
    /// Bez prelaza (gapless).
    None,
    Linear,
    #[default]
    EqualPower,
}

/// Tema interfejsa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

/// UI accent family, separate from the light/dark appearance setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentPalette {
    #[default]
    Indigo,
    Green,
    Red,
    Teal,
    Orange,
    Doomsday,
    /// Follows the cover of the current song.
    Cover,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Veličina izlaznog bafera u milisekundama.
    pub buffer_ms: u32,
    /// Ime izlaznog uređaja; `None` = podrazumevani uređaj sistema.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Equalizer on.
    pub eq_enabled: bool,
    /// Equalizer band gains in dB (32 Hz … 16 kHz); empty = flat.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub eq_gains: Vec<f32>,
    /// The user's equalizer profile picked last (its name).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eq_profile: Option<String>,
    /// Always written, also when empty: a file without it is from before Bass boost
    /// changed (see [`update_bass_boost`]).
    #[serde(deserialize_with = "readable_profiles")]
    pub eq_profiles: Vec<EqProfile>,
    /// Only Soloist can do it; the built-in player never normalizes.
    pub normalization: Normalization,
}

/// Equalizer bands saved by the user under a name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EqProfile {
    pub name: String,
    /// In dB, like [`AudioConfig::eq_gains`].
    pub gains: Vec<f32>,
}

/// One damaged profile does not take the others with it.
fn readable_profiles<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<EqProfile>, D::Error> {
    let all = Vec::<toml::Value>::deserialize(d)?;
    let read = |value: toml::Value| match value.try_into::<EqProfile>() {
        Ok(profile) => Some(profile),
        Err(e) => {
            tracing::warn!(error = %e.to_string().trim(), "equalizer profile not readable");
            None
        }
    };
    Ok(all.into_iter().filter_map(read).collect())
}

/// Bands of the Bass boost profile up to 0.5.8, and now.
const OLD_BASS_BOOST: [f32; 10] = [6.0, 5.0, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0];
pub const BASS_BOOST: [f32; 10] = [5.0, 4.5, 3.5, 1.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0];

/// Whoever had picked Bass boost gets the current one, instead of bands that match no
/// profile. Only once: a file with `eq_profiles` may hold the old bands on purpose.
fn update_bass_boost(doc: &mut toml::Table) {
    let Some(toml::Value::Table(audio)) = doc.get_mut("audio") else {
        return;
    };
    let bands = |gains: [f32; 10]| {
        let gains = gains.iter().map(|g| toml::Value::Float(f64::from(*g)));
        toml::Value::Array(gains.collect())
    };
    if !audio.contains_key("eq_profiles") && audio.get("eq_gains") == Some(&bands(OLD_BASS_BOOST)) {
        audio.insert("eq_gains".into(), bands(BASS_BOOST));
    }
}

impl AudioConfig {
    pub const MIN_BUFFER_MS: u32 = 20;
    pub const MAX_BUFFER_MS: u32 = 2_000;
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            buffer_ms: 200,
            device: None,
            eq_enabled: false,
            eq_gains: Vec::new(),
            eq_profile: None,
            eq_profiles: Vec::new(),
            normalization: Normalization::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrossfadeConfig {
    /// `false` keeps the chosen duration for when it is turned on again.
    pub enabled: bool,
    /// Fit each transition to the two tracks; `seconds` is then only the fallback.
    pub smart: bool,
    /// Trajanje prelaza; 0 = bez prelaza.
    pub seconds: f32,
    pub curve: CrossfadeCurve,
}

impl Default for CrossfadeConfig {
    /// Off through `seconds`: a file with only a duration means "on".
    fn default() -> Self {
        Self {
            enabled: true,
            smart: false,
            seconds: 0.0,
            curve: CrossfadeCurve::default(),
        }
    }
}

impl CrossfadeConfig {
    pub const MAX_SECONDS: f32 = 12.0;

    /// Da li je prelaz uključen (`enabled`, trajanje > 0 i kriva nije `None`).
    pub fn active(&self) -> bool {
        self.enabled && self.seconds > 0.0 && self.curve != CrossfadeCurve::None
    }
}

/// Spotify nalog i Web API.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpotifyConfig {
    /// Optional: another Spotify app's Client ID for the Web API instead of Duckify's.
    /// Its Redirect URI must be `http://127.0.0.1:8898/login`. In Development mode only
    /// accounts added to the app can use it; for others Duckify uses the playback token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_api_client_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub theme: Theme,
    pub palette: AccentPalette,
    /// UI language code (`en`, `sr`); missing means English.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyKind {
    #[default]
    Http,
    Socks5,
}

/// Network proxy. Its password is a secret ([`PROXY_PASSWORD_KEY`]), not a setting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyConfig {
    /// `false` keeps the address for when it is turned on again.
    pub enabled: bool,
    pub kind: ProxyKind,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub host: String,
    pub port: u16,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
}

/// The proxy is turned on, or may be, but its settings cannot be read.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("proxy settings are not readable: {error}")]
pub struct UnreadableProxy {
    /// The part that can be read, always turned on.
    pub readable: ProxyConfig,
    pub error: StorageError,
}

/// Key of the proxy password in the `SecretStore`.
pub const PROXY_PASSWORD_KEY: &str = "proxy-password";

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: ProxyKind::default(),
            host: String::new(),
            port: 8080,
            user: String::new(),
        }
    }
}

/// New versions of Duckify.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    /// Check at startup and install what is found.
    pub automatic: bool,
    /// The last version installed without asking. If that did not work, the user is
    /// asked next time, instead of the same thing happening at every start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempted: Option<String>,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self {
            automatic: true,
            attempted: None,
        }
    }
}

/// Cela konfiguracija. `version` se ne čuva ovde: dodaje ga [`ConfigStore`] pri upisu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub backend: Backend,
    /// A new user is still to be asked which player to use. Only written while that is
    /// so: a file without it belongs to someone who has a player already.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ask_player: bool,
    pub audio: AudioConfig,
    pub crossfade: CrossfadeConfig,
    pub spotify: SpotifyConfig,
    pub ui: UiConfig,
    pub proxy: ProxyConfig,
    pub updates: UpdatesConfig,
}

impl Config {
    /// Vraća vrednosti u dozvoljene opsege (ručno izmenjen fajl ne sme da sruši plejer).
    pub fn sanitized(mut self) -> Self {
        self.audio.buffer_ms = self
            .audio
            .buffer_ms
            .clamp(AudioConfig::MIN_BUFFER_MS, AudioConfig::MAX_BUFFER_MS);
        if self
            .audio
            .device
            .as_deref()
            .is_some_and(|d| d.trim().is_empty())
        {
            self.audio.device = None;
        }
        if self
            .spotify
            .web_api_client_id
            .as_deref()
            .is_some_and(|d| d.trim().is_empty())
        {
            self.spotify.web_api_client_id = None;
        }
        let s = self.crossfade.seconds;
        self.crossfade.seconds = if s.is_finite() {
            s.clamp(0.0, CrossfadeConfig::MAX_SECONDS)
        } else {
            0.0
        };
        self
    }
}

/// Čitanje i upis `config.toml`.
#[derive(Clone, Debug)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    /// Fajl na zadatoj putanji.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// `config.toml` u sistemskom konfiguracionom folderu.
    pub fn system() -> Result<Self, StorageError> {
        Ok(Self::new(AppPaths::system()?.config_file()))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Učitava konfiguraciju. Ako fajl ne postoji, vraća podrazumevanu (ne pravi fajl).
    /// Ako je fajl starije verzije, migrira ga i odmah upisuje novu verziju.
    pub fn load(&self) -> Result<Config, StorageError> {
        let Some((doc, version)) = self.read()? else {
            return Ok(Config::default());
        };
        let config = to_config(&doc);
        if version != CONFIG_VERSION {
            tracing::info!(from = version, to = CONFIG_VERSION, "config migrated");
            self.write(&merge(doc, &config, &config)?)?;
        }
        Ok(config)
    }

    /// The proxy settings. Unlike in [`ConfigStore::load`], a value that cannot be read is
    /// an error, unless the proxy is clearly turned off.
    pub fn proxy(&self) -> Result<ProxyConfig, UnreadableProxy> {
        let unreadable = |config: Config, error| UnreadableProxy {
            readable: ProxyConfig {
                enabled: true,
                ..config.proxy
            },
            error,
        };
        let doc = match std::fs::read_to_string(&self.path) {
            Ok(text) => match parse(&text) {
                Ok((doc, _)) => doc,
                Err(e) => proxy_section(&text).ok_or_else(|| unreadable(Config::default(), e))?,
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
            Err(e) => return Err(unreadable(Config::default(), io(e))),
        };
        let config = to_config(&doc);
        let Some(section) = doc.get("proxy") else {
            return Ok(config.proxy);
        };
        let enabled = section.as_table().map(|t| t.get("enabled"));
        if matches!(enabled, Some(None | Some(toml::Value::Boolean(false)))) {
            return Ok(config.proxy);
        }
        section.clone().try_into().map_err(|e: toml::de::Error| {
            // The second line says which field it is.
            unreadable(config, corrupt(e.to_string().trim().replace('\n', " ")))
        })
    }

    /// Saves the proxy settings, also over values that cannot be read.
    pub fn set_proxy(&self, proxy: ProxyConfig) -> Result<(), StorageError> {
        let mut doc = self.read()?.map(|(doc, _)| doc).unwrap_or_default();
        if let Some(toml::Value::Table(section)) = doc.get_mut("proxy") {
            section.retain(|field, value| field_readable("proxy", field, value));
        } else {
            doc.remove("proxy");
        }
        let before = to_config(&doc);
        let after = Config {
            proxy,
            ..before.clone()
        };
        self.write(&merge(doc, &before, &after)?)
    }

    /// The file as a table in the current format and the version it had; `None` = no file.
    fn read(&self) -> Result<Option<(toml::Table, u32)>, StorageError> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => parse(&text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(e)),
        }
    }

    /// Upisuje konfiguraciju atomično (privremeni fajl pa `rename`).
    pub fn save(&self, config: &Config) -> Result<(), StorageError> {
        self.write(&to_table(config)?)
    }

    fn write(&self, doc: &toml::Table) -> Result<(), StorageError> {
        let text = to_toml(doc)?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(io)?;
        std::fs::rename(&tmp, &self.path).map_err(io)
    }

    /// Učita, izmeni i sačuva u jednom koraku. Only the changed fields are replaced, so
    /// values this build cannot read survive.
    pub fn update(&self, f: impl FnOnce(&mut Config)) -> Result<Config, StorageError> {
        let doc = self.read()?.map(|(doc, _)| doc).unwrap_or_default();
        let before = to_config(&doc);
        let mut config = before.clone();
        f(&mut config);
        let config = config.sanitized();
        self.write(&merge(doc, &before, &config)?)?;
        Ok(config)
    }
}

#[derive(Serialize)]
struct Versioned<'a> {
    version: u32,
    #[serde(flatten)]
    doc: &'a toml::Table,
}

fn to_toml(doc: &toml::Table) -> Result<String, StorageError> {
    toml::to_string_pretty(&Versioned {
        version: CONFIG_VERSION,
        doc,
    })
    .map_err(|e| StorageError::Corrupt(e.to_string()))
}

fn to_table(config: &Config) -> Result<toml::Table, StorageError> {
    toml::Table::try_from(config).map_err(|e| StorageError::Corrupt(e.to_string()))
}

/// `doc` with the fields that differ between `before` and `after`, and those it lacks.
fn merge(
    mut doc: toml::Table,
    before: &Config,
    after: &Config,
) -> Result<toml::Table, StorageError> {
    merge_table(&mut doc, &to_table(before)?, to_table(after)?);
    Ok(doc)
}

fn merge_table(doc: &mut toml::Table, before: &toml::Table, after: toml::Table) {
    for key in before.keys().filter(|k| !after.contains_key(*k)) {
        doc.remove(key);
    }
    for (key, value) in after {
        match (doc.get_mut(&key), before.get(&key), value) {
            (Some(toml::Value::Table(d)), Some(toml::Value::Table(b)), toml::Value::Table(a)) => {
                merge_table(d, b, a);
            }
            (Some(_), Some(b), value) if *b == value => {}
            (_, _, value) => {
                doc.insert(key, value);
            }
        }
    }
}

/// Reads every field on its own: one that cannot be read gets its default value.
fn to_config(doc: &toml::Table) -> Config {
    let mut good = toml::Table::new();
    for (key, value) in doc {
        let value = match value {
            toml::Value::Table(section) => {
                let fields = section
                    .iter()
                    .filter(|(field, value)| field_readable(key, field, value));
                toml::Value::Table(fields.map(|(f, v)| (f.clone(), v.clone())).collect())
            }
            other => other.clone(),
        };
        if readable(key, None, value.clone()) {
            good.insert(key.clone(), value);
        }
    }
    good.try_into::<Config>().unwrap_or_default().sanitized()
}

fn field_readable(section: &str, field: &str, value: &toml::Value) -> bool {
    let one = toml::Table::from_iter([(field.to_owned(), value.clone())]);
    readable(section, Some(field), toml::Value::Table(one))
}

/// Only the `[proxy]` section of a file that cannot be read as a whole; empty if the file
/// does not mention a proxy, `None` if it does but not in one readable section.
fn proxy_section(text: &str) -> Option<toml::Table> {
    if !text.contains("proxy") {
        return Some(toml::Table::new());
    }
    let mut lines = text.lines().skip_while(|l| !l.starts_with("[proxy]"));
    let header = lines.next()?;
    let section: Vec<&str> = std::iter::once(header)
        .chain(lines.take_while(|l| !l.trim_start().starts_with('[')))
        .collect();
    let twice = text.matches("[proxy]").count() > 1;
    (!twice).then(|| section.join("\n").parse().ok()).flatten()
}

/// Whether a config with only this top-level key can be read.
fn readable(key: &str, field: Option<&str>, value: toml::Value) -> bool {
    match toml::Table::from_iter([(key.to_owned(), value)]).try_into::<Config>() {
        Ok(_) => true,
        Err(e) => {
            let e = e.to_string();
            tracing::warn!(key, field, error = %e.trim(), "setting not readable, using its default");
            false
        }
    }
}

/// Parses the text into a table in the current format; also returns the version it had.
fn parse(text: &str) -> Result<(toml::Table, u32), StorageError> {
    let mut doc: toml::Table = text
        .parse()
        .map_err(|e: toml::de::Error| StorageError::Corrupt(e.to_string()))?;
    let version = match doc.remove("version") {
        None => 0,
        Some(toml::Value::Integer(v)) => u32::try_from(v)
            .map_err(|_| StorageError::Corrupt(format!("neispravna verzija: {v}")))?,
        Some(other) => {
            return Err(StorageError::Corrupt(format!(
                "neispravna verzija: {other}"
            )))
        }
    };
    if version > CONFIG_VERSION {
        return Err(StorageError::Corrupt(format!(
            "config is version {version}, but this app supports at most {CONFIG_VERSION}"
        )));
    }
    let mut v = version;
    while v < CONFIG_VERSION {
        migrate_step(v, &mut doc);
        v += 1;
    }
    update_bass_boost(&mut doc);
    Ok((doc, version))
}

/// Jedan korak migracije: `from` → `from + 1`.
fn migrate_step(from: u32, doc: &mut toml::Table) {
    if from == 0 {
        migrate_v0_to_v1(doc);
    }
}

/// Verzija 0 (bez `version` ključa) je bila ravna:
/// `buffer_ms`, `device`, `crossfade` (sekunde), `crossfade_curve`, `theme`.
/// Verzija 1 ih grupiše u tabele `[audio]`, `[crossfade]`, `[ui]`.
fn migrate_v0_to_v1(doc: &mut toml::Table) {
    fn move_into(doc: &mut toml::Table, from: &str, table: &str, to: &str) {
        let Some(value) = doc.remove(from) else {
            return;
        };
        let entry = doc
            .entry(table)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(t) = entry {
            t.entry(to).or_insert(value);
        }
    }
    move_into(doc, "buffer_ms", "audio", "buffer_ms");
    move_into(doc, "device", "audio", "device");
    // `crossfade = 5` je bio broj; u v1 je to tabela.
    if matches!(
        doc.get("crossfade"),
        Some(toml::Value::Integer(_) | toml::Value::Float(_))
    ) {
        if let Some(secs) = doc.remove("crossfade") {
            let secs = match secs {
                toml::Value::Integer(i) => toml::Value::Float(i as f64),
                other => other,
            };
            let mut t = toml::Table::new();
            t.insert("seconds".into(), secs);
            doc.insert("crossfade".into(), toml::Value::Table(t));
        }
    }
    move_into(doc, "crossfade_curve", "crossfade", "curve");
    move_into(doc, "theme", "ui", "theme");
}

fn corrupt(e: impl ToString) -> StorageError {
    StorageError::Corrupt(e.to_string())
}

fn io(e: std::io::Error) -> StorageError {
    StorageError::Io(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ConfigStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = ConfigStore::new(AppPaths::under(dir.path()).config_file());
        (dir, s)
    }

    fn config(text: &str) -> Config {
        to_config(&parse(text).unwrap().0)
    }

    #[test]
    fn nema_fajla_daje_podrazumevano_bez_pisanja() {
        let (_d, s) = store();
        assert_eq!(s.load().unwrap(), Config::default());
        assert!(!s.path().exists());
    }

    #[test]
    fn save_load_kruzno() {
        let (_d, s) = store();
        let c = Config {
            audio: AudioConfig {
                buffer_ms: 350,
                device: Some("Zvučnici".into()),
                eq_enabled: true,
                eq_gains: vec![3.0, 0.0, -1.5],
                eq_profile: Some("Kola".into()),
                eq_profiles: vec![
                    EqProfile {
                        name: "Kola".into(),
                        gains: vec![3.0, 0.0, -1.5],
                    },
                    EqProfile {
                        name: "\"Šetnja\" = [1]".into(),
                        gains: vec![0.5; 10],
                    },
                ],
                normalization: Normalization::Loud,
            },
            crossfade: CrossfadeConfig {
                enabled: false,
                smart: true,
                seconds: 4.5,
                curve: CrossfadeCurve::Linear,
            },
            spotify: SpotifyConfig {
                web_api_client_id: Some("abc123".into()),
            },
            ui: UiConfig {
                theme: Theme::Dark,
                palette: AccentPalette::Teal,
                language: Some("sr".into()),
            },
            backend: Backend::Librespot,
            ask_player: true,
            proxy: ProxyConfig {
                enabled: true,
                kind: ProxyKind::Socks5,
                host: "proxy.example.com".into(),
                port: 1080,
                user: "nikola".into(),
            },
            updates: UpdatesConfig {
                automatic: false,
                attempted: Some("1.2.3".into()),
            },
        };
        s.save(&c).unwrap();
        let text = std::fs::read_to_string(s.path()).unwrap();
        assert!(text.starts_with("version = 1"), "{text}");
        assert!(text.contains("curve = \"linear\""), "{text}");
        assert_eq!(s.load().unwrap(), c);
    }

    #[test]
    fn missing_palette_uses_indigo_for_legacy_config() {
        let parsed: Config = toml::from_str("[ui]\ntheme = \"dark\"\n").unwrap();
        assert_eq!(parsed.ui.palette, AccentPalette::Indigo);
    }

    #[test]
    fn delimican_fajl_dobija_podrazumevane_vrednosti() {
        let c = config("version = 1\n[crossfade]\nseconds = 3\nnepoznato = true\n");
        assert_eq!(c.crossfade.seconds, 3.0);
        assert_eq!(c.crossfade.curve, CrossfadeCurve::EqualPower);
        assert!(c.crossfade.active());
        assert_eq!(c.audio, AudioConfig::default());
    }

    #[test]
    fn migracija_v0_u_v1_i_upis() {
        let (_d, s) = store();
        std::fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        std::fs::write(
            s.path(),
            "buffer_ms = 500\ndevice = \"DAC\"\ncrossfade = 6\ncrossfade_curve = \"none\"\ntheme = \"light\"\n",
        )
        .unwrap();
        let c = s.load().unwrap();
        assert_eq!(c.audio.buffer_ms, 500);
        assert_eq!(c.audio.device.as_deref(), Some("DAC"));
        assert_eq!(c.crossfade.seconds, 6.0);
        assert_eq!(c.crossfade.curve, CrossfadeCurve::None);
        assert!(!c.crossfade.active());
        assert_eq!(c.ui.theme, Theme::Light);
        let text = std::fs::read_to_string(s.path()).unwrap();
        assert!(text.starts_with("version = 1"), "{text}");
        assert_eq!(s.load().unwrap(), c);
    }

    #[test]
    fn novija_verzija_je_greska() {
        assert!(matches!(
            parse("version = 2\n"),
            Err(StorageError::Corrupt(_))
        ));
    }

    #[test]
    fn neispravan_toml_je_greska() {
        assert!(matches!(parse("[audio"), Err(StorageError::Corrupt(_))));
    }

    const FROM_NEWER: &str = "version = 1\nbackend = \"soloist\"\n[audio]\nbuffer_ms = 350\n\
        [ui]\ntheme = \"dark\"\npalette = \"from_the_future\"\nnew_key = 1\n";

    #[test]
    fn unreadable_value_resets_only_its_field() {
        let c = config(FROM_NEWER);
        assert_eq!(c.backend, Backend::Soloist);
        assert_eq!(c.audio.buffer_ms, 350);
        assert_eq!(c.ui.theme, Theme::Dark);
        assert_eq!(c.ui.palette, AccentPalette::default());

        // Wrong types, also where a section or a plain value is expected.
        let c = config(
            "version = 1\nui = 5\n[backend]\nx = 1\n[audio]\nbuffer_ms = \"a\"\neq_enabled = true\n",
        );
        assert_eq!(c.backend, Backend::default());
        assert_eq!(c.ui, UiConfig::default());
        assert_eq!(c.audio.buffer_ms, AudioConfig::default().buffer_ms);
        assert!(c.audio.eq_enabled);
    }

    #[test]
    fn update_keeps_values_it_cannot_read() {
        let (_d, s) = store();
        std::fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        std::fs::write(s.path(), FROM_NEWER).unwrap();

        s.load().unwrap();
        assert_eq!(std::fs::read_to_string(s.path()).unwrap(), FROM_NEWER);

        s.update(|c| c.audio.eq_enabled = true).unwrap();
        let text = std::fs::read_to_string(s.path()).unwrap();
        assert!(text.contains("palette = \"from_the_future\""), "{text}");
        assert!(text.contains("new_key = 1"), "{text}");
        let c = s.load().unwrap();
        assert!(c.audio.eq_enabled);
        assert_eq!(c.backend, Backend::Soloist);

        s.update(|c| c.ui.palette = AccentPalette::Teal).unwrap();
        assert_eq!(s.load().unwrap().ui.palette, AccentPalette::Teal);
    }

    #[test]
    fn damaged_profile_takes_nothing_else_with_it() {
        let c = config(
            "version = 1\n[audio]\nbuffer_ms = 350\neq_enabled = true\neq_gains = [1.0]\n\
             [[audio.eq_profiles]]\nname = \"a\"\ngains = [1, 2.5]\n\
             [[audio.eq_profiles]]\nname = \"b\"\ngains = \"loud\"\n\
             [[audio.eq_profiles]]\ngains = [1.0]\n\
             [[audio.eq_profiles]]\nname = \"c\"\ngains = []\n",
        );
        let names: Vec<_> = c.audio.eq_profiles.iter().map(|p| &p.name).collect();
        assert_eq!(names, ["a", "c"]);
        assert_eq!(c.audio.eq_profiles[0].gains, [1.0, 2.5]);
        assert_eq!((c.audio.buffer_ms, c.audio.eq_enabled), (350, true));

        let c = config("version = 1\n[audio]\nbuffer_ms = 350\neq_profiles = 5\n");
        assert_eq!(c.audio.eq_profiles, []);
        assert_eq!(c.audio.buffer_ms, 350);
    }

    #[test]
    fn picked_bass_boost_follows_the_new_one_once() {
        let (_d, s) = store();
        std::fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        let old = "version = 1\n[audio]\neq_enabled = true\n\
             eq_gains = [6.0, 5.0, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]\n";
        std::fs::write(s.path(), old).unwrap();
        assert_eq!(s.load().unwrap().audio.eq_gains, BASS_BOOST);
        // Saving something else keeps it.
        s.update(|c| c.ui.theme = Theme::Dark).unwrap();
        assert_eq!(s.load().unwrap().audio.eq_gains, BASS_BOOST);
        // The old bands set by hand from now on are the user's own.
        s.update(|c| c.audio.eq_gains = OLD_BASS_BOOST.to_vec())
            .unwrap();
        assert_eq!(s.load().unwrap().audio.eq_gains, OLD_BASS_BOOST);
        // Other bands were never touched.
        let c = config("version = 1\n[audio]\neq_gains = [6.0, 5.0]\n");
        assert_eq!(c.audio.eq_gains, [6.0, 5.0]);
    }

    fn proxy_in(text: &str) -> Result<ProxyConfig, UnreadableProxy> {
        let (_d, s) = store();
        std::fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        std::fs::write(s.path(), text).unwrap();
        s.proxy()
    }

    #[test]
    fn a_mistake_in_the_proxy_is_not_no_proxy() {
        for bad in [
            "[proxy]\nenabled = true\nhost = \"a.b\"\nport = 99999\n",
            "[proxy]\nenabled = true\nhost = \"a.b\"\nport = \"1080\"\n",
            "[proxy]\nenabled = true\nhost = \"a.b\"\nkind = \"socks4\"\n",
            "[proxy]\nenabled = true\nhost = 5\n",
            "[proxy]\nenabled = \"yes\"\nhost = \"a.b\"\n",
            "proxy = \"http://a.b:8080\"\n",
            // Not TOML at all, or from a newer version.
            "[proxy]\nenabled = true\nhost = a.b\n",
            "[proxy]\nenabled = false\n[proxy]\nenabled = true\n",
            "version = 99\n[proxy]\nenabled = true\nport = \"new\"\n",
        ] {
            let e = proxy_in(bad).expect_err(bad);
            assert!(e.readable.enabled, "{bad}");
        }
        let e = proxy_in("[proxy]\nenabled = true\nhost = \"a.b\"\nport = 0.5\n").unwrap_err();
        assert_eq!(e.readable.host, "a.b", "the rest is kept for Settings");
    }

    #[test]
    fn a_proxy_that_is_off_may_have_mistakes() {
        for off in [
            "",
            "[ui]\ntheme = 5\n",
            "[proxy]\nenabled = false\nport = 99999\n",
            "[proxy]\nport = 99999\n",
            // A mistake somewhere else in the file.
            "[audio\n",
            "[audio]\nbuffer_ms = \n[proxy]\nenabled = false\nport = 1\n[ui]\n",
        ] {
            assert!(!proxy_in(off).expect(off).enabled, "{off}");
        }
        let on = "[audio\n[proxy]\nenabled = true\nhost = \"a.b\"\n[ui]\n";
        assert_eq!(proxy_in(on).unwrap().host, "a.b");
        assert_eq!(store().1.proxy(), Ok(ProxyConfig::default()), "no file");
    }

    #[test]
    fn saved_proxy_replaces_what_could_not_be_read() {
        for bad in [
            "proxy = 5\n[audio]\nbuffer_ms = \"a\"\n",
            "[audio]\nbuffer_ms = \"a\"\n[proxy]\nenabled = \"yes\"\nport = \"a\"\nnew_key = 1\n",
        ] {
            let (_d, s) = store();
            std::fs::create_dir_all(s.path().parent().unwrap()).unwrap();
            std::fs::write(s.path(), bad).unwrap();
            // Saving something else does not hide the mistake.
            s.update(|c| c.ui.theme = Theme::Dark).unwrap();
            assert!(s.proxy().is_err());

            // Also when the new values are the default ones.
            s.set_proxy(ProxyConfig::default()).unwrap();
            assert_eq!(s.proxy(), Ok(ProxyConfig::default()));
            let text = std::fs::read_to_string(s.path()).unwrap();
            assert!(text.contains("buffer_ms = \"a\""), "{text}");
            assert_eq!(text.contains("new_key"), bad.contains("new_key"), "{text}");
        }
    }

    #[test]
    fn update_can_clear_an_optional_value() {
        let (_d, s) = store();
        s.update(|c| c.audio.device = Some("DAC".into())).unwrap();
        s.update(|c| c.audio.device = None).unwrap();
        assert_eq!(s.load().unwrap().audio.device, None);
    }

    #[test]
    fn player_question_leaves_the_file_once_answered() {
        let (_d, s) = store();
        s.update(|c| c.ask_player = true).unwrap();
        assert!(s.load().unwrap().ask_player);
        s.update(|c| c.ask_player = false).unwrap();
        assert!(!s.load().unwrap().ask_player);
        let text = std::fs::read_to_string(s.path()).unwrap();
        assert!(!text.contains("ask_player"), "{text}");
    }

    #[test]
    fn update_does_not_touch_a_broken_file() {
        let (_d, s) = store();
        std::fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        std::fs::write(s.path(), "[audio").unwrap();
        assert!(s.update(|c| c.ui.theme = Theme::Dark).is_err());
        assert_eq!(std::fs::read_to_string(s.path()).unwrap(), "[audio");
    }

    #[test]
    fn vrednosti_se_vracaju_u_opseg() {
        let c = config(
            "version = 1\n[audio]\nbuffer_ms = 1\ndevice = \"  \"\n[crossfade]\nseconds = 99.0\n",
        );
        assert_eq!(c.audio.buffer_ms, AudioConfig::MIN_BUFFER_MS);
        assert_eq!(c.audio.device, None);
        assert_eq!(c.crossfade.seconds, CrossfadeConfig::MAX_SECONDS);
    }

    #[test]
    fn update_menja_i_cuva() {
        let (_d, s) = store();
        s.update(|c| c.ui.theme = Theme::Dark).unwrap();
        assert_eq!(s.load().unwrap().ui.theme, Theme::Dark);
        assert!(!s.path().with_extension("toml.tmp").exists());
    }
}
