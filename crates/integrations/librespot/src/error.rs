use thiserror::Error;

#[derive(Debug, Error)]
pub enum LibrespotError {
    #[error("mora se pozvati unutar tokio runtime-a")]
    NoRuntime,
    #[error("keš nije dostupan: {0}")]
    Cache(String),
}
