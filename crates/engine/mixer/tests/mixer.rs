mod common;

use common::{TestStream, FMT};
use duckify_domain::ports::TrackSource;
use duckify_domain::testing::FakeTrackSource;
use duckify_domain::{AudioFormat, TrackId};
use duckify_mixer::{
    EqualPower, FadeContext, FadePlan, FadePolicy, Linear, Mixer, MixerConfig, MixerError,
    MixerEvent,
};
use std::sync::Arc;
use std::time::Duration;

fn id(s: &str) -> TrackId {
    TrackId::new(s)
}

fn mixer(preload_ahead_ms: u64) -> Mixer {
    Mixer::new(MixerConfig {
        format: FMT,
        preload_ahead: Duration::from_millis(preload_ahead_ms),
        volume_ramp: Duration::ZERO,
        initial_volume: 1.0,
        eq: Default::default(),
    })
}

/// Renderuje u blokovima od `block` frejmova dok ne stigne `Drained` (ili `max` poziva).
/// Vraća prave uzorke (samo `written`) i sve događaje sa indeksom frejma posle kog su stigli.
fn run(m: &mut Mixer, block: usize) -> (Vec<f32>, Vec<(usize, MixerEvent)>) {
    let mut out = Vec::new();
    let mut events = Vec::new();
    let mut buf = vec![0.0f32; block * 2];
    for _ in 0..100_000 {
        let info = m.render(&mut buf);
        assert!(
            buf[info.written..].iter().all(|&v| v == 0.0),
            "ostatak je tišina"
        );
        out.extend_from_slice(&buf[..info.written]);
        let mut drained = false;
        for ev in info.events() {
            drained |= *ev == MixerEvent::Drained;
            events.push((out.len() / 2, ev.clone()));
        }
        if drained {
            return (out, events);
        }
    }
    panic!("nikad nije stiglo Drained");
}

fn left(samples: &[f32]) -> Vec<f32> {
    samples.chunks(2).map(|f| f[0]).collect()
}

#[test]
fn jedna_pesma_do_kraja() {
    let mut m = mixer(100);
    m.play_now(id("a"), TestStream::counting(0.0, 1234).boxed())
        .unwrap();
    assert_eq!(m.current(), Some(&id("a")));
    assert_eq!(m.duration(), Some(Duration::from_millis(1234)));
    let (out, events) = run(&mut m, 333);
    assert_eq!(out.len(), 1234 * 2);
    let l = left(&out);
    assert!(l.iter().enumerate().all(|(i, &v)| v == i as f32));
    let kinds: Vec<_> = events.iter().map(|(_, e)| e.clone()).collect();
    assert_eq!(
        kinds,
        vec![
            MixerEvent::PreloadWanted {
                track: id("a"),
                remaining: Duration::from_millis(100)
            },
            MixerEvent::TrackFinished(id("a")),
            MixerEvent::Drained,
        ]
    );
    // Drained se javlja jednom; posle toga tišina bez događaja.
    let mut buf = vec![1.0f32; 64];
    let info = m.render(&mut buf);
    assert_eq!(info.written, 0);
    assert_eq!(info.events().count(), 0);
    assert!(buf.iter().all(|&v| v == 0.0));
    assert_eq!(m.current(), None);
}

#[test]
fn gapless_tacno_na_uzorak() {
    for (block, chunk) in [(333, usize::MAX), (64, 7), (5000, 1), (1, 3)] {
        let mut m = mixer(200);
        m.play_now(
            id("a"),
            TestStream::counting(0.0, 1001).chunky(chunk).boxed(),
        )
        .unwrap();
        m.preload(
            id("b"),
            TestStream::counting(10_000.0, 777).chunky(chunk).boxed(),
            FadePlan::gapless(),
        )
        .unwrap();
        assert_eq!(m.preloaded(), Some(&id("b")));
        let (out, events) = run(&mut m, block);
        let l = left(&out);
        assert_eq!(
            l.len(),
            1001 + 777,
            "bez rupe i bez preklapanja (blok {block})"
        );
        for (i, &v) in l.iter().enumerate() {
            let want = if i < 1001 {
                i as f32
            } else {
                10_000.0 + (i - 1001) as f32
            };
            assert_eq!(v, want, "uzorak {i}, blok {block}, chunk {chunk}");
        }
        let finished_a = events
            .iter()
            .find(|(_, e)| *e == MixerEvent::TrackFinished(id("a")))
            .unwrap();
        let started_b = events
            .iter()
            .find(|(_, e)| *e == MixerEvent::TrackStarted(id("b")))
            .unwrap();
        assert!(finished_a.0 <= 1001 + block && started_b.0 >= finished_a.0);
        // Preload je već bio postavljen za A, pa PreloadWanted dolazi samo za B.
        assert!(!events.iter().any(
            |(_, e)| matches!(e, MixerEvent::PreloadWanted { track, .. } if *track == id("a"))
        ));
        assert!(events.iter().any(
            |(_, e)| matches!(e, MixerEvent::PreloadWanted { track, .. } if *track == id("b"))
        ));
    }
}

