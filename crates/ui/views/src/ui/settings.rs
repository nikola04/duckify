//! Podešavanja: nalog, izgled, zvuk, prečice.

use super::section_label;
use crate::shell_vm::ShellVm;
use crate::vm::Route;
use crate::vm::{AccountAction, SettingsVm};
use duckify_components::{Icon, IconName, PillButton, PillStyle, Spinner, Switch};
use duckify_i18n::{t as t_, Lang};
use duckify_theme::{AccentPalette, Appearance, Theme};
use gpui::{
    anchored, deferred, div, point, prelude::*, px, Animation, AnimationExt, App, BoxShadow,
    Context, Div, Entity, FontWeight, MouseButton, Pixels, SharedString, Stateful, Window,
};
use std::rc::Rc;

pub(super) fn row(t: &Theme, label: &str, value: impl IntoElement) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(m.space_4)
        .h(m.pill_height + px(4.))
        .px(m.space_3)
        .text_size(m.text_base)
        .child(div().text_color(c.text).child(label.to_string()))
        .child(value)
}

/// Row that opens a screen of its own, with the current choice next to the arrow.
pub(super) fn nav_row(
    id: &'static str,
    label: &str,
    value: Option<String>,
    route: Route,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let shell = shell.clone();
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(m.space_4)
        .w_full()
        .mx(-m.space_2)
        .pl(m.space_4 + m.space_1)
        .pr(m.space_3)
        .h(m.pill_height + px(4.))
        .rounded(m.radius_lg)
        .text_size(m.text_base)
        .focusable()
        .focus(|style| style.bg(c.hover))
        .cursor_pointer()
        .hover(|d| d.bg(c.hover))
        .child(div().text_color(c.text).child(label.to_string()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(m.space_2)
                .when_some(value, |d, value| {
                    d.child(
                        div()
                            .text_size(m.text_small)
                            .text_color(c.text_muted)
                            .child(value),
                    )
                })
                .child(
                    Icon::new(IconName::ChevronRight)
                        .size(m.icon_sm)
                        .color(c.text_muted),
                ),
        )
        .on_click(move |_, _, cx| shell.update(cx, |s, cx| s.navigate(route.clone(), cx)))
}

/// One of the choices that stand side by side on a settings screen.
pub(super) fn choice_card(
    t: &Theme,
    id: &'static str,
    title: String,
    about: String,
    chosen: bool,
) -> Stateful<Div> {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .id(id)
        .flex()
        .flex_1()
        .min_w(px(0.))
        .flex_col()
        .gap(m.space_1)
        .px(m.space_6)
        .py(m.space_4)
        .rounded(m.radius_xl)
        .border_1()
        .border_color(if chosen { c.accent } else { c.separator })
        .cursor_pointer()
        .map(|d| {
            if chosen {
                d.bg(c.selected)
            } else {
                d.hover(|s| s.bg(c.hover))
            }
        })
        .child(
            div()
                .text_size(m.text_base)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if chosen { c.accent_text } else { c.text })
                .child(title),
        )
        .child(
            div()
                .text_size(m.text_small)
                .text_color(c.text_muted)
                .child(about),
        )
}

/// Card that holds the controls of a settings screen.
pub(super) fn panel(t: &Theme) -> Div {
    let m = &t.metrics;
    div()
        .flex()
        .flex_col()
        .gap(m.space_4)
        .p(m.space_6)
        .rounded(m.radius_xl)
        .bg(t.colors.card)
}

/// Right side of the account row: what can be done now, one clear step at a time.
fn account_action(action: &AccountAction, shell: &Entity<ShellVm>, t: &Theme) -> Div {
    let m = t.metrics.clone();
    let pill = |id: &'static str, label: String, f: fn(&mut ShellVm, &mut Context<ShellVm>)| {
        let shell = shell.clone();
        PillButton::new(id, label)
            .compact()
            .on_click(move |_, cx| shell.update(cx, f))
    };
    let warning = || {
        Icon::new(IconName::Warning)
            .size(m.icon_sm)
            .color(t.colors.danger)
    };
    let login = |label| pill("login", label, |s, _| s.app().login()).style(PillStyle::Primary);
    let d = div().flex().items_center().gap(m.space_3);
    match action {
        AccountAction::LogIn => d.child(login(t_("settings.login"))),
        AccountAction::Cancel => d
            .child(Spinner::new("account-busy").size(m.icon_sm))
            .child(pill("login-cancel", t_("auth.cancel"), |s, _| {
                s.app().cancel_login()
            })),
        AccountAction::LogOut => d.child(pill("logout", t_("settings.logout"), |s, cx| {
            s.ask_logout(cx)
        })),
        AccountAction::Wait => d.child(Spinner::new("account-busy").size(m.icon_sm)),
        AccountAction::RetryLogin(label) => d.child(warning()).child(login(label.clone())),
        AccountAction::RetryLogout => d
            .child(warning())
            .child(pill("logout-retry", t_("auth.retry"), |s, _| {
                s.app().logout()
            }))
            .child(login(t_("settings.login"))),
    }
}

