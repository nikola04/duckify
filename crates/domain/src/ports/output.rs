//! Izlaz zvuka ka uređaju i praćenje promena uređaja.

use crate::{AudioFormat, OutputError};

/// Odredište za PCM uzorke (iza njega je ring bafer i real-time callback).
///
/// Format ulaza je format koji je pozivalac dao pri otvaranju; konverziju u
/// format uređaja (resampling) radi implementacija.
pub trait AudioSink: Send {
    /// Format koji sink očekuje na ulazu.
    fn input_format(&self) -> AudioFormat;

    /// Neblokirajući upis; vraća koliko je uzoraka primljeno (može biti manje
    /// od `samples.len()` ako je bafer pun).
    fn write(&mut self, samples: &[f32]) -> usize;

    /// Koliko uzoraka trenutno može da se upiše bez gubitka.
    fn free_space(&self) -> usize;

    /// Koliko je uzoraka u baferu, još nepušteno (za tačnu poziciju).
    fn buffered(&self) -> usize;

    /// Odbacuje sve nepušteno (seek, stop, promena pesme bez fade-a).
    fn clear(&mut self);

    /// Sets output volume with a smooth transition, including samples already in
    /// the output buffer.
    fn set_volume(&mut self, volume: f32);

    /// Sets output volume immediately, for changes made while playback is idle
    /// or paused.
    fn set_volume_immediately(&mut self, volume: f32);

    /// Pauzira/nastavlja uređaj (callback pušta tišinu, bafer ostaje).
    fn set_paused(&mut self, paused: bool);

    /// Preuzima događaje nastale od poslednjeg poziva (underrun, promena uređaja...).
    fn drain_events(&mut self) -> Vec<SinkEvent>;
}

/// Choosing the local output device while playing (headphones, speakers...).
/// The sink keeps its buffer, so switching does not interrupt the track.
pub trait OutputSelector: Send + Sync {
    /// Names of the available output devices.
    fn devices(&self) -> Vec<String>;
    /// Device the stream is playing on right now.
    fn current(&self) -> Option<String>;
    /// The system default output right now, whatever the stream is playing on.
    fn system_default(&self) -> Option<String>;
    /// The user's choice; `None` follows the system default output.
    fn selected(&self) -> Option<String>;
    /// `None` follows the system default output.
    fn select(&self, device: Option<String>);
}

/// Događaji izlaza koje plejer može da prijavi korisniku.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SinkEvent {
    /// Bafer je bio prazan; puštena je tišina.
    Underrun,
    /// Stream je ponovo otvoren na novom uređaju.
    DeviceChanged { name: Option<String> },
    /// Uređaj ne može da se otvori; sink pokušava ponovo.
    Error(OutputError),
}

/// Događaji o uređajima sa operativnog sistema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceEvent {
    /// Promenjen podrazumevani izlazni uređaj (npr. utaknute slušalice).
    DefaultOutputChanged,
    /// Trenutni uređaj je nestao.
    DeviceLost,
    /// Lista uređaja se promenila.
    DevicesChanged,
}

/// Platformski "slušalac" promena uređaja (CoreAudio, IMMNotificationClient, PipeWire).
pub trait DeviceWatcher: Send {
    /// Počinje praćenje; `on_event` se zove iz niti watcher-a.
    fn start(
        &mut self,
        on_event: Box<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), OutputError>;

    /// Prekida praćenje. Idempotentno.
    fn stop(&mut self);
}

/// Da Shell može da bira izlaz u vreme izvršavanja (`Box<dyn AudioSink>`).
impl<T: AudioSink + ?Sized> AudioSink for Box<T> {
    fn input_format(&self) -> AudioFormat {
        (**self).input_format()
    }

    fn write(&mut self, samples: &[f32]) -> usize {
        (**self).write(samples)
    }

    fn free_space(&self) -> usize {
        (**self).free_space()
    }

    fn buffered(&self) -> usize {
        (**self).buffered()
    }

    fn clear(&mut self) {
        (**self).clear()
    }

    fn set_volume(&mut self, volume: f32) {
        (**self).set_volume(volume)
    }

    fn set_volume_immediately(&mut self, volume: f32) {
        (**self).set_volume_immediately(volume)
    }

    fn set_paused(&mut self, paused: bool) {
        (**self).set_paused(paused)
    }

    fn drain_events(&mut self) -> Vec<SinkEvent> {
        (**self).drain_events()
    }
}

impl<T: OutputSelector + ?Sized> OutputSelector for std::sync::Arc<T> {
    fn devices(&self) -> Vec<String> {
        (**self).devices()
    }

    fn current(&self) -> Option<String> {
        (**self).current()
    }

    fn system_default(&self) -> Option<String> {
        (**self).system_default()
    }

    fn selected(&self) -> Option<String> {
        (**self).selected()
    }

    fn select(&self, device: Option<String>) {
        (**self).select(device);
    }
}
