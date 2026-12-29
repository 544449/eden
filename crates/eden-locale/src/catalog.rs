//! `id -> template` across one language's file set.
//!
//! A string id partitions as `fileIndex = id / stringsPerFile`,
//! `recordIndex = id % stringsPerFile`. Neither
//! half is stored anywhere in the file, and the strings-per-file count is a parameter
//! rather than a format constant, so this type carries it and every file it
//! holds was walked with it.
//!
//! This is the type that will implement `eden_text::TemplateSource` when that
//! trait lands. [`TextTable::template`] already has its exact signature
//! (`fn template(&self, id: u32) -> Option<Vec<u16>>`), so the `impl` is a
//! pure addition with no change to anything here.
//!
//! # This crate owns no language, and no current-language state
//!
//! A [`TextTable`] is **one language's** file set and does not know which
//! language that is: nothing in the format is language-dependent —
//! `firstId`/`lastId` come from the strings-per-file count regardless
//! — so a language is a key the *caller* holds,
//! typically a map from language id to one table each.
//!
//! The client does the opposite: it keeps a selected language in
//! module-global state.
//! That is deliberately **not** copied. Eden avoids global mutable state,
//! and this is the reversible
//! direction: a caller can always add a type that remembers a language, while
//! a crate that owns one cannot be un-owned once `eden-ui` and `eden-client`
//! are written against it. If a current-language type is wanted it belongs
//! where the choice is made, not in the parser.

use std::collections::BTreeMap;

use crate::error::TextTableError;
use crate::table::{Template, TextFile};

/// The outcome of looking one string id up in a [`TextTable`].
///
/// **Three outcomes, not two, and a fourth that is not in here at all.** Each
/// is a different fact about the world and they are kept apart because the
/// caller decides what to do about each:
///
/// | Outcome | What happened |
/// |---|---|
/// | [`Lookup::Found`] | the id resolved; the template may still decode to zero characters, which is a *present, empty* string |
/// | [`Lookup::Absent`] | the file is loaded and the id's record is `size == 6` — the string does not exist in this language |
/// | [`Lookup::FileNotLoaded`] | nothing is known about this id yet: it is inside the language's id space but its file has not been handed to the table |
/// | [`Lookup::OutOfRange`] | there is no such id in this language, and never will be: it is past the end of the id space |
///
/// **This type deliberately does not say what to render.** What a button with
/// no text looks like — nothing, a placeholder, the id, the old hardcoded
/// English — is the caller's decision, and an API that returned a `String`
/// would make it by construction, because it would have to return *something*.
/// `eden-locale` reports what it found; `eden-client` decides.
///
/// `FileNotLoaded` is the one that makes a **missing file-id table extraction
/// degrade rather than fault**: `REQUIRED_TABLES` is empty, so a table with no
/// files in it is a normal runtime state, and every in-range id in it answers
/// `FileNotLoaded` rather than panicking or inventing a label. A caller can
/// tell that apart from a wrong id, which is the difference between "wait for
/// the extraction" and "this id is a bug".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Lookup<'a> {
    /// The id resolved to a record.
    Found(Template<'a>),
    /// The id's file is loaded and the record is absent (`size == 6`).
    Absent,
    /// The file that would hold this id has not been loaded.
    ///
    /// A retryable miss: hand the table that file and the id resolves.
    FileNotLoaded {
        /// `id / strings_per_file` — which file the caller would need.
        file_index: u32,
    },
    /// The id is at or past the end of this language's id space.
    ///
    /// Not retryable, and a different fact from [`Lookup::FileNotLoaded`]: no
    /// file exists that would make this id resolve. This is the bound
    /// the client asserts on before dividing, where
    /// the client aborts the process and Eden returns.
    OutOfRange {
        /// `strings_per_file * files_per_language`.
        id_space: u32,
    },
}

impl<'a> Lookup<'a> {
    /// The template, if the id resolved.
    ///
    /// Discards *why* it did not, which is exactly what
    /// [`TextTable::template`] does and what `TemplateSource`'s signature can
    /// carry. Use the variants where the distinction matters.
    #[must_use]
    pub fn found(self) -> Option<Template<'a>> {
        match self {
            Self::Found(template) => Some(template),
            Self::Absent | Self::FileNotLoaded { .. } | Self::OutOfRange { .. } => None,
        }
    }
}

