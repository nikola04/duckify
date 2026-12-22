//! Soloist's audio, taken over from the operating system.

#[cfg(target_os = "macos")]
mod macos;

use duckify_domain::ports::AudioCapture;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Process ID of the running Soloist; 0 while there is none.
#[derive(Clone, Default)]
pub(crate) struct Pid(Arc<AtomicU32>);

impl Pid {
    pub(crate) fn set(&self, pid: u32) {
        self.0.store(pid, Ordering::Release);
    }

    #[cfg(target_os = "macos")]
    fn get(&self) -> Option<u32> {
        Some(self.0.load(Ordering::Acquire)).filter(|p| *p != 0)
    }
}

pub(crate) fn available() -> bool {
    #[cfg(target_os = "macos")]
    return macos::available();
    #[cfg(not(target_os = "macos"))]
    false
}

/// `None` where another program's audio cannot be taken over (macOS before 14.2,
/// other systems). Soloist is then heard through its own output.
pub(crate) fn open(pid: Pid) -> Option<Box<dyn AudioCapture>> {
    #[cfg(target_os = "macos")]
    return macos::open(pid);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        None
    }
}
