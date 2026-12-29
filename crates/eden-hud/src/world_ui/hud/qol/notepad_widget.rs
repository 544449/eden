//! The Notepad widget: its text, the file that keeps it and its window.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use eden_base::saved_file::{Held, lenient, write};
use eden_client::qol::notepad::{self, Notes};
use eden_ui::game::Tree;
use eden_ui::game::notepad::NotepadWindow;

use super::super::super::WorldUi;
use super::QolHost;

/// The Notepad window, its tabs, what is on disk, and the first unsaved
/// change.
#[derive(Debug, Default)]
pub(super) struct Notepad {
    pub(super) window: Option<NotepadWindow>,
    /// The tabs (read when the window first opens; kept while it is shut).
    notes: Option<Notes>,
    /// The tab shown.
    active: usize,
    /// Each tab's note as on disk.
    pub(super) saved: BTreeMap<u32, Vec<u16>>,
    /// The index as on disk.
    pub(super) saved_index: Option<String>,
    /// The index did not read: nothing is saved (a new tab's number may be
    /// another note's).
    held_index: Held,
    /// The tabs whose notes did not read: those are not saved over.
    held: BTreeMap<u32, Held>,
    /// A tab or the index differs from disk since this moment.
    changed: Option<Instant>,
}

/// The Notepad's file's name in the local data folder: GWToolbox's single note
/// before its tabs, read once as "Note 1"; the tabs' files sit beside it. TODO:
/// move it into the per-account folder.
const NOTEPAD_FILE: &str = "notepad.txt";

/// The tabs' index beside it (GWToolbox keeps it in its settings).
const NOTEPAD_INDEX: &str = "notepad_tabs.txt";

/// A changed note is written after this long without a change (GWToolbox writes
/// at its settings save) and at the window's close.
const NOTEPAD_SAVE_AFTER: Duration = Duration::from_secs(2);

/// The most UTF-8 bytes one UTF-16 unit of a note is saved as.
const NOTEPAD_BYTES_PER_UNIT: u64 = 3;

/// The most bytes read back: the edit box's limit (GWToolbox's
/// `text_buffer_length`, in UTF-16 units) as saved UTF-8, so the read never
/// cuts a note the box accepted.
const NOTEPAD_MAX_BYTES: u64 = eden_ui::game::notepad::MAX_CHARS as u64 * NOTEPAD_BYTES_PER_UNIT;

/// Where the single note lives (the tabs beside it): none in a test build
/// (a test never touches the user's files).
fn notepad_store() -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(NOTEPAD_FILE)
    }
}

/// A note on disk, at most [`NOTEPAD_MAX_BYTES`]; `None` without one.
fn notepad_read(path: &std::path::Path) -> Option<Vec<u16>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(NOTEPAD_MAX_BYTES).read_to_end(&mut bytes))
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).encode_utf16().collect())
}

impl Notepad {
    /// The tabs on disk: the index's, each with its note (marked saved);
    /// else GWToolbox's legacy single note as "Note 1" (to be written as a
    /// tab).
    pub(super) fn load(&mut self, store: Option<&std::path::Path>) -> Notes {
        /// The most bytes read of the index.
        const INDEX_MAX_BYTES: u64 = 1 << 20;
        let Some(store) = store else {
            return Notes::default();
        };
        let index = self.held_index.load(
            &store.with_file_name(NOTEPAD_INDEX),
            INDEX_MAX_BYTES,
            |text| Notes::from_index(text).ok_or("no tabs in it"),
        );
        if let Some(mut notes) = index {
            for tab in &mut notes.tabs {
                let path = store.with_file_name(notepad::file_name(tab.id));
                let mut held = Held::default();
                let read = held.load(
                    &path,
                    NOTEPAD_MAX_BYTES,
                    lenient(|text| text.encode_utf16().collect()),
                );
                // What can be shown of a held note is.
                tab.text = read.or_else(|| notepad_read(&path)).unwrap_or_default();
                self.held.insert(tab.id, held);
                self.saved.insert(tab.id, tab.text.clone());
            }
            self.saved_index = Some(notes.index_text());
            return notes;
        }
        let mut notes = Notes::default();
        notes.add("Note 1", None);
        if let Some(tab) = notes.tabs.first_mut() {
            tab.text = notepad_read(store).unwrap_or_default();
        }
        notes
    }

