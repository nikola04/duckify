//! rtrb lock-free ring bafer između niti koja piše i real-time callback-a.
//!
//! Bafer uvek drži interleaved `f32` sa brojem kanala ULAZA, na sample rate-u
//! UREĐAJA (resampling radi pisac). Mapiranje kanala (mono → stereo, stereo → mono,
//! stereo → 5.1) radi callback, jer je bez alokacija i jeftino.
//!
//! Callback nikad ne čeka: `Renderer` je iza `Mutex`-a samo zato da bi oporavak
//! mogao da ga prenese na novi stream; callback koristi `try_lock` (jedan atomic
//! CAS, bez sistemskog poziva). Mutex je zauzet samo tokom `clear()` i oporavka,
//! a tada callback pušta tišinu.

use cpal::{FromSample, Sample};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

/// Najveći sample rate uređaja za koji se rezerviše prostor (bafer se ne
/// realocira kad se pređe na uređaj sa većim rate-om).
pub(crate) const MAX_DEVICE_RATE: u32 = 192_000;

/// Atomični signali koje callback deli sa ostatkom sistema.
#[derive(Debug, Default)]
pub(crate) struct Flags {
    pub paused: AtomicBool,
    /// Broj prelaza "ima podataka" → "prazno" (underrun).
    pub underruns: AtomicU64,
}

/// Potrošačka strana bafera; živi u callback-u.
pub(crate) struct Renderer {
    consumer: Consumer<f32>,
    in_channels: usize,
    /// Da li je prethodni callback ostao bez podataka.
    starved: bool,
    flags: Arc<Flags>,
}

impl Renderer {
    /// Puni `out` (interleaved, `out_channels` kanala). Bez alokacija.
    fn render<T: Sample + FromSample<f32>>(&mut self, out: &mut [T], out_channels: usize) {
        if self.flags.paused.load(Ordering::Relaxed) || out_channels == 0 {
            out.fill(T::EQUILIBRIUM);
            return;
        }
        let in_ch = self.in_channels;
        let frames = out.len() / out_channels;
        let available = self.consumer.slots() / in_ch;
        let n = frames.min(available);

        if n > 0 {
            if let Ok(chunk) = self.consumer.read_chunk(n * in_ch) {
                let (a, b) = chunk.as_slices();
                let at = |k: usize| if k < a.len() { a[k] } else { b[k - a.len()] };
                for (f, frame) in out.chunks_exact_mut(out_channels).take(n).enumerate() {
                    let base = f * in_ch;
                    map_frame(frame, in_ch, |c| at(base + c));
                }
                chunk.commit_all();
            }
        }
        out[n * out_channels..].fill(T::EQUILIBRIUM);

        let short = n < frames;
        // Podaci su presušili usred callback-a, ili posle callback-a koji je imao podataka.
        if short && (n > 0 || !self.starved) {
            self.flags.underruns.fetch_add(1, Ordering::Relaxed);
        }
        self.starved = short;
    }

    /// Koliko uzoraka čeka u baferu.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.consumer.slots()
    }

    /// Vadi sve iz bafera (za konverziju pri promeni rate-a uređaja).
    pub(crate) fn take_all(&mut self, into: &mut Vec<f32>) {
        while let Ok(s) = self.consumer.pop() {
            into.push(s);
        }
    }

    /// Odbacuje sve iz bafera.
    pub(crate) fn discard(&mut self) {
        let n = self.consumer.slots();
        if let Ok(chunk) = self.consumer.read_chunk(n) {
            chunk.commit_all();
        }
    }
}

/// Mapira jedan ulazni frejm (`in_ch` kanala, čitan preko `get`) u izlazni.
#[inline]
fn map_frame<T: Sample + FromSample<f32>>(
    frame: &mut [T],
    in_ch: usize,
    get: impl Fn(usize) -> f32,
) {
    let out_ch = frame.len();
    if in_ch == out_ch {
        for (c, s) in frame.iter_mut().enumerate() {
            *s = T::from_sample(get(c));
        }
    } else if in_ch == 1 {
        let v = T::from_sample(get(0));
        frame.fill(v);
    } else if out_ch == 1 {
        let sum: f32 = (0..in_ch).map(&get).sum();
        frame[0] = T::from_sample(sum / in_ch as f32);
    } else {
        // Više izlaznih kanala nego ulaznih: višak dobija tišinu; manje: višak se odbacuje.
        for (c, s) in frame.iter_mut().enumerate() {
            *s = if c < in_ch {
                T::from_sample(get(c))
            } else {
                T::EQUILIBRIUM
            };
        }
    }
}

/// Deljena ručka na `Renderer`; ono što backend poziva iz callback-a.
#[derive(Clone)]
pub(crate) struct RenderHandle(Arc<Mutex<Renderer>>);

impl RenderHandle {
    /// Poziva se iz real-time callback-a. Nikad ne blokira.
    pub(crate) fn render<T: Sample + FromSample<f32>>(&self, out: &mut [T], out_channels: usize) {
        match self.0.try_lock() {
            Ok(mut r) => r.render(out, out_channels),
            Err(TryLockError::Poisoned(p)) => p.into_inner().render(out, out_channels),
            Err(TryLockError::WouldBlock) => out.fill(T::EQUILIBRIUM),
        }
    }

