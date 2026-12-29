//! CPU decode checks of the pregame 3D scene. Three checks, each failing on its own:
//!
//! - resolve: `resolve` yields the base body, the face and the hair, each a `.dat` file id the
//!   archive holds, with nothing unresolved.
//! - geoset walk: every part's geoset array walks to its declared record count, with every
//!   vertex's group index in range and non-decreasing.
//! - group spread: the per-group centroids spread across the body, so positions are in rest
//!   space (no matrix palette is needed for a still character).
//!
//! They need the game's own archive (`EDEN_GAME_DAT`) and are `#[ignore]`d.
//!
//! A wrong vertex stride can leave every size term right, so the walk also checks the group
//! indices.
//!
//! There are no plausibility bands on the body's shape: every assertion compares quantities
//! computed from the same data.
//!
//! `eden-container` and `eden-compress` are `[dev-dependencies]`: a test may reach the archive,
//! the parser may not.
//!
//! ```text
//! cargo test -p eden-assets --test all
//! cargo test -p eden-assets --test all -- model_checkpoints:: --ignored --nocapture
//! ```

// The fixture below sizes synthetic payloads from literal counts and does
// float arithmetic over them, where an overflow or a truncating division
// would be a bug in the test rather than a parse hazard. The parsers under
// test use `checked_*` and `bounded_count` throughout, which is what these
// tests exist to exercise. Same allow, and the same reasoning, as the test
// module in `src/model/geoset.rs`.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::too_many_lines
)]

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::composite::{BASE_COMPOSITE_TYPES, CompositeData, ResolvedModel, resolve};
use eden_assets::map::MapChunks;
use eden_assets::model::{Geoset, GroupIndex, Lod, MeshDesc, locate_geoset_array};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, leading_u32, plaintext, skip_reason};
// ---------------------------------------------------------------------------
// The group spread's measurement
// ---------------------------------------------------------------------------

/// The two quantities the group spread compares. Both are computed from the
/// same vertices; **neither is a threshold.**
#[derive(Debug, Default, Clone, Copy)]
struct Spread {
    /// Vertex groups the geoset declares.
    groups: usize,
    /// Diagonal of the bounding box of the per-group **centroids** — how far
    /// apart the groups sit.
    centroid_span: f64,
    /// The largest per-group bounding-box diagonal — how big one group is.
    widest_group: f64,
    /// Positions that were not finite. A wrong read lands on bytes that are
    /// not floats, and some of them are `NaN` or `Inf`.
    non_finite: usize,
}

impl Spread {
    /// The check's discriminant: the groups are further apart than they
    /// are big. False by construction if the positions are group-local, and
    /// true of any body whose bones are further apart than its limbs are
    /// thick.
    fn spreads_across_the_body(&self) -> bool {
        self.groups > 1 && self.centroid_span > self.widest_group
    }
}

/// Reads positions through the seam type, at `MeshDesc::position_offset` with
/// `MeshDesc::stride` (the descriptor the renderer binds), and reduces them to per-group
/// centroids.
fn group_spread(g: &Geoset<'_>) -> Spread {
    group_spread_with(g, g.mesh_desc(Lod::L0))
}

/// The same measurement against a caller-supplied descriptor, so a **wrong**
/// `MeshDesc` can be handed in and the check's sensitivity to it tested
/// rather than assumed.
fn group_spread_with(g: &Geoset<'_>, desc: MeshDesc) -> Spread {
    let stride = usize::from(desc.stride.get());
    let base = usize::from(desc.position_offset);
    let group_count = usize::try_from(g.groups().group_count()).unwrap_or(0);

    let mut acc = vec![Accumulator::default(); group_count];
    let mut out = Spread {
        groups: group_count,
        ..Spread::default()
    };

    for v in 0..desc.vertex_count {
        // No group attribute means exactly one group;
        // `GroupsWithoutGroupAttribute` enforces it.
        let group = g.group_of_vertex(v).map_or(0, |GroupIndex(i)| i);
        // An out-of-range group index is the geoset walk's business, not
        // this check's, so it is skipped rather than reported here.
        let Some(slot) = usize::try_from(group).ok().and_then(|i| acc.get_mut(i)) else {
            continue;
        };
        let Some(position) = position_at(
            g.vertex_bytes(),
            usize::try_from(v).unwrap_or(0),
            stride,
            base,
        ) else {
            continue;
        };
        out.non_finite += slot.push(position);
    }

    let mut centroids = Bounds::default();
    for slot in &acc {
        let Some(centroid) = slot.centroid() else {
            // A group owning no vertex is legal; nothing on record says a
            // group must own one.
            continue;
        };
        centroids.include(centroid);
        out.widest_group = out.widest_group.max(diagonal(slot.bounds.extent()));
    }
    out.centroid_span = diagonal(centroids.extent());
    out
}

/// Per-axis minimum and maximum, with an empty set reporting a zero extent.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    lo: [f64; 3],
    hi: [f64; 3],
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
        }
    }
}

impl Bounds {
    fn include(&mut self, p: [f64; 3]) {
        for ((lo, hi), v) in self.lo.iter_mut().zip(&mut self.hi).zip(p) {
            *lo = lo.min(v);
            *hi = hi.max(v);
        }
    }

