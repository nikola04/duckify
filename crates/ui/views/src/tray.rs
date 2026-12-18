//! Native playback controls in the macOS status bar and Windows system tray.

use duckify_app::AppHandle;
use gpui::{App, Global};
use tokio::sync::mpsc;

#[cfg(any(target_os = "macos", target_os = "windows"))]
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};

const PREVIOUS: &str = "duckify.previous";
const TOGGLE_PAUSE: &str = "duckify.toggle-pause";
const NEXT: &str = "duckify.next";
const TOGGLE_MUTE: &str = "duckify.toggle-mute";
const SHOW: &str = "duckify.show";
const QUIT: &str = "duckify.quit";

pub(crate) enum TrayCommand {
    Show,
    Quit,
}

/// Keeps the native tray object alive for the lifetime of the GPUI application.
#[cfg(any(target_os = "macos", target_os = "windows"))]
struct TrayState {
    _tray: TrayIcon,
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Global for TrayState {}

/// Installs the common playback menu on macOS and Windows.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn install(app: AppHandle, cx: &mut App) -> mpsc::UnboundedReceiver<TrayCommand> {
    let (commands, receiver) = mpsc::unbounded_channel();
    let show = MenuItem::with_id(SHOW, "Show Duckify", true, None);
    let previous = MenuItem::with_id(PREVIOUS, "Previous", true, None);
    let toggle_pause = MenuItem::with_id(TOGGLE_PAUSE, "Play / Pause", true, None);
    let next = MenuItem::with_id(NEXT, "Next", true, None);
    let mute = MenuItem::with_id(TOGGLE_MUTE, "Mute / Unmute", true, None);
    let quit = MenuItem::with_id(QUIT, "Quit Duckify", true, None);
    let first_separator = PredefinedMenuItem::separator();
    let second_separator = PredefinedMenuItem::separator();
    let third_separator = PredefinedMenuItem::separator();

    let menu = match Menu::with_items(&[
        &show,
        &first_separator,
        &previous,
        &toggle_pause,
        &next,
        &second_separator,
        &mute,
        &third_separator,
        &quit,
    ]) {
        Ok(menu) => menu,
        Err(error) => {
            tracing::warn!(%error, "could not create playback tray menu");
            return receiver;
        }
    };

    let commands = commands.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.as_ref() {
        PREVIOUS => app.previous(),
        TOGGLE_PAUSE => app.toggle_pause(),
        NEXT => app.next(),
        TOGGLE_MUTE => app.toggle_mute(),
        SHOW => {
            let _ = commands.send(TrayCommand::Show);
        }
        QUIT => {
            let _ = commands.send(TrayCommand::Quit);
        }
        _ => {}
    }));

    let icon = match Icon::from_rgba(icon_rgba(), 16, 16) {
        Ok(icon) => icon,
        Err(error) => {
            tracing::warn!(%error, "could not create playback tray icon");
            return receiver;
        }
    };

    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Duckify")
        .with_icon(icon)
        .with_icon_as_template(cfg!(target_os = "macos"))
        .build()
    {
        Ok(tray) => tray,
        Err(error) => {
            tracing::warn!(%error, "could not create playback tray icon");
            return receiver;
        }
    };

    cx.set_global(TrayState { _tray: tray });
    tracing::info!("playback tray icon installed");
    receiver
}

/// Small generated music-note icon so the tray feature does not need a second
/// platform-specific asset format. macOS turns it into a template icon.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn icon_rgba() -> Vec<u8> {
    let mut rgba = vec![0; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let note = (6..=11).contains(&x) && (2..=4).contains(&y)
                || (10..=12).contains(&x) && (2..=11).contains(&y)
                || (5..=10).contains(&x) && (10..=14).contains(&y) && x <= 9;
            if note {
                let offset = (y * 16 + x) * 4;
                rgba[offset..offset + 4].copy_from_slice(&[74, 222, 128, 255]);
            }
        }
    }
    rgba
}

/// No native tray backend is installed on other platforms yet.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn install(_app: AppHandle, _cx: &mut App) -> mpsc::UnboundedReceiver<TrayCommand> {
    let (_, receiver) = mpsc::unbounded_channel();
    receiver
}
