//! Plejer: nit koja vodi red, stanje, mikser i izlaz.
//!
//! ```text
//! PlayerHandle ──Msg──▶ [engine nit] ──render──▶ Mixer ──write──▶ AudioSink
//!                          │   ▲
//!                  LoadReq ▼   │ Msg::Loaded
//!                       [loader nit] ── TrackSource::open (sme da blokira)
//! ```

use crate::command::{PlayerCommand, QueueItem};
use crate::event::PlayerEvent;
use crate::policy::shuffle::{BalancedShuffle, ShuffleStrategy};
use crate::queue::Queue;
use crate::remote::RemoteEngine;
use crate::smart;
use crate::state::{transition, Effect, Input, PlaybackError, PlayerState};
use duckify_domain::ports::{
    AudioCapture, AudioSink, PcmStream, RemotePlayer, SinkEvent, TrackSource,
};
use duckify_domain::{AudioFormat, AudioQuality, SourceError, TrackId};
use duckify_mixer::smart::Transition;
use duckify_mixer::{FadeContext, FadePolicy, Mixer, MixerConfig, MixerEvent};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Posle ovoliko uzastopnih neuspešnih otvaranja plejer staje.
pub(crate) const MAX_CONSECUTIVE_FAILURES: usize = 10;
/// UI thread must not wait indefinitely for a decoder or audio driver during exit.
const SHUTDOWN_WAIT: Duration = Duration::from_millis(250);
/// "Previous" vraća na početak pesme ako je prošlo više od ovoga.
pub(crate) const RESTART_THRESHOLD: Duration = Duration::from_secs(3);
/// Najviše blokova po jednom krugu petlje, da komande ne čekaju.
const MAX_CHUNKS_PER_PUMP: usize = 64;

#[derive(Clone, Debug)]
pub struct PlayerConfig {
    pub mixer: MixerConfig,
    pub fade: FadePolicy,
    /// Veličina bloka koji se meša odjednom, u frejmovima.
    pub chunk_frames: usize,
    /// Koliko često se šalje `PlayerEvent::Position`.
    pub position_interval: Duration,
    pub shuffle: Arc<dyn ShuffleStrategy>,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            mixer: MixerConfig::default(),
            fade: FadePolicy::default(),
            chunk_frames: 1024,
            position_interval: Duration::from_millis(250),
            shuffle: Arc::new(BalancedShuffle),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Play,
    Preload,
}

pub(crate) enum Msg {
    Command(PlayerCommand),
    Loaded {
        generation: u64,
        purpose: Purpose,
        track: TrackId,
        result: Result<Box<dyn PcmStream>, SourceError>,
        /// Smart crossfade only: how to go over to this track.
        measured: Option<Transition>,
    },
    Shutdown,
}

struct LoadReq {
    generation: u64,
    purpose: Purpose,
    track: TrackId,
    /// Smart crossfade: measure the transition from this track.
    after: Option<TrackId>,
}

/// Jeftin, klonirajući način da se šalju komande plejeru.
#[derive(Clone)]
pub struct PlayerHandle {
    tx: Sender<Msg>,
}

impl PlayerHandle {
    /// Šalje komandu; `false` ako plejer više ne radi.
    pub fn send(&self, cmd: PlayerCommand) -> bool {
        self.tx.send(Msg::Command(cmd)).is_ok()
    }
}

/// Vlasnik niti plejera. Kad se ispusti, plejer se gasi.
pub struct Player {
    handle: PlayerHandle,
    engine: Option<JoinHandle<()>>,
    shutdown_done: Receiver<()>,
}

