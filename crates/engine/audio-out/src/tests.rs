//! Testovi `AudioOutput`-a nad lažnim uređajima (bez zvučne kartice).

use crate::fake::{fake, FakeDevices, FakeWatcher};
use crate::output::{AudioOutput, OutputConfig};
use duckify_domain::ports::{AudioSink, DeviceEvent, SinkEvent};
use duckify_domain::{AudioFormat, OutputError};
use std::time::{Duration, Instant};

const CD: AudioFormat = AudioFormat::CD;

fn open_with(
    devices: &[(&str, AudioFormat)],
    config: OutputConfig,
) -> (AudioOutput, FakeDevices, FakeWatcher) {
    let (backend, ctl) = fake(devices);
    let watcher = FakeWatcher::default();
    let out = AudioOutput::with_backend(
        CD,
        config,
        Box::new(backend),
        Some(Box::new(watcher.clone())),
    )
    .expect("otvaranje");
    (out, ctl, watcher)
}

fn open(devices: &[(&str, AudioFormat)]) -> (AudioOutput, FakeDevices, FakeWatcher) {
    open_with(devices, OutputConfig::default())
}

/// Stereo "rampa": frejm i ima vrednost i u oba kanala (lako se proverava kontinuitet).
fn ramp(from: usize, frames: usize) -> Vec<f32> {
    (from..from + frames)
        .flat_map(|i| [i as f32, i as f32])
        .collect()
}

fn left(samples: &[f32]) -> Vec<f32> {
    samples.iter().step_by(2).copied().collect()
}

