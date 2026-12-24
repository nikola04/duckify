//! Javni API izlaza.

use crate::device::Backend;
use crate::recovery::{self, Msg};
use crate::resample::{Passthrough, Resampler};
use crate::ring::{self, Flags, RenderHandle, MAX_DEVICE_RATE};
use crate::stream::CpalBackend;
use crate::watcher;
use duckify_domain::ports::{AudioSink, DeviceWatcher, SinkEvent};
use duckify_domain::{AudioFormat, OutputError};
use rtrb::Producer;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputConfig {
    /// Veličina ring bafera. Veći = manje zastoja pod opterećenjem, sporija pauza.
    pub buffer: Duration,
    /// Ime uređaja; `None` = podrazumevani sistemski (prati promene).
    pub device: Option<String>,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            buffer: Duration::from_millis(300),
            device: None,
        }
    }
}

/// Strana pisca: resampler, međubafer i proizvođač ring bafera.
pub(crate) struct Writer {
    pub producer: Producer<f32>,
    pub resampler: Box<dyn Resampler>,
    /// Već konvertovani uzorci koji nisu stali u ring bafer.
    pub staging: Vec<f32>,
    pub staged_from: usize,
    /// Sample rate uređaja (i sadržaja ring bafera).
    pub device_rate: u32,
    /// Ciljna popunjenost bafera u uzorcima (iz `OutputConfig::buffer`).
    pub target: usize,
    /// Da li su resampler i `target` podešeni za trenutni uređaj.
    pub tuned: bool,
}

impl Writer {
    fn occupied(&self) -> usize {
        self.producer.buffer().capacity() - self.producer.slots()
    }

    fn staged(&self) -> usize {
        self.staging.len() - self.staged_from
    }

    /// Slobodno mesto u baferu (uzorci na rate-u uređaja), poštujući `target`.
    fn free_out(&self) -> usize {
        self.target.saturating_sub(self.occupied() + self.staged())
    }

    /// Prebacuje međubafer u ring bafer koliko staje.
    pub(crate) fn flush_staging(&mut self, channels: usize) {
        if self.staged() == 0 {
            return;
        }
        let max = self.target.saturating_sub(self.occupied());
        let pushed = ring::push_frames(
            &mut self.producer,
            &self.staging[self.staged_from..],
            max,
            channels,
        );
        self.staged_from += pushed;
        if self.staged_from >= self.staging.len() {
            self.staging.clear();
            self.staged_from = 0;
        }
    }

    pub(crate) fn take_staged(&mut self, into: &mut Vec<f32>) {
        into.extend_from_slice(&self.staging[self.staged_from..]);
        self.staging.clear();
        self.staged_from = 0;
    }
}

/// Stanje deljeno između `AudioOutput` i kontrolne niti (oporavak).
pub(crate) struct Shared {
    pub input: AudioFormat,
    pub buffer: Duration,
    pub writer: Mutex<Writer>,
    pub render: RenderHandle,
    pub flags: Arc<Flags>,
    pub device_name: Mutex<Option<String>>,
}

impl Shared {
    pub(crate) fn writer(&self) -> MutexGuard<'_, Writer> {
        self.writer.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) fn channels(&self) -> usize {
        usize::from(self.input.channels.get())
    }

    /// Ciljna veličina bafera na zadatom rate-u uređaja (ceo broj frejmova).
    pub(crate) fn target_for(&self, device_rate: u32, capacity: usize) -> usize {
        let fmt = AudioFormat {
            sample_rate: duckify_domain::SampleRate(device_rate),
            channels: self.input.channels,
        };
        let ch = self.channels();
        let target = fmt.samples_for(self.buffer).max(ch);
        let target = target.min(capacity);
        target - target % ch
    }

    /// Ulazni uzorci → uzorci na rate-u uređaja (celi frejmovi, naniže).
    fn in_from_out(&self, out_samples: usize, device_rate: u32) -> usize {
        let ch = self.channels();
        let frames = (out_samples / ch) as u64 * u64::from(self.input.sample_rate.get())
            / u64::from(device_rate.max(1));
        frames as usize * ch
    }
}

