//! Javni API izlaza.

use duckify_domain::ports::{AudioSink, SinkEvent};
use duckify_domain::{AudioFormat, OutputError};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputConfig {
    /// Veličina ring bafera. Veći = manje zastoja pod opterećenjem, sporija pauza.
    pub buffer: Duration,
    /// Ime uređaja; `None` = podrazumevani sistemski (prati promene).
    pub device: Option<String>,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self { buffer: Duration::from_millis(300), device: None }
    }
}

/// Izlaz ka zvučnoj kartici; implementira `AudioSink`.
pub struct AudioOutput {
    _private: (),
}

impl AudioOutput {
    /// Otvara izlaz. `input` je format koji će pozivalac pisati (format miksera);
    /// ako uređaj radi na drugom sample rate-u, unutra se koristi resampler.
    pub fn open(input: AudioFormat, config: OutputConfig) -> Result<Self, OutputError> {
        let _ = (input, config);
        todo!("audio-out nit")
    }

    /// Ime trenutnog uređaja.
    pub fn device_name(&self) -> Option<String> {
        todo!("audio-out nit")
    }
}

impl AudioSink for AudioOutput {
    fn input_format(&self) -> AudioFormat {
        todo!("audio-out nit")
    }

    fn write(&mut self, samples: &[f32]) -> usize {
        let _ = samples;
        todo!("audio-out nit")
    }

    fn free_space(&self) -> usize {
        todo!("audio-out nit")
    }

    fn buffered(&self) -> usize {
        todo!("audio-out nit")
    }

    fn clear(&mut self) {
        todo!("audio-out nit")
    }

    fn set_paused(&mut self, paused: bool) {
        let _ = paused;
        todo!("audio-out nit")
    }

    fn drain_events(&mut self) -> Vec<SinkEvent> {
        todo!("audio-out nit")
    }
}

/// Imena dostupnih izlaznih uređaja (za podešavanja).
pub fn list_devices() -> Result<Vec<String>, OutputError> {
    todo!("audio-out nit")
}
