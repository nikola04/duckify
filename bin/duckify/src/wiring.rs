//! Sastavljanje aplikacije (Factory + Builder).

use crate::null_sink::NullSink;
use crate::proxy::ProxyControl;
use anyhow::{bail, Context};
use duckify_app::App;
use duckify_audio_out::{AudioOutput, OutputConfig};
use duckify_domain::ports::{AudioSink, OutputSelector, SecretStore};
use duckify_domain::testing::{
    fake_playlist, fake_track, FakeAuth, FakeCatalog, FakeRecommendations, FakeTrackSource,
};
use duckify_domain::{Album, AlbumKind, Artist, AudioFormat, Normalization, StorageError, TrackId};
use duckify_librespot::LibrespotConfig;
use duckify_mixer::{EqControl, EqualPower, FadeControl, FadePolicy, Linear};
use duckify_player::PlayerConfig;
use duckify_storage::{
    AccentPalette as ConfigAccentPalette, AppPaths, Backend, Config, ConfigStore, CrossfadeConfig,
    CrossfadeCurve, KeyringSecretStore, ProxyConfig, RedbStore,
};
use duckify_views::vm::{EqProfile, EqProfiles};
use duckify_webapi::{Cached, RateLimited, ReqwestTransport, Retrying, WebApiCatalog};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Args {
    /// Sinusni tonovi i katalog u memoriji umesto Spotify-a.
    pub demo: bool,
    /// Terminalski interfejs umesto prozora.
    pub cli: bool,
    pub no_audio: bool,
    pub crossfade: Option<Duration>,
    pub verbose: bool,
}

impl Args {
    pub fn parse(args: impl Iterator<Item = String>) -> anyhow::Result<Self> {
        let mut out = Self::default();
        let mut args = args.peekable();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--demo" => out.demo = true,
                "--cli" => out.cli = true,
                "--no-audio" => out.no_audio = true,
                "-v" | "--verbose" => out.verbose = true,
                "--crossfade" => {
                    let secs: f64 = args
                        .next()
                        .context("--crossfade expects a number of seconds")?
                        .parse()?;
                    let fade = Duration::try_from_secs_f64(secs)
                        .context("--crossfade expects zero or more seconds")?;
                    out.crossfade = Some(fade);
                }
                "-h" | "--help" => {
                    println!("duckify [--cli] [--demo] [--no-audio] [--crossfade SECONDS] [-v]");
                    std::process::exit(0);
                }
                other => bail!("unknown argument: {other}"),
            }
        }
        Ok(out)
    }
}

/// Demo izvor: sinusni tonovi različitih visina, da se čuju prelazi.
fn demo_source() -> FakeTrackSource {
    let notes = [261.6, 293.7, 329.6, 349.2, 392.0, 440.0];
    notes
        .iter()
        .enumerate()
        .fold(FakeTrackSource::new(), |s, (i, f)| {
            s.with_track(format!("demo{}", i + 1), *f, Duration::from_secs(20))
        })
}

fn demo_catalog() -> FakeCatalog {
    let names = ["Do", "Re", "Mi", "Fa", "Sol", "La"];
    let tracks = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let album = if i < 3 {
                "Demo album A"
            } else {
                "Demo album B"
            };
            let mut t = fake_track(
                &format!("demo{}", i + 1),
                &format!("{n} tone"),
                "Duck",
                album,
            );
            t.duration = Duration::from_secs(20);
            t.track_number = (i % 3 + 1) as u32;
            t
        })
        .collect();
    let mut c = FakeCatalog::with_tracks(tracks);
    c.artists = vec![Artist {
        id: "Duck".into(),
        name: "Duck".into(),
        images: vec![],
        genres: vec![],
    }];
    c.albums = ["Demo album A", "Demo album B"]
        .map(|name| Album {
            id: name.into(),
            name: name.into(),
            kind: AlbumKind::Album,
            artists: c.tracks[0].artists.clone(),
            images: vec![],
            release_date: Some("2026".into()),
            total_tracks: 3,
        })
        .into();
    let mut all = fake_playlist("demo-sve", "All demo tracks");
    all.total_tracks = 6;
    c.add_playlist(
        all,
        (1..=6).map(|i| TrackId::new(format!("demo{i}"))).collect(),
    );
    c
}

