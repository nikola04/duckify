//! Jednostavno polje za unos teksta (pretraga, podešavanja).
//!
//! Podržava kucanje, lepljenje, Backspace i Escape (briše). Bez selekcije i IME-a; dovoljno za
//! upit pretrage. Emituje [`TextFieldEvent::Changed`] posle svake izmene.

use crate::{Icon, IconName};
use duckify_theme::ActiveTheme;
use gpui::{
    div, prelude::*, App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Pixels,
    SharedString, Window,
};

/// Ime key context-a dok je polje u fokusu (prečice poput razmaka se tada ne okidaju).
pub const TEXT_FIELD_CONTEXT: &str = "DuckifyInput";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    Changed(String),
    /// Enter.
    Submitted(String),
}

pub struct TextField {
    text: String,
    placeholder: SharedString,
    hint: Option<SharedString>,
    /// Search icon on the left.
    icon: bool,
    /// Dots instead of the text (passwords).
    masked: bool,
    focus: FocusHandle,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>) -> Self {
        Self {
            text: String::new(),
            placeholder: placeholder.into(),
            hint: None,
            icon: true,
            masked: false,
            focus: cx.focus_handle(),
        }
    }

    /// Mali natpis desno (npr. "⌘F").
    pub fn with_hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn without_icon(mut self) -> Self {
        self.icon = false;
        self
    }

    pub fn set_masked(&mut self) {
        self.masked = true;
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = text.into();
        if text != self.text {
            self.text = text;
            cx.emit(TextFieldEvent::Changed(self.text.clone()));
            cx.notify();
        }
    }

    /// Primeni jedan pritisak tastera na tekst. Vraća `true` ako je obrađen.
    pub(crate) fn apply_key(
        text: &mut String,
        key: &str,
        key_char: Option<&str>,
        plain: bool,
    ) -> bool {
        match key {
            "backspace" => {
                text.pop();
                true
            }
            "escape" => {
                text.clear();
                true
            }
            _ => match key_char {
                Some(ch) if plain && !ch.chars().any(char::is_control) => {
                    text.push_str(ch);
                    true
                }
                _ => false,
            },
        }
    }

    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.key == "enter" {
            cx.emit(TextFieldEvent::Submitted(self.text.clone()));
            cx.stop_propagation();
            return;
        }
        if k.key == "v" && k.modifiers.secondary(cx) {
            let pasted = cx.read_from_clipboard().and_then(|c| c.text());
            let mut text = self.text.clone();
            text.extend(
                pasted
                    .iter()
                    .flat_map(|p| p.chars().filter(|c| !c.is_control())),
            );
            self.set_text(text, cx);
            cx.stop_propagation();
            return;
        }
        // Alt (on Windows Ctrl+Alt) is how many keyboards type characters such as @.
        let plain = !k.modifiers.platform && (!k.modifiers.control || k.modifiers.alt);
        let before = self.text.clone();
        if Self::apply_key(&mut self.text, &k.key, k.key_char.as_deref(), plain) {
            cx.stop_propagation();
            if self.text != before {
                cx.emit(TextFieldEvent::Changed(self.text.clone()));
                cx.notify();
            }
        }
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (t.colors, t.metrics.clone());
        let focused = self.focus.is_focused(window);
        let empty = self.text.is_empty();
        let shown: SharedString = if empty {
            self.placeholder.clone()
        } else if self.masked {
            "•".repeat(self.text.chars().count()).into()
        } else {
            self.text.clone().into()
        };
        let caret = div()
            .flex_none()
            .w(Pixels::from(1.))
            .h(m.text_base + m.space_1)
            .bg(c.accent_text);
        let label = div()
            .truncate()
            .text_color(if empty { c.text_muted } else { c.text })
            .child(shown);
        let row = div()
            .flex()
            .flex_1()
            .min_w(Pixels::ZERO)
            .items_center()
            .overflow_hidden()
            .map(|d| match (focused, empty) {
                (true, true) => d.child(caret).child(label),
                (true, false) => d.child(label).child(caret),
                _ => d.child(label),
            });
        div()
            .id("text-field")
            .key_context(TEXT_FIELD_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .items_center()
            .gap(m.space_2 + m.space_1)
            .w_full()
            .h(m.search_height)
            .px(m.space_4 - m.space_1)
            .rounded(if t.is_windows() {
                m.radius_lg
            } else {
                m.search_height / 2.
            })
            .bg(c.fill)
            .text_size(m.text_base)
            .when(focused, |d| d.border_1().border_color(c.focus_ring))
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus.focus(window, cx);
                // The window takes the focus on any other click.
                cx.stop_propagation();
                cx.notify();
            }))
            .when(self.icon, |d| {
                d.child(Icon::new(IconName::Search).size(m.icon_sm))
            })
            .child(row)
            .when_some(self.hint.clone(), |d, hint| {
                d.child(
                    div()
                        .text_size(m.text_xs)
                        .text_color(c.text_muted)
                        .child(hint),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::TextField;

    #[test]
    fn typing_and_editing() {
        let mut s = String::new();
        assert!(TextField::apply_key(&mut s, "a", Some("a"), true));
        assert!(TextField::apply_key(&mut s, "š", Some("š"), true));
        assert_eq!(s, "aš");
        assert!(TextField::apply_key(&mut s, "backspace", None, true));
        assert_eq!(s, "a");
        // Cmd/Ctrl kombinacije ne kucaju tekst.
        assert!(!TextField::apply_key(&mut s, "f", Some("f"), false));
        assert_eq!(s, "a");
        assert!(TextField::apply_key(&mut s, "escape", None, true));
        assert!(s.is_empty());
    }
}
