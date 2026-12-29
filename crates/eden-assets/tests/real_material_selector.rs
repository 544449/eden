//! Geometry-chunk header `+0x20` — the material **op-byte selector** — against
//! **real retail bytes**.
//!
//! The field is at most 7 and read as `!= 0` and nothing else. This sweep shows
//! what the retail archive actually authors, and checks that reading `2..=7` as
//! "the op byte array is present" gives a **self-consistent walk** on every
//! file that carries one.
//!
//! # Why the geoset walk is the reference and the material parse is not
//!
//! The selector decides one thing: whether a one-byte-per-layer array follows
//! the per-layer data, in **both** dialects. Get it wrong and the material
//! area ends `layered_layer_count + binary_layer_count` bytes early or late.
//! Nothing in the material area notices — but the geoset array's offset is the
//! sum of every length before it (`model::chunk`), so a wrong material end
//! silently relocates every geoset record.
//!
//! So the test does not stop at "the material section parsed". It walks on to
//! the geoset array and parses every geoset in it, checking the same
//! per-record invariants as `tests/real_model_geometry.rs` — including
//! `check_group_indices`, the check that catches a wrong stride. A chunk whose
//! selector was misread cannot survive that.
//!
//! # No payload is committed
//!
//! Everything asserted below is a count or a structural property of a fixed
//! retail archive, never a hash of the publisher content.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_material_selector:: --ignored --nocapture
//! ```
//!
//! `EDEN_MODEL_LIMIT=<n>` stops after `n` model containers, for a quick pass.
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive. **The skip path is
//! not ignored** and runs everywhere, for the same reason as
//! `tests/real_model_geometry.rs`: the branch that executes on every machine
//! without the archive is the one most likely to rot unnoticed.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! They are `[dev-dependencies]` of `eden-assets`, which
//! the crate-boundary check exempts from the edge table by design. A test
//! may reach the archive; the parser may not.

// Census counters over a bounded set of files.
#![allow(clippy::arithmetic_side_effects)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::material::{MIN_CHUNK_LEN, MaterialSection, TexFlags};
use eden_assets::model::locate_geoset_array;
use eden_assets::pregame::Chapter;
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, ffna_type, leading_u32, plaintext, skip_reason};

/// The FFNA container type bytes that mark a model.
const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];

/// Chunk id holding a model's geometry.
const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;

/// Chunk id holding the string table the layered dialect's texture indices are
/// bounded against.
const STRING_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;

/// Byte offset of the op-byte selector within the geometry-chunk header.
const OP_SELECTOR_OFFSET: usize = 0x20;

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    records: usize,
    models: usize,
    /// Geometry chunks reached, i.e. a `0x0FA0` chunk of at least
    /// [`MIN_CHUNK_LEN`] bytes so its `+0x20` can be read at all.
    geometry: usize,
    /// Raw header `+0x20`, read straight out of the bytes without the parser,
    /// and how many chunks carried each value.
    selectors: BTreeMap<u32, usize>,
    /// Per selector value: how many chunks the material parse accepted.
    parsed: BTreeMap<u32, usize>,
    /// Per selector value: every distinct material-parse error, by
    /// discriminant.
    parse_errors: BTreeMap<u32, BTreeMap<String, usize>>,
    /// Per selector value: how many chunks walked all the way to their geoset
    /// array **and** parsed every geoset in it with the per-record invariants
    /// intact.
    walked: BTreeMap<u32, usize>,
    /// Per selector value: every distinct locate-or-walk failure.
    walk_errors: BTreeMap<u32, BTreeMap<String, usize>>,
    /// Per selector value: which dialects the chunk actually declares, as
    /// `(layered_material_count > 0, binary_material_count > 0)`.
    ///
    /// This shows whether the field is a **per-dialect bitfield** (bit 0 the
    /// layered dialect, bit 1 the binary one). Reported rather than asserted: the
    /// field is read as `!= 0` for both dialects.
    dialects: BTreeMap<u32, BTreeMap<(bool, bool), usize>>,
    /// Per selector value: chunks where the selector's reading actually moves
    /// the material end, i.e. where `layered_layer_count + binary_layer_count`
    /// is non-zero.
    ///
    /// A chunk with no layers has no op-byte array to be present or absent, so
    /// only the chunks counted here tell the two readings apart.
    load_bearing: BTreeMap<u32, usize>,
    /// Geosets parsed, and vertices in them, so the sweep is visibly not
    /// trivially empty.
    geosets: u64,
    vertices: u64,
    held: Materials,
}

