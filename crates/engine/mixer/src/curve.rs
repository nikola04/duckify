//! Strategy: krive za crossfade.

/// Kriva prelaza. `t` ide od 0.0 (početak prelaza) do 1.0 (kraj).
/// Vraća `(gain_izlazne, gain_ulazne)` pesme.
pub trait CrossfadeCurve: Send + Sync + std::fmt::Debug {
    fn gains(&self, t: f32) -> (f32, f32);

    /// `true` za gapless (bez preklapanja): B počinje kad A završi.
    fn is_gapless(&self) -> bool {
        false
    }
}

/// Bez preklapanja (gapless).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFade;

/// Linearni prelaz.
#[derive(Clone, Copy, Debug, Default)]
pub struct Linear;

/// Prelaz jednake snage (sin/cos): nema pada jačine u sredini.
#[derive(Clone, Copy, Debug, Default)]
pub struct EqualPower;

impl CrossfadeCurve for NoFade {
    fn gains(&self, t: f32) -> (f32, f32) {
        if t < 1.0 {
            (1.0, 0.0)
        } else {
            (0.0, 1.0)
        }
    }

    fn is_gapless(&self) -> bool {
        true
    }
}

impl CrossfadeCurve for Linear {
    fn gains(&self, t: f32) -> (f32, f32) {
        let t = t.clamp(0.0, 1.0);
        (1.0 - t, t)
    }
}

impl CrossfadeCurve for EqualPower {
    fn gains(&self, t: f32) -> (f32, f32) {
        let a = t.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
        (a.cos(), a.sin())
    }
}
