//! Podešavanja: nalog, izgled, zvuk, prečice.

use super::section_label;
use crate::shell_vm::ShellVm;
use crate::vm::SettingsVm;
use duckify_components::{Icon, IconName, PillButton, PillStyle, Switch};
use duckify_i18n::{t as t_, Lang};
use duckify_theme::{AccentPalette, Appearance, Theme};
use gpui::{
    anchored, deferred, div, point, prelude::*, px, BoxShadow, Div, Entity, FontWeight,
    SharedString,
};

fn row(t: &Theme, label: &str, value: impl IntoElement) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(m.space_4)
        .py(m.space_1)
        .text_size(m.text_base)
        .child(div().text_color(c.text).child(label.to_string()))
        .child(value)
}

pub fn render(
    vm: &SettingsVm,
    shell: &Entity<ShellVm>,
    t: &Theme,
    lang_menu_open: bool,
    cache_dir: Option<std::path::PathBuf>,
    eq: Option<super::equalizer::EqView>,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let muted = |s: String| div().text_color(c.text_muted).child(s);

    let s1 = shell.clone();
    let account_action = if vm.logged_in {
        PillButton::new("logout", t_("settings.logout"))
            .on_click(move |_, cx| s1.read(cx).app().logout())
    } else {
        PillButton::new(
            "login",
            t_(if vm.busy {
                "settings.logging_in"
            } else {
                "settings.login"
            }),
        )
        .style(PillStyle::Primary)
        .on_click(move |_, cx| s1.read(cx).app().login())
    };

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

    let palette_select = div().flex().flex_wrap().gap(m.space_1).children(
        [
            AccentPalette::Indigo,
            AccentPalette::Green,
            AccentPalette::Red,
            AccentPalette::Teal,
            AccentPalette::Orange,
        ]
        .into_iter()
        .map(|palette| {
            let shell = shell.clone();
            let label = t_(match palette {
                AccentPalette::Indigo => "settings.palette_indigo",
                AccentPalette::Green => "settings.palette_green",
                AccentPalette::Red => "settings.palette_red",
                AccentPalette::Teal => "settings.palette_teal",
                AccentPalette::Orange => "settings.palette_orange",
            });
            div()
                .id(format!("palette-{palette:?}"))
                .px(m.space_2)
                .py(m.space_1)
                .rounded(m.radius_sm)
                .border_1()
                .border_color(if palette == vm.accent_palette {
                    c.accent
                } else {
                    c.separator
                })
                .text_color(c.text)
                .cursor_pointer()
                .hover(|d| d.bg(c.hover))
                .child(label)
                .on_click(move |_, _, cx| {
                    shell.update(cx, |s, cx| s.set_accent_palette(palette, cx))
                })
        }),
    );

    let lang_select = {
        let open = lang_menu_open;
        let current = duckify_i18n::lang();
        let toggle = shell.clone();
        let trigger = div()
            .id("lang-select")
            .flex()
            .items_center()
            .gap(m.space_2)
            .min_w(px(160.))
            .justify_between()
            .px(m.space_3)
            .py(m.space_1 + px(2.))
            .rounded(m.radius_md)
            .border_1()
            .border_color(c.separator)
            .bg(c.hover)
            .cursor_pointer()
            .text_color(c.text)
            .child(current.native_name())
            .child(Icon::new(IconName::ChevronDown).size(m.icon_sm))
            .on_click(move |_, _, cx| toggle.update(cx, |s, cx| s.set_lang_menu(!open, cx)));
        let close = shell.clone();
        let menu = div()
            .id("lang-menu")
            .mt(m.space_1)
            .min_w(px(160.))
            .p(m.space_1)
            .rounded(m.radius_md)
            .border_1()
            .border_color(c.separator)
            .bg(c.panel)
            .shadow(vec![BoxShadow {
                color: c.bar_shadow,
                offset: point(px(0.), px(4.)),
                blur_radius: px(12.),
                spread_radius: px(0.),
                inset: false,
            }])
            .occlude()
            .on_mouse_down_out(move |_, _, cx| close.update(cx, |s, cx| s.set_lang_menu(false, cx)))
            .children(Lang::ALL.iter().map(|&lang| {
                let pick = shell.clone();
                div()
                    .id(lang.code())
                    .px(m.space_3)
                    .py(m.space_1 + px(2.))
                    .rounded(m.radius_sm)
                    .cursor_pointer()
                    .text_color(c.text)
                    .when(lang == current, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .hover(|s| s.bg(c.hover))
                    .child(lang.native_name())
                    .on_click(move |_, _, cx| pick.update(cx, |s, cx| s.set_language(lang, cx)))
            }));
        div().flex().flex_col().child(trigger).when(open, |d| {
            d.child(deferred(anchored().child(menu)).with_priority(1))
        })
    };

    let p = t.platform.shortcut_prefix();
    let shortcuts: [(SharedString, String); 6] = [
        (t_("shortcuts.space").into(), t_("shortcuts.play_pause")),
        ("← / →".into(), t_("shortcuts.seek")),
        (format!("{p}F").into(), t_("shortcuts.search")),
        (format!("{p}L").into(), t_("shortcuts.saved")),
        (format!("{p}→ / {p}←").into(), t_("shortcuts.next_prev")),
        (format!("{p}[ / {p}]").into(), t_("shortcuts.back_forward")),
    ];

    div()
        .flex()
        .flex_col()
        .gap(m.space_3)
        .p(m.space_8)
        .max_w(gpui::px(720.))
        .child(
            div()
                .text_size(m.text_display * 0.7)
                .font_weight(FontWeight::BOLD)
                .text_color(c.text)
                .child(t_("settings.title")),
        )
        .child(section_label(t, t_("settings.account")).mt(m.space_4))
        .child(row(
            t,
            &vm.account,
            div()
                .flex()
                .items_center()
                .gap(m.space_3)
                .when_some(vm.premium, |d, p| {
                    d.child(muted(t_(if p {
                        "settings.premium"
                    } else {
                        "settings.free"
                    })))
                })
                .child(account_action),
        ))
        .child(section_label(t, t_("settings.appearance")).mt(m.space_8))
        .child(row(t, &t_("settings.dark_mode"), theme_switch))
        .child(row(t, &t_("settings.color_palette"), palette_select))
        .child(row(t, &t_("settings.language"), lang_select))
        .child(section_label(t, t_("settings.sound")).mt(m.space_8))
        .child(row(
            t,
            &t_("settings.output_device"),
            muted(vm.device.clone()),
        ))
        .when_some(eq, |d, eq| {
            d.child(
                div()
                    .mt(m.space_3)
                    .child(super::equalizer::render(&eq, shell, t)),
            )
        })
        .child(section_label(t, t_("settings.storage")).mt(m.space_8))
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
                    muted(cache_dir.as_ref().map_or_else(
                        || t_("settings.cache_unavailable"),
                        |d| d.display().to_string(),
                    ))
                    .text_size(m.text_xs)
                    .min_w(gpui::Pixels::ZERO)
                    .truncate(),
                )
                .child(muted(cache_dir.as_ref().map_or_else(
                    || t_("settings.cache_unavailable"),
                    |dir| format_size(cache_size(dir)),
                ))),
        ))
        .when_some(cache_dir, |d, dir| {
            let open_dir = dir.clone();
            let s5 = shell.clone();
            d.child(
                div()
                    .flex()
                    .w_full()
                    .justify_end()
                    .gap(m.space_3)
                    .py(m.space_2)
                    .child(
                        PillButton::new("cache-open", t_("settings.open_folder"))
                            .style(PillStyle::Secondary)
                            .on_click(move |_, cx| {
                                let _ = std::fs::create_dir_all(&open_dir);
                                cx.open_with_system(&open_dir);
                            }),
                    )
                    .child(
                        PillButton::new("cache-clear", t_("settings.clear_cache"))
                            .style(PillStyle::Secondary)
                            .on_click(move |_, cx| s5.update(cx, |s, cx| s.clear_cache(cx))),
                    ),
            )
        })
        .child(section_label(t, t_("settings.shortcuts")).mt(m.space_8))
        .children(
            shortcuts
                .into_iter()
                .map(|(k, v)| row(t, &v, muted(k.to_string()))),
        )
}

fn cache_size(path: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };

    entries
        .filter_map(Result::ok)
        .map(|entry| {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| meta.len()),
                Ok(kind) if kind.is_dir() => cache_size(&path),
                _ => 0,
            }
        })
        .sum()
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
