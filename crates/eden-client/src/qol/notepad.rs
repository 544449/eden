//! GWToolbox's Notepad tabs (`NotePadWindow.cpp`): the tab list, each tab
//! a name, its own note and a stable id that names its file.
//!
//! | GWToolbox | here |
//! |---|---|
//! | `AddTab`: a new id `next_tab_id++`, or a stored id (a duplicate skipped, `next_tab_id` past it); no name → `"Note " + (tabs.size() + 1)` | [`Notes::add`] |
//! | `DeleteTab`: never the last tab; its file removed | [`Notes::delete`] (the file is the host's) |
//! | the rename box: Enter keeps a non-empty name, at most `tab_name_length - 1` bytes | [`Notes::rename`] |
//! | `ImGuiTabBarFlags_Reorderable` | [`Notes::move_tab`] |
//! | `GetTabFilename`: `Notepad_<id>.txt` | [`file_name`] |
//! | `SaveSettings`: the tabs (`id`, `name`) and `next_tab_id` | [`Notes::index_text`], [`Notes::from_index`] |
//! | the legacy single note (`Notepad.txt`) loads as `"Note 1"` | the host's |
//!
//! The index is a text file beside the notes, one `id<TAB>name` line per tab
//! after a `next<TAB>n` line (GWToolbox keeps it in its settings file); a
//! control character in a name is stored as a space.
//!
//! Source: behaviour transcribed from GWToolbox++ `NotePadWindow.cpp`
//! (`origin/dev` `727a07bbb`).

use std::fmt::Write as _;

/// GWToolbox's `tab_name_length` less its terminator: a name's most bytes.
pub const NAME_MAX_BYTES: usize = 63;

/// A tab's note file (GWToolbox's `Notepad_<id>.txt`, lower case as Eden's
/// other local files).
#[must_use]
pub fn file_name(id: u32) -> String {
    format!("notepad_{id}.txt")
}

/// One tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tab {
    /// Its file's id.
    pub id: u32,
    /// Its name on the tab.
    pub name: String,
    /// Its note.
    pub text: Vec<u16>,
}

/// The tabs, in their shown order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    /// The tabs.
    pub tabs: Vec<Tab>,
    /// The id the next new tab takes.
    pub next_id: u32,
}

/// `name` cut to [`NAME_MAX_BYTES`] on a character boundary.
fn bounded(name: &str) -> String {
    let mut end = name.len().min(NAME_MAX_BYTES);
    while !name.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    name.get(..end).unwrap_or_default().to_owned()
}

impl Notes {
    /// GWToolbox's `AddTab`: a tab named `name` (empty: `"Note N"`, N the
    /// count after it) with `id` (none: the next id). A stored `id` already
    /// present adds nothing. Returns the tab's index.
    pub fn add(&mut self, name: &str, id: Option<u32>) -> usize {
        let id = if let Some(id) = id {
            if let Some(at) = self.tabs.iter().position(|t| t.id == id) {
                return at;
            }
            self.next_id = self.next_id.max(id.saturating_add(1));
            id
        } else {
            let id = self.next_id;
            self.next_id = id.saturating_add(1);
            id
        };
        let name = if name.is_empty() {
            format!("Note {}", self.tabs.len().saturating_add(1))
        } else {
            bounded(name)
        };
        self.tabs.push(Tab {
            id,
            name,
            text: Vec::new(),
        });
        self.tabs.len().saturating_sub(1)
    }

    /// GWToolbox's `DeleteTab`: removes tab `at` unless it is the last one;
    /// returns its id (the host removes its file).
    pub fn delete(&mut self, at: usize) -> Option<u32> {
        if self.tabs.len() <= 1 || at >= self.tabs.len() {
            return None;
        }
        Some(self.tabs.remove(at).id)
    }

    /// The rename box's Enter: a non-empty `name` becomes tab `at`'s.
    pub fn rename(&mut self, at: usize, name: &str) {
        if let Some(tab) = self.tabs.get_mut(at).filter(|_| !name.is_empty()) {
            tab.name = bounded(name);
        }
    }

    /// A tab dragged from `from` to `to`.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from < self.tabs.len() && to < self.tabs.len() && from != to {
            let tab = self.tabs.remove(from);
            self.tabs.insert(to, tab);
        }
    }

    /// The index file's text (the notes are not in it).
    #[must_use]
    pub fn index_text(&self) -> String {
        let mut out = format!("next\t{}\n", self.next_id);
        for tab in &self.tabs {
            let name: String = tab
                .name
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let _ = writeln!(out, "{}\t{name}", tab.id);
        }
        out
    }

    /// The tabs an index file names, their notes empty; `None` when it
    /// names none (GWToolbox then adds `"Note 1"`).
    #[must_use]
    pub fn from_index(text: &str) -> Option<Self> {
        let mut notes = Self::default();
        let mut next = 0;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('\t') else {
                continue;
            };
            if key == "next" {
                next = value.trim().parse().unwrap_or(0);
            } else if let Ok(id) = key.parse::<u32>() {
                notes.add(value, Some(id));
            }
        }
        notes.next_id = notes.next_id.max(next);
        (!notes.tabs.is_empty()).then_some(notes)
    }
}

#[cfg(test)]
mod tests {
    use super::{NAME_MAX_BYTES, Notes, file_name};

    /// Catches a new tab's default name, id or the stored-id skip drifting from
    /// GWToolbox's `AddTab`.
    #[test]
    fn tabs_are_added_as_gwtoolbox_adds_them() {
        let mut n = Notes::default();
        assert_eq!(n.add("", None), 0);
        assert_eq!(n.add("", None), 1);
        assert_eq!(n.tabs[1].name, "Note 2");
        assert_eq!(n.next_id, 2);
        assert_eq!(n.add("Kept", Some(7)), 2);
        assert_eq!(n.next_id, 8);
        assert_eq!(n.add("Again", Some(7)), 2, "a stored id twice is one tab");
        assert_eq!(n.tabs.len(), 3);
        assert_eq!(file_name(7), "notepad_7.txt");
    }

    /// Catches the last tab being deletable, an empty rename taking, a long
    /// name kept whole or a drag moving the wrong tab.
    #[test]
    fn delete_rename_and_move_follow_gwtoolbox() {
        let mut n = Notes::default();
        n.add("", None);
        assert_eq!(n.delete(0), None, "never the last tab");
        n.add("", None);
        n.add("", None);
        n.rename(1, "");
        assert_eq!(n.tabs[1].name, "Note 2");
        n.rename(1, &"é".repeat(40));
        assert!(n.tabs[1].name.len() <= NAME_MAX_BYTES);
        assert_eq!(n.tabs[1].name.chars().count(), 31);
        n.move_tab(0, 2);
        assert_eq!(n.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 0]);
        assert_eq!(n.delete(1), Some(2));
        assert_eq!(n.tabs.len(), 2);
    }

    /// Catches the index losing a tab's id, name, order or the next id, or a
    /// tab or newline in a name breaking a line.
    #[test]
    fn the_index_round_trips() {
        let mut n = Notes::default();
        n.add("First", None);
        n.add("Two\tparts\nhere", None);
        n.add("", Some(9));
        n.move_tab(2, 0);
        let back = Notes::from_index(&n.index_text()).expect("tabs");
        assert_eq!(
            back.tabs
                .iter()
                .map(|t| (t.id, t.name.as_str()))
                .collect::<Vec<_>>(),
            [(9, "Note 3"), (0, "First"), (1, "Two parts here")]
        );
        assert_eq!(back.next_id, 10);
        assert_eq!(Notes::from_index("next\t4\n"), None);
    }
}
