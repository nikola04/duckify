//! Mixer sa dve trake.

use crate::curve::CrossfadeCurve;
use crate::gain::Gain;
use crate::policy::FadePlan;
use duckify_domain::ports::PcmStream;
use duckify_domain::{AudioFormat, SourceError, TrackId};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

/// Veličina radnog bafera u frejmovima (alocira se jednom, u `Mixer::new`).
const SCRATCH_FRAMES: usize = 4096;
/// Kapacitet interne fioke događaja. `render` predaje najviše 4 po pozivu,
/// ostatak ostaje za sledeći poziv.
const QUEUE_CAP: usize = 16;
/// Najviše događaja koje jedan korak petlje u `render`-u može da napravi.
const MAX_EVENTS_PER_STEP: usize = 5;
/// How long the level takes to come back after two loud tracks were turned down.
const LIMIT_RELEASE: Duration = Duration::from_millis(200);

#[derive(Clone, Debug)]
pub struct MixerConfig {
    pub format: AudioFormat,
    /// Koliko pre kraja trenutne pesme Mixer traži sledeću (`MixerEvent::PreloadWanted`).
    /// Mora biti veće od najdužeg crossfade-a.
    pub preload_ahead: Duration,
    /// Trajanje rampe jačine.
    pub volume_ramp: Duration,
    pub initial_volume: f32,
    /// Equalizer settings shared with the UI.
    pub eq: crate::EqControl,
}

