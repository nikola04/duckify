//! Donja traka (jedan red, providna, lebdi iznad sadržaja). Kontrole su u sredini, levo i desno
//! su jednako široki, a napredak ima ograničenu širinu.

use crate::shell_vm::{DevicesMenu, ShellVm};
use crate::vm::NowPlayingVm;
use duckify_app::{AppHandle, RepeatMode};
use duckify_components::{Cover, Icon, IconButton, IconName, ThinSlider, SPOTIFY_ICON_PATH};
use duckify_theme::{Appearance, Theme};
use gpui::{
    anchored, deferred, div, point, prelude::*, px, svg, BoxShadow, Div, Entity, FontWeight, Hsla,
    Pixels, SharedString,
};

/// Oznaka kvaliteta (npr. „Ogg Vorbis · 320 kbps“).
fn quality_badge(q: String, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex_none()
        .px(m.space_2 + m.space_1)
        .py(px(2.))
        .rounded(m.radius_sm)
        .border_1()
        .border_color(c.separator)
        .text_size(m.text_xs)
        .font_weight(FontWeight::MEDIUM)
        .text_color(c.text_muted)
        .whitespace_nowrap()
        .child(q)
}

/// U uskom prozoru: mala ikonica, a kvalitet iskače iznad nje na prelaz mišem.
fn quality_icon(q: String, t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    let group = "bar-quality";
    div()
        .group(group)
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(m.bar_button)
        .rounded(m.radius_sm)
        .child(Icon::new(IconName::Quality).size(m.icon_md))
        .child(
            div()
                .absolute()
                .bottom(m.bar_button + m.space_2)
                .right_0()
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(quality_badge(q, t).bg(c.bar).shadow(vec![BoxShadow {
                    color: c.bar_shadow,
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(8.),
                    spread_radius: px(0.),
                    inset: false,
                }])),
        )
}

/// Spotify guidelines: the icon is at least 21 px, with clear space of half its height.
const SPOTIFY_ICON_SIZE: f32 = 21.;

/// Content attribution: the official Spotify icon, monochrome (white on dark,
/// black on light), with a "Spotify" tooltip on hover.
fn spotify_mark(t: &Theme) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    let group = "bar-spotify";
    let color = match t.appearance {
        Appearance::Dark => Hsla::white(),
        Appearance::Light => Hsla::black(),
    };
    div()
        .group(group)
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px(px(SPOTIFY_ICON_SIZE / 2.))
        .child(
            svg()
                .path(SPOTIFY_ICON_PATH)
                .size(px(SPOTIFY_ICON_SIZE))
                .flex_none()
                .text_color(color),
        )
        .child(
            div()
                .absolute()
                .bottom(px(SPOTIFY_ICON_SIZE) + m.space_3)
                .right_0()
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(
                    quality_badge("Spotify".into(), t)
                        .bg(c.bar)
                        .shadow(vec![BoxShadow {
                            color: c.bar_shadow,
                            offset: point(px(0.), px(2.)),
                            blur_radius: px(8.),
                            spread_radius: px(0.),
                            inset: false,
                        }]),
                ),
        )
}