/// One language's text tables: the files that have been loaded, indexed by id.
///
/// **Registered and loaded are different things, and the client separates them
/// too.** The client declares how
/// many files a language has up front (99); each is opened only when a string in
/// its range is first wanted. So a table
/// that declares 99 files and holds one is a normal state, not a
/// partially-initialised one — and it is the state Eden is in whenever
/// file-id table extraction has not happened, which an empty `REQUIRED_TABLES`
/// makes a supported runtime condition rather than an error.
///
/// Deliberately not `Default`: the default parameters would both be `0`, which
/// [`TextTable::new`] rejects, so a `Default` impl would be a second
/// constructor that builds the one state the first one refuses.
#[derive(Debug)]
pub struct TextTable {
    strings_per_file: u32,
    files_per_language: u32,
    files: BTreeMap<u32, TextFile>,
}

impl TextTable {
    /// An empty table for a language of `files_per_language` files, each
    /// walked as `strings_per_file` records.
    ///
    /// Both are the client's own parameters and neither is in the format:
    /// `strings_per_file` is the client's strings-per-file parameter (read
    /// from a file with [`crate::TextFile::count_records`]) and
    /// `files_per_language` its files-per-language count. Their product
    /// is the language's whole id space, which is the bound the client
    /// asserts before it divides — `index < strings_per_file *
    /// files_per_language`. Pass what you
    /// extracted; neither is hardcoded.
    ///
    /// # Errors
    ///
    /// [`TextTableError::StringsPerFileZero`] or
    /// [`TextTableError::FilesPerLanguageZero`]. A language with no files has
    /// an empty id space, so every lookup would be out of range; that is a
    /// caller mistake rather than a state worth representing.
    pub fn new(strings_per_file: u32, files_per_language: u32) -> Result<Self, TextTableError> {
        if strings_per_file == 0 {
            return Err(TextTableError::StringsPerFileZero);
        }
        if files_per_language == 0 {
            return Err(TextTableError::FilesPerLanguageZero);
        }
        Ok(Self {
            strings_per_file,
            files_per_language,
            files: BTreeMap::new(),
        })
    }

    /// The strings-per-file count every file in this table was walked with.
    #[must_use]
    pub fn strings_per_file(&self) -> u32 {
        self.strings_per_file
    }

    /// How many files this language is declared to have, loaded or not.
    #[must_use]
    pub fn files_per_language(&self) -> u32 {
        self.files_per_language
    }

    /// The language's whole id space: `strings_per_file * files_per_language`,
    /// saturating. `99 * 1024 = 101,376` at the retail parameters. An id at or above this is
    /// [`Lookup::OutOfRange`].
    #[must_use]
    pub fn id_space(&self) -> u32 {
        self.strings_per_file
            .saturating_mul(self.files_per_language)
    }

    /// Walks one decompressed text file and files it under `file_index`,
    /// replacing any file already there.
    ///
    /// **The trailer is checked here, and this is where the free
    /// validation of `strings_per_file` actually happens.** The last byte of
    /// the file is the file's own index within its language's file set, so a
    /// walk of the wrong number of records lands somewhere else and the check
    /// fails. The client never reads those bytes; Eden does, because it is the
    /// only self-describing field in the format and the only thing that can
    /// disconfirm the parameter.
    ///
    /// **Only [`crate::Trailer::file_index`] is checked, never
    /// [`crate::Trailer::language`].** A `TextTable` makes no claim about which
    /// language it holds, so it is not entitled to reject a file for being
    /// the wrong one; a caller that cares reads `TextFile::trailer` and
    /// decides. Reading the pair as one big-endian `u16` here would be
    /// correct for English and reject every other language.
    ///
    /// # Errors
    ///
    /// [`TextTableError::FileIndexOutOfRange`] if `file_index` is past the
    /// count this table was constructed with,
    /// [`TextTableError::TrailerMismatch`] if the trailer's file index is not
    /// `file_index`, plus everything [`TextFile::parse`] can return.
    pub fn insert(&mut self, file_index: u32, bytes: &[u8]) -> Result<(), TextTableError> {
        if file_index >= self.files_per_language {
            return Err(TextTableError::FileIndexOutOfRange {
                file_index,
                files_per_language: self.files_per_language,
            });
        }
        let file = TextFile::parse(bytes, self.strings_per_file)?;
        let found = file.trailer();
        if found.map(|t| u32::from(t.file_index)) != Some(file_index) {
            return Err(TextTableError::TrailerMismatch {
                expected: file_index,
                found,
            });
        }
        tracing::debug!(
            file_index,
            bytes = bytes.len(),
            records = file.len(),
            "walked a text file"
        );
        self.files.insert(file_index, file);
        Ok(())
    }

