//! Measures the two sides of a transition for smart crossfade. The samples stay in
//! memory and are dropped with the track.

use duckify_domain::ports::{PcmStream, TrackSource};
use duckify_domain::{AudioFormat, SourceError, TrackId};
use duckify_mixer::smart::{Edge, Transition, INTRO, TAIL};
use std::time::Duration;

/// `next` ready to play from its first sound, and how to go over to it from
/// `previous`. `None` = no measurement, `next` is as it came. `Err` only when `next`
/// itself cannot be read.
pub(crate) fn prepare(
    source: &dyn TrackSource,
    previous: &TrackId,
    next: Box<dyn PcmStream>,
) -> Result<(Box<dyn PcmStream>, Option<Transition>), SourceError> {
    let end = match end_of(source, previous) {
        Ok(Some(end)) => end,
        Ok(None) => return Ok((next, None)),
        Err(error) => {
            tracing::debug!(track = %previous, %error, "end of the track not measured");
            return Ok((next, None));
        }
    };
    let format = next.format();
    let mut next = Prefetched::new(next, INTRO)?;
    let start = Edge::of_start(
        &next.samples,
        usize::from(format.channels.get()),
        format.sample_rate.get(),
    );
    next.skip(start.silence);
    let transition = Transition::between(end, start);
    tracing::debug!(?end, ?start, ?transition, "smart crossfade");
    Ok((Box::new(next), Some(transition)))
}

fn end_of(source: &dyn TrackSource, track: &TrackId) -> Result<Option<Edge>, SourceError> {
    let mut stream = source.open(track)?;
    let Some(duration) = stream.duration() else {
        return Ok(None);
    };
    stream.seek(duration.saturating_sub(TAIL))?;
    let format = stream.format();
    // The stream may run a little past its stated duration.
    let samples = read(stream.as_mut(), format.samples_for(TAIL * 2))?;
    // The mixer counts from the stated duration, so the measurement ends there too.
    let stated = format.samples_for(duration.min(TAIL));
    let mut end = Edge::of_end(
        &samples[..stated.min(samples.len())],
        usize::from(format.channels.get()),
        format.sample_rate.get(),
    );
    end.silence += format.duration_of(stated.saturating_sub(samples.len()));
    Ok(Some(end))
}

/// Up to `max` samples, less at the end of the track.
fn read(stream: &mut dyn PcmStream, max: usize) -> Result<Vec<f32>, SourceError> {
    let mut out = vec![0.0; max];
    let mut filled = 0;
    while filled < max {
        match stream.read(&mut out[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    out.truncate(filled);
    Ok(out)
}

/// A stream whose beginning is already decoded.
struct Prefetched {
    inner: Box<dyn PcmStream>,
    samples: Vec<f32>,
    pos: usize,
}

impl Prefetched {
    fn new(mut inner: Box<dyn PcmStream>, amount: Duration) -> Result<Self, SourceError> {
        let max = inner.format().samples_for(amount);
        let samples = read(inner.as_mut(), max)?;
        Ok(Self {
            inner,
            samples,
            pos: 0,
        })
    }

    fn skip(&mut self, amount: Duration) {
        let n = self.inner.format().samples_for(amount);
        self.pos = (self.pos + n).min(self.samples.len());
    }
}

impl PcmStream for Prefetched {
    fn read(&mut self, out: &mut [f32]) -> Result<usize, SourceError> {
        let rest = &self.samples[self.pos..];
        if !rest.is_empty() {
            let channels = usize::from(self.format().channels.get()).max(1);
            let n = rest.len().min(out.len() - out.len() % channels);
            out[..n].copy_from_slice(&rest[..n]);
            self.pos += n;
            return Ok(n);
        }
        if !self.samples.is_empty() {
            self.samples = Vec::new();
            self.pos = 0;
        }
        self.inner.read(out)
    }

    fn seek(&mut self, pos: Duration) -> Result<(), SourceError> {
        self.samples = Vec::new();
        self.pos = 0;
        self.inner.seek(pos)
    }

    fn format(&self) -> AudioFormat {
        self.inner.format()
    }

    fn duration(&self) -> Option<Duration> {
        self.inner.duration()
    }

    fn quality(&self) -> Option<String> {
        self.inner.quality()
    }
}
