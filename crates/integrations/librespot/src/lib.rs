//! Adapter za librespot: implementira `TrackSource` i `AuthProvider`.
//!
//! Izolacija rizika: ovo je **jedini** crate koji uvozi `librespot`. Kad Spotify
//! nešto promeni, popravka je ovde (najčešće `cargo update -p librespot-core`).
//!
//! - `token`: OAuth prijava u pregledaču i osvežavanje tokena. Refresh token se
//!   čuva samo u `SecretStore` (sistemski keyring), nikad u fajlu.
//! - `session`: jedna deljena librespot `Session` (obe trake miksera je koriste),
//!   automatski se ponovo pravi posle gubitka veze, uz eksponencijalni backoff.
//! - `source` / `stream`: pesma → dešifrovan Ogg Vorbis → Symphonia → `f32` PCM.
//! - `recommendations`: the songs Spotify itself continues with (autoplay, song radio).
//!   The Web API no longer offers recommendations to apps like this one.
//!
//! NE radi: izlaz zvuka, mešanje, Spotify Connect, Web API katalog (to je `webapi`;
//! on dobija token preko `AuthProvider::access_token`).
//!
//! Build napomena: `librespot-core` 0.8 se ne kompajlira sa `vergen` 9.1, pa je u
//! `Cargo.lock` zaključan `vergen = 9.0.6` (`cargo update -p vergen --precise 9.0.6`).
//!
//! Premium nalog je obavezan. Maksimalni kvalitet je 320 kbps Ogg Vorbis.
//!
//! Napomena o nitima: `TrackSource::open` blokira (čeka mrežu) i ne sme da se zove
//! iz tokio worker niti; plejer ga zove iz svoje loader niti.

mod auth;
mod browser;
mod config;
mod error;
mod events;
mod http;
mod recommendations;
mod session;
mod source;
mod stream;
mod subfile;
mod token;

pub use auth::LibrespotAuth;
pub use config::{Bitrate, LibrespotConfig, DEFAULT_WEB_API_CLIENT_ID};
pub use error::LibrespotError;
pub use recommendations::LibrespotRecommendations;
pub use session::SessionManager;
pub use source::LibrespotSource;

use duckify_domain::ports::SecretStore;
use std::sync::Arc;

/// Pravi deljenu sesiju i adaptere nad njom. Mora se zvati unutar tokio runtime-a.
pub fn connect(
    config: LibrespotConfig,
    secrets: Arc<dyn SecretStore>,
) -> Result<(LibrespotAuth, LibrespotSource, LibrespotRecommendations), LibrespotError> {
    let runtime = tokio::runtime::Handle::try_current().map_err(|_| LibrespotError::NoRuntime)?;
    let events = Arc::new(events::Events::default());
    let tokens = Arc::new(token::TokenManager::for_session(
        &config,
        secrets.clone(),
        events.clone(),
    ));
    let web_tokens =
        token::TokenManager::for_web_api(&config, secrets, events.clone()).map(Arc::new);
    let sessions = Arc::new(SessionManager::new(config.clone(), tokens.clone())?);
    let auth = LibrespotAuth::new(sessions.clone(), tokens, web_tokens, events);
    let recommendations = LibrespotRecommendations::new(sessions.clone());
    let source = LibrespotSource::new(sessions, config.bitrate, runtime);
    Ok((auth, source, recommendations))
}