impl Player {
    /// Pokreće plejer. Događaji stižu na vraćeni `Receiver`.
    pub fn spawn<S, O>(
        source: S,
        sink: O,
        config: PlayerConfig,
    ) -> std::io::Result<(Self, Receiver<PlayerEvent>)>
    where
        S: TrackSource + 'static,
        O: AudioSink + 'static,
    {
        let (tx, rx) = mpsc::channel::<Msg>();
        let (ev_tx, ev_rx) = mpsc::channel::<PlayerEvent>();
        let (load_tx, load_rx) = mpsc::channel::<LoadReq>();

        // Measuring reads much more than opening does, so it has its own thread: a
        // track the user picks meanwhile does not wait for it.
        let (measure_tx, measure_rx) = mpsc::channel::<LoadReq>();
        let source: Arc<dyn TrackSource> = Arc::new(source);
        spawn_loader("duckify-loader", source.clone(), load_rx, tx.clone())?;
        spawn_loader("duckify-measure", source, measure_rx, tx.clone())?;

        let (shutdown_tx, shutdown_done) = mpsc::sync_channel(1);
        let engine = std::thread::Builder::new()
            .name("duckify-player".into())
            .spawn(move || {
                Engine::new(sink, config, ev_tx, load_tx, measure_tx).run(rx);
                let _ = shutdown_tx.send(());
            })?;

        Ok((
            Self {
                handle: PlayerHandle { tx },
                engine: Some(engine),
                shutdown_done,
            },
            ev_rx,
        ))
    }

    /// Starts the player over a program that streams by itself. With `capture`, its
    /// audio goes through the equalizer and `sink`.
    pub fn spawn_remote<R, O>(
        remote: R,
        capture: Option<Box<dyn AudioCapture>>,
        sink: O,
        config: PlayerConfig,
    ) -> std::io::Result<(Self, Receiver<PlayerEvent>)>
    where
        R: RemotePlayer + 'static,
        O: AudioSink + 'static,
    {
        let (tx, rx) = mpsc::channel::<Msg>();
        let (ev_tx, ev_rx) = mpsc::channel::<PlayerEvent>();
        let (shutdown_tx, shutdown_done) = mpsc::sync_channel(1);
        let engine = std::thread::Builder::new()
            .name("duckify-player".into())
            .spawn(move || {
                RemoteEngine::new(remote, capture, sink, config, ev_tx).run(rx);
                let _ = shutdown_tx.send(());
            })?;
        Ok((
            Self {
                handle: PlayerHandle { tx },
                engine: Some(engine),
                shutdown_done,
            },
            ev_rx,
        ))
    }

    pub fn handle(&self) -> PlayerHandle {
        self.handle.clone()
    }

    pub fn send(&self, cmd: PlayerCommand) -> bool {
        self.handle.send(cmd)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.handle.tx.send(Msg::Shutdown);
        if let Some(t) = self.engine.take() {
            // A PcmStream read may be waiting on Spotify's network buffer, and the
            // audio backend may be waiting on a device. Don't block the UI forever.
            if self.shutdown_done.recv_timeout(SHUTDOWN_WAIT).is_ok() {
                let _ = t.join();
            }
        }
    }
}

fn spawn_loader(
    name: &str,
    source: Arc<dyn TrackSource>,
    rx: Receiver<LoadReq>,
    tx: Sender<Msg>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let mut waiting = VecDeque::new();
            while let Some(req) = next_request(&rx, &mut waiting) {
                let _span = tracing::debug_span!("open", track = %req.track).entered();
                let opened = source.open(&req.track).and_then(|stream| match &req.after {
                    Some(previous) => smart::prepare(source.as_ref(), previous, stream),
                    None => Ok((stream, None)),
                });
                let (result, measured) = match opened {
                    Ok((stream, measured)) => (Ok(stream), measured),
                    Err(error) => (Err(error), None),
                };
                let msg = Msg::Loaded {
                    generation: req.generation,
                    purpose: req.purpose,
                    track: req.track,
                    result,
                    measured,
                };
                if tx.send(msg).is_err() {
                    break;
                }
            }
        })?;
    Ok(())
}

