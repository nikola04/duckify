//! Tanka donja traka: šta svira i kontrole.

use duckify_app::{AppState, PlaybackStatus, RepeatMode};
use duckify_components::format_duration;
use duckify_domain::{AudioQuality, QualityTier, TrackId};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlayingVm {
    pub track: Option<TrackId>,
    pub title: String,
    pub artist: String,
    pub cover_seed: String,
    pub cover_url: Option<String>,
    pub playing: bool,
    pub liked: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    /// 0..=1
    pub progress: f32,
    pub position_text: String,
    pub duration_text: String,
    pub duration: Option<Duration>,
    pub volume: f32,
    /// Kvalitet zvuka trenutne pesme (npr. „Ogg Vorbis · 320 kbps“).
    pub quality: Option<String>,
    pub error: Option<String>,
}

fn quality_text(quality: &AudioQuality) -> String {
    use duckify_i18n::{t, tf};
    match quality {
        AudioQuality::Format(f) => f.clone(),
        AudioQuality::Tier(tier) => t(match tier {
            QualityTier::Low => "player.quality_low",
            QualityTier::Normal => "player.quality_normal",
            QualityTier::High => "player.quality_high",
            QualityTier::VeryHigh => "player.quality_very_high",
        }),
        AudioQuality::Lossless { bit_depth: None } => t("player.quality_lossless"),
        AudioQuality::Lossless {
            bit_depth: Some(bits),
        } => tf(
            "player.quality_lossless_bits",
            &[("bits", &bits.to_string())],
        ),
    }
}

impl NowPlayingVm {
    pub fn from_state(s: &AppState, liked: &HashSet<TrackId>) -> Self {
        let p = &s.playback;
        let meta = s.current_track();
        // Soloist leaves out the part that overlaps with the next track when crossfade
        // is on for the account; the listener expects the length of the whole track.
        let duration = p.duration.max(meta.map(|t| t.duration));
        let progress = match duration {
            Some(d) if !d.is_zero() => (p.position.as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0),
            _ => 0.0,
        };
        let (title, artist, cover_seed) = match (meta, &p.track) {
            (Some(t), _) => (
                t.name.clone(),
                t.artist_names(),
                t.album
                    .as_ref()
                    .map_or_else(|| t.id.to_string(), |a| a.id.to_string()),
            ),
            // Metadata not here yet: an empty title instead of a bare track ID.
            (None, Some(id)) => (String::new(), String::new(), id.to_string()),
            (None, None) => (
                duckify_i18n::t("player.nothing_playing"),
                String::new(),
                String::from("duckify"),
            ),
        };
        Self {
            track: p.track.clone(),
            liked: p.track.as_ref().is_some_and(|id| liked.contains(id)),
            title,
            artist,
            cover_seed,
            cover_url: meta.and_then(|t| super::track_cover(t, super::COVER_SMALL)),
            playing: p.is_playing(),
            shuffle: p.shuffle,
            repeat: p.repeat,
            progress,
            position_text: format_duration(p.position),
            duration_text: duration.map_or_else(|| "–:––".into(), format_duration),
            duration,
            volume: p.volume.clamp(0.0, 1.0),
            quality: p.track.as_ref().and(p.quality.as_ref()).map(quality_text),
            error: match &p.status {
                PlaybackStatus::Error(e) => Some(e.clone()),
                _ => None,
            },
        }
    }

    /// Pozicija za seek iz udela 0..=1 na liniji napretka.
    pub fn seek_target(&self, fraction: f32) -> Option<Duration> {
        self.duration.map(|d| d.mul_f32(fraction.clamp(0.0, 1.0)))
    }

    pub fn has_track(&self) -> bool {
        self.track.is_some()
    }

    pub fn play_label(&self) -> String {
        duckify_i18n::t(if self.playing {
            "player.pause"
        } else {
            "player.play"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::fake_track;

    #[test]
    fn quality_has_a_text_for_every_value() {
        let lossless = |bit_depth| quality_text(&AudioQuality::Lossless { bit_depth });
        assert!(lossless(Some(24)).contains("24"));
        let mut texts = vec![lossless(None)];
        texts.extend(
            [
                QualityTier::Low,
                QualityTier::Normal,
                QualityTier::High,
                QualityTier::VeryHigh,
            ]
            .map(|t| quality_text(&AudioQuality::Tier(t))),
        );
        // A missing translation gives back its key.
        assert!(texts.iter().all(|t| !t.contains("quality_")), "{texts:?}");
    }

    #[test]
    fn idle_state() {
        let vm = NowPlayingVm::from_state(&AppState::default(), &HashSet::new());
        assert!(!vm.has_track());
        assert!(!vm.playing);
        assert_eq!(vm.progress, 0.0);
        assert_eq!(vm.seek_target(0.5), None);
    }

    #[test]
    fn playing_track_progress() {
        let mut s = AppState::default();
        let mut t = fake_track("t1", "Prva", "Izvođač", "al1");
        t.duration = Duration::from_secs(200);
        std::sync::Arc::make_mut(&mut s.tracks).insert(t.id.clone(), t.clone());
        s.playback.track = Some(t.id.clone());
        s.playback.status = PlaybackStatus::Playing;
        s.playback.position = Duration::from_secs(50);
        let liked: HashSet<_> = [t.id.clone()].into();
        let vm = NowPlayingVm::from_state(&s, &liked);
        assert_eq!(vm.title, "Prva");
        assert!(vm.liked && vm.playing);
        assert!((vm.progress - 0.25).abs() < 1e-6);
        assert_eq!(vm.position_text, "0:50");
        assert_eq!(vm.duration_text, "3:20");
        assert_eq!(vm.seek_target(0.5), Some(Duration::from_secs(100)));
        assert_eq!(vm.play_label(), duckify_i18n::t("player.pause"));
        // The player reports it without a 7 s overlap.
        s.playback.duration = Some(Duration::from_secs(193));
        let vm = NowPlayingVm::from_state(&s, &liked);
        assert_eq!(vm.duration_text, "3:20");
    }
}