/// Height of a choice in a dropdown.
const OPTION: Pixels = px(30.);

/// Shared appearance dropdown for palette and language settings.
#[allow(clippy::too_many_arguments)]
pub(super) fn settings_dropdown(
    id: &'static str,
    selected: String,
    options: Vec<String>,
    selected_index: usize,
    open: bool,
    t: &Theme,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    let on_toggle = Rc::new(on_toggle);
    let on_select = Rc::new(on_select);
    let toggle = on_toggle.clone();
    let outside = on_toggle.clone();
    let trigger = div()
        .id(format!("{id}-trigger"))
        .flex()
        .items_center()
        .gap(m.space_2)
        .min_w(px(160.))
        .h(m.pill_height)
        .justify_between()
        .pl(m.space_4)
        .pr(m.space_3)
        .py(m.space_1)
        .rounded(m.control_radius(m.pill_height))
        .border_1()
        .border_color(if open { c.accent } else { c.separator })
        .bg(c.hover)
        .cursor_pointer()
        .text_color(c.text)
        .text_size(m.text_small)
        .child(selected)
        .child(Icon::new(IconName::ChevronDown).size(m.icon_sm))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            toggle(!open, window, cx)
        });
    let menu = div()
        .id(format!("{id}-menu"))
        .mt(m.space_1)
        .min_w(px(160.))
        .p(m.space_2)
        .rounded(m.control_radius(OPTION) + m.space_2)
        .border_1()
        .border_color(c.separator)
        .bg(c.window_bg)
        .on_mouse_down_out(move |_, window, cx| outside(false, window, cx))
        .shadow(vec![BoxShadow {
            color: c.bar_shadow,
            offset: point(px(0.), px(4.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
            inset: false,
        }])
        .occlude()
        .children(options.into_iter().enumerate().map(|(index, label)| {
            let select = on_select.clone();
            div()
                .id(format!("{id}-option-{index}"))
                .px(m.space_3)
                .h(OPTION)
                .flex()
                .items_center()
                .rounded(m.control_radius(OPTION))
                .text_size(m.text_small)
                .when(index == selected_index, |d| {
                    d.bg(c.selected)
                        .text_color(c.accent_text)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(index != selected_index, |d| d.text_color(c.text))
                .cursor_pointer()
                .hover(|d| d.bg(c.hover))
                .child(label)
                .on_click(move |_, window, cx| select(index, window, cx))
        }))
        .with_animation(
            SharedString::from(format!("settings-dropdown-{id}")),
            Animation::new(std::time::Duration::from_millis(140))
                .with_easing(gpui::ease_out_quint()),
            |d, progress| d.opacity(progress).top(px(-4. * (1. - progress))),
        );
    div().flex().flex_col().child(trigger).when(open, |d| {
        d.child(
            deferred(
                anchored()
                    .offset(point(px(0.), m.pill_height + m.space_1))
                    .child(menu),
            )
            .with_priority(1),
        )
    })
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    vm: &SettingsVm,
    shell: &Entity<ShellVm>,
    t: &Theme,
    lang_menu_open: bool,
    palette_menu_open: bool,
    normalization_menu_open: bool,
    eq_screen_open: bool,
    crossfade_screen_open: bool,
    cache: Option<(std::path::PathBuf, Option<u64>)>,
    eq: Option<super::equalizer::EqView>,
    crossfade: Option<std::sync::Arc<dyn crate::CrossfadeHook>>,
    engine: Option<std::sync::Arc<dyn crate::EngineHook>>,
    engine_mark: super::soloist_setup::Mark,
    proxy: Option<std::sync::Arc<dyn crate::ProxyHook>>,
    updates: Option<std::sync::Arc<dyn crate::UpdateHook>>,
) -> gpui::AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let muted = |s: String| div().text_color(c.text_muted).child(s);

    if eq_screen_open {
        if let Some(eq) = eq.as_ref() {
            return super::equalizer::render(eq, shell, t);
        }
        return div().into_any_element();
    }

    if crossfade_screen_open {
        return match crossfade.as_ref() {
            Some(crossfade) => super::crossfade::render(crossfade, t),
            None => div().into_any_element(),
        };
    }

    let account_action = account_action(&vm.action, shell, t);

    let theme_switch = {
        let shell = shell.clone();
        Switch::new("theme-switch", vm.appearance == Appearance::Dark).on_toggle(
            move |dark, _, cx| {
                let ap = if dark {
                    Appearance::Dark
                } else {
                    Appearance::Light
                };
                shell.update(cx, |s, cx| s.set_appearance(ap, cx))
            },
        )
    };

    let palettes = [
        AccentPalette::Cover,
        AccentPalette::Indigo,
        AccentPalette::Green,
        AccentPalette::Red,
        AccentPalette::Teal,
        AccentPalette::Orange,
        AccentPalette::Doomsday,
    ];
    let palette_label = |palette| {
        t_(match palette {
            AccentPalette::Cover => "settings.palette_cover",
            AccentPalette::Indigo => "settings.palette_indigo",
            AccentPalette::Green => "settings.palette_green",
            AccentPalette::Red => "settings.palette_red",
            AccentPalette::Teal => "settings.palette_teal",
            AccentPalette::Orange => "settings.palette_orange",
            AccentPalette::Doomsday => "settings.palette_doomsday",
        })
    };
    let selected_palette = palettes
        .iter()
        .position(|palette| *palette == vm.accent_palette)
        .unwrap_or_default();
    let palette_options = palettes
        .iter()
        .map(|palette| palette_label(*palette))
        .collect();
    let palette_toggle = shell.clone();
    let palette_pick = shell.clone();
    let palette_select = settings_dropdown(
        "palette",
        palette_label(vm.accent_palette),
        palette_options,
        selected_palette,
        palette_menu_open,
        t,
        move |open, _, cx| palette_toggle.update(cx, |s, cx| s.set_palette_menu(open, cx)),
        move |index, _, cx| {
            if let Some(palette) = palettes.get(index) {
                palette_pick.update(cx, |s, cx| s.set_accent_palette(*palette, cx));
            }
        },
    );

    let current_lang = duckify_i18n::lang();
    let selected_lang = Lang::ALL
        .iter()
        .position(|lang| *lang == current_lang)
        .unwrap_or_default();
    let language_options = Lang::ALL
        .iter()
        .map(|lang| lang.native_name().to_string())
        .collect();
    let language_toggle = shell.clone();
    let language_pick = shell.clone();
    let lang_select = settings_dropdown(
        "language",
        current_lang.native_name().to_string(),
        language_options,
        selected_lang,
        lang_menu_open,
        t,
        move |open, _, cx| language_toggle.update(cx, |s, cx| s.set_lang_menu(open, cx)),
        move |index, _, cx| {
            if let Some(lang) = Lang::ALL.get(index) {
                language_pick.update(cx, |s, cx| s.set_language(*lang, cx));
            }
        },
    );

    let p = t.platform.shortcut_prefix();
    let shortcuts: [(SharedString, String); 8] = [
        (t_("shortcuts.space").into(), t_("shortcuts.play_pause")),
        ("← / →".into(), t_("shortcuts.seek")),
        (format!("{p}F").into(), t_("shortcuts.search")),
        (format!("{p}L").into(), t_("shortcuts.saved")),
        (format!("{p}→ / {p}←").into(), t_("shortcuts.next_prev")),
        (format!("{p}[ / {p}]").into(), t_("shortcuts.back_forward")),
        (
            if t.platform == duckify_theme::Platform::MacOs {
                "⇧⌘M".into()
            } else {
                "Ctrl+Shift+M".into()
            },
            t_("shortcuts.mini_player"),
        ),
        (format!("{p},").into(), t_("settings.title")),
    ];

    div()
        .flex()
        .flex_col()
        .p(m.space_8)
        .max_w(gpui::px(720.))
        .child(
            div()
                .text_size(m.text_display * 0.7)
                .font_weight(FontWeight::BOLD)
                .text_color(c.text)
                .child(t_("settings.title")),
        )
        .child(
            section_label(t, t_("settings.account"))
                .mt(m.space_4)
                .px(m.space_3),
        )
        .child(row(
            t,
            &vm.account,
            div()
                .flex()
                .items_center()
                .gap(m.space_3)
                .when_some(vm.premium, |d, p| {
                    d.child(
                        muted(t_(if p {
                            "settings.premium"
                        } else {
                            "settings.free"
                        }))
                        .text_size(m.text_small),
                    )
                })
                .child(account_action),
        ))
        .child(
            section_label(t, t_("settings.appearance"))
                .mt(m.space_8)
                .px(m.space_3),
        )
        .child(row(t, &t_("settings.color_palette"), palette_select))
        .child(row(t, &t_("settings.dark_mode"), theme_switch))
        .child(row(t, &t_("settings.language"), lang_select))
        .child(
            section_label(t, t_("settings.sound"))
                .mt(m.space_8)
                .px(m.space_3),
        )
        .child(row(
            t,
            &t_("settings.output_device"),
            muted(vm.device.clone()).text_size(m.text_small),
        ))
        .when_some(eq, |d, _eq| {
            d.child(nav_row(
                "settings-equalizer",
                &t_("settings.equalizer"),
                None,
                Route::SettingsEqualizer,
                shell,
                t,
            ))
        })
        .child(super::crossfade::entry(crossfade.as_ref(), shell, t))
        .when_some(engine, |d, engine| {
            d.child(
                super::engine::render(
                    &engine,
                    shell,
                    t,
                    engine_mark.strength,
                    normalization_menu_open,
                )
                .id("settings-engine")
                .anchor_scroll(Some(engine_mark.anchor)),
            )
        })
        .when_some(proxy, |d, proxy| {
            d.child(
                section_label(t, t_("settings.network"))
                    .mt(m.space_8)
                    .px(m.space_3),
            )
            .child(super::proxy::entry(&proxy, shell, t))
        })
        .when_some(updates, |d, updates| {
            d.child(super::update::section(&updates, shell, t))
        })
        .child(
            section_label(t, t_("settings.storage"))
                .mt(m.space_8)
                .px(m.space_3),
        )
        .child(row(
            t,
            &t_("settings.cache_folder"),
            div()
                .flex()
                .flex_1()
                .min_w(gpui::Pixels::ZERO)
                .items_center()
                .justify_end()
                .gap(m.space_3)
                .child(
                    muted(cache.as_ref().map_or_else(
                        || t_("settings.cache_unavailable"),
                        |(dir, _)| dir.display().to_string(),
                    ))
                    .text_size(m.text_xs)
                    .min_w(gpui::Pixels::ZERO)
                    .truncate(),
                )
                .child(muted(cache.as_ref().map_or_else(
                    || t_("settings.cache_unavailable"),
                    // Still being measured.
                    |(_, bytes)| bytes.map_or_else(|| "…".into(), format_size),
                ))),
        ))
        .when_some(cache, |d, (dir, _)| {
            let open_dir = dir.clone();
            let s5 = shell.clone();
            d.child(
                div()
                    .flex()
                    .w_full()
                    .justify_end()
                    .px(m.space_3)
                    .gap(m.space_3)
                    .py(m.space_2)
                    .child(
                        PillButton::new("cache-open", t_("settings.open_folder"))
                            .compact()
                            .style(PillStyle::Secondary)
                            .on_click(move |_, cx| {
                                let _ = std::fs::create_dir_all(&open_dir);
                                cx.open_with_system(&open_dir);
                            }),
                    )
                    .child(
                        PillButton::new("cache-clear", t_("settings.clear_cache"))
                            .compact()
                            .style(PillStyle::Secondary)
                            .on_click(move |_, cx| s5.update(cx, |s, cx| s.clear_cache(cx))),
                    ),
            )
        })
        .child(
            section_label(t, t_("settings.shortcuts"))
                .mt(m.space_8)
                .px(m.space_3),
        )
        .children(
            shortcuts
                .into_iter()
                .map(|(k, v)| row(t, &v, muted(k.to_string()))),
        )
        .child(super::about::render(t))
        .into_any_element()
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[unit])
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}