    /// How many files have been loaded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether no file has been loaded yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The file filed under `file_index`, if it has been loaded.
    #[must_use]
    pub fn file(&self, file_index: u32) -> Option<&TextFile> {
        self.files.get(&file_index)
    }

    /// Looks `id` up, keeping the three outcomes apart.
    ///
    /// See [`Lookup`]. This is the accessor to reach for when the caller has
    /// to *do* something different about a missing file than about a string
    /// that does not exist in this language — which is every caller that has
    /// to render something.
    #[must_use]
    pub fn lookup(&self, id: u32) -> Lookup<'_> {
        let id_space = self.id_space();
        if id >= id_space {
            return Lookup::OutOfRange { id_space };
        }
        // `strings_per_file` is non-zero by construction, so neither `None`
        // is reachable; `checked_*` leaves no divide by zero reachable if a
        // future constructor forgets the check.
        let (Some(file_index), Some(record_index)) = (
            id.checked_div(self.strings_per_file),
            id.checked_rem(self.strings_per_file),
        ) else {
            return Lookup::OutOfRange { id_space };
        };
        let Some(file) = self.files.get(&file_index) else {
            return Lookup::FileNotLoaded { file_index };
        };
        file.template(record_index)
            .map_or(Lookup::Absent, Lookup::Found)
    }

    /// The record for string `id`, undecoded, with the reason for a miss
    /// discarded.
    ///
    /// `None` when the id's file is not loaded, or when the id is in range and
    /// **absent** — the `size == 6` case, which is distinct from an empty
    /// string. [`TextTable::lookup`] keeps those
    /// two apart.
    #[must_use]
    pub fn record(&self, id: u32) -> Option<Template<'_>> {
        self.lookup(id).found()
    }

    /// The localized template for `id`, or `None` when the id has no entry.
    ///
    /// The returned units are the template's **text**, already decoded — the
    /// signature `eden_text::TemplateSource` will require.
    ///
    /// `None` is the *absence*, not a substitute for it: this never returns an
    /// empty `Vec` to stand in for a missing string, and it has no fallback of
    /// its own. An empty `Vec` means the record decoded to zero characters,
    /// which is a different fact. [`TextTable::lookup`] additionally
    /// distinguishes "the string does not exist in this language" from "the
    /// file is not loaded", which is what a caller that has to render
    /// something needs.
    ///
    /// # What a caller may not conclude from a `Some`
    ///
    /// **This does not decrypt.** The payload of a record whose *coded string*
    /// carried a non-zero 64-bit security field is RC4 ciphertext, and the key
    /// travels in the coded string rather than in the archive, so a
    /// `&[u8]`-in table cannot have it. For such an id this returns a short
    /// run of noise rather than `None`, because the record carries no flag
    /// saying so — the only thing that does is a static bitmask in the client
    /// executable, which is not this crate's input.
    ///
    /// That is not a corner case in retail, where the bit-packed records are
    /// the encrypted ones and the majority. It is however not a problem for the
    /// pregame surface, every id of which is raw UTF-16 and unencrypted.
    #[must_use]
    pub fn template(&self, id: u32) -> Option<Vec<u16>> {
        Some(self.record(id)?.decode())
    }

    /// [`Self::template`] for a coded piece that carried `security`
    /// ([`crate::Template::decode_secured`]): a non-zero field decrypts the
    /// record first, as the client's decode task does.
    #[must_use]
    pub fn template_secured(&self, id: u32, security: Option<u64>) -> Option<Vec<u16>> {
        Some(self.record(id)?.decode_secured(security))
    }
}

/// The seam between the two crates.
///
/// `eden-text` gains
/// `substitute()` over a `TemplateSource` **trait**, and `eden-locale`
/// implements it. The grammar crate stays ignorant of where templates come
/// from, and the edge points one way — `eden-locale -> eden-text`.
///
/// The body is [`TextTable::template`] and nothing else. That method's whole
/// signature was chosen for this, so the impl adds no policy, and in particular
/// **no fallback**: a missing id stays missing here, and what to render instead
/// is the surface's decision, not this crate's.
impl eden_text::TemplateSource for TextTable {
    fn template(&self, id: u32) -> Option<Vec<u16>> {
        Self::template(self, id)
    }

    fn template_secured(&self, id: u32, security: Option<u64>) -> Option<Vec<u16>> {
        Self::template_secured(self, id, security)
    }
}
