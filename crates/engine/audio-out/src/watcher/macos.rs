//! macOS: CoreAudio listener za promenu podrazumevanog izlaza i liste uređaja.
//!
//! Koristi `AudioObjectAddPropertyListener` na sistemskom objektu. CoreAudio
//! zove listener iz svoje niti čim korisnik promeni izlaz (Bluetooth slušalice,
//! AirPlay, USB DAC), bez prozivanja.
//!
//! FFI deklaracije su pisane ručno (samo dve funkcije), da ne bi trebao bindgen.

// FFI ka CoreAudio-u je jedino mesto u crate-u sa `unsafe`.
#![allow(unsafe_code)]

use duckify_domain::ports::{DeviceEvent, DeviceWatcher};
use duckify_domain::OutputError;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};

type AudioObjectId = u32;
type OsStatus = i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct PropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

type ListenerProc =
    unsafe extern "C" fn(AudioObjectId, u32, *const PropertyAddress, *mut c_void) -> OsStatus;

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectAddPropertyListener(
        object: AudioObjectId,
        address: *const PropertyAddress,
        listener: ListenerProc,
        client: *mut c_void,
    ) -> OsStatus;

    fn AudioObjectRemovePropertyListener(
        object: AudioObjectId,
        address: *const PropertyAddress,
        listener: ListenerProc,
        client: *mut c_void,
    ) -> OsStatus;
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    (s[0] as u32) << 24 | (s[1] as u32) << 16 | (s[2] as u32) << 8 | s[3] as u32
}

const SYSTEM_OBJECT: AudioObjectId = 1; // kAudioObjectSystemObject
const DEFAULT_OUTPUT: u32 = fourcc(b"dOut"); // kAudioHardwarePropertyDefaultOutputDevice
const DEVICES: u32 = fourcc(b"dev#"); // kAudioHardwarePropertyDevices
const SCOPE_GLOBAL: u32 = fourcc(b"glob"); // kAudioObjectPropertyScopeGlobal
const ELEMENT_MAIN: u32 = 0; // kAudioObjectPropertyElementMain

const WATCHED: [PropertyAddress; 2] = [
    PropertyAddress {
        selector: DEFAULT_OUTPUT,
        scope: SCOPE_GLOBAL,
        element: ELEMENT_MAIN,
    },
    PropertyAddress {
        selector: DEVICES,
        scope: SCOPE_GLOBAL,
        element: ELEMENT_MAIN,
    },
];

struct Inner {
    active: AtomicBool,
    on_event: Box<dyn Fn(DeviceEvent) + Send + Sync>,
}

unsafe extern "C" fn listener(
    _object: AudioObjectId,
    count: u32,
    addresses: *const PropertyAddress,
    client: *mut c_void,
) -> OsStatus {
    if client.is_null() || addresses.is_null() {
        return 0;
    }
    // SAFETY: `client` je `&'static Inner` koji smo sami registrovali (nikad se ne oslobađa).
    let inner = unsafe { &*(client as *const Inner) };
    if !inner.active.load(Ordering::Acquire) {
        return 0;
    }
    // SAFETY: CoreAudio garantuje `count` validnih adresa.
    let addresses = unsafe { std::slice::from_raw_parts(addresses, count as usize) };
    // Panika ne sme da pređe FFI granicu.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        for a in addresses {
            match a.selector {
                DEFAULT_OUTPUT => (inner.on_event)(DeviceEvent::DefaultOutputChanged),
                DEVICES => (inner.on_event)(DeviceEvent::DevicesChanged),
                _ => {}
            }
        }
    }));
    0
}

/// Watcher nad CoreAudio sistemskim objektom.
#[derive(Default)]
pub struct CoreAudioWatcher {
    /// Namerno "procureli" (`Box::leak`) mali objekat: CoreAudio može da pozove
    /// listener i neposredno posle uklanjanja, pa se memorija nikad ne oslobađa.
    /// Jedan po watcher-u, nekoliko desetina bajtova.
    inner: Option<&'static Inner>,
}

impl CoreAudioWatcher {
    pub fn new() -> Self {
        Self::default()
    }

    fn client(inner: &'static Inner) -> *mut c_void {
        inner as *const Inner as *mut c_void
    }
}

impl DeviceWatcher for CoreAudioWatcher {
    fn start(
        &mut self,
        on_event: Box<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), OutputError> {
        if self.inner.is_some() {
            return Ok(());
        }
        let inner: &'static Inner = Box::leak(Box::new(Inner {
            active: AtomicBool::new(true),
            on_event,
        }));
        for (i, address) in WATCHED.iter().enumerate() {
            // SAFETY: adresa i listener su validni; `client` živi zauvek.
            let status = unsafe {
                AudioObjectAddPropertyListener(
                    SYSTEM_OBJECT,
                    address,
                    listener,
                    Self::client(inner),
                )
            };
            if status != 0 {
                inner.active.store(false, Ordering::Release);
                for registered in &WATCHED[..i] {
                    // SAFETY: uklanjamo ono što smo upravo registrovali.
                    unsafe {
                        AudioObjectRemovePropertyListener(
                            SYSTEM_OBJECT,
                            registered,
                            listener,
                            Self::client(inner),
                        );
                    }
                }
                return Err(OutputError::Backend(format!(
                    "CoreAudio listener nije registrovan (status {status})"
                )));
            }
        }
        self.inner = Some(inner);
        Ok(())
    }

    fn stop(&mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };
        inner.active.store(false, Ordering::Release);
        for address in &WATCHED {
            // SAFETY: isti parametri kao pri registraciji.
            unsafe {
                AudioObjectRemovePropertyListener(
                    SYSTEM_OBJECT,
                    address,
                    listener,
                    Self::client(inner),
                );
            }
        }
    }
}

impl Drop for CoreAudioWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}