/// Sledeći zahtev koji još ima smisla otvoriti; `None` kad plejera više nema.
/// Dok se jedna pesma otvara, korisnik može da preskoči još nekoliko: otvaranje
/// svake redom bi odložilo onu koju je stvarno izabrao.
fn next_request(rx: &Receiver<LoadReq>, waiting: &mut VecDeque<LoadReq>) -> Option<LoadReq> {
    if waiting.is_empty() {
        waiting.push_back(rx.recv().ok()?);
    }
    waiting.extend(rx.try_iter());
    if let Some(last_play) = waiting.iter().rposition(|r| r.purpose == Purpose::Play) {
        waiting.drain(..last_play);
    }
    if let Some(last_preload) = waiting.iter().rposition(|r| r.purpose == Purpose::Preload) {
        let mut i = 0;
        waiting.retain(|r| {
            i += 1;
            r.purpose == Purpose::Play || i > last_preload
        });
    }
    waiting.pop_front()
}

struct Engine<O: AudioSink> {
    sink: O,
    mixer: Mixer,
    queue: Queue,
    state: PlayerState,
    fade: FadePolicy,
    format: AudioFormat,
    events: Sender<PlayerEvent>,
    loader: Sender<LoadReq>,
    /// Preloads for smart crossfade.
    measurer: Sender<LoadReq>,
    play_gen: u64,
    /// Izabrana pesma se još otvara.
    opening: bool,
    preload_gen: u64,
    /// Pesma koja se upravo otvara za traku B.
    preload_pending: Option<QueueItem>,
    /// Mikser je tražio sledeću pesmu za trenutnu.
    preload_wanted: bool,
    failures: usize,
    /// Kvalitet otvorenih tokova (trenutni i preload), čita se kad pesma krene.
    qualities: Vec<(TrackId, Option<String>)>,
    buf: Vec<f32>,
    position_interval: Duration,
    last_position: Instant,
}

impl<O: AudioSink> Engine<O> {
    fn new(
        mut sink: O,
        mut config: PlayerConfig,
        events: Sender<PlayerEvent>,
        loader: Sender<LoadReq>,
        measurer: Sender<LoadReq>,
    ) -> Self {
        let initial_volume = config.mixer.initial_volume;
        config.mixer.initial_volume = 1.0;
        sink.set_volume_immediately(initial_volume);
        let format = config.mixer.format;
        let chunk = config.chunk_frames.max(64) * usize::from(format.channels.get());
        Self {
            sink,
            mixer: Mixer::new(config.mixer),
            queue: Queue::new(config.shuffle),
            state: PlayerState::Idle,
            fade: config.fade,
            format,
            events,
            loader,
            measurer,
            play_gen: 0,
            opening: false,
            preload_gen: 0,
            preload_pending: None,
            preload_wanted: false,
            failures: 0,
            qualities: Vec::new(),
            buf: vec![0.0; chunk],
            position_interval: config.position_interval,
            last_position: Instant::now(),
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            let timeout = if self.state.is_rendering() {
                Duration::from_millis(5)
            } else {
                Duration::from_millis(50)
            };
            match rx.recv_timeout(timeout) {
                Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(msg) => self.handle(msg),
                Err(RecvTimeoutError::Timeout) => {}
            }
            loop {
                match rx.try_recv() {
                    Ok(Msg::Shutdown) => return self.shutdown(),
                    Ok(msg) => self.handle(msg),
                    Err(_) => break,
                }
            }
            if self.state.is_rendering() {
                self.pump();
            }
            self.sink_events();
            self.report_position();
        }
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.mixer.stop();
        self.sink.clear();
    }

    fn emit(&self, e: PlayerEvent) {
        let _ = self.events.send(e);
    }

    fn emit_queue(&self) {
        self.emit(PlayerEvent::QueueChanged(self.queue.snapshot()));
    }

