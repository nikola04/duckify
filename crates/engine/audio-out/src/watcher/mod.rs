//! Praćenje promena izlaznog uređaja (trait `DeviceWatcher` je u domain-u).
//!
//! - macOS: CoreAudio listener na `kAudioHardwarePropertyDefaultOutputDevice`
//!   (događaj stiže odmah, bez prozivanja).
//! - Ostale platforme: `PollingWatcher` proziva cpal podrazumevani uređaj.

#[cfg(target_os = "macos")]
mod macos;
mod polling;

#[cfg(target_os = "macos")]
pub use macos::CoreAudioWatcher;
pub use polling::PollingWatcher;

use duckify_domain::ports::DeviceWatcher;

/// Najbolji watcher za trenutnu platformu.
pub fn platform_watcher() -> Box<dyn DeviceWatcher> {
    #[cfg(target_os = "macos")]
    {
        Box::new(CoreAudioWatcher::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(PollingWatcher::cpal_default())
    }
}
