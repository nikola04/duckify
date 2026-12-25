//! Opis formata PCM zvuka.

use serde::{Deserialize, Serialize};

/// Broj uzoraka u sekundi po kanalu (Hz).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SampleRate(pub u32);

impl SampleRate {
    pub const HZ_44100: Self = Self(44_100);
    pub const HZ_48000: Self = Self(48_000);

    pub fn get(self) -> u32 {
        self.0
    }
}

/// Broj kanala (1 = mono, 2 = stereo).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Channels(pub u16);

impl Channels {
    pub const MONO: Self = Self(1);
    pub const STEREO: Self = Self(2);

    pub fn get(self) -> u16 {
        self.0
    }
}

/// Format interleaved `f32` PCM toka.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AudioFormat {
    pub sample_rate: SampleRate,
    pub channels: Channels,
}

impl AudioFormat {
    /// Standardni format librespot-a: 44,1 kHz stereo.
    pub const CD: Self = Self {
        sample_rate: SampleRate::HZ_44100,
        channels: Channels::STEREO,
    };

    pub fn new(sample_rate: u32, channels: u16) -> Self {
        Self {
            sample_rate: SampleRate(sample_rate),
            channels: Channels(channels),
        }
    }

    /// Broj uzoraka (svi kanali) za zadato trajanje.
    pub fn samples_for(&self, d: std::time::Duration) -> usize {
        let frames = (d.as_secs_f64() * f64::from(self.sample_rate.0)).round() as usize;
        frames * usize::from(self.channels.0)
    }

    /// Trajanje zadatog broja uzoraka (svi kanali).
    pub fn duration_of(&self, samples: usize) -> std::time::Duration {
        let ch = usize::from(self.channels.0.max(1));
        let rate = f64::from(self.sample_rate.0.max(1));
        std::time::Duration::from_secs_f64((samples / ch) as f64 / rate)
    }
}

impl Default for AudioFormat {
    fn default() -> Self {
        Self::CD
    }
}

/// What is known about the quality of the source that plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioQuality {
    /// Format and bitrate, e.g. "Ogg Vorbis · 320 kbps".
    Format(String),
    /// Spotify's name for the quality; the bitrate behind it is not reported.
    Tier(QualityTier),
    Lossless {
        bit_depth: Option<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QualityTier {
    Low,
    Normal,
    High,
    VeryHigh,
}

/// Loudness that songs are brought to; the levels are those of the Spotify app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Normalization {
    /// Every song as loud as it was mastered.
    #[default]
    Off,
    Quiet,
    Normal,
    Loud,
}

impl Normalization {
    pub const ALL: [Self; 4] = [Self::Off, Self::Quiet, Self::Normal, Self::Loud];
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn samples_roundtrip() {
        let f = AudioFormat::CD;
        let n = f.samples_for(Duration::from_secs(1));
        assert_eq!(n, 88_200);
        assert_eq!(f.duration_of(n), Duration::from_secs(1));
    }
}