    // --- poruke ---

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Command(cmd) => {
                let _span = tracing::debug_span!("command", ?cmd).entered();
                self.command(cmd);
            }
            Msg::Loaded {
                generation,
                purpose: Purpose::Play,
                track,
                result,
                ..
            } => {
                if generation == self.play_gen {
                    self.opening = false;
                    self.loaded_for_play(track, result);
                }
            }
            Msg::Loaded {
                generation,
                purpose: Purpose::Preload,
                track,
                result,
                measured,
            } => {
                if generation == self.preload_gen {
                    self.loaded_for_preload(track, result, measured);
                }
            }
            Msg::Shutdown => {}
        }
    }

    fn command(&mut self, cmd: PlayerCommand) {
        match cmd {
            PlayerCommand::PlayTracks {
                tracks,
                start,
                context,
            } => {
                self.failures = 0;
                match self.queue.set_context(tracks, start, context).cloned() {
                    Some(item) => self.jump_to(item.id),
                    None => self.dispatch(Input::Stop),
                }
                self.emit_queue();
            }
            // Only a remote player knows about other devices.
            PlayerCommand::ForgetElsewhere
            | PlayerCommand::SentElsewhere(_)
            | PlayerCommand::Load { .. } => {}
            PlayerCommand::Pause => self.dispatch(Input::Pause),
            PlayerCommand::Resume => self.resume(),
            PlayerCommand::TogglePause => match self.state {
                PlayerState::Paused { .. } => self.resume(),
                _ => self.dispatch(Input::Pause),
            },
            PlayerCommand::Stop => self.dispatch(Input::Stop),
            PlayerCommand::Next => {
                self.failures = 0;
                match self.queue.advance(true).cloned() {
                    Some(item) => self.jump_to(item.id),
                    None => {
                        self.dispatch(Input::Stop);
                        self.emit(PlayerEvent::EndOfQueue);
                    }
                }
                self.emit_queue();
            }
            PlayerCommand::Previous => {
                let pos = self.state.position().unwrap_or_default();
                if pos > RESTART_THRESHOLD {
                    self.dispatch(Input::Seek(Duration::ZERO));
                } else if let Some(item) = self.queue.previous().cloned() {
                    self.jump_to(item.id);
                    self.emit_queue();
                } else {
                    self.dispatch(Input::Seek(Duration::ZERO));
                }
            }
            PlayerCommand::Seek(pos) => self.dispatch(Input::Seek(pos)),
            PlayerCommand::SkipTo(target) => {
                let Some(item) = self.queue.advance_to(&target).cloned() else {
                    tracing::warn!(%target, "track not in queue");
                    return;
                };
                self.failures = 0;
                self.jump_to(item.id);
                self.emit_queue();
            }
            PlayerCommand::BackTo { back, track_id } => {
                let Some(item) = self.queue.back_to(back, &track_id).cloned() else {
                    tracing::warn!(%track_id, "track not in history");
                    return;
                };
                self.failures = 0;
                self.jump_to(item.id);
                self.emit_queue();
            }
            PlayerCommand::Suggest { context_id, tracks } => {
                if self.queue.suggest(context_id, tracks) {
                    self.queue_changed();
                }
            }
            PlayerCommand::SetVolume(v) => {
                let v = v.clamp(0.0, 1.0);
                if self.state.is_rendering() {
                    self.sink.set_volume(v);
                } else {
                    self.sink.set_volume_immediately(v);
                }
                self.emit(PlayerEvent::VolumeChanged(v));
            }
            PlayerCommand::SetShuffle(mode) => {
                self.queue.set_shuffle(mode);
                self.emit(PlayerEvent::ShuffleChanged(mode));
                self.queue_changed();
            }
            PlayerCommand::MixIn(items) => {
                if self.queue.mix_in(items) {
                    self.queue_changed();
                }
            }
            PlayerCommand::KeepMixedIn(id) => {
                if self.queue.keep_mixed_in(&id) {
                    self.queue_changed();
                }
            }
            PlayerCommand::PlayFromStart { tracks, context } => {
                self.failures = 0;
                match self.queue.set_context_from_start(tracks, context).cloned() {
                    Some(item) => self.jump_to(item.id),
                    None => self.dispatch(Input::Stop),
                }
                self.emit_queue();
            }
            PlayerCommand::SetRecent(tracks) => self.queue.set_recent(tracks),
            PlayerCommand::SetRepeat(mode) => {
                self.queue.set_repeat(mode);
                self.emit(PlayerEvent::RepeatChanged(mode));
                self.queue_changed();
            }
            PlayerCommand::Enqueue(items) => {
                self.queue.enqueue(items);
                self.queue_changed();
            }
            PlayerCommand::PlayNext(items) => {
                self.queue.play_next(items);
                self.queue_changed();
            }
            PlayerCommand::ClearQueue => {
                self.queue.clear_up_next();
                self.queue_changed();
            }
            PlayerCommand::RemoveFromQueue(location) => {
                if self.queue.remove(location) {
                    self.queue_changed();
                }
            }
        }
    }

    /// Pauzirana pesma možda još nije otvorena, ili otvaranje nije uspelo dok je
    /// bila pauzirana; bez toka bi "nastavi" bilo večita tišina.
    fn resume(&mut self) {
        match &self.state {
            PlayerState::Paused { .. } if self.opening => self.dispatch(Input::ResumeLoading),
            PlayerState::Paused { track, .. } if self.mixer.current().is_none() => {
                self.jump_to(track.clone());
            }
            _ => self.dispatch(Input::Resume),
        }
    }

    /// Korisnik je izabrao drugu pesmu: staro se odmah prekida.
    fn jump_to(&mut self, track: TrackId) {
        self.reset_preload();
        self.mixer.stop();
        self.sink.clear();
        self.dispatch(Input::Load(track));
    }

    /// Red se promenio: preload mora da prati novu sledeću pesmu.
    fn queue_changed(&mut self) {
        let next = self.queue.peek_next().map(|i| i.id.clone());
        let preloaded = self.mixer.preloaded().cloned();
        let pending = self.preload_pending.as_ref().map(|i| i.id.clone());
        if preloaded.is_some() && preloaded != next {
            self.mixer.cancel_preload();
        }
        if pending.is_some() && pending != next {
            self.preload_pending = None;
            self.preload_gen += 1;
        }
        if self.preload_wanted {
            self.request_preload();
        }
        self.emit_queue();
    }

    fn reset_preload(&mut self) {
        self.preload_wanted = false;
        self.preload_pending = None;
        self.preload_gen += 1;
    }

    fn request_preload(&mut self) {
        let Some(next) = self.queue.peek_next().cloned() else {
            return;
        };
        if self.mixer.preloaded() == Some(&next.id)
            || self.preload_pending.as_ref().map(|i| &i.id) == Some(&next.id)
        {
            return;
        }
        self.preload_gen += 1;
        let after = self
            .mixer
            .current()
            .filter(|_| self.fade.wants_measurement(self.same_album(&next)))
            .cloned();
        let loader = if after.is_some() {
            &self.measurer
        } else {
            &self.loader
        };
        let _ = loader.send(LoadReq {
            generation: self.preload_gen,
            purpose: Purpose::Preload,
            track: next.id.clone(),
            after,
        });
        self.preload_pending = Some(next);
    }

    /// Whether `next` is from the same album as the current track.
    fn same_album(&self, next: &QueueItem) -> bool {
        let current = self.queue.current().and_then(|c| c.album.as_ref());
        current.is_some() && current == next.album.as_ref()
    }

    fn loaded_for_play(&mut self, track: TrackId, result: Result<Box<dyn PcmStream>, SourceError>) {
        let opened = result.map_err(PlaybackError::from).and_then(|stream| {
            let duration = stream.duration();
            self.qualities.clear();
            self.qualities.push((track.clone(), stream.quality()));
            self.mixer
                .play_now(track.clone(), stream)
                .map(|()| duration)
                .map_err(|e| PlaybackError::Other(e.to_string()))
        });
        match opened {
            Ok(duration) => {
                self.failures = 0;
                self.preload_wanted = false;
                self.dispatch(Input::Opened(track.clone()));
                let quality = self.take_quality(&track);
                self.emit(PlayerEvent::TrackChanged {
                    track,
                    duration,
                    quality,
                });
            }
            Err(error) => {
                tracing::warn!(%track, %error, "failed to open track");
                self.failures += 1;
                self.emit(PlayerEvent::TrackFailed {
                    track: track.clone(),
                    error: error.clone(),
                });
                if matches!(error, PlaybackError::Source(SourceError::AccessDenied(_))) {
                    tracing::error!(%track, "playback authorization was denied; stopping instead of skipping tracks");
                    self.dispatch(Input::FatalOpenFailed(track, error));
                    return;
                }
                if self.failures >= MAX_CONSECUTIVE_FAILURES {
                    self.dispatch(Input::Stop);
                    return;
                }
                self.dispatch(Input::OpenFailed(track, error));
            }
        }
    }

    /// Kvalitet pesme koja upravo kreće; ostali zapisi (stari) se brišu.
    fn take_quality(&mut self, track: &TrackId) -> Option<AudioQuality> {
        let q = self
            .qualities
            .iter()
            .find(|(t, _)| t == track)
            .and_then(|(_, q)| q.clone().map(AudioQuality::Format));
        self.qualities.retain(|(t, _)| t == track);
        q
    }

    fn loaded_for_preload(
        &mut self,
        track: TrackId,
        result: Result<Box<dyn PcmStream>, SourceError>,
        measured: Option<Transition>,
    ) {
        let Some(item) = self.preload_pending.take().filter(|i| i.id == track) else {
            return;
        };
        match result {
            Ok(stream) => {
                self.qualities.retain(|(t, _)| *t != track);
                self.qualities.push((track.clone(), stream.quality()));
                let same_album = self.same_album(&item);
                let shorter = [self.mixer.duration(), stream.duration()]
                    .into_iter()
                    .flatten()
                    .min();
                let plan = self.fade.decide(FadeContext {
                    same_album,
                    shorter,
                    measured,
                });
                if let Err(e) = self.mixer.preload(track.clone(), stream, plan) {
                    tracing::warn!(%track, error = %e, "preload rejected");
                }
            }
            // Pokušaće ponovo kao obično otvaranje kad trenutna pesma završi.
            Err(e) => tracing::warn!(%track, error = %e, "preload failed"),
        }
    }

    // --- mašina stanja ---

    fn dispatch(&mut self, input: Input) {
        let old = std::mem::replace(&mut self.state, PlayerState::Idle);
        let (new, effects) = transition(old.clone(), input);
        let changed = std::mem::discriminant(&old) != std::mem::discriminant(&new)
            || old.track() != new.track();
        self.state = new;
        if changed {
            self.emit(PlayerEvent::StateChanged(self.state.clone()));
        }
        for e in effects {
            self.apply(e);
        }
    }

    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::Open(track) => {
                self.play_gen += 1;
                self.opening = true;
                let _ = self.loader.send(LoadReq {
                    generation: self.play_gen,
                    purpose: Purpose::Play,
                    track,
                    after: None,
                });
            }
            Effect::PauseOutput => self.sink.set_paused(true),
            Effect::ResumeOutput => self.sink.set_paused(false),
            Effect::StopOutput => {
                self.reset_preload();
                self.play_gen += 1;
                self.opening = false;
                self.mixer.stop();
                self.sink.clear();
            }
            Effect::SeekOutput(pos) => match self.mixer.seek(pos) {
                Ok(()) => {
                    self.reset_preload();
                    self.sink.clear();
                    // Odmah javi novu poziciju: dok je pauzirano nema periodičnih
                    // izveštaja, pa bi traka stajala do nastavka.
                    if let Some(track) = self.mixer.current().cloned() {
                        self.last_position = Instant::now();
                        self.emit(PlayerEvent::Position {
                            track,
                            position: pos,
                        });
                    }
                }
                Err(e) => tracing::warn!(error = %e, "seek failed"),
            },
            Effect::Advance => self.advance_naturally(),
        }
    }

    /// Prirodni kraj (ili greška): sledeća iz reda, bez prekidanja onoga što je u baferu.
    fn advance_naturally(&mut self) {
        match self.queue.advance(false).cloned() {
            Some(item) => {
                self.reset_preload();
                self.dispatch(Input::Load(item.id));
            }
            None => {
                // Ne brišemo izlaz: poslednje milisekunde pesme treba da se čuju.
                self.reset_preload();
                self.mixer.stop();
                self.state = PlayerState::Idle;
                self.emit(PlayerEvent::StateChanged(PlayerState::Idle));
                self.emit(PlayerEvent::EndOfQueue);
            }
        }
        self.emit_queue();
    }

    // --- zvuk ---

    fn pump(&mut self) {
        for _ in 0..MAX_CHUNKS_PER_PUMP {
            if !self.state.is_rendering() || self.sink.free_space() < self.buf.len() {
                break;
            }
            let mut info = self.mixer.render(&mut self.buf);
            if let Some((track, error)) = info.source_error.take() {
                if self.mixer.current() == Some(&track) {
                    let playback_error = PlaybackError::Source(error);
                    tracing::warn!(%track, error = %playback_error, "stream decoding failed");
                    self.emit(PlayerEvent::TrackFailed {
                        track,
                        error: playback_error.clone(),
                    });
                    self.dispatch(Input::StreamFailed(playback_error));
                    break;
                }
                // Pesma koja se upravo stišava ne sme da zaustavi novu.
                tracing::warn!(%track, %error, "fading track failed to decode");
            }
            let written = self.sink.write(&self.buf[..info.written]);
            if written < info.written {
                tracing::warn!(
                    lost = info.written - written,
                    "output accepted fewer samples than reported"
                );
            }
            let mut drained = false;
            for event in info.events().cloned().collect::<Vec<_>>() {
                drained |= event == MixerEvent::Drained;
                self.mixer_event(event);
            }
            if drained {
                break;
            }
        }
    }

    fn mixer_event(&mut self, event: MixerEvent) {
        match event {
            MixerEvent::PreloadWanted { .. } => {
                self.preload_wanted = true;
                self.request_preload();
            }
            MixerEvent::TrackStarted(track) => {
                let advanced = self.queue.advance(false).map(|i| i.id.clone());
                if advanced.as_ref() != Some(&track) {
                    tracing::warn!(%track, ?advanced, "queue and mixer disagree");
                }
                self.preload_wanted = false;
                self.preload_pending = None;
                self.failures = 0;
                self.dispatch(Input::Switched(track.clone()));
                let quality = self.take_quality(&track);
                self.emit(PlayerEvent::TrackChanged {
                    track,
                    duration: self.mixer.duration(),
                    quality,
                });
                self.emit_queue();
            }
            MixerEvent::TrackFinished(_) => {}
            MixerEvent::Drained => self.dispatch(Input::Drained),
        }
    }

    fn sink_events(&mut self) {
        for e in self.sink.drain_events() {
            match e {
                SinkEvent::Underrun => {
                    self.dispatch(Input::Underrun);
                    self.emit(PlayerEvent::Underrun);
                }
                SinkEvent::DeviceChanged { name } => self.emit(PlayerEvent::DeviceChanged { name }),
                SinkEvent::Error(error) => tracing::warn!(%error, "output error"),
            }
        }
    }

    fn report_position(&mut self) {
        if !self.state.is_rendering() || self.last_position.elapsed() < self.position_interval {
            return;
        }
        self.last_position = Instant::now();
        let (Some(track), Some(mixed)) = (self.mixer.current().cloned(), self.mixer.position())
        else {
            return;
        };
        let position = mixed.saturating_sub(self.format.duration_of(self.sink.buffered()));
        self.dispatch(Input::Progress(position));
        self.emit(PlayerEvent::Position { track, position });
    }
}
