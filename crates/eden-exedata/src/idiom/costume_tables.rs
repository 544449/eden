//! The costume tables: which body pieces a costume dresses each profession in, and which
//! headpiece a festival hat becomes.
//!
//! The body table is `[count][10][4]` words (slot 0 boots, 1 leggings, 2 gloves, 3 chest), the hat
//! table `[count][10]`, both indexed by **profession − 1**. Sets are numbered from 1. Each word is
//! a composite item id; a set of zeros is an unused placeholder. **Set numbers are per build**, so
//! a consumer keys a set by its rows (the client matches the Warrior row), never by its number.
//! **The count is read, never assumed** (GWToolbox's `ArmoryWindow` hard-codes 0x17 / 0x3c).
//!
//! Each table is found by search bytes and confirmed by the check text kept beside them; one
//! match per table, or refused.
//!
//! Source: GWToolbox++ `ArmoryWindow::Initialize`.

use crate::pe::PeImage;

/// Professions per set (profession id 1..=10, stored 0-based).
pub const COSTUME_PROFESSIONS: usize = 10;
/// Body pieces per profession: boots, leggings, gloves, chest.
pub const COSTUME_BODY_PIECES: usize = 4;
/// The largest set count accepted.
const MAX_SETS: u8 = 0x7f;

/// The body table's search bytes, up to the address.
const BODY_CHAIN: [u8; 12] = [
    0x8D, 0x04, 0xB6, 0x8D, 0x04, 0x43, 0x8D, 0x04, 0x87, 0x8B, 0x04, 0x85,
];
/// The hat table's search bytes, up to the address.
const HAT_CHAIN: [u8; 9] = [0x8D, 0x04, 0xB6, 0x8D, 0x04, 0x47, 0x8B, 0x04, 0x85];
/// The body table's check text.
const BODY_ASSERT: &[u8] = b"set - 1 < COSTUME_BODY_COUNT";
/// The hat table's check text.
const HAT_ASSERT: &[u8] = b"set - 1 < COSTUME_HAT_COUNT";
/// How far before the search bytes the check may start.
const ASSERT_WINDOW: usize = 0x60;

/// The check's fixed bytes at their offsets.
const ASSERT_OPCODES: [(usize, u8); 6] = [
    (0, 0x83),
    (1, 0xF8),
    (3, 0x72),
    (5, 0x68),
    (10, 0xBA),
    (15, 0xB9),
];
/// The set count's offset in the check.
const ASSERT_COUNT_AT: usize = 2;
/// The text address's offset in the check.
const ASSERT_EXPR_AT: usize = 16;
/// The check's matched length.
const ASSERT_LEN: usize = ASSERT_EXPR_AT + size_of::<u32>();

/// One set's body pieces, per profession − 1, per body slot.
pub type CostumeBodySet = [[u32; COSTUME_BODY_PIECES]; COSTUME_PROFESSIONS];
/// One set's festival hats, per profession − 1.
pub type CostumeHatSet = [u32; COSTUME_PROFESSIONS];

/// Both tables, set 1 first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostumeTables {
    /// `COSTUME_BODY_COUNT` sets.
    pub body: Vec<CostumeBodySet>,
    /// `COSTUME_HAT_COUNT` sets.
    pub hats: Vec<CostumeHatSet>,
}

/// Why the tables could not be read.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum CostumeTablesError {
    /// Nothing for this table matched.
    #[error("no {table} costume accessor in this image")]
    NotFound {
        /// `"body"` or `"hat"`.
        table: &'static str,
    },
    /// More than one place did.
    #[error("{sites} sites match the {table} costume accessor; refusing rather than guessing")]
    Ambiguous {
        /// `"body"` or `"hat"`.
        table: &'static str,
        /// How many matched.
        sites: usize,
    },
    /// The count is zero or past `MAX_SETS`.
    #[error("the {table} costume accessor bounds the set at {count}")]
    Count {
        /// `"body"` or `"hat"`.
        table: &'static str,
        /// The count read.
        count: u8,
    },
    /// The table is not constant data in the file.
    #[error("the {table} costume table at {va:#010x} is not constant data")]
    Unbacked {
        /// `"body"` or `"hat"`.
        table: &'static str,
        /// Its address.
        va: u32,
    },
}

