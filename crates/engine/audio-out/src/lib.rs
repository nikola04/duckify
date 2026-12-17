//! Izlaz zvuka: ring bafer, cpal stream, resampling, praćenje uređaja i oporavak.
//!
//! Model niti:
//! ```text
//! [dekoder nit] → AudioOutput::write → rtrb ring bafer (~300 ms) → [cpal callback, real-time]
//!                                            ▲
//! [watcher nit] ── "uređaj promenjen" ── recovery: novi stream, isti bafer
//! ```
//! Callback samo kopira iz bafera (bez alokacija, lockova i I/O-a); kad je bafer
//! prazan pušta tišinu i javlja `SinkEvent::Underrun`. Pri promeni uređaja stream
//! se ponovo otvara na podrazumevanom uređaju, a bafer se čuva (cilj < 100 ms).
//!
//! NE radi: dekodiranje, mešanje, logiku reda.

pub mod output;
pub mod resample;

pub use output::{list_devices, AudioOutput, OutputConfig};
pub use resample::{Passthrough, Resampler};
