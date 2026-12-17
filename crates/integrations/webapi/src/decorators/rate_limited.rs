//! `RateLimited<T>`: poštuje 429 i `Retry-After`.
//!
//! Posle 429 svi zahtevi kroz ovaj dekorator čekaju dok blokada ne prođe
//! (ne samo onaj koji je dobio 429), pa se zahtev ponovi. Ako servis traži
//! čekanje duže od `max_wait`, greška se odmah vraća pozivaocu, a novi zahtevi
//! do isteka blokade ne idu na mrežu.

use super::delegate_ports;
use duckify_domain::CatalogError;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitConfig {
    /// Koliko puta se zahtev ponavlja posle 429.
    pub max_retries: u32,
    /// Čekanje kad servis ne pošalje `Retry-After`.
    pub default_wait: Duration,
    /// Najduže čekanje koje ima smisla u UI-ju; preko toga greška ide gore.
    pub max_wait: Duration,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            default_wait: Duration::from_secs(1),
            max_wait: Duration::from_secs(30),
        }
    }
}

pub struct RateLimited<T> {
    inner: T,
    config: RateLimitConfig,
    blocked_until: Mutex<Option<Instant>>,
}

impl<T> RateLimited<T> {
    pub fn new(inner: T) -> Self {
        Self::with_config(inner, RateLimitConfig::default())
    }

    pub fn with_config(inner: T, config: RateLimitConfig) -> Self {
        Self {
            inner,
            config,
            blocked_until: Mutex::new(None),
        }
    }

    pub fn inner(&self) -> &T {
        &self.inner
    }

    /// Preostalo vreme blokade, ako postoji.
    fn remaining(&self) -> Option<Duration> {
        let now = Instant::now();
        let guard = self.blocked_until.lock().unwrap_or_else(|p| p.into_inner());
        guard.and_then(|until| until.checked_duration_since(now).filter(|d| !d.is_zero()))
    }

    fn block_for(&self, wait: Duration) {
        let until = Instant::now() + wait;
        let mut guard = self.blocked_until.lock().unwrap_or_else(|p| p.into_inner());
        match *guard {
            Some(cur) if cur >= until => {}
            _ => *guard = Some(until),
        }
    }

    async fn run<R, F, Fut>(&self, _idempotent: bool, f: F) -> Result<R, CatalogError>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Result<R, CatalogError>>,
    {
        // 429 znači da zahtev nije obrađen, pa je ponavljanje bezbedno i za izmene.
        let mut retries = 0;
        loop {
            if let Some(left) = self.remaining() {
                if left > self.config.max_wait {
                    return Err(CatalogError::RateLimited {
                        retry_after: Some(left),
                    });
                }
                tokio::time::sleep(left).await;
            }
            match f().await {
                Err(CatalogError::RateLimited { retry_after }) => {
                    let wait = retry_after.unwrap_or(self.config.default_wait);
                    self.block_for(wait);
                    if retries >= self.config.max_retries || wait > self.config.max_wait {
                        return Err(CatalogError::RateLimited { retry_after });
                    }
                    tracing::warn!(?wait, "web api: 429, čekam");
                    retries += 1;
                }
                r => return r,
            }
        }
    }
}

delegate_ports!(RateLimited);