fn word(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(..size_of::<u32>())?.try_into().ok()?,
    ))
}

/// The set count of the check that names `expr` within [`ASSERT_WINDOW`] bytes before `chain_at`
/// in `code`.
fn assert_count(image: &PeImage<'_>, code: &[u8], chain_at: usize, expr: &[u8]) -> Option<u8> {
    let from = chain_at.saturating_sub(ASSERT_WINDOW);
    (from..chain_at).find_map(|at| {
        let block = code.get(at..at.checked_add(ASSERT_LEN)?)?;
        let shaped = ASSERT_OPCODES
            .iter()
            .all(|&(offset, byte)| block.get(offset) == Some(&byte));
        let named = shaped
            && word(block.get(ASSERT_EXPR_AT..)?)
                .is_some_and(|va| image.cstring_va(u64::from(va), 64) == expr);
        named.then(|| block.get(ASSERT_COUNT_AT).copied()).flatten()
    })
}

/// The one match of `chain` whose check names `expr`: `(count, address)`.
fn site(
    image: &PeImage<'_>,
    table: &'static str,
    chain: &[u8],
    expr: &[u8],
) -> Result<(u8, u32), CostumeTablesError> {
    let mut found = None;
    let mut sites = 0usize;
    for (_, code) in image.code_sections() {
        for (at, window) in code.windows(chain.len()).enumerate() {
            if window != chain {
                continue;
            }
            let Some(base) = at
                .checked_add(chain.len())
                .and_then(|end| code.get(end..))
                .and_then(word)
            else {
                continue;
            };
            let Some(count) = assert_count(image, code, at, expr) else {
                continue;
            };
            sites = sites.saturating_add(1);
            found = Some((count, base));
        }
    }
    match (sites, found) {
        (1, Some((count, _))) if count == 0 || count > MAX_SETS => {
            Err(CostumeTablesError::Count { table, count })
        }
        (1, Some(site)) => Ok(site),
        (0, _) => Err(CostumeTablesError::NotFound { table }),
        _ => Err(CostumeTablesError::Ambiguous { table, sites }),
    }
}

/// `count` records of `record` words at `base + record * 4` (the sets are numbered from 1), as
/// words.
fn read_sets(
    image: &PeImage<'_>,
    table: &'static str,
    base: u32,
    count: u8,
    record: usize,
) -> Result<Vec<u32>, CostumeTablesError> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        reason = "record is 1, 10 or 40 words, count at most 0x7f: under 21 KiB"
    )]
    let (stride, len) = {
        let stride = (record * size_of::<u32>()) as u32;
        (stride, stride * u32::from(count))
    };
    let va = base.wrapping_add(stride);
    let bytes = super::initializer::const_bytes(image, va, len)
        .ok_or(CostumeTablesError::Unbacked { table, va })?;
    Ok(bytes
        .as_chunks::<{ size_of::<u32>() }>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect())
}

/// Both costume tables (module docs).
///
/// # Errors
///
/// Each [`CostumeTablesError`] variant, for whichever table failed first.
pub fn costume_tables(image: &PeImage<'_>) -> Result<CostumeTables, CostumeTablesError> {
    const BODY_RECORD: usize = COSTUME_PROFESSIONS * COSTUME_BODY_PIECES;
    let (count, base) = site(image, "body", &BODY_CHAIN, BODY_ASSERT)?;
    let words = read_sets(image, "body", base, count, BODY_RECORD)?;
    let body = words
        .as_chunks::<BODY_RECORD>()
        .0
        .iter()
        .map(|set| {
            let mut out: CostumeBodySet = [[0; COSTUME_BODY_PIECES]; COSTUME_PROFESSIONS];
            for (profession, pieces) in out.iter_mut().zip(set.as_chunks::<COSTUME_BODY_PIECES>().0)
            {
                *profession = *pieces;
            }
            out
        })
        .collect();
    let (count, base) = site(image, "hat", &HAT_CHAIN, HAT_ASSERT)?;
    let words = read_sets(image, "hat", base, count, COSTUME_PROFESSIONS)?;
    let hats = words.as_chunks::<COSTUME_PROFESSIONS>().0.to_vec();
    Ok(CostumeTables { body, hats })
}

