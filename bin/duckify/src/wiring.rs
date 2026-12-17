//! Sastavljanje aplikacije (Factory + Builder).

use crate::null_sink::NullSink;
use anyhow::{bail, Context};
use duckify_app::App;
use duckify_audio_out::{AudioOutput, OutputConfig};
use duckify_domain::ports::{AudioSink, SecretStore};
use duckify_domain::testing::{fake_playlist, fake_track, FakeAuth, FakeCatalog, FakeTrackSource};
use duckify_domain::{AudioFormat, StorageError, TrackId};
use duckify_librespot::LibrespotConfig;
use duckify_mixer::{EqualPower, FadePolicy};
use duckify_player::PlayerConfig;
use duckify_webapi::{Cached, RateLimited, Retrying, WebApiCatalog};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Args {
    /// Sinusni tonovi i katalog u memoriji umesto Spotify-a.
    pub demo: bool,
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
                "--no-audio" => out.no_audio = true,
                "-v" | "--verbose" => out.verbose = true,
                "--crossfade" => {
                    let secs: f64 = args
                        .next()
                        .context("--crossfade traži broj sekundi")?
                        .parse()?;
                    out.crossfade = Some(Duration::from_secs_f64(secs));
                }
                "-h" | "--help" => {
                    println!("duckify [--demo] [--no-audio] [--crossfade SEKUNDE] [-v]");
                    std::process::exit(0);
                }
                other => bail!("nepoznat argument: {other}"),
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
                &format!("{n} ton"),
                "Patka",
                album,
            );
            t.duration = Duration::from_secs(20);
            t.track_number = (i % 3 + 1) as u32;
            t
        })
        .collect();
    let c = FakeCatalog::with_tracks(tracks);
    let mut all = fake_playlist("demo-sve", "Sve demo pesme");
    all.total_tracks = 6;
    c.add_playlist(
        all,
        (1..=6).map(|i| TrackId::new(format!("demo{i}"))).collect(),
    );
    c
}

/// Izlaz zvuka po argumentima (Factory).
fn make_output(args: &Args) -> anyhow::Result<Box<dyn AudioSink>> {
    let format = AudioFormat::CD;
    if args.no_audio {
        return Ok(Box::new(NullSink::new(format, Duration::from_millis(300))));
    }
    let out = AudioOutput::open(format, OutputConfig::default())
        .context("ne mogu da otvorim izlaz zvuka")?;
    Ok(Box::new(out))
}

fn player_config(args: &Args) -> PlayerConfig {
    let mut player = PlayerConfig::default();
    if let Some(d) = args.crossfade {
        player.fade = FadePolicy::new(d, Arc::new(EqualPower));
    }
    player
}

pub fn build(args: &Args) -> anyhow::Result<App> {
    let output = make_output(args)?;
    let player = player_config(args);
    if args.demo {
        let app = App::builder(
            demo_source(),
            output,
            Arc::new(demo_catalog()),
            Arc::new(FakeAuth::default()),
        )
        .player_config(player)
        .build()?;
        return Ok(app);
    }

    // TODO(storage nit): zameniti keyring-om iz duckify-storage; do tada se prijava
    // traži pri svakom pokretanju.
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecrets::default());
    let (auth, source) = duckify_librespot::connect(LibrespotConfig::default(), secrets)?;
    let auth = Arc::new(auth);
    let catalog = Cached::new(RateLimited::new(Retrying::new(WebApiCatalog::new(
        auth.clone(),
    )?)));
    let app = App::builder(source, output, Arc::new(catalog), auth)
        .player_config(player)
        .build()?;
    Ok(app)
}

/// Privremeno skladište tajni u memoriji.
#[derive(Default)]
struct MemorySecrets(std::sync::Mutex<std::collections::HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, StorageError> {
        Ok(self
            .0
            .lock()
            .map_err(|e| StorageError::Io(e.to_string()))?
            .get(key)
            .cloned())
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), StorageError> {
        self.0
            .lock()
            .map_err(|e| StorageError::Io(e.to_string()))?
            .insert(key.into(), secret.into());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.0
            .lock()
            .map_err(|e| StorageError::Io(e.to_string()))?
            .remove(key);
        Ok(())
    }
}