/// Songs for smart shuffle that are not in the demo playlist.
fn demo_recommendations() -> FakeRecommendations {
    let tracks = ["Ti", "High Do"].iter().enumerate().map(|(i, n)| {
        let mut t = fake_track(
            &format!("extra{}", i + 1),
            &format!("{n} tone"),
            "Goose",
            "Demo album C",
        );
        t.duration = Duration::from_secs(3);
        t
    });
    FakeRecommendations::with_tracks(tracks.collect())
}

/// Output device switch, if there is a real output.
pub type Outputs = Option<Arc<dyn OutputSelector>>;

/// Settings' view of the player choice.
pub struct Engine {
    selected: Mutex<Backend>,
    /// A new user has not picked the player yet.
    undecided: AtomicBool,
    normalization: Mutex<Normalization>,
    /// Only when this run plays through Soloist.
    soloist: Option<duckify_soloist::SoloistControl>,
    captures: bool,
}

impl duckify_views::EngineHook for Engine {
    fn selected(&self) -> bool {
        *self.selected.lock().unwrap_or_else(|p| p.into_inner()) == Backend::Soloist
    }

    fn select(&self, soloist: bool) {
        let backend = if soloist {
            Backend::Soloist
        } else {
            Backend::Librespot
        };
        *self.selected.lock().unwrap_or_else(|p| p.into_inner()) = backend;
        self.undecided.store(false, Ordering::Relaxed);
        let r = ConfigStore::system().and_then(|s| {
            s.update(|c| {
                c.backend = backend;
                c.ask_player = false;
            })
        });
        if let Err(e) = r {
            tracing::warn!(error = %e, "player choice not saved");
        }
    }

    fn undecided(&self) -> bool {
        self.undecided.load(Ordering::Relaxed)
    }

    fn normalization(&self) -> Normalization {
        *self.normalization.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn set_normalization(&self, normalization: Normalization) {
        *self.normalization.lock().unwrap_or_else(|p| p.into_inner()) = normalization;
        if let Some(s) = &self.soloist {
            s.set_normalization(normalization);
        }
        let r =
            ConfigStore::system().and_then(|s| s.update(|c| c.audio.normalization = normalization));
        if let Err(e) = r {
            tracing::warn!(error = %e, "normalization not saved");
        }
    }

    fn status(&self) -> Option<duckify_views::EngineStatus> {
        use duckify_soloist::Status as S;
        use duckify_views::EngineStatus as E;
        Some(match self.soloist.as_ref()?.status() {
            S::NeedsKey => E::NeedsKey,
            S::Downloading => E::Downloading,
            S::Starting => E::Starting,
            S::Pairing => E::Pairing(duckify_soloist::DEVICE_NAME.into()),
            S::Ready => E::Ready,
            S::Failed(e) => E::Failed(e),
        })
    }

    fn captures_audio(&self) -> bool {
        self.captures
    }

    fn key_saved(&self) -> bool {
        AppPaths::system().is_ok_and(|p| duckify_soloist::has_key(&soloist_dir(&p)))
    }

    fn set_key(&self, key: &str) -> bool {
        let key = key.trim();
        if let Some(s) = self
            .soloist
            .as_ref()
            .filter(|_| duckify_soloist::valid_key(key))
        {
            s.set_key(key.to_owned());
            return true;
        }
        false
    }

    fn retry(&self) {
        if let Some(s) = &self.soloist {
            s.retry();
        }
    }
}

/// Soloist's program, pairing and settings.
fn soloist_dir(paths: &AppPaths) -> std::path::PathBuf {
    paths.config_dir.join("soloist")
}

/// Starts Soloist if it is the chosen player and this computer has a build of it.
fn start_soloist(
    args: &Args,
    cfg: &Config,
    paths: Option<&AppPaths>,
    proxy: &ProxyControl,
    output: Option<duckify_soloist::OutputDevice>,
) -> anyhow::Result<Option<duckify_soloist::Soloist>> {
    if args.demo || cfg.backend != Backend::Soloist {
        return Ok(None);
    }
    let Some(paths) = paths.filter(|_| duckify_soloist::supported()) else {
        tracing::warn!("Soloist is not available here, using the built-in player");
        return Ok(None);
    };
    let config = duckify_soloist::SoloistConfig {
        dir: soloist_dir(paths),
        cache_dir: soloist_cache(paths),
        proxy: proxy.for_requests()?,
        output,
        normalization: cfg.audio.normalization,
    };
    let soloist = duckify_soloist::start(config, tokio::runtime::Handle::current())
        .context("cannot start Soloist")?;
    Ok(Some(soloist))
}

/// Songs Soloist has streamed.
fn soloist_cache(paths: &AppPaths) -> std::path::PathBuf {
    paths.cache_dir.join("soloist")
}

/// Songs the built-in player has streamed.
fn audio_cache(paths: &AppPaths) -> std::path::PathBuf {
    paths.cache_dir.join("audio")
}

/// Deletes the songs of both players, whichever is in use: the other one's stay on the
/// disk when the player is changed. `soloist` is the one that runs. The built-in player
/// downloads again what it does not find.
fn clear_songs(
    paths: &AppPaths,
    soloist: Option<&duckify_soloist::SoloistControl>,
) -> Result<(), String> {
    let remove = |dir: std::path::PathBuf| match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    };
    let built_in = remove(audio_cache(paths));
    match soloist {
        Some(s) => s.clear_cache(),
        None => remove(soloist_cache(paths)),
    }
    .and(built_in)
}

