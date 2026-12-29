//! The FFNA model **texture-reference table** (`0x0FA5`) against **real
//! retail bytes** — and, for the pregame scene models, all the way to the
//! decoded texture on the other end of each id.
//!
//! # What this covers that a synthetic test cannot
//!
//! In a texture table, **a wrong mapping does not look broken.** Every entry is
//! six bytes, so an off-by-one in the walk, a fixed stride that mistakes the
//! NUL for a third field, or a dropped empty entry all produce a table of
//! plausible ids on the wrong geometry, which no structural assertion inside
//! the parser can see.
//!
//! So each id the table yields is resolved *in the archive* and its bytes are
//! parsed as an ATEX container.
//!
//! # No payload is committed
//!
//! Everything asserted below is a count, a file id, or a decoded dimension of
//! a fixed retail archive — never a hash of the publisher content.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! They are `[dev-dependencies]` of `eden-assets`, which
//! the crate-boundary check exempts by design. **A test may reach the
//! archive; the parser may not.** Same reasoning, and the same wording, as
//! `tests/real_model_geometry.rs`.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_model_textures:: --ignored --nocapture
//! ```
//!
//! `EDEN_MODEL_LIMIT=<n>` stops after `n` model containers, for a quick pass.
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive. **The skip path
//! is not ignored** and runs everywhere.

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::material::MaterialSection;
use eden_assets::model::TextureTable;
use eden_assets::texture::AtexImage;
use eden_container::legacy::LegacyArchive;

use crate::common::{announce_skip, ffna_type, leading_u32, skip_reason};

/// The FFNA container type bytes that mark a model.
const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];

/// Chunk id holding a model's geometry.
const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;

/// Chunk id holding the texture-reference table.
const TEXTURE_TABLE_CHUNK_ID: u32 = eden_assets::model::TEXTURE_TABLE_CHUNK_ID;

/// The two pregame Chapter 1 scene models the render path actually draws:
/// the backdrop (22 geosets) and the sky (2).
///
/// Named as **probe subjects**, not as a duplicated constant — the sweep's
/// findings do not change if this list goes stale.
const CHAPTER_1_SCENE: [u32; 2] = [386_733, 386_743];

/// A Chapter 1 texture id asserted by name: `386_733` entry 29 and `386_737`'s
/// only entry both name it. Its extent ends in an 8-byte trailer record that is
/// not compressed data; without the trailer it decodes to a 32x32 DXT1 ATEX with
/// its full mip chain.
const CHAPTER_1_REDEEMED_TEXTURE_ID: u32 = 386_729;

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    models: usize,
    /// Models carrying a `0x0FA5` chunk.
    with_table: usize,
    /// Tables that parsed.
    parsed: usize,
    /// Tables `TextureTable::parse` refused, by `Debug` discriminant.
    parse_errors: BTreeMap<String, usize>,
    /// Tables whose entries consumed the payload exactly — header plus every
    /// entry plus its terminator equals the chunk length.
    exact: usize,
    entries: usize,
    /// Code units per entry, and how many entries carried each.
    unit_counts: BTreeMap<usize, usize>,
    /// Entries yielding a `.dat` file id.
    with_id: usize,
    /// Entries yielding none — the empty entries.
    without_id: usize,
    /// Largest declared entry count seen.
    max_count: usize,
    /// Layers whose texture index is at or past its model's table length, which
    /// are drawn with a white texture.
    layers_out_of_range: usize,
    layers: usize,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script -- open, sweep,
