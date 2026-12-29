//! The values the suggestions take from Eden's lists ([`Source`]): what one
//! is, how typed letters find it, and the lists that need no running client.

use std::collections::BTreeSet;

use super::{About, Source, Suggestion, rank};
use crate::qol::{chat_commands, config_cmd, main_window};

/// A value an argument may take.
#[derive(Clone, PartialEq, Eq)]
pub struct Value {
    /// What the command reads.
    word: String,
    /// What it is, for a number or a short name.
    note: Option<String>,
}

/// It may be a character's or a friend's name: no text.
impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Value")
            .field("noted", &self.note.is_some())
            .finish_non_exhaustive()
    }
}

impl Value {
    /// The value `word`, its own name.
    #[must_use]
    pub fn new(word: impl Into<String>) -> Self {
        Self {
            word: word.into(),
            note: None,
        }
    }

    /// The value `word`, which stands for `note`.
    #[must_use]
    pub fn noted(word: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            word: word.into(),
            note: Some(note.into()),
        }
    }

    /// What the command reads. Never to be logged.
    #[must_use]
    pub fn word(&self) -> &str {
        &self.word
    }

    /// How well the lowercase `typed` finds it, and whether by its note: the
    /// note's letters must stand together.
    pub(super) fn rank(&self, typed: &str) -> Option<(u8, bool)> {
        let note = self.note.as_ref().and_then(|note| {
            let r = rank(typed, &note.to_lowercase())?;
            (r < 3).then_some((r, true))
        });
        let word = rank(typed, &self.word.to_lowercase()).map(|r| (r, false));
        word.into_iter().chain(note).min()
    }

    /// The word as it is typed: an Armory piece of several words in quotes.
    pub(super) fn typed(&self, source: Source) -> String {
        if source == Source::Piece && self.word.contains(' ') {
            format!("\"{}\"", self.word)
        } else {
            self.word.clone()
        }
    }

    /// Its row, which fills the line as `fill`.
    pub(super) fn row(&self, fill: String) -> Suggestion {
        Suggestion {
            label: self.word.clone(),
            by: None,
            about: self.note.clone().map_or(About::None, About::Literal),
            fill,
        }
    }

    /// The bytes of `text` it takes when `text` starts with it and a space,
    /// in any case.
    pub(super) fn heads(&self, text: &str) -> Option<usize> {
        let mut rest = text.char_indices();
        for c in self.word.chars() {
            let (_, t) = rest.next()?;
            if !c.to_lowercase().eq(t.to_lowercase()) {
                return None;
            }
        }
        rest.next().filter(|&(_, c)| c == ' ').map(|(i, _)| i)
    }

    /// Whether `text` is a part of it or of its note, in any case.
    pub(super) fn holds(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        std::iter::once(&self.word)
            .chain(&self.note)
            .any(|name| name.to_lowercase().contains(&text))
    }
}

impl Source {
    /// Its names may hold spaces that the command reads without quotes.
    pub(super) const fn spaced(self) -> bool {
        matches!(self, Self::Outpost | Self::Condition)
    }
}

/// The values of `source` when they are Eden's own; `None`: the host's.
pub(super) fn own(source: Source) -> Option<Vec<Value>> {
    match source {
        Source::Window => Some(windows()),
        Source::Setting => Some(
            config_cmd::entries()
                .iter()
                .map(|e| Value::new(e.key))
                .collect(),
        ),
        _ => None,
    }
}

/// The windows by their first word, all the commands read of a name, with
/// the windows it stands for beside it.
fn windows() -> Vec<Value> {
    let names: BTreeSet<&str> = chat_commands::WINDOWS
        .iter()
        .map(|&(name, _)| name)
        .chain(
            main_window::elements()
                .filter(|w| matches!(w.target, main_window::Target::Window(_)))
                .map(|w| w.name),
        )
        .collect();
    let first: BTreeSet<String> = names
        .iter()
        .filter_map(|n| n.split_whitespace().next())
        .map(str::to_lowercase)
        .collect();
    first
        .into_iter()
        .map(|word| {
            let stands_for: Vec<&str> = names
                .iter()
                .filter(|n| n.to_lowercase().starts_with(&word))
                .copied()
                .collect();
            match stands_for.as_slice() {
                [one] if one.to_lowercase() == word => Value::new(word),
                _ => Value::noted(word, stands_for.join(", ")),
            }
        })
        .collect()
}
