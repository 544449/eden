//! The launcher's one-line text field: the editing
//! a Win32 `EDIT` control does, as a
//! pure model the typed-path box and the Servers fields share. No window,
//! no clipboard: copy and cut return the text, paste is an [`LineEdit::insert`].
//!
//! - the caret sits between characters (`0..=len`, in `char`s); the anchor
//!   is the selection's other end, equal to the caret when nothing is
//!   selected;
//! - [`Motion`]: Left / Right by a character, by a word (Ctrl), Home / End;
//!   with Shift the anchor stays, else the selection collapses (Left / Right
//!   on a selection go to its near edge first);
//! - words break at whitespace; Ctrl+Right
//!   goes to the next word's start, Ctrl+Left to this or the previous
//!   word's start; a double-click selects the word and the spaces after it;
//! - typing, paste, Backspace and Delete replace the selection when there is
//!   one;
//! - undo is one level and toggles (`EM_UNDO`: a second undo redoes); a run
//!   of typing, or of erasing, is one step, ended by moving the caret;
//! - [`LineEdit::keep_visible`]: the horizontal scroll that keeps the caret
//!   in view, from widths the painter measures.

/// A caret move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// One character left.
    Left,
    /// One character right.
    Right,
    /// To this or the previous word's start (Ctrl+Left).
    WordLeft,
    /// To the next word's start (Ctrl+Right).
    WordRight,
    /// To the start.
    Home,
    /// To the end.
    End,
}

/// One edit, as the launcher's keys and pointer ask for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditOp {
    /// Typing or paste.
    Insert(String),
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// A caret move; `bool`: Shift held.
    Move(Motion, bool),
    /// Ctrl+A.
    SelectAll,
    /// Ctrl+X / Shift+Del (the caller copied the selection first).
    Cut,
    /// Ctrl+Z.
    Undo,
    /// A click (or a drag) at a char; `extend`: Shift held or dragging.
    Click {
        /// The char.
        at: usize,
        /// Keep the anchor.
        extend: bool,
    },
    /// A double-click at a char.
    SelectWord(usize),
}

/// What the current undo step is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Run {
    Typing,
    Erasing,
}

/// A one-line edit field's text, caret, selection, undo step and scroll.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineEdit {
    text: String,
    caret: usize,
    anchor: usize,
    /// The text and caret before the current undo step.
    undo: Option<(String, usize)>,
    run: Option<Run>,
    scroll: u32,
}

