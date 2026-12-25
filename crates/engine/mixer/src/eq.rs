//! Ten-band graphic equalizer (peaking biquads, RBJ cookbook).
//!
//! The UI changes bands through [`EqControl`] (atomics, no locks); the mixer's
//! [`Equalizer`] notices the change on its next `process` and recomputes the
//! filter coefficients in place. `process` does not allocate.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

/// Centre frequencies of the bands (Hz).
pub const EQ_BANDS: [f32; 10] = [
    32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
/// Gain range of a band (dB).
pub const EQ_MAX_DB: f32 = 12.0;
/// Most channels filtered (more are left as they are).
const MAX_CHANNELS: usize = 8;
const Q: f32 = 1.1;

struct Shared {
    enabled: AtomicBool,
    gains: [AtomicU32; 10],
    version: AtomicU64,
}

/// Handle the UI uses to change the equalizer; cheap to clone.
#[derive(Clone)]
pub struct EqControl(Arc<Shared>);

impl Default for EqControl {
    fn default() -> Self {
        Self(Arc::new(Shared {
            enabled: AtomicBool::new(false),
            gains: std::array::from_fn(|_| AtomicU32::new(0f32.to_bits())),
            version: AtomicU64::new(0),
        }))
    }
}

impl std::fmt::Debug for EqControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EqControl")
            .field("enabled", &self.enabled())
            .field("gains", &self.gains())
            .finish()
    }
}

impl EqControl {
    pub fn enabled(&self) -> bool {
        self.0.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, on: bool) {
        self.0.enabled.store(on, Ordering::Relaxed);
        self.bump();
    }

    /// Gains in dB, one per band of [`EQ_BANDS`].
    pub fn gains(&self) -> [f32; 10] {
        std::array::from_fn(|i| f32::from_bits(self.0.gains[i].load(Ordering::Relaxed)))
    }

    /// Sets one band (clamped to ±[`EQ_MAX_DB`]).
    pub fn set_gain(&self, band: usize, db: f32) {
        if let Some(g) = self.0.gains.get(band) {
            let db = if db.is_finite() {
                db.clamp(-EQ_MAX_DB, EQ_MAX_DB)
            } else {
                0.0
            };
            g.store(db.to_bits(), Ordering::Relaxed);
            self.bump();
        }
    }

    pub fn set_gains(&self, gains: [f32; 10]) {
        for (i, g) in gains.into_iter().enumerate() {
            self.set_gain(i, g);
        }
    }

    fn bump(&self) {
        self.0.version.fetch_add(1, Ordering::Release);
    }

    fn version(&self) -> u64 {
        self.0.version.load(Ordering::Acquire)
    }
}

