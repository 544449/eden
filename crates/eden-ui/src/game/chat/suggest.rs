//! The command suggestions under the message edit: while a `/` line is
//! typed, the commands that match it, then the command's arguments
//! (`eden_client::qol::command_list`) in a [`SuggestList`].
//!
//! The client suggests nothing. The list never sends: Up and Down choose a row, Tab, Right at the
//! line's end or a click writes it into the edit, Escape closes the list, and Enter sends the line
//! as typed, as without it. After Up or Down the edit shows the rest of the chosen row in grey, and
//! Enter takes that row: it sends the line it makes, or only writes it while an argument is still
//! to come ([`command_list::sendable`]). A list of one row has nothing to choose, so there Up and
//! Down write it too. An arrow that would write what is typed already, and every key while the list
//! is closed, does what it does without the list. The typed line is the player's: never logged, and
//! `Debug` prints none of it.

use eden_client::qol::command_list::{self, About, Context, Hint, Need, Part, Suggestions};
use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};

use super::super::text::LabelText;
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::suggest_list::{
    DESKTOP_PITCH, MOBILE_PITCH, Piece, Row, SuggestList, place,
};
use super::super::{FrameId, KeyEvent, Notify, Tree, UiKey};
use super::ChatWindow;

/// The suggestions' state.
#[derive(Default, PartialEq)]
pub(super) struct Suggest {
    /// What the running client adds to the command list.
    context: Context,
    /// The line last looked up.
    line: Vec<u16>,
    /// The context is an earlier line's, or still short of values: it is
    /// asked again next frame.
    stale: bool,
    /// What it found.
    now: Option<Suggestions>,
    /// The open list.
    list: Option<FrameId>,
}

/// Holds the typed line: whether the list is open only.
impl std::fmt::Debug for Suggest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Suggest")
            .field("open", &self.list.is_some())
            .finish_non_exhaustive()
    }
}

/// A literal as a label.
fn literal(text: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(text))
}

/// The hint's pieces: the command, then each argument in its brackets.
fn pieces(hint: &Hint) -> Vec<Piece> {
    let command = Piece {
        text: vec![literal(&format!("/{}", hint.command))],
        lit: false,
    };
    let parts = hint.parts.iter().enumerate().map(|(i, part)| {
        let text = match *part {
            Part::Word(word) => vec![literal(word)],
            Part::Arg(name, need, range) => {
                let (open, close) = match need {
                    Need::Required => ("<", ">"),
                    Need::Optional => ("[", "]"),
                    Need::Rest => ("<", ">..."),
                };
                let close = match range {
                    Some((low, high)) => format!(" {low}-{high}{close}"),
                    None => close.to_owned(),
                };
                vec![literal(open), LabelText::eden(name), literal(&close)]
            }
        };
        Piece {
            text,
            lit: hint.current == Some(i),
        }
    });
    std::iter::once(command).chain(parts).collect()
}

/// The found letters' colour, on the plain rows and on the chosen one.
const FOUND: [u8; 4] = [0xff, 0xa8, 0x28, 0xff];

/// `text` between `before` and `after` as a label, the letters `typed` finds
/// in it in [`FOUND`].
fn found_in(typed: &str, [before, text, after]: [&str; 3]) -> LabelText {
    let found = command_list::matched(typed, text);
    let plain = |s: &str| s.chars().map(|c| (c, false)).collect::<Vec<_>>();
    let marked = text
        .chars()
        .enumerate()
        .map(|(i, c)| (c, found.contains(&i)));
    let letters = (plain(before).into_iter().chain(marked)).chain(plain(after));
    let mut runs: Vec<TextRun> = Vec::new();
    let mut last = None;
    for (c, lit) in letters {
        if last == Some(lit)
            && let Some(RunContent::Text(held)) = runs.last_mut().map(|run| &mut run.content)
        {
            held.push(c);
            continue;
        }
        last = Some(lit);
        runs.push(TextRun {
            content: RunContent::Text(vec![c]),
            style: RunStyle {
                colour: lit.then_some(FOUND),
                ..RunStyle::default()
            },
            break_before: Break::None,
            indent: 0,
            bullet: false,
        });
    }
    LabelText::Authored(RichText {
        runs,
        anchors: Vec::new(),
    })
}