/// Izlaz zvuka po argumentima (Factory).
fn make_output(args: &Args, cfg: &Config) -> anyhow::Result<(Box<dyn AudioSink>, Outputs)> {
    let format = AudioFormat::CD;
    let buffer = Duration::from_millis(u64::from(cfg.audio.buffer_ms));
    if args.no_audio {
        return Ok((Box::new(NullSink::new(format, buffer)), None));
    }
    let out_cfg = OutputConfig {
        buffer,
        device: cfg.audio.device.clone(),
    };
    let out = AudioOutput::open(format, out_cfg).context("cannot open audio output")?;
    let switch: Arc<dyn OutputSelector> = Arc::new(SavedOutput(out.device_switch()));
    Ok((Box::new(out), Some(switch)))
}

/// Device switch that also remembers the choice in `config.toml`.
struct SavedOutput<T>(T);

impl<T: OutputSelector> OutputSelector for SavedOutput<T> {
    fn devices(&self) -> Vec<String> {
        self.0.devices()
    }

    fn current(&self) -> Option<String> {
        self.0.current()
    }

    fn system_default(&self) -> Option<String> {
        self.0.system_default()
    }

    fn selected(&self) -> Option<String> {
        self.0.selected()
    }

    fn select(&self, device: Option<String>) {
        self.0.select(device.clone());
        let r = ConfigStore::system().and_then(|s| s.update(|c| c.audio.device = device));
        if let Err(e) = r {
            tracing::warn!(error = %e, "output device not saved");
        }
    }
}

/// Equalizer settings from `config.toml`, shared by the mixer and Settings.
pub fn eq_control(cfg: &Config) -> EqControl {
    let eq = EqControl::default();
    for (i, g) in cfg
        .audio
        .eq_gains
        .iter()
        .take(duckify_mixer::EQ_BANDS.len())
        .enumerate()
    {
        eq.set_gain(i, *g);
    }
    eq.set_enabled(cfg.audio.eq_enabled);
    eq
}

/// The user's equalizer profiles from `config.toml`, each with a gain for every band.
fn eq_profiles(cfg: &Config) -> EqProfiles {
    let mut profiles = EqProfiles::default();
    for p in &cfg.audio.eq_profiles {
        // A file edited by hand can hold anything.
        if p.name.trim().is_empty() || profiles.get(&p.name).is_some() {
            continue;
        }
        let max = duckify_mixer::EQ_MAX_DB;
        let mut gains = p.gains.clone();
        gains.resize(duckify_mixer::EQ_BANDS.len(), 0.0);
        for g in &mut gains {
            *g = if g.is_finite() {
                g.clamp(-max, max)
            } else {
                0.0
            };
        }
        let name = p.name.clone();
        profiles.list.push(EqProfile { name, gains });
    }
    profiles.selected = cfg.audio.eq_profile.clone();
    profiles
}

