//! Locating a named const table by the check text the program keeps beside it.
//!
//! Source: the search idea is from a GWCA helper script.
//!
//! # By name, never by address
//!
//! A table is asked for by its name; its address and size are read from the build in hand.
//!
//! # `scan` reports, `find` refuses
//!
//! The two entry points differ in what a failed check means:
//!
//! * [`scan`] is a **survey**. It returns every table found, each carrying its
//!   [`ValidationReport`] pass or fail. Refusing one table would destroy the survey, so it
//!   refuses none.
//! * [`find`] is the **extraction** path. A required check that fails is an `Err`, and a
//!   relocation-bearing table is refused unless the caller asked for it by name.
//!
//! # This module knows what a byte is and nothing else
//!
//! No `Skill`, no `AreaInfo`, no column schema, no field names. It never interprets a `u32` as a
//! file id, a string id or a handle. One exception, stated: [`client_key`] checks its blob's
//! first word, the version, because a blob of another version is not a blob `eden-account` can
//! key from, and refusing here keeps it out of every caller. A typed decoder takes
//! [`ConstTable::bytes`] and lives in another crate with no edge back to this one.

pub(crate) mod accessor;
mod body_colours;
mod client_key;
mod client_urls;
mod code;
mod costume_tables;
pub mod initializer;
mod party_warnings;
mod sealed_deck;
mod selector;
mod skill_table;
mod validate;

use crate::pe::{Fixup, PeError, PeImage};

pub use body_colours::{
    BodyColourTables, BodyColoursError, COLOUR_PROFESSIONS, COLOUR_RACE_ROW_LEN, COLOUR_RECORD_LEN,
    ColourTable, body_colour_tables,
};
pub use client_key::{
    CLIENT_KEY_BLOB_LEN, CLIENT_KEY_BLOB_VERSION, ClientKeyBlob, ClientKeyError, client_key,
};
pub use client_urls::{ClientUrls, ClientUrlsError, URL_KIND_MAX, client_urls};
pub use costume_tables::{
    COSTUME_BODY_PIECES, COSTUME_PROFESSIONS, CostumeAuras, CostumeBodySet, CostumeHatSet,
    CostumeTables, CostumeTablesError, NO_COSTUME_AURA, costume_auras, costume_tables,
};
pub use party_warnings::{PARTY_WARNING_COUNT, PartyWarningsError, no_string_id, party_warnings};
pub use sealed_deck::{
    SEALED_PROFESSIONS, SealedClass, SealedLists, SealedListsError, sealed_lists,
};
pub(crate) use skill_table::skill_tables_in;
pub use skill_table::{
    ATTRIB_TABLE, ENERGY_TABLE, SKILL_TABLE, SkillTables, TITLE_TABLE, skill_tables,
};
pub use validate::{Check, Outcome, Severity, ValidationReport};

pub(crate) use accessor::Accessor;
use accessor::scan_accessors;
use selector::scan_selector_accessors;
use validate::extent_boundary;

/// The client's build number.
///
/// A 16-bit number in practice, carried as a `u32` because that is the width it is read at. This
/// is **not** a cache key: it is diagnostic metadata, and it can be absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BuildId(pub u32);

impl core::fmt::Display for BuildId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Why a table could not be located.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum IdiomError {
    /// Nothing in this image names that table. The image was read and understood; the table is
    /// not there.
    #[error(
        "no table named {name} found in this image; \
         {accessors} bounded-array accessors were found"
    )]
    NotFound {
        /// The name searched for.
        name: String,
        /// How many tables the search did find, for the diagnostic.
        accessors: usize,
    },
    /// More than one distinct array answers to that name and no single reading self-validates.
    ///
    /// It happens: the same name can stand beside different start addresses.
    #[error(
        "{readings} distinct arrays match arrsize({name}), {self_validating} of \
         them with a self-validating extent; refusing rather than guessing"
    )]
    Ambiguous {
        /// The name searched for.
        name: String,
        /// Distinct `(base, count, stride)` readings.
        readings: usize,
        /// How many of them ended on a boundary the image itself defines.
        self_validating: usize,
    },
    /// The table was located and a required check failed. Nothing is emitted.
    #[error("arrsize({name}) located at {base_va:#010x} but {failed} required check(s) failed")]
    CheckFailed {
        /// The name searched for.
        name: String,
        /// The base the reading claimed.
        base_va: u64,
        /// How many required checks failed.
        failed: usize,
        /// The full report, so a caller logs every outcome rather than a
        /// summary: the summary is not the deliverable.
        report: ValidationReport,
    },
    /// The extent could not be read out of the image at all.
    #[error("arrsize({name}): {source}")]
    Unreadable {
        /// The name searched for.
        name: String,
        /// The underlying address-translation failure.
        #[source]
        source: PeError,
    },
}

