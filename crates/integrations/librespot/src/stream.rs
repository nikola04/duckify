//! `PcmStream` nad librespot dekoderom: f64 paketi → interleaved f32.

use duckify_domain::ports::PcmStream;
use duckify_domain::{AudioFormat, SourceError};
use librespot_audio::StreamLoaderController;
use librespot_playback::decoder::{AudioDecoder, AudioPacket};
use std::time::Duration;

/// librespot uvek dekodira u 44,1 kHz stereo.
const FORMAT: AudioFormat = AudioFormat::CD;

pub(crate) struct LibrespotPcm {
    decoder: Box<dyn AudioDecoder + Send>,
    controller: StreamLoaderController,
    duration: Duration,
    quality: String,
    /// Dekodirani uzorci koji još nisu predati.
    pending: Vec<f32>,
    pending_pos: usize,
    finished: bool,
    pending_error: Option<SourceError>,
}

impl LibrespotPcm {
    pub(crate) fn new(
        decoder: Box<dyn AudioDecoder + Send>,
        controller: StreamLoaderController,
        duration: Duration,
        quality: String,
    ) -> Self {
        Self {
            decoder,
            controller,
            duration,
            quality,
            pending: Vec::new(),
            pending_pos: 0,
            finished: false,
            pending_error: None,
        }
    }

    /// Dekodira sledeći paket u `pending`. `false` znači čist kraj toka.
    fn refill(&mut self) -> Result<bool, SourceError> {
        loop {
            match self.decoder.next_packet() {
                Ok(Some((_, AudioPacket::Samples(s)))) => {
                    if s.is_empty() {
                        continue;
                    }
                    self.pending.clear();
                    self.pending.extend(s.iter().map(|&v| v as f32));
                    self.pending_pos = 0;
                    return Ok(true);
                }
                Ok(Some((_, AudioPacket::Raw(_)))) => continue,
                Ok(None) => return Ok(false),
                Err(e) => {
                    tracing::warn!(error = %e, "decode error, ending track");
                    return Err(SourceError::Decode(e.to_string()));
                }
            }
        }
    }
}

impl PcmStream for LibrespotPcm {
    fn read(&mut self, out: &mut [f32]) -> Result<usize, SourceError> {
        if let Some(error) = self.pending_error.take() {
            return Err(error);
        }
        let ch = usize::from(FORMAT.channels.get());
        let want = out.len() - out.len() % ch;
        let mut written = 0;
        while written < want && !self.finished {
            if self.pending_pos >= self.pending.len() {
                match self.refill() {
                    Ok(true) => {}
                    Ok(false) => {
                        self.finished = true;
                        break;
                    }
                    Err(error) => {
                        self.finished = true;
                        if written == 0 {
                            return Err(error);
                        }
                        self.pending_error = Some(error);
                        break;
                    }
                }
            }
            let n = (self.pending.len() - self.pending_pos).min(want - written);
            out[written..written + n]
                .copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + n]);
            self.pending_pos += n;
            written += n;
        }
        Ok(written)
    }

    fn seek(&mut self, pos: Duration) -> Result<(), SourceError> {
        self.pending.clear();
        self.pending_pos = 0;
        self.pending_error = None;
        if pos >= self.duration {
            self.finished = true;
            return Ok(());
        }
        self.controller.set_random_access_mode();
        let ms = u32::try_from(pos.as_millis()).unwrap_or(u32::MAX);
        let r = self
            .decoder
            .seek(ms)
            .map(|_| ())
            .map_err(|e| SourceError::Decode(e.to_string()));
        self.controller.set_stream_mode();
        self.finished = r.is_err();
        r
    }

    fn format(&self) -> AudioFormat {
        FORMAT
    }

    fn duration(&self) -> Option<Duration> {
        Some(self.duration)
    }

    fn quality(&self) -> Option<String> {
        Some(self.quality.clone())
    }
}
