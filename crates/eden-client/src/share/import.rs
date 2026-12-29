//! The share file read back: a file from someone else is hostile input.
//! Everything is parsed and bounded first; any error refuses the whole file and
//! nothing is applied.
//!
//! - **Minimum valid input:** `version = 1` and nothing else (an empty plan).
//! - **Maximum allocation:** [`MAX_IMPORT_BYTES`] of text, then `toml_edit`'s
//!   document of it (its recursion bound); a list at most
//!   [`crate::qol::lists::MAX_ROWS`] rows of at most its columns' count of
//!   cells, each at most [`crate::qol::lists::MAX_CELL`] characters (the
//!   lists file's own bounds); a prefs value at most [`MAX_VALUE_CHARS`].
//! - **Refused, not read** (counted, the rest goes on): a key with no mark or
//!   [`Mark::No`], a character line, an unknown key, list or file, a key in
//!   the wrong table.
//! - **Errors** (nothing applied): too large, not TOML, no version or a
//!   newer one, a value of the wrong type, a list or value past its bound, a
//!   prefs value its own decoder does not take.
//!
//! The settings files' own parsers live with their stores (some outside
//! this crate): the caller checks those before it offers the plan.

use std::collections::BTreeSet;

use toml_edit::{DocumentMut, Item, Value};

use super::{
    Mark, Part, ShareFile, VERSION, list_mark, list_starts_ticked, pref_key_mark, pref_mark,
};
use crate::options::{HEADER, HIDDEN_WINDOWS_KEY, OPEN_WINDOWS_KEY, OptionsPrefs, PrefId};
use crate::qol::lists::{ListId, MAX_CELL, MAX_ROWS, Row};

/// The largest share file read, in bytes: room for the stores' own caps
/// together (the two builds files take up to 1 MiB each), so a person's own
/// export always reads back.
pub const MAX_IMPORT_BYTES: usize = 4 << 20;
/// The longest prefs value (a window list is the longest, 256 ids).
pub const MAX_VALUE_CHARS: usize = 2048;
/// The longest key.
const MAX_KEY_CHARS: usize = 128;
/// The window ids the visibility lines name.
const WINDOW_IDS: std::ops::RangeInclusive<u8> = 0..=u8::MAX;

/// Why a share file is refused whole.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ImportError {
    /// Past [`MAX_IMPORT_BYTES`].
    #[error("the file is larger than {MAX_IMPORT_BYTES} bytes")]
    TooLarge,
    /// Not TOML.
    #[error("the file is not a settings file")]
    Malformed,
    /// No `version`.
    #[error("the file names no version")]
    NoVersion,
    /// A newer Eden wrote it.
    #[error("the file is from a newer Eden (version {0})")]
    Newer(i64),
    /// A value of the wrong type or past its bound.
    #[error("the file holds a value Eden does not take")]
    BadValue,
}

/// One option the file would change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrefChange {
    /// The option.
    pub id: PrefId,
    /// Its value now.
    pub old: u32,
    /// The file's.
    pub new: u32,
    /// Its mark ([`Mark::Guarded`] ones start unticked).
    pub mark: Mark,
    /// The part it belongs to.
    pub part: Part,
}

/// What a share file would change, read and bounded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportPlan {
    /// The options whose value differs.
    pub prefs: Vec<PrefChange>,
    /// The lists, whole.
    pub lists: Vec<(ListId, Vec<Row>)>,
    /// The settings files, whole.
    pub files: Vec<(ShareFile, String)>,
    /// How many entries were refused, not read.
    pub refused: usize,
}

/// What the user chose in the import window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportChoice {
    /// The ticked parts.
    pub parts: BTreeSet<Part>,
    /// The [`Mark::Guarded`] options ticked (all start unticked).
    pub guarded_on: BTreeSet<PrefId>,
    /// Lists unticked.
    pub lists_off: BTreeSet<ListId>,
    /// Files unticked.
    pub files_off: BTreeSet<ShareFile>,
}

impl ImportPlan {
    /// The parts the plan touches.
    #[must_use]
    pub fn parts(&self) -> BTreeSet<Part> {
        let mut out: BTreeSet<Part> = self.prefs.iter().map(|c| c.part).collect();
        if !self.lists.is_empty() {
            out.insert(Part::Lists);
        }
        out.extend(self.files.iter().map(|(f, _)| f.part()));
        out
    }

