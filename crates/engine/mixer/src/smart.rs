//! Smart crossfade: when and how long two tracks overlap, from how loud the end of
//! one and the start of the other are.
//!
//! Silence at both edges is left out. A track that fades out by itself overlaps for
//! as long as it fades; one that ends abruptly only briefly. Tempo is not matched.
//!
//! Works on samples already in memory and keeps only a few numbers.

use std::time::Duration;

/// How much of the end of a track is worth measuring.
pub const TAIL: Duration = Duration::from_secs(24);
/// How much of the start of a track is worth measuring.
pub const INTRO: Duration = Duration::from_secs(12);
/// Longest overlap smart crossfade chooses.
pub const MAX_OVERLAP: Duration = Duration::from_secs(10);
const MIN_OVERLAP: Duration = Duration::from_millis(1500);
/// A slow start alone does not make the overlap longer than this.
const MAX_FOR_INTRO: Duration = Duration::from_secs(6);

/// Loudness is measured over windows of this length.
const WINDOW: Duration = Duration::from_millis(50);
/// Quieter than this (RMS, -50 dBFS) is silence.
const SILENCE: f32 = 0.003_162;
/// A window this far below the loud part (-10 dB) is no longer "full level".
const FULL_LEVEL: f32 = 0.316_2;

/// How one end of a track sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edge {
    /// Silence at the very edge.
    pub silence: Duration,
    /// Between that silence and the nearest part at full level.
    pub slope: Duration,
}

impl Edge {
    /// `samples` (interleaved) are the last part of a track.
    pub fn of_end(samples: &[f32], channels: usize, sample_rate: u32) -> Self {
        let mut levels = levels(samples, channels, sample_rate);
        levels.reverse();
        Self::from_edge(&levels)
    }

    /// `samples` (interleaved) are the first part of a track.
    pub fn of_start(samples: &[f32], channels: usize, sample_rate: u32) -> Self {
        Self::from_edge(&levels(samples, channels, sample_rate))
    }

    /// `levels` start at the edge.
    fn from_edge(levels: &[f32]) -> Self {
        let Some(first) = levels.iter().position(|l| *l > SILENCE) else {
            // All silent: nothing says where the music is, so nothing is left out.
            return Self::default();
        };
        let mut sorted = levels.to_vec();
        sorted.sort_by(f32::total_cmp);
        // Not the maximum: a single hit is not the level of the music.
        let loud = sorted[(sorted.len() - 1) * 9 / 10];
        let full = levels[first..]
            .iter()
            .position(|l| *l >= loud * FULL_LEVEL)
            .unwrap_or(0);
        Self {
            silence: WINDOW * first as u32,
            slope: WINDOW * full as u32,
        }
    }
}

/// RMS of each window.
fn levels(samples: &[f32], channels: usize, sample_rate: u32) -> Vec<f32> {
    let window = (sample_rate as usize * WINDOW.as_millis() as usize / 1000).max(1);
    samples
        .chunks_exact(window * channels.max(1))
        .map(|w| (w.iter().map(|s| s * s).sum::<f32>() / w.len() as f32).sqrt())
        .collect()
}

/// Transition fitted to two tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transition {
    pub overlap: Duration,
    /// Left out at the end of the first track.
    pub trim_end: Duration,
    /// Left out at the start of the second track.
    pub skip_start: Duration,
}

impl Transition {
    pub fn between(end: Edge, start: Edge) -> Self {
        let overlap = end.slope.max(start.slope.min(MAX_FOR_INTRO));
        Self {
            overlap: overlap.clamp(MIN_OVERLAP, MAX_OVERLAP),
            trim_end: end.silence,
            skip_start: start.silence,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 8000;

    /// Mono tone whose amplitude is given for every second (linear in between).
    fn tone(points: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        for pair in points.windows(2) {
            for i in 0..RATE {
                let k = i as f32 / RATE as f32;
                let amp = pair[0] + (pair[1] - pair[0]) * k;
                out.push(amp * (i as f32 * 0.4).sin());
            }
        }
        out
    }

    fn close(a: Duration, b: f32) -> bool {
        (a.as_secs_f32() - b).abs() < 0.15
    }

    #[test]
    fn abrupt_end_is_short_and_its_silence_is_left_out() {
        let mut s = tone(&[0.5; 9]);
        s.extend(vec![0.0; RATE as usize * 3]);
        let end = Edge::of_end(&s, 1, RATE);
        assert!(close(end.silence, 3.0), "{end:?}");
        assert!(close(end.slope, 0.0), "{end:?}");
        let t = Transition::between(end, Edge::default());
        assert_eq!(t.overlap, MIN_OVERLAP);
        assert_eq!(t.trim_end, end.silence);
    }

    #[test]
    fn fade_out_overlaps_for_as_long_as_it_lasts() {
        let mut points = vec![0.5; 14];
        points.extend([0.4, 0.3, 0.2, 0.1, 0.05, 0.03, 0.02, 0.01]);
        let end = Edge::of_end(&tone(&points), 1, RATE);
        assert!(end.slope > Duration::from_secs(3), "{end:?}");
        let t = Transition::between(end, Edge::default());
        assert!(t.overlap > Duration::from_secs(3) && t.overlap <= MAX_OVERLAP);
    }

    #[test]
    fn start_silence_and_slow_intro() {
        let mut s = vec![0.0; RATE as usize * 2];
        s.extend(tone(&[0.01, 0.02, 0.03, 0.05, 0.5, 0.5, 0.5, 0.5]));
        let start = Edge::of_start(&s, 1, RATE);
        assert!(close(start.silence, 2.0), "{start:?}");
        assert!(start.slope > Duration::from_secs(2), "{start:?}");
        assert_eq!(
            Transition::between(Edge::default(), start).overlap,
            start.slope
        );
    }

    #[test]
    fn silence_or_nothing_leaves_everything_in() {
        assert_eq!(Edge::of_end(&[], 2, RATE), Edge::default());
        assert_eq!(
            Edge::of_start(&vec![0.0; RATE as usize], 1, RATE),
            Edge::default()
        );
    }
}
