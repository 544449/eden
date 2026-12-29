//! The characters' skin and hair colour tables (`ConstColorSkin.cpp`, `ConstColorHair.cpp`),
//! found by search bytes; which of the two a match belongs to is the source file name the program
//! keeps beside it.
//!
//! # The tables
//!
//! The info table is `[races][11 professions] {u32 first, u32 count}`; the records are 5-byte
//! packed colour entries, one array per sex, as many as the info table's furthest
//! `first + count`. Every non-empty entry starts where the previous one ended ([`chained`]).
//!
//! **The race count is read, not assumed**: it is the race bound the program checks against the
//! info table.

use crate::pe::PeImage;

/// The info table's professions.
pub const COLOUR_PROFESSIONS: usize = 11;
/// One `{first, count}` entry.
const INFO_ENTRY: usize = 8;
/// One race's row of the info table.
pub const COLOUR_RACE_ROW_LEN: usize = COLOUR_PROFESSIONS * INFO_ENTRY;
/// One packed colour record.
pub const COLOUR_RECORD_LEN: usize = 5;
/// Records no table may exceed.
const MAX_RECORDS: u32 = 4096;
/// Races no table may exceed.
const MAX_RACES: u32 = 64;

// The search bytes.
const LOAD_INFO_SIB: [u8; 3] = [0x8B, 0x0C, 0xD5];
const STORE_COUNT: [u8; 2] = [0x89, 0x08];
const RECORDS_IMM32: u8 = 0xB8;
const SKIP_IF_SEX0: [u8; 2] = [0x74, 0x05];
const FILE_IMM32: u8 = 0xBA;
/// The length of the whole match.
const PATTERN_LEN: usize = 3 + 4 + 2 + 1 + 4 + 2 + 1 + 4 + 3 + 4;
/// How far before the match the source file name is looked for.
const FILE_WINDOW: usize = 0x60;
/// The longest file name read back.
const FILE_LIMIT: u32 = 260;

/// The two source files.
const HAIR_FILE: &str = "ConstColorHair.cpp";
const SKIN_FILE: &str = "ConstColorSkin.cpp";

/// One colour kind's tables, borrowed from the caller's image buffer.
#[derive(Clone, Copy, Debug)]
pub struct ColourTable<'a> {
    /// The info table, `races` rows of [`COLOUR_RACE_ROW_LEN`] bytes.
    pub info: &'a [u8],
    /// The race count.
    pub races: u32,
    /// The records per sex, `record_count * 5` bytes each.
    pub records: [&'a [u8]; 2],
    /// Records per sex.
    pub record_count: u32,
}

/// Both kinds.
#[derive(Clone, Copy, Debug)]
pub struct BodyColourTables<'a> {
    /// `ConstColorHair.cpp`.
    pub hair: ColourTable<'a>,
    /// `ConstColorSkin.cpp`.
    pub skin: ColourTable<'a>,
}

/// Why the tables could not be extracted.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum BodyColoursError {
    /// Nothing of that file matched.
    #[error("no {file} colour accessor in this image")]
    NotFound {
        /// The source file.
        file: &'static str,
    },
    /// More than one place did.
    #[error("{sites} {file} colour accessors match; refusing rather than guessing")]
    Ambiguous {
        /// The source file.
        file: &'static str,
        /// How many matched.
        sites: usize,
    },
    /// A table is not constant, file-backed data, or does not chain.
    #[error("the {file} colour tables are not shaped as the accessor reads them")]
    Shape {
        /// The source file.
        file: &'static str,
    },
}

/// One match: the info table, the records per sex, and the file it belongs to.
#[derive(Clone, Copy, Debug)]
struct Site {
    info: u32,
    records: [u32; 2],
    file: Option<&'static str>,
}

/// Finds both kinds' tables.
///
/// # Errors
///
/// Each [`BodyColoursError`] variant, per kind.
pub fn body_colour_tables<'a>(
    image: &PeImage<'a>,
) -> Result<BodyColourTables<'a>, BodyColoursError> {
    let sites = sites(image);
    let accessors = super::accessor::scan_accessors(image);
    Ok(BodyColourTables {
        hair: table(image, &sites, &accessors, HAIR_FILE)?,
        skin: table(image, &sites, &accessors, SKIN_FILE)?,
    })
}