    /// The tabs whose notes differ from disk (an empty note with no file is
    /// saved), and whether the index does.
    pub(super) fn unsaved(&self, notes: &Notes) -> (Vec<u32>, bool) {
        let tabs = notes
            .tabs
            .iter()
            .filter(|t| {
                self.saved
                    .get(&t.id)
                    .map_or(!t.text.is_empty(), |s| *s != t.text)
            })
            .map(|t| t.id)
            .collect();
        let index = self.saved_index.as_deref() != Some(notes.index_text().as_str());
        (tabs, index)
    }

    /// GWToolbox's `DeleteTab`: the closed tabs' files go at once.
    pub(super) fn forget(&mut self, store: Option<&std::path::Path>, deleted: &[u32]) {
        let index_held =
            store.is_some_and(|s| !self.held_index.may_write(&s.with_file_name(NOTEPAD_INDEX)));
        for id in deleted {
            self.saved.remove(id);
            self.held.remove(id);
            if let Some(store) = store.filter(|_| !index_held) {
                let _ = std::fs::remove_file(store.with_file_name(notepad::file_name(*id)));
            }
        }
    }

    /// Writes what differs from disk; what is held stays unsaved.
    pub(super) fn save(&mut self, store: Option<&std::path::Path>, notes: &Notes) {
        if let Some(store) = store
            && !self
                .held_index
                .may_write(&store.with_file_name(NOTEPAD_INDEX))
        {
            return;
        }
        let (tabs, index) = self.unsaved(notes);
        for tab in notes.tabs.iter().filter(|t| tabs.contains(&t.id)) {
            if let Some(store) = store {
                let path = store.with_file_name(notepad::file_name(tab.id));
                if !self.held.entry(tab.id).or_default().may_write(&path) {
                    continue;
                }
                write(&path, &String::from_utf16_lossy(&tab.text));
            }
            self.saved.insert(tab.id, tab.text.clone());
        }
        if index {
            let text = notes.index_text();
            if let Some(store) = store {
                write(&store.with_file_name(NOTEPAD_INDEX), &text);
            }
            self.saved_index = Some(text);
        }
    }
}

impl QolHost {
    /// The Notepad, each frame: opened and closed by its switch (`shown`);
    /// a close-box click turns the switch off (`true` returned); a change is
    /// written once it settles, and at the close; a closed tab's file goes
    /// at once.
    pub(super) fn notepad_frame(&mut self, tree: &mut Tree, shown: bool, title: &str) -> bool {
        let store = notepad_store();
        let pad = &mut self.notepad;
        let closed = pad.window.as_ref().is_some_and(|w| w.take_closed(tree));
        match (shown && !closed, pad.window.take()) {
            (true, None) => {
                let notes = if let Some(notes) = pad.notes.take() {
                    notes
                } else {
                    pad.load(store.as_deref())
                };
                pad.window = Some(NotepadWindow::open(tree, title, notes, pad.active));
            }
            (true, Some(mut w)) => {
                w.frame(tree);
                pad.forget(store.as_deref(), &w.take_deleted());
                let notes = w.notes(tree);
                let (tabs, index) = pad.unsaved(notes);
                if tabs.is_empty() && !index {
                    pad.changed = None;
                } else {
                    let since = *pad.changed.get_or_insert_with(Instant::now);
                    if since.elapsed() >= NOTEPAD_SAVE_AFTER {
                        let notes = notes.clone();
                        pad.save(store.as_deref(), &notes);
                        pad.changed = None;
                    }
                }
                let (tabs, _) = pad.unsaved(w.notes(tree));
                w.set_unsaved(&tabs);
                pad.window = Some(w);
            }
            (false, Some(mut w)) => {
                pad.forget(store.as_deref(), &w.take_deleted());
                let notes = w.notes(tree).clone();
                pad.save(store.as_deref(), &notes);
                pad.changed = None;
                pad.active = w.active();
                pad.notes = Some(notes);
                w.close(tree);
            }
            (false, None) => {}
        }
        closed
    }

    /// A notify on the Notepad (its tab menu, its rename box); `true` when
    /// taken.
    pub fn notepad_on_notify(&mut self, tree: &mut Tree, notify: eden_ui::game::Notify) -> bool {
        self.notepad
            .window
            .as_mut()
            .is_some_and(|w| w.on_notify(tree, notify))
    }
}

impl WorldUi {
    /// The world goes: the Notepad is saved as its close saves it.
    pub(in crate::world_ui) fn notepad_leave(&mut self, tree: &mut Tree) {
        self.hud.qol.notepad_frame(tree, false, "");
    }
}
