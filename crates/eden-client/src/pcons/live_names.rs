//! The refill-only consumables' names as the client writes them: when an
//! item of a [`Refiller`]'s model is seen (inventory, storage, a merchant's
//! or trader's list, a drop), its own coded name, which carries its key,
//! is decoded in the UI's language and kept per `(refiller, language)` in
//! the profile's [`FILE_NAME`]. The Options pcons list shows the kept name;
//! with none, Eden's table line (`text/*.tsv`). **OURS**: GWToolbox's rows
//! are its English literals.
//!
//! The same items' model file is kept per refiller too ([`LiveNames::file`]):
//! the Pcons window draws a refiller GWToolbox names no icon file for with
//! it while none is held (**OURS**: GWToolbox takes the item's wiki image).
//!
//! The file: one `language<TAB>key<TAB>name` line per name (the language
//! its slot number, the key [`Refiller::key`]) and one
//! `file<TAB>key<TAB>model file id` line per model file, LF. A line that
//! does not parse, names an unknown key or is empty is skipped; at most
//! [`MAX_LINES`] are read, each name at most [`MAX_NAME_CHARS`] characters.

use std::collections::{BTreeMap, BTreeSet};

use super::Refiller;
use crate::ui_strings::{Language, StringKey, StringService, WireHandle, WireText};

/// The cache file's name in the profile.
pub const FILE_NAME: &str = "pcon-names.tsv";

/// The most lines read (26 refillers in 18 language slots, with room).
pub const MAX_LINES: usize = 1024;

/// The longest name kept, in characters.
pub const MAX_NAME_CHARS: usize = 128;

/// A model file line's first field.
const FILE_TAG: &str = "file";

/// The refiller counting items of `model`.
#[must_use]
pub fn refiller_of_model(model: u32) -> Option<Refiller> {
    Refiller::ALL.into_iter().find(|r| r.model() == model)
}

/// The kept names and the decodes asked this session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveNames {
    names: BTreeMap<(Refiller, Language), String>,
    /// The model file an item of each refiller's model carried.
    files: BTreeMap<Refiller, u32>,
    asked: BTreeSet<(Refiller, Language)>,
    /// Decodes in flight: the refiller, the language, the name's handle.
    pending: Vec<(Refiller, Language, WireHandle)>,
}

impl LiveNames {
    /// The names [`FILE_NAME`]'s `text` keeps (see the module docs for what
    /// is skipped).
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines().take(MAX_LINES) {
            let mut f = line.split('\t');
            let (Some(lang), Some(key), Some(name), None) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            if lang == FILE_TAG {
                if let (Some(r), Ok(file)) = (Refiller::from_key(key), name.parse::<u32>()) {
                    out.insert_file(r, file);
                }
                continue;
            }
            let (Ok(lang), Some(r)) = (lang.parse::<u8>(), Refiller::from_key(key)) else {
                continue;
            };
            if lang >= Language::SLOTS {
                continue;
            }
            out.insert(r, Language(lang), name);
        }
        out
    }

    /// The file's text, in key order.
    #[must_use]
    pub fn to_file(&self) -> String {
        let names = self
            .names
            .iter()
            .map(|((r, l), n)| format!("{}\t{}\t{n}\n", l.0, r.key()));
        let files = self
            .files
            .iter()
            .map(|(r, f)| format!("{FILE_TAG}\t{}\t{f}\n", r.key()));
        names.chain(files).collect()
    }

    /// The model file kept for `r`.
    #[must_use]
    pub fn file(&self, r: Refiller) -> Option<u32> {
        self.files.get(&r).copied()
    }

    /// An item of `model` carries model file `file` (masked, as the store
    /// keeps it): kept for its refiller; `true` when that is new. File 0
    /// (none) and a model no refiller counts keep nothing.
    pub fn see_file(&mut self, model: u32, file: u32) -> bool {
        refiller_of_model(model).is_some_and(|r| self.insert_file(r, file))
    }

    fn insert_file(&mut self, r: Refiller, file: u32) -> bool {
        if file == 0 || self.file(r) == Some(file) {
            return false;
        }
        self.files.insert(r, file);
        true
    }

    /// `r`'s kept name in `language`.
    #[must_use]
    pub fn get(&self, r: Refiller, language: Language) -> Option<&str> {
        self.names.get(&(r, language)).map(String::as_str)
    }

    /// Every kept name.
    pub fn iter(&self) -> impl Iterator<Item = (Refiller, Language, &str)> {
        self.names.iter().map(|(&(r, l), n)| (r, l, n.as_str()))
    }

    /// Keeps `name` for `r` in `language`; `false` (nothing kept) for an
    /// empty name, a tab or line break in it, one past [`MAX_NAME_CHARS`],
    /// or the name already kept.
    pub fn insert(&mut self, r: Refiller, language: Language, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty()
            || name.contains(['\t', '\n', '\r'])
            || name.chars().count() > MAX_NAME_CHARS
            || self.get(r, language) == Some(name)
        {
            return false;
        }
        self.names.insert((r, language), name.to_owned());
        true
    }

    /// Whether an item of `model` should be decoded in `language`: a
    /// refiller's with no name kept and none asked this session. `Some`
    /// marks it asked.
    pub fn ask(&mut self, model: u32, language: Language) -> Option<Refiller> {
        let r = refiller_of_model(model)?;
        (self.get(r, language).is_none() && self.asked.insert((r, language))).then_some(r)
    }

    /// An item of `model` named `name` (its own coded name) was seen: a
    /// refiller's with no name kept in the service's language is asked of
    /// `service` in that language (once a session).
    pub fn see(&mut self, service: &mut StringService, model: u32, name: &WireText) {
        let language = service.language();
        let Some(r) = self.ask(model, language) else {
            return;
        };
        let h = service.submit_wire(name.clone());
        if service.request_in(StringKey::Wire(h), language) {
            self.pending.push((r, language, h));
        } else {
            service.release(h);
        }
    }

    /// The decodes landed since the last call, each kept: the refiller,
    /// the language and the name. A failed or empty decode keeps nothing
    /// (asked again next session).
    pub fn poll(&mut self, service: &mut StringService) -> Vec<(Refiller, Language, String)> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let pending = &self.pending;
        let landed = service.poll_in(|l, k| {
            pending
                .iter()
                .any(|&(_, pl, h)| pl == l && k == StringKey::Wire(h))
        });
        let mut out = Vec::new();
        for (language, landed) in landed {
            let StringKey::Wire(h) = landed.key else {
                continue;
            };
            let Some(at) = self
                .pending
                .iter()
                .position(|&(_, pl, ph)| pl == language && ph == h)
            else {
                continue;
            };
            let (r, _, _) = self.pending.swap_remove(at);
            service.release(h);
            let name = landed
                .result
                .map_or_default(|t| crate::item_name::plain(&t));
            if self.insert(r, language, &name) {
                out.push((r, language, name.trim().to_owned()));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
