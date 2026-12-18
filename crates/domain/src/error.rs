//! Greške portova. Sve su `Clone` da bi mogle da žive u stanju aplikacije.

use std::time::Duration;
use thiserror::Error;

/// Greška izvora zvuka (`TrackSource` / `PcmStream`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SourceError {
    #[error("pesma nije pronađena")]
    NotFound,
    #[error("pesma nije dostupna: {0}")]
    Unavailable(String),
    #[error("nije prijavljen")]
    NotAuthenticated,
    #[error("mrežna greška: {0}")]
    Network(String),
    #[error("greška dekodiranja: {0}")]
    Decode(String),
    #[error("seek nije podržan")]
    SeekUnsupported,
    #[error("{0}")]
    Other(String),
}

/// Greška izlaza zvuka (`AudioSink` / `DeviceWatcher`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OutputError {
    #[error("nema izlaznog uređaja")]
    NoDevice,
    #[error("format nije podržan: {0}")]
    UnsupportedFormat(String),
    #[error("uređaj je nestao")]
    DeviceLost,
    #[error("greška izlaza: {0}")]
    Backend(String),
}

/// Greška kataloga / biblioteke (Web API).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CatalogError {
    #[error("nije pronađeno")]
    NotFound,
    #[error("nije prijavljen ili je token istekao")]
    Unauthorized,
    #[error("zabranjeno")]
    Forbidden,
    #[error("previše zahteva (retry posle {retry_after:?})")]
    RateLimited { retry_after: Option<Duration> },
    #[error("mrežna greška: {0}")]
    Network(String),
    #[error("greška servera ({status})")]
    Server { status: u16 },
    #[error("neispravan odgovor: {0}")]
    Decode(String),
    #[error("{0}")]
    Other(String),
}

impl CatalogError {
    /// Da li ima smisla ponoviti zahtev (koristi `Retrying` dekorator).
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Network(_) | Self::Server { .. } | Self::RateLimited { .. }
        )
    }
}

/// Greška prijave.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AuthError {
    #[error("prijava je otkazana")]
    Cancelled,
    #[error("pogrešni ili istekli kredencijali")]
    InvalidCredentials,
    #[error("potreban je Premium nalog")]
    PremiumRequired,
    #[error("mrežna greška: {0}")]
    Network(String),
    #[error("{0}")]
    Other(String),
}

/// Greška skladišta (keš, tajne).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StorageError {
    #[error("I/O greška: {0}")]
    Io(String),
    #[error("neispravni podaci: {0}")]
    Corrupt(String),
    #[error("skladište tajni nije dostupno: {0}")]
    SecretsUnavailable(String),
}

/// Greška sistemskih integracija (medijski tasteri, obaveštenja).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SystemError {
    #[error("nije podržano na ovoj platformi")]
    Unsupported,
    #[error("{0}")]
    Backend(String),
}
