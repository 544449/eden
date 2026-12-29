//! `.amat` files against **real retail bytes**: every one parses, and every
//! binary model material reaches one through its `0x0FAD` table.
//!
//! Counts only, never content.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> cargo test -p eden-assets --test all -- real_amat_files:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d for the 4.2 GB archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip
//! into a failure. The retail client locks the archive while it runs, so point
//! `EDEN_GAME_DAT` at a copy.

#![allow(clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::material::{AmatFile, MaterialSection};
use eden_assets::model::TextureTable;
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, ffna_type, leading_u32, plaintext, skip_reason};

const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];
const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;
const TEXTURE_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;
/// The `.amat` name table: `0x0FA5`'s format.
const AMAT_TABLE_CHUNK_ID: u32 = 0x0000_0FAD;

#[derive(Default)]
struct Census {
    amat_files: BTreeSet<u32>,
    amat_refused: Vec<(u32, String)>,
    amat_with_grsn: usize,
    /// `texOps[0]` per `.amat` file with a `GRSN` chunk.
    op0_per_file: BTreeMap<u32, usize>,
    /// `(model id, amat index)` per binary material, resolved after the sweep.
    binary_refs: Vec<(u32, u8, Option<u32>)>,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn every_amat_parses_and_every_binary_material_reaches_one() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");
    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    let mut census = Census::default();
    for (file_id, stream) in ids {
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            continue;
        };
        let Some(plain) = plaintext(raw) else {
            continue;
        };
        if plain.starts_with(b"AMAT") {
            if !census.amat_files.insert(file_id) {
                continue;
            }
            match AmatFile::parse(&plain) {
                Ok(amat) => {
                    if let Some(op0) = amat.tex_ops().and_then(|ops| ops.first().copied()) {
                        census.amat_with_grsn = census.amat_with_grsn.saturating_add(1);
                        *census.op0_per_file.entry(op0).or_default() += 1;
                    }
                }
                Err(e) => census.amat_refused.push((file_id, e.to_string())),
            }
        } else if ffna_type(&plain).is_some_and(|t| FFNA_TYPES_MODEL.contains(&t)) {
            record_binary_refs(&mut census, file_id, &plain);
        }
    }

    let unresolved: Vec<_> = census
        .binary_refs
        .iter()
        .filter(|(_, _, id)| !id.is_some_and(|id| census.amat_files.contains(&id)))
        .collect();
    println!(
        ".amat files: {} ({} refused, {} with GRSN); texOps[0] per file: {:?}",
        census.amat_files.len(),
        census.amat_refused.len(),
        census.amat_with_grsn,
        census.op0_per_file
    );
    println!(
        "binary materials: {}, not reaching an .amat file: {}",
        census.binary_refs.len(),
        unresolved.len()
    );

    // Non-vacuous: both populations were reached.
    assert!(
        census.amat_with_grsn > 0,
        "no .amat file with a GRSN chunk was found"
    );
    assert!(
        !census.binary_refs.is_empty(),
        "no binary model material was swept"
    );
    // The two claims `AmatFile::parse` and `amat_index` rest on.
    assert!(
        census.amat_refused.is_empty(),
        "{} .amat files refused, first: {:?}",
        census.amat_refused.len(),
        census.amat_refused.first()
    );
    assert!(
        unresolved.is_empty(),
        "{} binary materials do not reach an .amat file through 0x0FAD, first: {:?}",
        unresolved.len(),
        unresolved.first()
    );
}

/// Every binary material of one model, with the `.amat` id its `amat_index`
/// resolves to through the model's `0x0FAD` table (`None` if it does not).
fn record_binary_refs(census: &mut Census, model: u32, plain: &[u8]) {
    let Ok(chunks) = MapChunks::parse(plain) else {
        return;
    };
    let (mut geometry, mut names, mut amat_table) = (None, 0u32, None);
    for c in chunks.iter() {
        match c.id.raw() {
            GEOMETRY_CHUNK_ID => geometry = Some(c.bytes),
            TEXTURE_TABLE_CHUNK_ID => names = leading_u32(c.bytes).unwrap_or(0),
            AMAT_TABLE_CHUNK_ID => amat_table = Some(c.bytes),
            _ => {}
        }
    }
    let Some(section) = geometry.and_then(|g| MaterialSection::parse(g, names).ok()) else {
        return;
    };
    let table = amat_table.and_then(|t| TextureTable::parse(t).ok());
    for material in &section.binary.materials {
        let id = table
            .as_ref()
            .and_then(|t| t.file_id(material.amat_index))
            .map(eden_assets::map::FileId::get);
        census.binary_refs.push((model, material.amat_index, id));
    }
}
