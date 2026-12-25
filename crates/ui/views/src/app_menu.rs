//! The menu bar on macOS. GPUI draws none on Windows, where the same things are in the window,
//! on shortcuts and in the tray.

// Elsewhere it is built only for its tests.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::ui::{
    in_main_window, FocusSearch, GoBack, GoForward, NextTrack, OpenSaved, OpenSettings,
    PreviousTrack, Quit, ToggleMiniPlayer, REPOSITORY,
};
use crate::vm::Route;
use crate::Hooks;
use duckify_app::AppHandle;
use duckify_components::{Copy, Cut, Paste, SelectAll};
use duckify_i18n::t;
use gpui::{actions, App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, Window};

actions!(
    duckify_menu,
    [
        About,
        CheckForUpdates,
        Hide,
        HideOthers,
        ShowAll,
        CloseWindow,
        Minimize,
        Zoom,
        // Not `TogglePlayback`: the menu would show and take its shortcut, the bare Space.
        PlayPause,
        OpenRepository,
        ReportIssue,
    ]
);

/// Sets the menu, its shortcuts and what its items do. Call after the other shortcuts are
/// bound, because the menu shows them.
pub fn install(app: AppHandle, cx: &mut App) {
    cx.bind_keys(key_bindings());

    let about = app.clone();
    cx.on_action(move |_: &About, cx| {
        in_main_window(about.clone(), cx, |shell, _, cx| shell.show_about(cx));
    });
    let updates = app.clone();
    cx.on_action(move |_: &CheckForUpdates, cx| {
        if let Some(updates) = cx.try_global::<Hooks>().and_then(|h| h.updates.clone()) {
            updates.check();
        }
        // The answer is shown in Settings.
        in_main_window(updates.clone(), cx, |shell, _, cx| {
            shell.navigate(Route::Settings, cx)
        });
    });
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &CloseWindow, cx| in_active_window(cx, |w| w.remove_window()));
    cx.on_action(|_: &Minimize, cx| in_active_window(cx, |w| w.minimize_window()));
    cx.on_action(|_: &Zoom, cx| in_active_window(cx, |w| w.zoom_window()));
    cx.on_action(|_: &OpenRepository, cx| cx.open_url(REPOSITORY));
    cx.on_action(|_: &ReportIssue, cx| cx.open_url(&format!("{REPOSITORY}/issues")));
    // The music may play on without a window; with one, the window answers first.
    let play = app.clone();
    cx.on_action(move |_: &PlayPause, _| play.toggle_pause());
    let next = app.clone();
    cx.on_action(move |_: &NextTrack, _| next.next());
    cx.on_action(move |_: &PreviousTrack, _| app.previous());

    refresh(cx);
}

/// Builds the menu again, for a new language.
pub fn refresh(cx: &App) {
    let updates = cx
        .try_global::<Hooks>()
        .is_some_and(|h| h.updates.is_some());
    cx.set_menus(menus(updates));
}

fn key_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]
}

/// A window that is handling the shortcut can be changed only once it is done with it.
fn in_active_window(cx: &mut App, f: impl FnOnce(&mut Window) + 'static) {
    cx.defer(|cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| f(window));
        }
    });
}

fn menus(updates: bool) -> Vec<Menu> {
    let mut app = vec![MenuItem::action(t("menubar.about"), About)];
    if updates {
        app.push(MenuItem::action(
            t("menubar.check_for_updates"),
            CheckForUpdates,
        ));
    }
    app.extend([
        MenuItem::separator(),
        MenuItem::action(t("menubar.settings"), OpenSettings),
        MenuItem::separator(),
        MenuItem::os_submenu(t("menubar.services"), SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action(t("menubar.hide"), Hide),
        MenuItem::action(t("menubar.hide_others"), HideOthers),
        MenuItem::action(t("menubar.show_all"), ShowAll),
        MenuItem::separator(),
        MenuItem::action(t("menubar.quit"), Quit),
    ]);
    vec![
        Menu::new("Duckify").items(app),
        Menu::new(t("menubar.file"))
            .items([MenuItem::action(t("menubar.close_window"), CloseWindow)]),
        Menu::new(t("menubar.edit")).items([
            MenuItem::os_action(t("menubar.cut"), Cut, OsAction::Cut),
            MenuItem::os_action(t("menubar.copy"), Copy, OsAction::Copy),
            MenuItem::os_action(t("menubar.paste"), Paste, OsAction::Paste),
            MenuItem::os_action(t("menubar.select_all"), SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(t("menubar.search"), FocusSearch),
        ]),
        Menu::new(t("menubar.view")).items([
            MenuItem::action(t("menubar.back"), GoBack),
            MenuItem::action(t("menubar.forward"), GoForward),
            MenuItem::separator(),
            MenuItem::action(t("menubar.liked_songs"), OpenSaved),
        ]),
        Menu::new(t("menubar.playback")).items([
            MenuItem::action(t("menubar.play_pause"), PlayPause),
            MenuItem::action(t("menubar.next"), NextTrack),
            MenuItem::action(t("menubar.previous"), PreviousTrack),
        ]),
        // GPUI hands the menu with this very name to macOS, which adds the open windows.
        Menu::new("Window").items([
            MenuItem::action(t("menubar.minimize"), Minimize),
            MenuItem::action(t("menubar.zoom"), Zoom),
            MenuItem::separator(),
            MenuItem::action(t("menubar.mini_player"), ToggleMiniPlayer),
        ]),
        Menu::new(t("menubar.help")).items([
            MenuItem::action(t("menubar.repository"), OpenRepository),
            MenuItem::action(t("menubar.report_issue"), ReportIssue),
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use super::{key_bindings, menus};
    use gpui::MenuItem;

    /// `KeyBinding::new` panics on a shortcut it cannot read.
    #[test]
    fn all_bindings_parse() {
        assert_eq!(key_bindings().len(), 4);
    }

    #[test]
    fn every_item_has_a_text() {
        for menu in menus(true) {
            for item in &menu.items {
                if let MenuItem::Action { name, .. } = item {
                    assert!(!name.starts_with("menubar."), "{name}");
                }
            }
            assert!(!menu.name.starts_with("menubar."), "{}", menu.name);
        }
    }

    #[test]
    fn updates_are_offered_only_where_they_work() {
        assert_eq!(menus(true)[0].items.len(), menus(false)[0].items.len() + 1);
    }
}