#[test]
fn gapless_sa_fake_track_source() {
    let src = FakeTrackSource::new()
        .with_track("a", 440.0, Duration::from_millis(1500))
        .with_track("b", 660.0, Duration::from_millis(700));
    let mut m = Mixer::new(MixerConfig {
        format: AudioFormat::CD,
        preload_ahead: Duration::from_millis(500),
        ..MixerConfig::default()
    });
    m.play_now(id("a"), src.open(&id("a")).unwrap()).unwrap();
    let mut buf = vec![0.0f32; 1024];
    let mut total = 0;
    let mut events = Vec::new();
    loop {
        let info = m.render(&mut buf);
        total += info.written;
        for ev in info.events() {
            if let MixerEvent::PreloadWanted { track, .. } = ev {
                if *track != id("a") {
                    events.push(ev.clone());
                    continue;
                }
                let plan = FadePolicy::default().decide(FadeContext {
                    same_album: true,
                    ..FadeContext::default()
                });
                m.preload(id("b"), src.open(&id("b")).unwrap(), plan)
                    .unwrap();
            }
            events.push(ev.clone());
        }
        if events.contains(&MixerEvent::Drained) {
            break;
        }
    }
    // Očekivano: tačno koliko oba toka imaju uzoraka, bez rupe i bez preklapanja.
    let len = |t: &str| {
        let mut s = src.open(&id(t)).unwrap();
        let mut b = vec![0.0f32; 4096];
        let mut n = 0;
        loop {
            let k = s.read(&mut b).expect("test stream read");
            if k == 0 {
                break n;
            }
            n += k;
        }
    };
    let want = len("a") + len("b");
    assert_eq!(total, want);
    assert!(events.contains(&MixerEvent::TrackStarted(id("b"))));
}

fn crossfade(
    curve: Arc<dyn duckify_mixer::CrossfadeCurve>,
) -> (Vec<f32>, Vec<(usize, MixerEvent)>) {
    let mut m = mixer(1000);
    m.play_now(id("a"), TestStream::constant(0.5, 2000).boxed())
        .unwrap();
    let plan = FadePolicy::new(Duration::from_millis(400), curve).decide(FadeContext::default());
    assert_eq!(plan.duration, Duration::from_millis(400));
    m.preload(id("b"), TestStream::constant(0.5, 1500).boxed(), plan)
        .unwrap();
    run(&mut m, 256)
}

#[test]
fn linearni_crossfade_cuva_zbir() {
    let (out, events) = crossfade(Arc::new(Linear));
    let l = left(&out);
    assert_eq!(l.len(), 2000 + 1500 - 400, "preklapanje traje 400 ms");
    assert!(
        l.iter().all(|&v| (v - 0.5).abs() < 1e-5),
        "linearni zbir je stalan"
    );
    let started = events
        .iter()
        .find(|(_, e)| *e == MixerEvent::TrackStarted(id("b")))
        .unwrap();
    let finished = events
        .iter()
        .find(|(_, e)| *e == MixerEvent::TrackFinished(id("a")))
        .unwrap();
    assert!(
        started.0 >= 1600 && started.0 <= 1600 + 256,
        "prelaz počinje 400 ms pre kraja"
    );
    assert!(finished.0 >= 2000 && finished.0 <= 2000 + 256);
}

#[test]
fn equal_power_crossfade() {
    let (out, _) = crossfade(Arc::new(EqualPower));
    let l = left(&out);
    assert_eq!(l.len(), 3100);
    // Pre i posle prelaza: pun nivo.
    assert!(l[..1600].iter().all(|&v| v == 0.5));
    assert!(l[2000..].iter().all(|&v| (v - 0.5).abs() < 1e-6));
    // Sredina prelaza: cos(π/4)+sin(π/4) = √2.
    let mid = l[1800];
    assert!(
        (mid - 0.5 * std::f32::consts::SQRT_2).abs() < 0.01,
        "sredina {mid}"
    );
    // Kriva je glatka (bez skokova).
    for w in l.windows(2) {
        assert!((w[1] - w[0]).abs() < 0.01);
    }
}

