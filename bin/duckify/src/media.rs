//! Medijski tasteri i sistemski "Now Playing" (veza `MediaControls` ↔ `AppHandle`).

use duckify_app::{AppHandle, PlaybackStatus};
use duckify_domain::ports::{MediaControls, MediaKey, PlaybackStatus as OsStatus};
use duckify_media_keys::{now_playing_info, system_or_noop, SouvlakiConfig};
use std::time::{Duration, Instant};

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
    let key = if cfg!(target_os = "macos") {
        headset_key(key, &app.subscribe().borrow().playback.status)
    } else {
        key
    };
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

/// While another app uses the AirPods' microphone (a Discord call, for example), they
/// are in call mode and do not know that music plays: every press sends `Play`, never
/// `Pause`. So `Play` while a track already plays means pause.
fn headset_key(key: MediaKey, status: &PlaybackStatus) -> MediaKey {
    match (key, status) {
        (MediaKey::Play, PlaybackStatus::Playing | PlaybackStatus::Buffering) => MediaKey::Pause,
        _ => key,
    }
}

/// Skok veći od ovoga između očekivane i stvarne pozicije je premotavanje.
const POSITION_JUMP: Duration = Duration::from_secs(2);

/// Poslednje što je OS dobio. OS sam pomera poziciju dok pesma svira, pa se status
/// šalje samo kad se njegov prikaz razlikuje od stvarnog, a ne 4x u sekundi.
struct Sent {
    status: OsStatus,
    at: Instant,
}

impl Sent {
    fn is_current(&self, status: &OsStatus, now: Instant) -> bool {
        let (expected, actual) = match (&self.status, status) {
            (OsStatus::Playing { position: old }, OsStatus::Playing { position }) => {
                (*old + now.duration_since(self.at), *position)
            }
            (OsStatus::Paused { position: old }, OsStatus::Paused { position }) => {
                (*old, *position)
            }
            (OsStatus::Stopped, OsStatus::Stopped) => return true,
            _ => return false,
        };
        expected.max(actual) - expected.min(actual) < POSITION_JUMP
    }
}

async fn follow_state(app: AppHandle, mut controls: Box<dyn MediaControls>) {
    let mut rx = app.subscribe();
    // A new media session shows a paused song too, without waiting for a change.
    rx.mark_changed();
    let mut shown_track = None;
    let mut sent: Option<Sent> = None;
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
                // Nova pesma, nova pozicija.
                sent = None;
            }
        }
        let now = Instant::now();
        if !sent.as_ref().is_some_and(|s| s.is_current(&status, now)) {
            if let Err(e) = controls.set_status(status) {
                tracing::debug!(error = %e, "playback status not set");
            }
            sent = Some(Sent { status, at: now });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_from_a_headset_in_a_call_pauses_what_already_plays() {
        let key = |k, s| headset_key(k, &s);
        assert_eq!(
            key(MediaKey::Play, PlaybackStatus::Playing),
            MediaKey::Pause
        );
        assert_eq!(key(MediaKey::Play, PlaybackStatus::Paused), MediaKey::Play);
        assert_eq!(key(MediaKey::Play, PlaybackStatus::Loading), MediaKey::Play);
        assert_eq!(
            key(MediaKey::Pause, PlaybackStatus::Playing),
            MediaKey::Pause
        );
        assert_eq!(key(MediaKey::Next, PlaybackStatus::Playing), MediaKey::Next);
    }

    #[test]
    fn os_gets_a_new_position_only_after_a_jump() {
        let secs = Duration::from_secs;
        let at = Instant::now();
        let playing = |s| OsStatus::Playing { position: secs(s) };
        let sent = Sent {
            status: playing(10),
            at,
        };
        assert!(sent.is_current(&playing(15), at + secs(5)));
        assert!(!sent.is_current(&playing(60), at + secs(5)));
        assert!(!sent.is_current(&playing(0), at + secs(5)));
        assert!(!sent.is_current(&OsStatus::Paused { position: secs(15) }, at + secs(5)));

        let paused = Sent {
            status: OsStatus::Paused { position: secs(10) },
            at,
        };
        assert!(paused.is_current(&OsStatus::Paused { position: secs(10) }, at + secs(500)));
        assert!(!paused.is_current(&OsStatus::Paused { position: secs(90) }, at + secs(1)));
    }
}