fn wait_event(out: &mut AudioOutput, pred: impl Fn(&SinkEvent) -> bool) -> Option<SinkEvent> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(e) = out.drain_events().into_iter().find(|e| pred(e)) {
            return Some(e);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

#[test]
fn bez_uredjaja_open_vraca_gresku() {
    let (backend, _) = fake(&[]);
    let r = AudioOutput::with_backend(CD, OutputConfig::default(), Box::new(backend), None);
    assert_eq!(r.err(), Some(OutputError::NoDevice));
}

#[test]
fn neispravan_format_se_odbija() {
    let (backend, _) = fake(&[("A", CD)]);
    let r = AudioOutput::with_backend(
        AudioFormat::new(44_100, 0),
        OutputConfig::default(),
        Box::new(backend),
        None,
    );
    assert!(matches!(r.err(), Some(OutputError::UnsupportedFormat(_))));
}

#[test]
fn passthrough_pusta_tacno_ono_sto_je_upisano() {
    let (mut out, dev, _) = open(&[("A", CD)]);
    assert_eq!(out.device_name().as_deref(), Some("A"));
    assert_eq!(out.input_format(), CD);
    let data = ramp(0, 1_000);
    assert_eq!(out.write(&data), data.len());
    assert_eq!(out.buffered(), data.len());
    assert_eq!(dev.pump(1_000), data);
    assert_eq!(out.buffered(), 0);
}

#[test]
fn bafer_postuje_zadato_trajanje() {
    let config = OutputConfig {
        buffer: Duration::from_millis(100),
        device: None,
    };
    let (mut out, _dev, _) = open_with(&[("A", CD)], config);
    let cap = CD.samples_for(Duration::from_millis(100));
    assert_eq!(out.free_space(), cap);
    let data = ramp(0, 10_000);
    assert_eq!(out.write(&data), cap);
    assert_eq!(out.free_space(), 0);
    assert_eq!(out.write(&data), 0);
}

#[test]
fn prima_samo_cele_frejmove() {
    let (mut out, _dev, _) = open(&[("A", CD)]);
    assert_eq!(out.write(&[0.1, 0.2, 0.3]), 2);
}

#[test]
fn underrun_se_javlja_jednom_po_praznjenju() {
    let (mut out, dev, _) = open(&[("A", CD)]);
    out.write(&ramp(1, 100));
    let played = dev.pump(150);
    assert_eq!(&left(&played)[..100], &left(&ramp(1, 100))[..]);
    assert!(played[200..].iter().all(|&s| s == 0.0), "ostatak je tišina");
    assert_eq!(out.drain_events(), vec![SinkEvent::Underrun]);
    dev.pump(150);
    assert!(out.drain_events().is_empty());
}

#[test]
fn pauza_pusta_tisinu_i_cuva_bafer() {
    let (mut out, dev, _) = open(&[("A", CD)]);
    out.write(&ramp(1, 100));
    out.set_paused(true);
    assert!(dev.pump(50).iter().all(|&s| s == 0.0));
    assert_eq!(out.buffered(), 200);
    out.set_paused(false);
    assert_eq!(left(&dev.pump(100)), left(&ramp(1, 100)));
    assert!(out.drain_events().is_empty());
}

#[test]
fn clear_odbacuje_nepusteno() {
    let (mut out, dev, _) = open(&[("A", CD)]);
    out.write(&ramp(1, 500));
    out.clear();
    assert_eq!(out.buffered(), 0);
    assert!(dev.pump(10).iter().all(|&s| s == 0.0));
    out.write(&ramp(7, 2));
    assert_eq!(left(&dev.pump(2)), vec![7.0, 8.0]);
}

#[test]
fn resampling_44k_na_48k_uredjaju() {
    let (mut out, dev, _) = open(&[("A", AudioFormat::new(48_000, 2))]);
    let sine: Vec<f32> = (0..44_100)
        .flat_map(|i| {
            let s = (2.0 * std::f32::consts::PI * 1_000.0 * i as f32 / 44_100.0).sin() * 0.5;
            [s, s]
        })
        .collect();
    let mut written = 0;
    let mut played = Vec::new();
    while written < sine.len() {
        written += out.write(&sine[written..]);
        played.extend(dev.pump(480));
    }
    for _ in 0..40 {
        played.extend(dev.pump(480));
    }
    let l = left(&played);
    let first = l.iter().position(|s| s.abs() > 1e-3).unwrap_or(0);
    let last = l.iter().rposition(|s| s.abs() > 1e-3).unwrap_or(0);
    let frames = last - first;
    // 1 s ulaza ≈ 1 s izlaza na 48 kHz (minus kašnjenje filtera i ostatak u resampleru).
    assert!((44_000..=48_100).contains(&frames), "{frames}");
    let crossings = l[first..last]
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    let hz = crossings as f32 / (frames as f32 / 48_000.0);
    assert!((hz - 1_000.0).abs() < 10.0, "{hz}");
}

#[test]
fn uredjaj_nestane_usred_pustanja_i_muzika_nastavlja() {
    let (mut out, dev, _) = open(&[("A", CD), ("B", CD)]);
    let data = ramp(0, 10_000);
    assert_eq!(out.write(&data), data.len());
    assert_eq!(left(&dev.pump(1_000)), left(&ramp(0, 1_000)));

    let t0 = Instant::now();
    dev.disappear();
    let ev = wait_event(&mut out, |e| matches!(e, SinkEvent::DeviceChanged { .. }));
    let elapsed = t0.elapsed();
    assert_eq!(
        ev,
        Some(SinkEvent::DeviceChanged {
            name: Some("B".into())
        })
    );
    assert!(elapsed < Duration::from_millis(100), "prelaz {elapsed:?}");
    assert_eq!(out.device_name().as_deref(), Some("B"));
    assert_eq!(dev.active().as_deref(), Some("B"));

    // Bafer je sačuvan: B nastavlja tačno od frejma 1000.
    assert_eq!(left(&dev.pump(9_000)), left(&ramp(1_000, 9_000)));
}

#[test]
fn novi_uredjaj_sa_drugim_rate_om_dobija_konvertovan_bafer() {
    let (mut out, dev, _) = open(&[("A", CD), ("B", AudioFormat::new(48_000, 2))]);
    out.write(&ramp(0, 4_410));
    dev.pump(441);
    dev.disappear();
    wait_event(&mut out, |e| matches!(e, SinkEvent::DeviceChanged { .. })).expect("prelaz");
    let l = left(&dev.pump(6_000));
    let audible = l.iter().take_while(|&&s| s != 0.0).count();
    // 3969 preostalih frejmova na 44,1 kHz ≈ 4320 na 48 kHz.
    assert!(audible.abs_diff(4_320) < 5, "{audible}");
    assert!(
        (l[0] - 441.0).abs() < 1.0,
        "nastavlja od 441, a ne od {}",
        l[0]
    );
    assert!(
        l[..audible].windows(2).all(|w| w[1] >= w[0]),
        "rampa ostaje monotona"
    );
    // Novi upisi idu kroz resampler za 48 kHz.
    assert!(out.free_space() > 0);
}

#[test]
fn ponovni_pokusaji_dok_se_uredjaj_ne_pojavi() {
    let (mut out, dev, _) = open(&[("A", CD)]);
    out.write(&ramp(0, 2_000));
    dev.disappear();
    let ev = wait_event(&mut out, |e| matches!(e, SinkEvent::Error(_)));
    assert_eq!(ev, Some(SinkEvent::Error(OutputError::NoDevice)));
    // Pisanje i dalje radi dok nema uređaja (bafer se samo puni).
    assert_eq!(out.buffered(), 4_000);

    dev.add_device("C", CD);
    let ev = wait_event(&mut out, |e| matches!(e, SinkEvent::DeviceChanged { .. }));
    assert_eq!(
        ev,
        Some(SinkEvent::DeviceChanged {
            name: Some("C".into())
        })
    );
    assert_eq!(left(&dev.pump(2_000)), left(&ramp(0, 2_000)));
}

#[test]
fn prati_promenu_podrazumevanog_uredjaja() {
    let (mut out, dev, watcher) = open(&[("A", CD), ("B", CD)]);
    dev.set_default("B");
    watcher.fire(DeviceEvent::DefaultOutputChanged);
    let ev = wait_event(&mut out, |e| matches!(e, SinkEvent::DeviceChanged { .. }));
    assert_eq!(
        ev,
        Some(SinkEvent::DeviceChanged {
            name: Some("B".into())
        })
    );

    // Isti podrazumevani: nema ponovnog otvaranja.
    let opens = dev.opens();
    watcher.fire(DeviceEvent::DefaultOutputChanged);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(dev.opens(), opens);
}

#[test]
fn izabrani_uredjaj_ignorise_promenu_podrazumevanog() {
    let config = OutputConfig {
        device: Some("B".into()),
        ..Default::default()
    };
    let (_out, dev, watcher) = open_with(&[("A", CD), ("B", CD)], config);
    assert_eq!(dev.active().as_deref(), Some("B"));
    dev.set_default("A");
    watcher.fire(DeviceEvent::DefaultOutputChanged);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(dev.opens(), 1);
    assert_eq!(dev.active().as_deref(), Some("B"));
}

#[test]
fn izabrani_uredjaj_se_vraca_kad_se_ponovo_pojavi() {
    let config = OutputConfig {
        device: Some("DAC".into()),
        ..Default::default()
    };
    let (mut out, dev, watcher) = open_with(&[("A", CD)], config);
    // DAC ne postoji: svira na podrazumevanom.
    assert_eq!(dev.active().as_deref(), Some("A"));
    dev.add_device("DAC", CD);
    watcher.fire(DeviceEvent::DevicesChanged);
    let ev = wait_event(&mut out, |e| matches!(e, SinkEvent::DeviceChanged { .. }));
    assert_eq!(
        ev,
        Some(SinkEvent::DeviceChanged {
            name: Some("DAC".into())
        })
    );
}

#[test]
fn izbor_uredjaja_otvara_samo_kad_se_nesto_menja() {
    use duckify_domain::ports::OutputSelector;
    let (mut out, dev, _watcher) = open(&[("A", CD), ("B", CD)]);
    let switch = out.device_switch();
    switch.select(None);
    switch.select(Some("A".into()));
    switch.select(Some("B".into()));
    let changed = wait_event(&mut out, |e| matches!(e, SinkEvent::DeviceChanged { .. }));
    assert_eq!(
        changed,
        Some(SinkEvent::DeviceChanged {
            name: Some("B".into())
        })
    );
    assert_eq!(dev.opens(), 2);
}

#[test]
fn povratak_na_podrazumevani_prebacuje_izlaz_i_prati_promene() {
    use duckify_domain::ports::OutputSelector;
    let config = OutputConfig {
        device: Some("B".into()),
        ..OutputConfig::default()
    };
    let (mut out, dev, watcher) = open_with(&[("A", CD), ("B", CD)], config);
    assert_eq!(dev.active().as_deref(), Some("B"));

    out.device_switch().select(None);
    wait_event(&mut out, |e| matches!(e, SinkEvent::DeviceChanged { .. })).expect("prelaz na A");
    assert_eq!(dev.active().as_deref(), Some("A"));

    dev.set_default("B");
    watcher.fire(DeviceEvent::DefaultOutputChanged);
    wait_event(&mut out, |e| matches!(e, SinkEvent::DeviceChanged { .. })).expect("prelaz na B");
    assert_eq!(dev.active().as_deref(), Some("B"));
}

#[test]
fn drop_zatvara_stream() {
    let (out, dev, _) = open(&[("A", CD)]);
    assert!(dev.active().is_some());
    drop(out);
    assert!(dev.active().is_none());
}

/// Regresija: plejer piše samo kad `free_space` kaže da ima mesta. Sa resamplerom
/// (44,1 → 48 kHz) međubafer nije smeo da drži `free_space` na nuli zauvek.
#[test]
fn resampler_ne_zaglavljuje_pisca_koji_pita_free_space() {
    let (mut out, dev, _) = open(&[("A", AudioFormat::new(48_000, 2))]);
    let chunk = vec![0.25f32; 2048];
    let mut written = 0usize;
    let mut played = 0usize;
    for _ in 0..400 {
        let mut guard = 0;
        while out.free_space() >= chunk.len() && guard < 64 {
            written += out.write(&chunk);
            guard += 1;
        }
        played += dev.pump(512).len();
    }
    // 400 × 512 frejmova na 48 kHz ≈ 4,3 s; pisac mora da prati potrošnju.
    let expected_in = 400 * 512 * 2 * 44_100 / 48_000;
    assert!(
        written > expected_in / 2,
        "upisano {written} uzoraka, očekivano ~{expected_in} (pušteno {played})"
    );
}
