//! Čisto prevođenje između domenskih tipova i `souvlaki` tipova (bez OS poziva).

use duckify_domain::ports::{MediaKey, NowPlayingInfo, PlaybackStatus};
use duckify_domain::{best_image, Track};
use souvlaki::{MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, SeekDirection};
use std::time::Duration;

/// Korak premotavanja kad OS kaže samo "napred/nazad" bez iznosa.
pub const DEFAULT_SEEK_STEP: Duration = Duration::from_secs(10);

/// Najmanja širina omota koju tražimo za "Now Playing".
const COVER_MIN_WIDTH: u32 = 300;

/// Prevodi događaj iz OS-a u [`MediaKey`]. Događaji koje ne podržavamo (jačina,
/// shuffle, URI, raise, quit) daju `None`.
pub fn map_event(event: &MediaControlEvent) -> Option<MediaKey> {
    Some(match event {
        MediaControlEvent::Play => MediaKey::Play,
        MediaControlEvent::Pause => MediaKey::Pause,
        MediaControlEvent::Toggle => MediaKey::Toggle,
        MediaControlEvent::Stop => MediaKey::Stop,
        MediaControlEvent::Next => MediaKey::Next,
        MediaControlEvent::Previous => MediaKey::Previous,
        MediaControlEvent::Seek(dir) => MediaKey::SeekBy {
            forward: *dir == SeekDirection::Forward,
            by: DEFAULT_SEEK_STEP,
        },
        MediaControlEvent::SeekBy(dir, by) => MediaKey::SeekBy {
            forward: *dir == SeekDirection::Forward,
            by: *by,
        },
        MediaControlEvent::SetPosition(MediaPosition(p)) => MediaKey::SetPosition(*p),
        _ => return None,
    })
}

/// Metapodaci za OS iz domenske pesme: naslov, izvođači ("A, B"), album, omot ≥ 300 px.
pub fn now_playing_info(track: &Track) -> NowPlayingInfo {
    NowPlayingInfo {
        title: track.name.clone(),
        artist: track.artist_names(),
        album: track.album.as_ref().map(|a| a.name.clone()),
        cover_url: track
            .album
            .as_ref()
            .and_then(|a| best_image(&a.images, COVER_MIN_WIDTH))
            .map(|i| i.url.clone()),
        duration: (!track.duration.is_zero()).then_some(track.duration),
    }
}

pub(crate) fn to_metadata(info: &NowPlayingInfo) -> MediaMetadata<'_> {
    MediaMetadata {
        title: Some(info.title.as_str()),
        artist: (!info.artist.is_empty()).then_some(info.artist.as_str()),
        album: info.album.as_deref(),
        cover_url: info.cover_url.as_deref(),
        duration: info.duration,
    }
}

pub(crate) fn to_playback(status: PlaybackStatus) -> MediaPlayback {
    match status {
        PlaybackStatus::Playing { position } => MediaPlayback::Playing {
            progress: Some(MediaPosition(position)),
        },
        PlaybackStatus::Paused { position } => MediaPlayback::Paused {
            progress: Some(MediaPosition(position)),
        },
        PlaybackStatus::Stopped => MediaPlayback::Stopped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::fake_track;
    use duckify_domain::Image;

    #[test]
    fn tasteri_se_prevode() {
        assert_eq!(
            map_event(&MediaControlEvent::Toggle),
            Some(MediaKey::Toggle)
        );
        assert_eq!(map_event(&MediaControlEvent::Next), Some(MediaKey::Next));
        assert_eq!(
            map_event(&MediaControlEvent::Seek(SeekDirection::Backward)),
            Some(MediaKey::SeekBy {
                forward: false,
                by: DEFAULT_SEEK_STEP
            })
        );
        assert_eq!(
            map_event(&MediaControlEvent::SeekBy(
                SeekDirection::Forward,
                Duration::from_secs(5)
            )),
            Some(MediaKey::SeekBy {
                forward: true,
                by: Duration::from_secs(5)
            })
        );
        assert_eq!(
            map_event(&MediaControlEvent::SetPosition(MediaPosition(
                Duration::from_secs(42)
            ))),
            Some(MediaKey::SetPosition(Duration::from_secs(42)))
        );
        assert_eq!(map_event(&MediaControlEvent::SetVolume(0.5)), None);
        assert_eq!(map_event(&MediaControlEvent::Quit), None);
    }

    #[test]
    fn pesma_u_now_playing() {
        let mut t = fake_track("t1", "Pesma", "Izvođač", "Album");
        if let Some(a) = t.album.as_mut() {
            a.images = vec![
                Image {
                    url: "mala".into(),
                    width: Some(64),
                    height: Some(64),
                },
                Image {
                    url: "srednja".into(),
                    width: Some(300),
                    height: Some(300),
                },
                Image {
                    url: "velika".into(),
                    width: Some(640),
                    height: Some(640),
                },
            ];
        }
        let info = now_playing_info(&t);
        assert_eq!(info.title, "Pesma");
        assert_eq!(info.artist, "Izvođač");
        assert_eq!(info.album.as_deref(), Some("Album"));
        assert_eq!(info.cover_url.as_deref(), Some("srednja"));
        assert_eq!(info.duration, Some(Duration::from_secs(180)));
    }

    #[test]
    fn metapodaci_i_status_za_os() {
        let info = NowPlayingInfo {
            title: "A".into(),
            artist: String::new(),
            album: None,
            cover_url: None,
            duration: None,
        };
        let m = to_metadata(&info);
        assert_eq!(m.title, Some("A"));
        assert_eq!(m.artist, None);
        let pos = Duration::from_secs(3);
        assert_eq!(
            to_playback(PlaybackStatus::Paused { position: pos }),
            MediaPlayback::Paused {
                progress: Some(MediaPosition(pos))
            }
        );
        assert_eq!(to_playback(PlaybackStatus::Stopped), MediaPlayback::Stopped);
    }
}
