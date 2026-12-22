//! Kontrolna nit: drži stream i ponovo ga otvara kad se uređaj promeni ili nestane.
//!
//! Stream se zatvara pa odmah otvara novi nad ISTIM ring baferom, pa muzika
//! nastavlja tačno gde je stala. Ako novi uređaj radi na drugom sample rate-u,
//! sadržaj bafera se jednom konvertuje, a resampler pisca se zameni.
//! Ako otvaranje ne uspe, pokušava se ponovo uz eksponencijalni backoff.

use crate::device::{Backend, ErrorSink, OpenStream};
use crate::output::Shared;
use crate::resample::{make_resampler, LinearResampler, Resampler};
use duckify_domain::ports::{DeviceEvent, DeviceWatcher, SinkEvent};
use duckify_domain::{AudioFormat, OutputError};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// Poruke kontrolnoj niti.
pub(crate) enum Msg {
    Device(DeviceEvent),
    /// User picked a device (`None` = system default).
    Select(Option<String>),
    StreamError {
        generation: u64,
        error: OutputError,
    },
    Shutdown,
}

const BACKOFF_START: Duration = Duration::from_millis(50);
const BACKOFF_MAX: Duration = Duration::from_secs(2);

/// Pokreće kontrolnu nit i čeka prvo otvaranje streama.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn(
    shared: Arc<Shared>,
    backend: Box<dyn Backend>,
    watcher: Option<Box<dyn DeviceWatcher>>,
    preferred: Option<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    events: Sender<SinkEvent>,
) -> Result<JoinHandle<()>, OutputError> {
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    let handle = std::thread::Builder::new()
        .name("duckify-audio-control".into())
        .spawn(move || {
            let mut control = Control {
                backend,
                shared,
                preferred,
                tx,
                events,
                watcher,
                stream: None,
                generation: 0,
                current: None,
                broken: false,
                failures: 0,
            };
            let first = control.reopen(false);
            let ok = first.is_ok();
            if ok {
                control.start_watcher();
            }
            let _ = ready_tx.send(first);
            if ok {
                control.run(&rx);
            }
            control.shutdown();
        })
        .map_err(|e| OutputError::Backend(format!("kontrolna nit: {e}")))?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(handle),
        Ok(Err(e)) => {
            let _ = handle.join();
            Err(e)
        }
        Err(_) => Err(OutputError::Backend("kontrolna nit je pala".into())),
    }
}

struct Control {
    backend: Box<dyn Backend>,
    shared: Arc<Shared>,
    /// Uređaj iz podešavanja; `None` = prati podrazumevani.
    preferred: Option<String>,
    tx: Sender<Msg>,
    events: Sender<SinkEvent>,
    watcher: Option<Box<dyn DeviceWatcher>>,
    stream: Option<Box<dyn OpenStream>>,
    /// Raste sa svakim otvaranjem; greške starih streamova se ignorišu.
    generation: u64,
    current: Option<String>,
    broken: bool,
    failures: u32,
}

impl Control {
    fn start_watcher(&mut self) {
        let Some(w) = self.watcher.as_mut() else {
            return;
        };
        let tx = self.tx.clone();
        let result = w.start(Box::new(move |ev| {
            let _ = tx.send(Msg::Device(ev));
        }));
        if let Err(e) = result {
            tracing::warn!("device watcher not started: {e}");
        }
    }

    fn run(&mut self, rx: &Receiver<Msg>) {
        loop {
            let msg = if self.broken {
                match rx.recv_timeout(self.backoff()) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.recv() {
                    Ok(m) => Some(m),
                    Err(_) => return,
                }
            };
            match msg {
                None => {
                    let _ = self.reopen(true);
                }
                Some(Msg::Shutdown) => return,
                Some(Msg::StreamError { generation, error }) => {
                    if generation != self.generation {
                        continue;
                    }
                    if error == OutputError::DeviceLost {
                        tracing::warn!("device {:?} disappeared; reopening", self.current);
                        let _ = self.reopen(true);
                    } else {
                        tracing::warn!("stream error: {error}");
                    }
                }
                Some(Msg::Device(ev)) => self.on_device(ev),
                Some(Msg::Select(device)) => {
                    tracing::info!(
                        target: "audio_devices",
                        requested = ?device,
                        current = ?self.current,
                        preferred = ?self.preferred,
                        "switching output"
                    );
                    // The configured choice can differ from the actual stream
                    // after a failed open fell back to the system default.
                    let wanted = match &device {
                        Some(name) => Some(name.clone()),
                        None => self.backend.default_device(),
                    };
                    let already = !self.broken && wanted.is_some() && wanted == self.current;
                    self.preferred = device;
                    if !already {
                        let _ = self.reopen(true);
                    }
                }
            }
        }
    }

