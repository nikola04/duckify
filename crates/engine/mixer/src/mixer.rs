//! Mixer sa dve trake.

use crate::policy::FadePlan;
use duckify_domain::ports::PcmStream;
use duckify_domain::{AudioFormat, SourceError, TrackId};
use std::time::Duration;
use thiserror::Error;

#[derive(Clone, Debug)]
pub struct MixerConfig {
    pub format: AudioFormat,
    /// Koliko pre kraja trenutne pesme Mixer traži sledeću (`MixerEvent::PreloadWanted`).
    /// Mora biti veće od najdužeg crossfade-a.
    pub preload_ahead: Duration,
    /// Trajanje rampe jačine.
    pub volume_ramp: Duration,
    pub initial_volume: f32,
}

impl Default for MixerConfig {
    fn default() -> Self {
        Self {
            format: AudioFormat::CD,
            preload_ahead: Duration::from_secs(15),
            volume_ramp: Duration::from_millis(50),
            initial_volume: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum MixerError {
    /// Tok nije u formatu miksera (resampling radi audio-out, ne mikser).
    #[error("format toka {got:?} ne odgovara mikseru {expected:?}")]
    FormatMismatch { expected: AudioFormat, got: AudioFormat },
    #[error("nema trenutne pesme")]
    NothingPlaying,
    #[error(transparent)]
    Source(#[from] SourceError),
}

/// Događaji iz `render`-a. Pozivalac ih obrađuje posle svakog poziva.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixerEvent {
    /// Trenutna pesma ulazi u poslednjih `preload_ahead`, a traka B je prazna.
    /// Javlja se jednom po pesmi.
    PreloadWanted { track: TrackId, remaining: Duration },
    /// Pesma sa trake B je postala trenutna (prelaz počeo ili gapless nastavak).
    TrackStarted(TrackId),
    /// Pesma je potpuno završena (poslednji njen uzorak je izmešan).
    TrackFinished(TrackId),
    /// Nema više ničega za puštanje; ostatak `out` je tišina.
    Drained,
}

/// Rezultat jednog `render` poziva. Fiksne veličine, da `render` ne bi alocirao.
#[derive(Clone, Debug, Default)]
pub struct RenderInfo {
    /// Broj upisanih "pravih" uzoraka (ostatak do `out.len()` je tišina).
    pub written: usize,
    /// Najviše 4 događaja po pozivu (redom kojim su nastali).
    pub events: [Option<MixerEvent>; 4],
}

impl RenderInfo {
    pub fn events(&self) -> impl Iterator<Item = &MixerEvent> {
        self.events.iter().flatten()
    }
}

pub struct Mixer {
    _private: (),
}

impl Mixer {
    pub fn new(config: MixerConfig) -> Self {
        let _ = config;
        todo!("mixer nit")
    }

    pub fn format(&self) -> AudioFormat {
        todo!("mixer nit")
    }

    /// Odmah zamenjuje trenutnu pesmu (bez prelaza) i briše traku B.
    pub fn play_now(&mut self, track: TrackId, stream: Box<dyn PcmStream>) -> Result<(), MixerError> {
        let _ = (track, stream);
        todo!("mixer nit")
    }

    /// Postavlja sledeću pesmu na traku B sa planom prelaza. Zamenjuje prethodni preload.
    pub fn preload(
        &mut self,
        track: TrackId,
        stream: Box<dyn PcmStream>,
        plan: FadePlan,
    ) -> Result<(), MixerError> {
        let _ = (track, stream, plan);
        todo!("mixer nit")
    }

    /// Briše traku B (npr. red se promenio).
    pub fn cancel_preload(&mut self) {
        todo!("mixer nit")
    }

    /// ID pesme na traci B, ako postoji.
    pub fn preloaded(&self) -> Option<&TrackId> {
        todo!("mixer nit")
    }

    /// Popunjava ceo `out` (interleaved, format miksera); gde nema zvuka upisuje 0.0.
    /// Primenjuje jačinu. Ne alocira.
    pub fn render(&mut self, out: &mut [f32]) -> RenderInfo {
        let _ = out;
        todo!("mixer nit")
    }

    /// Seek u trenutnoj pesmi; prekida prelaz u toku i briše traku B.
    pub fn seek(&mut self, pos: Duration) -> Result<(), MixerError> {
        let _ = pos;
        todo!("mixer nit")
    }

    pub fn current(&self) -> Option<&TrackId> {
        todo!("mixer nit")
    }

    /// Pozicija trenutne pesme (koliko je izmešano, ne koliko je pušteno na uređaju).
    pub fn position(&self) -> Option<Duration> {
        todo!("mixer nit")
    }

    pub fn duration(&self) -> Option<Duration> {
        todo!("mixer nit")
    }

    pub fn set_volume(&mut self, volume: f32) {
        let _ = volume;
        todo!("mixer nit")
    }

    pub fn volume(&self) -> f32 {
        todo!("mixer nit")
    }

    /// Prazni obe trake.
    pub fn stop(&mut self) {
        todo!("mixer nit")
    }
}