/// Izlaz ka zvučnoj kartici; implementira `AudioSink`.
///
/// Iza njega su: ring bafer, kontrolna nit koja drži cpal stream i radi oporavak,
/// i watcher promena uređaja. Pri promeni ili nestanku uređaja stream se ponovo
/// otvara, a sadržaj bafera se čuva.
pub struct AudioOutput {
    shared: Arc<Shared>,
    control: Sender<Msg>,
    events: Receiver<SinkEvent>,
    seen_underruns: u64,
    thread: Option<JoinHandle<()>>,
    /// Device from the config (`None` = system default).
    preferred: Option<String>,
}

impl AudioOutput {
    /// Otvara izlaz. `input` je format koji će pozivalac pisati (format miksera);
    /// ako uređaj radi na drugom sample rate-u, unutra se koristi resampler.
    pub fn open(input: AudioFormat, config: OutputConfig) -> Result<Self, OutputError> {
        Self::with_backend(
            input,
            config,
            Box::new(CpalBackend),
            Some(watcher::platform_watcher()),
        )
    }

    /// Otvara izlaz nad zadatim backend-om (testovi koriste lažni uređaj).
    pub(crate) fn with_backend(
        input: AudioFormat,
        config: OutputConfig,
        backend: Box<dyn Backend>,
        watcher: Option<Box<dyn DeviceWatcher>>,
    ) -> Result<Self, OutputError> {
        if input.channels.get() == 0 || input.sample_rate.get() == 0 {
            return Err(OutputError::UnsupportedFormat(format!("{input:?}")));
        }
        if config.buffer.is_zero() {
            return Err(OutputError::Backend("buffer cannot be 0 ms".into()));
        }
        let ch = usize::from(input.channels.get());
        let capacity = AudioFormat {
            sample_rate: duckify_domain::SampleRate(MAX_DEVICE_RATE.max(input.sample_rate.get())),
            channels: input.channels,
        }
        .samples_for(config.buffer)
        .max(ch);

        let flags = Arc::new(Flags::default());
        let (producer, render) = ring::new_ring(capacity, ch, flags.clone());
        let capacity = producer.buffer().capacity();
        // Privremeno: pravi rate uređaja postavlja kontrolna nit pri prvom otvaranju.
        let writer = Writer {
            producer,
            resampler: Box::new(Passthrough),
            staging: Vec::new(),
            staged_from: 0,
            device_rate: input.sample_rate.get(),
            target: 0,
            tuned: false,
        };
        let shared = Arc::new(Shared {
            input,
            buffer: config.buffer,
            writer: Mutex::new(writer),
            render,
            flags,
            device_name: Mutex::new(None),
        });
        {
            let target = shared.target_for(input.sample_rate.get(), capacity);
            shared.writer().target = target;
        }

        let (control_tx, control_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let preferred = config.device.clone();
        let thread = recovery::spawn(
            shared.clone(),
            backend,
            watcher,
            config.device,
            control_tx.clone(),
            control_rx,
            events_tx,
        )?;
        Ok(Self {
            shared,
            control: control_tx,
            events: events_rx,
            seen_underruns: 0,
            thread: Some(thread),
            preferred,
        })
    }

    /// Handle for switching the device from another thread (the sink itself
    /// belongs to the player).
    pub fn device_switch(&self) -> DeviceSwitch {
        DeviceSwitch {
            shared: self.shared.clone(),
            control: Mutex::new(self.control.clone()),
            selected: Mutex::new(self.preferred.clone()),
        }
    }

    /// Ime trenutnog uređaja.
    pub fn device_name(&self) -> Option<String> {
        self.shared
            .device_name
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

impl AudioSink for AudioOutput {
    fn input_format(&self) -> AudioFormat {
        self.shared.input
    }

    fn write(&mut self, samples: &[f32]) -> usize {
        let ch = self.shared.channels();
        let mut w = self.shared.writer();
        w.flush_staging(ch);
        if w.staged() > 0 {
            return 0;
        }
        let allowed = self.shared.in_from_out(w.free_out(), w.device_rate);
        let take = allowed.min(samples.len() - samples.len() % ch);
        if take == 0 {
            return 0;
        }
        let w = &mut *w;
        if w.staging.capacity() == 0 {
            w.staging.reserve(w.target);
        }
        w.resampler.process(&samples[..take], &mut w.staging);
        w.flush_staging(ch);
        take
    }

    fn free_space(&self) -> usize {
        // Plejer piše samo kad ovde vidi mesto, pa međubafer resamplera mora da se
        // isprazni i ovde; inače bi `staged() > 0` zauvek vraćao 0 i zvuk bi stao.
        let ch = self.shared.channels();
        let mut w = self.shared.writer();
        w.flush_staging(ch);
        if w.staged() > 0 {
            return 0;
        }
        self.shared.in_from_out(w.free_out(), w.device_rate)
    }

    fn buffered(&self) -> usize {
        let w = self.shared.writer();
        let out = w.occupied() + w.staged();
        let ch = self.shared.channels();
        let frames = (out / ch) as u64 * u64::from(self.shared.input.sample_rate.get())
            / u64::from(w.device_rate.max(1));
        frames as usize * ch + w.resampler.pending_input()
    }

    fn clear(&mut self) {
        let mut w = self.shared.writer();
        w.staging.clear();
        w.staged_from = 0;
        w.resampler.reset();
        // Redosled zaključavanja je uvek writer → renderer (kao u oporavku).
        self.shared.render.lock().discard();
    }

    fn set_volume(&mut self, volume: f32) {
        self.shared
            .flags
            .volume
            .store(sanitize_volume(volume).to_bits(), Ordering::Relaxed);
    }

    fn set_volume_immediately(&mut self, volume: f32) {
        self.shared
            .flags
            .volume
            .store(sanitize_volume(volume).to_bits(), Ordering::Relaxed);
        self.shared.flags.snap_volume.store(true, Ordering::Release);
    }

    fn set_paused(&mut self, paused: bool) {
        self.shared.flags.paused.store(paused, Ordering::Relaxed);
    }

    fn drain_events(&mut self) -> Vec<SinkEvent> {
        let mut out = Vec::new();
        let underruns = self.shared.flags.underruns.load(Ordering::Relaxed);
        if underruns != self.seen_underruns {
            self.seen_underruns = underruns;
            out.push(SinkEvent::Underrun);
        }
        out.extend(self.events.try_iter());
        out
    }
}

fn sanitize_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        let _ = self.control.send(Msg::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Switches the output device of an open [`AudioOutput`].
pub struct DeviceSwitch {
    shared: Arc<Shared>,
    control: Mutex<Sender<Msg>>,
    selected: Mutex<Option<String>>,
}

impl duckify_domain::ports::OutputSelector for DeviceSwitch {
    fn devices(&self) -> Vec<String> {
        list_devices().unwrap_or_default()
    }

    fn current(&self) -> Option<String> {
        self.shared
            .device_name
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn system_default(&self) -> Option<String> {
        CpalBackend.default_device()
    }

    fn selected(&self) -> Option<String> {
        self.selected
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn select(&self, device: Option<String>) {
        *self.selected.lock().unwrap_or_else(|p| p.into_inner()) = device.clone();
        let tx = self.control.lock().unwrap_or_else(|p| p.into_inner());
        let _ = tx.send(Msg::Select(device));
    }
}

/// Imena dostupnih izlaznih uređaja (za podešavanja).
pub fn list_devices() -> Result<Vec<String>, OutputError> {
    CpalBackend.devices()
}

/// Name of the system default output right now.
pub fn default_device() -> Option<String> {
    CpalBackend.default_device()
}
