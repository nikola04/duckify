use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("player not started: {0}")]
    PlayerSpawn(#[from] std::io::Error),
    #[error("build() must be called inside a tokio runtime")]
    NoRuntime,
}