    /// The window's first choice: every part ticked, guarded options,
    /// command aliases and hotkeys unticked.
    #[must_use]
    pub fn opening_choice(&self) -> ImportChoice {
        ImportChoice {
            parts: self.parts(),
            guarded_on: BTreeSet::new(),
            lists_off: self
                .lists
                .iter()
                .map(|(id, _)| *id)
                .filter(|&id| !list_starts_ticked(id))
                .collect(),
            files_off: self
                .files
                .iter()
                .map(|(f, _)| *f)
                .filter(|f| !f.starts_ticked())
                .collect(),
        }
    }

    /// Everything ticked, guarded options too (a profile of one's own,
    /// shown once when it holds such changes).
    #[must_use]
    pub fn everything_choice(&self) -> ImportChoice {
        ImportChoice {
            parts: self.parts(),
            guarded_on: self
                .prefs
                .iter()
                .filter(|c| c.mark == Mark::Guarded)
                .map(|c| c.id)
                .collect(),
            lists_off: BTreeSet::new(),
            files_off: BTreeSet::new(),
        }
    }

    /// What `choice` applies: the options, the lists, the files.
    #[must_use]
    pub fn chosen(&self, choice: &ImportChoice) -> Chosen {
        Chosen {
            prefs: self
                .prefs
                .iter()
                .filter(|c| choice.parts.contains(&c.part))
                .filter(|c| c.mark != Mark::Guarded || choice.guarded_on.contains(&c.id))
                .map(|c| (c.id, c.new))
                .collect(),
            lists: self
                .lists
                .iter()
                .filter(|(id, _)| {
                    choice.parts.contains(&Part::Lists) && !choice.lists_off.contains(id)
                })
                .cloned()
                .collect(),
            files: self
                .files
                .iter()
                .filter(|(f, _)| choice.parts.contains(&f.part()) && !choice.files_off.contains(f))
                .cloned()
                .collect(),
        }
    }
}

/// What an import applies ([`ImportPlan::chosen`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    /// `(option, value)`.
    pub prefs: Vec<(PrefId, u32)>,
    /// Lists, whole.
    pub lists: Vec<(ListId, Vec<Row>)>,
    /// Files, whole.
    pub files: Vec<(ShareFile, String)>,
}

impl Chosen {
    /// Whether nothing is chosen.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.prefs.is_empty() && self.lists.is_empty() && self.files.is_empty()
    }
}

