//! Mikser: dve trake (A i B), crossfade, gapless i jačina.
//!
//! Odgovornost: čita dva `PcmStream`-a i meša ih u jedan izlaz. Traka A je
//! trenutna pesma, traka B je unapred otvorena sledeća. Kada A uđe u poslednjih
//! `plan.duration`, `CrossfadeCurve` meša A→B; za `NoFade` B počinje tačno na
//! uzorku na kom se A završila (gapless).
//!
//! NE radi: odluku o tome koja kriva se koristi (to je `FadePolicy`), otvaranje
//! pesama (to radi pozivalac), izlaz ka uređaju, async, mrežu.
//!
//! `render` ne alocira; poziva se iz dekoder niti, ne iz real-time callback-a.

pub mod curve;
pub mod eq;
pub mod gain;
pub mod mixer;
pub mod policy;
pub mod smart;

pub use curve::{CrossfadeCurve, EqualPower, Linear, NoFade};
pub use eq::{EqControl, Equalizer, EQ_BANDS, EQ_MAX_DB};
pub use gain::Gain;
pub use mixer::{Mixer, MixerConfig, MixerError, MixerEvent, RenderInfo};
pub use policy::{FadeContext, FadeControl, FadePlan, FadePolicy};