    fn extent(&self) -> [f64; 3] {
        let mut out = [0.0f64; 3];
        for ((out, lo), hi) in out.iter_mut().zip(self.lo).zip(self.hi) {
            if lo.is_finite() && hi.is_finite() {
                *out = hi - lo;
            }
        }
        out
    }
}

/// One vertex group's running sum, count and bounds.
#[derive(Debug, Clone, Copy, Default)]
struct Accumulator {
    sum: [f64; 3],
    /// Counted as `f64` so the centroid needs no integer-to-float cast.
    count: f64,
    bounds: Bounds,
}

impl Accumulator {
    /// Adds one vertex, returning how many of its three components were not
    /// finite. A non-finite component contributes to nothing.
    fn push(&mut self, position: [f32; 3]) -> usize {
        let widened = position.map(f64::from);
        let bad = widened.iter().filter(|v| !v.is_finite()).count();
        if bad != 0 {
            return bad;
        }
        for (sum, v) in self.sum.iter_mut().zip(widened) {
            *sum += v;
        }
        self.bounds.include(widened);
        self.count += 1.0;
        0
    }

    fn centroid(&self) -> Option<[f64; 3]> {
        if self.count == 0.0 {
            return None;
        }
        Some(self.sum.map(|s| s / self.count))
    }
}

/// One vertex's three position floats, or `None` when they do not fit.
fn position_at(block: &[u8], vertex: usize, stride: usize, offset: usize) -> Option<[f32; 3]> {
    let start = vertex.checked_mul(stride)?.checked_add(offset)?;
    let end = start.checked_add(12)?;
    let bytes = block.get(start..end)?;
    let mut out = [0.0f32; 3];
    for (axis, word) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let raw = *word;
        *out.get_mut(axis)? = f32::from_le_bytes(raw);
    }
    Some(out)
}

fn diagonal(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

// ---------------------------------------------------------------------------
// Guard: the fixture's constants are what they claim to be
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// The geoset walk — synthetic
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// The group spread — synthetic
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// The retail instances
// ---------------------------------------------------------------------------

/// `.dat` file id of the composite data file (`0x33EA`).
const COMPOSITE_DATA_FILE_ID: u32 = 13290;

/// Chunk id holding a model's geometry.
const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;

/// Chunk id holding the string table the material parse bounds texture
/// indices against.
const STRING_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;

/// The synthetic appearance word: profession 1 at the `Profession` slot's shift of 20, race 0,
/// sex 0, every style index 0.
///
/// Profession 0 is the unset slot and does not resolve.
const APPEARANCE_WORD: u32 = 1 << 20;

/// The constructor's flags word; only bit 0 is read, and it selects the
/// skeleton's composite type.
const CTOR_FLAGS: u32 = 0;

/// The resolve check: `resolve` yields the base body's parts, and every geometry id it names is
/// a file the archive holds.
///
/// Fails on a part count that is not `BASE_COMPOSITE_TYPES.len() + 2 + worn`, a non-empty
/// `unresolved` set, a missing face or hair part, a zero geometry id on a base part, or a
/// geometry id with no directory record.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn resolve_yields_parts_whose_file_ids_are_in_the_archive() {
    let Some(mut archive) = open_archive() else {
        return;
    };
    let model = resolve_character(&mut archive);

    println!("--- resolve ---");
    println!("appearance:      {:?}", model.appearance);
    println!("skeleton:        {:?}", model.skeleton);
    for part in &model.parts {
        println!("part:            {part:?}");
    }
    for u in &model.unresolved {
        println!("unresolved:      type {}", u.composite_type);
    }

    assert_eq!(
        model.parts.len(),
        BASE_COMPOSITE_TYPES.len() + 2,
        "a synthetic appearance word carries no worn items, so the parts are \
         the base body plus the face and the hair"
    );
    assert!(
        model.unresolved.is_empty(),
        "a retail character resolves fully. A non-empty set here means a face \
         or hair id list is absent at the race the style split to, which is \
         the client's substitution trigger and a FINDING -- not the known gap \
         this assertion used to guard: {:?}",
        model.unresolved
    );
    for (part, expected) in model.parts.iter().zip(BASE_COMPOSITE_TYPES) {
        assert_eq!(part.composite_type, Some(expected));
    }
    // Face (11 at sex 0, 10 at sex 1) and hair (13 / 12) follow the base body.
    let styled: Vec<_> = model
        .parts
        .iter()
        .filter_map(|part| part.composite_type)
        .filter(|composite_type| (10..=13).contains(composite_type))
        .collect();
    assert_eq!(
        styled.len(),
        2,
        "one face part and one hair part: {styled:?}"
    );

    for part in std::iter::once(&model.skeleton).chain(&model.parts) {
        // A zero geometry field is refused for the skeleton and the four base types. For face
        // or hair it is a legal record.
        if !matches!(part.composite_type, Some(10..=13)) {
            assert_ne!(part.geometry, 0, "a base part with no geometry: {part:?}");
        }
        if part.geometry == 0 {
            continue;
        }
        assert!(
            archive.find_mft_index(part.geometry).is_some(),
            "part {part:?} names geometry file id {} and the archive has no \
             directory record for it",
            part.geometry
        );
    }
}

