//! The FFNA **model geometry** path against **real retail bytes**.
//!
//! `eden_assets::model` is otherwise validated on synthetic buffers only. This
//! test closes that loop: it sweeps the retail archive, decompresses every live
//! stream, keeps the FFNA **model** containers, walks each one to its geoset
//! array, and parses every geoset in it.
//!
//! # What this covers that a synthetic test cannot
//!
//! The geoset array has **no offset table**: every position is the sum of the
//! lengths before it. So a wrong size term anywhere — the array's start offset,
//! the two optional sections that precede it, the LOD dedup rule, a stride
//! table, the `× 12` seam records — silently relocates every later record. The
//! test walks `hdr[0x44]` records and checks every per-record invariant
//! (`Σ group_transform_count == transform_id_count`, every count in `1..=4`,
//! every vertex's group index in range and non-decreasing); the group-order
//! check is what catches a wrong **stride**.
//!
//! It is **not** the whole-chunk walk. That test walks the *whole chunk* to
//! its end and checks it lands exactly on the boundary, and it needs the four
//! sections that follow the geoset array, which Eden does not parse. See
//! `model::chunk`'s "What still is not walked".
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! It may not, at runtime. They are **`[dev-dependencies]`** of `eden-assets`,
//! which the crate-boundary check exempts from the edge table by design.
//! **A test may reach the archive; the parser may not.** Same reasoning, and
//! the same wording, as `tests/real_environment_chunk.rs`.
//!
//! # No payload is committed
//!
//! Everything asserted below is a **count or a structural property** of a
//! fixed retail archive, never a hash of the publisher content.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_model_geometry:: --ignored --nocapture
//! ```
//!
//! `EDEN_MODEL_LIMIT=<n>` stops after `n` model containers, for a quick pass.
//!
//! `#[ignore]`d because it needs the 4.2 GB retail archive. **The skip path
//! is not ignored** and runs everywhere — the branch that executes on every
//! machine without the archive is the one most likely to rot unnoticed.

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::model::{GroupIndex, Lod, VertexSemantic, locate_geoset_array};
use eden_container::legacy::{Compression, LegacyArchive, RawStream};
use eden_core::SourceKey;

use crate::common::{MAX_PLAIN, announce_skip, ffna_type, leading_u32, skip_reason};

/// The FFNA container type bytes that mark a **model**.
///
/// Maps are `0x03`; models are `0x02` and `0x08`. Both are swept, and the
/// census below reports them separately.
const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];

/// Chunk id holding a model's geometry.
const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;

/// Chunk id holding the string table whose entry count the material parse
/// bounds texture indices against.
const STRING_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;

