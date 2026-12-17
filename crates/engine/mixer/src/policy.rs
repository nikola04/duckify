//! Odluka o prelazu između dve pesme (Single Responsibility: Mixer meša,
//! `FadePolicy` odlučuje).

use crate::curve::{CrossfadeCurve, EqualPower, NoFade};
use std::sync::Arc;
use std::time::Duration;

/// Šta pozivalac zna o prelazu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FadeContext {
    /// Obe pesme su sa istog albuma (npr. kontekst reda je album).
    pub same_album: bool,
}

/// Konkretan plan prelaza koji Mixer izvršava.
#[derive(Clone, Debug)]
pub struct FadePlan {
    pub curve: Arc<dyn CrossfadeCurve>,
    /// Dužina preklapanja; ignoriše se kad je kriva gapless.
    pub duration: Duration,
}

impl FadePlan {
    pub fn gapless() -> Self {
        Self {
            curve: Arc::new(NoFade),
            duration: Duration::ZERO,
        }
    }
}

/// Podešavanje crossfade-a iz konfiguracije.
#[derive(Clone, Debug)]
pub struct FadePolicy {
    /// `Duration::ZERO` isključuje crossfade.
    pub crossfade: Duration,
    pub curve: Arc<dyn CrossfadeCurve>,
}

impl Default for FadePolicy {
    fn default() -> Self {
        Self {
            crossfade: Duration::ZERO,
            curve: Arc::new(EqualPower),
        }
    }
}

impl FadePolicy {
    pub fn new(crossfade: Duration, curve: Arc<dyn CrossfadeCurve>) -> Self {
        Self { crossfade, curve }
    }

    /// Pravilo: isti album ili isključen crossfade → gapless; inače podešena kriva.
    pub fn decide(&self, ctx: FadeContext) -> FadePlan {
        if ctx.same_album || self.crossfade.is_zero() || self.curve.is_gapless() {
            FadePlan::gapless()
        } else {
            FadePlan {
                curve: self.curve.clone(),
                duration: self.crossfade,
            }
        }
    }
}