/// Device picker: a button next to the volume and, when open, a list above it.
/// `menu` is `Some` while open.
fn devices_button(
    shell: &Entity<ShellVm>,
    menu: Option<DevicesMenu>,
    t: &Theme,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let open = menu.is_some();
    let toggle = shell.clone();
    let button = IconButton::new("bar-devices", IconName::Devices)
        .size(m.bar_button)
        .icon_size(m.bar_icon)
        .pressed(open)
        .on_click(move |_, cx| toggle.update(cx, |s, cx| s.toggle_devices(cx)));
    let Some(menu) = menu else {
        return div().flex_none().child(button);
    };
    let item = |id: SharedString, label: String, chosen: bool, device: Option<String>| {
        let pick = shell.clone();
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(m.space_2)
            .px(m.space_3)
            .py(m.space_2)
            .rounded(m.radius_sm)
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .text_size(m.text_base)
            .text_color(if chosen { c.accent_text } else { c.text })
            .child(div().w(m.icon_sm).flex_none().when(chosen, |d| {
                d.child(
                    Icon::new(IconName::Check)
                        .size(m.icon_sm)
                        .color(c.accent_text),
                )
            }))
            .child(div().flex_1().min_w(Pixels::ZERO).truncate().child(label))
            .on_click(move |_, _, cx| pick.update(cx, |s, cx| s.select_output(device.clone(), cx)))
    };
    let default_label = match &menu.current {
        Some(name) if menu.selected.is_none() => {
            format!("{} ({name})", duckify_i18n::t("devices.system_default"))
        }
        _ => duckify_i18n::t("devices.system_default"),
    };
    let close = shell.clone();
    let list = div()
        .id("devices-menu")
        .mb(m.space_2)
        .w(px(300.))
        .p(m.space_2)
        .rounded(m.radius_md)
        .border_1()
        .border_color(c.bar_border)
        .bg(c.panel)
        .shadow(vec![BoxShadow {
            color: c.bar_shadow,
            offset: point(px(0.), px(6.)),
            blur_radius: px(18.),
            spread_radius: px(0.),
            inset: false,
        }])
        .occlude()
        .on_mouse_down_out(move |_, _, cx| close.update(cx, |s, cx| s.close_devices(cx)))
        .child(
            div()
                .px(m.space_3)
                .py(m.space_1)
                .text_size(m.text_xs)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c.text_muted)
                .child(duckify_i18n::t("devices.this_computer")),
        )
        .child(item(
            "dev-default".into(),
            default_label,
            menu.selected.is_none(),
            None,
        ))
        .children(menu.outputs.iter().enumerate().map(|(i, name)| {
            item(
                SharedString::from(format!("dev-{i}")),
                name.clone(),
                menu.selected.as_ref() == Some(name),
                Some(name.clone()),
            )
        }));
    div()
        .flex_none()
        .flex()
        .flex_col()
        .items_end()
        .child(
            deferred(
                anchored()
                    .anchor(gpui::Anchor::BottomRight)
                    .snap_to_window_with_margin(px(8.))
                    .child(list),
            )
            .with_priority(2),
        )
        .child(button)
}

/// Najmanja širina trake na kojoj se prikazuje kvalitet zvuka.
const QUALITY_MIN_BAR_WIDTH: f32 = 1260.;