impl LineEdit {
    /// `text`, the caret at its end, nothing selected, no undo.
    pub fn new(text: &str) -> Self {
        let caret = text.chars().count();
        Self {
            text: text.to_owned(),
            caret,
            anchor: caret,
            ..Self::default()
        }
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The caret, in `char`s from the start.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The selection `(start, end)` in `char`s, `None` when empty.
    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.caret != self.anchor)
            .then(|| (self.caret.min(self.anchor), self.caret.max(self.anchor)))
    }

    /// The selected text (empty when nothing is selected).
    pub fn selected(&self) -> &str {
        self.selection().map_or("", |(s, e)| self.slice(s, e))
    }

    /// The text before char `n` (the painter measures it for the caret).
    pub fn before(&self, n: usize) -> &str {
        self.slice(0, n)
    }

    /// The scroll, in logical pixels the text is shifted left.
    pub fn scroll(&self) -> u32 {
        self.scroll
    }

    /// Types `text` over the selection (typing and paste).
    pub fn insert(&mut self, text: &str) {
        if text.is_empty() && self.selection().is_none() {
            return;
        }
        self.step(Run::Typing);
        self.erase_selection();
        let at = self.byte(self.caret);
        self.text.insert_str(at, text);
        self.caret = self.caret.saturating_add(text.chars().count());
        self.anchor = self.caret;
    }

    /// Backspace: the selection, else the character before the caret.
    pub fn backspace(&mut self) {
        if self.selection().is_none() {
            if self.caret == 0 {
                return;
            }
            self.anchor = self.caret.saturating_sub(1);
        }
        self.step(Run::Erasing);
        self.erase_selection();
    }

    /// Delete: the selection, else the character after the caret.
    pub fn delete(&mut self) {
        if self.selection().is_none() {
            if self.caret >= self.len() {
                return;
            }
            self.anchor = self.caret.saturating_add(1);
        }
        self.step(Run::Erasing);
        self.erase_selection();
    }

    /// Moves the caret; `select` (Shift) keeps the anchor.
    pub fn move_caret(&mut self, motion: Motion, select: bool) {
        self.run = None;
        let to = match (motion, self.selection(), select) {
            (Motion::Left, Some((start, _)), false) => start,
            (Motion::Right, Some((_, end)), false) => end,
            (Motion::Left, ..) => self.caret.saturating_sub(1),
            (Motion::Right, ..) => self.caret.saturating_add(1).min(self.len()),
            (Motion::WordLeft, ..) => self.word_left(self.caret),
            (Motion::WordRight, ..) => self.word_right(self.caret),
            (Motion::Home, ..) => 0,
            (Motion::End, ..) => self.len(),
        };
        self.caret = to;
        if !select {
            self.anchor = to;
        }
    }

    /// Carries out `op`.
    pub fn apply(&mut self, op: &EditOp) {
        match op {
            EditOp::Insert(text) => self.insert(text),
            EditOp::Backspace => self.backspace(),
            EditOp::Delete => self.delete(),
            EditOp::Move(motion, select) => self.move_caret(*motion, *select),
            EditOp::SelectAll => self.select_all(),
            EditOp::Cut => {
                let _ = self.cut();
            }
            EditOp::Undo => self.undo(),
            EditOp::Click { at, extend } => self.click(*at, *extend),
            EditOp::SelectWord(at) => self.select_word(*at),
        }
    }

    /// Ctrl+A.
    pub fn select_all(&mut self) {
        self.run = None;
        self.anchor = 0;
        self.caret = self.len();
    }

    /// A click at char `at`; `extend` (Shift) keeps the anchor. A drag is
    /// a click with `extend` from the press.
    pub fn click(&mut self, at: usize, extend: bool) {
        self.run = None;
        self.caret = at.min(self.len());
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// A double-click at char `at`: the word there and the spaces after it
    /// (on spaces: those spaces).
    pub fn select_word(&mut self, at: usize) {
        self.run = None;
        let at = at.min(self.len());
        let chars: Vec<char> = self.text.chars().collect();
        let space = |i: usize| chars.get(i).is_some_and(|c| c.is_whitespace());
        let on_space = at < chars.len() && space(at);
        let mut start = at;
        while start > 0 && space(start.saturating_sub(1)) == on_space {
            start = start.saturating_sub(1);
        }
        self.anchor = start;
        self.caret = if on_space {
            let mut end = at;
            while end < chars.len() && space(end) {
                end = end.saturating_add(1);
            }
            end
        } else {
            self.word_right(start)
        };
    }

    /// Ctrl+C / Ctrl+Ins: the selected text, `None` when nothing is selected.
    pub fn copy(&self) -> Option<String> {
        self.selection().map(|_| self.selected().to_owned())
    }

    /// Ctrl+X / Shift+Del: the selected text, removed.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.copy()?;
        self.step(Run::Erasing);
        self.erase_selection();
        self.run = None;
        Some(text)
    }

    /// Ctrl+Z: back to before the last step, or forward again after an undo.
    pub fn undo(&mut self) {
        self.run = None;
        if let Some((text, caret)) = self.undo.take() {
            let now = (std::mem::replace(&mut self.text, text), self.caret);
            self.caret = caret.min(self.len());
            self.anchor = self.caret;
            self.undo = Some(now);
        }
    }

    /// Starts the next [`Self::keep_visible`] from `scroll` (the one last
    /// drawn).
    pub fn set_scroll(&mut self, scroll: u32) {
        self.scroll = scroll;
    }

    /// Scrolls so the caret, `caret_x` logical pixels into a text
    /// `text_w` wide, shows in a view `view_w` wide; returns the scroll.
    pub fn keep_visible(&mut self, caret_x: u32, text_w: u32, view_w: u32) -> u32 {
        let most = text_w.saturating_sub(view_w);
        let mut scroll = self.scroll.min(most);
        if caret_x < scroll {
            scroll = caret_x;
        } else if caret_x > scroll.saturating_add(view_w) {
            scroll = caret_x.saturating_sub(view_w);
        }
        self.scroll = scroll;
        scroll
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn byte(&self, n: usize) -> usize {
        self.text
            .char_indices()
            .nth(n)
            .map_or(self.text.len(), |(b, _)| b)
    }

    fn slice(&self, start: usize, end: usize) -> &str {
        self.text
            .get(self.byte(start)..self.byte(end))
            .unwrap_or("")
    }

    /// Starts an undo step unless one of `run`'s kind is going on.
    fn step(&mut self, run: Run) {
        if self.run != Some(run) {
            self.undo = Some((self.text.clone(), self.caret));
            self.run = Some(run);
        }
    }

    fn erase_selection(&mut self) {
        if let Some((start, end)) = self.selection() {
            let range = self.byte(start)..self.byte(end);
            self.text.replace_range(range, "");
            self.caret = start;
            self.anchor = start;
        }
    }

    fn word_left(&self, from: usize) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let space = |i: usize| chars.get(i).is_some_and(|c| c.is_whitespace());
        let mut i = from;
        while i > 0 && space(i.saturating_sub(1)) {
            i = i.saturating_sub(1);
        }
        while i > 0 && !space(i.saturating_sub(1)) {
            i = i.saturating_sub(1);
        }
        i
    }

    fn word_right(&self, from: usize) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let space = |i: usize| chars.get(i).is_some_and(|c| c.is_whitespace());
        let mut i = from;
        while i < chars.len() && !space(i) {
            i = i.saturating_add(1);
        }
        while i < chars.len() && space(i) {
            i = i.saturating_add(1);
        }
        i
    }
}

#[cfg(test)]
mod tests;
