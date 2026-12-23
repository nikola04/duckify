//! Odluka o prelazu između dve pesme (Single Responsibility: Mixer meša,
//! `FadePolicy` odlučuje).

use crate::curve::{CrossfadeCurve, EqualPower, NoFade};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Šta pozivalac zna o prelazu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FadeContext {
    /// Obe pesme su sa istog albuma (npr. kontekst reda je album).
    pub same_album: bool,
    /// Duration of the shorter of the two tracks, if known.
    pub shorter: Option<Duration>,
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

/// Crossfade setting shared with the UI; cheap to clone. A change applies from the
/// next transition that is not prepared yet.
#[derive(Clone, Debug, Default)]
pub struct FadeControl(Arc<FadeSetting>);

#[derive(Debug, Default)]
struct FadeSetting {
    enabled: AtomicBool,
    millis: AtomicU32,
}

impl FadeControl {
    pub fn new(enabled: bool, duration: Duration) -> Self {
        let control = Self::default();
        control.set_duration(duration);
        control.set_enabled(enabled);
        control
    }

    pub fn enabled(&self) -> bool {
        self.0.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, on: bool) {
        self.0.enabled.store(on, Ordering::Relaxed);
    }

    /// The chosen duration, kept while crossfade is off.
    pub fn duration(&self) -> Duration {
        Duration::from_millis(u64::from(self.0.millis.load(Ordering::Relaxed)))
    }

    pub fn set_duration(&self, duration: Duration) {
        let millis = u32::try_from(duration.as_millis()).unwrap_or(u32::MAX);
        self.0.millis.store(millis, Ordering::Relaxed);
    }
}

/// Podešavanje crossfade-a iz konfiguracije.
#[derive(Clone, Debug)]
pub struct FadePolicy {
    pub crossfade: FadeControl,
    pub curve: Arc<dyn CrossfadeCurve>,
}

impl Default for FadePolicy {
    fn default() -> Self {
        Self {
            crossfade: FadeControl::default(),
            curve: Arc::new(EqualPower),
        }
    }
}

impl FadePolicy {
    /// Fixed duration; `Duration::ZERO` turns crossfade off.
    pub fn new(crossfade: Duration, curve: Arc<dyn CrossfadeCurve>) -> Self {
        Self::controlled(FadeControl::new(true, crossfade), curve)
    }

    /// Duration that can change while playing.
    pub fn controlled(crossfade: FadeControl, curve: Arc<dyn CrossfadeCurve>) -> Self {
        Self { crossfade, curve }
    }

    /// Pravilo: isti album ili isključen crossfade → gapless; inače podešena kriva.
    /// The overlap takes at most half of the shorter track.
    pub fn decide(&self, ctx: FadeContext) -> FadePlan {
        let duration = match ctx.shorter {
            Some(shorter) => self.crossfade.duration().min(shorter / 2),
            None => self.crossfade.duration(),
        };
        let off = !self.crossfade.enabled() || duration.is_zero();
        if ctx.same_album || off || self.curve.is_gapless() {
            FadePlan::gapless()
        } else {
            FadePlan {
                curve: self.curve.clone(),
                duration,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_changes_later_decisions() {
        let control = FadeControl::new(false, Duration::from_secs(5));
        let policy = FadePolicy::controlled(control.clone(), Arc::new(EqualPower));
        assert!(policy.decide(FadeContext::default()).curve.is_gapless());
        control.set_enabled(true);
        let plan = policy.decide(FadeContext::default());
        assert!(!plan.curve.is_gapless());
        assert_eq!(plan.duration, Duration::from_secs(5));
        control.set_duration(Duration::from_secs(8));
        assert_eq!(
            policy.decide(FadeContext::default()).duration,
            Duration::from_secs(8)
        );
    }

    #[test]
    fn overlap_is_at_most_half_of_the_shorter_track() {
        let policy = FadePolicy::new(Duration::from_secs(12), Arc::new(EqualPower));
        let plan = policy.decide(FadeContext {
            same_album: false,
            shorter: Some(Duration::from_secs(10)),
        });
        assert_eq!(plan.duration, Duration::from_secs(5));
    }
}