/// The suggestions as the list's rows, the letters that found each lit.
fn rows(found: &Suggestions) -> Vec<Row> {
    let typed = &found.typed;
    found
        .rows
        .iter()
        .map(|s| Row {
            name: match s.by {
                Some(other) => found_in(typed, [&format!("{} (", s.label), other, ")"]),
                None => found_in(typed, ["", &s.label, ""]),
            },
            about: match &s.about {
                About::None => None,
                About::Text(text) => Some(LabelText::eden(*text)),
                // A value's note finds it too, by letters that stand together;
                // what an alias stands for does not.
                About::Literal(note)
                    if found.hint.is_some() && note.to_lowercase().contains(typed.as_str()) =>
                {
                    Some(found_in(typed, ["", note, ""]))
                }
                About::Literal(stands_for) => Some(literal(stands_for)),
            },
        })
        .collect()
}

impl ChatWindow {
    /// Each frame and before a key: the list follows the typed line. `on`:
    /// the player wants suggestions; `context` is asked only when the line
    /// changed and while values are on their way. A list closed by Escape, a
    /// click elsewhere or a recalled line stays closed until the line changes.
    pub fn suggest(&mut self, tree: &mut Tree, on: bool, context: impl FnOnce() -> Context) {
        self.suggest_follow(tree, on, context);
        self.suggest_ghost(tree);
    }

    fn suggest_follow(&mut self, tree: &mut Tree, on: bool, context: impl FnOnce() -> Context) {
        if !on || tree.key_focus() != Some(self.edit) || tree.modal().is_some() {
            self.suggest_close(tree);
            self.suggest.line.clear();
            return;
        }
        let line = self.draft(tree);
        let same = line == self.suggest.line;
        if same && !self.suggest_waits(tree) {
            return;
        }
        let context = context();
        let pending = context.pending;
        if !same || context != self.suggest.context {
            self.suggest.context = context;
            self.suggest_line(tree, line);
        }
        self.suggest.stale = pending;
    }

    /// The row the arrows chose: the line it makes, without the space for
    /// what may follow, and whether that line is to be sent as it is.
    fn suggest_arrowed(&self, tree: &mut Tree) -> Option<(Vec<u16>, bool)> {
        let id = self.suggest_open(tree)?;
        let row = tree.control_mut::<SuggestList>(id)?.arrowed()?;
        let found = self.suggest.now.as_ref()?;
        let row = found.rows.get(row)?;
        let whole = command_list::sendable(found, row, &self.suggest.context);
        Some((row.fill.trim_end().encode_utf16().collect(), whole))
    }

    /// The edit shows the rest of the row the arrows chose behind the typed
    /// line, when that is how the row starts.
    fn suggest_ghost(&self, tree: &mut Tree) {
        let typed = self.draft(tree);
        let rest = self.suggest_arrowed(tree).and_then(|(line, _)| {
            let (start, rest) = line.split_at_checked(typed.len())?;
            let start = String::from_utf16_lossy(start).to_lowercase();
            (start == String::from_utf16_lossy(&typed).to_lowercase())
                .then(|| String::from_utf16_lossy(rest))
        });
        if let Some(edit) = tree.control_mut::<EditBox>(self.edit) {
            edit.set_ghost(&rest.unwrap_or_default());
        }
    }

    /// The typed line [`Self::suggest`] will ask a context for, if it will:
    /// what the host's values are chosen by. Never to be logged.
    #[must_use]
    pub fn suggest_due(&self, tree: &mut Tree) -> Option<String> {
        if tree.key_focus() != Some(self.edit) {
            return None;
        }
        let line = self.draft(tree);
        (line != self.suggest.line || self.suggest_waits(tree))
            .then(|| String::from_utf16_lossy(&line))
    }

    /// The open list's line has no context of its own yet, or values of it
    /// are on their way.
    fn suggest_waits(&self, tree: &Tree) -> bool {
        self.suggest.stale && self.suggest_open(tree).is_some()
    }

    /// Looks `line` up and shows what it finds.
    fn suggest_line(&mut self, tree: &mut Tree, line: Vec<u16>) {
        let text = String::from_utf16_lossy(&line);
        self.suggest.line = line;
        self.suggest.stale = true;
        self.suggest.now = command_list::suggest(&text, &self.suggest.context);
        self.suggest_show(tree);
    }

    /// The list for what was found: opened, filled again or closed.
    fn suggest_show(&mut self, tree: &mut Tree) {
        let pitch = if tree.is_mobile() {
            MOBILE_PITCH
        } else {
            DESKTOP_PITCH
        };
        let screen = tree.scale().screen;
        let placed = self.suggest.now.as_ref().and_then(|found| {
            let edit = tree.abs_rect(self.edit)?;
            let at = place(
                edit,
                (found.rows.len(), found.hint.is_some()),
                pitch,
                screen,
            )?;
            Some((found, at))
        });
        let Some((found, at)) = placed else {
            self.suggest_close(tree);
            return;
        };
        let line = found.hint.as_ref().map_or_else(Vec::new, pieces);
        let rows = rows(found);
        let open = self
            .suggest
            .list
            .filter(|&id| tree.popup_of(self.edit) == Some(id));
        let size = [at.rect.w, at.rect.h];
        let Some(id) =
            open.or_else(|| tree.open_popup(self.edit, size, Box::new(SuggestList::new(pitch))))
        else {
            return;
        };
        self.suggest.list = Some(id);
        tree.set_rect(id, at.rect);
        if let Some(list) = tree.control_mut::<SuggestList>(id) {
            list.set(line, rows, at);
        }
    }

