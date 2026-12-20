//! Izvor zvuka: od ID-ja pesme do dekodiranog PCM toka.

use crate::{AudioFormat, SourceError, TrackId};
use std::time::Duration;

/// Otvara pesme kao PCM tokove. Deli se između niti (`Arc<dyn TrackSource>`).
pub trait TrackSource: Send + Sync {
    /// Otvara pesmu. Sme da blokira (mreža, dekoder); ne zove se iz real-time niti.
    fn open(&self, id: &TrackId) -> Result<Box<dyn PcmStream>, SourceError>;
}

/// Dekodiran tok interleaved `f32` uzoraka.
pub trait PcmStream: Send {
    /// Upisuje do `out.len()` uzoraka i vraća broj upisanih (uvek ceo broj frejmova).
    /// `Ok(0)` znači kraj pesme. Greška prekida reprodukciju te pesme. Sme da blokira
    /// dok čeka podatke.
    fn read(&mut self, out: &mut [f32]) -> Result<usize, SourceError>;

    /// Pomera poziciju. Pozicija veća od trajanja znači kraj.
    fn seek(&mut self, pos: Duration) -> Result<(), SourceError>;

    /// Format toka; ne menja se tokom života toka.
    fn format(&self) -> AudioFormat;

    /// Ukupno trajanje, ako je poznato.
    fn duration(&self) -> Option<Duration>;

    /// Opis kvaliteta izvora za prikaz (npr. „Ogg Vorbis · 320 kbps“).
    fn quality(&self) -> Option<String> {
        None
    }
}

impl<T: TrackSource + ?Sized> TrackSource for std::sync::Arc<T> {
    fn open(&self, id: &TrackId) -> Result<Box<dyn PcmStream>, SourceError> {
        (**self).open(id)
    }
}