impl Default for MixerConfig {
    fn default() -> Self {
        Self {
            format: AudioFormat::CD,
            preload_ahead: Duration::from_secs(15),
            volume_ramp: Duration::from_millis(50),
            initial_volume: 1.0,
            eq: crate::EqControl::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum MixerError {
    /// Tok nije u formatu miksera (resampling radi audio-out, ne mikser).
    #[error("stream format {got:?} does not match mixer {expected:?}")]
    FormatMismatch {
        expected: AudioFormat,
        got: AudioFormat,
    },
    #[error("no current track")]
    NothingPlaying,
    #[error(transparent)]
    Source(#[from] SourceError),
}

/// Događaji iz `render`-a. Pozivalac ih obrađuje posle svakog poziva.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixerEvent {
    /// Trenutna pesma ulazi u poslednjih `preload_ahead`, a traka B je prazna.
    /// Javlja se jednom po pesmi.
    PreloadWanted { track: TrackId, remaining: Duration },
    /// Pesma sa trake B je postala trenutna (prelaz počeo ili gapless nastavak).
    TrackStarted(TrackId),
    /// Pesma je potpuno završena (poslednji njen uzorak je izmešan).
    TrackFinished(TrackId),
    /// Nema više ničega za puštanje; ostatak `out` je tišina.
    Drained,
}

/// Rezultat jednog `render` poziva. Fiksne veličine, da `render` ne bi alocirao.
#[derive(Clone, Debug, Default)]
pub struct RenderInfo {
    /// Broj upisanih "pravih" uzoraka (ostatak do `out.len()` je tišina).
    pub written: usize,
    /// Prva greška izvora zvuka u ovom bloku.
    pub source_error: Option<(TrackId, SourceError)>,
    /// Najviše 4 događaja po pozivu (redom kojim su nastali).
    pub events: [Option<MixerEvent>; 4],
}

impl RenderInfo {
    pub fn events(&self) -> impl Iterator<Item = &MixerEvent> {
        self.events.iter().flatten()
    }
}

/// Jedna pesma na traci.
struct Lane {
    id: TrackId,
    stream: Box<dyn PcmStream>,
    /// Izmešani frejmovi (pozicija).
    frames: u64,
    total_frames: Option<u64>,
    ended: bool,
    /// Unapred klonirani ID-jevi za događaje, da `render` ne bi alocirao.
    started_ev: Option<TrackId>,
    preload_ev: Option<TrackId>,
}

impl Lane {
    fn new(id: TrackId, stream: Box<dyn PcmStream>, format: AudioFormat) -> Self {
        let ch = u64::from(format.channels.get().max(1));
        let total_frames = stream.duration().map(|d| format.samples_for(d) as u64 / ch);
        Self {
            started_ev: Some(id.clone()),
            preload_ev: Some(id.clone()),
            id,
            stream,
            frames: 0,
            total_frames,
            ended: false,
        }
    }

    fn remaining_frames(&self) -> Option<u64> {
        self.total_frames.map(|t| t.saturating_sub(self.frames))
    }

    /// Čita dok ne popuni `buf` ili tok ne završi. Vraća broj frejmova.
    fn read_into(&mut self, buf: &mut [f32], ch: usize) -> Result<usize, SourceError> {
        let mut filled = 0;
        while !self.ended && filled < buf.len() {
            match self.stream.read(&mut buf[filled..]) {
                Ok(0) => self.ended = true,
                Ok(n) => filled += n,
                Err(error) => {
                    self.ended = true;
                    return Err(error);
                }
            }
        }
        let frames = filled / ch;
        self.frames += frames as u64;
        Ok(frames)
    }
}

/// Prelaz u toku: `lane` je izlazna pesma.
struct Fade {
    lane: Lane,
    curve: Arc<dyn CrossfadeCurve>,
    len: u64,
    done: u64,
}

/// Fiksna FIFO fioka događaja (bez alokacija).
struct EventQueue {
    buf: [Option<MixerEvent>; QUEUE_CAP],
    head: usize,
    len: usize,
}

impl EventQueue {
    fn new() -> Self {
        Self {
            buf: Default::default(),
            head: 0,
            len: 0,
        }
    }

    fn free(&self) -> usize {
        QUEUE_CAP - self.len
    }

    fn push(&mut self, ev: MixerEvent) {
        if self.len == QUEUE_CAP {
            // Ne bi trebalo da se desi (render staje pre toga); najstariji se gubi.
            self.pop();
        }
        let i = (self.head + self.len) % QUEUE_CAP;
        self.buf[i] = Some(ev);
        self.len += 1;
    }

    fn pop(&mut self) -> Option<MixerEvent> {
        if self.len == 0 {
            return None;
        }
        let ev = self.buf[self.head].take();
        self.head = (self.head + 1) % QUEUE_CAP;
        self.len -= 1;
        ev
    }

    fn clear(&mut self) {
        while self.pop().is_some() {}
    }
}

/// Mikser sa dve trake.
///
/// Napomene o događajima:
/// - `play_now` ne javlja `TrackStarted` (pozivalac zna šta je pokrenuo); prelaz
///   sa trake B ga javlja.
/// - `Drained` se javlja jednom, kad se poslednja pesma završi; prazni pozivi
///   `render`-a posle toga vraćaju `written == 0` bez događaja.
/// - Ako pesma nema poznato trajanje, nema `PreloadWanted` ni crossfade-a:
///   prelaz na traku B je tada gapless.
pub struct Mixer {
    config: MixerConfig,
    channels: usize,
    gain: Gain,
    eq: crate::Equalizer,
    current: Option<Lane>,
    next: Option<(Lane, FadePlan)>,
    fade: Option<Fade>,
    events: EventQueue,
    scratch: Vec<f32>,
    drained: bool,
    preload_ahead_frames: u64,
    /// Two loud tracks together can exceed full scale; this brings the sum back.
    /// Exactly 1.0 outside of an overlap, so a single track is never changed.
    limit: f32,
    limit_step: f32,
}

impl Mixer {
    pub fn new(config: MixerConfig) -> Self {
        let format = config.format;
        let channels = usize::from(format.channels.get().max(1));
        let gain = Gain::new(
            config.initial_volume,
            config.volume_ramp,
            format.sample_rate.get(),
            format.channels.get(),
        );
        let preload_ahead_frames = (format.samples_for(config.preload_ahead) / channels) as u64;
        let eq = crate::Equalizer::new(config.eq.clone(), format.sample_rate.get(), channels);
        Self {
            config,
            channels,
            gain,
            eq,
            current: None,
            next: None,
            fade: None,
            events: EventQueue::new(),
            scratch: vec![0.0; SCRATCH_FRAMES * channels],
            drained: true,
            preload_ahead_frames,
            limit: 1.0,
            limit_step: 1.0 / (format.samples_for(LIMIT_RELEASE) / channels).max(1) as f32,
        }
    }

    pub fn format(&self) -> AudioFormat {
        self.config.format
    }

    fn check_format(&self, stream: &dyn PcmStream) -> Result<(), MixerError> {
        let got = stream.format();
        if got != self.config.format {
            return Err(MixerError::FormatMismatch {
                expected: self.config.format,
                got,
            });
        }
        Ok(())
    }

    /// Odmah zamenjuje trenutnu pesmu (bez prelaza) i briše traku B.
    pub fn play_now(
        &mut self,
        track: TrackId,
        stream: Box<dyn PcmStream>,
    ) -> Result<(), MixerError> {
        self.check_format(stream.as_ref())?;
        self.limit = 1.0;
        self.fade = None;
        self.next = None;
        self.events.clear();
        self.current = Some(Lane::new(track, stream, self.config.format));
        self.drained = false;
        Ok(())
    }

    /// Postavlja sledeću pesmu na traku B sa planom prelaza. Zamenjuje prethodni preload.
    pub fn preload(
        &mut self,
        track: TrackId,
        stream: Box<dyn PcmStream>,
        mut plan: FadePlan,
    ) -> Result<(), MixerError> {
        self.check_format(stream.as_ref())?;
        self.fit_to_remaining(&mut plan);
        let mut lane = Lane::new(track, stream, self.config.format);
        lane.frames = (self.config.format.samples_for(plan.start_at) / self.channels) as u64;
        self.next = Some((lane, plan));
        Ok(())
    }

    /// Briše traku B (npr. red se promenio).
    pub fn cancel_preload(&mut self) {
        self.next = None;
    }

    /// ID pesme na traci B, ako postoji.
    pub fn preloaded(&self) -> Option<&TrackId> {
        self.next.as_ref().map(|(l, _)| &l.id)
    }

    /// Popunjava ceo `out` (interleaved, format miksera); gde nema zvuka upisuje 0.0.
    /// Primenjuje jačinu. Ne alocira.
    pub fn render(&mut self, out: &mut [f32]) -> RenderInfo {
        let ch = self.channels;
        let total = out.len() / ch;
        let mut f = 0usize;
        let mut source_error = None;

        while f < total && self.events.free() >= MAX_EVENTS_PER_STEP {
            self.check_preload();
            self.maybe_start_fade();

            if self.current.is_none() && self.fade.is_none() {
                if self.next.is_some() {
                    self.promote_next();
                    continue;
                }
                if !self.drained {
                    self.drained = true;
                    self.events.push(MixerEvent::Drained);
                }
                break;
            }

            let mut n = (total - f).min(SCRATCH_FRAMES);
            if let Some(b) = self.frames_until_fade_start() {
                n = n.min(b);
            }
            if let Some(fd) = &self.fade {
                n = n.min(usize::try_from(fd.len - fd.done).unwrap_or(usize::MAX));
            }
            if let Some(b) = self.frames_until_preload_wanted() {
                n = n.min(b);
            }

            let slice = &mut out[f * ch..(f + n) * ch];
            let (m, cur_ended) = match self.current.as_mut() {
                Some(lane) => match lane.read_into(slice, ch) {
                    Ok(got) => (got, got < n),
                    Err(error) => {
                        source_error = Some((lane.id.clone(), error));
                        (0, true)
                    }
                },
                None => {
                    slice.fill(0.0);
                    (n, false)
                }
            };

            if m > 0 {
                let overlaps = self.fade.is_some();
                let mixed = &mut out[f * ch..(f + m) * ch];
                source_error = self.mix_fade(mixed).or(source_error);
                if overlaps || self.limit < 1.0 {
                    self.limit_peaks(mixed, overlaps);
                }
            }
            f += m;

            if cur_ended {
                if source_error.is_some() {
                    break;
                }
                if let Some(lane) = self.current.take() {
                    self.events.push(MixerEvent::TrackFinished(lane.id));
                }
                if self.next.is_some() {
                    self.promote_next();
                }
            }
            if source_error.is_some() {
                break;
            }
        }

        let written = f * ch;
        out[written..].fill(0.0);
        self.eq.process(out);
        self.gain.apply(out);

        let mut info = RenderInfo {
            written,
            source_error,
            events: Default::default(),
        };
        for slot in info.events.iter_mut() {
            match self.events.pop() {
                Some(ev) => *slot = Some(ev),
                None => break,
            }
        }
        info
    }

    /// Meša izlaznu pesmu (ako je prelaz u toku) preko `out` koji već sadrži ulaznu.
    fn mix_fade(&mut self, out: &mut [f32]) -> Option<(TrackId, SourceError)> {
        let ch = self.channels;
        let fd = self.fade.as_mut()?;
        let frames = out.len() / ch;
        let a = &mut self.scratch[..frames * ch];
        let (got, error) = match fd.lane.read_into(a, ch) {
            Ok(got) => (got, None),
            Err(error) => (0, Some(error)),
        };
        a[got * ch..].fill(0.0);

        let len = fd.len as f32;
        for (i, (o, s)) in out.chunks_mut(ch).zip(a.chunks(ch)).enumerate() {
            let t = (fd.done + i as u64 + 1) as f32 / len;
            let (ga, gb) = fd.curve.gains(t);
            for (ov, sv) in o.iter_mut().zip(s) {
                *ov = *ov * gb + *sv * ga;
            }
        }
        fd.done += frames as u64;
        let error = error.map(|error| (fd.lane.id.clone(), error));

        if fd.done >= fd.len {
            if let Some(fd) = self.fade.take() {
                self.events.push(MixerEvent::TrackFinished(fd.lane.id));
            }
        }
        error
    }

    /// Turns the sum down as far as its peaks need, and back up slowly.
    fn limit_peaks(&mut self, out: &mut [f32], overlaps: bool) {
        for frame in out.chunks_mut(self.channels) {
            self.limit = (self.limit + self.limit_step).min(1.0);
            if overlaps {
                let peak = frame.iter().fold(0.0f32, |p, s| p.max(s.abs()));
                if peak * self.limit > 1.0 {
                    self.limit = 1.0 / peak;
                }
            }
            for s in frame {
                *s *= self.limit;
            }
        }
    }

    fn promote_next(&mut self) {
        if let Some((mut lane, _plan)) = self.next.take() {
            if let Some(id) = lane.started_ev.take() {
                self.events.push(MixerEvent::TrackStarted(id));
            }
            self.current = Some(lane);
            self.drained = false;
        }
    }

    /// After a seek close to the end the transition should already be under way. The
    /// listener chose that place, so play on from it: half of what is left, then a
    /// shorter overlap up to the real end.
    fn fit_to_remaining(&self, plan: &mut FadePlan) {
        let Some(rem) = self.current.as_ref().and_then(Lane::remaining_frames) else {
            return;
        };
        let samples = usize::try_from(rem).unwrap_or(usize::MAX);
        let left = self
            .config
            .format
            .duration_of(samples.saturating_mul(self.channels));
        if !plan.curve.is_gapless() && left < plan.duration + plan.trim_end {
            plan.trim_end = Duration::ZERO;
            plan.duration = plan.duration.min(left / 2);
        }
    }

    /// Dužina preklapanja u frejmovima za plan na traci B (0 = gapless).
    fn planned_fade_frames(&self) -> u64 {
        match &self.next {
            Some((_, plan)) if !plan.curve.is_gapless() => {
                (self.config.format.samples_for(plan.duration) / self.channels) as u64
            }
            _ => 0,
        }
    }

    /// How much of the current track's end the plan leaves out, in frames.
    fn trimmed_frames(&self) -> u64 {
        self.next.as_ref().map_or(0, |(_, plan)| {
            (self.config.format.samples_for(plan.trim_end) / self.channels) as u64
        })
    }

    fn frames_until_fade_start(&self) -> Option<usize> {
        if self.fade.is_some() {
            return None;
        }
        let fade = self.planned_fade_frames();
        if fade == 0 {
            return None;
        }
        let rem = self.current.as_ref()?.remaining_frames()?;
        let fade = fade + self.trimmed_frames();
        (rem > fade).then(|| usize::try_from(rem - fade).unwrap_or(usize::MAX))
    }

    fn frames_until_preload_wanted(&self) -> Option<usize> {
        if self.next.is_some() {
            return None;
        }
        let lane = self.current.as_ref()?;
        lane.preload_ev.as_ref()?;
        let rem = lane.remaining_frames()?;
        (rem > self.preload_ahead_frames)
            .then(|| usize::try_from(rem - self.preload_ahead_frames).unwrap_or(usize::MAX))
    }

    fn maybe_start_fade(&mut self) {
        if self.fade.is_some() {
            return;
        }
        let fade = self.planned_fade_frames();
        if fade == 0 {
            return;
        }
        let Some(rem) = self.current.as_ref().and_then(Lane::remaining_frames) else {
            return;
        };
        // Already in the part to leave out: go over now, within what is left.
        let len = match rem.saturating_sub(self.trimmed_frames()) {
            0 => rem.min(fade),
            left => left,
        };
        if len == 0 || len > fade {
            return;
        }
        let (Some(out_lane), Some((mut in_lane, plan))) = (self.current.take(), self.next.take())
        else {
            return;
        };
        if let Some(id) = in_lane.started_ev.take() {
            self.events.push(MixerEvent::TrackStarted(id));
        }
        self.fade = Some(Fade {
            lane: out_lane,
            curve: plan.curve,
            len,
            done: 0,
        });
        self.current = Some(in_lane);
    }

    fn check_preload(&mut self) {
        if self.next.is_some() {
            return;
        }
        let Some(lane) = self.current.as_mut() else {
            return;
        };
        let Some(rem) = lane.remaining_frames() else {
            return;
        };
        if rem > self.preload_ahead_frames {
            return;
        }
        if let Some(track) = lane.preload_ev.take() {
            let remaining = self
                .config
                .format
                .duration_of(usize::try_from(rem).unwrap_or(usize::MAX) * self.channels);
            self.events
                .push(MixerEvent::PreloadWanted { track, remaining });
        }
    }

    /// Seek u trenutnoj pesmi; prekida prelaz u toku i briše traku B.
    pub fn seek(&mut self, pos: Duration) -> Result<(), MixerError> {
        let format = self.config.format;
        let ch = self.channels as u64;
        let lane = self.current.as_mut().ok_or(MixerError::NothingPlaying)?;
        lane.stream.seek(pos)?;
        let mut frames = format.samples_for(pos) as u64 / ch;
        if let Some(t) = lane.total_frames {
            frames = frames.min(t);
        }
        lane.frames = frames;
        lane.ended = false;
        if lane.preload_ev.is_none() {
            lane.preload_ev = Some(lane.id.clone());
        }
        self.limit = 1.0;
        if let Some(fd) = self.fade.take() {
            self.events.push(MixerEvent::TrackFinished(fd.lane.id));
        }
        self.next = None;
        self.drained = false;
        Ok(())
    }

    pub fn current(&self) -> Option<&TrackId> {
        self.current.as_ref().map(|l| &l.id)
    }

    /// Pozicija trenutne pesme (koliko je izmešano, ne koliko je pušteno na uređaju).
    pub fn position(&self) -> Option<Duration> {
        let lane = self.current.as_ref()?;
        let samples = usize::try_from(lane.frames).unwrap_or(usize::MAX) * self.channels;
        Some(self.config.format.duration_of(samples))
    }

    pub fn duration(&self) -> Option<Duration> {
        self.current.as_ref()?.stream.duration()
    }

    /// Ramps to `volume` while playing; with nothing playing it applies at once,
    /// so the first samples of the next track are never louder than the setting.
    pub fn set_volume(&mut self, volume: f32) {
        if self.current.is_none() {
            self.gain.jump(volume);
        } else {
            self.gain.set_target(volume);
        }
    }

    pub fn volume(&self) -> f32 {
        self.gain.target()
    }

    /// Prazni obe trake.
    pub fn stop(&mut self) {
        self.current = None;
        self.next = None;
        self.limit = 1.0;
        self.fade = None;
        self.events.clear();
        self.drained = true;
    }
}

impl std::fmt::Debug for Mixer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mixer")
            .field("format", &self.config.format)
            .field("current", &self.current())
            .field("preloaded", &self.preloaded())
            .field("fading_out", &self.fade.as_ref().map(|fd| &fd.lane.id))
            .field("volume", &self.volume())
            .finish()
    }
}
