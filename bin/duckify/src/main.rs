//! Duckify: composition root. Jedino mesto koje zna za sve konkretne tipove.
//!
//! Podrazumevano otvara GPUI prozor; `--cli` daje terminalski interfejs.
//! `--demo` koristi sinusne tonove i katalog u memoriji umesto Spotify-a.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
#[cfg(any(target_os = "windows", test))]
mod direct_output;
mod handover;
#[cfg(target_os = "windows")]
mod instance;
mod logging;
mod media;
#[cfg(target_os = "macos")]
mod memory;
mod null_sink;
mod proxy;
mod updates;
mod wiring;

#[cfg(not(target_os = "windows"))]
use std::time::Duration;

#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOCATOR: memory::ReturnsBigBlocks = memory::ReturnsBigBlocks;

fn main() -> anyhow::Result<()> {
    // Before the log, which the version that started this one is still writing.
    if std::env::args().nth(1).as_deref() == Some(handover::FLAG) {
        return handover::take();
    }

    #[cfg(target_os = "windows")]
    let (_instance, activation_requests) = match instance::acquire()? {
        Some(primary) => primary,
        None => return Ok(()),
    };

    let args = wiring::Args::parse(std::env::args().skip(1))?;
    logging::init(args.verbose);
    // librespot uključuje rustls `ring`, a reqwest `aws-lc-rs`; kad su oba u
    // grafu, rustls ne može sam da izabere, pa ga biramo ovde, pre bilo kakve mreže.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tracing::info!("Duckify {}", env!("CARGO_PKG_VERSION"));
    tracing::info!(
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        "runtime platform"
    );

    // Servisi rade na tokio runtime-u u pozadini; glavna nit ostaje za GPUI (macOS).
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let _guard = rt.enter();
    let (mut cfg, paths) = wiring::load_config();
    if !args.demo && !args.cli {
        wiring::note_new_user(&mut cfg, paths.as_ref());
    }
    let accent_palette = wiring::accent_palette_from_config(cfg.ui.palette);
    if let Some(lang) = cfg
        .ui
        .language
        .as_deref()
        .and_then(duckify_i18n::Lang::from_code)
    {
        duckify_i18n::set_lang(lang);
    }
    let eq = wiring::eq_control(&cfg);
    let fade = wiring::fade_control(&args, &cfg);
    let secrets = wiring::secrets();
    let proxy = std::sync::Arc::new(wiring::proxy_control(&args, secrets.clone()));
    let (app, outputs, engine) =
        wiring::build(&args, cfg, paths, &eq, &fade, secrets.clone(), &proxy)?;
    let handle = app.handle();

    if args.cli {
        let _media = media::spawn(handle.clone(), None);
        return rt.block_on(cli::run(handle));
    }

    // Medijski tasteri na macOS-u stižu tek kad GPUI pokrene run loop, pa ih
    // kačimo malo posle starta prozora.
    handle.login();
    let hooks = wiring::ui_hooks(
        &args,
        rt.handle().clone(),
        handle.clone(),
        secrets,
        outputs,
        eq,
        fade,
        accent_palette,
        engine,
        proxy,
    )?;
    #[cfg(target_os = "windows")]
    {
        let mut hooks = hooks;
        hooks.activation_requests = Some(activation_requests);
        let media_handle = handle.clone();
        let runtime = rt.handle().clone();
        // Prozor se zatvara i ponovo otvara iz tray-a: tasteri prelaze na novi, a
        // stara veza se gasi da se svaki pritisak ne bi izvršio više puta.
        let media =
            std::sync::Arc::new(tokio::sync::Mutex::new(None::<tokio::task::JoinHandle<()>>));
        hooks.window_handle_ready = Some(std::sync::Arc::new(move |hwnd| {
            let (media_handle, media) = (media_handle.clone(), media.clone());
            runtime.spawn(async move {
                let mut current = media.lock().await;
                if let Some(old) = current.take() {
                    old.abort();
                    let _ = old.await;
                }
                *current = Some(media::spawn(media_handle, Some(hwnd)));
            });
        }));
        duckify_views::run(handle, hooks);
        drop(app);
        drop(_guard);
        rt.shutdown_background();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let media_handle = handle.clone();
        rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let _media = media::spawn(media_handle, None);
            std::future::pending::<()>().await;
        });
        duckify_views::run(handle, hooks);
    }
    #[cfg(not(target_os = "windows"))]
    drop(app);
    Ok(())
}
