//! Lažni uređaji za testove: `FakeDevice` koji može da "nestane" usred puštanja.

use crate::device::{Backend, ErrorSink, OpenStream};
use crate::ring::RenderHandle;
use duckify_domain::ports::{DeviceEvent, DeviceWatcher};
use duckify_domain::{AudioFormat, OutputError};
use std::sync::{Arc, Mutex, MutexGuard};

struct Active {
    id: u64,
    name: String,
    format: AudioFormat,
    render: RenderHandle,
    on_error: ErrorSink,
    playing: bool,
}

#[derive(Default)]
struct State {
    devices: Vec<(String, AudioFormat)>,
    default: Option<String>,
    active: Option<Active>,
    opens: usize,
    next_id: u64,
}

/// Backend sa lažnim uređajima.
pub(crate) struct FakeBackend(Arc<Mutex<State>>);

/// Ručka testa nad lažnim uređajima.
#[derive(Clone)]
pub(crate) struct FakeDevices(Arc<Mutex<State>>);

fn lock(s: &Mutex<State>) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn fake(devices: &[(&str, AudioFormat)]) -> (FakeBackend, FakeDevices) {
    let state = State {
        devices: devices.iter().map(|(n, f)| (n.to_string(), *f)).collect(),
        default: devices.first().map(|(n, _)| n.to_string()),
        ..Default::default()
    };
    let s = Arc::new(Mutex::new(state));
    (FakeBackend(s.clone()), FakeDevices(s))
}

impl FakeDevices {
    /// Simulira callback uređaja: traži `frames` frejmova od aktivnog streama.
    pub(crate) fn pump(&self, frames: usize) -> Vec<f32> {
        let (render, ch) = {
            let s = lock(&self.0);
            match &s.active {
                Some(a) if a.playing => (a.render.clone(), usize::from(a.format.channels.get())),
                _ => return Vec::new(),
            }
        };
        let mut out = vec![f32::NAN; frames * ch];
        render.render(&mut out, ch);
        out
    }

    /// Trenutni uređaj nestaje (izvučene slušalice): stream javlja `DeviceLost`.
    pub(crate) fn disappear(&self) {
        let on_error = {
            let mut s = lock(&self.0);
            let Some(active) = s.active.take() else {
                return;
            };
            s.devices.retain(|(n, _)| *n != active.name);
            if s.default.as_deref() == Some(active.name.as_str()) {
                s.default = s.devices.first().map(|(n, _)| n.clone());
            }
            active.on_error
        };
        on_error(OutputError::DeviceLost);
    }

    pub(crate) fn add_device(&self, name: &str, format: AudioFormat) {
        let mut s = lock(&self.0);
        s.devices.push((name.to_string(), format));
        if s.default.is_none() {
            s.default = Some(name.to_string());
        }
    }

    pub(crate) fn set_default(&self, name: &str) {
        lock(&self.0).default = Some(name.to_string());
    }

    pub(crate) fn active(&self) -> Option<String> {
        lock(&self.0).active.as_ref().map(|a| a.name.clone())
    }

    pub(crate) fn opens(&self) -> usize {
        lock(&self.0).opens
    }
}

impl Backend for FakeBackend {
    fn devices(&self) -> Result<Vec<String>, OutputError> {
        Ok(lock(&self.0)
            .devices
            .iter()
            .map(|(n, _)| n.clone())
            .collect())
    }

    fn default_device(&self) -> Option<String> {
        lock(&self.0).default.clone()
    }

    fn open(
        &self,
        name: Option<&str>,
        render: RenderHandle,
        on_error: ErrorSink,
    ) -> Result<Box<dyn OpenStream>, OutputError> {
        let mut s = lock(&self.0);
        assert!(
            s.active.is_none(),
            "stari stream mora da se zatvori pre novog"
        );
        let wanted = match name {
            Some(n) => n.to_string(),
            None => s.default.clone().ok_or(OutputError::NoDevice)?,
        };
        let (dev_name, format) = s
            .devices
            .iter()
            .find(|(n, _)| *n == wanted)
            .cloned()
            .ok_or(OutputError::NoDevice)?;
        s.next_id += 1;
        s.opens += 1;
        let id = s.next_id;
        s.active = Some(Active {
            id,
            name: dev_name.clone(),
            format,
            render,
            on_error,
            playing: false,
        });
        Ok(Box::new(FakeStream {
            id,
            name: dev_name,
            format,
            state: self.0.clone(),
        }))
    }
}

struct FakeStream {
    id: u64,
    name: String,
    format: AudioFormat,
    state: Arc<Mutex<State>>,
}

impl OpenStream for FakeStream {
    fn name(&self) -> Option<String> {
        Some(self.name.clone())
    }

    fn format(&self) -> AudioFormat {
        self.format
    }

    fn play(&mut self) -> Result<(), OutputError> {
        let mut s = lock(&self.state);
        match s.active.as_mut() {
            Some(a) if a.id == self.id => {
                a.playing = true;
                Ok(())
            }
            _ => Err(OutputError::DeviceLost),
        }
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        let mut s = lock(&self.state);
        if s.active.as_ref().is_some_and(|a| a.id == self.id) {
            s.active = None;
        }
    }
}

type Callback = Box<dyn Fn(DeviceEvent) + Send + Sync>;

/// Watcher kojim test ručno okida događaje.
#[derive(Clone, Default)]
pub(crate) struct FakeWatcher(Arc<Mutex<Option<Callback>>>);

impl FakeWatcher {
    pub(crate) fn fire(&self, ev: DeviceEvent) {
        if let Some(cb) = self.0.lock().unwrap().as_ref() {
            cb(ev);
        }
    }
}

impl DeviceWatcher for FakeWatcher {
    fn start(&mut self, on_event: Callback) -> Result<(), OutputError> {
        *self.0.lock().unwrap() = Some(on_event);
        Ok(())
    }

    fn stop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}
