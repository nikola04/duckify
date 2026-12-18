use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("plejer nije pokrenut: {0}")]
    PlayerSpawn(#[from] std::io::Error),
    #[error("build() mora da se pozove unutar tokio runtime-a")]
    NoRuntime,
}
