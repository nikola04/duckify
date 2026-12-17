//! Sastavljanje aplikacije (Factory + Builder).

use crate::null_sink::NullSink;
use anyhow::{bail, Context};
use duckify_app::App;
use duckify_audio_out::{AudioOutput, OutputConfig};
use duckify_domain::testing::{fake_playlist, fake_track, FakeAuth, FakeCatalog, FakeTrackSource};
use duckify_domain::{AudioFormat, TrackId};
use duckify_mixer::{EqualPower, FadePolicy};
use duckify_player::PlayerConfig;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Args {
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
                    println!("duckify [--no-audio] [--crossfade SEKUNDE] [-v]");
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

pub fn build(args: &Args) -> anyhow::Result<App> {
    let mut player = PlayerConfig::default();
    if let Some(d) = args.crossfade {
        player.fade = FadePolicy::new(d, Arc::new(EqualPower));
    }
    let format = AudioFormat::CD;
    let catalog = Arc::new(demo_catalog());
    let auth = Arc::new(FakeAuth::default());
    let app = if args.no_audio {
        App::builder(
            demo_source(),
            NullSink::new(format, Duration::from_millis(300)),
            catalog,
            auth,
        )
        .player_config(player)
        .build()?
    } else {
        let out = AudioOutput::open(format, OutputConfig::default())
            .context("ne mogu da otvorim izlaz zvuka")?;
        App::builder(demo_source(), out, catalog, auth)
            .player_config(player)
            .build()?
    };
    Ok(app)
}