/// What the parsed material sections hold, over both dialects.
#[derive(Default, Debug)]
struct Materials {
    swept: usize,
    layered_layers: usize,
    binary_layers: usize,
    /// Layers with [`TexFlags::TRANSFORM`]: none would mean the flag decode
    /// reached nothing.
    transform_layers: usize,
    /// Layered materials with op `0` at a layer index >= 1: the client drops
    /// the layers before it.
    truncating: usize,
    /// Binary sections whose materials' layer and UV-animation counts do not
    /// sum to the section's arrays, which `layers_of` slices by them.
    binary_untiled: usize,
    /// The pregame chapters' models that were reached as parsed models.
    pregame_found: BTreeSet<u32>,
}

impl Materials {
    fn absorb(&mut self, section: &MaterialSection) {
        for material in &section.layered.materials {
            let run = section.layered.layers_of(material);
            if run.iter().skip(1).any(|l| l.raw_op.get() == 0) {
                self.truncating += 1;
            }
            self.layered_layers += run.len();
            self.transform_layers += run
                .iter()
                .filter(|l| l.tex_flags.contains(TexFlags::TRANSFORM))
                .count();
        }
        let binary = &section.binary;
        self.binary_layers += binary.layers.len();
        self.transform_layers += binary
            .layers
            .iter()
            .filter(|l| l.tex_flags.contains(TexFlags::TRANSFORM))
            .count();
        let layers: usize = binary
            .materials
            .iter()
            .map(|m| usize::from(m.layer_count))
            .sum();
        let uv_anims: usize = binary
            .materials
            .iter()
            .map(|m| usize::from(m.uv_anim_count))
            .sum();
        if !binary.materials.is_empty()
            && (layers != binary.layers.len() || uv_anims != binary.uv_anims.len())
        {
            self.binary_untiled += 1;
        }
        self.swept += section.layered.materials.len() + binary.materials.len();
    }
}

