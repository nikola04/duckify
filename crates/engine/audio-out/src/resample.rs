//! Strategy: konverzija sample rate-a.
//!
//! Resampler radi u niti koja piše (dekoder/mikser), nikad u real-time callback-u.

use rubato::{FftFixedIn, Resampler as _};

/// Pretvara interleaved uzorke iz ulaznog u izlazni sample rate.
pub trait Resampler: Send {
    /// Dodaje konvertovane uzorke na kraj `output`. Ne sme da se zove iz real-time niti.
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>);
    /// Briše interno stanje (posle seek-a / clear-a).
    fn reset(&mut self);
    /// Koliko ulaznih uzoraka (svi kanali) čeka unutra, još bez izlaza.
    fn pending_input(&self) -> usize {
        0
    }
}

/// Kad se sample rate poklapa.
#[derive(Clone, Copy, Debug, Default)]
pub struct Passthrough;

impl Resampler for Passthrough {
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        output.extend_from_slice(input);
    }

    fn reset(&mut self) {}
}

/// Veličina ulaznog bloka za rubato (u frejmovima). ~23 ms na 44,1 kHz.
const CHUNK_FRAMES: usize = 1024;

/// Visokokvalitetna konverzija fiksnog odnosa (rubato FFT resampler).
///
/// Ulaz se skuplja u blokove od 1024 frejma; izlaz se pojavljuje kad se blok
/// popuni. Početno kašnjenje filtera se odseca, pa se pozicija ne pomera.
pub struct RubatoResampler {
    inner: FftFixedIn<f32>,
    channels: usize,
    /// Deinterleaved ulaz koji čeka da se blok popuni.
    pending: Vec<Vec<f32>>,
    /// Prealocirani deinterleaved izlaz.
    out: Vec<Vec<f32>>,
    /// Koliko izlaznih frejmova još treba odbaciti (kašnjenje filtera).
    delay_left: usize,
}

impl RubatoResampler {
    /// Pravi resampler `from_hz` → `to_hz` za `channels` kanala.
    pub fn new(from_hz: u32, to_hz: u32, channels: u16) -> Result<Self, String> {
        let channels = usize::from(channels.max(1));
        let inner =
            FftFixedIn::<f32>::new(from_hz as usize, to_hz as usize, CHUNK_FRAMES, 2, channels)
                .map_err(|e| e.to_string())?;
        let out_max = inner.output_frames_max();
        let delay_left = inner.output_delay();
        Ok(Self {
            inner,
            channels,
            pending: (0..channels)
                .map(|_| Vec::with_capacity(CHUNK_FRAMES))
                .collect(),
            out: (0..channels).map(|_| vec![0.0; out_max]).collect(),
            delay_left,
        })
    }

    fn run_chunk(&mut self, output: &mut Vec<f32>) {
        let result = self
            .inner
            .process_into_buffer(&self.pending, &mut self.out, None);
        self.pending.iter_mut().for_each(Vec::clear);
        let produced = match result {
            Ok((_, produced)) => produced,
            Err(e) => {
                // Ne bi trebalo da se desi (dimenzije su fiksne); blok se odbacuje.
                tracing::warn!("rubato: neuspela konverzija bloka: {e}");
                return;
            }
        };
        let skip = self.delay_left.min(produced);
        self.delay_left -= skip;
        output.reserve((produced - skip) * self.channels);
        for frame in skip..produced {
            for ch in &self.out {
                output.push(ch[frame]);
            }
        }
    }
}

impl Resampler for RubatoResampler {
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        for frame in input.chunks_exact(self.channels) {
            for (ch, &s) in self.pending.iter_mut().zip(frame) {
                ch.push(s);
            }
            if self.pending[0].len() >= self.inner.input_frames_next() {
                self.run_chunk(output);
            }
        }
    }

    fn reset(&mut self) {
        self.inner.reset();
        self.pending.iter_mut().for_each(Vec::clear);
        self.delay_left = self.inner.output_delay();
    }

    fn pending_input(&self) -> usize {
        self.pending[0].len() * self.channels
    }
}