/// What the sweep found. Every field is a count; none is content.
#[derive(Default, Debug)]
struct Census {
    records: usize,
    read_failed: usize,
    decompress_failed: usize,
    too_large: usize,
    ffna: usize,
    /// Every FFNA container type byte seen, and how many carried it.
    ffna_types: BTreeMap<u8, usize>,
    models: usize,
    model_walk_failed: usize,
    /// Model containers carrying no `0x0FA0` chunk at all.
    no_geometry: usize,
    geometry: usize,
    /// Models carrying a `0x0FA5` string table, and the counts seen.
    with_string_table: usize,
    /// `section_flags & (0x20 | 0x80)`, and how many models carried each —
    /// this is the histogram that says whether the two new sections are
    /// exercised at all.
    section_flags: BTreeMap<u8, usize>,
    /// Geometry chunks `locate_geoset_array` accepted.
    located: usize,
    /// Every distinct locate error, by its `Debug` discriminant.
    locate_errors: BTreeMap<String, usize>,
    /// Located chunks whose geoset walk completed every declared record.
    walked: usize,
    /// Every distinct geoset-walk error, by discriminant. A
    /// `Diffuse`-beside-a-tangent format is refused as `Fvf`, so an empty map
    /// means no such vertex.
    walk_errors: BTreeMap<String, usize>,
    geosets: usize,
    /// Declared geoset counts, and how many chunks carried each.
    geoset_counts: BTreeMap<u32, usize>,
    /// `group_count` per geoset. If props are
    /// single-group this is dominated by 1.
    group_counts: BTreeMap<u32, usize>,
    /// Per-group transform counts, `1..=4`.
    transform_counts: BTreeMap<u8, usize>,
    /// Distinct `gr_fvf` values, and how many geosets carried each.
    gr_fvfs: BTreeMap<u32, usize>,
    /// Geosets whose `gr_fvf` sets bit 7.
    fvf_bit7: usize,
    /// Geosets with a non-zero seam count, and the counts seen.
    with_seams: usize,
    /// Geosets whose LOD1 or LOD2 index list was deduplicated away.
    lod1_shared: usize,
    lod2_shared: usize,
    /// Geosets whose per-vertex group indices passed the range and
    /// contiguity check.
    group_check_ok: usize,
    group_check_failed: usize,
    /// Geosets carrying a `Normal` attribute.
    with_normals: usize,
    with_texcoords: usize,
    /// Total vertices and indices decoded, so the sweep is visibly not
    /// trivially empty.
    vertices: u64,
    indices: u64,
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script -- open, sweep,
// decompress, filter, locate, walk, report -- and the order of the steps is
// the thing a reader wants to see. The same reasoning, and the same allow, as
// tests/real_environment_chunk.rs.
#[allow(clippy::too_many_lines)]
fn every_real_model_geoset_array_walks() {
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

    // **not** `SourceKey::archive_stream1`.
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

    let mut census = Census {
        records: ids.len(),
        ..Census::default()
    };

    for (file_id, stream) in ids {
        if census.models >= limit {
            break;
        }
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            census.read_failed = census.read_failed.saturating_add(1);
            continue;
        };
        let Some(plain) = plaintext(raw, &mut census) else {
            continue;
        };
        let Some(kind) = ffna_type(&plain) else {
            continue;
        };
        census.ffna = census.ffna.saturating_add(1);
        bump(&mut census.ffna_types, kind);
        if !FFNA_TYPES_MODEL.contains(&kind) {
            continue;
        }
        census.models = census.models.saturating_add(1);

        let Ok(chunks) = MapChunks::parse(&plain) else {
            census.model_walk_failed = census.model_walk_failed.saturating_add(1);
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
            census.no_geometry = census.no_geometry.saturating_add(1);
            continue;
        };
        census.geometry = census.geometry.saturating_add(1);

        // The `0x0FA5` chunk's leading `u32` is the table's entry count.
        let texture_names = strings.map_or(0, |c| {
            census.with_string_table = census.with_string_table.saturating_add(1);
            leading_u32(c.bytes).unwrap_or(0)
        });

        if let Some(flags) = chunk.bytes.get(0x08) {
            bump(&mut census.section_flags, flags & 0xA0);
        }

        let found = match locate_geoset_array(chunk.bytes, texture_names) {
            Ok(f) => {
                census.located = census.located.saturating_add(1);
                f
            }
            Err(e) => {
                bump(&mut census.locate_errors, discriminant(&e));
                continue;
            }
        };
        assert!(
            found.offset() >= found.material_end(),
            "the sections cannot move the array backwards"
        );
        assert!(found.offset() <= chunk.bytes.len());
        bump(&mut census.geoset_counts, found.count());

        let mut walker = found.geosets().expect("count already checked by locate");
        let mut walked_all = true;
        for next in walker.by_ref() {
            match next {
                Ok(g) => {
                    census.geosets = census.geosets.saturating_add(1);
                    record_geoset(&mut census, &g);
                }
                Err(e) => {
                    bump(&mut census.walk_errors, discriminant(&e));
                    walked_all = false;
                    break;
                }
            }
        }
        if walked_all {
            census.walked = census.walked.saturating_add(1);
            assert!(
                walker.consumed_bytes() <= found.bytes().len(),
                "the walk cannot consume more than the chunk holds"
            );
        }
    }

    print_census(&census);

    // ---- the assertions, all counts and structure, no content -------------

    assert!(
        census.models > 0,
        "no FFNA model container (types {FFNA_TYPES_MODEL:?}) in {} records; \
         the sweep is in the wrong place, not the format",
        census.records
    );
    assert!(
        census.geometry > 0,
        "no model carried a {GEOMETRY_CHUNK_ID:#x} chunk; every model is expected to"
    );
    assert!(
        census.located > 0,
        "not one geometry chunk could be walked to its geoset array; \
         the two optional sections or the material area are wrong"
    );
    assert!(
        census.geosets > 0,
        "the arrays were located but every one was empty"
    );
    assert!(
        census.vertices > 0 && census.indices > 0,
        "no vertices or indices were decoded"
    );
    assert_eq!(
        census.group_check_failed, 0,
        "a geoset's per-vertex group indices were out of range or out of order; \
         that is the check that catches a wrong vertex stride"
    );
    assert_eq!(
        census.walk_errors.len(),
        0,
        "a located geoset array failed to walk: {:?}",
        census.walk_errors
    );
    assert_eq!(
        census.walked, census.located,
        "every located array must walk to its declared record count"
    );

