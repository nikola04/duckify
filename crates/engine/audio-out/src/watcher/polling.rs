//! Watcher koji periodično proverava ime podrazumevanog uređaja i listu uređaja.

use cpal::traits::{DeviceTrait, HostTrait};
use duckify_domain::ports::{DeviceEvent, DeviceWatcher};
use duckify_domain::OutputError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// Snimak stanja uređaja: (podrazumevani, svi).
pub type DeviceSnapshot = (Option<String>, Vec<String>);

type Probe = Arc<dyn Fn() -> DeviceSnapshot + Send + Sync>;

/// Proziva `probe` na svakih `interval` i javlja razlike.
pub struct PollingWatcher {
    probe: Probe,
    interval: Duration,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PollingWatcher {
    pub fn new(
        interval: Duration,
        probe: impl Fn() -> DeviceSnapshot + Send + Sync + 'static,
    ) -> Self {
        Self {
            probe: Arc::new(probe),
            interval,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    /// Proziva cpal podrazumevani host na svakih 250 ms.
    pub fn cpal_default() -> Self {
        Self::new(Duration::from_millis(250), || {
            let host = cpal::default_host();
            let default = host.default_output_device().and_then(|d| d.name().ok());
            // Dovoljna su imena: `output_devices()` bi svaki put pitao svaki uređaj
            // za podržane formate.
            let all = host
                .devices()
                .map(|ds| ds.filter_map(|d| d.name().ok()).collect())
                .unwrap_or_default();
            (default, all)
        })
    }
}

impl DeviceWatcher for PollingWatcher {
    fn start(
        &mut self,
        on_event: Box<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), OutputError> {
        if self.thread.is_some() {
            return Ok(());
        }
        self.stop.store(false, Ordering::SeqCst);
        let stop = self.stop.clone();
        let probe = self.probe.clone();
        let interval = self.interval;
        let thread = std::thread::Builder::new()
            .name("duckify-device-watcher".into())
            .spawn(move || {
                let (mut default, mut all) = probe();
                while !stop.load(Ordering::SeqCst) {
                    std::thread::park_timeout(interval);
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let (new_default, new_all) = probe();
                    if new_all != all {
                        all = new_all;
                        on_event(DeviceEvent::DevicesChanged);
                    }
                    if new_default != default {
                        default = new_default;
                        on_event(DeviceEvent::DefaultOutputChanged);
                    }
                }
            })
            .map_err(|e| OutputError::Backend(format!("watcher nit: {e}")))?;
        self.thread = Some(thread);
        Ok(())
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

impl Drop for PollingWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn javlja_promenu_podrazumevanog_i_liste() {
        let state: Arc<Mutex<DeviceSnapshot>> =
            Arc::new(Mutex::new((Some("A".into()), vec!["A".into()])));
        let s = state.clone();
        let mut w =
            PollingWatcher::new(Duration::from_millis(5), move || s.lock().unwrap().clone());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        w.start(Box::new(move |e| seen2.lock().unwrap().push(e)))
            .unwrap();
        std::thread::sleep(Duration::from_millis(30));
        assert!(seen.lock().unwrap().is_empty());

        *state.lock().unwrap() = (Some("B".into()), vec!["A".into(), "B".into()]);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while seen.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        w.stop();
        w.stop(); // idempotentno
        let seen = seen.lock().unwrap();
        assert_eq!(
            *seen,
            vec![
                DeviceEvent::DevicesChanged,
                DeviceEvent::DefaultOutputChanged
            ]
        );
    }
}
