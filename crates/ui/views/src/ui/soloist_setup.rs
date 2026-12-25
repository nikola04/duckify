//! Setup guide of Soloist: its dialogs, and the mark on its section in Settings.

use super::dialog::{self, Dialog};
use crate::shell_vm::ShellVm;
use crate::vm::{SetupAction, SetupDialogVm};
use duckify_components::{Icon, IconName, PillButton, PillStyle, Spinner};
use duckify_theme::Theme;
use gpui::{prelude::*, AnyElement, App, Entity, ScrollAnchor};
use std::time::Instant;

/// How long the section stays marked, and how long the mark then takes to fade.
const MARK_SECS: f32 = 1.2;
const MARK_OUT_SECS: f32 = 0.5;

/// Highlight that shows where to go on in Settings.
pub struct Mark {
    /// 0..1
    pub strength: f32,
    pub anchor: ScrollAnchor,
}

pub fn mark_strength(since: Instant) -> f32 {
    strength(since.elapsed().as_secs_f32())
}

fn strength(secs: f32) -> f32 {
    (1. - (secs - MARK_SECS) / MARK_OUT_SECS).clamp(0., 1.)
}

/// `closing`: how far the fade-out is (0..1), `None` while the dialog is open.
pub fn render(
    vm: &SetupDialogVm,
    closing: Option<f32>,
    shell: &Entity<ShellVm>,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let (c, m) = (t.colors, &t.metrics);
    let button = |id: &'static str, (label, action): &(String, SetupAction), style| {
        let (shell, action) = (shell.clone(), *action);
        PillButton::new(id, label.clone())
            .compact()
            .style(style)
            .on_click(move |_, cx| shell.update(cx, |s, cx| s.setup_action(action, cx)))
    };
    let sign = if vm.waiting {
        Some(
            Spinner::new("setup-waiting")
                .size(m.icon_md)
                .into_any_element(),
        )
    } else {
        vm.done.then(|| {
            Icon::new(IconName::Check)
                .size(m.icon_md)
                .color(c.accent_text)
                .into_any_element()
        })
    };
    let mut buttons = Vec::new();
    buttons.extend(
        vm.cancel
            .as_ref()
            .map(|b| button("setup-cancel", b, PillStyle::Secondary)),
    );
    buttons.push(button("setup-primary", &vm.primary, PillStyle::Primary));
    let dialog = Dialog {
        sign,
        title: vm.title.clone(),
        text: vm.text.clone(),
        buttons,
    };
    dialog::render(dialog, closing, t, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_stays_and_then_fades() {
        assert_eq!(strength(0.), 1.);
        assert_eq!(strength(1.), 1.);
        assert!((0.1..0.9).contains(&strength(1.4)));
        assert_eq!(strength(2.), 0.);
    }
}
