//! Izlaz bez zvučne kartice: troši bafer u realnom vremenu (za `--no-audio`).

use duckify_domain::ports::{AudioSink, SinkEvent};
use duckify_domain::AudioFormat;
use std::time::{Duration, Instant};

pub struct NullSink {
    format: AudioFormat,
    capacity: usize,
    buffered: usize,
    paused: bool,
    last: Instant,
}

impl NullSink {
    pub fn new(format: AudioFormat, buffer: Duration) -> Self {
        Self {
            format,
            capacity: format.samples_for(buffer),
            buffered: 0,
            paused: false,
            last: Instant::now(),
        }
    }

    fn tick(&mut self) -> usize {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last);
        self.last = now;
        if !self.paused {
            self.buffered = self
                .buffered
                .saturating_sub(self.format.samples_for(elapsed));
        }
        self.buffered
    }
}

impl AudioSink for NullSink {
    fn input_format(&self) -> AudioFormat {
        self.format
    }

    fn write(&mut self, samples: &[f32]) -> usize {
        self.tick();
        let n = samples.len().min(self.capacity - self.buffered);
        self.buffered += n;
        n
    }

    fn free_space(&self) -> usize {
        // `tick` traži &mut; ovde je procena dovoljna, `write` je tačan.
        let elapsed = self.format.samples_for(self.last.elapsed());
        let buffered = if self.paused {
            self.buffered
        } else {
            self.buffered.saturating_sub(elapsed)
        };
        self.capacity - buffered
    }

    fn buffered(&self) -> usize {
        self.buffered
    }

    fn clear(&mut self) {
        self.buffered = 0;
    }

    fn set_volume(&mut self, _volume: f32) {}

    fn set_volume_immediately(&mut self, _volume: f32) {}

    fn set_paused(&mut self, paused: bool) {
        self.tick();
        self.paused = paused;
    }

    fn drain_events(&mut self) -> Vec<SinkEvent> {
        Vec::new()
    }
}