    fn on_device(&mut self, ev: DeviceEvent) {
        let reopen = match ev {
            DeviceEvent::DeviceLost => true,
            DeviceEvent::DefaultOutputChanged => {
                self.broken
                    || (self.following_default() && self.backend.default_device() != self.current)
            }
            DeviceEvent::DevicesChanged => {
                self.broken
                    || match &self.preferred {
                        Some(p) => self.backend.devices().is_ok_and(|devices| {
                            let available = devices.contains(p);
                            if self.current.as_ref() == Some(p) {
                                // Izabrani uređaj je nestao: zatvori njegov
                                // stream i pređi na trenutni default dok se ne
                                // vrati.
                                !available
                            } else {
                                // Izabrani uređaj se vratio (npr. ponovo
                                // uključen DAC).
                                available
                            }
                        }),
                        _ => false,
                    }
            }
        };
        if reopen {
            let _ = self.reopen(true);
        }
    }

    /// Da li trenutno svira na podrazumevanom uređaju (pa treba da prati promene).
    fn following_default(&self) -> bool {
        match &self.preferred {
            None => true,
            Some(p) => self.current.as_ref() != Some(p),
        }
    }

    fn backoff(&self) -> Duration {
        let exp = self.failures.saturating_sub(1).min(16);
        BACKOFF_START.saturating_mul(1 << exp).min(BACKOFF_MAX)
    }

    /// Zatvara stari stream i otvara novi nad istim baferom.
    fn reopen(&mut self, announce: bool) -> Result<(), OutputError> {
        // Stari stream se zatvara PRE otvaranja novog (neki drajveri ne dozvoljavaju oba).
        self.stream = None;
        self.generation += 1;
        let generation = self.generation;
        let tx = self.tx.clone();
        let on_error: ErrorSink = Arc::new(move |error| {
            let _ = tx.send(Msg::StreamError { generation, error });
        });
        let render = self.shared.render.clone();

        let opened = match self.preferred.as_deref() {
            Some(name) => self
                .backend
                .open(Some(name), render.clone(), on_error.clone())
                .or_else(|e| {
                    tracing::warn!(
                        target: "audio_devices",
                        device = ?name,
                        error = %e,
                        "selected device unavailable; using current system default"
                    );
                    self.backend.open(None, render, on_error)
                }),
            None => self.backend.open(None, render, on_error),
        };
        let result = opened.and_then(|mut stream| {
            retune(&self.shared, stream.format());
            stream.play()?;
            Ok(stream)
        });

        match result {
            Ok(stream) => {
                let name = stream.name();
                *self
                    .shared
                    .device_name
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = name.clone();
                self.current = name.clone();
                self.stream = Some(stream);
                self.broken = false;
                self.failures = 0;
                if announce {
                    tracing::info!(target: "audio_devices", device = ?name, "output reopened");
                    let _ = self.events.send(SinkEvent::DeviceChanged { name });
                }
                Ok(())
            }
            Err(e) => {
                self.broken = true;
                self.failures = self.failures.saturating_add(1);
                if self.failures == 1 && announce {
                    let _ = self.events.send(SinkEvent::Error(e.clone()));
                }
                tracing::warn!("opening output failed ({e}); attempt {}", self.failures);
                Err(e)
            }
        }
    }

    fn shutdown(&mut self) {
        if let Some(w) = self.watcher.as_mut() {
            w.stop();
        }
        self.stream = None;
    }
}

/// Prilagođava pisca i sadržaj bafera formatu novog uređaja.
fn retune(shared: &Shared, device: AudioFormat) {
    let new_rate = device.sample_rate.get();
    let ch = shared.channels();
    let mut w = shared.writer();
    let capacity = w.producer.buffer().capacity();
    if w.tuned && w.device_rate == new_rate {
        return;
    }
    let old_rate = w.device_rate;
    if old_rate != new_rate {
        // Ono što čeka (bafer + međubafer) je na starom rate-u: konvertuj jednom.
        let mut old = Vec::new();
        shared.render.lock().take_all(&mut old);
        w.take_staged(&mut old);
        if !old.is_empty() {
            let mut conv = LinearResampler::new(old_rate, new_rate, shared.input.channels.get());
            let mut converted = Vec::with_capacity(old.len() * 2);
            conv.process(&old, &mut converted);
            w.staging = converted;
            w.staged_from = 0;
        }
    }
    w.resampler = make_resampler(
        shared.input.sample_rate.get(),
        new_rate,
        shared.input.channels.get(),
    );
    w.device_rate = new_rate;
    w.tuned = true;
    w.target = shared.target_for(new_rate, capacity);
    w.flush_staging(ch);
    // Ako konvertovani sadržaj ne stane (manji cilj), višak se odbacuje.
    w.staging.clear();
    w.staged_from = 0;
}
