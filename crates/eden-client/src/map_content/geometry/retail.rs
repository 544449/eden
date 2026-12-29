// Test scaffolding: fixture packing and grid arithmetic over literal
// dimensions, where an overflow or a truncating divide would be a bug in
// the TEST rather than a parse hazard. `clippy.toml` grants
// unwrap/expect/indexing inside `#[test]` functions and scopes that grant
// to the functions themselves, so the helpers they call need this. The
// same allow and the same reasoning as `eden-render`'s `mesh_picture_tests.rs`.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::type_complexity,
    clippy::single_match_else,
    clippy::manual_let_else,
    reason = "test scaffolding over literal dimensions; see the note above"
)]

//! The retail-gated half: real map containers out of a real archive.
//!
//! `#[ignore]`d, because it needs the 4.2 GB archive. **A skip is not a
//! pass**: set `EDEN_REQUIRE_GAME_DAT=1` and a missing or unreadable archive
//! is a failure instead.
//!
//! Point `EDEN_GAME_DAT` at a **copy** of the install when the game is
//! running: the client holds the archive with a share mode that excludes
//! readers (Windows error 32).

use eden_container::legacy::LegacyArchive;

mod bake;
mod basis;
mod placement;
mod terrain;

/// Set to `1` to turn a skip into a failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// The FFNA container type byte a **map** carries.
const MAP_CONTAINER_TYPE: u8 = 3;

/// An asset source over the whole retail archive.
///
/// The whole archive rather than one file, because a prop load fetches **model** files as well as the map: the map
/// container names a path table, the table names model file ids, and every
/// one of those is a separate fetch. A one-asset fixture would refuse them
/// all and the test would measure an empty load.
fn archive_source() -> Option<eden_store::LegacyArchiveSource> {
    let required = std::env::var(REQUIRE_ENV).is_ok_and(|value| value == "1");
    let path = crate::retail_dat::game_dat()?;
    match eden_store::LegacyArchiveSource::open(&path) {
        Ok(source) => Some(source),
        Err(error) => {
            assert!(
                !required,
                "{REQUIRE_ENV}=1 and the archive would not open: {error}"
            );
            println!("SKIPPED -- NOT A PASS: the retail archive would not open ({error}).");
            None
        }
    }
}

/// Opens the archive, or explains the skip and returns `None`.
///
/// Panics instead when `EDEN_REQUIRE_GAME_DAT=1`.
fn open() -> Option<LegacyArchive<std::fs::File>> {
    let required = std::env::var(REQUIRE_ENV).is_ok_and(|value| value == "1");
    let path = crate::retail_dat::game_dat()?;
    match LegacyArchive::open_path(&path) {
        Ok(archive) => Some(archive),
        Err(error) => {
            assert!(
                !required,
                "{REQUIRE_ENV}=1 and the archive would not open: {error}"
            );
            println!(
                "SKIPPED -- NOT A PASS: the retail archive would not open ({error}). \
                 Point EDEN_GAME_DAT at a copy if the game is running; set \
                 {REQUIRE_ENV}=1 to make this a failure."
            );
            None
        }
    }
}

/// One file id per **MFT slot**, in directory order.
///
/// # This is the difference between a read count and an object count
///
/// `LegacyArchive::directory_records` yields one row per **file id**, and two
/// file ids can name one slot, so a walk keyed on `file_id` reads those
/// containers **twice** and inflates every total. Every sweep in this module is
/// keyed on the slot instead.
///
/// ⚠ **This does not make the walk complete.** A directory walk reaches **one
/// stream per file id** -- the head, stream 1 -- and a map file id owns two.
/// Stream 0 carries no props and no `TerrainChunk` that parses, so anything
/// these sweeps count is about the head containers.
fn deduplicated_records(archive: &LegacyArchive<std::fs::File>) -> Vec<u32> {
    let mut seen = std::collections::BTreeSet::new();
    archive
        .directory_records()
        .filter(|record| seen.insert(record.mft_index))
        .map(|record| record.file_id)
        .collect()
}

/// The five maps the spread test walks, or the single id `EDEN_MAP` names.
fn chosen_maps() -> Vec<u32> {
    if let Some(one) = std::env::var("EDEN_MAP")
        .ok()
        .and_then(|text| text.trim().parse().ok())
    {
        return vec![one];
    }
    SPREAD.to_vec()
}

/// The survey's own extremes; the reason each is here is in the spread
/// test's own table.
///
/// **Why a non-square map is in the list at all**: many retail grids are
/// square, so a `dim_x`/`dim_y` transposition is invisible on them, and on every
/// hand-built fixture in this file, all of which are 32 x 32.
///
/// **An archive is a moving target**, so if one of these ids stops resolving,
/// re-run the survey and re-pick rather than deleting the row.
const SPREAD: [u32; 5] = [10_682, 127_718, 12_244, 292_251, 325_404];