/// Bira strategiju: `Passthrough` kad se rate poklapa, inače rubato.
pub(crate) fn make_resampler(from_hz: u32, to_hz: u32, channels: u16) -> Box<dyn Resampler> {
    if from_hz == to_hz {
        return Box::new(Passthrough);
    }
    match RubatoResampler::new(from_hz, to_hz, channels) {
        Ok(r) => Box::new(r),
        Err(e) => {
            tracing::error!("rubato nije dostupan ({e}); koristi se linearna interpolacija");
            Box::new(LinearResampler::new(from_hz, to_hz, channels))
        }
    }
}

/// Jednostavna linearna interpolacija. Rezervna strategija, i za jednokratnu
/// konverziju sadržaja bafera pri prelasku na uređaj sa drugim rate-om.
pub(crate) struct LinearResampler {
    step: f64,
    channels: usize,
    /// Pozicija sledećeg izlaznog frejma između `prev` (0.0) i sledećeg ulaza (1.0).
    pos: f64,
    prev: Vec<f32>,
    has_prev: bool,
}

impl LinearResampler {
    pub(crate) fn new(from_hz: u32, to_hz: u32, channels: u16) -> Self {
        let channels = usize::from(channels.max(1));
        Self {
            step: f64::from(from_hz.max(1)) / f64::from(to_hz.max(1)),
            channels,
            pos: 0.0,
            prev: vec![0.0; channels],
            has_prev: false,
        }
    }
}

impl Resampler for LinearResampler {
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        for frame in input.chunks_exact(self.channels) {
            if !self.has_prev {
                self.prev.copy_from_slice(frame);
                self.has_prev = true;
                continue;
            }
            while self.pos < 1.0 {
                let t = self.pos as f32;
                for (p, &n) in self.prev.iter().zip(frame) {
                    output.push(p + (n - p) * t);
                }
                self.pos += self.step;
            }
            self.pos -= 1.0;
            self.prev.copy_from_slice(frame);
        }
    }

    fn reset(&mut self) {
        self.pos = 0.0;
        self.has_prev = false;
    }

    fn pending_input(&self) -> usize {
        if self.has_prev {
            self.channels
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin();
                [s, s]
            })
            .collect()
    }

    /// Broj prolazaka kroz nulu naviše na kanalu 0 (procena frekvencije).
    fn zero_crossings(interleaved: &[f32]) -> usize {
        let l: Vec<f32> = interleaved.iter().step_by(2).copied().collect();
        l.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn passthrough_kopira() {
        let mut out = Vec::new();
        Passthrough.process(&[1.0, 2.0], &mut out);
        assert_eq!(out, vec![1.0, 2.0]);
    }

    #[test]
    fn rubato_44k_u_48k_cuva_trajanje_i_frekvenciju() {
        let mut r = RubatoResampler::new(44_100, 48_000, 2).unwrap();
        let input = sine(44_100, 1_000.0, 44_100);
        let mut out = Vec::new();
        for block in input.chunks(777 * 2) {
            r.process(block, &mut out);
        }
        let produced = out.len() / 2;
        let consumed = 44_100 - r.pending_input() / 2;
        let expected = consumed * 48_000 / 44_100;
        // Odsecanje kašnjenja filtera "pojede" deo prvog bloka.
        assert!(
            produced.abs_diff(expected) < 1_200,
            "{produced} vs {expected}"
        );
        let secs = produced as f32 / 48_000.0;
        let hz = zero_crossings(&out) as f32 / secs;
        assert!((hz - 1_000.0).abs() < 10.0, "{hz}");
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.05));
    }

    #[test]
    fn rubato_reset_brise_stanje() {
        let mut r = RubatoResampler::new(48_000, 44_100, 2).unwrap();
        let mut out = Vec::new();
        r.process(&sine(48_000, 440.0, 100), &mut out);
        assert!(r.pending_input() > 0);
        r.reset();
        assert_eq!(r.pending_input(), 0);
    }

    #[test]
    fn linearni_menja_broj_frejmova_po_odnosu() {
        let mut r = LinearResampler::new(44_100, 48_000, 2);
        let mut out = Vec::new();
        r.process(&sine(44_100, 440.0, 44_100), &mut out);
        assert!((out.len() / 2).abs_diff(48_000) < 4, "{}", out.len() / 2);
    }

    #[test]
    fn make_resampler_bira_passthrough_za_isti_rate() {
        let mut p = make_resampler(44_100, 44_100, 2);
        let mut out = Vec::new();
        p.process(&[0.5; 8], &mut out);
        assert_eq!(out.len(), 8);
    }
}