/// The file ids the four pregame chapters create, from `eden_assets::pregame`.
fn pregame_model_ids() -> BTreeSet<u32> {
    let mut ids = BTreeSet::new();
    for chapter in Chapter::ALL {
        let scene = chapter.scene();
        ids.extend(scene.models.iter().map(|m| m.file_id));
        ids.extend(scene.draw.steps().iter().map(|s| s.file_id));
    }
    ids
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script -- open, sweep,
// decompress, filter, parse, walk, report -- and the order of the steps is the
// thing a reader wants to see. Same reasoning, and same allow, as
// tests/real_model_geometry.rs.
#[allow(clippy::too_many_lines)]
fn every_real_op_selector_parses_and_walks() {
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

    let wanted = pregame_model_ids();
    let mut census = Census {
        records: ids.len(),
        ..Census::default()
    };

    for (file_id, stream) in ids {
        if census.models >= limit {
            break;
        }
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            continue;
        };
        let Some(plain) = plaintext(raw) else {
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
        let mut strings = None;
        for c in chunks.iter() {
            match c.id.raw() {
                GEOMETRY_CHUNK_ID => geometry = Some(c),
                STRING_TABLE_CHUNK_ID => strings = Some(c),
                _ => {}
            }
        }
        let Some(chunk) = geometry else {
            continue;
        };
        // A chunk too short to hold the header has no `+0x20` to attribute an
        // outcome to; the parser refuses it as `ShortChunk` and it would
        // otherwise pollute every histogram with a bucket it does not belong
        // in.
        let Some(selector) = raw_selector(chunk.bytes) else {
            continue;
        };
        census.geometry = census.geometry.saturating_add(1);
        bump(&mut census.selectors, selector);

        let texture_names = strings.map_or(0, |c| leading_u32(c.bytes).unwrap_or(0));

        match MaterialSection::parse(chunk.bytes, texture_names) {
            Ok(section) => {
                census.held.absorb(&section);
                if wanted.contains(&file_id) {
                    census.held.pregame_found.insert(file_id);
                }
                bump(&mut census.parsed, selector);
                // The field is read as `!= 0` and nothing else, so the presence of the
                // op-byte array is the whole of its effect.
                assert_eq!(
                    section.header.op_selector.has_op_bytes(),
                    selector != 0,
                    "selector {selector} decoded to the wrong op-byte presence"
                );
                assert_eq!(section.header.op_selector.get(), selector);
                bump(
                    census.dialects.entry(selector).or_default(),
                    (
                        section.header.layered_material_count > 0,
                        section.header.binary_material_count > 0,
                    ),
                );
                let layers = u32::from(section.header.layered_layer_count)
                    + u32::from(section.header.binary_layer_count);
                if layers > 0 {
                    bump(&mut census.load_bearing, selector);
                }
            }
            Err(e) => {
                bump(
                    census.parse_errors.entry(selector).or_default(),
                    discriminant(&e),
                );
                continue;
            }
        }

        // The material parse alone cannot catch a misread selector: walk on to
        // the geoset array, whose offset depends on where the material area
        // ended, and parse every record in it.
        match walk_geosets(chunk.bytes, texture_names) {
            Ok((geosets, vertices)) => {
                bump(&mut census.walked, selector);
                census.geosets = census.geosets.saturating_add(geosets);
                census.vertices = census.vertices.saturating_add(vertices);
            }
            Err(reason) => {
                bump(census.walk_errors.entry(selector).or_default(), reason);
            }
        }
    }

    print_census(&census);

    // ---- the assertions, all counts and structure, no content -------------

    assert!(
        census.geometry > 0,
        "no model container carried a {GEOMETRY_CHUNK_ID:#x} chunk long enough to hold a header; \
         the sweep is in the wrong place, not the format"
    );

    // `+0x20` is at most 7; a retail file outside that range is unexpected.
    let out_of_range: Vec<u32> = census
        .selectors
        .keys()
        .copied()
        .filter(|&s| s > 7)
        .collect();
    assert!(
        out_of_range.is_empty(),
        "retail authored selector values the client itself rejects: {out_of_range:?}"
    );

    // The sweep must have EXERCISED what it claims to validate.
    assert!(
        census.selectors.contains_key(&0),
        "no chunk carried selector 0, so the absent-op-byte-array branch was never taken"
    );
    assert!(
        census.selectors.keys().any(|&s| s > 1),
        "no chunk has a selector above 1, so 2..=7 was not checked"
    );

    // The finding this test exists for: every selector the archive authors
    // must parse, and must then walk. A residue here is the honest number.
    assert!(
        census.parse_errors.is_empty(),
        "a real geometry chunk failed the material parse: {:?}",
        census.parse_errors
    );
    assert!(
        census.walk_errors.is_empty(),
        "a chunk whose materials parsed failed to reach or walk its geoset array; \
         that is what a misread op-byte selector looks like: {:?}",
        census.walk_errors
    );
    assert_eq!(
        census.parsed.values().sum::<usize>(),
        census.geometry,
        "every geometry chunk with a readable header must parse its materials"
    );
    assert_eq!(
        census.walked.values().sum::<usize>(),
        census.geometry,
        "every geometry chunk whose materials parsed must walk its geoset array"
    );

    // The walk says nothing about the selector unless the selector moves the
    // material end, so every value above 0 must have such chunks.
    for (&selector, &count) in &census.selectors {
        if selector == 0 {
            continue;
        }
        assert!(
            census.load_bearing.get(&selector).copied().unwrap_or(0) > 0,
            "all {count} chunks with selector {selector} have zero layers, so their walk \
                checks nothing"
        );
    }

    let held = &census.held;
    assert!(
        held.layered_layers > 0 && held.binary_layers > 0,
        "both dialects must be exercised: layered {} / binary {}",
        held.layered_layers,
        held.binary_layers
    );
    assert!(held.swept > 10_000, "only {} materials swept", held.swept);
    assert!(
        held.transform_layers > 0,
        "no layer has TexFlags::TRANSFORM: the flag decode reached nothing"
    );
    assert_eq!(
        held.truncating, 0,
        "a material carries op 0 at a layer index >= 1, so the client would \
         discard the layers before it"
    );
    assert_eq!(
        held.binary_untiled, 0,
        "binary sections not tiled by their materials' layer and UV-animation counts"
    );
    if limit == usize::MAX {
        assert_eq!(
            held.pregame_found, wanted,
            "a chapter model was never reached as a parsed model"
        );
    }

    // Lower bounds, not equalities: the archive is patched periodically.
    // Refusing `2..=7` would give 65,090.
    assert!(
        census.geosets > 70_000,
        "only {} geosets (full archive: 80,191; 65,090 is what refusing selectors 2..=7 gives)",
        census.geosets
    );
}

/// Walks a geometry chunk to its geoset array and parses every record, with the
/// same per-record invariants `tests/real_model_geometry.rs` asserts.
///
/// Returns the geoset and vertex counts, or a short reason string.
fn walk_geosets(chunk: &[u8], texture_names: u32) -> Result<(u64, u64), String> {
    let found = locate_geoset_array(chunk, texture_names).map_err(|e| discriminant(&e))?;
    let mut walker = found.geosets().map_err(|e| discriminant(&e))?;
    let mut geosets = 0u64;
    let mut vertices = 0u64;
    for next in walker.by_ref() {
        let g = next.map_err(|e| discriminant(&e))?;
        if g.check_group_indices().is_err() {
            return Err("GroupIndices".to_owned());
        }
        geosets = geosets.saturating_add(1);
        vertices = vertices.saturating_add(u64::from(g.vertex_count()));
    }
    if walker.consumed_bytes() > found.bytes().len() {
        return Err("OverranChunk".to_owned());
    }
    Ok((geosets, vertices))
}

/// Header `+0x20`, read out of the raw bytes without the parser, so the
/// histogram is independent of what the parser accepts.
fn raw_selector(chunk: &[u8]) -> Option<u32> {
    if chunk.len() < MIN_CHUNK_LEN {
        return None;
    }
    let mut buf = [0u8; 4];
    buf.copy_from_slice(chunk.get(OP_SELECTOR_OFFSET..OP_SELECTOR_OFFSET + 4)?);
    Some(u32::from_le_bytes(buf))
}

/// The `Debug` discriminant only: the numbers would make every distinct
/// truncation its own bucket and hide the shape.
fn discriminant<E: std::fmt::Debug>(e: &E) -> String {
    format!("{e:?}")
        .split_once(' ')
        .map_or_else(|| format!("{e:?}"), |(head, _)| head.to_owned())
}

fn bump<K: Ord>(map: &mut BTreeMap<K, usize>, key: K) {
    *map.entry(key).or_insert(0) = map.get(&key).copied().unwrap_or(0).saturating_add(1);
}

fn print_census(c: &Census) {
    println!("--- retail Gw.dat -> geometry header +0x20 (op-byte selector) ---");
    println!("directory records swept:   {}", c.records);
    println!("model containers:          {}", c.models);
    println!("geometry chunks counted:   {}", c.geometry);
    println!("selector histogram:        {:?}", c.selectors);
    println!("materials parsed:          {:?}", c.parsed);
    println!("dialects (layered,binary): {:?}", c.dialects);
    println!("material parse errors:     {:?}", c.parse_errors);
    println!("selector moves the end in: {:?}", c.load_bearing);
    println!("geoset arrays walked:      {:?}", c.walked);
    println!("locate/walk errors:        {:?}", c.walk_errors);
    println!("geosets parsed:            {}", c.geosets);
    println!("vertices decoded:          {}", c.vertices);
}
