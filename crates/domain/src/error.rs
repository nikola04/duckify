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
    #[error("Spotify je privremeno ograničio zahteve{}", wait_text(*retry_after))]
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

/// „, pokušaj ponovo za 18 h 42 min“ (čitljivo vreme čekanja).
fn wait_text(d: Option<Duration>) -> String {
    let Some(d) = d else {
        return ", pokušaj ponovo malo kasnije".into();
    };
    let s = d.as_secs();
    let t = if s >= 3600 {
        format!("{} h {} min", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{} min", s.div_ceil(60))
    } else {
        format!("{} s", s.max(1))
    };
    format!(", pokušaj ponovo za {t}")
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

#[cfg(test)]
mod wait_tests {
    use super::*;

    #[test]
    fn rate_limit_message_is_readable() {
        let e = CatalogError::RateLimited {
            retry_after: Some(Duration::from_secs_f64(67350.3)),
        };
        assert_eq!(
            e.to_string(),
            "Spotify je privremeno ograničio zahteve, pokušaj ponovo za 18 h 42 min"
        );
        let e = CatalogError::RateLimited {
            retry_after: Some(Duration::from_secs(90)),
        };
        assert!(e.to_string().ends_with("za 2 min"));
    }
}