// decompress, filter, parse, resolve, report -- and the order of the steps is
// the thing a reader wants to see. Same reasoning, and same allow, as
// tests/real_model_lights.rs.
#[allow(clippy::too_many_lines)]
fn every_real_model_texture_table_walks_and_the_scene_ids_resolve() {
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

    let limit: usize = std::env::var("EDEN_MODEL_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let mut census = Census::default();
    // Collected during the sweep so no second archive pass is needed.
    let mut scene: BTreeMap<u32, Vec<Option<u32>>> = BTreeMap::new();

    for (file_id, stream) in ids {
        if census.models >= limit {
            break;
        }
        let Ok(plain) = archive.read_plain_stream(file_id, stream) else {
            continue;
        };
        let Some(kind) = ffna_type(&plain) else {
            continue;
        };
        if !FFNA_TYPES_MODEL.contains(&kind) {
            continue;
        }
        census.models = census.models.saturating_add(1);

        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };
        let mut geometry = None;
        let mut table_bytes = None;
        for c in chunks.iter() {
            match c.id.raw() {
                GEOMETRY_CHUNK_ID => geometry = Some(c.bytes),
                TEXTURE_TABLE_CHUNK_ID => table_bytes = Some(c.bytes),
                _ => {}
            }
        }
        let Some(bytes) = table_bytes else {
            continue;
        };
        census.with_table = census.with_table.saturating_add(1);

        let table = match TextureTable::parse(bytes) {
            Ok(t) => t,
            Err(e) => {
                *census.parse_errors.entry(format!("{e:?}")).or_default() += 1;
                continue;
            }
        };
        census.parsed = census.parsed.saturating_add(1);
        census.max_count = census.max_count.max(table.len());

        // The declared count is what the material parse bounds indices against.
        // A table that walked fewer entries than it declared would silently
        // shrink that bound.
        let declared = leading_u32(bytes).unwrap_or(0);
        assert_eq!(
            table.len() as u64,
            u64::from(declared),
            "file {file_id}: declared {declared} entries, walked {}",
            table.len()
        );

        let mut consumed = 4usize;
        for entry in table.entries() {
            census.entries = census.entries.saturating_add(1);
            *census.unit_counts.entry(entry.len()).or_default() += 1;
            consumed = consumed
                .saturating_add(entry.code_units().len())
                .saturating_add(2);
            if entry.file_id().is_some() {
                census.with_id = census.with_id.saturating_add(1);
                assert_eq!(entry.len(), 2, "file {file_id}: an id is two code units");
            } else {
                census.without_id = census.without_id.saturating_add(1);
            }
        }
        assert!(
            consumed <= bytes.len(),
            "file {file_id}: walked {consumed} bytes of a {}-byte chunk",
            bytes.len()
        );
        if consumed == bytes.len() {
            census.exact = census.exact.saturating_add(1);
        }

        // The material side, where the index comes from. Every layer's texture
        // index is looked up in the table.
        if let Some(chunk) = geometry
            && let Ok(section) = MaterialSection::parse(chunk, declared)
        {
            for material in &section.layered.materials {
                for layer in section.layered.layers_of(material) {
                    census.layers = census.layers.saturating_add(1);
                    if table.get(layer.texture.index).is_none() {
                        census.layers_out_of_range = census.layers_out_of_range.saturating_add(1);
                    }
                }
            }
        }

        if CHAPTER_1_SCENE.contains(&file_id) {
            scene.insert(
                file_id,
                table
                    .entries()
                    .iter()
                    .map(|e| e.file_id().map(eden_assets::map::FileId::get))
                    .collect(),
            );
        }
    }

    print_census(&census);

    assert!(
        census.parsed > 0,
        "the sweep found no model texture table at all"
    );
    assert!(
        census.parse_errors.is_empty(),
        "retail tables must all parse: {:?}",
        census.parse_errors
    );
    // Two code-unit lengths occur in the whole archive and no others: the
    // two-unit encoded id and the empty entry. A third would mean a literal
    // path exists and the `Other` branch is live.
    assert!(
        census.unit_counts.keys().all(|&n| n == 0 || n == 2),
        "unexpected entry lengths: {:?}",
        census.unit_counts
    );
    // Every two-unit entry decodes; the ones that do not are exactly the empty
    // ones. This is what makes `file_id() == None` mean "empty slot" in
    // practice rather than "decode failed".
    assert_eq!(
        census.without_id,
        census.unit_counts.get(&0).copied().unwrap_or(0),
        "an entry failed to decode that was not empty"
    );
    // A 7-bit texture index cannot reach past 127. Recorded rather than
    // assumed: the count is a `u32` and nothing in the format caps it, so this
    // is a property of the shipped data.
    assert!(
        census.max_count <= 127,
        "a table longer than a texture path index can reach: {}",
        census.max_count
    );

    // ---- The absolute check, against an external referent -----------------
    if limit != usize::MAX {
        eprintln!("EDEN_MODEL_LIMIT set -- skipping the Chapter 1 resolution check");
        return;
    }
    for id in CHAPTER_1_SCENE {
        let entries = scene
            .get(&id)
            .unwrap_or_else(|| panic!("Chapter 1 model {id} carries no texture table"));
        assert!(
            !entries.is_empty(),
            "Chapter 1 model {id} has an empty texture table"
        );
        let mut resolved = 0usize;
        for (index, file_id) in entries.iter().enumerate() {
            let file_id =
                file_id.unwrap_or_else(|| panic!("model {id} entry {index} yields no file id"));
            let bytes = read_file(&mut archive, file_id)
                .unwrap_or_else(|| panic!("model {id} entry {index} -> id {file_id}: unreadable"));
            if file_id == CHAPTER_1_REDEEMED_TEXTURE_ID {
                assert!(
                    bytes.starts_with(b"ATEX"),
                    "id {CHAPTER_1_REDEEMED_TEXTURE_ID} must decode to an ATEX (the trailer fix): \
                     {} B, head {:02x?}",
                    bytes.len(),
                    bytes.get(..4)
                );
            }
            let image = AtexImage::parse(&bytes, u16::MAX).unwrap_or_else(|e| {
                panic!("model {id} entry {index} -> id {file_id} is not an ATEX: {e}")
            });
            let desc = image.desc();
            // Power of two in each axis. The game accepts nothing else.
            assert!(
                desc.width.is_power_of_two() && desc.height.is_power_of_two(),
                "model {id} entry {index} -> id {file_id}: {}x{} is not a power of two",
                desc.width,
                desc.height
            );
            assert!(desc.levels >= 1);
            eprintln!(
                "  {id}[{index}] -> {file_id}: {}x{} {:?} {} levels",
                desc.width, desc.height, desc.format, desc.levels
            );
            resolved = resolved.saturating_add(1);
        }
        assert!(
            resolved > 0,
            "Chapter 1 model {id}: no entry resolved to a texture"
        );
    }
}

/// The head stream's plaintext, through the reader's own decode.
fn read_file(archive: &mut LegacyArchive<File>, file_id: u32) -> Option<Vec<u8>> {
    archive.read_plain(file_id).ok()
}

fn print_census(c: &Census) {
    eprintln!("--- model texture table census -----------------------------");
    eprintln!("model containers          {}", c.models);
    eprintln!("with a 0x0FA5 table       {}", c.with_table);
    eprintln!("  parsed                  {}", c.parsed);
    eprintln!("  parse errors            {:?}", c.parse_errors);
    eprintln!("  payload consumed exactly{}", c.exact);
    eprintln!("  largest entry count     {}", c.max_count);
    eprintln!("entries                   {}", c.entries);
    eprintln!("  code units per entry    {:?}", c.unit_counts);
    eprintln!("  yielding a file id      {}", c.with_id);
    eprintln!("  yielding none (empty)   {}", c.without_id);
    eprintln!("material layers           {}", c.layers);
    eprintln!("  texture path index past count {}", c.layers_out_of_range);
    eprintln!("------------------------------------------------------------");
}
