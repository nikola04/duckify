//! Izlaz zvuka: ring bafer, cpal stream, resampling, praćenje uređaja i oporavak.
//!
//! Model niti:
//! ```text
//! [dekoder nit] → AudioOutput::write → resampler → rtrb ring bafer (~300 ms) → [cpal callback, real-time]
//!                                                        ▲
//! [watcher nit] ── "uređaj promenjen" ── [kontrolna nit] recovery: novi stream, isti bafer
//! ```
//! Callback samo kopira iz bafera (bez alokacija, I/O-a i blokiranja); kad je bafer
//! prazan pušta tišinu i javlja `SinkEvent::Underrun`. Pri promeni uređaja stream
//! se ponovo otvara na podrazumevanom uređaju, a bafer se čuva (cilj < 100 ms).
//!
//! NE radi: dekodiranje, mešanje, jačinu zvuka, logiku reda.

mod device;
#[cfg(target_os = "windows")]
mod endpoint;
pub mod output;
mod recovery;
pub mod resample;
mod ring;
mod stream;
pub mod watcher;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

#[cfg(target_os = "windows")]
pub use endpoint::endpoint_id;
pub use output::{default_device, list_devices, AudioOutput, DeviceSwitch, OutputConfig};
pub use resample::{Passthrough, Resampler, RubatoResampler};