#[test]
fn kasni_preload_skracuje_prelaz() {
    let mut m = mixer(1000);
    m.play_now(id("a"), TestStream::constant(0.5, 1000).boxed())
        .unwrap();
    let mut buf = vec![0.0; 900 * 2];
    m.render(&mut buf);
    // Ostalo je 100 ms, a prelaz traži 400 ms: prelaz traje pola od toga.
    let plan = FadePlan {
        curve: Arc::new(Linear),
        duration: Duration::from_millis(400),
        ..FadePlan::gapless()
    };
    m.preload(id("b"), TestStream::constant(0.5, 500).boxed(), plan)
        .unwrap();
    let (out, _) = run(&mut m, 128);
    assert_eq!(out.len() / 2, 100 + 500 - 50);
    assert!(left(&out).iter().all(|&v| (v - 0.5).abs() < 1e-5));
}

#[test]
fn seek_prekida_prelaz_i_brise_traku_b() {
    let mut m = mixer(1000);
    m.play_now(id("a"), TestStream::counting(0.0, 2000).boxed())
        .unwrap();
    let plan = FadePlan {
        curve: Arc::new(Linear),
        duration: Duration::from_millis(400),
        ..FadePlan::gapless()
    };
    m.preload(id("b"), TestStream::counting(0.0, 2000).boxed(), plan)
        .unwrap();
    let mut buf = vec![0.0; 1700 * 2];
    let info = m.render(&mut buf);
    assert!(info
        .events()
        .any(|e| *e == MixerEvent::TrackStarted(id("b"))));
    assert_eq!(m.current(), Some(&id("b")));

    m.seek(Duration::from_millis(1000)).unwrap();
    assert_eq!(m.preloaded(), None);
    assert_eq!(m.position(), Some(Duration::from_millis(1000)));
    let mut buf = vec![0.0; 10 * 2];
    let info = m.render(&mut buf);
    let evs: Vec<_> = info.events().cloned().collect();
    assert!(evs.contains(&MixerEvent::TrackFinished(id("a"))), "{evs:?}");
    // Posle seek-a čuje se samo B, od 1000. frejma.
    assert_eq!(left(&buf)[0], 1000.0);
    assert_eq!(m.position(), Some(Duration::from_millis(1010)));
}

#[test]
fn seek_bez_pesme_je_greska() {
    let mut m = mixer(100);
    assert_eq!(
        m.seek(Duration::from_secs(1)),
        Err(MixerError::NothingPlaying)
    );
}

#[test]
fn pogresan_format_se_odbija() {
    let mut m = mixer(100);
    let mut s = TestStream::constant(0.1, 10);
    s.format = AudioFormat::new(48_000, 2);
    let err = m.play_now(id("a"), s.boxed()).unwrap_err();
    assert!(matches!(err, MixerError::FormatMismatch { .. }));
    let mut s = TestStream::constant(0.1, 10);
    s.format = AudioFormat::new(1000, 1);
    assert!(m.preload(id("b"), s.boxed(), FadePlan::gapless()).is_err());
    assert_eq!(m.preloaded(), None);
}

#[test]
fn jacina_i_rampa() {
    let mut m = Mixer::new(MixerConfig {
        format: FMT,
        preload_ahead: Duration::from_millis(100),
        volume_ramp: Duration::from_millis(10),
        initial_volume: 1.0,
        eq: Default::default(),
    });
    m.play_now(id("a"), TestStream::constant(1.0, 1000).boxed())
        .unwrap();
    m.set_volume(0.5);
    assert_eq!(m.volume(), 0.5);
    let mut buf = vec![0.0; 20 * 2];
    m.render(&mut buf);
    let l = left(&buf);
    assert!((l[0] - 0.9).abs() < 1e-6, "rampa počinje odmah: {}", l[0]);
    assert_eq!(l[4], 0.5);
    assert!(l[19] == 0.5);
}

