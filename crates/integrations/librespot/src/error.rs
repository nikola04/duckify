use thiserror::Error;

#[derive(Debug, Error)]
pub enum LibrespotError {
    #[error("must be called inside a tokio runtime")]
    NoRuntime,
    #[error("cache unavailable: {0}")]
    Cache(String),
}