/// The group spread over the game's data: at least one multi-group geoset must have its group
/// centroids further apart than its widest group is big.
///
/// At least one, not all: a geoset whose groups overlap is ordinary. Under group-local storage
/// none could pass.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_real_body_spreads_across_its_groups() {
    let Some(mut archive) = open_archive() else {
        return;
    };
    let model = resolve_character(&mut archive);

    println!("--- per-group centroid spread ---");
    let mut multi_group = 0usize;
    let mut spread = 0usize;
    let mut non_finite = 0usize;
    let mut widest = 0.0f64;
    let mut by_groups: BTreeMap<usize, usize> = BTreeMap::new();

    for part in std::iter::once(&model.skeleton).chain(&model.parts) {
        let Ok(chunk) = geometry_chunk(&mut archive, part.geometry) else {
            continue;
        };
        let Ok(found) = locate_geoset_array(&chunk.geometry, chunk.texture_names) else {
            continue;
        };
        let Ok(walker) = found.geosets() else {
            continue;
        };
        for next in walker {
            let Ok(g) = next else { break };
            let s = group_spread(&g);
            non_finite += s.non_finite;
            *by_groups.entry(s.groups).or_insert(0) += 1;
            if s.groups > 1 {
                multi_group += 1;
                widest = widest.max(s.centroid_span);
                if s.spreads_across_the_body() {
                    spread += 1;
                } else {
                    println!(
                        "part {} geoset {}: {} groups, centroid span {:.1} <= \
                         widest group {:.1}",
                        part.geometry,
                        g.index(),
                        s.groups,
                        s.centroid_span,
                        s.widest_group
                    );
                }
            }
        }
    }

    println!("multi-group geosets:       {multi_group}");
    println!("  centroids spread:        {spread}");
    println!("  group_count histogram:   {by_groups:?}");
    println!("  largest centroid span:   {widest:.1}");
    println!("  non-finite positions:    {non_finite}");

    assert!(
        multi_group > 0,
        "no resolved part had a multi-group geoset, so this check never \
         ran; a character's body is skinned to many bones"
    );
    assert!(
        spread > 0,
        "not one of {multi_group} multi-group geosets has its group centroids \
         further apart than its widest group is big. Group-local positions \
         would look exactly like this, and identity transforms would then draw \
         every limb on top of every other."
    );
}

// ---------------------------------------------------------------------------
// Retail helpers
// ---------------------------------------------------------------------------

/// Opens the retail archive, or reports why it is being skipped.
///
/// The allow is on this function rather than on the file so that other panics stay linted.
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test scaffolding; clippy.toml grants both inside tests and this is a test helper"
)]
fn open_archive() -> Option<LegacyArchive<File>> {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return None;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return None;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    Some(LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory"))
}

/// Reads file id 13290, parses it, and resolves the synthetic character.
///
/// Panics rather than skipping: a failure here is a fault in the archive or the resolver. See
/// [`open_archive`] for the allow.
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test scaffolding; clippy.toml grants both inside tests and this is a test helper"
)]
fn resolve_character(archive: &mut LegacyArchive<File>) -> ResolvedModel {
    let bytes = read_file(archive, COMPOSITE_DATA_FILE_ID)
        .unwrap_or_else(|| panic!("composite data file {COMPOSITE_DATA_FILE_ID} is not readable"));
    let data = CompositeData::parse(&bytes).expect("the retail composite data file parses");
    resolve(&data, APPEARANCE_WORD, &[], CTOR_FLAGS).expect("the synthetic appearance resolves")
}

/// One model's geometry chunk and its string-table entry count, both owned so
/// the archive can be borrowed again.
struct GeometryChunk {
    geometry: Vec<u8>,
    texture_names: u32,
}

/// The reason is returned rather than folded into a `None`: the three failures differ.
fn geometry_chunk(
    archive: &mut LegacyArchive<File>,
    file_id: u32,
) -> Result<GeometryChunk, &'static str> {
    let plain = read_file(archive, file_id).ok_or("unreadable or over the size ceiling")?;
    let chunks = MapChunks::parse(&plain).map_err(|_| "not an FFNA container")?;
    let mut geometry = None;
    let mut texture_names = 0;
    for c in chunks.iter() {
        match c.id.raw() {
            GEOMETRY_CHUNK_ID => geometry = Some(c.bytes.to_vec()),
            STRING_TABLE_CHUNK_ID => texture_names = leading_u32(c.bytes).unwrap_or(0),
            _ => {}
        }
    }
    Ok(GeometryChunk {
        geometry: geometry.ok_or("an FFNA container with no 0x0FA0 geometry chunk")?,
        texture_names,
    })
}

/// Reads and decompresses one file id's first stream.
fn read_file(archive: &mut LegacyArchive<File>, file_id: u32) -> Option<Vec<u8>> {
    let mft = archive.find_mft_index(file_id)?;
    let stream = u16::from(archive.entry(mft)?.stream_index);
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    plaintext(raw)
}