    /// The list closes; the looked-up line is kept, so it stays closed.
    fn suggest_close(&mut self, tree: &mut Tree) {
        if let Some(id) = self.suggest.list.take() {
            tree.close_popup(id);
        }
        self.suggest.now = None;
    }

    /// The open list, if it still is (a press elsewhere closes it).
    fn suggest_open(&self, tree: &Tree) -> Option<FrameId> {
        self.suggest
            .list
            .filter(|&id| tree.popup_of(self.edit) == Some(id))
    }

    /// The message edit's key while the list is open: whether the list took
    /// it. A line typed since the last frame is looked up first.
    pub(super) fn suggest_key(&mut self, tree: &mut Tree, ev: &KeyEvent) -> bool {
        if self.suggest_open(tree).is_none() || ev.mods.ctrl || ev.mods.alt || ev.mods.shift {
            return false;
        }
        let line = self.draft(tree);
        if line != self.suggest.line {
            self.suggest_line(tree, line);
        }
        let Some(id) = self.suggest_open(tree) else {
            return false;
        };
        if ev.key == UiKey::Escape {
            self.suggest_close(tree);
            return true;
        }
        if ev.key == UiKey::Enter {
            let Some((line, whole)) = self.suggest_arrowed(tree) else {
                return false;
            };
            if whole {
                // The edit's own Enter sends it, and the choice ends with it.
                self.set_draft(tree, &line);
                self.suggest_recalled(tree);
                return false;
            }
            let id = tree.control_mut::<SuggestList>(id);
            if let Some(chosen) = id.and_then(|list| list.chosen()) {
                self.suggest_fill(tree, chosen);
            }
            return true;
        }
        let rect = tree.abs_rect(id).unwrap_or_default();
        let Some(list) = tree.control_mut::<SuggestList>(id) else {
            return false;
        };
        let Some(chosen) = list.chosen() else {
            return false;
        };
        let rows = self.suggest.now.as_ref().map_or(&[][..], |n| &n.rows);
        let adds = rows
            .get(chosen)
            .is_some_and(|s| !s.fill.encode_utf16().eq(self.suggest.line.iter().copied()));
        match ev.key {
            UiKey::Up | UiKey::Down if rows.len() == 1 => {
                if !adds {
                    return false;
                }
                self.suggest_fill(tree, chosen);
            }
            UiKey::Right => {
                let edit = tree.control_mut::<EditBox>(self.edit);
                if !adds || !edit.is_some_and(|e| e.caret_at_end()) {
                    return false;
                }
                self.suggest_fill(tree, chosen);
            }
            UiKey::Up => list.step(false, rect),
            UiKey::Down => list.step(true, rect),
            UiKey::Tab => self.suggest_fill(tree, chosen),
            _ => return false,
        }
        true
    }

    /// A row of the list clicked: it goes into the edit. Whether `notify`
    /// was the list's.
    pub(super) fn suggest_picked(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Some(id) = self.suggest_open(tree) else {
            return false;
        };
        if notify != Notify::Activated(id) {
            return false;
        }
        let picked = tree
            .control_mut::<SuggestList>(id)
            .and_then(SuggestList::take_picked);
        if let Some(row) = picked {
            self.suggest_fill(tree, row);
        }
        true
    }

    /// Row `row` written into the edit, and what may follow it shown. Sends
    /// nothing.
    fn suggest_fill(&mut self, tree: &mut Tree, row: usize) {
        let fill = self
            .suggest
            .now
            .as_ref()
            .and_then(|found| found.rows.get(row))
            .map(|s| s.fill.encode_utf16().collect::<Vec<u16>>());
        if let Some(fill) = fill {
            self.set_draft(tree, &fill);
            let line = self.draft(tree);
            self.suggest_line(tree, line);
        }
    }

    /// A sent line was recalled into the edit, or a chosen one is about to be
    /// sent: no list for it, so that the arrows go on recalling.
    pub(super) fn suggest_recalled(&mut self, tree: &mut Tree) {
        self.suggest_close(tree);
        self.suggest.line = self.draft(tree);
    }
}