    // ---- the sweep must have EXERCISED what it claims to validate --------
    //
    // Each assertion below names a branch and the figure from the retail
    // archive, so a run that stops exercising it fails here.

    assert!(
        census.section_flags.keys().any(|&f| f & 0x20 != 0),
        "no model carried the 0x2e-stride section, so walking it was never tested          (full archive: 3,651 models with 0x20 and 21 with both gates)"
    );
    assert!(
        census.section_flags.keys().any(|&f| f & 0x80 != 0),
        "no model carried the 0x30-stride section, so walking it was never tested          (full archive: 1,087 models with 0x80 and 21 with both gates)"
    );
    assert!(
        census.lod1_shared > 0 && census.lod2_shared > 0,
        "the LOD dedup rule was never exercised (full archive: 50,118 and 46,024 of 65,090)"
    );
    assert!(
        census.with_seams > 0,
        "no geoset carried a seam record, so the x12 term was never exercised          (full archive: 2,652 of 65,090)"
    );
    assert!(
        census.transform_counts.contains_key(&4),
        "no group named the maximum of 4 transforms (full archive: 4,830 groups)"
    );
    assert!(
        census.group_counts.keys().any(|&g| g > 1),
        "no multi-group geoset, so the group tables were never exercised"
    );
    assert!(
        census.geoset_counts.contains_key(&0),
        "no chunk declared a zero geoset count, so that branch was never taken          (full archive: 503 chunks)"
    );

    // Bit 7 cannot be produced by any `dat_fvf` (see the unit test).
    assert_eq!(
        census.fvf_bit7, 0,
        "a retail geoset set gr_fvf bit 7, which dat_fvf_to_gr_fvf says is unreachable"
    );

    // Lower bounds, not equalities: the archive is patched periodically and an
    // exact count would fail for the wrong reason. The full figures are
    // named so a large drop is still visible.
    assert!(
        census.geosets > 50_000,
        "only {} geosets (full archive: 65,090); the sweep shrank",
        census.geosets
    );
    assert!(
        census.vertices > 15_000_000,
        "only {} vertices (full archive: 18,692,448)",
        census.vertices
    );
}

/// Records one geoset's structure, and re-checks every invariant the parser
/// documents as holding.
fn record_geoset(census: &mut Census, g: &eden_assets::model::Geoset<'_>) {
    let layout = g.layout();
    bump(&mut census.gr_fvfs, layout.raw_gr_fvf());
    if layout.raw_gr_fvf() & 0x0080 != 0 {
        census.fvf_bit7 = census.fvf_bit7.saturating_add(1);
    }
    if layout.has(VertexSemantic::Normal) {
        census.with_normals = census.with_normals.saturating_add(1);
    }
    if layout.has(VertexSemantic::TexCoord(0)) {
        census.with_texcoords = census.with_texcoords.saturating_add(1);
    }

    let groups = g.groups();
    bump(&mut census.group_counts, groups.group_count());
    for &c in groups.transform_counts() {
        bump(&mut census.transform_counts, c);
        assert!((1..=4).contains(&c), "the client allows 1..=4");
    }
    assert_eq!(
        u32::try_from(groups.transform_ids().len()).unwrap_or(u32::MAX),
        groups
            .transform_counts()
            .iter()
            .map(|&c| u32::from(c))
            .sum(),
        "the flattened id table must match the per-group counts"
    );

    // Every borrowed view is exactly the size its header declares.
    let stride = usize::from(layout.stride().get());
    assert_eq!(
        g.vertex_bytes().len(),
        usize::try_from(g.vertex_count())
            .unwrap_or(usize::MAX)
            .saturating_mul(stride)
    );
    assert_eq!(g.seam_bytes().len() % 12, 0);
    if !g.seam_bytes().is_empty() {
        census.with_seams = census.with_seams.saturating_add(1);
    }

    let [n0, n1, n2] = g.lod_index_counts();
    if n1 == n0 {
        census.lod1_shared = census.lod1_shared.saturating_add(1);
    }
    if n2 == n1 {
        census.lod2_shared = census.lod2_shared.saturating_add(1);
    }
    let total = u64::try_from(g.indices().count()).unwrap_or(u64::MAX);
    for lod in [Lod::L0, Lod::L1, Lod::L2] {
        let r = g.lod_range(lod);
        assert!(r.start <= r.end, "an inverted LOD range");
        assert!(
            u64::from(r.end) <= total,
            "LOD range {r:?} runs past {total} indices"
        );
    }

    // The check that catches a wrong stride.
    if g.check_group_indices().is_ok() {
        census.group_check_ok = census.group_check_ok.saturating_add(1);
    } else {
        census.group_check_failed = census.group_check_failed.saturating_add(1);
    }
    // And the values themselves must resolve against the group table.
    if layout.has(VertexSemantic::Group) {
        for v in [0, g.vertex_count().saturating_sub(1)] {
            if let Some(GroupIndex(idx)) = g.group_of_vertex(v) {
                assert!(idx < groups.group_count(), "group index out of range");
                assert!(
                    groups.transforms_of(GroupIndex(idx)).is_some(),
                    "a vertex names a group the table cannot resolve"
                );
            }
        }
    }

    census.vertices = census.vertices.saturating_add(u64::from(g.vertex_count()));
    census.indices = census.indices.saturating_add(total);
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

fn plaintext(raw: RawStream, census: &mut Census) -> Option<Vec<u8>> {
    match raw.compression {
        Compression::Stored => Some(raw.bytes),
        Compression::Compressed => {
            // The trailer record is not compressed data.
            let (body, len) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)?;
            if u64::from(len) >= MAX_PLAIN {
                census.too_large = census.too_large.saturating_add(1);
                return None;
            }
            let Ok(len) = usize::try_from(len) else {
                census.too_large = census.too_large.saturating_add(1);
                return None;
            };
            let mut out = vec![0u8; len];
            if eden_compress::decompress_into(body, &mut out, None).is_err() {
                census.decompress_failed = census.decompress_failed.saturating_add(1);
                return None;
            }
            Some(out)
        }
    }
}