/// The race bound for the info table at `info`: the count of the one search result at that
/// table's count column whose row is one race long.
fn races(accessors: &[super::accessor::Accessor<'_>], info: u32) -> Option<u32> {
    let count_column = u64::from(info).checked_add(4)?;
    let row = u32::try_from(COLOUR_RACE_ROW_LEN).ok()?;
    let mut bounds = accessors
        .iter()
        .filter(|a| a.base_va == count_column && a.stride == row)
        .map(|a| a.count);
    let first = bounds.next()?;
    (bounds.all(|b| b == first) && (1..=MAX_RACES).contains(&first)).then_some(first)
}

/// Every match in the image's code, with its file.
fn sites(image: &PeImage<'_>) -> Vec<Site> {
    let mut out = Vec::new();
    for (_, code) in image.code_sections() {
        for (at, window) in code.windows(PATTERN_LEN).enumerate() {
            let Some(site) = matched(window) else {
                continue;
            };
            let file = at
                .checked_sub(FILE_WINDOW)
                .and_then(|start| code.get(start..at))
                .and_then(|before| assertion_file(image, before));
            out.push(Site { file, ..site });
        }
    }
    out
}

/// The three addresses, if `w` is a match.
fn matched(w: &[u8]) -> Option<Site> {
    let mut at = 0usize;
    let mut take = |n: usize| {
        let s = w.get(at..at.checked_add(n)?)?;
        at = at.checked_add(n)?;
        Some(s)
    };
    let u32_of = |s: &[u8]| -> Option<u32> { Some(u32::from_le_bytes(s.try_into().ok()?)) };
    (take(3)? == LOAD_INFO_SIB).then_some(())?;
    let count_va = u32_of(take(4)?)?;
    (take(2)? == STORE_COUNT).then_some(())?;
    (take(1)? == [RECORDS_IMM32]).then_some(())?;
    let sex0 = u32_of(take(4)?)?;
    (take(2)? == SKIP_IF_SEX0).then_some(())?;
    (take(1)? == [RECORDS_IMM32]).then_some(())?;
    let sex1 = u32_of(take(4)?)?;
    (take(3)? == LOAD_INFO_SIB).then_some(())?;
    let first_va = u32_of(take(4)?)?;
    (count_va.checked_sub(4)? == first_va).then_some(Site {
        info: first_va,
        records: [sex0, sex1],
        file: None,
    })
}

/// The last of the two source file names that `before` refers to.
fn assertion_file(image: &PeImage<'_>, before: &[u8]) -> Option<&'static str> {
    before
        .windows(5)
        .rev()
        .filter_map(|w| match w {
            [FILE_IMM32, a, b, c, d] => Some(u32::from_le_bytes([*a, *b, *c, *d])),
            _ => None,
        })
        .find_map(|va| {
            let s = image.cstring_va(u64::from(va), FILE_LIMIT);
            [HAIR_FILE, SKIN_FILE]
                .into_iter()
                .find(|f| s.ends_with(f.as_bytes()))
        })
}

/// The one site of `file`, read and checked.
fn table<'a>(
    image: &PeImage<'a>,
    sites: &[Site],
    accessors: &[super::accessor::Accessor<'_>],
    file: &'static str,
) -> Result<ColourTable<'a>, BodyColoursError> {
    let mine: Vec<&Site> = sites.iter().filter(|s| s.file == Some(file)).collect();
    let site = match mine.as_slice() {
        [one] => *one,
        [] => return Err(BodyColoursError::NotFound { file }),
        _ => {
            return Err(BodyColoursError::Ambiguous {
                file,
                sites: mine.len(),
            });
        }
    };
    let shape = || BodyColoursError::Shape { file };
    let races = races(accessors, site.info).ok_or_else(shape)?;
    let info_len = u32::try_from(COLOUR_RACE_ROW_LEN)
        .ok()
        .and_then(|row| row.checked_mul(races))
        .ok_or_else(shape)?;
    let info = super::initializer::const_bytes(image, site.info, info_len).ok_or_else(shape)?;
    let record_count = chained(info).ok_or_else(shape)?;
    let record_len = u32::try_from(COLOUR_RECORD_LEN).map_err(|_| shape())?;
    let len = record_count.checked_mul(record_len).ok_or_else(shape)?;
    let [s0, s1] = site.records;
    let r0 = super::initializer::const_bytes(image, s0, len).ok_or_else(shape)?;
    let r1 = super::initializer::const_bytes(image, s1, len).ok_or_else(shape)?;
    Ok(ColourTable {
        info,
        races,
        records: [r0, r1],
        record_count,
    })
}

/// The record count `info` implies, if every non-empty entry starts where
/// the previous one ended (from 0) and the total is plausible.
fn chained(info: &[u8]) -> Option<u32> {
    let mut next = 0u32;
    for e in info.as_chunks::<INFO_ENTRY>().0 {
        let first = u32::from_le_bytes(e.get(..4)?.try_into().ok()?);
        let count = u32::from_le_bytes(e.get(4..8)?.try_into().ok()?);
        if count == 0 {
            continue;
        }
        if first != next {
            return None;
        }
        next = next.checked_add(count)?;
    }
    (next > 0 && next <= MAX_RECORDS).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(info: u32, s0: u32, s1: u32) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(LOAD_INFO_SIB);
        v.extend(info.wrapping_add(4).to_le_bytes());
        v.extend(STORE_COUNT);
        v.push(RECORDS_IMM32);
        v.extend(s0.to_le_bytes());
        v.extend(SKIP_IF_SEX0);
        v.push(RECORDS_IMM32);
        v.extend(s1.to_le_bytes());
        v.extend(LOAD_INFO_SIB);
        v.extend(info.to_le_bytes());
        v
    }

    #[test]
    fn the_accessor_tail_gives_info_and_both_record_arrays() {
        let p = pattern(0x0040_1000, 0x0040_2000, 0x0040_3000);
        assert_eq!(p.len(), PATTERN_LEN);
        let s = matched(&p).expect("matches");
        assert_eq!(
            (s.info, s.records),
            (0x0040_1000, [0x0040_2000, 0x0040_3000])
        );
        // `.count` must be `.first + 4`.
        let mut bad = p.clone();
        if let Some(b) = bad.get_mut(3) {
            *b = b.wrapping_add(8);
        }
        assert!(matched(&bad).is_none());
    }

    #[test]
    fn the_info_table_must_chain() {
        fn put(info: &mut Vec<u8>, i: usize, first: u32, count: u32) {
            let o = i * INFO_ENTRY;
            info.splice(o..o + 4, first.to_le_bytes());
            info.splice(o + 4..o + 8, count.to_le_bytes());
        }
        let mut info = vec![0u8; 4 * COLOUR_RACE_ROW_LEN];
        put(&mut info, 1, 0, 8);
        put(&mut info, 5, 8, 3);
        assert_eq!(chained(&info), Some(11));
        put(&mut info, 6, 12, 1);
        assert_eq!(chained(&info), None, "a gap");
        assert_eq!(chained(&vec![0u8; 4 * COLOUR_RACE_ROW_LEN]), None, "empty");
    }

    fn accessor(
        count: u32,
        stride: usize,
        base_va: u64,
    ) -> super::super::accessor::Accessor<'static> {
        super::super::accessor::Accessor {
            count,
            stride: u32::try_from(stride).unwrap(),
            base_va,
            index_scale_va: 0,
            assert_line: None,
            assert_file: None,
            assert_file_va: None,
            assert_expr: None,
            selector: None,
        }
    }

    /// The race bound is the search result at `info + 4` with a race row's length; one at
    /// `info`, a different length, two disagreeing ones or none are no bound.
    #[test]
    fn the_race_count_is_the_accessors_bound_on_the_count_column() {
        const INFO: u32 = 0x0040_4000;
        let at = u64::from(INFO) + 4;
        let row = COLOUR_RACE_ROW_LEN;
        assert_eq!(races(&[accessor(6, row, at)], INFO), Some(6));
        assert_eq!(races(&[accessor(4, row, at)], INFO), Some(4));
        assert_eq!(
            races(&[accessor(6, row, at), accessor(6, row, at)], INFO),
            Some(6)
        );
        assert_eq!(
            races(&[accessor(6, row, at - 4)], INFO),
            None,
            "the .first column"
        );
        assert_eq!(races(&[accessor(6, 8, at)], INFO), None, "not a race row");
        assert_eq!(
            races(&[accessor(6, row, at), accessor(4, row, at)], INFO),
            None
        );
        assert_eq!(races(&[accessor(0, row, at)], INFO), None);
        assert_eq!(races(&[], INFO), None);
    }
}
