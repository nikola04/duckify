//! New version of Duckify: the dialog, and the section in Settings.

use super::dialog::{self, Dialog};
use super::section_label;
use super::settings::row;
use crate::shell_vm::ShellVm;
use crate::vm::{update_line, UpdateDialogVm, UpdateLine};
use crate::UpdateHook;
use duckify_components::{PillButton, PillStyle, Spinner, Switch};
use duckify_i18n::t as t_;
use duckify_theme::Theme;
use gpui::{div, prelude::*, AnyElement, App, Div, Entity};
use std::sync::Arc;

/// `closing`: how far the fade-out is (0..1), `None` while the dialog is open.
pub fn render(
    vm: &UpdateDialogVm,
    closing: Option<f32>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let buttons = [
        ("update-cancel", &vm.cancel, PillStyle::Secondary),
        ("update-primary", &vm.primary, PillStyle::Primary),
    ];
    let buttons = buttons.into_iter().filter_map(|(id, button, style)| {
        let (label, action) = button.clone()?;
        let shell = shell.clone();
        Some(
            PillButton::new(id, label)
                .compact()
                .style(style)
                .on_click(move |_, cx| shell.update(cx, |s, cx| s.update_action(action, cx))),
        )
    });
    let sign = vm.waiting.then(|| {
        Spinner::new("update-waiting")
            .size(t.metrics.icon_md)
            .into_any_element()
    });
    let dialog = Dialog {
        sign,
        title: vm.title.clone(),
        text: vm.text.clone(),
        buttons: buttons.collect(),
    };
    dialog::render(dialog, closing, t, cx)
}

/// Settings: whether updates come by themselves, and a check on request.
pub fn section(updates: &Arc<dyn UpdateHook>, shell: &Entity<ShellVm>, t: &Theme) -> Div {
    let m = &t.metrics;
    let toggle = updates.clone();
    let switch = Switch::new("updates-switch", updates.automatic()).on_toggle(move |on, _, cx| {
        toggle.set_automatic(on);
        cx.refresh_windows();
    });
    let (news, button) = update_line(&updates.status());
    let button = button.map(|(label, does)| {
        let (updates, shell) = (updates.clone(), shell.clone());
        PillButton::new("updates-button", label)
            .compact()
            .style(match does {
                UpdateLine::Check => PillStyle::Secondary,
                UpdateLine::Show => PillStyle::Primary,
            })
            .on_click(move |_, cx| match does {
                UpdateLine::Check => updates.check(),
                UpdateLine::Show => shell.update(cx, |s, cx| s.show_update(cx)),
            })
    });
    div()
        .flex()
        .flex_col()
        .child(
            section_label(t, t_("update.title"))
                .mt(m.space_8)
                .px(m.space_3),
        )
        .child(row(t, &t_("update.automatic"), switch))
        .child(
            div()
                .px(m.space_3)
                .pb(m.space_2)
                .text_size(m.text_small)
                .text_color(t.colors.text_muted)
                .child(t_("update.automatic_hint")),
        )
        .child(row(t, &news, div().children(button)))
}