/// Settings' view of the equalizer; `save` writes `config.toml`.
struct EqHook {
    control: EqControl,
    profiles: Mutex<EqProfiles>,
}

impl EqHook {
    fn new(control: EqControl) -> Self {
        let cfg = ConfigStore::system().and_then(|s| s.load());
        let profiles = Mutex::new(cfg.map(|c| eq_profiles(&c)).unwrap_or_default());
        Self { control, profiles }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, EqProfiles> {
        self.profiles.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes the bands and the choice, and the profiles only if they are given.
    fn write(
        &self,
        selected: Option<String>,
        list: Option<&[EqProfile]>,
    ) -> Result<(), StorageError> {
        let (on, gains) = (self.control.enabled(), self.control.gains().to_vec());
        let flat = gains.iter().all(|g| *g == 0.0);
        ConfigStore::system()?.update(|c| {
            c.audio.eq_enabled = on;
            c.audio.eq_gains = if flat { Vec::new() } else { gains };
            c.audio.eq_profile = selected;
            if let Some(list) = list {
                let saved = list.iter().map(|p| duckify_storage::EqProfile {
                    name: p.name.clone(),
                    gains: p.gains.clone(),
                });
                c.audio.eq_profiles = saved.collect();
            }
        })?;
        Ok(())
    }
}

impl duckify_views::EqualizerHook for EqHook {
    fn bands(&self) -> Vec<f32> {
        duckify_mixer::EQ_BANDS.to_vec()
    }
    fn max_db(&self) -> f32 {
        duckify_mixer::EQ_MAX_DB
    }
    fn enabled(&self) -> bool {
        self.control.enabled()
    }
    fn set_enabled(&self, on: bool) {
        self.control.set_enabled(on);
        self.save();
    }
    fn gains(&self) -> Vec<f32> {
        self.control.gains().to_vec()
    }
    fn set_gain(&self, band: usize, db: f32) {
        self.control.set_gain(band, db);
    }
    fn profiles(&self) -> EqProfiles {
        self.lock().clone()
    }
    fn select_profile(&self, name: Option<String>) {
        self.lock().selected = name;
    }
    fn set_profiles(&self, profiles: EqProfiles) -> Result<(), String> {
        self.write(profiles.selected.clone(), Some(&profiles.list))
            .map_err(|e| e.to_string())?;
        *self.lock() = profiles;
        Ok(())
    }
    fn save(&self) {
        let selected = self.lock().selected.clone();
        if let Err(e) = self.write(selected, None) {
            tracing::warn!(error = %e, "equalizer not saved");
        }
    }
}

/// Offered when crossfade is turned on for the first time.
const DEFAULT_CROSSFADE: Duration = Duration::from_secs(5);

/// Crossfade from `config.toml`, shared by the player and Settings; `--crossfade`
/// has priority.
pub fn fade_control(args: &Args, cfg: &Config) -> FadeControl {
    if let Some(d) = args.crossfade {
        return FadeControl::new(!d.is_zero(), d);
    }
    let saved = Duration::from_secs_f32(cfg.crossfade.seconds);
    let duration = if saved.is_zero() {
        DEFAULT_CROSSFADE
    } else {
        saved
    };
    let fade = FadeControl::new(cfg.crossfade.active(), duration);
    fade.set_smart(cfg.crossfade.smart);
    fade
}

/// Settings' view of crossfade; every change is written to `config.toml`.
struct FadeHook(FadeControl);

impl FadeHook {
    fn save(&self) {
        let (on, seconds) = (self.0.enabled(), self.0.duration().as_secs_f32());
        let smart = self.0.smart();
        let r = ConfigStore::system().and_then(|s| {
            s.update(|c| {
                c.crossfade.enabled = on;
                c.crossfade.smart = smart;
                c.crossfade.seconds = seconds;
                // `none` in the file is another way to say "off".
                if on && c.crossfade.curve == CrossfadeCurve::None {
                    c.crossfade.curve = CrossfadeCurve::default();
                }
            })
        });
        if let Err(e) = r {
            tracing::warn!(error = %e, "crossfade not saved");
        }
    }
}

impl duckify_views::CrossfadeHook for FadeHook {
    fn enabled(&self) -> bool {
        self.0.enabled()
    }

    fn set_enabled(&self, on: bool) {
        if on && self.0.duration().is_zero() {
            self.0.set_duration(DEFAULT_CROSSFADE);
        }
        self.0.set_enabled(on);
        self.save();
    }

    fn smart(&self) -> bool {
        self.0.smart()
    }

    fn set_smart(&self, on: bool) {
        self.0.set_smart(on);
        self.save();
    }

    fn seconds(&self) -> u32 {
        (self.0.duration().as_secs_f32().round() as u32).clamp(1, self.max_seconds())
    }

    fn set_seconds(&self, seconds: u32) {
        let duration = Duration::from_secs(u64::from(seconds.clamp(1, self.max_seconds())));
        // A drag reports every pixel; only a new value is worth a write.
        if duration != self.0.duration() {
            self.0.set_duration(duration);
            self.save();
        }
    }

    fn max_seconds(&self) -> u32 {
        CrossfadeConfig::MAX_SECONDS as u32
    }
}

/// Konfiguracija plejera iz `config.toml`.
fn player_config(cfg: &Config, eq: &EqControl, fade: &FadeControl) -> PlayerConfig {
    let mut player = PlayerConfig::default();
    player.mixer.eq = eq.clone();
    // Smart crossfade measures both tracks first, and may start well before the end
    // when a track ends in silence.
    player.mixer.preload_ahead = Duration::from_secs(40);
    let curve: Arc<dyn duckify_mixer::CrossfadeCurve> = match cfg.crossfade.curve {
        CrossfadeCurve::Linear => Arc::new(Linear),
        CrossfadeCurve::EqualPower | CrossfadeCurve::None => Arc::new(EqualPower),
    };
    player.fade = FadePolicy::controlled(fade.clone(), curve);
    player
}

/// Učitava `config.toml`; ako ne može, radi sa podrazumevanim vrednostima.
pub fn load_config() -> (Config, Option<AppPaths>) {
    let paths = AppPaths::system()
        .map_err(|e| tracing::warn!(error = %e, "no system directories"))
        .ok();
    let cfg = ConfigStore::system()
        .and_then(|s| s.load())
        .map_err(|e| tracing::warn!(error = %e, "config not loaded, using defaults"))
        .unwrap_or_default();
    (cfg, paths)
}

/// Whoever has neither settings nor a cache starts Duckify for the first time, and is to
/// be asked which player to use. Written down, so that it is asked also if this run ends
/// before the answer. Has to come before [`build`], which opens the cache.
pub fn note_new_user(cfg: &mut Config, paths: Option<&AppPaths>) {
    let new = paths.is_some_and(|p| !p.config_file().exists() && !p.cache_file().exists());
    if !new || !duckify_soloist::supported() {
        return;
    }
    cfg.ask_player = true;
    let store = paths.map(|p| ConfigStore::new(p.config_file()));
    if let Some(Err(e)) = store.map(|s| s.update(|c| c.ask_player = true)) {
        tracing::warn!(error = %e, "question about the player not saved");
    }
}

/// Refresh tokens and the proxy password go to the system keyring, never to a file. One
/// store for all: it writes everything it holds at once.
pub fn secrets() -> Arc<KeyringSecretStore> {
    Arc::new(KeyringSecretStore::new())
}

/// The network proxy from `config.toml`; the demo does not use the network.
pub fn proxy_control(args: &Args, secrets: Arc<dyn SecretStore>) -> ProxyControl {
    let store = ConfigStore::system().ok();
    let config = match &store {
        Some(s) if !args.demo => s.proxy(),
        _ => Ok(ProxyConfig::default()),
    };
    ProxyControl::new(config, store, secrets)
}

/// The app, plus the output device switch (none with `--no-audio`, or when the player
/// uses an output of its own that cannot be chosen) and the player choice.
pub fn build(
    args: &Args,
    cfg: Config,
    paths: Option<AppPaths>,
    eq: &EqControl,
    fade: &FadeControl,
    secrets: Arc<dyn SecretStore>,
    proxy: &ProxyControl,
) -> anyhow::Result<(App, Outputs, Engine)> {
    // On Windows Soloist opens the chosen output by itself.
    #[cfg(target_os = "windows")]
    let direct = Arc::new(crate::direct_output::DirectOutput::new(
        cfg.audio.device.clone(),
        duckify_audio_out::endpoint_id,
    ));
    #[cfg(target_os = "windows")]
    let device: Option<duckify_soloist::OutputDevice> = {
        let direct = direct.clone();
        Some(Arc::new(move || direct.identifier()))
    };
    #[cfg(not(target_os = "windows"))]
    let device = None;
    let soloist = start_soloist(args, &cfg, paths.as_ref(), proxy, device)?;
    let engine = Engine {
        selected: Mutex::new(cfg.backend),
        undecided: AtomicBool::new(cfg.ask_player),
        normalization: Mutex::new(cfg.audio.normalization),
        captures: soloist
            .as_ref()
            .map_or_else(duckify_soloist::can_capture, |s| s.capture.is_some()),
        soloist: soloist.as_ref().map(|s| s.control.clone()),
    };
    let own_output = soloist.as_ref().is_some_and(|s| s.capture.is_none());
    let (output, outputs): (Box<dyn AudioSink>, Outputs) = if own_output {
        let format = AudioFormat::CD;
        #[cfg(target_os = "windows")]
        {
            let sink = crate::direct_output::DirectSink::new(format, direct.clone());
            (Box::new(sink), Some(Arc::new(SavedOutput(direct)) as _))
        }
        #[cfg(not(target_os = "windows"))]
        {
            let sink = NullSink::new(format, Duration::from_millis(200));
            (Box::new(sink), None)
        }
    } else {
        make_output(args, &cfg)?
    };
    let player = player_config(&cfg, eq, fade);
    if args.demo {
        let app = App::builder(
            demo_source(),
            output,
            Arc::new(demo_catalog()),
            Arc::new(FakeAuth::default()),
        )
        .player_config(player)
        .recommendations(Arc::new(demo_recommendations()))
        .build()?;
        return Ok((app, outputs, engine));
    }

    let ls_cfg = LibrespotConfig {
        // config.toml may name another app; otherwise Duckify's.
        web_api_client_id: cfg
            .spotify
            .web_api_client_id
            .clone()
            .or_else(|| Some(duckify_librespot::DEFAULT_WEB_API_CLIENT_ID.to_string())),
        audio_cache: paths.as_ref().map(audio_cache),
        proxy: proxy.relay().context("cannot start the proxy relay")?,
        ..LibrespotConfig::default()
    };
    let (auth, source, recommendations) = duckify_librespot::connect(ls_cfg, secrets)?;
    let auth = Arc::new(auth);
    let http = ReqwestTransport::through(proxy.for_requests()?)?;
    let catalog = WebApiCatalog::with_transport(auth.clone(), http);
    let catalog = Cached::new(RateLimited::new(Retrying::new(catalog)));
    let catalog = Arc::new(catalog);
    let account_cache = catalog.clone();
    let mut builder = App::builder(source, output, catalog, auth)
        .player_config(player)
        .recommendations(Arc::new(recommendations))
        .clear_api_cache(Arc::new(move || account_cache.clear()));
    // Keš na disku: liste za trenutni prikaz i sesija plejera (bez tajni).
    if let Some(p) = &paths {
        match RedbStore::open(p.cache_file()) {
            Ok(store) => builder = builder.store(Arc::new(store)),
            Err(e) => tracing::warn!(error = %e, "disk cache unavailable"),
        }
    }
    if let Some(s) = soloist {
        builder =
            builder.remote_player(Box::new(s.player), s.capture, duckify_soloist::DEVICE_NAME);
    }
    let app = builder.build()?;
    Ok((app, outputs, engine))
}

/// Links from the UI to the rest of the app: covers, saving the language, cache folder.
#[allow(clippy::too_many_arguments)]
pub fn ui_hooks(
    args: &Args,
    rt: tokio::runtime::Handle,
    app: duckify_app::AppHandle,
    secrets: Arc<KeyringSecretStore>,
    outputs: Outputs,
    eq: EqControl,
    fade: FadeControl,
    accent_palette: duckify_theme::AccentPalette,
    engine: Engine,
    proxy: Arc<ProxyControl>,
) -> anyhow::Result<duckify_views::Hooks> {
    let requests = proxy.for_requests()?;
    // Without capture the audio never passes through Duckify.
    let shaped = !args.no_audio && (engine.soloist.is_none() || engine.captures);
    // Soloist plays one track at a time, so there is nothing to overlap.
    let crossfade: Option<Arc<dyn duckify_views::CrossfadeHook>> = engine
        .soloist
        .is_none()
        .then(|| Arc::new(FadeHook(fade)) as _);
    let (changed_tx, hooks_changed) = tokio::sync::mpsc::unbounded_channel();
    let updates = crate::updates::hook(
        args,
        rt.clone(),
        app,
        requests.clone(),
        secrets,
        changed_tx.clone(),
    );
    if let Some(s) = &engine.soloist {
        s.on_change(move || {
            let _ = changed_tx.send(());
        });
    }
    let soloist = engine.soloist.clone();
    let engine: Option<Arc<dyn duckify_views::EngineHook>> =
        (!args.demo && duckify_soloist::supported()).then(|| Arc::new(engine) as _);
    let equalizer: Option<Arc<dyn duckify_views::EqualizerHook>> =
        shaped.then(|| Arc::new(EqHook::new(eq)) as _);
    let save_language: Arc<dyn Fn(duckify_i18n::Lang) + Send + Sync> = Arc::new(|lang| {
        let r = ConfigStore::system()
            .and_then(|s| s.update(|c| c.ui.language = Some(lang.code().to_string())));
        if let Err(e) = r {
            tracing::warn!(error = %e, "language not saved");
        }
    });
    let save_accent_palette: Arc<dyn Fn(duckify_theme::AccentPalette) + Send + Sync> =
        Arc::new(|palette| {
            let palette = accent_palette_to_config(palette);
            if let Err(e) = ConfigStore::system().and_then(|s| s.update(|c| c.ui.palette = palette))
            {
                tracing::warn!(error = %e, "accent palette not saved");
            }
        });
    let lyrics = (!args.demo).then(|| lyrics_lookup(rt.clone(), requests.clone()));
    let store = covers_store(args, rt, requests);
    let clear_cache: Option<Arc<dyn Fn() -> Result<(), String> + Send + Sync>> =
        store.as_ref().map(|(s, _)| {
            let s = s.clone();
            Arc::new(move || {
                let covers = s.clear().map_err(|e| e.to_string());
                AppPaths::system()
                    .map_err(|e| e.to_string())
                    .and_then(|p| clear_songs(&p, soloist.as_ref()))
                    .and(covers)
            }) as _
        });
    Ok(duckify_views::Hooks {
        accent_palette,
        save_accent_palette: Some(save_accent_palette),
        covers: store.map(|(s, ready)| {
            let lookup = move |url: &str| s.local(url);
            (duckify_views::Covers(Arc::new(lookup)), ready)
        }),
        save_language: Some(save_language),
        cache_dir: AppPaths::system().ok().map(|p| p.cache_dir),
        lyrics,
        equalizer,
        crossfade,
        engine,
        updates,
        hooks_changed: Some(hooks_changed),
        proxy: (!args.demo).then_some(proxy as _),
        library_layout: (!args.demo)
            .then(|| {
                AppPaths::system()
                    .ok()
                    .map(|p| p.config_dir.join("library.json"))
            })
            .flatten(),
        clear_cache,
        outputs,
        #[cfg(target_os = "windows")]
        window_handle_ready: None,
        #[cfg(target_os = "windows")]
        activation_requests: None,
    })
}

pub fn accent_palette_from_config(palette: ConfigAccentPalette) -> duckify_theme::AccentPalette {
    use duckify_theme::AccentPalette as T;
    use ConfigAccentPalette as C;
    match palette {
        C::Indigo => T::Indigo,
        C::Green => T::Green,
        C::Red => T::Red,
        C::Teal => T::Teal,
        C::Orange => T::Orange,
        C::Doomsday => T::Doomsday,
        C::Cover => T::Cover,
    }
}

fn accent_palette_to_config(palette: duckify_theme::AccentPalette) -> ConfigAccentPalette {
    use duckify_theme::AccentPalette as T;
    use ConfigAccentPalette as C;
    match palette {
        T::Indigo => C::Indigo,
        T::Green => C::Green,
        T::Red => C::Red,
        T::Teal => C::Teal,
        T::Orange => C::Orange,
        T::Doomsday => C::Doomsday,
        T::Cover => C::Cover,
    }
}

/// Lyrics from LRCLIB, fetched on the app's runtime.
fn lyrics_lookup(
    rt: tokio::runtime::Handle,
    proxy: Option<reqwest::Proxy>,
) -> duckify_views::LyricsLookup {
    let client = duckify_lyrics::LyricsClient::new(proxy);
    Arc::new(move |query| {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let client = client.clone();
        rt.spawn(async move {
            let r = client.fetch(&query).await.map_err(|e| e.to_string());
            if let Err(e) = &r {
                tracing::warn!(error = %e, "lyrics lookup failed");
            }
            let _ = tx.send(r);
        });
        rx
    })
}

/// Omoti sa diska (preuzimaju se u pozadini). U demo režimu nema slika.
fn covers_store(
    args: &Args,
    rt: tokio::runtime::Handle,
    proxy: Option<reqwest::Proxy>,
) -> Option<(
    Arc<duckify_images::CoverStore>,
    tokio::sync::mpsc::UnboundedReceiver<()>,
)> {
    if args.demo {
        return None;
    }
    let dir = AppPaths::system().ok()?.cache_dir.join("covers");
    Some(duckify_images::CoverStore::new(dir, rt, proxy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_deletes_the_songs_and_keeps_the_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::under(dir.path());
        assert_eq!(clear_songs(&paths, None), Ok(()));
        let song = |dir: std::path::PathBuf| {
            std::fs::create_dir_all(dir.join("92")).unwrap();
            std::fs::write(dir.join("92/song"), "audio").unwrap();
        };
        song(audio_cache(&paths));
        song(soloist_cache(&paths));
        let pairing = soloist_dir(&paths).join("data");
        std::fs::create_dir_all(&pairing).unwrap();
        assert_eq!(clear_songs(&paths, None), Ok(()));
        assert_eq!(std::fs::read_dir(&paths.cache_dir).unwrap().count(), 0);
        assert!(pairing.is_dir());
    }

    #[test]
    fn only_a_new_user_is_asked_for_the_player() {
        let asked = |prepare: fn(&AppPaths)| {
            let dir = tempfile::tempdir().unwrap();
            let paths = AppPaths::under(dir.path());
            prepare(&paths);
            let mut cfg = Config::default();
            note_new_user(&mut cfg, Some(&paths));
            let saved = ConfigStore::new(paths.config_file()).load().unwrap();
            assert_eq!(saved.ask_player, cfg.ask_player);
            cfg.ask_player
        };
        assert_eq!(asked(|_| ()), duckify_soloist::supported());
        // Never changed a setting, but has used Duckify.
        assert!(!asked(|p| {
            std::fs::create_dir_all(&p.cache_dir).unwrap();
            std::fs::write(p.cache_file(), "").unwrap();
        }));
        assert!(!asked(|p| {
            std::fs::create_dir_all(&p.config_dir).unwrap();
            std::fs::write(p.config_file(), "version = 1\n").unwrap();
        }));
    }

    /// Whoever had the old Bass boost must land on the one Settings offers.
    #[test]
    fn bass_boost_is_the_same_everywhere() {
        let offered = duckify_views::vm::EQ_PRESETS;
        let (_, gains) = offered.iter().find(|(key, _)| *key == "eq.bass").unwrap();
        assert_eq!(*gains, duckify_storage::BASS_BOOST);
    }

    #[test]
    fn profiles_edited_by_hand_are_made_usable() {
        let mut cfg = Config::default();
        let profile = |name: &str, gains: &[f32]| duckify_storage::EqProfile {
            name: name.into(),
            gains: gains.to_vec(),
        };
        cfg.audio.eq_profiles = vec![
            profile("a", &[99.0, f32::NAN]),
            profile("a", &[1.0]),
            profile(" ", &[1.0]),
            profile("b", &[1.0; 20]),
        ];
        let p = eq_profiles(&cfg);
        assert_eq!(p.list.len(), 2);
        assert_eq!(p.list[0].gains[..3], [12.0, 0.0, 0.0]);
        assert!(p.list.iter().all(|p| p.gains.len() == 10));
    }
}
