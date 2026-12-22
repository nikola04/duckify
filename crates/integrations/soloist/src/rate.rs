//! Sample rate of the captured audio → rate of our output, including the small
//! difference between the clocks of the two devices.

use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

const CHUNK: usize = 256;
/// Largest correction of the rate; far below what can be heard as pitch.
const MAX_DRIFT: f64 = 0.004;

pub(crate) struct RateMatcher {
    inner: SincFixedIn<f32>,
    from: u32,
    to: u32,
    input: [Vec<f32>; 2],
    output: Vec<Vec<f32>>,
    fill: f64,
}

impl RateMatcher {
    /// Stereo.
    pub(crate) fn new(from: u32, to: u32) -> Result<Self, String> {
        let params = SincInterpolationParameters {
            sinc_len: 128,
            f_cutoff: 0.95,
            interpolation: SincInterpolationType::Cubic,
            oversampling_factor: 128,
            window: WindowFunction::BlackmanHarris2,
        };
        let ratio = f64::from(to) / f64::from(from.max(1));
        let inner = SincFixedIn::new(ratio, 1.0 + 2.0 * MAX_DRIFT, params, CHUNK, 2)
            .map_err(|e| e.to_string())?;
        let output = inner.output_buffer_allocate(true);
        Ok(Self {
            inner,
            from,
            to,
            input: [Vec::with_capacity(CHUNK), Vec::with_capacity(CHUNK)],
            output,
            fill: 0.5,
        })
    }

    pub(crate) fn matches(&self, from: u32, to: u32) -> bool {
        self.from == from && self.to == to
    }

    /// `fill` is how full the output buffer is; a half is the goal.
    pub(crate) fn steer(&mut self, fill: f32) {
        self.fill += (f64::from(fill) - self.fill) * 0.02;
        let drift = ((0.5 - self.fill) * 0.01).clamp(-MAX_DRIFT, MAX_DRIFT);
        let _ = self.inner.set_resample_ratio_relative(1.0 + drift, true);
    }

    pub(crate) fn push(&mut self, left: f32, right: f32, out: &mut Vec<f32>) {
        self.input[0].push(left);
        self.input[1].push(right);
        if self.input[0].len() < CHUNK {
            return;
        }
        match self
            .inner
            .process_into_buffer(&self.input, &mut self.output, None)
        {
            Ok((_, n)) => {
                let both = self.output[0][..n].iter().zip(&self.output[1][..n]);
                out.extend(both.flat_map(|(l, r)| [*l, *r]));
            }
            Err(e) => tracing::warn!(error = %e, "captured audio not converted"),
        }
        self.input.iter_mut().for_each(Vec::clear);
    }

    pub(crate) fn reset(&mut self) {
        self.inner.reset();
        self.input.iter_mut().for_each(Vec::clear);
        self.fill = 0.5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn converted(m: &mut RateMatcher, fill: f32) -> Vec<f32> {
        let mut out = Vec::new();
        for i in 0..48_000 {
            if i % 480 == 0 {
                m.steer(fill);
            }
            let s = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
            m.push(s, -s, &mut out);
        }
        out
    }

    #[test]
    fn converts_rate_and_keeps_level_and_channels() {
        let mut m = RateMatcher::new(48_000, 44_100).unwrap();
        let out = converted(&mut m, 0.5);
        let frames = out.len() / 2;
        assert!((43_800..=44_200).contains(&frames), "{frames}");
        let tail = &out[frames / 2 * 2..];
        let peak = tail.iter().fold(0f32, |a, s| a.max(s.abs()));
        assert!((0.49..0.51).contains(&peak), "{peak}");
        assert!(tail.chunks(2).all(|f| (f[0] + f[1]).abs() < 1e-4));
    }

    #[test]
    fn empty_buffer_makes_more_audio_and_full_makes_less() {
        let low = converted(&mut RateMatcher::new(48_000, 48_000).unwrap(), 0.0).len();
        let high = converted(&mut RateMatcher::new(48_000, 48_000).unwrap(), 1.0).len();
        assert!(low > high + 200, "{low} {high}");
    }
}