pub fn render(
    vm: &NowPlayingVm,
    shell: &Entity<ShellVm>,
    app: &AppHandle,
    t: &Theme,
    queue_open: bool,
    available_width: Pixels,
    devices: Option<(bool, Option<DevicesMenu>)>,
) -> impl IntoElement {
    // Oznaka kvaliteta staje desno tek kad ima mesta pored centra (koji je
    // ograničen na `bar_center_max_width`); u uskom prozoru ostaje samo ikonica.
    let show_quality = available_width >= px(QUALITY_MIN_BAR_WIDTH);
    let (c, m) = (t.colors, t.metrics.clone());

    // --- levo: omot, naslov, srce ---
    let like_id = vm.track.clone();
    let left = div()
        .flex()
        .flex_1()
        .flex_basis(Pixels::ZERO)
        .min_w(Pixels::ZERO)
        .items_center()
        .gap(m.space_3 + m.space_1)
        .child(
            Cover::new(vm.cover_seed.clone(), m.bar_cover)
                .url(vm.cover_url.clone())
                .radius(m.radius_sm + px(1.)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(Pixels::ZERO)
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .text_size(m.text_base)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text)
                        .child(vm.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(m.text_small)
                        .text_color(c.text_muted)
                        .child(vm.artist.clone()),
                ),
        )
        .when_some(like_id, |d, id| {
            let shell = shell.clone();
            d.child(
                IconButton::new(
                    "bar-like",
                    if vm.liked {
                        IconName::HeartFilled
                    } else {
                        IconName::Heart
                    },
                )
                .size(m.bar_button - px(2.))
                .icon_size(m.bar_icon)
                .pressed(vm.liked)
                .on_click(move |_, cx| shell.update(cx, |s, cx| s.toggle_like(id.clone(), cx))),
            )
        });

    // --- sredina: kontrole + napredak ---
    let a = app.clone();
    let shuffle = IconButton::new("bar-shuffle", IconName::Shuffle)
        .size(m.bar_button)
        .icon_size(m.bar_icon)
        .pressed(vm.shuffle)
        .on_click(move |_, _| a.toggle_shuffle());
    let a = app.clone();
    let prev = IconButton::new("bar-prev", IconName::Previous)
        .size(m.bar_button)
        .icon_size(m.icon_sm)
        .color(c.text)
        .on_click(move |_, _| a.previous());
    let a = app.clone();
    let play = IconButton::new(
        "bar-play",
        if vm.playing {
            IconName::Pause
        } else {
            IconName::Play
        },
    )
    .size(m.bar_play_button)
    .icon_size(m.bar_play_icon)
    .color(c.text)
    .on_click(move |_, _| a.toggle_pause());
    let a = app.clone();
    let next = IconButton::new("bar-next", IconName::Next)
        .size(m.bar_button)
        .icon_size(m.icon_sm)
        .color(c.text)
        .on_click(move |_, _| a.next());
    let a = app.clone();
    let repeat = IconButton::new(
        "bar-repeat",
        if vm.repeat == RepeatMode::One {
            IconName::RepeatOne
        } else {
            IconName::Repeat
        },
    )
    .size(m.bar_button)
    .icon_size(m.bar_icon)
    .pressed(vm.repeat != RepeatMode::Off)
    .on_click(move |_, _| a.cycle_repeat());

    let a = app.clone();
    let seek_vm = vm.clone();
    let progress = ThinSlider::new("bar-progress", vm.progress).on_change(move |f, _, _| {
        if let Some(pos) = seek_vm.seek_target(f) {
            a.seek(pos);
        }
    });
    let time = |s: String| {
        div()
            .flex_none()
            .min_w(px(38.))
            .text_size(m.text_small)
            .text_color(c.text_muted)
            .child(s)
    };
    let center = div()
        .flex()
        .flex_grow(2.)
        .flex_basis(Pixels::ZERO)
        .min_w(Pixels::ZERO)
        .max_w(m.bar_center_max_width)
        .items_center()
        .gap(m.space_1)
        .child(shuffle)
        .child(prev)
        .child(play)
        .child(next)
        .child(repeat)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w(Pixels::ZERO)
                .items_center()
                .gap(m.space_3)
                .ml(m.space_4 - m.space_1)
                .child(time(vm.position_text.clone()).flex().justify_end())
                .child(progress)
                .child(time(vm.duration_text.clone())),
        );

    // --- desno: jačina (+ red na Windows-u) ---
    let a = app.clone();
    let s2 = shell.clone();
    let right = div()
        .flex()
        .flex_1()
        .flex_basis(Pixels::ZERO)
        .min_w(Pixels::ZERO)
        .items_center()
        .justify_end()
        .gap(m.space_2)
        .when(t.is_windows(), |d| {
            let s3 = shell.clone();
            d.child(
                IconButton::new("bar-queue", IconName::Queue)
                    .size(m.bar_button)
                    .icon_size(m.bar_icon)
                    .pressed(queue_open)
                    .on_click(move |_, cx| s3.update(cx, |s, cx| s.toggle_queue(cx))),
            )
        })
        .when(vm.track.is_some(), |d| d.child(spotify_mark(t)))
        .when_some(vm.quality.clone(), |d, q| {
            if show_quality {
                d.child(quality_badge(q, t).mr(m.space_3))
            } else {
                d.child(quality_icon(q, t).mr(m.space_2))
            }
        })
        .when_some(devices, |d, (_, menu)| {
            d.child(devices_button(shell, menu, t))
        })
        .child(
            div()
                .id("bar-mute")
                .cursor_pointer()
                .on_click(move |_, _, cx| s2.update(cx, |s, cx| s.toggle_mute(cx)))
                .child(
                    Icon::new(if vm.volume <= 0.0 {
                        IconName::VolumeMute
                    } else {
                        IconName::Volume
                    })
                    .size(m.icon_md),
                ),
        )
        .child(
            ThinSlider::new("bar-volume", vm.volume)
                .width(m.bar_volume_width)
                .on_change(move |v, _, _| a.set_volume(v)),
        );

    // Lebdi iznad sadržaja i providna je; liste imaju donji razmak
    // (`bar_clearance`), pa poslednji red može da se odskroluje iznad nje.
    div()
        .id("player-bar")
        .absolute()
        .left(m.bar_margin_x)
        .right(m.bar_margin_x)
        .bottom(m.bar_margin_bottom)
        .h(m.bar_height)
        .flex()
        .items_center()
        .gap(m.space_4)
        .pl(m.space_3)
        .pr(m.space_4 - m.space_1)
        .rounded(m.radius_bar)
        .bg(c.bar)
        .border(px(0.5))
        .border_color(c.bar_border)
        // GPUI nema zamućenje pozadine, pa „mutno staklo“ glumimo: mekani oreol
        // boje trake oko nje utapa sadržaj koji prilazi traci, svetla unutrašnja
        // ivica daje staklen izgled, a tamna senka je odvaja od sadržaja.
        .shadow(vec![
            BoxShadow {
                color: c.bar.opacity(0.75),
                offset: point(px(0.), px(0.)),
                blur_radius: px(28.),
                spread_radius: px(6.),
                inset: false,
            },
            BoxShadow {
                color: c.bar_shadow,
                offset: point(px(0.), px(4.)),
                blur_radius: px(16.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: c.bar_border.opacity(0.6),
                offset: point(px(0.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            },
        ])
        // Klikovi kroz traku ne idu na sadržaj ispod nje.
        .occlude()
        .child(left)
        .child(center)
        .child(right)
}
