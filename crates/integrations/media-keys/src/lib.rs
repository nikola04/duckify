//! Medijski tasteri i sistemski "Now Playing" iza `MediaControls` porta.
//!
//! Odgovornost:
//! - [`SouvlakiMediaControls`]: `domain::ports::MediaControls` preko `souvlaki`
//!   (MPRIS na Linuxu, SMTC na Windows-u, Now Playing / Control Center na macOS-u).
//!   `souvlaki` objekat živi u sopstvenoj niti, pa je adapter `Send` na svim platformama.
//! - [`NoopMediaControls`]: kad OS integracija nije dostupna ili je isključena.
//! - [`now_playing_info`]: pravi [`NowPlayingInfo`] iz domenske [`Track`].
//!
//! Šta NE radi: ne zna za plejer ni stanje aplikacije. Pritiske tastera samo prevodi u
//! [`MediaKey`] i predaje callback-u iz `attach`; aplikacioni sloj ih pretvara u komande.
//!
//! # Šta Shell mora da uradi
//!
//! - **macOS**: komande sa tastera i iz Control Center-a stižu preko `MPRemoteCommandCenter`,
//!   koji ih isporučuje na **glavnu nit**. Glavna nit mora da vrti `NSApplication` run loop
//!   (GPUI to radi čim se pokrene prozor/aplikacija). Bez toga `set_metadata` radi, ali
//!   tasteri ne stižu. Prozor ne mora da bude otvoren. Zato napravi
//!   [`SouvlakiMediaControls`] *posle* pokretanja GPUI aplikacije (ili pre, ali pozovi
//!   `attach` tek kad run loop krene) i drži ga živog dok aplikacija radi.
//!   `hwnd` se ignoriše.
//! - **Windows**: SMTC traži prozor. Shell prosledi `HWND` glavnog prozora kao
//!   `SouvlakiConfig::hwnd` (vrednost pokazivača kao `usize`, npr. iz `raw-window-handle`).
//!   Bez prozora pravljenje vraća grešku; tada koristi [`NoopMediaControls`].
//! - **Linux**: ne treba ništa; servis se registruje na D-Bus kao
//!   `org.mpris.MediaPlayer2.<dbus_name>`. Ako nema session bus-a, pravljenje vraća grešku.
//!
//! Callback iz `attach` se zove iz niti OS integracije (na macOS-u glavne niti): neka samo
//! pošalje poruku (npr. `AppHandle` komandu ili kanal) i odmah se vrati.

mod convert;
mod worker;

pub use convert::{map_event, now_playing_info, DEFAULT_SEEK_STEP};
pub use worker::{SouvlakiConfig, SouvlakiMediaControls};

use duckify_domain::ports::{MediaControls, MediaKey, NowPlayingInfo, PlaybackStatus};
use duckify_domain::{SystemError, Track};

/// `MediaControls` koji ništa ne radi (platforma bez podrške, testovi, `--no-media-keys`).
#[derive(Debug, Default)]
pub struct NoopMediaControls;

impl MediaControls for NoopMediaControls {
    fn attach(&mut self, _on_key: Box<dyn Fn(MediaKey) + Send + Sync>) -> Result<(), SystemError> {
        Ok(())
    }

    fn set_metadata(&mut self, _info: &NowPlayingInfo) -> Result<(), SystemError> {
        Ok(())
    }

    fn set_status(&mut self, _status: PlaybackStatus) -> Result<(), SystemError> {
        Ok(())
    }
}

/// Pravi pravu OS integraciju, a ako ne uspe, vraća [`NoopMediaControls`] i beleži upozorenje.
pub fn system_or_noop(config: SouvlakiConfig) -> Box<dyn MediaControls> {
    match SouvlakiMediaControls::new(config) {
        Ok(c) => Box::new(c),
        Err(e) => {
            tracing::warn!(error = %e, "medijski tasteri nisu dostupni");
            Box::new(NoopMediaControls)
        }
    }
}

/// Postavi metapodatke pesme na zadati `MediaControls` (skraćenica za čest slučaj).
pub fn show_track(controls: &mut dyn MediaControls, track: &Track) -> Result<(), SystemError> {
    controls.set_metadata(&now_playing_info(track))
}