/// One located const array, borrowed out of the caller's buffer.
///
/// Holding a `ConstTable` keeps the executable bytes alive and nothing more:
/// [`name`](Self::name) borrows the image's own text and [`bytes`](Self::bytes) borrows the array
/// itself. Locating a table costs no copy of it, which is this crate's allocation bound.
#[derive(Clone, Debug)]
pub struct ConstTable<'a> {
    /// The array's own name.
    pub name: &'a str,
    /// Entries.
    pub count: u32,
    /// Bytes per entry.
    pub stride: u32,
    /// Where the array starts in the loaded image.
    pub base_va: u64,
    /// `count * stride` bytes, borrowed from the same buffer the caller passed
    /// to [`PeImage::parse`]. Empty when a required check stopped the read.
    pub bytes: &'a [u8],
    /// Empty for a flat table; populated for one that is not byte-copyable.
    ///
    /// Some arrays carry relocations. Emitting those bytes without their fixups
    /// is data that looks correct and is wrong: they hold absolute VAs that
    /// mean nothing in another process.
    pub fixups: Vec<Fixup>,
    /// Every check's outcome, pass or fail.
    pub checks: ValidationReport,
    /// The source file name the program keeps beside the table.
    pub assert_file: Option<&'a str>,
    /// The line number kept with it. It differs between builds, so no table is found by it.
    pub assert_line: Option<u32>,
    /// The full text of the check kept beside the table.
    pub assert_expr: Option<&'a str>,
    /// Which choice of a function that hands out several tables gave this reading, if any.
    pub selector: Option<u32>,
}

/// How [`find_with`] should treat a table that is not byte-copyable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    /// Emit a relocation-bearing table, recording each fixup, instead of
    /// refusing it.
    ///
    /// Off by default because a relocation-bearing blob emitted raw is data
    /// that looks correct and is wrong. A caller turns it on per table, with
    /// the reason recorded beside the table's name — see
    /// [`crate::REQUIRED_TABLES`].
    pub allow_relocations: bool,
}

/// Locate one named table, refusing anything that is not byte-copyable.
///
/// `name` is the table's name, which outlives its address across builds.
///
/// # Errors
///
/// [`IdiomError::NotFound`] if nothing names that table;
/// [`IdiomError::Ambiguous`] if several distinct arrays do and none
/// self-validates; [`IdiomError::CheckFailed`] if a required check failed,
/// which includes a relocation-bearing extent under the default options;
/// [`IdiomError::Unreadable`] if the extent is outside the file's bytes.
pub fn find<'a>(image: &PeImage<'a>, name: &str) -> Result<ConstTable<'a>, IdiomError> {
    find_with(image, name, FindOptions::default())
}

/// Locate one named table.
///
/// # Errors
///
/// As [`find`].
pub fn find_with<'a>(
    image: &PeImage<'a>,
    name: &str,
    options: FindOptions,
) -> Result<ConstTable<'a>, IdiomError> {
    find_in(image, &scan_all(image), name, options)
}

/// [`find_with`] over a search already made of `image` (`crate::program`).
pub(crate) fn find_in<'a>(
    image: &PeImage<'a>,
    all: &[Accessor<'a>],
    name: &str,
    options: FindOptions,
) -> Result<ConstTable<'a>, IdiomError> {
    let chosen = locate(all, name)?;
    let table = build(image, chosen, all, options);
    let failed = table.checks.failed_required();
    if failed > 0 {
        return Err(IdiomError::CheckFailed {
            name: name.to_owned(),
            base_va: table.base_va,
            failed,
            report: table.checks,
        });
    }
    Ok(table)
}

/// Locate one table whose check text does not name it: by the source file name beside it (matched
/// as a suffix, e.g. `ConstItemPvp.cpp`) and the whole check text (e.g.
/// `index < ITEM_PVP_ITEM_COUNT`). The same refusals as [`find_with`]: several distinct readings
/// are told apart by where the table ends, or refused.
///
/// # Errors
///
/// As [`find`]; `name` in the error is `file: expr`.
pub fn find_by_assertion<'a>(
    image: &PeImage<'a>,
    file_suffix: &str,
    expr: &str,
    options: FindOptions,
) -> Result<ConstTable<'a>, IdiomError> {
    find_by_assertion_in(image, &scan_all(image), file_suffix, expr, options)
}

/// [`find_by_assertion`] over a search already made of `image`.
pub(crate) fn find_by_assertion_in<'a>(
    image: &PeImage<'a>,
    all: &[Accessor<'a>],
    file_suffix: &str,
    expr: &str,
    options: FindOptions,
) -> Result<ConstTable<'a>, IdiomError> {
    let name = format!("{file_suffix}: {expr}");
    let matching: Vec<Accessor<'a>> = all
        .iter()
        .filter(|a| {
            a.assert_expr == Some(expr) && a.assert_file.is_some_and(|f| f.ends_with(file_suffix))
        })
        .copied()
        .collect();
    let Some(first) = matching.first().copied() else {
        return Err(IdiomError::NotFound {
            name,
            accessors: all.len(),
        });
    };
    let mut readings: Vec<Accessor<'a>> = Vec::new();
    for a in &matching {
        if !readings
            .iter()
            .any(|b| (b.base_va, b.count, b.stride) == (a.base_va, a.count, a.stride))
        {
            readings.push(*a);
        }
    }
    let chosen = if readings.len() == 1 {
        first
    } else {
        let survivors: Vec<Accessor<'a>> = readings
            .iter()
            .filter(|a| extent_boundary(a, all).is_some())
            .copied()
            .collect();
        match survivors[..] {
            [only] => only,
            _ => {
                return Err(IdiomError::Ambiguous {
                    name,
                    readings: readings.len(),
                    self_validating: survivors.len(),
                });
            }
        }
    };
    let table = build(image, chosen, all, options);
    let failed = table.checks.failed_required();
    if failed > 0 {
        return Err(IdiomError::CheckFailed {
            name,
            base_va: table.base_va,
            failed,
            report: table.checks,
        });
    }
    Ok(table)
}