#[test]
fn play_now_zamenjuje_sve_a_stop_prazni() {
    let mut m = mixer(100);
    m.play_now(id("a"), TestStream::counting(0.0, 1000).boxed())
        .unwrap();
    m.preload(
        id("b"),
        TestStream::counting(0.0, 1000).boxed(),
        FadePlan::gapless(),
    )
    .unwrap();
    m.play_now(id("c"), TestStream::counting(500.0, 10).boxed())
        .unwrap();
    assert_eq!(m.preloaded(), None);
    let (out, events) = run(&mut m, 100);
    assert_eq!(left(&out)[0], 500.0);
    assert_eq!(out.len(), 20);
    assert!(events
        .iter()
        .all(|(_, e)| !matches!(e, MixerEvent::TrackStarted(_))));

    m.play_now(id("d"), TestStream::counting(0.0, 1000).boxed())
        .unwrap();
    m.stop();
    assert_eq!(m.current(), None);
    assert_eq!(m.position(), None);
    let mut buf = vec![0.0; 10];
    assert_eq!(m.render(&mut buf).written, 0);
}

#[test]
fn preload_wanted_ponovo_posle_cancel() {
    let mut m = mixer(500);
    m.play_now(id("a"), TestStream::counting(0.0, 1000).boxed())
        .unwrap();
    m.preload(
        id("b"),
        TestStream::counting(0.0, 1000).boxed(),
        FadePlan::gapless(),
    )
    .unwrap();
    let mut buf = vec![0.0; 600 * 2];
    let info = m.render(&mut buf);
    assert!(info
        .events()
        .all(|e| !matches!(e, MixerEvent::PreloadWanted { .. })));
    m.cancel_preload();
    let mut buf = vec![0.0; 2];
    let info = m.render(&mut buf);
    let evs: Vec<_> = info.events().cloned().collect();
    assert_eq!(
        evs,
        vec![MixerEvent::PreloadWanted {
            track: id("a"),
            remaining: Duration::from_millis(400)
        }]
    );
}

#[test]
fn mnogo_kratkih_pesama_ne_gubi_dogadjaje() {
    // Mnogo događaja u jednom pozivu: višak se predaje u sledećim pozivima.
    let mut m = mixer(0);
    m.play_now(id("t0"), TestStream::counting(0.0, 2).boxed())
        .unwrap();
    m.preload(
        id("t1"),
        TestStream::counting(2.0, 2).boxed(),
        FadePlan::gapless(),
    )
    .unwrap();
    let mut buf = vec![0.0; 100 * 2];
    let mut all = Vec::new();
    for _ in 0..5 {
        let info = m.render(&mut buf);
        all.extend(info.events().cloned());
    }
    assert_eq!(
        all.iter()
            .filter(|e| matches!(e, MixerEvent::TrackFinished(_)))
            .count(),
        2
    );
    assert_eq!(all.iter().filter(|e| **e == MixerEvent::Drained).count(), 1);
}

#[test]
fn overlap_of_loud_tracks_does_not_clip_and_the_rest_is_untouched() {
    let mut m = mixer(0);
    m.play_now(id("a"), TestStream::constant(0.9, 2000).boxed())
        .unwrap();
    m.preload(
        id("b"),
        TestStream::constant(0.9, 2000).boxed(),
        FadePlan {
            curve: Arc::new(EqualPower),
            duration: Duration::from_millis(500),
            ..FadePlan::gapless()
        },
    )
    .unwrap();
    let mut out = vec![0.0; 3500 * 2];
    let mut at = 0;
    while at < out.len() {
        at += m.render(&mut out[at..]).written.max(2);
    }
    let peak = out.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    assert!(peak <= 1.0001, "{peak}");
    // Before the overlap, and once the level is back after it: bit for bit.
    assert!(out[..1500 * 2].iter().all(|s| *s == 0.9));
    assert!(out[2250 * 2..].iter().all(|s| *s == 0.9));
}

#[test]
fn seek_into_the_transition_still_plays_from_there() {
    let mut m = mixer(0);
    m.play_now(id("a"), TestStream::constant(0.5, 60_000).boxed())
        .unwrap();
    m.seek(Duration::from_secs(50)).unwrap();
    // Smart crossfade would have gone over 14 s before the end.
    m.preload(
        id("b"),
        TestStream::constant(0.25, 60_000).boxed(),
        FadePlan {
            curve: Arc::new(Linear),
            duration: Duration::from_secs(8),
            trim_end: Duration::from_secs(6),
            start_at: Duration::ZERO,
        },
    )
    .unwrap();
    let mut out = vec![0.0; 10_000 * 2];
    let mut at = 0;
    while at < out.len() {
        at += m.render(&mut out[at..]).written.max(2);
        if at <= 4_990 * 2 {
            assert_eq!(m.current(), Some(&id("a")));
        }
    }
    assert!(out[..4_990 * 2].iter().all(|s| *s == 0.5));
    assert_eq!(m.current(), Some(&id("b")));
}
