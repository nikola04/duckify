//! Login and logout dialog.

use super::dialog::{self, Dialog};
use crate::shell_vm::ShellVm;
use crate::vm::{AuthDialogVm, AuthTone};
use duckify_components::{Icon, IconName, PillButton, PillStyle, Spinner};
use duckify_theme::Theme;
use gpui::{prelude::*, AnyElement, App, Entity};

/// `closing`: how far the fade-out is (0..1), `None` while the dialog is open.
pub fn render(
    vm: &AuthDialogVm,
    closing: Option<f32>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let button = |id: &'static str, (label, action): &(String, _), style| {
        let (shell, action) = (shell.clone(), crate::vm::AuthAction::clone(action));
        PillButton::new(id, label.clone())
            .compact()
            .style(style)
            .on_click(move |_, cx| shell.update(cx, |s, cx| s.auth_action(action.clone(), cx)))
    };
    let sign = match vm.tone {
        AuthTone::Waiting => Some(
            Spinner::new("auth-waiting")
                .size(m.icon_md)
                .into_any_element(),
        ),
        AuthTone::Warning => Some(
            Icon::new(IconName::Warning)
                .size(m.icon_md)
                .color(c.danger)
                .into_any_element(),
        ),
        AuthTone::Question => None,
    };
    let mut buttons = vec![button("auth-cancel", &vm.cancel, PillStyle::Secondary)];
    buttons.extend(
        vm.extra
            .as_ref()
            .map(|b| button("auth-extra", b, PillStyle::Secondary)),
    );
    buttons.push(button("auth-primary", &vm.primary, PillStyle::Primary));
    let dialog = Dialog {
        sign,
        title: vm.title.clone(),
        text: vm.text.clone(),
        buttons,
    };
    dialog::render(dialog, closing, t, cx)
}