#[derive(Clone, Copy, Default)]
struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Coeffs {
    /// Peaking EQ (RBJ).
    fn peaking(freq: f32, db: f32, rate: f32) -> Self {
        let a = 10f32.powf(db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * (freq / rate).min(0.49);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * Q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }

    /// How much the filter amplifies `freq` (linear).
    fn response(&self, freq: f32, rate: f32) -> f64 {
        let w = std::f64::consts::TAU * f64::from(freq / rate).min(0.49);
        let magnitude = |c0: f32, c1: f32, c2: f32| {
            let (c0, c1, c2) = (f64::from(c0), f64::from(c1), f64::from(c2));
            let re = c0 + c1 * w.cos() + c2 * (2.0 * w).cos();
            let im = c1 * w.sin() + c2 * (2.0 * w).sin();
            re.hypot(im)
        };
        magnitude(self.b0, self.b1, self.b2) / magnitude(1.0, self.a1, self.a2)
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    z1: f32,
    z2: f32,
}

/// The mixer's side: filters interleaved samples.
pub struct Equalizer {
    control: EqControl,
    seen: u64,
    rate: f32,
    channels: usize,
    active: bool,
    preamp: f32,
    /// Bands that are not flat (others are skipped).
    bands: [(bool, Coeffs); 10],
    state: [[State; MAX_CHANNELS]; 10],
}

impl Equalizer {
    pub fn new(control: EqControl, sample_rate: u32, channels: usize) -> Self {
        let mut eq = Self {
            control,
            seen: u64::MAX,
            rate: sample_rate as f32,
            channels: channels.clamp(1, MAX_CHANNELS),
            active: false,
            preamp: 1.0,
            bands: [(false, Coeffs::default()); 10],
            state: [[State::default(); MAX_CHANNELS]; 10],
        };
        eq.refresh();
        eq
    }

    fn refresh(&mut self) {
        let v = self.control.version();
        if v == self.seen {
            return;
        }
        self.seen = v;
        let gains = self.control.gains();
        let enabled = self.control.enabled();
        let mut any = false;
        for (i, &db) in gains.iter().enumerate() {
            let on = enabled && db.abs() >= 0.05;
            any |= on;
            if on {
                self.bands[i] = (true, Coeffs::peaking(EQ_BANDS[i], db, self.rate));
            } else {
                self.bands[i].0 = false;
                self.state[i] = [State::default(); MAX_CHANNELS];
            }
        }
        // Headroom: boosting would clip, so lower everything by the largest boost.
        self.preamp = (1.0 / self.peak()) as f32;
        self.active = any;
    }

    /// Largest amplification of all active bands together (at least 1). Neighbouring
    /// bands overlap, so this is more than the highest slider.
    fn peak(&self) -> f64 {
        let between = EQ_BANDS.windows(2).map(|w| (w[0] * w[1]).sqrt());
        EQ_BANDS
            .iter()
            .copied()
            .chain(between)
            .map(|freq| {
                self.bands
                    .iter()
                    .filter(|(on, _)| *on)
                    .map(|(_, k)| k.response(freq, self.rate))
                    .product::<f64>()
            })
            .fold(1.0, f64::max)
    }

    /// Filters interleaved samples in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        self.refresh();
        if !self.active {
            return;
        }
        let ch = self.channels;
        for frame in samples.chunks_mut(ch) {
            for (c, s) in frame.iter_mut().enumerate() {
                let mut x = *s * self.preamp;
                for (b, (on, k)) in self.bands.iter().enumerate() {
                    if !on {
                        continue;
                    }
                    let st = &mut self.state[b][c];
                    // Transposed direct form II.
                    let y = k.b0 * x + st.z1;
                    st.z1 = k.b1 * x - k.a1 * y + st.z2;
                    st.z2 = k.b2 * x - k.a2 * y;
                    x = y;
                }
                *s = x;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, rate: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / rate).sin() * 0.25)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn off_or_flat_leaves_samples_alone() {
        let c = EqControl::default();
        let mut eq = Equalizer::new(c.clone(), 44_100, 1);
        let src = sine(1000.0, 44_100.0, 4410);
        let mut out = src.clone();
        eq.process(&mut out);
        assert_eq!(out, src);
        c.set_enabled(true);
        eq.process(&mut out);
        assert_eq!(out, src);
    }

    #[test]
    fn cutting_a_band_lowers_that_frequency_only() {
        let c = EqControl::default();
        c.set_enabled(true);
        c.set_gain(5, -12.0); // 1 kHz
        let mut eq = Equalizer::new(c.clone(), 44_100, 1);
        let mut hit = sine(1000.0, 44_100.0, 44_100);
        eq.process(&mut hit);
        let mut eq = Equalizer::new(c, 44_100, 1);
        let mut miss = sine(60.0, 44_100.0, 44_100);
        eq.process(&mut miss);
        let base = rms(&sine(1000.0, 44_100.0, 44_100));
        assert!(rms(&hit[22_050..]) < base * 0.4, "1 kHz should drop");
        assert!(rms(&miss[22_050..]) > base * 0.85, "60 Hz should stay");
    }

    #[test]
    fn gains_are_clamped_and_boost_does_not_clip() {
        let c = EqControl::default();
        c.set_gain(0, 40.0);
        assert_eq!(c.gains()[0], EQ_MAX_DB);
        c.set_enabled(true);
        let mut eq = Equalizer::new(c, 44_100, 2);
        let mut x: Vec<f32> = sine(32.0, 44_100.0, 88_200)
            .into_iter()
            .flat_map(|v| [v * 3.6, v * 3.6])
            .collect();
        eq.process(&mut x);
        let peak = x[44_100..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak <= 1.0, "peak {peak}");
    }

    #[test]
    fn neighbouring_boosts_do_not_clip() {
        // Loud music, "bass" preset and the extreme setting: the boosts add up.
        for gains in [
            [5.0, 4.5, 3.5, 1.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0],
            [EQ_MAX_DB; 10],
        ] {
            for freq in [32.0, 45.0, 64.0, 90.0, 125.0, 700.0, 1000.0] {
                let c = EqControl::default();
                c.set_enabled(true);
                c.set_gains(gains);
                let mut eq = Equalizer::new(c, 44_100, 1);
                let mut x: Vec<f32> = sine(freq, 44_100.0, 44_100)
                    .into_iter()
                    .map(|v| v * 4.0)
                    .collect();
                eq.process(&mut x);
                let peak = x[22_050..].iter().fold(0f32, |m, v| m.max(v.abs()));
                assert!(peak <= 1.01, "{freq} Hz: peak {peak}");
            }
        }
    }
}
