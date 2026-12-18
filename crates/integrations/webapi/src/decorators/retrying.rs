//! `Retrying<T>`: ponavlja zahteve posle prolaznih grešaka (mreža, 5xx) sa
//! eksponencijalnim čekanjem.
//!
//! NE radi: 429. To je posao `RateLimited`-a, koji stoji spolja i poštuje
//! `Retry-After`; ovde se `RateLimited` greška odmah prosleđuje.
//! Neidempotentne izmene (dodavanje u plejlistu) se ne ponavljaju.

use super::delegate_ports;
use duckify_domain::CatalogError;
use std::future::Future;
use std::time::Duration;

/// Koliko puta i koliko dugo se čeka.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Ukupan broj pokušaja, uključujući prvi (najmanje 1).
    pub max_attempts: u32,
    /// Čekanje pre drugog pokušaja; posle se duplira.
    pub base_delay: Duration,
    /// Gornja granica jednog čekanja.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(250),
            max_delay: Duration::from_secs(4),
        }
    }
}

pub struct Retrying<T> {
    inner: T,
    policy: RetryPolicy,
}

impl<T> Retrying<T> {
    pub fn new(inner: T) -> Self {
        Self::with_policy(inner, RetryPolicy::default())
    }

    pub fn with_policy(inner: T, policy: RetryPolicy) -> Self {
        Self { inner, policy }
    }

    pub fn inner(&self) -> &T {
        &self.inner
    }

    async fn run<R, F, Fut>(&self, idempotent: bool, f: F) -> Result<R, CatalogError>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Result<R, CatalogError>>,
    {
        let max = if idempotent {
            self.policy.max_attempts.max(1)
        } else {
            1
        };
        let mut delay = self.policy.base_delay;
        let mut attempt = 1;
        loop {
            match f().await {
                Err(e) if attempt < max && should_retry(&e) => {
                    tracing::warn!(attempt, error = %e, ?delay, "web api: retrying request");
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(self.policy.max_delay);
                    attempt += 1;
                }
                r => return r,
            }
        }
    }
}

fn should_retry(e: &CatalogError) -> bool {
    e.is_retryable() && !matches!(e, CatalogError::RateLimited { .. })
}

delegate_ports!(Retrying);
