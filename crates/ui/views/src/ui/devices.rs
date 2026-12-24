//! Right panel with devices (in place of the queue): this computer's outputs and
//! the account's Spotify Connect devices, on two tabs.

use crate::shell_vm::{DevicesMenu, DevicesTab, ShellVm};
use duckify_app::Loadable;
use duckify_components::{Icon, IconButton, IconName};
use duckify_domain::ConnectDevice;
use duckify_theme::Theme;
use gpui::{div, prelude::*, px, AnyElement, Entity, FontWeight, Pixels, SharedString};

/// Icon for a Spotify device type (`Smartphone`, `Computer`, `Speaker`, ...).
fn kind_label(kind: &str) -> String {
    let key = match kind.to_ascii_lowercase().as_str() {
        "smartphone" => "devices.kind_phone",
        "computer" => "devices.kind_computer",
        "tablet" => "devices.kind_tablet",
        "speaker" | "avr" | "stb" | "audiodongle" => "devices.kind_speaker",
        "tv" | "castvideo" => "devices.kind_tv",
        "watch" | "wearable" => "devices.kind_watch",
        "automobile" => "devices.kind_car",
        "gameconsole" => "devices.kind_console",
        _ => return kind.to_string(),
    };
    duckify_i18n::t(key)
}

/// `chosen` has the check mark; the row is highlighted only while sound goes there.
#[allow(clippy::too_many_arguments)]
fn device_row(
    id: SharedString,
    name: String,
    detail: Option<String>,
    chosen: bool,
    playing_here: bool,
    disabled: bool,
    t: &Theme,
    on_pick: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let hover = c.hover;
    let mark = if playing_here {
        c.accent_text
    } else {
        c.text_muted
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(m.space_4)
        .px(m.space_3)
        .py(m.space_3)
        .rounded(m.radius_lg)
        .when(!disabled, |d| {
            d.cursor_pointer().hover(move |s| s.bg(hover))
        })
        .when(disabled, |d| d.opacity(0.5))
        .when(playing_here, |d| d.bg(c.selected))
        .child(
            div()
                .flex_none()
                .size(px(36.))
                .rounded(m.control_radius(px(36.)))
                .bg(c.hover)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(if playing_here {
                        IconName::Volume
                    } else {
                        IconName::Devices
                    })
                    .size(m.icon_md)
                    .color(mark),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(Pixels::ZERO)
                .gap(px(1.))
                .child(
                    div()
                        .truncate()
                        .text_size(m.text_base - px(1.))
                        .text_color(if playing_here { c.accent_text } else { c.text })
                        .child(name),
                )
                .when_some(detail, |d, s| {
                    d.child(
                        div()
                            .truncate()
                            .text_size(m.text_xs)
                            .text_color(c.text_muted)
                            .child(s),
                    )
                }),
        )
        .when(chosen, |d| {
            d.child(Icon::new(IconName::Check).size(m.icon_sm).color(mark))
        })
        .when(!disabled, |d| d.on_click(move |_, w, cx| on_pick(w, cx)))
        .into_any_element()
}

/// Height of a tab.
const TAB: Pixels = px(32.);

fn tab(
    id: &'static str,
    label: String,
    active: bool,
    t: &Theme,
    on_click: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .id(id)
        .flex_1()
        .flex()
        .justify_center()
        .items_center()
        .h(TAB)
        .rounded(m.control_radius(TAB))
        .cursor_pointer()
        .text_size(m.text_small)
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active { c.text } else { c.text_muted })
        .when(active, |d| d.bg(c.window_bg))
        .child(label)
        .on_click(move |_, w, cx| on_click(w, cx))
        .into_any_element()
}

fn note(text: String, t: &Theme) -> AnyElement {
    div()
        .px(t.metrics.space_3)
        .py(t.metrics.space_4)
        .text_size(t.metrics.text_small)
        .text_color(t.colors.text_muted)
        .whitespace_normal()
        .child(text)
        .into_any_element()
}