    /// Blokirajući pristup; samo van real-time niti.
    pub(crate) fn lock(&self) -> MutexGuard<'_, Renderer> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Pravi bafer: proizvođač za pisca, ručka za callback.
pub(crate) fn new_ring(
    capacity: usize,
    in_channels: usize,
    flags: Arc<Flags>,
) -> (Producer<f32>, RenderHandle) {
    let in_channels = in_channels.max(1);
    // Kapacitet je umnožak broja kanala, pa su granice parčića uvek na granici frejma.
    let capacity = capacity.div_ceil(in_channels).max(1) * in_channels;
    let (producer, consumer) = RingBuffer::new(capacity);
    let renderer = Renderer {
        consumer,
        in_channels,
        starved: true,
        flags,
    };
    (producer, RenderHandle(Arc::new(Mutex::new(renderer))))
}

/// Upisuje što više celih frejmova iz `src`; vraća broj upisanih uzoraka.
pub(crate) fn push_frames(
    producer: &mut Producer<f32>,
    src: &[f32],
    max: usize,
    channels: usize,
) -> usize {
    let allowed = producer.slots().min(max).min(src.len());
    let allowed = allowed - allowed % channels.max(1);
    let (pushed, _) = producer.push_partial_slice(&src[..allowed]);
    pushed.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(cap: usize, ch: usize) -> (Producer<f32>, RenderHandle, Arc<Flags>) {
        let flags = Arc::new(Flags::default());
        let (p, h) = new_ring(cap, ch, flags.clone());
        (p, h, flags)
    }

    #[test]
    fn kopira_i_puni_tisinom() {
        let (mut p, h, flags) = ring(16, 2);
        assert_eq!(push_frames(&mut p, &[1.0, 2.0, 3.0, 4.0], 16, 2), 4);
        let mut out = [9.0f32; 8];
        h.render(&mut out, 2);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(flags.underruns.load(Ordering::Relaxed), 1);
        // Već je bio prazan: novi underrun se ne broji.
        h.render(&mut out, 2);
        assert_eq!(flags.underruns.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn prazan_na_pocetku_nije_underrun() {
        let (_p, h, flags) = ring(16, 2);
        let mut out = [1.0f32; 4];
        h.render(&mut out, 2);
        assert_eq!(out, [0.0; 4]);
        assert_eq!(flags.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn mono_u_stereo_i_stereo_u_mono() {
        let (mut p, h, _) = ring(16, 1);
        push_frames(&mut p, &[0.5, -0.5], 16, 1);
        let mut out = [0.0f32; 4];
        h.render(&mut out, 2);
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5]);

        let (mut p, h, _) = ring(16, 2);
        push_frames(&mut p, &[1.0, 0.0], 16, 2);
        let mut out = [0.0f32; 1];
        h.render(&mut out, 1);
        assert_eq!(out, [0.5]);
    }

    #[test]
    fn stereo_u_sest_kanala() {
        let (mut p, h, _) = ring(16, 2);
        push_frames(&mut p, &[0.25, 0.75], 16, 2);
        let mut out = [1.0f32; 6];
        h.render(&mut out, 6);
        assert_eq!(out, [0.25, 0.75, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn konverzija_u_i16() {
        let (mut p, h, _) = ring(8, 1);
        push_frames(&mut p, &[1.0, -1.0], 8, 1);
        let mut out = [0i16; 2];
        h.render(&mut out, 1);
        assert_eq!(out[0], i16::MAX);
        assert!(out[1] <= -i16::MAX);
    }

    #[test]
    fn pauza_ne_trosi_bafer() {
        let (mut p, h, flags) = ring(8, 1);
        push_frames(&mut p, &[0.3; 4], 8, 1);
        flags.paused.store(true, Ordering::Relaxed);
        let mut out = [1.0f32; 4];
        h.render(&mut out, 1);
        assert_eq!(out, [0.0; 4]);
        assert_eq!(h.lock().queued(), 4);
    }

    #[test]
    fn zauzet_mutex_daje_tisinu() {
        let (mut p, h, _) = ring(8, 1);
        push_frames(&mut p, &[0.3; 4], 8, 1);
        let guard = h.lock();
        let mut out = [1.0f32; 4];
        h.render(&mut out, 1);
        assert_eq!(out, [0.0; 4]);
        drop(guard);
    }

    #[test]
    fn upis_samo_celih_frejmova() {
        let (mut p, _h, _) = ring(6, 2);
        assert_eq!(push_frames(&mut p, &[0.0; 10], 5, 2), 4);
    }

    #[test]
    fn citanje_preko_granice_bafera() {
        let (mut p, h, _) = ring(6, 2);
        push_frames(&mut p, &[1.0, 1.0, 2.0, 2.0], 6, 2);
        let mut out = [0.0f32; 4];
        h.render(&mut out, 2);
        // Sada je pozicija pisanja pri kraju; novi upis se prelama.
        push_frames(&mut p, &[3.0, 3.0, 4.0, 4.0, 5.0, 5.0], 6, 2);
        let mut out = [0.0f32; 6];
        h.render(&mut out, 2);
        assert_eq!(out, [3.0, 3.0, 4.0, 4.0, 5.0, 5.0]);
    }
}