/// `text` read as a share file against the options now (`live`).
///
/// # Errors
///
/// [`ImportError`]: the whole file is refused.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the file's four tables"
)]
pub fn parse_import(text: &str, live: &OptionsPrefs) -> Result<ImportPlan, ImportError> {
    if text.len() > MAX_IMPORT_BYTES {
        return Err(ImportError::TooLarge);
    }
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|_| ImportError::Malformed)?;
    let version = doc
        .get("version")
        .and_then(Item::as_integer)
        .ok_or(ImportError::NoVersion)?;
    if version > VERSION {
        return Err(ImportError::Newer(version));
    }
    if version < 1 {
        return Err(ImportError::BadValue);
    }
    let mut plan = ImportPlan::default();
    let mut lines = String::from(HEADER);
    lines.push('\n');
    let mut windows = [false; 2];
    for (name, item) in doc.iter() {
        match name {
            "version" => {}
            "options" | "layout" => {
                let part = if name == "layout" {
                    Part::Layout
                } else {
                    Part::Options
                };
                let table = item.as_table().ok_or(ImportError::BadValue)?;
                for (key, value) in table {
                    if key.chars().count() > MAX_KEY_CHARS {
                        return Err(ImportError::BadValue);
                    }
                    let value = value.as_str().ok_or(ImportError::BadValue)?;
                    if value.chars().count() > MAX_VALUE_CHARS || value.contains(['\n', '\r']) {
                        return Err(ImportError::BadValue);
                    }
                    match pref_key_mark(key) {
                        Some((_, p)) if p == part => {
                            windows[0] |= key == HIDDEN_WINDOWS_KEY;
                            windows[1] |= key == OPEN_WINDOWS_KEY;
                            lines.push_str(key);
                            lines.push(' ');
                            lines.push_str(value);
                            lines.push('\n');
                        }
                        _ => plan.refused = plan.refused.saturating_add(1),
                    }
                }
            }
            "lists" => {
                let table = item.as_table().ok_or(ImportError::BadValue)?;
                for (key, value) in table {
                    let Some(id) = ListId::ALL.into_iter().find(|id| id.spec().key == key) else {
                        plan.refused = plan.refused.saturating_add(1);
                        continue;
                    };
                    if !list_mark(id).shareable() || !id.stored() {
                        plan.refused = plan.refused.saturating_add(1);
                        continue;
                    }
                    plan.lists.push((id, rows_of(id, value)?));
                }
            }
            "files" => {
                let table = item.as_table().ok_or(ImportError::BadValue)?;
                for (key, value) in table {
                    let Some(f) = ShareFile::ALL.into_iter().find(|f| f.name() == key) else {
                        plan.refused = plan.refused.saturating_add(1);
                        continue;
                    };
                    if !f.mark().shareable() {
                        plan.refused = plan.refused.saturating_add(1);
                        continue;
                    }
                    let text = value.as_str().ok_or(ImportError::BadValue)?;
                    plan.files.push((f, text.to_owned()));
                }
            }
            _ => plan.refused = plan.refused.saturating_add(1),
        }
    }
    let (file, notes) = OptionsPrefs::decode(&lines);
    if !notes.is_empty() {
        return Err(ImportError::BadValue);
    }
    for (id, new) in file.set_values() {
        let mark = pref_mark(id);
        if !mark.shareable() {
            continue;
        }
        if matches!(id, PrefId::WindowVisible(_) | PrefId::WindowOpen(_)) {
            continue;
        }
        let old = live.get(id);
        if old != new {
            let part = layout_part(id);
            plan.prefs.push(PrefChange {
                id,
                old,
                new,
                mark,
                part,
            });
        }
    }
    // A visibility line sets every window: those it does not name are shown
    // (hidden) / closed.
    let visible: fn(u8) -> PrefId = PrefId::WindowVisible;
    let open: fn(u8) -> PrefId = PrefId::WindowOpen;
    for (named, make) in [(windows[0], visible), (windows[1], open)] {
        if !named {
            continue;
        }
        for w in WINDOW_IDS {
            let id = make(w);
            let (old, new) = (live.get(id), file.get(id));
            if old != new {
                plan.prefs.push(PrefChange {
                    id,
                    old,
                    new,
                    mark: Mark::Yes,
                    part: Part::Layout,
                });
            }
        }
    }
    Ok(plan)
}

/// The part an option's change belongs to.
const fn layout_part(id: PrefId) -> Part {
    match id {
        PrefId::WindowVisible(_)
        | PrefId::WindowOpen(_)
        | PrefId::ToolboxWindow(..)
        | PrefId::Breakout(..)
        | PrefId::WidgetSnap(..) => Part::Layout,
        PrefId::Flag(_)
        | PrefId::Value(_)
        | PrefId::Enum(_)
        | PrefId::ChatFilter
        | PrefId::AntiAlias
        | PrefId::Eden(_)
        | PrefId::TitleShown(_)
        | PrefId::BondEnabled(_) => Part::Options,
    }
}

/// A list's rows from the file, within the lists file's own bounds.
fn rows_of(id: ListId, value: &Item) -> Result<Vec<Row>, ImportError> {
    let rows = value.as_array().ok_or(ImportError::BadValue)?;
    if rows.len() > MAX_ROWS {
        return Err(ImportError::BadValue);
    }
    let columns = id.spec().columns.len();
    rows.iter()
        .map(|row| {
            let Value::Array(cells) = row else {
                return Err(ImportError::BadValue);
            };
            if cells.len() > columns {
                return Err(ImportError::BadValue);
            }
            cells
                .iter()
                .map(|c| {
                    let s = c.as_str().ok_or(ImportError::BadValue)?;
                    if s.chars().count() > MAX_CELL {
                        return Err(ImportError::BadValue);
                    }
                    Ok(s.to_owned())
                })
                .collect()
        })
        .collect()
}
