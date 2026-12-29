//! The party warnings' text ids (party warning id → string id), found by one search whose only
//! variable is the table's address.
//!
//! The same place holds the build's "no string" id, one past the last string id. It differs
//! between builds, so it is not matched but read ([`no_string_id`]).
//!
//! # The count
//!
//! The count, [`PARTY_WARNING_COUNT`], is assumed from the data that follows the table, which is
//! not text ids.

use crate::pe::PeImage;

/// The table's words (module docs, "The count").
pub const PARTY_WARNING_COUNT: usize = 8;

/// The search bytes before the table's address.
const HEAD: [u8; 10] = [0xC7, 0x45, 0xF4, 0x51, 0x00, 0x00, 0x00, 0x8B, 0x34, 0x85];
/// The search bytes after it.
const TAIL: [u8; 5] = [0x89, 0x45, 0xF8, 0x81, 0xFE];
/// Head, address, tail, the "no string" id (any value).
const PATTERN_LEN: usize = HEAD.len() + size_of::<u32>() + TAIL.len() + size_of::<u32>();

/// Why the table could not be read.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum PartyWarningsError {
    /// No code matches the pattern.
    #[error("no party warning table found in this image")]
    NotFound,
    /// More than one site does.
    #[error(
        "{sites} places match the party warning table's search pattern; refusing rather than guessing"
    )]
    Ambiguous {
        /// How many matched.
        sites: usize,
    },
    /// The address is not the table's bytes of constant data.
    #[error("the party warning search gave {va:#010x}, which is not constant data")]
    Unbacked {
        /// The address read.
        va: u32,
    },
}

/// The one match's table address and "no string" id.
fn site(image: &PeImage<'_>) -> Result<(u32, u32), PartyWarningsError> {
    let word = |b: &[u8]| {
        let mut w = [0u8; size_of::<u32>()];
        w.copy_from_slice(b);
        u32::from_le_bytes(w)
    };
    let mut found: Option<(u32, u32)> = None;
    let mut sites = 0usize;
    for (_, code) in image.code_sections() {
        for window in code.windows(PATTERN_LEN) {
            let (lead, rest) = window.split_at(HEAD.len());
            let (imm, rest) = rest.split_at(size_of::<u32>());
            let (tail, sentinel) = rest.split_at(TAIL.len());
            if lead != HEAD || tail != TAIL {
                continue;
            }
            sites = sites.saturating_add(1);
            found = Some((word(imm), word(sentinel)));
        }
    }
    match (sites, found) {
        (1, Some(site)) => Ok(site),
        (0, _) => Err(PartyWarningsError::NotFound),
        _ => Err(PartyWarningsError::Ambiguous { sites }),
    }
}

/// The build's "no string" id (one past the last string id the exe reserves).
///
/// # Errors
///
/// [`PartyWarningsError::NotFound`] / [`PartyWarningsError::Ambiguous`].
pub fn no_string_id(image: &PeImage<'_>) -> Result<u32, PartyWarningsError> {
    site(image).map(|(_, sentinel)| sentinel)
}

/// Party warning id → the warning's string id, from the one match.
///
/// # Errors
///
/// Each [`PartyWarningsError`] variant; see the module docs.
pub fn party_warnings(
    image: &PeImage<'_>,
) -> Result<[u32; PARTY_WARNING_COUNT], PartyWarningsError> {
    let (va, _) = site(image)?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        reason = "8 words: 32 bytes"
    )]
    let len = (PARTY_WARNING_COUNT * size_of::<u32>()) as u32;
    let bytes = super::initializer::const_bytes(image, va, len)
        .ok_or(PartyWarningsError::Unbacked { va })?;
    let mut out = [0u32; PARTY_WARNING_COUNT];
    for (word, chunk) in out
        .iter_mut()
        .zip(bytes.as_chunks::<{ size_of::<u32>() }>().0.iter())
    {
        let mut b = [0u8; size_of::<u32>()];
        b.copy_from_slice(chunk);
        *word = u32::from_le_bytes(b);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        reason = "test fixtures over eight words"
    )]

    use super::{
        HEAD, PARTY_WARNING_COUNT, PartyWarningsError, TAIL, no_string_id, party_warnings,
    };
    use crate::pe::PeImage;
    use crate::synthetic::{IMAGE_BASE, PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

    const TEXT_RVA: u32 = 0x1000;
    const RDATA_RVA: u32 = 0x2000;
    const TABLE: u32 = IMAGE_BASE + RDATA_RVA;

    /// An image with one match for each "no string" id in `sentinels`.
    fn image(sentinels: &[u32]) -> Vec<u8> {
        let mut code = vec![0xCC; 16];
        for sentinel in sentinels {
            code.extend_from_slice(&HEAD);
            code.extend_from_slice(&TABLE.to_le_bytes());
            code.extend_from_slice(&TAIL);
            code.extend_from_slice(&sentinel.to_le_bytes());
            code.extend_from_slice(&[0xCC; 8]);
        }
        let table: Vec<u8> = (0..PARTY_WARNING_COUNT as u32)
            .flat_map(|i| (0x100 + i).to_le_bytes())
            .collect();
        PeBuilder::new()
            .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
            .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, table)
            .build()
    }

    /// The "no string" id does not decide the match: every one tried reads the table; two matches
    /// are ambiguous and none is not found.
    #[test]
    fn any_sentinel_matches_and_the_site_count_decides() {
        for sentinel in [0x0001_87ca, 0x0001_8a24, 0x0001_8cc5] {
            let bytes = image(&[sentinel]);
            let ids = party_warnings(&PeImage::parse(&bytes).unwrap()).unwrap();
            assert_eq!(ids[0], 0x100, "{sentinel:#x}");
            assert_eq!(ids[PARTY_WARNING_COUNT - 1], 0x107, "{sentinel:#x}");
            let pe = PeImage::parse(&bytes).unwrap();
            assert_eq!(no_string_id(&pe), Ok(sentinel), "the sentinel is read");
        }
        let two = image(&[0x0001_87ca, 0x0001_8cc5]);
        assert_eq!(
            party_warnings(&PeImage::parse(&two).unwrap()),
            Err(PartyWarningsError::Ambiguous { sites: 2 })
        );
        let none = image(&[]);
        assert_eq!(
            party_warnings(&PeImage::parse(&none).unwrap()),
            Err(PartyWarningsError::NotFound)
        );
    }

    /// The retail executables the search matches (`crate::tests::retail`): one match each, the
    /// same eight ids in every one, each id below that build's own "no string" id. At least one
    /// executable has it.
    #[test]
    #[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
    fn every_retail_build_yields_the_warning_table() {
        let Some(files) = crate::tests::retail::executables() else {
            return;
        };
        let mut tables = Vec::new();
        for path in &files {
            let file = path.display();
            let bytes = crate::tests::retail::read(path);
            let pe = PeImage::parse(&bytes).unwrap();
            let ids = match party_warnings(&pe) {
                Ok(ids) => ids,
                Err(PartyWarningsError::NotFound) => {
                    println!("{file}: no site");
                    continue;
                }
                Err(e) => panic!("{file}: {e}"),
            };
            println!("{file}: {ids:x?}");
            let sentinel = no_string_id(&pe).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(ids.iter().all(|&id| id < sentinel), "{file}: {sentinel:#x}");
            tables.push(ids);
        }
        assert!(!tables.is_empty(), "no executable has the table");
        assert!(tables.windows(2).all(|w| w[0] == w[1]), "{tables:x?}");
    }
}
