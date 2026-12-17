//! Podešavanja: nalog, izgled, zvuk, prečice.

use super::section_label;
use crate::shell_vm::ShellVm;
use crate::vm::SettingsVm;
use duckify_components::{PillButton, PillStyle};
use duckify_theme::{Appearance, Theme};
use gpui::{div, prelude::*, Div, Entity, FontWeight, SharedString};

fn row(t: &Theme, label: &str, value: impl IntoElement) -> Div {
    let (c, m) = (t.colors, t.metrics.clone());
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(m.space_4)
        .min_h(m.row_height)
        .py(m.space_2)
        .border_b_1()
        .border_color(c.separator)
        .text_size(m.text_base)
        .child(div().text_color(c.text).child(label.to_string()))
        .child(value)
}

pub fn render(vm: &SettingsVm, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let muted = |s: String| div().text_color(c.text_muted).child(s);

    let s1 = shell.clone();
    let account_action = if vm.logged_in {
        PillButton::new("logout", "Odjavi se").on_click(move |_, cx| s1.read(cx).app().logout())
    } else {
        PillButton::new(
            "login",
            if vm.busy {
                "Prijavljivanje…"
            } else {
                "Prijavi se"
            },
        )
        .style(PillStyle::Primary)
        .on_click(move |_, cx| s1.read(cx).app().login())
    };

    let theme_btn = |ap: Appearance, label: &'static str| {
        let shell = shell.clone();
        PillButton::new(label, label)
            .style(if vm.appearance == ap {
                PillStyle::Primary
            } else {
                PillStyle::Secondary
            })
            .on_click(move |_, cx| shell.update(cx, |s, cx| s.set_appearance(ap, cx)))
    };

    let p = t.platform.shortcut_prefix();
    let shortcuts: [(SharedString, &str); 6] = [
        ("Razmak".into(), "Pusti / pauziraj"),
        ("← / →".into(), "Premotaj 5 s"),
        (format!("{p}F").into(), "Pretraga"),
        (format!("{p}L").into(), "Omiljene pesme"),
        (format!("{p}→ / {p}←").into(), "Sledeća / prethodna"),
        (format!("{p}[ / {p}]").into(), "Nazad / napred"),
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
                .child("Podešavanja"),
        )
        .child(section_label(t, "Nalog").mt(m.space_4))
        .child(row(
            t,
            &vm.account,
            div()
                .flex()
                .items_center()
                .gap(m.space_3)
                .when_some(vm.premium, |d, p| {
                    d.child(muted(if p {
                        "Premium".into()
                    } else {
                        "Besplatan".into()
                    }))
                })
                .child(account_action),
        ))
        .child(section_label(t, "Izgled").mt(m.space_4))
        .child(row(
            t,
            "Tema",
            div()
                .flex()
                .gap(m.space_3)
                .child(theme_btn(Appearance::Dark, "Tamna"))
                .child(theme_btn(Appearance::Light, "Svetla")),
        ))
        .child(section_label(t, "Zvuk").mt(m.space_4))
        .child(row(t, "Izlazni uređaj", muted(vm.device.clone())))
        .child(section_label(t, "Prečice").mt(m.space_4))
        .children(
            shortcuts
                .into_iter()
                .map(|(k, v)| row(t, v, muted(k.to_string()))),
        )
}
