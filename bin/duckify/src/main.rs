//! Duckify: composition root. Jedino mesto koje zna za sve konkretne tipove.
//!
//! Za sada ima samo terminalski interfejs (faza 3) i demo backend (sinusni tonovi
//! i katalog u memoriji). Pravi backend (librespot + Web API) i GPUI dolaze kasnije.

mod cli;
mod logging;
mod media;
mod null_sink;
mod wiring;

fn main() -> anyhow::Result<()> {
    let args = wiring::Args::parse(std::env::args().skip(1))?;
    logging::init(args.verbose);
    // librespot uključuje rustls `ring`, a reqwest `aws-lc-rs`; kad su oba u
    // grafu, rustls ne može sam da izabere, pa ga biramo ovde, pre bilo kakve mreže.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tracing::info!("Duckify {}", env!("CARGO_PKG_VERSION"));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let app = wiring::build(&args)?;
        let _media = media::spawn(app.handle());
        cli::run(app.handle()).await
    })
}
