//! Softverska jačina sa glatkom promenom (bez "klikova").

use std::time::Duration;

/// Jačina u opsegu [0.0, 1.0] (linearna amplituda), menja se postepeno.
///
/// Rampa je po frejmu: svi kanali jednog frejma dobijaju istu jačinu.
#[derive(Clone, Debug)]
pub struct Gain {
    current: f32,
    target: f32,
    /// Promena jačine po frejmu (0 → 1 traje `ramp`); `f32::INFINITY` = skok.
    step: f32,
    channels: usize,
}

impl Gain {
    /// `ramp`: koliko traje promena od 0 do 1 (npr. 50 ms). `sample_rate`/`channels`
    /// određuju korak po uzorku.
    pub fn new(initial: f32, ramp: Duration, sample_rate: u32, channels: u16) -> Self {
        let initial = sanitize(initial);
        let ramp_frames = ramp.as_secs_f64() * f64::from(sample_rate);
        let step = if ramp_frames >= 1.0 {
            (1.0 / ramp_frames) as f32
        } else {
            f32::INFINITY
        };
        Self {
            current: initial,
            target: initial,
            step,
            channels: usize::from(channels.max(1)),
        }
    }

    /// Postavlja ciljnu jačinu; primenjuje se postepeno u `apply`.
    pub fn set_target(&mut self, volume: f32) {
        self.target = sanitize(volume);
    }

    /// Sets the volume at once, without a ramp (nothing is playing yet).
    pub fn jump(&mut self, volume: f32) {
        self.target = sanitize(volume);
        self.current = self.target;
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    /// Jačina koja se trenutno primenjuje (usred rampe se razlikuje od `target`).
    pub fn current(&self) -> f32 {
        self.current
    }

    /// Množi interleaved uzorke trenutnom jačinom, uz rampu. Ne alocira.
    pub fn apply(&mut self, samples: &mut [f32]) {
        let ch = self.channels;
        let mut frames = samples.chunks_mut(ch);
        while self.current != self.target {
            let Some(frame) = frames.next() else {
                return;
            };
            let diff = self.target - self.current;
            if diff.abs() <= self.step {
                self.current = self.target;
            } else {
                self.current += self.step.copysign(diff);
            }
            for s in frame {
                *s *= self.current;
            }
        }
        // Rampa je gotova: stalna jačina za ostatak.
        if self.current == 1.0 {
            return;
        }
        let g = self.current;
        for frame in frames {
            for s in frame {
                *s *= g;
            }
        }
    }
}

fn sanitize(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn jump_applies_without_ramp() {
        let mut g = Gain::new(1.0, Duration::from_millis(50), 1000, 1);
        g.jump(0.2);
        let mut s = [1.0f32; 4];
        g.apply(&mut s);
        assert!(s.iter().all(|v| (*v - 0.2).abs() < 1e-6), "{s:?}");
    }

    use super::*;

    #[test]
    fn stalna_jacina_mnozi() {
        let mut g = Gain::new(0.5, Duration::from_millis(10), 1000, 2);
        let mut s = vec![1.0; 8];
        g.apply(&mut s);
        assert!(s.iter().all(|&v| v == 0.5));
    }

    #[test]
    fn rampa_je_glatka_i_stize_do_cilja() {
        // 1000 Hz, rampa 10 ms = 10 frejmova za 0 → 1.
        let mut g = Gain::new(1.0, Duration::from_millis(10), 1000, 2);
        g.set_target(0.0);
        assert_eq!(g.target(), 0.0);
        let mut s = vec![1.0; 40];
        g.apply(&mut s);
        for f in s.chunks(2) {
            assert_eq!(f[0], f[1], "isti gain za sve kanale frejma");
        }
        for w in s.windows(2) {
            assert!(w[1] <= w[0], "monotono opada");
            assert!(w[0] - w[1] <= 0.1 + 1e-6, "bez skokova");
        }
        assert!((s[0] - 0.9).abs() < 1e-6);
        assert_eq!(s[19], 0.0, "posle 10 frejmova je tišina");
        assert_eq!(g.current(), 0.0);
    }

    #[test]
    fn rampa_se_nastavlja_preko_poziva() {
        let mut g = Gain::new(0.0, Duration::from_millis(10), 1000, 1);
        g.set_target(1.0);
        let mut a = vec![1.0; 5];
        g.apply(&mut a);
        let mut b = vec![1.0; 10];
        g.apply(&mut b);
        assert!((a[4] - 0.5).abs() < 1e-6);
        assert!((b[0] - 0.6).abs() < 1e-6);
        assert_eq!(b[9], 1.0);
    }

    #[test]
    fn nulta_rampa_je_skok_i_vrednosti_se_ogranicavaju() {
        let mut g = Gain::new(2.0, Duration::ZERO, 44_100, 2);
        assert_eq!(g.target(), 1.0);
        g.set_target(0.25);
        let mut s = vec![1.0; 4];
        g.apply(&mut s);
        assert!(s.iter().all(|&v| v == 0.25));
        g.set_target(f32::NAN);
        assert_eq!(g.target(), 0.0);
    }
}