/// Every table the search finds, each with its validation report.
///
/// A survey, not an extraction: a table whose checks fail is **returned with the failures
/// recorded**, because refusing one would destroy the survey. Use [`find`] when a failed check
/// must be an error.
///
/// One entry per place found, not one per distinct name: one name can stand beside different
/// start addresses, and collapsing them here would hide exactly the ambiguity [`find`] exists to
/// refuse.
pub fn scan<'a>(image: &PeImage<'a>) -> Vec<ConstTable<'a>> {
    let all = scan_all(image);
    all.iter()
        .filter(|a| a.symbol().is_some())
        .map(|a| {
            build(
                image,
                *a,
                &all,
                FindOptions {
                    allow_relocations: true,
                },
            )
        })
        .collect()
}

/// The client's build number.
///
/// Read from the one small function that returns it.
/// `None` rather than a guess unless exactly one place in the image gives it. Two places are not
/// unique **even when they hold the same number**: then the search no longer identifies the
/// build number, and a value that happens to agree would be a coincidence relied on.
#[must_use]
pub fn build_id(image: &PeImage<'_>) -> Option<BuildId> {
    /// The length of the bytes matched.
    const PATTERN_LEN: usize = 8;
    const LOWEST_CREDIBLE: u32 = 0x8000;

    let mut found: Option<u32> = None;
    for (_, bytes) in image.code_sections() {
        let code = code::Code::new(bytes);
        let mut i = 0usize;
        while i.saturating_add(PATTERN_LEN) <= code.len() {
            if !(code.is(i, 0xCC)
                && code.is(i.saturating_add(1), 0xB8)
                && code.is(i.saturating_add(6), 0xC3)
                && code.is(i.saturating_add(7), 0xCC))
            {
                i = i.saturating_add(1);
                continue;
            }
            let value = code.u32(i.saturating_add(2));
            // Non-overlapping matches.
            i = i.saturating_add(PATTERN_LEN);
            let Some(value) = value else { continue };
            if !(LOWEST_CREDIBLE..=0xFFFF).contains(&value) {
                continue;
            }
            if found.is_some() {
                return None; // not unique, so not claimed
            }
            found = Some(value);
        }
    }
    found.map(BuildId)
}

// ---------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------

/// Both searches, merged in a fixed order, so a survey compares line for line across builds.
pub(crate) fn scan_all<'a>(image: &PeImage<'a>) -> Vec<Accessor<'a>> {
    let mut all = scan_accessors(image);
    all.extend(scan_selector_accessors(image));
    all.sort_by_key(|a| (a.base_va, a.stride));
    all
}

/// The one reading a name picks out.
///
/// Ambiguity is broken by the program itself: only the reading whose table ends on a boundary
/// the image defines survives. If that leaves anything other than exactly one, this refuses.
fn locate<'a>(all: &[Accessor<'a>], name: &str) -> Result<Accessor<'a>, IdiomError> {
    let named: Vec<Accessor<'a>> = all
        .iter()
        .filter(|a| a.symbol() == Some(name))
        .copied()
        .collect();
    let Some(first) = named.first().copied() else {
        return Err(IdiomError::NotFound {
            name: name.to_owned(),
            accessors: all.len(),
        });
    };

    let mut readings: Vec<Accessor<'a>> = Vec::new();
    for a in &named {
        if !readings
            .iter()
            .any(|b| (b.base_va, b.count, b.stride) == (a.base_va, a.count, a.stride))
        {
            readings.push(*a);
        }
    }
    if readings.len() == 1 {
        return Ok(first);
    }
    let survivors: Vec<Accessor<'a>> = readings
        .iter()
        .filter(|a| extent_boundary(a, all).is_some())
        .copied()
        .collect();
    if let [only] = survivors[..] {
        return Ok(only);
    }
    Err(IdiomError::Ambiguous {
        name: name.to_owned(),
        readings: readings.len(),
        self_validating: survivors.len(),
    })
}

fn build<'a>(
    image: &PeImage<'a>,
    acc: Accessor<'a>,
    all: &[Accessor<'a>],
    options: FindOptions,
) -> ConstTable<'a> {
    let (checks, bytes, fixups) = validate::run(image, &acc, all, options);
    ConstTable {
        name: acc.symbol().unwrap_or(""),
        count: acc.count,
        stride: acc.stride,
        base_va: acc.base_va,
        bytes,
        fixups,
        checks,
        assert_file: acc.assert_file,
        assert_line: acc.assert_line,
        assert_expr: acc.assert_expr,
        selector: acc.selector,
    }
}
