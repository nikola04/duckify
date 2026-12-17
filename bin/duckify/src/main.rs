//! Composition root: jedino mesto koje zna za sve konkretne tipove.

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();
    tracing::info!("Duckify {}", env!("CARGO_PKG_VERSION"));
    Ok(())
}