/// Aura 44: a set that links no aura.
pub const NO_COSTUME_AURA: u32 = 0x2C;

/// The fixed bytes of an aura table's check and read, at their offsets.
const AURA_OPCODES: [(usize, u8); 14] = [
    (0, 0x8D),
    (1, 0x4E),
    (2, 0xFF),
    (3, 0x83),
    (4, 0xF9),
    (6, 0x72),
    (7, 0x14),
    (8, 0x68),
    (13, 0xBA),
    (18, 0xB9),
    (23, 0xE8),
    (28, 0x8B),
    (29, 0x04),
    (30, 0xB5),
];
/// The set count's offset in an aura match.
const AURA_COUNT_AT: usize = 5;
/// The check text's offset in an aura match.
const AURA_EXPR_AT: usize = 19;
/// The table address's offset in an aura match.
const AURA_BASE_AT: usize = 31;
/// An aura match's length.
const AURA_LEN: usize = AURA_BASE_AT + size_of::<u32>();

/// Both aura tables, set 1 first: each set's aura, [`NO_COSTUME_AURA`] for
/// none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CostumeAuras {
    /// `COSTUME_BODY_COUNT` words.
    pub body: Vec<u32>,
    /// `COSTUME_HAT_COUNT` words.
    pub hats: Vec<u32>,
}

/// The one aura match whose check names `expr`: `(count, address)`.
fn aura_site(
    image: &PeImage<'_>,
    table: &'static str,
    expr: &[u8],
) -> Result<(u8, u32), CostumeTablesError> {
    let mut found = None;
    let mut sites = 0usize;
    for (_, code) in image.code_sections() {
        for window in code.windows(AURA_LEN) {
            let shaped = AURA_OPCODES
                .iter()
                .all(|&(offset, byte)| window.get(offset) == Some(&byte));
            if !shaped
                || window
                    .get(AURA_EXPR_AT..)
                    .and_then(word)
                    .is_none_or(|va| image.cstring_va(u64::from(va), 64) != expr)
            {
                continue;
            }
            let (Some(&count), Some(base)) = (
                window.get(AURA_COUNT_AT),
                window.get(AURA_BASE_AT..).and_then(word),
            ) else {
                continue;
            };
            sites = sites.saturating_add(1);
            found = Some((count, base));
        }
    }
    match (sites, found) {
        (1, Some((count, _))) if count == 0 || count > MAX_SETS => {
            Err(CostumeTablesError::Count { table, count })
        }
        (1, Some(site)) => Ok(site),
        (0, _) => Err(CostumeTablesError::NotFound { table }),
        _ => Err(CostumeTablesError::Ambiguous { table, sites }),
    }
}

