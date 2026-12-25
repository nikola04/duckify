//! Text with a cursor and a selection: the editing behind [`crate::TextField`], without drawing.

use std::ops::Range;

/// How far a cursor key or Backspace reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Char,
    Word,
    Line,
}

/// Positions are byte offsets on character boundaries.
#[derive(Clone, Debug, Default)]
pub(crate) struct TextEdit {
    text: String,
    /// Where the selection began; the same as `cursor` when nothing is selected.
    anchor: usize,
    cursor: usize,
}

impl TextEdit {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }

    /// Replaces everything; the cursor goes to the end.
    pub fn set(&mut self, text: String) {
        self.text = text;
        self.move_to(self.text.len(), false);
    }

    /// Puts `new` in place of the selection, or at the cursor.
    pub fn insert(&mut self, new: &str) {
        let range = self.selection();
        self.text.replace_range(range.clone(), new);
        self.move_to(range.start + new.len(), false);
    }

    /// `select` keeps the other end of the selection where it is.
    pub fn move_to(&mut self, at: usize, select: bool) {
        self.cursor = self.boundary(at);
        if !select {
            self.anchor = self.cursor;
        }
    }

    pub fn move_by(&mut self, step: Step, forward: bool, select: bool) {
        let range = self.selection();
        // An arrow without Shift first leaves the selection, at the side it points to.
        let at = if !select && step == Step::Char && !range.is_empty() {
            if forward {
                range.end
            } else {
                range.start
            }
        } else {
            self.reach(step, forward)
        };
        self.move_to(at, select);
    }

    /// Deletes the selection, or `step` from the cursor when nothing is selected.
    pub fn delete(&mut self, step: Step, forward: bool) {
        if self.selection().is_empty() {
            self.cursor = self.reach(step, forward);
        }
        self.insert("");
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    /// Selects the word at `at`, or the gap between two words.
    pub fn select_word(&mut self, at: usize) {
        let at = self.boundary(at);
        let in_word = |c: char| c.is_alphanumeric();
        let Some(kind) = self.text[at..]
            .chars()
            .next()
            .or_else(|| self.text[..at].chars().next_back())
            .map(in_word)
        else {
            return;
        };
        let same = |c: char| in_word(c) == kind;
        self.anchor = self.text[..at].trim_end_matches(same).len();
        self.cursor = self.text.len() - self.text[at..].trim_start_matches(same).len();
    }

    fn reach(&self, step: Step, forward: bool) -> usize {
        let (before, after) = self.text.split_at(self.cursor);
        let gap = |c: char| !c.is_alphanumeric();
        match (step, forward) {
            (Step::Char, true) => self.cursor + after.chars().next().map_or(0, char::len_utf8),
            (Step::Char, false) => {
                self.cursor - before.chars().next_back().map_or(0, char::len_utf8)
            }
            (Step::Word, true) => {
                let rest = after
                    .trim_start_matches(gap)
                    .trim_start_matches(char::is_alphanumeric);
                self.text.len() - rest.len()
            }
            (Step::Word, false) => before
                .trim_end_matches(gap)
                .trim_end_matches(char::is_alphanumeric)
                .len(),
            (Step::Line, true) => self.text.len(),
            (Step::Line, false) => 0,
        }
    }

    fn boundary(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }
}

#[cfg(test)]
mod tests {
    use super::{Step, TextEdit};

    fn edit(text: &str) -> TextEdit {
        let mut e = TextEdit::default();
        e.set(text.into());
        e
    }

    #[test]
    fn typing_goes_where_the_cursor_is() {
        let mut e = edit("aš");
        e.move_by(Step::Char, false, false);
        e.insert("b");
        assert_eq!((e.text(), e.cursor()), ("abš", 2));
        e.delete(Step::Char, true);
        assert_eq!(e.text(), "ab");
        e.delete(Step::Char, false);
        e.delete(Step::Char, false);
        e.delete(Step::Char, false);
        assert_eq!((e.text(), e.cursor()), ("", 0));
    }

    #[test]
    fn the_selection_is_replaced_and_deleted_whole() {
        let mut e = edit("daft punk");
        e.move_by(Step::Word, false, true);
        assert_eq!(e.selected(), "punk");
        e.insert("š");
        assert_eq!(e.text(), "daft š");
        e.select_all();
        assert_eq!(e.selected(), "daft š");
        e.delete(Step::Char, false);
        assert_eq!(e.text(), "");
    }

    #[test]
    fn an_arrow_leaves_the_selection_at_its_side() {
        let mut e = edit("abc");
        e.select_all();
        e.move_by(Step::Char, false, false);
        assert_eq!((e.cursor(), e.selected()), (0, ""));
        e.select_all();
        e.move_by(Step::Char, true, false);
        assert_eq!((e.cursor(), e.selected()), (3, ""));
    }

    #[test]
    fn words_and_line_ends() {
        let mut e = edit("one, two");
        e.move_by(Step::Word, false, false);
        assert_eq!(e.cursor(), 5);
        e.move_by(Step::Word, false, false);
        assert_eq!(e.cursor(), 0);
        e.move_by(Step::Word, true, false);
        assert_eq!(e.cursor(), 3);
        e.delete(Step::Line, true);
        assert_eq!(e.text(), "one");
        e.delete(Step::Line, false);
        assert_eq!(e.text(), "");
    }

    #[test]
    fn a_double_click_selects_a_word() {
        let mut e = edit("žuta kuća");
        e.select_word(1);
        assert_eq!(e.selected(), "žuta");
        e.select_word(e.text().len());
        assert_eq!(e.selected(), "kuća");
        let mut empty = edit("");
        empty.select_word(0);
        assert_eq!(empty.selected(), "");
    }
}