#[allow(clippy::too_many_lines)]
fn print_census(c: &Census) {
    println!("--- retail Gw.dat -> model geoset arrays ---");
    println!("directory records swept:   {}", c.records);
    println!("read failed:               {}", c.read_failed);
    println!("decompress failed:         {}", c.decompress_failed);
    println!("over the size ceiling:     {}", c.too_large);
    println!("FFNA containers:           {}", c.ffna);
    println!("  by type byte:            {:?}", c.ffna_types);
    println!("model containers:          {}", c.models);
    println!("  container walk failed:   {}", c.model_walk_failed);
    println!("  no 0x0FA0 chunk:         {}", c.no_geometry);
    println!("geometry chunks:           {}", c.geometry);
    println!("  with a 0x0FA5 table:     {}", c.with_string_table);
    println!("  section_flags & 0xA0:    {:?}", c.section_flags);
    println!("arrays located:            {}", c.located);
    println!("  locate errors:           {:?}", c.locate_errors);
    println!("arrays fully walked:       {}", c.walked);
    println!("  walk errors:             {:?}", c.walk_errors);
    println!("geosets parsed:            {}", c.geosets);
    println!(
        "  declared counts:         {:?}",
        head(&c.geoset_counts, 12)
    );
    println!("  group_count histogram:   {:?}", head(&c.group_counts, 12));
    println!("  transform counts:        {:?}", c.transform_counts);
    println!("  distinct gr_fvf:         {}", c.gr_fvfs.len());
    println!("  gr_fvf histogram:        {:?}", head(&c.gr_fvfs, 16));
    println!("  fvf bit 7 sightings:     {}", c.fvf_bit7);
    println!("  with normals:            {}", c.with_normals);
    println!("  with texcoord0:          {}", c.with_texcoords);
    println!("  with seam records:       {}", c.with_seams);
    println!("  LOD1 shared with LOD0:   {}", c.lod1_shared);
    println!("  LOD2 shared with LOD1:   {}", c.lod2_shared);
    println!(
        "  group check ok/failed:   {} / {}",
        c.group_check_ok, c.group_check_failed
    );
    println!("vertices decoded:          {}", c.vertices);
    println!("indices decoded:           {}", c.indices);
}

/// The first `n` entries of a histogram, so a long tail does not bury the
/// shape.
fn head<K: Ord + Copy + std::fmt::Debug>(map: &BTreeMap<K, usize>, n: usize) -> Vec<(K, usize)> {
    map.iter().take(n).map(|(k, v)| (*k, *v)).collect()
}
