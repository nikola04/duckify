//! Ekrani (MVVM): view modeli + prikaz, nad Zed-ovim GPUI-jem.
//!
//! - `vm`: čiste projekcije `AppState` → podaci za crtanje (testiraju se bez prozora).
//! - `ShellVm`: GPUI Entity sa jednim most taskom koji sluša `watch::Receiver<AppState>`.
//! - `ui`: prikazi koji samo crtaju i zovu `AppHandle` / `ShellVm`.
//!
//! Javni ulaz je [`run`]. Jedan deljeni UI sa platformskim razlikama iz `duckify-theme`
//! (macOS semafor i prozirna traka; Windows naslovna traka sa dugmadima desno, Mica,
//! Segoe UI, Ctrl prečice).
//!
//! NE radi: ne sastavlja aplikaciju, ne bira adaptere i ne pokreće tokio runtime
//! (to radi `bin/duckify`). Ne menja stanje mimo `AppHandle`.

mod shell_vm;
mod tray;
mod ui;
pub mod vm;

pub use shell_vm::{ShellVm, SEEK_STEP};
pub use ui::shell::{bind_keys, Shell};

use duckify_app::AppHandle;
pub use duckify_components::Covers;
use duckify_components::IconAssets;
use duckify_theme::{Appearance, Metrics, Platform, PlatformChrome, Theme};
use gpui::{
    point, px, size, App, AppContext, Bounds, TaskExt, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowOptions,
};
use tokio::sync::mpsc;

/// Ono što UI dobija od sastavljača aplikacije (`bin/duckify`).
#[derive(Default)]
pub struct Hooks {
    /// Izvor omota i kanal koji javlja da je nova slika stigla (prozor se tada
    /// ponovo iscrta). Bez njega se crtaju samo gradijenti.
    pub covers: Option<(Covers, mpsc::UnboundedReceiver<()>)>,
    /// Pamti izabrani jezik (npr. u `config.toml`).
    pub save_language: Option<std::sync::Arc<dyn Fn(duckify_i18n::Lang) + Send + Sync>>,
    /// Folder sa kešom (prikazuje se u podešavanjima).
    pub cache_dir: Option<std::path::PathBuf>,
    /// Briše keš (liste, slike); vraća poruku o grešci ako ne uspe.
    pub clear_cache: Option<std::sync::Arc<dyn Fn() -> Result<(), String> + Send + Sync>>,
    /// Local output device picker (headphones, speakers...).
    pub outputs: Option<std::sync::Arc<dyn duckify_domain::ports::OutputSelector>>,
}

impl gpui::Global for Hooks {}

/// Početna veličina prozora.
const WINDOW_SIZE: (f32, f32) = (1280., 820.);
const WINDOW_MIN: (f32, f32) = (880., 560.);

/// Pokreće GPUI aplikaciju i otvara glavni prozor. Na macOS-u aplikacija ostaje
/// aktivna i kada se poslednji prozor zatvori, pa playback može da nastavi u pozadini.
///
/// Mora se zvati na glavnoj niti (macOS to zahteva), dok tokio runtime sa servisima
/// aplikacije radi u pozadinskim nitima (`AppBuilder::build` u `rt.block_on`/`enter`).
///
/// `hooks`: veze ka ostatku aplikacije koje UI sam ne zna (omoti, čuvanje
/// podešavanja, keš na disku).
pub fn run(app: AppHandle, mut hooks: Hooks) {
    let covers = hooks.covers.take();
    let application = gpui_platform::application().with_assets(IconAssets);
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let application = application.with_quit_mode(gpui::QuitMode::Explicit);
    #[cfg(target_os = "macos")]
    {
        let reopen_app = app.clone();
        application.on_reopen(move |cx| {
            if cx.windows().is_empty() {
                open_main_window(reopen_app.clone(), cx);
            }
            cx.activate(true);
        });
    }
    application.run(move |cx: &mut App| {
        Theme::for_current_platform(Appearance::Dark).install(cx);
        cx.set_global(hooks);
        if let Some((covers, mut ready)) = covers {
            cx.set_global(covers);
            cx.spawn(async move |cx| {
                while ready.recv().await.is_some() {
                    // Više slika stiže odjednom: jedno crtanje za sve, najviše 10 puta u sekundi.
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                    while ready.try_recv().is_ok() {}
                    cx.update(|cx| cx.refresh_windows());
                }
            })
            .detach();
        }
        bind_keys(cx);
        let tray_commands = tray::install(app.clone(), cx);
        let tray_app = app.clone();
        cx.spawn(async move |cx| {
            let mut tray_commands = tray_commands;
            while let Some(command) = tray_commands.recv().await {
                match command {
                    tray::TrayCommand::Show => {
                        cx.update(|cx| {
                            if cx.windows().is_empty() {
                                open_main_window(tray_app.clone(), cx);
                            }
                            cx.activate(true);
                        });
                    }
                    tray::TrayCommand::Quit => {
                        cx.update(|cx| cx.quit());
                        break;
                    }
                }
            }
        })
        .detach();
        open_main_window(app.clone(), cx);
        cx.activate(true);
    });
}

/// Opens the main window without owning the player lifetime. On macOS the
/// process remains alive after the last window closes, and `on_reopen` calls
/// this again when the Dock icon is activated.
fn open_main_window(app: AppHandle, cx: &mut App) {
    let options = window_options(Platform::current(), cx);
    cx.open_window(options, move |window, cx| {
        let vm = cx.new(|cx| ShellVm::new(app, cx));
        cx.new(|cx| Shell::new(vm, window, cx))
    })
    .detach_and_log_err(cx);
}

/// Opcije prozora po platformi.
pub fn window_options(platform: Platform, cx: &App) -> WindowOptions {
    let m = Metrics::for_platform(platform);
    let bounds = Bounds::centered(None, size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), cx);
    let titlebar = match m.chrome {
        PlatformChrome::MacTrafficLights => Some(TitlebarOptions {
            title: Some("Duckify".into()),
            appears_transparent: true,
            // Semafor vertikalno centriran u traci od 52 px.
            traffic_light_position: Some(point(px(18.), (m.titlebar_height - px(12.)) / 2.)),
        }),
        PlatformChrome::WindowsCaption => Some(TitlebarOptions {
            title: Some("Duckify".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        PlatformChrome::System => Some(TitlebarOptions {
            title: Some("Duckify".into()),
            ..Default::default()
        }),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar,
        window_min_size: Some(size(px(WINDOW_MIN.0), px(WINDOW_MIN.1))),
        window_background: match m.chrome {
            PlatformChrome::WindowsCaption => WindowBackgroundAppearance::MicaBackdrop,
            _ => WindowBackgroundAppearance::Opaque,
        },
        app_id: Some("duckify".into()),
        ..Default::default()
    }
}
