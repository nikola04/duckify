//! Greške portova. Sve su `Clone` da bi mogle da žive u stanju aplikacije.

use std::time::Duration;
use thiserror::Error;

/// Greška izvora zvuka (`TrackSource` / `PcmStream`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SourceError {
    #[error("track not found")]
    NotFound,
    #[error("track unavailable: {0}")]
    Unavailable(String),
    #[error("not logged in")]
    NotAuthenticated,
    #[error("access denied: {0}")]
    AccessDenied(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("decode error: {0}")]
    Decode(String),
    #[error("seek not supported")]
    SeekUnsupported,
    #[error("{0}")]
    Other(String),
}

/// Greška izlaza zvuka (`AudioSink` / `DeviceWatcher`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OutputError {
    #[error("no output device")]
    NoDevice,
    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),
    #[error("output device disappeared")]
    DeviceLost,
    #[error("output error: {0}")]
    Backend(String),
}

/// Greška kataloga / biblioteke (Web API).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CatalogError {
    #[error("not found")]
    NotFound,
    #[error("not logged in or token expired")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden,
    #[error("Spotify rate limit reached{}", wait_text(*retry_after))]
    RateLimited { retry_after: Option<Duration> },
    #[error("network error: {0}")]
    Network(String),
    #[error("server error ({status})")]
    Server { status: u16 },
    #[error("invalid response: {0}")]
    Decode(String),
    #[error("{0}")]
    Other(String),
}

/// ", try again in 18 h 42 min" (readable wait time).
fn wait_text(d: Option<Duration>) -> String {
    let Some(d) = d else {
        return ", try again a bit later".into();
    };
    let s = d.as_secs();
    let t = if s >= 3600 {
        format!("{} h {} min", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{} min", s.div_ceil(60))
    } else {
        format!("{} s", s.max(1))
    };
    format!(", try again in {t}")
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
    #[error("login cancelled")]
    Cancelled,
    /// The user pressed "Cancel" on Spotify's consent page.
    #[error("access was not allowed in the browser")]
    Denied,
    /// Nobody finished the login in the browser in time.
    #[error("login was not finished in the browser in time")]
    TimedOut,
    /// Another program (or another Duckify) holds the port the browser returns to.
    #[error("local port {0} is in use")]
    PortBusy(u16),
    /// Spotify no longer accepts the login that was in use.
    #[error("the login has expired")]
    Expired,
    #[error("invalid or expired credentials")]
    InvalidCredentials,
    #[error("a Premium account is required")]
    PremiumRequired,
    #[error("network error: {0}")]
    Network(String),
    #[error("{0}")]
    Other(String),
}

/// Greška skladišta (keš, tajne).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("invalid data: {0}")]
    Corrupt(String),
    #[error("secret store unavailable: {0}")]
    SecretsUnavailable(String),
}

/// Greška sistemskih integracija (medijski tasteri, obaveštenja).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SystemError {
    #[error("not supported on this platform")]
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
            "Spotify rate limit reached, try again in 18 h 42 min"
        );
        let e = CatalogError::RateLimited {
            retry_after: Some(Duration::from_secs(90)),
        };
        assert!(e.to_string().ends_with("in 2 min"));
    }
}
