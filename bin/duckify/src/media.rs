//! Medijski tasteri i sistemski "Now Playing" (veza `MediaControls` ↔ `AppHandle`).

use duckify_app::{AppHandle, PlaybackStatus};
use duckify_domain::ports::{MediaControls, MediaKey, PlaybackStatus as OsStatus};
use duckify_media_keys::{now_playing_info, system_or_noop, SouvlakiConfig};

/// Kači tastere na `AppHandle` i prati stanje za OS prikaz. Task živi dok radi app.
///
/// macOS: tasteri stižu samo dok glavna nit vrti `NSApplication` run loop (GPUI).
/// U terminalskom režimu radi samo "Now Playing" prikaz.
pub fn spawn(app: AppHandle, hwnd: Option<usize>) -> tokio::task::JoinHandle<()> {
    let mut controls = system_or_noop(SouvlakiConfig {
        hwnd,
        ..SouvlakiConfig::default()
    });
    let keys = app.clone();
    if let Err(e) = controls.attach(Box::new(move |k| on_key(&keys, k))) {
        tracing::warn!(error = %e, "media keys not connected");
    }
    tokio::spawn(follow_state(app, controls))
}

fn on_key(app: &AppHandle, key: MediaKey) {
    match key {
        MediaKey::Play => app.resume(),
        MediaKey::Pause => app.pause(),
        MediaKey::Toggle => app.toggle_pause(),
        MediaKey::Stop => app.stop(),
        MediaKey::Next => app.next(),
        MediaKey::Previous => app.previous(),
        MediaKey::SeekBy { forward, by } => app.seek_by(by, forward),
        MediaKey::SetPosition(p) => app.seek(p),
    }
}

async fn follow_state(app: AppHandle, mut controls: Box<dyn MediaControls>) {
    let mut rx = app.subscribe();
    let mut shown_track = None;
    let mut shown_status = None;
    while rx.changed().await.is_ok() {
        let (track, status) = {
            let s = rx.borrow_and_update();
            let pos = s.playback.position;
            let status = match s.playback.status {
                PlaybackStatus::Playing | PlaybackStatus::Buffering | PlaybackStatus::Loading => {
                    OsStatus::Playing { position: pos }
                }
                PlaybackStatus::Paused => OsStatus::Paused { position: pos },
                PlaybackStatus::Idle | PlaybackStatus::Error(_) => OsStatus::Stopped,
            };
            (s.current_track().cloned(), status)
        };
        if let Some(t) = &track {
            if shown_track.as_ref() != Some(&t.id) {
                if let Err(e) = controls.set_metadata(&now_playing_info(t)) {
                    tracing::debug!(error = %e, "now playing not set");
                }
                shown_track = Some(t.id.clone());
            }
        }
        // Pozicija se šalje samo uz promenu statusa, ne 4x u sekundi.
        let kind = std::mem::discriminant(&status);
        if shown_status != Some(kind) {
            if let Err(e) = controls.set_status(status) {
                tracing::debug!(error = %e, "playback status not set");
            }
            shown_status = Some(kind);
        }
    }
}
