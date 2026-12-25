//! Text input field (search, settings).
//!
//! Typing, moving, selecting with the mouse and with Shift, copy, cut and paste.
//! Escape clears it. No IME. Emits [`TextFieldEvent::Changed`] after every change.

use crate::text_edit::{Step, TextEdit};
use crate::{Icon, IconName};
use duckify_theme::ActiveTheme;
use gpui::{
    actions, div, fill, point, prelude::*, relative, size, App, Bounds, ClipboardItem, Context,
    ElementId, Entity, EventEmitter, FocusHandle, Focusable, GlobalElementId, InspectorElementId,
    KeyBinding, KeyDownEvent, Keystroke, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, ShapedLine, SharedString, Style, TextAlign, TextRun, Window,
};

actions!(duckify, [Cut, Copy, Paste, SelectAll]);

/// Shortcuts of every text field. They are actions so that the macOS menu can show them.
pub fn text_field_key_bindings() -> Vec<KeyBinding> {
    let context = Some(TEXT_FIELD_CONTEXT);
    if cfg!(target_os = "macos") {
        vec![
            KeyBinding::new("cmd-x", Cut, context),
            KeyBinding::new("cmd-c", Copy, context),
            KeyBinding::new("cmd-v", Paste, context),
            KeyBinding::new("cmd-a", SelectAll, context),
        ]
    } else {
        vec![
            KeyBinding::new("ctrl-x", Cut, context),
            KeyBinding::new("ctrl-c", Copy, context),
            KeyBinding::new("ctrl-v", Paste, context),
            KeyBinding::new("ctrl-a", SelectAll, context),
        ]
    }
}

/// Ime key context-a dok je polje u fokusu (prečice poput razmaka se tada ne okidaju).
pub const TEXT_FIELD_CONTEXT: &str = "DuckifyInput";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    Changed(String),
    /// Enter.
    Submitted(String),
}

pub struct TextField {
    edit: TextEdit,
    placeholder: SharedString,
    hint: Option<SharedString>,
    /// Search icon on the left.
    icon: bool,
    /// Dots instead of the text (passwords).
    masked: bool,
    focus: FocusHandle,
    /// The mouse button is held after a press in the field.
    selecting: bool,
    /// How far long text is moved to the left to keep the cursor in view.
    scroll: Pixels,
    /// The text as last drawn, to find the character under the mouse.
    drawn: Option<(ShapedLine, Bounds<Pixels>)>,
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
            edit: TextEdit::default(),
            placeholder: placeholder.into(),
            hint: None,
            icon: true,
            masked: false,
            focus: cx.focus_handle(),
            selecting: false,
            scroll: Pixels::ZERO,
            drawn: None,
        }
    }

    /// Mali natpis desno (npr. "⌘F").
    pub fn with_hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Starts with this text, without a `Changed` event.
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.edit.set(text.into());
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
        self.edit.text()
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = text.into();
        if text != self.edit.text() {
            self.edit.set(text);
            self.changed(cx);
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Changed(self.edit.text().to_string()));
        cx.notify();
    }

    /// Runs `change` and tells about it if the text is different afterwards.
    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut TextEdit)) {
        let before = self.edit.text().to_string();
        change(&mut self.edit);
        if self.edit.text() != before {
            self.changed(cx);
        } else {
            cx.notify();
        }
    }

    /// `true` if the key is one the field uses.
    fn apply_key(edit: &mut TextEdit, k: &Keystroke, mac: bool, masked: bool) -> bool {
        let m = &k.modifiers;
        let word = if mac { m.alt } else { m.control };
        let step = match (word, mac && m.platform) {
            (_, true) => Step::Line,
            // Where the words of a password are is not shown.
            (true, _) if masked => Step::Line,
            (true, _) => Step::Word,
            _ => Step::Char,
        };
        match k.key.as_str() {
            "left" => edit.move_by(step, false, m.shift),
            "right" => edit.move_by(step, true, m.shift),
            "home" => edit.move_by(Step::Line, false, m.shift),
            "end" => edit.move_by(Step::Line, true, m.shift),
            "backspace" => edit.delete(step, false),
            "delete" => edit.delete(step, true),
            "escape" => edit.set(String::new()),
            _ => {
                // Alt (on Windows Ctrl+Alt) is how many keyboards type characters such as @.
                let plain = !m.platform && (!m.control || m.alt);
                match k.key_char.as_deref() {
                    Some(ch) if plain && !ch.chars().any(char::is_control) => edit.insert(ch),
                    _ => return false,
                }
            }
        }
        true
    }

    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.key == "enter" {
            cx.emit(TextFieldEvent::Submitted(self.edit.text().to_string()));
            cx.stop_propagation();
            return;
        }
        let (mac, masked) = (cfg!(target_os = "macos"), self.masked);
        let mut used = false;
        self.edit(cx, |edit| used = Self::apply_key(edit, k, mac, masked));
        if used {
            cx.stop_propagation();
        }
    }

    /// `false` = nothing to copy; a password never leaves the field.
    fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let selected = self.edit.selected();
        if self.masked || selected.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
        true
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if self.copy_selection(cx) {
            self.edit(cx, |edit| edit.insert(""));
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            return;
        };
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        self.edit(cx, |edit| edit.insert(&text));
    }

    /// The text on screen: dots for a password.
    fn shown(&self) -> SharedString {
        if self.masked {
            DOT.repeat(self.edit.text().chars().count()).into()
        } else {
            self.edit.text().to_string().into()
        }
    }

    /// Offset in the shown text for an offset in the real one.
    fn to_shown(&self, at: usize) -> usize {
        if self.masked {
            self.edit.text()[..at].chars().count() * DOT.len()
        } else {
            at
        }
    }

    /// Offset in the real text of the character nearest to `x` in the window.
    fn index_at(&self, x: Pixels) -> usize {
        let Some((line, bounds)) = &self.drawn else {
            return self.edit.text().len();
        };
        let at = line.closest_index_for_x(x - bounds.left() + self.scroll);
        if self.masked {
            let text = self.edit.text();
            text.char_indices()
                .nth(at / DOT.len())
                .map_or(text.len(), |(i, _)| i)
        } else {
            at
        }
    }

    fn on_mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let at = self.index_at(e.position.x);
        match e.click_count {
            2 if !self.masked => self.edit.select_word(at),
            0 | 1 => {
                self.edit.move_to(at, e.modifiers.shift);
                self.selecting = true;
            }
            _ => self.edit.select_all(),
        }
        cx.notify();
    }
}

