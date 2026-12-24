//! Output choice for a player that opens the output by itself (Soloist on Windows).
//!
//! No audio passes through Duckify there, so there is no stream to switch: the choice
//! is only remembered, and the player asks for it.

use crate::null_sink::NullSink;
use duckify_domain::ports::{AudioSink, OutputSelector, SinkEvent};
use duckify_domain::{AudioFormat, OutputError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Identifier of the output with this name, `None` if there is no such output now.
type Find = fn(&str) -> Result<Option<String>, OutputError>;

#[derive(Default)]
struct State {
    selected: Option<String>,
    /// The selected output and its identifier, while it is there.
    found: Option<(String, String)>,
}

pub struct DirectOutput {
    state: Mutex<State>,
    find: Find,
}

impl DirectOutput {
    pub fn new(selected: Option<String>, find: Find) -> Self {
        Self {
            state: Mutex::new(State {
                selected,
                found: None,
            }),
            find,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Looks the selected output up; `None` = play on the system default.
    pub fn identifier(&self) -> Option<String> {
        let selected = self.state().selected.clone();
        // Not under the lock: the window asks for the choice meanwhile.
        let found = match &selected {
            Some(name) => (self.find)(name),
            None => Ok(None),
        };
        let mut state = self.state();
        if state.selected == selected {
            match found {
                Ok(id) => state.found = selected.zip(id),
                // The system did not answer: that does not mean the output is gone.
                Err(error) => tracing::debug!(%error, "output not looked up"),
            }
        }
        state.found.as_ref().map(|(_, id)| id.clone())
    }

    /// The selected output, while it is there; otherwise the default one plays.
    fn playing_on(&self) -> Option<String> {
        self.state().found.as_ref().map(|(name, _)| name.clone())
    }
}

impl OutputSelector for DirectOutput {
    fn devices(&self) -> Vec<String> {
        duckify_audio_out::list_devices().unwrap_or_default()
    }

    fn current(&self) -> Option<String> {
        self.playing_on().or_else(|| self.system_default())
    }

    fn system_default(&self) -> Option<String> {
        duckify_audio_out::default_device()
    }

    fn selected(&self) -> Option<String> {
        self.state().selected.clone()
    }

    fn select(&self, device: Option<String>) {
        let mut state = self.state();
        if state.found.as_ref().map(|(name, _)| name) != device.as_ref() {
            state.found = None;
        }
        state.selected = device;
    }
}

/// Takes no audio; only tells the app which output the player uses.
pub struct DirectSink {
    silent: NullSink,
    output: Arc<DirectOutput>,
    reported: Option<String>,
}

impl DirectSink {
    pub fn new(format: AudioFormat, output: Arc<DirectOutput>) -> Self {
        Self {
            silent: NullSink::new(format, Duration::from_millis(200)),
            output,
            reported: None,
        }
    }
}

impl AudioSink for DirectSink {
    fn input_format(&self) -> AudioFormat {
        self.silent.input_format()
    }

    fn write(&mut self, samples: &[f32]) -> usize {
        self.silent.write(samples)
    }

    fn free_space(&self) -> usize {
        self.silent.free_space()
    }

    fn buffered(&self) -> usize {
        self.silent.buffered()
    }

    fn clear(&mut self) {
        self.silent.clear();
    }

    fn set_volume(&mut self, volume: f32) {
        self.silent.set_volume(volume);
    }

    fn set_volume_immediately(&mut self, volume: f32) {
        self.silent.set_volume_immediately(volume);
    }

    fn set_paused(&mut self, paused: bool) {
        self.silent.set_paused(paused);
    }

    fn drain_events(&mut self) -> Vec<SinkEvent> {
        let name = self.output.playing_on();
        if name == self.reported {
            return Vec::new();
        }
        self.reported.clone_from(&name);
        vec![SinkEvent::DeviceChanged { name }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU8, Ordering};

    #[test]
    fn a_missing_output_falls_back_to_the_default_and_comes_back() {
        static THERE: AtomicU8 = AtomicU8::new(1);
        let output = Arc::new(DirectOutput::new(
            Some("Headphones".into()),
            |name| match THERE.load(Ordering::Relaxed) {
                0 => Ok(None),
                1 => Ok(Some(format!("id of {name}"))),
                _ => Err(OutputError::NoDevice),
            },
        ));
        let mut sink = DirectSink::new(AudioFormat::CD, output.clone());
        let on = |name: Option<&str>| {
            vec![SinkEvent::DeviceChanged {
                name: name.map(Into::into),
            }]
        };
        let id = Some("id of Headphones".to_owned());

        assert_eq!(output.identifier(), id);
        assert_eq!(sink.drain_events(), on(Some("Headphones")));
        assert_eq!(sink.drain_events(), []);

        THERE.store(2, Ordering::Relaxed);
        assert_eq!(output.identifier(), id, "no answer changes nothing");
        THERE.store(0, Ordering::Relaxed);
        assert_eq!(output.identifier(), None);
        assert_eq!(sink.drain_events(), on(None));
        assert_eq!(output.selected().as_deref(), Some("Headphones"));
        THERE.store(1, Ordering::Relaxed);
        assert_eq!(output.identifier(), id);

        output.select(None);
        assert_eq!(output.identifier(), None);
    }

    #[test]
    fn no_answer_for_a_new_choice_does_not_keep_the_old_output() {
        let output = DirectOutput::new(Some("A".into()), |name| match name {
            "A" => Ok(Some("a".into())),
            _ => Err(OutputError::NoDevice),
        });
        assert_eq!(output.identifier().as_deref(), Some("a"));
        output.select(Some("B".into()));
        assert_eq!(output.identifier(), None);
    }
}