/// One Spotify Connect device; `playing` is Duckify's own state, fresher than the API's.
fn connect_row(
    i: usize,
    d: &ConnectDevice,
    playing: bool,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> AnyElement {
    let active = if d.own { playing } else { d.active && !playing };
    let target = d.target().map(str::to_owned);
    let own = d.own;
    let disabled = !own && target.is_none();
    let mut detail = if own {
        duckify_i18n::t("devices.this_device")
    } else {
        kind_label(&d.kind)
    };
    if active {
        detail = format!("{detail} · {}", duckify_i18n::t("devices.active"));
    }
    if disabled {
        detail = format!("{detail} · {}", duckify_i18n::t("devices.restricted"));
    }
    let pick = shell.clone();
    device_row(
        SharedString::from(format!("connect-{i}")),
        d.name.clone(),
        Some(detail),
        active,
        active,
        disabled,
        t,
        move |_, cx| {
            pick.update(cx, |s, cx| match &target {
                _ if own => s.play_here(target.clone(), cx),
                Some(id) => s.play_on_device(id.clone(), cx),
                None => {}
            })
        },
    )
}

pub fn render(menu: &DevicesMenu, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let (close, refresh) = (shell.clone(), shell.clone());
    let (to_local, to_connect) = (shell.clone(), shell.clone());

    let body: Vec<AnyElement> = match menu.tab {
        DevicesTab::Local if !menu.local => {
            vec![note(duckify_i18n::t("devices.no_local"), t)]
        }
        DevicesTab::Local => {
            let mut rows = Vec::new();
            if menu.elsewhere {
                let text = match menu.active_elsewhere() {
                    Some(name) => duckify_i18n::tf("devices.plays_on", &[("name", &name)]),
                    None => duckify_i18n::t("devices.plays_elsewhere"),
                };
                rows.push(note(text, t));
            }
            rows.push({
                let pick = shell.clone();
                device_row(
                    "dev-default".into(),
                    duckify_i18n::t("devices.system_default"),
                    menu.default_detail(),
                    menu.selected.is_none(),
                    menu.selected.is_none() && !menu.elsewhere,
                    false,
                    t,
                    move |_, cx| pick.update(cx, |s, cx| s.select_output(None, cx)),
                )
            });
            rows.extend(menu.outputs.iter().enumerate().map(|(i, name)| {
                let pick = shell.clone();
                let device = name.clone();
                let chosen = menu.selected.as_ref() == Some(name);
                device_row(
                    SharedString::from(format!("dev-{i}")),
                    name.clone(),
                    None,
                    chosen,
                    chosen && !menu.elsewhere,
                    false,
                    t,
                    move |_, cx| pick.update(cx, |s, cx| s.select_output(Some(device.clone()), cx)),
                )
            }));
            rows
        }
        DevicesTab::Connect => match &menu.connect {
            Loadable::NotLoaded | Loadable::Loading => {
                vec![note(duckify_i18n::t("devices.loading"), t)]
            }
            Loadable::Failed(e) => vec![note(e.clone(), t)],
            Loadable::Loaded(list) => {
                let mut rows: Vec<AnyElement> = list
                    .iter()
                    .enumerate()
                    .map(|(i, d)| connect_row(i, d, menu.playing, shell, t))
                    .collect();
                if list.iter().all(|d| d.own) {
                    rows.push(note(duckify_i18n::t("devices.none"), t));
                }
                rows
            }
        },
    };

    let panel = div()
        .id("devices-panel")
        .flex()
        .flex_col()
        .flex_1()
        .min_h(Pixels::ZERO)
        .gap(m.space_4)
        .p(m.space_6)
        .rounded(m.radius_xl)
        .bg(c.card)
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(m.text_title - px(2.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text)
                        .child(duckify_i18n::t("devices.title")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(m.space_1)
                        .when(menu.tab == DevicesTab::Connect, |d| {
                            d.child(
                                IconButton::new("devices-refresh", IconName::Repeat)
                                    .icon_size(m.icon_sm)
                                    .on_click(move |_, cx| {
                                        refresh.update(cx, |s, cx| s.refresh_devices(cx))
                                    }),
                            )
                        })
                        .child(
                            IconButton::new("devices-close", IconName::Close).on_click(
                                move |_, cx| close.update(cx, |s, cx| s.close_devices(cx)),
                            ),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .gap(m.space_1)
                .p(m.space_1)
                .rounded(m.control_radius(TAB) + m.space_1)
                .bg(c.hover)
                .child(tab(
                    "devices-tab-local",
                    duckify_i18n::t("devices.tab_local"),
                    menu.tab == DevicesTab::Local,
                    t,
                    move |_, cx| {
                        to_local.update(cx, |s, cx| s.set_devices_tab(DevicesTab::Local, cx))
                    },
                ))
                .child(tab(
                    "devices-tab-connect",
                    duckify_i18n::t("devices.tab_connect"),
                    menu.tab == DevicesTab::Connect,
                    t,
                    move |_, cx| {
                        to_connect.update(cx, |s, cx| s.set_devices_tab(DevicesTab::Connect, cx))
                    },
                )),
        )
        .child(div().flex().flex_col().gap(m.space_1).children(body));
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(m.queue_width)
        .h_full()
        .pr(m.space_4)
        .pt(m.space_3)
        .pb(m.bar_clearance())
        .child(panel)
}