/// Stands for one character of a password.
const DOT: &str = "•";

/// Width of the cursor.
const CARET: Pixels = gpui::px(1.);

/// Draws the text of a field with its cursor and selection.
struct FieldText(Entity<TextField>);

struct FieldPaint {
    line: ShapedLine,
    selection: Option<PaintQuad>,
    caret: Option<PaintQuad>,
}

/// The scroll that keeps the cursor in view and leaves no needless gap on the right.
fn scroll_to(scroll: Pixels, cursor: Pixels, text: Pixels, view: Pixels) -> Pixels {
    let most = (text + CARET - view).max(Pixels::ZERO);
    scroll
        .max(cursor + CARET - view)
        .min(cursor)
        .clamp(Pixels::ZERO, most)
}

impl Element for FieldText {
    type RequestLayoutState = ();
    type PrepaintState = FieldPaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> FieldPaint {
        let colors = cx.theme().colors;
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        self.0.update(cx, |field, _| {
            let shown = field.shown();
            let run = TextRun {
                len: shown.len(),
                font: style.font(),
                color: style.color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(shown, font_size, &[run], None);
            let focused = field.focus.is_focused(window);
            let cursor = line.x_for_index(field.to_shown(field.edit.cursor()));
            field.scroll = if focused {
                scroll_to(field.scroll, cursor, line.width(), bounds.size.width)
            } else {
                Pixels::ZERO
            };
            let left = bounds.left() - field.scroll;
            let selected = field.edit.selection();
            let selection = (focused && !selected.is_empty()).then(|| {
                let from = line.x_for_index(field.to_shown(selected.start));
                let to = line.x_for_index(field.to_shown(selected.end));
                fill(
                    Bounds::from_corners(
                        point(left + from, bounds.top()),
                        point(left + to, bounds.bottom()),
                    ),
                    colors.accent.alpha(0.4),
                )
            });
            let caret = (focused && selected.is_empty()).then(|| {
                fill(
                    Bounds::new(
                        point(left + cursor, bounds.top()),
                        size(CARET, bounds.size.height),
                    ),
                    colors.accent_text,
                )
            });
            FieldPaint {
                line,
                selection,
                caret,
            }
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        paint: &mut FieldPaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(selection) = paint.selection.take() {
            window.paint_quad(selection);
        }
        let (scroll, selecting) = {
            let field = self.0.read(cx);
            (field.scroll, field.selecting)
        };
        let origin = point(bounds.left() - scroll, bounds.top());
        let height = window.line_height();
        // A glyph that cannot be drawn is no reason to lose the field.
        let _ = paint
            .line
            .paint(origin, height, TextAlign::Left, None, window, cx);
        if let Some(caret) = paint.caret.take() {
            window.paint_quad(caret);
        }
        let line = paint.line.clone();
        self.0
            .update(cx, |field, _| field.drawn = Some((line, bounds)));
        if selecting {
            // On the window, because the mouse may leave the field during a drag.
            let field = self.0.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, _, _, cx| {
                field.update(cx, |field, cx| {
                    if e.pressed_button == Some(MouseButton::Left) {
                        let at = field.index_at(e.position.x);
                        field.edit.move_to(at, true);
                    } else {
                        field.selecting = false;
                    }
                    cx.notify();
                });
            });
            let field = self.0.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                field.update(cx, |field, cx| {
                    field.selecting = false;
                    cx.notify();
                });
            });
        }
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (c, m) = (t.colors, t.metrics.clone());
        let focused = self.focus.is_focused(window);
        let row = div()
            .flex()
            .flex_1()
            .min_w(Pixels::ZERO)
            .items_center()
            .overflow_hidden()
            .text_color(c.text)
            .map(|d| {
                if !self.edit.text().is_empty() {
                    return d.child(FieldText(cx.entity()));
                }
                let caret = div()
                    .flex_none()
                    .w(CARET)
                    .h(m.text_base + m.space_1)
                    .bg(c.accent_text);
                d.when(focused, |d| d.child(caret)).child(
                    div()
                        .truncate()
                        .text_color(c.text_muted)
                        .child(self.placeholder.clone()),
                )
            });
        div()
            .id("text-field")
            .key_context(TEXT_FIELD_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                this.copy_selection(cx);
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.edit(cx, TextEdit::select_all);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .flex()
            .items_center()
            .gap(m.space_2 + m.space_1)
            .w_full()
            .h(m.search_height)
            .px(m.space_4 - m.space_1)
            .rounded(m.control_radius(m.search_height))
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
    use super::{scroll_to, TextEdit, TextField};
    use gpui::{px, Keystroke, Modifiers};

    fn press(edit: &mut TextEdit, key: &str, modifiers: Modifiers, mac: bool) -> bool {
        let key_char = (key.chars().count() == 1).then(|| key.to_string());
        let k = Keystroke {
            modifiers,
            key: key.into(),
            key_char,
        };
        TextField::apply_key(edit, &k, mac, false)
    }

    #[test]
    fn typing_and_editing() {
        let mut e = TextEdit::default();
        let plain = Modifiers::default();
        assert!(press(&mut e, "a", plain, true));
        assert!(press(&mut e, "š", plain, true));
        assert_eq!(e.text(), "aš");
        assert!(press(&mut e, "backspace", plain, true));
        assert_eq!(e.text(), "a");
        // Cmd/Ctrl combinations type no text.
        assert!(!press(&mut e, "f", Modifiers::command(), true));
        assert!(!press(&mut e, "f", Modifiers::control(), false));
        assert_eq!(e.text(), "a");
        assert!(press(&mut e, "escape", plain, true));
        assert_eq!(e.text(), "");
    }

    #[test]
    fn each_platform_has_its_own_keys_for_words_and_line_ends() {
        let mut e = TextEdit::default();
        e.set("daft punk".into());
        press(&mut e, "left", Modifiers::alt(), true);
        assert_eq!(e.cursor(), 5);
        press(&mut e, "left", Modifiers::command(), true);
        assert_eq!(e.cursor(), 0);
        press(&mut e, "right", Modifiers::control(), false);
        assert_eq!(e.cursor(), 4);
        press(&mut e, "end", Modifiers::shift(), false);
        assert_eq!(e.selected(), " punk");
    }

    #[test]
    fn long_text_scrolls_with_the_cursor() {
        let scroll = |now, cursor, text| scroll_to(px(now), px(cursor), px(text), px(100.));
        assert_eq!(scroll(0., 50., 50.), px(0.));
        assert_eq!(scroll(0., 300., 300.), px(201.));
        assert_eq!(scroll(201., 250., 300.), px(201.));
        assert_eq!(scroll(201., 20., 300.), px(20.));
        // Deleting text leaves no gap behind it.
        assert_eq!(scroll(201., 150., 150.), px(51.));
    }
}
