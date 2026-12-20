//! Zajednički pomoćni tokovi za testove.

#![allow(dead_code)]

use duckify_domain::ports::PcmStream;
use duckify_domain::{AudioFormat, SourceError};
use std::time::Duration;

/// Format za testove: 1000 Hz stereo (lako se računa).
pub const FMT: AudioFormat = AudioFormat {
    sample_rate: duckify_domain::SampleRate(1000),
    channels: duckify_domain::Channels(2),
};

/// Tok čija je vrednost svakog uzorka `base + indeks_frejma` (oba kanala isto),
/// ili stalna vrednost. `max_read` ograničava koliko frejmova vraća po pozivu.
pub struct TestStream {
    pub format: AudioFormat,
    pub frames: u64,
    pub pos: u64,
    pub base: f32,
    pub constant: Option<f32>,
    pub max_read: usize,
}

impl TestStream {
    pub fn counting(base: f32, frames: u64) -> Self {
        Self {
            format: FMT,
            frames,
            pos: 0,
            base,
            constant: None,
            max_read: usize::MAX,
        }
    }

    pub fn constant(v: f32, frames: u64) -> Self {
        Self {
            format: FMT,
            frames,
            pos: 0,
            base: 0.0,
            constant: Some(v),
            max_read: usize::MAX,
        }
    }

    pub fn chunky(mut self, max_read: usize) -> Self {
        self.max_read = max_read;
        self
    }

    pub fn boxed(self) -> Box<dyn PcmStream> {
        Box::new(self)
    }
}

impl PcmStream for TestStream {
    fn read(&mut self, out: &mut [f32]) -> Result<usize, SourceError> {
        let ch = usize::from(self.format.channels.get());
        let frames = (out.len() / ch)
            .min(self.max_read)
            .min((self.frames - self.pos) as usize);
        for i in 0..frames {
            let v = self
                .constant
                .unwrap_or(self.base + (self.pos + i as u64) as f32);
            out[i * ch..(i + 1) * ch].fill(v);
        }
        self.pos += frames as u64;
        Ok(frames * ch)
    }

    fn seek(&mut self, pos: Duration) -> Result<(), SourceError> {
        let f = (pos.as_secs_f64() * f64::from(self.format.sample_rate.get())).round() as u64;
        self.pos = f.min(self.frames);
        Ok(())
    }

    fn format(&self) -> AudioFormat {
        self.format
    }

    fn duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(
            self.frames as f64 / f64::from(self.format.sample_rate.get()),
        ))
    }
}
