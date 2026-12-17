//! Lažni adapteri i contract testovi (feature `fakes`).
//!
//! Ceo plejer se testira bez interneta i bez zvučne kartice.

use crate::ports::{AudioSink, PcmStream, SinkEvent, TrackSource};
use crate::{AudioFormat, SourceError, TrackId};
use std::collections::HashMap;
use std::time::Duration;

/// Izvor koji za svaku pesmu generiše sinusni ton.
///
/// Frekvencija i trajanje mogu da se podese po pesmi; podrazumevano 440 Hz, 3 s.
/// ID koji počinje sa `missing` vraća `SourceError::NotFound`.
#[derive(Clone, Debug)]
pub struct FakeTrackSource {
    pub format: AudioFormat,
    pub default_duration: Duration,
    pub tracks: HashMap<TrackId, (f32, Duration)>,
}

impl Default for FakeTrackSource {
    fn default() -> Self {
        Self {
            format: AudioFormat::CD,
            default_duration: Duration::from_secs(3),
            tracks: HashMap::new(),
        }
    }
}

impl FakeTrackSource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_track(mut self, id: impl Into<TrackId>, freq: f32, duration: Duration) -> Self {
        self.tracks.insert(id.into(), (freq, duration));
        self
    }
}

impl TrackSource for FakeTrackSource {
    fn open(&self, id: &TrackId) -> Result<Box<dyn PcmStream>, SourceError> {
        if id.as_str().starts_with("missing") {
            return Err(SourceError::NotFound);
        }
        let (freq, dur) = self
            .tracks
            .get(id)
            .copied()
            .unwrap_or((440.0, self.default_duration));
        Ok(Box::new(SineStream::new(self.format, freq, dur)))
    }
}

/// Sinusni PCM tok zadate dužine (amplituda 0,5).
#[derive(Clone, Debug)]
pub struct SineStream {
    format: AudioFormat,
    freq: f32,
    total_frames: u64,
    frame: u64,
}

impl SineStream {
    pub fn new(format: AudioFormat, freq: f32, duration: Duration) -> Self {
        let total_frames = (duration.as_secs_f64() * f64::from(format.sample_rate.get())) as u64;
        Self {
            format,
            freq,
            total_frames,
            frame: 0,
        }
    }
}

impl PcmStream for SineStream {
    fn read(&mut self, out: &mut [f32]) -> usize {
        let ch = usize::from(self.format.channels.get());
        let rate = self.format.sample_rate.get() as f32;
        let frames = (out.len() / ch).min((self.total_frames - self.frame) as usize);
        for f in 0..frames {
            let t = (self.frame + f as u64) as f32 / rate;
            let v = 0.5 * (std::f32::consts::TAU * self.freq * t).sin();
            out[f * ch..(f + 1) * ch].fill(v);
        }
        self.frame += frames as u64;
        frames * ch
    }

    fn seek(&mut self, pos: Duration) -> Result<(), SourceError> {
        let f = (pos.as_secs_f64() * f64::from(self.format.sample_rate.get())) as u64;
        self.frame = f.min(self.total_frames);
        Ok(())
    }

    fn format(&self) -> AudioFormat {
        self.format
    }

    fn duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(
            self.total_frames as f64 / f64::from(self.format.sample_rate.get()),
        ))
    }
}

/// Sink koji sve upisuje u `Vec<f32>`; `capacity` simulira veličinu bafera.
#[derive(Debug, Default)]
pub struct FakeSink {
    pub format: AudioFormat,
    pub written: Vec<f32>,
    /// Maksimalan broj uzoraka u "baferu"; `None` = neograničeno.
    pub capacity: Option<usize>,
    /// Uzorci u baferu koji još nisu "pušteni" (smanjuje ih `consume`).
    pub pending: usize,
    pub paused: bool,
    pub events: Vec<SinkEvent>,
}

impl FakeSink {
    pub fn new(format: AudioFormat) -> Self {
        Self {
            format,
            ..Default::default()
        }
    }

    /// Simulira da je uređaj pustio `n` uzoraka.
    pub fn consume(&mut self, n: usize) {
        self.pending = self.pending.saturating_sub(n);
    }
}

impl AudioSink for FakeSink {
    fn input_format(&self) -> AudioFormat {
        self.format
    }

    fn write(&mut self, samples: &[f32]) -> usize {
        let n = samples.len().min(self.free_space());
        self.written.extend_from_slice(&samples[..n]);
        self.pending += n;
        n
    }

    fn free_space(&self) -> usize {
        self.capacity
            .map_or(usize::MAX, |c| c.saturating_sub(self.pending))
    }

    fn buffered(&self) -> usize {
        self.pending
    }

    fn clear(&mut self) {
        self.pending = 0;
    }

    fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    fn drain_events(&mut self) -> Vec<SinkEvent> {
        std::mem::take(&mut self.events)
    }
}

/// Contract test za `TrackSource` (Liskov): mora da prođe za svaku implementaciju.
/// `id` mora da bude pesma duža od 10 s.
pub fn track_source_contract<T: TrackSource>(src: &T, id: &TrackId) {
    let mut s = src.open(id).expect("open");
    let fmt = s.format();
    assert!(fmt.sample_rate.get() > 0, "sample rate > 0");
    assert!(fmt.channels.get() > 0, "channels > 0");
    let mut buf = vec![0.0f32; 4096];
    let n = s.read(&mut buf);
    assert!(n > 0, "prvo čitanje vraća podatke");
    assert_eq!(n % usize::from(fmt.channels.get()), 0, "ceo broj frejmova");
    assert!(
        buf[..n].iter().all(|v| v.is_finite() && v.abs() <= 1.0),
        "uzorci u [-1, 1]"
    );
    s.seek(Duration::from_secs(10)).expect("seek");
    assert!(s.read(&mut buf) > 0, "čitanje posle seek-a");
    if let Some(d) = s.duration() {
        s.seek(d + Duration::from_secs(1)).expect("seek iza kraja");
        assert_eq!(s.read(&mut buf), 0, "posle kraja vraća 0");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_source_passes_contract() {
        let src = FakeTrackSource::new().with_track("long", 440.0, Duration::from_secs(30));
        track_source_contract(&src, &TrackId::new("long"));
    }

    #[test]
    fn sine_reads_exact_length() {
        let src = FakeTrackSource::new().with_track("t", 440.0, Duration::from_millis(100));
        let mut s = src.open(&TrackId::new("t")).unwrap();
        let mut buf = vec![0.0; 1024];
        let mut total = 0;
        loop {
            let n = s.read(&mut buf);
            if n == 0 {
                break;
            }
            total += n;
        }
        assert_eq!(
            total,
            AudioFormat::CD.samples_for(Duration::from_millis(100))
        );
    }

    #[test]
    fn missing_track() {
        assert!(matches!(
            FakeTrackSource::new().open(&"missing-1".into()),
            Err(SourceError::NotFound)
        ));
    }
}
