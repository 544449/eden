//! Locating and reading the constant tables compiled into `Gw.exe`.
//!
//! Source: the search idea is from a GWCA helper script.
//!
//! A large part of the client is *compiled into the game executable* rather than stored in the
//! archive. There is **no archive-side source** for any of it, so Eden obtains it from the
//! executable or does not have it.
//!
//! # The two modules
//!
//! [`pe`] is the container half — headers, sections, VA translation, base relocations — and is
//! where `object` 0.40 is confined. [`idiom`] is the reading half: it finds the tables and the
//! build number, checks that each table is where it says, and fills the tables that are computed
//! when the program starts ([`idiom::initializer`]). It is entirely Eden's.
//! **`object` replaces the container-format half, never the reading half**, and no `object` type
//! appears in any `pub` item of this crate.
//!
//! # No fixed addresses
//!
//! Tables are searched for, never taken from a remembered address. The retail tests run against
//! **every** executable supplied, because agreement on one build cannot show that a reader is
//! general.
//!
//! # The interface, and the edge it avoids
//!
//! Extraction returns **raw** [`idiom::ConstTable`]s: `(name, count, stride, &[u8], fixups)`. A
//! typed decoder therefore takes `&[u8]` and needs no dependency on this crate, so there is **no
//! `eden-assets -> eden-exedata` edge** — the same shape `eden-container` already uses, handing an
//! opaque payload to `eden-assets`.
//!
//! # The three parser questions
//!
//! A PE from Eden's data directory is attacker-influenced, and *"it's just reading our own game's
//! exe"* is exactly the framing under which bounds checks get skipped. Every field that sizes a
//! read — `NumberOfSections`, the data-directory sizes, `SizeOfRawData`, the relocation block
//! sizes, and above all `COUNT * STRIDE` — is attacker-controlled if the file is.
//!
//! 1. **Minimum valid input.** [`pe::PeImage::parse`]'s: a DOS header, a `PE\0\0` signature, a
//!    PE32 optional header, and a section table that fits in the buffer. See that module's docs.
//! 2. **Maximum allocation, and it is stated as the decoded figure rather than the on-disk one.**
//!    Locating and returning a table costs **zero** bytes: [`idiom::ConstTable::bytes`] borrows
//!    the caller's buffer. Two allocations exist and both are bounded:
//!    * **Fixups.** `reloc_dir_size / 2 * 8` bytes — a relocation entry is 2 bytes and a
//!      [`pe::Fixup`] is 8, so this is **four times** the on-disk directory, and quoting the
//!      on-disk figure would understate it by exactly that factor.
//!    * **The table search.** [`idiom::scan`] holds one entry per place found, **88 B** each
//!      (asserted in `src/tests/unit.rs::the_documented_allocation_figures_hold`, so this figure
//!      cannot rot silently). It is bounded by the size of the executable sections and not by any
//!      field in the file, because each entry needs a distinct `(base, stride, count)` and at
//!      least one byte of code to sit on.
//!
//!    The image itself is ~10 MB resident for the duration of one parse. Reading it off disk goes
//!    through [`file::read_exe`], which refuses a file over [`file::MAX_EXE_BYTES`] (64 MiB)
//!    before reading it.
//! 3. **Truncation / unknown version / invalid offset.** Every one is an `Err`. There is no panic
//!    on any input: no indexing operator and no unchecked arithmetic appears in either module,
//!    and `fuzz/fuzz_targets/pe_extract.rs` is the standing check on that.
//!
//! # What is not universal
//!
//! Requiring a section that is not writable does **not** generalise: some tables live in writable
//! `.data`. That differs per table, so [`idiom`] records writability as its own check rather than
//! requiring its absence.

#![forbid(unsafe_code)]

pub mod file;
pub mod idiom;
pub mod pe;
pub mod program;
/// Feature `test-support`, for other crates' tests only.
#[cfg(any(test, feature = "test-support"))]
pub mod synthetic;

#[cfg(test)]
mod tests;

/// The tables Eden refuses to start without.
///
/// # It is EMPTY, and on purpose. This is not an oversight
///
/// The rule before adding anything here: no `.data` table goes in `REQUIRED_TABLES` until it is
/// known that its bytes in the file are the ones in use.
///
/// The file id table is the obvious candidate — `eden-locale` cannot resolve a string id without
/// it, and [`crate::idiom::find`] locates it. **It is nevertheless not here**, because it is in
/// writable `.data`: its bytes in the file name real, complete, per-language file sets in the
/// retail archive, but whether a running client rewrites them is not known.
///
/// # Why "not adding" is the cheap side of this decision
///
/// Membership means **fault at boot**: a table in this set that fails to locate stops Eden with
/// no degraded mode and no fallback. That is a user-visible policy change. **Not adding a table
/// needs no decision; adding one does.**
///
/// So it is extracted **on demand** by whoever wants it:
///
/// ```no_run
/// # use eden_exedata::{idiom::{self, FindOptions}, pe::PeImage};
/// # fn demo(image: &PeImage<'_>) {
/// // A .data table with base relocations, so the exception is stated at the
/// // call site rather than waived globally.
/// match idiom::find_with(image, "s_fileId", FindOptions { allow_relocations: true }) {
///     Ok(table) => { /* 18 rows of text file ids, borrowed from the image */ }
///     Err(e) => { /* DEGRADE: no table, labels fall back. Never fault. */ }
/// }
/// # }
/// ```
///
/// **Its absence must degrade, never stop the boot.** The caller gets no table
/// and its labels fall back; that is a logged degradation naming what is
/// unavailable, which is the rule for a table *outside* this set.
///
/// # If something is ever added
///
/// Two things have to travel with it, and neither is expressible in a bare name, so state both at
/// the call site: whether the table carries relocations (`FindOptions::allow_relocations`, and
/// *why* the exception is taken), and why its bytes in the file can be trusted.
pub const REQUIRED_TABLES: &[&str] = &[];