/// Both aura tables ([`CostumeAuras`]).
///
/// # Errors
///
/// Each [`CostumeTablesError`] variant, for whichever table failed first
/// (`"body aura"` / `"hat aura"`).
pub fn costume_auras(image: &PeImage<'_>) -> Result<CostumeAuras, CostumeTablesError> {
    let (count, base) = aura_site(image, "body aura", BODY_ASSERT)?;
    let body = read_sets(image, "body aura", base, count, 1)?;
    let (count, base) = aura_site(image, "hat aura", HAT_ASSERT)?;
    let hats = read_sets(image, "hat aura", base, count, 1)?;
    Ok(CostumeAuras { body, hats })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        reason = "test fixtures of a few hundred words"
    )]

    use super::{
        ASSERT_LEN, BODY_ASSERT, BODY_CHAIN, COSTUME_BODY_PIECES, COSTUME_PROFESSIONS,
        CostumeTablesError, HAT_ASSERT, HAT_CHAIN, costume_auras, costume_tables,
    };
    use crate::pe::PeImage;
    use crate::synthetic::{IMAGE_BASE, PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

    const TEXT_RVA: u32 = 0x1000;
    const RDATA_RVA: u32 = 0x4000;
    /// Where the two assertion strings sit in `.rdata`.
    const BODY_EXPR: u32 = IMAGE_BASE + RDATA_RVA;
    const HAT_EXPR: u32 = BODY_EXPR + 0x40;
    /// The addresses in the made-up code (one set before the data).
    const BODY_BASE: u32 = IMAGE_BASE + RDATA_RVA + 0x100;

    /// A check naming `expr` with `count`.
    fn assert_block(count: u8, expr: u32) -> Vec<u8> {
        let mut b = vec![0x83, 0xF8, count, 0x72, 0x14, 0x68];
        b.extend_from_slice(&0x51bu32.to_le_bytes());
        b.push(0xBA);
        b.extend_from_slice(&(IMAGE_BASE + RDATA_RVA + 0x80).to_le_bytes());
        b.push(0xB9);
        b.extend_from_slice(&expr.to_le_bytes());
        assert_eq!(b.len(), ASSERT_LEN);
        b
    }

    /// An image with `bodies` body matches and one hat match over `body_sets` / `hat_sets` sets
    /// whose words count up from 0x100.
    fn image(bodies: usize, body_sets: u8, hat_sets: u8) -> Vec<u8> {
        let body_len = usize::from(body_sets) * COSTUME_PROFESSIONS * COSTUME_BODY_PIECES * 4;
        let hat_base = BODY_BASE + 0xA0 + body_len as u32 + 0x40;
        let mut code = vec![0xCC; 16];
        for _ in 0..bodies {
            code.extend_from_slice(&[0x55, 0x8B, 0xEC, 0x8D, 0x46, 0xFF]);
            code.extend(assert_block(body_sets, BODY_EXPR));
            code.extend_from_slice(&[0xE8, 0, 0, 0, 0, 0x8B, 0x7D, 0x0C]);
            code.extend(assert_block(4, IMAGE_BASE + RDATA_RVA + 0x90));
            code.extend_from_slice(&BODY_CHAIN);
            code.extend_from_slice(&BODY_BASE.to_le_bytes());
            code.extend_from_slice(&[0xC3, 0xCC, 0xCC, 0xCC]);
        }
        code.extend_from_slice(&[0x55, 0x8B, 0xEC, 0x8D, 0x46, 0xFF]);
        code.extend(assert_block(hat_sets, HAT_EXPR));
        code.extend_from_slice(&[0xE8, 0, 0, 0, 0]);
        code.extend_from_slice(&HAT_CHAIN);
        code.extend_from_slice(&hat_base.to_le_bytes());
        code.extend_from_slice(&[0xC3]);

        let mut rdata = vec![0u8; 0x100 + 0xA0];
        rdata[..BODY_ASSERT.len()].copy_from_slice(BODY_ASSERT);
        rdata[0x40..0x40 + HAT_ASSERT.len()].copy_from_slice(HAT_ASSERT);
        let body_words = body_len >> 2;
        rdata.extend((0..body_words as u32).flat_map(|i| (0x100 + i).to_le_bytes()));
        rdata.resize((hat_base - IMAGE_BASE - RDATA_RVA) as usize + 0x28, 0);
        let hat_words = usize::from(hat_sets) * COSTUME_PROFESSIONS;
        rdata.extend((0..hat_words as u32).flat_map(|i| (0x900 + i).to_le_bytes()));
        PeBuilder::new()
            .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
            .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, rdata)
            .build()
    }

    /// The count is read from the check and the table starts one set past the address found,
    /// profession-major then slot.
    #[test]
    fn the_counts_and_the_tables_are_read_from_the_accessors() {
        let bytes = image(1, 3, 5);
        let tables = costume_tables(&PeImage::parse(&bytes).unwrap()).unwrap();
        assert_eq!(tables.body.len(), 3);
        assert_eq!(tables.hats.len(), 5);
        assert_eq!(tables.body[0][0], [0x100, 0x101, 0x102, 0x103]);
        assert_eq!(tables.body[0][1][0], 0x104, "the next profession");
        assert_eq!(tables.body[1][0][0], 0x100 + 40, "the next set");
        assert_eq!(tables.hats[0][0], 0x900);
        assert_eq!(tables.hats[4][9], 0x900 + 49);
    }

    /// An aura match over `expr` with `count` sets and address `base`.
    fn aura_accessor(count: u8, expr: u32, base: u32) -> Vec<u8> {
        let mut b = vec![0x55, 0x8B, 0xEC, 0x56, 0x8B, 0x75, 0x08];
        b.extend_from_slice(&[0x8D, 0x4E, 0xFF, 0x83, 0xF9, count, 0x72, 0x14, 0x68]);
        b.extend_from_slice(&0x531u32.to_le_bytes());
        b.push(0xBA);
        b.extend_from_slice(&(IMAGE_BASE + RDATA_RVA + 0x80).to_le_bytes());
        b.push(0xB9);
        b.extend_from_slice(&expr.to_le_bytes());
        b.extend_from_slice(&[0xE8, 0x7D, 0xB1, 0xB9, 0xFF, 0x8B, 0x04, 0xB5]);
        b.extend_from_slice(&base.to_le_bytes());
        b.extend_from_slice(&[0x5E, 0x5D, 0xC3]);
        b
    }

    /// **The costume auras are each set's word one past the address found**, the body's and the
    /// hat's told apart by the check they name, and the body and hat table code never matches.
    /// Fails when every set reads the set before's aura, or the two tables are swapped.
    #[test]
    fn the_aura_tables_are_read_from_their_accessors() {
        let body_base = IMAGE_BASE + RDATA_RVA + 0x100;
        let hat_base = body_base + 0x40;
        let mut code = aura_accessor(3, BODY_EXPR, body_base);
        code.extend(aura_accessor(5, HAT_EXPR, hat_base));
        let mut rdata = vec![0u8; 0x100];
        rdata[..BODY_ASSERT.len()].copy_from_slice(BODY_ASSERT);
        rdata[0x40..0x40 + HAT_ASSERT.len()].copy_from_slice(HAT_ASSERT);
        for word in [0xEE, 0x2C, 0x29, 0x2C] {
            rdata.extend_from_slice(&u32::to_le_bytes(word));
        }
        rdata.resize(0x140, 0);
        for word in [0xEE, 0x2C, 0x2C, 0x2C, 0x2A, 0x2C] {
            rdata.extend_from_slice(&u32::to_le_bytes(word));
        }
        let bytes = PeBuilder::new()
            .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
            .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, rdata)
            .build();
        let auras = costume_auras(&PeImage::parse(&bytes).unwrap()).unwrap();
        assert_eq!(auras.body, [0x2C, 0x29, 0x2C]);
        assert_eq!(auras.hats, [0x2C, 0x2C, 0x2C, 0x2A, 0x2C]);
        // The other image has no aura table.
        let composites = image(1, 3, 5);
        assert_eq!(
            costume_auras(&PeImage::parse(&composites).unwrap()),
            Err(CostumeTablesError::NotFound { table: "body aura" })
        );
    }

    /// Retail: in every executable that holds the costume tables
    /// (`crate::tests::retail`; an older build without them is passed over),
    /// the aura tables are as long as the set tables, and the hat set whose
    /// Warrior hat is the Divine Halo (`0xB01`) links aura 42 (model 368336,
    /// GWToolbox), its set number differing per build. At least one executable
    /// holds them.
    #[test]
    #[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
    fn every_retail_build_links_the_halo_hat_to_aura_42() {
        const DIVINE_HALO: u32 = 0xB01;
        let Some(files) = crate::tests::retail::executables() else {
            return;
        };
        let mut found = 0;
        for path in &files {
            let file = path.display();
            let bytes = crate::tests::retail::read(path);
            let image = PeImage::parse(&bytes).unwrap();
            let Ok(tables) = costume_tables(&image) else {
                println!("{file}: no costume tables");
                continue;
            };
            found += 1;
            let auras = costume_auras(&image).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!(auras.body.len(), tables.body.len(), "{file}");
            assert_eq!(auras.hats.len(), tables.hats.len(), "{file}");
            let set = tables
                .hats
                .iter()
                .position(|s| s[0] == DIVINE_HALO)
                .unwrap_or_else(|| panic!("{file}: no Divine Halo hat set"));
            println!(
                "{file}: Divine Halo hat set {}, aura {}",
                set + 1,
                auras.hats[set]
            );
            assert_eq!(auras.hats[set], 42, "{file}");
        }
        assert!(found > 0, "no executable holds the costume tables");
    }

    /// Two body matches are refused; none is not found.
    #[test]
    fn the_site_count_decides() {
        let two = image(2, 3, 5);
        assert_eq!(
            costume_tables(&PeImage::parse(&two).unwrap()),
            Err(CostumeTablesError::Ambiguous {
                table: "body",
                sites: 2
            })
        );
        let none = image(0, 3, 5);
        assert_eq!(
            costume_tables(&PeImage::parse(&none).unwrap()),
            Err(CostumeTablesError::NotFound { table: "body" })
        );
    }

    /// A zero count is refused rather than read as an empty table.
    #[test]
    fn a_zero_count_is_refused() {
        let bytes = image(1, 0, 5);
        assert_eq!(
            costume_tables(&PeImage::parse(&bytes).unwrap()),
            Err(CostumeTablesError::Count {
                table: "body",
                count: 0
            })
        );
    }

    /// The retail executables that hold the costume tables
    /// (`crate::tests::retail`): tens of body sets and tens of hat sets, every
    /// word of a filled set a non-zero composite id (fits a `u16`), and every
    /// filled set of a build with fewer sets a set of one with more. At least
    /// one executable holds them.
    #[test]
    #[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
    fn every_retail_build_yields_the_costume_tables() {
        let Some(files) = crate::tests::retail::executables() else {
            return;
        };
        let mut all = Vec::new();
        for path in &files {
            let file = path.display();
            let bytes = crate::tests::retail::read(path);
            let Ok(tables) = costume_tables(&PeImage::parse(&bytes).unwrap()) else {
                println!("{file}: no costume tables");
                continue;
            };
            println!(
                "{file}: {} body sets, {} hat sets; set 1 Warrior chest {:#x}, hat {:#x}",
                tables.body.len(),
                tables.hats.len(),
                tables.body[0][0][3],
                tables.hats[0][0]
            );
            assert!(
                (10..100).contains(&tables.body.len()),
                "{file}: {}",
                tables.body.len()
            );
            assert!(
                (10..200).contains(&tables.hats.len()),
                "{file}: {}",
                tables.hats.len()
            );
            for (n, set) in tables.body.iter().enumerate() {
                let words: Vec<u32> = set.iter().flatten().copied().collect();
                let empty = words.iter().all(|&w| w == 0);
                assert!(
                    empty || words.iter().all(|&w| w != 0 && u16::try_from(w).is_ok()),
                    "{file}: body set {}: {words:x?}",
                    n + 1
                );
            }
            for &w in tables.hats.iter().flatten() {
                assert!(w != 0 && u16::try_from(w).is_ok(), "{file}: hat {w:#x}");
            }
            let empty: Vec<usize> = (1..=tables.body.len())
                .filter(|&n| tables.body[n - 1].iter().flatten().all(|&w| w == 0))
                .collect();
            println!("{file}: empty body sets {empty:?}");
            all.push(tables);
        }
        assert!(!all.is_empty(), "no executable holds the costume tables");
        // Set numbers are per build, so a set is its rows: every filled set of a
        // build with fewer sets is a set of one with more.
        all.sort_by_key(|t| (t.hats.len(), t.body.len()));
        for pair in all.windows(2) {
            for set in pair[0].body.iter().filter(|s| s[0][0] != 0) {
                assert!(pair[1].body.contains(set), "{set:x?}");
            }
            for set in &pair[0].hats {
                assert!(pair[1].hats.contains(set), "{set:x?}");
            }
        }
    }
}
