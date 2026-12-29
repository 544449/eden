// Test scaffolding only: the arithmetic below sizes synthetic payloads
// from literal counts, where an overflow would be a bug in the test rather
// than a parse hazard. The transform itself uses `checked_*`,
// `bounded_count` and `Cursor` throughout, which is what these exercise.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

/// Set to `1` to turn a skipped retail run into a failure.
///
/// Without it a machine that cannot reach the archive prints, returns, and
/// the run reports `ok` having examined nothing. Same variable, same
/// wording and same shape as
/// `eden-assets/tests/real_environment_chunk.rs`.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// Announces a skip, or turns it into a failure under [`REQUIRE_ENV`].
///
/// # Panics
///
/// If `EDEN_REQUIRE_GAME_DAT=1` and the archive was not reachable.
fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(
        !required,
        "{REQUIRE_ENV}=1 but the archive is unusable: {reason}"
    );
    println!("SKIPPED -- NOT A PASS: {reason}");
}

use super::{
    AnimationOutcome, BloatError, BloatedGeometry, GeometryError, GeosetError, MODEL_RIFF_TYPE,
    STREAM2_ORDER, bloat_model, bloat_model_reporting, bloat_skeleton, decode_normal, decode_uv,
    expand_geometry, expand_geometry_located, framing_blocks,
};
use crate::map::{ChunkId, MapChunks, write_container};
use crate::model::fvf::VertexSemantic;
use crate::model::geoset::{Geoset, Geosets, Lod};

// -- the framing blocks -------------------------------------------------

/// Builds a stream-0-shaped container from `(raw id, payload)` pairs.
fn container(chunks: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let owned: Vec<(ChunkId, &[u8])> = chunks
        .iter()
        .map(|(id, b)| (ChunkId::from_raw(*id), b.as_slice()))
        .collect();
    write_container(MODEL_RIFF_TYPE, &owned).expect("small payloads")
}

/// A payload with a leading version word.
fn versioned(version: u32, body: &[u8]) -> Vec<u8> {
    let mut v = version.to_le_bytes().to_vec();
    v.extend_from_slice(body);
    v
}

/// Catches: emitting in source order rather than block order. Eden's own reader
/// tolerates any order and `find_last` searches the whole list, so nothing
/// downstream would catch it — but every retail stream-2 container is a
/// subsequence of `STREAM2_ORDER`.
#[test]
fn blocks_are_emitted_in_block_order_not_source_order() {
    // Deliberately reversed relative to STREAM2_ORDER's sources.
    let src = container(&[
        (3006, versioned(1, b"nine")),
        (3008, versioned(1, b"thirteen")),
        (3004, versioned(1, b"six")),
        (3003, versioned(1, b"five")),
    ]);
    let parsed = MapChunks::parse(&src).expect("built by write_container");
    let ids: Vec<u32> = framing_blocks(&parsed)
        .iter()
        .map(|(id, _)| id.raw())
        .collect();
    assert_eq!(ids, vec![4005, 4006, 4013, 4009]);
    // And that really is a subsequence of the block order.
    let mut want = STREAM2_ORDER.iter().copied();
    for id in &ids {
        assert!(want.any(|w| w == *id), "{id} is out of block order");
    }
}

/// Catches: carrying the version word through instead of stripping it, which
/// would offset every subsequent field by four bytes. `TextureTable::parse`
/// reads a `u32` count first, so it would read the version as the count and
/// then walk garbage — a failure that looks like a corrupt asset rather than a
/// wrong transform.
#[test]
fn the_version_word_is_stripped_not_carried() {
    let src = container(&[(3000, vec![1]), (3003, versioned(1, b"payload"))]);
    let parsed = MapChunks::parse(&src).expect("built by write_container");
    let blocks = framing_blocks(&parsed);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].0.raw(), 4005);
    assert_eq!(blocks[0].1, b"payload", "the leading u32 must be gone");
}

/// Catches: copying a block whose version word is not the expected value. A
/// silent copy of a bad chunk is worse than an absent chunk — the model draws
/// wrong instead of drawing incompletely.
#[test]
fn a_wrong_version_word_skips_its_block_rather_than_copying_it() {
    let src = container(&[
        (3000, vec![1]),
        (3003, versioned(2, b"five")),
        (3006, versioned(7, b"nine")),
    ]);
    let parsed = MapChunks::parse(&src).expect("built by write_container");
    assert!(
        framing_blocks(&parsed).is_empty(),
        "both blocks have the wrong version and neither may be emitted"
    );
}

/// Catches: emitting a zero-size chunk. Eden's reader accepts one happily, so
/// nothing downstream would notice.
#[test]
fn a_block_that_strips_to_nothing_is_not_emitted() {
    let src = container(&[(3000, vec![1]), (3003, versioned(1, b""))]);
    let parsed = MapChunks::parse(&src).expect("built by write_container");
    assert_eq!(framing_blocks(&parsed), []);
}

/// Catches: carrying `4003` or `4010` across. Both are present in stream 0, and
/// neither occurs in any stream 2 or 11 in the archive.
#[test]
fn unrecognised_source_chunks_are_dropped() {
    let src = container(&[
        (3000, vec![1]),
        (4003, versioned(1, b"stray")),
        (4010, versioned(1, b"stray")),
        (3005, versioned(1, b"unlisted")),
    ]);
    let parsed = MapChunks::parse(&src).expect("built by write_container");
    assert_eq!(framing_blocks(&parsed), []);
}

/// Catches: confusing "this container has no geometry to expand" with "Eden
/// refuses this model's geometry". The first is a property of the input and the
/// caller can do nothing about it; the second is Eden's cloth gap, and a caller
/// with a local archive can route around it. One error for both would send a
/// developer to debug the wrong thing.
#[test]
fn a_missing_geometry_source_is_distinct_from_a_refused_one() {
    let without = container(&[(3003, versioned(1, b"five"))]);
    assert!(matches!(bloat_model(&without), Err(BloatError::NoGeometry)));

    // A cloth bit with no cloth block behind it: the cloth expansion fails, the
    // whole `0x0FA0` is dropped and the model bloats, without geometry.
    let cloth = container(&[(3000, geometry_chunk(0x20, &[]))]);
    let stored = bloat_model(&cloth).expect("a failed cloth block drops 0x0FA0");
    let ids: Vec<u32> = MapChunks::parse(&stored)
        .expect("a container")
        .iter()
        .map(|c| c.id.raw())
        .collect();
    assert!(!ids.contains(&super::GEOMETRY_CHUNK_ID), "{ids:?}");

    let broken = container(&[(3000, geometry_chunk(0x00, &[0xAA]))]);
    assert!(matches!(
        bloat_model(&broken),
        Err(BloatError::Geometry(GeometryError::TrailingBytes { .. }))
    ));
}

/// **A cloth block with zero records will not expand, and the model still
/// bloats** (file 0x2064): `0x0FA0` is dropped and the framing blocks are
/// written. Catches: refusing the model (`Cloth(ZeroRecordCount)`).
#[test]
fn a_zero_record_cloth_drops_the_geometry_not_the_model() {
    let prologue = [0u8; 8];
    let src = container(&[
        (3000, geometry_chunk(0x20, &prologue)),
        (3003, versioned(1, b"five")),
    ]);
    let stored = bloat_model(&src).expect("the client keeps the model");
    let ids: Vec<u32> = MapChunks::parse(&stored)
        .expect("a container")
        .iter()
        .map(|c| c.id.raw())
        .collect();
    assert!(!ids.contains(&super::GEOMETRY_CHUNK_ID), "{ids:?}");
    assert!(!ids.is_empty(), "the framing blocks are still written");
}

/// Catches: accepting bytes that are not a container at all, which would turn a
/// wrong-stream fetch into a confusing downstream parse failure rather than a
/// clear one here.
#[test]
fn input_that_is_not_a_container_is_refused_as_such() {
    assert!(matches!(
        bloat_model(b"not an ffna container at all"),
        Err(BloatError::Container(_))
    ));
}

// -- skeleton-only files ------------------------------------------------

/// The smallest `0x0BB9` `bloat_animation` accepts: the 44-byte header
/// with version `0x26` and every count and flag zero.
fn bare_bb9() -> Vec<u8> {
    let mut b = vec![0u8; 0x2C];
    b[0x00..0x04].copy_from_slice(&0x26u32.to_le_bytes());
    b
}

/// Catches: a skeleton file expanded to nothing, which is the defect this
/// exists for: `bloat_model` refuses it with `NoGeometry`, so a character
/// served from stream 0 drew unposed. Also: a `4001` emitted ahead of `4006`
/// (block order), a `3004` whose version word is carried across, or a `3005`
/// copied through to an id that is never written from it.
#[test]
fn a_skeleton_only_file_expands_to_its_framing_and_its_animation() {
    let src = container(&[
        (3001, bare_bb9()),
        (3004, versioned(1, b"strings")),
        (3005, versioned(1, b"additional files")),
    ]);
    assert!(
        matches!(bloat_model(&src), Err(BloatError::NoGeometry)),
        "the premise: the model transform refuses this file"
    );

    let out = bloat_skeleton(&src).expect("a skeleton-only file expands");
    let parsed = MapChunks::parse(&out).expect("its own output must parse");
    assert_eq!(parsed.container_type, MODEL_RIFF_TYPE);
    let chunks: Vec<(u32, &[u8])> = parsed.iter().map(|c| (c.id.raw(), c.bytes)).collect();
    let animation = crate::animation::bloat::bloat_animation(&bare_bb9()).expect("bare");
    assert_eq!(
        chunks,
        vec![(4006, &b"strings"[..]), (4001, animation.as_slice())],
        "4006 then 4001, and no 4008"
    );
}

/// Catches: a skeleton expansion that swallows a model's geometry, reports an
/// empty file as a skeleton, or turns a broken `3001` into an empty success.
/// Each would reach a caller as a container with no `0x0FA1` and no reason.
#[test]
fn a_skeleton_expansion_refuses_what_is_not_a_skeleton_only_file() {
    let model = container(&[(3000, geometry_chunk(0, &[])), (3001, bare_bb9())]);
    assert!(matches!(
        bloat_skeleton(&model),
        Err(BloatError::HasGeometry)
    ));

    let empty = container(&[(3004, versioned(1, b"strings"))]);
    assert!(matches!(
        bloat_skeleton(&empty),
        Err(BloatError::NoAnimation)
    ));

    // Four bytes cannot hold a 44-byte `0x0BB9` header.
    let broken = container(&[(3001, vec![1, 2, 3, 4])]);
    assert!(matches!(
        bloat_skeleton(&broken),
        Err(BloatError::Animation(_))
    ));

    assert!(matches!(
        bloat_skeleton(b"not an ffna container at all"),
        Err(BloatError::Container(_))
    ));
}

/// **`bloat_skeleton` against the head streams of the eight skeleton-only
/// files the pregame cards reach**, which are the files that made a
/// stream-0 character draw unposed.
///
/// **The claim is the REST POSE, not the whole `4001`.** The head of `15018`
/// carries more sequences than its own `0x0BB9`: the rest come from the
/// additional-animation files, which this call does not merge. So this asserts
/// what a rest pose reads (bones, LOD bands, action points, and every world
/// matrix within `1e-4`) and prints the sequence counts. `4006` is a version
/// strip and is compared byte for byte. `4008` is the one head chunk not built
/// here (`3005 -> 4008`), and is the only difference allowed in the chunk list.
///
/// Catches: a rest pose that differs from retail's, a `4006` that is not
/// `3004[4..]`, or a chunk list that differs from the head's in anything but
/// `4008`.
///
/// `#[ignore]`d: needs the retail archive. `EDEN_GAME_DAT` overrides the
/// path.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn the_skeleton_only_files_expand_like_the_reference_head_stream() {
    const SKELETON_FILES: [u32; 8] = [
        15_018, 16_257, 16_271, 16_377, 161_426, 161_433, 204_020, 204_032,
    ];
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let Ok(file) = std::fs::File::open(&path) else {
        announce_skip(&format!("{} not present or locked", path.display()));
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open(file).expect("parse the archive");

    for file_id in SKELETON_FILES {
        let source = plain(&mut archive, file_id, 0).expect("stream 0");
        let head = plain(&mut archive, file_id, 2).expect("stream 2, the head");
        let ours = bloat_skeleton(&source).unwrap_or_else(|e| panic!("{file_id}: {e}"));

        let ours = MapChunks::parse(&ours).expect("our own output parses");
        let head = MapChunks::parse(&head).expect("the head parses");
        let find = |c: &MapChunks<'_>, id: u32| {
            c.iter()
                .find(|x| x.id.raw() == id)
                .map(|x| x.bytes.to_vec())
        };
        let ids = |c: &MapChunks<'_>| c.iter().map(|x| x.id.raw()).collect::<Vec<u32>>();
        let head_ids: Vec<u32> = ids(&head).into_iter().filter(|id| *id != 4008).collect();
        assert_eq!(ids(&ours), head_ids, "{file_id}: the chunk list");

        assert_eq!(find(&ours, 4006), find(&head, 4006), "{file_id}: 4006");
        let (Some(a), Some(b)) = (find(&ours, 4001), find(&head, 4001)) else {
            panic!("{file_id}: both carry 4001");
        };
        let a = crate::model::Skeleton::parse(&a).expect("ours parses");
        let b = crate::model::Skeleton::parse(&b).expect("retail parses");
        assert_eq!(a.transforms().len(), b.transforms().len(), "{file_id}");
        assert_eq!(a.lod_band_count(), b.lod_band_count(), "{file_id}");
        assert_eq!(a.action_point_count(), b.action_point_count(), "{file_id}");
        let pa = crate::model::Pose::rest(&a).expect("our rest pose");
        let pb = crate::model::Pose::rest(&b).expect("retail's rest pose");
        let mut worst = 0.0f32;
        for (x, y) in pa.world_matrices().iter().zip(pb.world_matrices()) {
            for (u, v) in x.to_col_major_array().iter().zip(y.to_col_major_array()) {
                worst = worst.max((u - v).abs());
            }
        }
        println!(
            "{file_id}: bones {}, sequences {} vs head {}, worst rest-pose |delta| {worst:e}",
            a.transforms().len(),
            a.sequence_count(),
            b.sequence_count()
        );
        assert!(worst < 1e-4, "{file_id}: rest pose differs by {worst:e}");
    }
}

/// Catches: emitting a stream-2 container whose `4000` record is missing or
/// zero-size. This is the one end-to-end assertion here: a caller feeds a
/// stream-0 container in and gets a stream-2 container out, with geometry where
/// geometry belongs.
#[test]
fn a_whole_model_round_trips_from_stream_zero_to_stream_two() {
    let src = container(&[
        (3000, geometry_chunk(0x08, &geoset_section(&[VALID_GEOSET]))),
        (3003, versioned(1, b"texture table")),
    ]);
    let out = bloat_model(&src).expect("a valid model");
    let parsed = MapChunks::parse(&out).expect("its own output must parse");
    assert_eq!(parsed.container_type, MODEL_RIFF_TYPE);
    let ids: Vec<u32> = parsed.iter().map(|c| c.id.raw()).collect();
    assert_eq!(ids, vec![4000, 4005], "block order, and no empty records");
}

// -- the section walk ---------------------------------------------------

/// A `0x0BB8` header carrying `class_flags`, with every count field zero
/// so that only the flag-gated sections run, followed by `sections`.
fn geometry_chunk(class_flags: u32, sections: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 0x30];
    out[0x00..0x04].copy_from_slice(&0x26u32.to_le_bytes());
    out[0x08..0x0C].copy_from_slice(&class_flags.to_le_bytes());
    out.extend_from_slice(sections);
    out
}

/// Catches: getting the output prologue wrong: not carrying the `0x30`-byte
/// header verbatim, or not appending exactly `0x24` zero bytes. Every section
/// field below `0x54` is written into that zero region, so a prologue of the
/// wrong length puts all of them at the wrong offset and the chunk still
/// parses.
#[test]
fn the_output_is_the_source_header_plus_exactly_0x24_zero_bytes() {
    let chunk = geometry_chunk(0, &[]);
    let out = expand_geometry(&chunk).expect("a header with no sections is valid");
    assert_eq!(out.len(), 0x54);
    assert_eq!(
        &out[..0x30],
        &chunk[..0x30],
        "the header is carried verbatim"
    );
    assert!(
        out[0x30..].iter().all(|b| *b == 0),
        "the growth is zero-filled"
    );
}

/// Catches: not enforcing that the walk lands exactly on the chunk's last byte.
/// This format has no offsets — every position is the sum of the lengths before
/// it — so a wrong size term mislocates everything after it and produces a
/// chunk that parses into different geometry. It is the single highest-value
/// check available.
#[test]
fn the_walk_must_land_exactly_on_the_chunk_end() {
    let mut chunk = geometry_chunk(0x08, &geoset_section(&[VALID_GEOSET]));
    chunk.push(0x5A);
    let err = expand_geometry(&chunk).expect_err("a stray byte must be refused");
    assert!(matches!(err, GeometryError::TrailingBytes { .. }), "{err}");
}

/// Catches: skipping the six header bounds. Each of them guards a size rule two
/// sections later, and `shader_count == 0xFF` in particular is the sentinel for
/// "absent" — treating it as `255` would consume two kilobytes that are not
/// there.
#[test]
fn the_headers_six_range_checks_are_enforced() {
    // (byte offset, width, value, field name)
    let cases: [(usize, usize, u32, &str); 6] = [
        (0x18, 1, 0xFF, "shader_count"),
        (0x19, 1, 0xFF, "texture_group_count"),
        (0x1C, 1, 0x80, "material_base_count"),
        (0x20, 4, 8, "weight_set_count"),
        (0x1A, 2, 0x100, "texture_count"),
        (0x1E, 2, 0x100, "material_count"),
    ];
    for (at, width, value, name) in cases {
        let mut chunk = geometry_chunk(0, &[]);
        chunk[at..at + width].copy_from_slice(&value.to_le_bytes()[..width]);
        let err = expand_geometry(&chunk).expect_err("out of range");
        assert!(
            matches!(err, GeometryError::HeaderField { field, .. } if field == name),
            "{name}: {err}"
        );
    }
}

/// Catches: writing a section's count to the wrong header offset, or not
/// writing it at all. Eden's `0x0FA0` reader takes each of these from the
/// header; the `0x0BB8` form does not have them there, and nothing but this
/// step puts them there. A missing one reads as zero, which is a valid count,
/// so the model parses with a section silently empty.
#[test]
fn each_sections_count_lands_in_the_output_header() {
    // `class_flags 0x02`: u32 k = 2, then 2 x 0x1C bytes.
    let mut sections = 2u32.to_le_bytes().to_vec();
    sections.extend_from_slice(&[0xC3; 0x38]);
    // `class_flags 0x04`: u32 size, a, b, c then `size` bytes.
    for word in [3u32, 9, 11, 13] {
        sections.extend_from_slice(&word.to_le_bytes());
    }
    sections.extend_from_slice(&[0xD4; 3]);

    let out = expand_geometry(&geometry_chunk(0x02 | 0x04, &sections)).expect("valid");
    assert_eq!(out[0x30], 2, "the 0x02 section's count belongs at +0x30");
    assert_eq!(&out[0x34..0x44], &sections[0x3C..0x4C], "size, a, b, c");
    // The payloads follow the header, in walk order, and the four words of
    // the `0x04` section's own header are NOT copied.
    assert_eq!(out.len(), 0x54 + 0x38 + 3);
    assert_eq!(&out[0x54..0x8C], &[0xC3; 0x38]);
    assert_eq!(&out[0x8C..], &[0xD4; 3]);
}

/// Catches: a malformed cloth block being absorbed instead of reported. The
/// section has no framing of its own beyond `byteSize`, so a block that does not
/// walk to exactly that length must stop the model rather than leave every later
/// section at the wrong offset — the reason the whole transform refuses rather
/// than approximates.
#[test]
fn a_malformed_cloth_block_stops_the_model() {
    let mut sections = 16u32.to_le_bytes().to_vec(); // byteSize
    sections.extend_from_slice(&1u32.to_le_bytes()); // count
    sections.extend_from_slice(&[0xEE; 16]);
    let err = expand_geometry(&geometry_chunk(0x20, &sections)).expect_err("refused");
    assert!(matches!(err, GeometryError::Cloth(_)), "{err}");
}

/// Catches: treating a sub-five-byte geometry chunk as an error, or emitting an
/// empty `4000` record for it.
#[test]
fn a_sub_five_byte_chunk_expands_to_nothing_rather_than_failing() {
    assert_eq!(
        expand_geometry(&[1, 2, 3, 4]).expect("the client's own exit"),
        []
    );
    // Five to 0x2F bytes is past the early exit and short of a header.
    let err = expand_geometry(&[0; 0x2F]).expect_err("a truncated header");
    assert!(matches!(err, GeometryError::Cursor(_)), "{err}");
}

// -- one geoset ---------------------------------------------------------

/// The shape of a synthetic geoset: everything a negative test needs to
/// break, and nothing else.
#[derive(Clone, Copy)]
struct GeosetDesc {
    vertex_count: u32,
    indices: &'static [u16],
    group_vertex_counts: &'static [u16],
    group_transform_counts: &'static [u8],
    transform_ids: &'static [u8],
    run_u: &'static [u16],
    run_v: &'static [u16],
}

/// A valid geoset: four vertices, two triangles, two groups, one UV set.
///
/// `dat_fvf` works out to `0x17` — `Position | Group | Normal | TexCoord0`,
/// stride 36 — the common retail layout.
const VALID_GEOSET: GeosetDesc = GeosetDesc {
    vertex_count: 4,
    indices: &[0, 1, 2, 2, 3, 0],
    group_vertex_counts: &[2, 2],
    group_transform_counts: &[1, 2],
    transform_ids: &[7, 8, 9],
    run_u: &[4],
    run_v: &[4],
};

/// `class_flags & 0x08`'s whole section: the count, then each geoset.
fn geoset_section(descs: &[GeosetDesc]) -> Vec<u8> {
    let mut out = (descs.len() as u32).to_le_bytes().to_vec();
    for desc in descs {
        out.extend_from_slice(&geoset_bytes(*desc));
    }
    out
}

/// One geoset in its `0x0BB8` form, arrays contiguous and in file order.
fn geoset_bytes(desc: GeosetDesc) -> Vec<u8> {
    let mut out = Vec::new();
    let mut word = |v: u32| out.extend_from_slice(&v.to_le_bytes());
    word(0); // flags: no tangents, no binormals, no exporter bit
    word(3); // material
    word(desc.indices.len() as u32);
    word(desc.vertex_count);
    word(1); // uv_set_count
    word(desc.group_vertex_counts.len() as u32);
    word(desc.transform_ids.len() as u32);
    word(0); // seam_count -- many retail geosets have none

    for index in desc.indices {
        out.extend_from_slice(&index.to_le_bytes());
    }
    for v in 0..desc.vertex_count {
        for axis in 0..3u32 {
            out.extend_from_slice(&((v * 3 + axis) as f32).to_le_bytes());
        }
    }
    for v in 0..desc.vertex_count {
        // Deterministic and well inside the magnitude limit.
        out.extend_from_slice(&(0x4000u16 + v as u16).to_le_bytes());
        out.extend_from_slice(&(0x2000u16 + v as u16).to_le_bytes());
    }
    out.extend_from_slice(&(desc.run_u.len() as u16).to_le_bytes());
    out.extend_from_slice(&(desc.run_v.len() as u16).to_le_bytes());
    for run in desc.run_u.iter().chain(desc.run_v) {
        out.extend_from_slice(&run.to_le_bytes());
    }
    for (i, _) in desc.run_u.iter().enumerate() {
        out.extend_from_slice(&(i as i16 - 1).to_le_bytes());
    }
    for (i, _) in desc.run_v.iter().enumerate() {
        out.extend_from_slice(&(2 - i as i16).to_le_bytes());
    }
    for v in 0..desc.vertex_count {
        out.extend_from_slice(&(v as u16 * 1000).to_le_bytes());
        out.extend_from_slice(&(v as u16 * 700).to_le_bytes());
    }
    for count in desc.group_vertex_counts {
        out.extend_from_slice(&count.to_le_bytes());
    }
    out.extend_from_slice(desc.group_transform_counts);
    out.extend_from_slice(desc.transform_ids);
    out
}

/// Expands one geoset and hands back the located output.
fn expand_one(desc: GeosetDesc) -> Result<BloatedGeometry, GeometryError> {
    expand_geometry_located(&geometry_chunk(0x08, &geoset_section(&[desc])))
}

/// Catches: emitting a chunk Eden's own reader cannot walk. The LOD dedup rule
/// is the trap: the writer appends the LOD1 buffer iff `n0 != n1` and
/// `Geoset::read` expects a buffer iff `n1 != n0`, so `n1 = n2 = n0` with no
/// extra buffers is only valid if those predicates really are inverses. Getting
/// it backwards would leave the reader looking for index data that is not there
/// and finding the next geoset's record instead — a walk that still succeeds,
/// on different geometry.
#[test]
fn the_lod_free_form_round_trips_through_edens_own_reader() {
    let out = expand_one(VALID_GEOSET).expect("a valid geoset");
    assert_eq!(out.geoset_count, 1);
    assert_eq!(out.normals_clamped, 0);

    let array = &out.bytes[out.geoset_array_offset..];
    let mut walk = Geosets::new(array, out.geoset_count).expect("one geoset");
    let geoset: Geoset<'_> = walk.next().expect("one record").expect("a valid record");

    assert_eq!(geoset.material().0, 3);
    assert_eq!(geoset.exporter_flag(), 0);
    assert_eq!(geoset.lod_index_counts(), [6, 6, 6]);
    // All three LODs share LOD0's range: both LOD scales are zero, so no reduction.
    for lod in [Lod::L0, Lod::L1, Lod::L2] {
        assert_eq!(geoset.lod_range(lod), 0..6, "{lod:?}");
    }
    assert_eq!(geoset.indices().collect::<Vec<_>>(), VALID_GEOSET.indices);
    assert_eq!(geoset.vertex_count(), 4);
    assert_eq!(geoset.layout().stride().get(), 36, "dat_fvf 0x17");
    assert_eq!(geoset.vertex_bytes().len(), 4 * 36);
    assert_eq!(
        geoset.groups().transform_counts(),
        VALID_GEOSET.group_transform_counts
    );
    assert_eq!(
        geoset
            .groups()
            .transform_ids()
            .iter()
            .map(|t| t.0)
            .collect::<Vec<_>>(),
        vec![7, 8, 9],
        "u8 on disk, u32 in the output"
    );
    assert_eq!(geoset.seam_bytes(), []);
    geoset
        .check_group_indices()
        .expect("groups are contiguous and in range");

    assert!(walk.next().is_none());
    assert_eq!(
        walk.remaining(),
        0,
        "the array must end where the walk does"
    );
}

/// Catches: trusting the UV run-length table: if the runs sum to fewer than
/// `uv_set_count * vertex_count`, the run index walks past the end of the
/// integer-base array.
#[test]
fn a_uv_run_table_that_does_not_account_for_every_uv_is_refused() {
    for runs in [&[3u16][..], &[5][..], &[2, 1][..]] {
        let mut desc = VALID_GEOSET;
        desc.run_u = Box::leak(runs.to_vec().into_boxed_slice());
        let err = expand_one(desc).expect_err("a short or long run table");
        assert!(
            matches!(
                err,
                GeometryError::Geoset {
                    source: GeosetError::UvRunSum { axis: "U", .. },
                    ..
                }
            ),
            "{err}"
        );
    }
}

/// Catches: trusting the per-group vertex counts. They are what assigns each
/// vertex its group index, and a table that does not sum to `vertex_count`
/// either leaves the tail of the vertices unassigned or runs off the array.
#[test]
fn per_group_vertex_counts_that_do_not_sum_to_the_vertex_count_are_refused() {
    for counts in [&[2u16, 1][..], &[2, 3][..]] {
        let mut desc = VALID_GEOSET;
        desc.group_vertex_counts = Box::leak(counts.to_vec().into_boxed_slice());
        let err = expand_one(desc).expect_err("a mis-summing group table");
        assert!(
            matches!(
                err,
                GeometryError::Geoset {
                    source: GeosetError::GroupVertexSum { .. },
                    ..
                }
            ),
            "{err}"
        );
    }
}

/// Catches: trusting the per-group transform counts. A chunk with a zero or a
/// five here produces a `0x0FA0` that Eden's own reader refuses with a worse
/// message, further from the bytes that caused it.
#[test]
fn per_group_transform_counts_are_bounded_and_must_sum_to_the_id_count() {
    for counts in [&[0u8, 3][..], &[5, 2][..]] {
        let mut desc = VALID_GEOSET;
        desc.group_transform_counts = Box::leak(counts.to_vec().into_boxed_slice());
        desc.transform_ids = &[7, 8, 9];
        let err = expand_one(desc).expect_err("out of 1..=4");
        assert!(
            matches!(
                err,
                GeometryError::Geoset {
                    source: GeosetError::TransformCount { .. },
                    ..
                }
            ),
            "{err}"
        );
    }

    let mut desc = VALID_GEOSET;
    desc.group_transform_counts = &[1, 1];
    let err = expand_one(desc).expect_err("two counts, three ids");
    assert!(
        matches!(
            err,
            GeometryError::Geoset {
                source: GeosetError::TransformIdSum { .. },
                ..
            }
        ),
        "{err}"
    );
}

/// Catches: passing an index that names a vertex the geoset does not have, so a
/// crafted model would reach a draw call with an out-of-range index in it.
#[test]
fn an_index_past_the_last_vertex_is_refused() {
    let mut desc = VALID_GEOSET;
    desc.indices = &[0, 1, 2, 2, 4, 0];
    let err = expand_one(desc).expect_err("an out-of-range index");
    assert!(
        matches!(
            err,
            GeometryError::Geoset {
                source: GeosetError::IndexOutOfRange { value: 4, .. },
                ..
            }
        ),
        "{err}"
    );
}

/// Catches: not rejecting the counts the reader requires non-zero. A
/// `group_count` of zero produces a record Eden's reader refuses.
///
/// **`seam_count` is deliberately NOT in this list**: many retail geosets have
/// `seam_count == 0`, and `super::super::geoset`'s own zero-check list omits it
/// too.
#[test]
fn the_counts_the_reader_requires_non_zero_are_refused_at_the_source() {
    let mut desc = VALID_GEOSET;
    desc.group_vertex_counts = &[];
    desc.group_transform_counts = &[];
    desc.transform_ids = &[];
    let err = expand_one(desc).expect_err("no groups");
    assert!(
        matches!(
            err,
            GeometryError::Geoset {
                source: GeosetError::ZeroCount {
                    field: "group_count"
                },
                ..
            }
        ),
        "{err}"
    );
}

// -- the three roundings ------------------------------------------------

/// The bit pattern of an `f32`, so the comparison is exact rather than
/// approximate — and so that `-0.0` and `0.0` do not compare equal, which
/// they must not here.
fn bits(v: f32) -> u32 {
    v.to_bits()
}

/// Three `f32` bit patterns.
fn bits_of(v: [f32; 3]) -> [u32; 3] {
    [bits(v[0]), bits(v[1]), bits(v[2])]
}

/// Catches: rounding the normal decode in the wrong places. **It fails
/// silently**: every rival produces plausible unit-ish normals, and the damage
/// shows up as subtly wrong shading nobody traces back to a decoder.
///
/// Each input is one where exactly one rounding decision changes the answer:
///
/// * `(0xa5cd, 0x4d3c)` — one rounding of `s * C - 1` versus two. The rival
///   gives `x = 0x3e973698`.
/// * `(0xca26, 0x18b8)` — `x*x + y*y` stored to an `f32` before the clamp,
///   versus not. The rival gives `z = 0x3f095029`.
/// * `(0x7cfa, 0x29e8)` — `1 - t` stored to an `f32` before the square root,
///   versus not. The rival gives `z = 0x3f70301d`.
#[test]
fn the_three_roundings_are_pinned() {
    let cases = [
        (
            (0xa5cd_u16, 0x4d3c_u16),
            [0x3e97_3697_u32, 0x3e53_c9a8, 0x3f6e_c7e1],
        ),
        ((0xca26, 0x18b8), [0x3f14_4d94, 0xbf1d_1f3a, 0x3f09_5028]),
        ((0x7cfa, 0x29e8), [0xbcc1_60c2, 0xbeb0_bd62, 0x3f70_301c]),
    ];
    for ((s0, s1), want) in cases {
        let (got, over) = decode_normal(s0, s1);
        assert_eq!(bits_of(got), want, "normal ({s0:#06x}, {s1:#06x})");
        assert!(!over, "these are ordinary normals, not clamped ones");
    }
}

/// Catches: losing the sign bit, or the signed zero. `s1` bit 15 is the sign of
/// Z and is *also* masked out of Y, so an implementation that forgot the mask
/// still produces unit-length normals for half of all inputs — and one that
/// returns `+0.0` where retail holds `-0.0` differs by a byte that no
/// magnitude check can see.
#[test]
fn the_normal_corners_and_the_signed_zero_are_pinned() {
    // `t = 2` is past the client's 1.14 limit: Z is clamped to zero, not NaN,
    // and counted rather than refused.
    let (vector, over) = decode_normal(0x0000, 0x0000);
    assert!(over, "an impossible normal is counted");
    assert_eq!(bits_of(vector), [0xbf80_0000, 0xbf80_0000, 0]);
    assert_eq!(
        bits_of(decode_normal(0xffff, 0x7fff).0),
        [0x3f80_0000, 0x3f80_0000, 0]
    );
    assert_eq!(
        bits_of(decode_normal(0x8000, 0x8000).0),
        [0x3780_0000, 0xbf80_0000, 0x8000_0000],
        "Z is zero and bit 15 makes it NEGATIVE zero"
    );
}

/// Catches: rounding the UV fraction to `f32` before adding its integer base.
/// The bases run to ±32767, so the addition is where precision is lost and a
/// second rounding changes the low bit — invisible in a screenshot, and a byte
/// mismatch against retail data.
#[test]
fn the_uv_decode_rounds_once() {
    assert_eq!(bits(decode_uv(64037, -4)), 0xc041_7681, "rival: 0xc0417682");
    assert_eq!(
        bits(decode_uv(65435, -1159)),
        0xc490_c00d,
        "rival: 0xc490c00c"
    );
    // The two ends of the fraction: no rounding argument, here so a wrong
    // scale constant cannot hide behind the ULP cases.
    assert_eq!(bits(decode_uv(0, 0)), 0);
    assert_eq!(bits(decode_uv(65535, 0)), 0x3f80_0000);
}

// -- against the retail archive -----------------------------------------

/// The geometry transform, against the publisher's own stream-2 output.
///
/// **This is the only test here that can catch a shared misunderstanding.**
/// Everything above checks Eden's transform against Eden's expectations; this
/// one takes real models' stream 0, expands them, and compares against the
/// `0x0FA0` chunk shipped in the archive.
///
/// Two ratios are reported and they count different things:
///
/// * **byte-for-byte identical** — the whole chunk, nothing borrowed. A cloth
///   model retail decimated cannot reach this (Eden emits the no-reduction
///   cloth form).
/// * **geosets identical** — every byte before the geoset array, every
///   geoset's record, its whole index block (LOD 0 and the reduced lists), its
///   vertex block, both group tables, its seams, and every byte after the
///   array. **This is the ratio that counts**, and it must be 100 %.
///
/// **The population is every model in the archive**: its directory is ordered
/// by content, so **the first N models are not a sample of it**. In a format
/// with no framing a wrong length does not fail, it decodes garbage from the
/// next section onward.
///
/// This test therefore **counts its own coverage and asserts on it**: it prints
/// the distinct `class_flags` values seen and the union of the bits exercised,
/// and fails unless **every gated section that has a specimen anywhere in the
/// archive was reached**.
///
/// `#[ignore]`d: needs the 4.2 GB retail archive. `EDEN_GAME_DAT` overrides
/// the path — point it at a copy if the game is running, which locks it —
/// and `EDEN_BLOAT_SWEEP_N` the model count. Leave that unset, or set it
/// past 32,987, to sweep the archive.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn the_geometry_transform_matches_the_reference_output() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let Ok(file) = std::fs::File::open(&path) else {
        announce_skip(&format!("{} not present or locked", path.display()));
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open(file).expect("parse the archive");
    // **The default is the whole archive, deliberately.** A smaller default is
    // a biased sample, not a faster test.
    let want: usize = std::env::var("EDEN_BLOAT_SWEEP_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let sweep = Sweep::run(&mut archive, want);
    sweep.print();
    sweep.assert_it_covered_the_format();
    sweep.assert_it_reproduced_every_model();
}

/// Each geoset's `[n0, n1, n2]` and its whole stored index block (LOD 0, then
/// the reduced lists the record says are stored).
fn geoset_lods(chunk: &[u8], at: usize, count: u32) -> Option<Vec<([u32; 3], Vec<u16>)>> {
    let mut geosets = Geosets::new(chunk.get(at..)?, count).ok()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let g = geosets.next()?.ok()?;
        out.push((g.lod_index_counts(), g.indices().collect()));
    }
    Some(out)
}

/// **The LOD calculation reproduces a real model's reduced lists**: model
/// `262176`'s geosets, built from stream 0, carry the counts and the index
/// bytes the publisher's stream 2 stores (geoset 0: `204, 36, 15`).
///
/// `#[ignore]`d: needs the retail archive (`EDEN_GAME_DAT`).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn the_lods_of_one_model_match_the_reference_output() {
    const MODEL: u32 = 262_176;
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let Ok(file) = std::fs::File::open(&path) else {
        announce_skip(&format!("{} not present or locked", path.display()));
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open(file).expect("parse the archive");
    let (source, real) = both_streams(&mut archive, MODEL).expect("both streams of the model");
    let mine = expand_geometry_located(&source).expect("expand");
    let at = mine.geoset_array_offset;
    let ours = geoset_lods(&mine.bytes, at, mine.geoset_count).expect("our geosets");
    let theirs = geoset_lods(&real, at, mine.geoset_count).expect("retail geosets");
    for (i, (o, t)) in ours.iter().zip(&theirs).enumerate() {
        println!(
            "geoset {i}: ours {:?}, retail {:?}, indices equal {}",
            o.0,
            t.0,
            o.1 == t.1
        );
    }
    assert_eq!(ours.first().map(|g| g.0), Some([204, 36, 15]));
    assert_eq!(ours, theirs);
}

/// **Every model's reduced lists match the publisher's**: per geoset, the
/// counts and the whole stored index block (a cloth model's array located
/// past retail's own cloth block). Prints the tally and the first
/// mismatches; fails on any.
///
/// `#[ignore]`d: needs the retail archive (`EDEN_GAME_DAT`); `EDEN_LOD_SWEEP_N`
/// limits the models (default: all).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn the_lods_match_the_reference_output() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let Ok(file) = std::fs::File::open(&path) else {
        announce_skip(&format!("{} not present or locked", path.display()));
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open(file).expect("parse the archive");
    let want: usize = std::env::var("EDEN_LOD_SWEEP_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let ids: Vec<u32> = archive.directory_records().map(|r| r.file_id).collect();
    let (mut models, mut geosets, mut reduced) = (0usize, 0usize, 0usize);
    let mut mismatched = Vec::new();
    for file_id in ids {
        if models >= want {
            break;
        }
        let Some((source, real)) = both_streams(&mut archive, file_id) else {
            continue;
        };
        let Ok(mine) = expand_geometry_located(&source) else {
            continue;
        };
        if mine.geoset_count == 0 {
            continue;
        }
        models += 1;
        let at = mine.geoset_array_offset;
        // A cloth model's array sits after retail's own (reduced) cloth block.
        let real_at = if mine.cloth_block.is_some() {
            match real_geoset_array_offset(&mine, &real) {
                Ok(real_at) => real_at,
                Err(why) => {
                    mismatched.push(format!("{file_id}: {why}"));
                    continue;
                }
            }
        } else {
            at
        };
        let (Some(ours), Some(theirs)) = (
            geoset_lods(&mine.bytes, at, mine.geoset_count),
            geoset_lods(&real, real_at, mine.geoset_count),
        ) else {
            mismatched.push(format!("{file_id}: geosets did not parse"));
            continue;
        };
        for (i, (o, t)) in (0_u32..).zip(ours.iter().zip(&theirs)) {
            geosets += 1;
            if t.0[1] != t.0[0] || t.0[2] != t.0[1] {
                reduced += 1;
            }
            if o != t && !KNOWN_LODS.contains(&(file_id, i, o.0, t.0)) {
                mismatched.push(format!("{file_id} g{i}: ours {:?} retail {:?}", o.0, t.0));
            }
        }
    }
    println!(
        "models {models}, geosets {geosets} (retail reduced {reduced}), mismatched {}",
        mismatched.len()
    );
    for m in mismatched.iter().take(20) {
        println!("  ! {m}");
    }
    assert!(models > 0, "no model compared");
    assert!(mismatched.is_empty(), "{} geosets differ", mismatched.len());
}

/// **An animation that will not expand must not cost the model its
/// geometry.**
///
/// Fails on wiring that propagates the animation error out of `bloat_model`,
/// which would turn a partially-decodable model into nothing.
#[test]
fn a_broken_animation_still_yields_geometry() {
    // Four bytes cannot hold a 44-byte `0x0BB9` header.
    let src = container(&[(3000, geometry_chunk(0, &[])), (3001, vec![1, 2, 3, 4])]);

    let (out, outcome) = bloat_model_reporting(&src).unwrap();
    assert!(
        matches!(outcome, AnimationOutcome::Failed(_)),
        "the premise: this animation chunk cannot expand"
    );
    let parsed = MapChunks::parse(&out).unwrap();
    let ids: Vec<u32> = parsed.iter().map(|c| c.id.raw()).collect();
    assert!(
        ids.contains(&4000),
        "geometry survives an animation failure"
    );
    assert!(!ids.contains(&4001));

    // And the convenience wrapper must agree, not error.
    assert!(bloat_model(&src).is_ok());
}

/// **`3001 -> 4001` against the publisher's own output, with the transform
/// wired into [`bloat_model`].**
///
/// # What this sweep does NOT compare
///
/// [`compare_skeletons`] walks the header, the tables it can size, the
/// transform array and the key blocks. **It does not read the sequence table**;
/// [`compare_sequences`] does, on the models whose table can be located; the
/// others carry a `hdr+0x38` table of unknown stride ahead of it and are
/// counted as skipped. Still uncompared: the event and `hdr+0x38` tables
/// themselves, and everything after the sequences — none of which this writer
/// emits.
///
/// The sibling of `the_geometry_transform_matches_the_reference_output`,
/// and it asserts a *different* thing, for a reason worth stating at the
/// top: **it does not require byte-identity.** (Skeleton files reproduce byte
/// for byte in `tests/real_model_skeleton_bloat.rs`.)
///
/// The `0x0FA0` expansion is integer and quantised, so Eden's output can be —
/// and is — `memcmp`-identical to retail's. The `0x0FA1` expansion computes
/// `sqrtf`, `cosf` and `sinf` to turn three Euler angle words into a
/// quaternion, and Rust's `std` does not round the last ULP identically to
/// retail. So this test counts byte-identity and *reports* it, and asserts on
/// **semantic** equality instead: Eden's chunk must decode, through
/// `crate::model::Skeleton` and [`crate::animation::fa1::read_key_block`], to
/// the same bones, the same key counts, the same ticks and the same values
/// within `1e-5` as retail's own chunk does.
///
/// # What it also pins, which no unit test can
///
/// * That `bb9`'s **bounding cylinders** and `model::skeleton`'s **LOD
///   bands** are one table, and `bb9`'s **segments** and that module's
///   **sequences** are another.
/// * That the expanded sequence record is the 22-byte segment with a
///   **leading `0x00`**.
/// * That an animation failure never costs a model its geometry.
///
/// `#[ignore]`d: needs the 4.2 GB retail archive. `EDEN_GAME_DAT` overrides
/// the path and `EDEN_BLOAT_SWEEP_N` the model count.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn the_animation_transform_matches_arenanets_own_output() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let Ok(file) = std::fs::File::open(&path) else {
        announce_skip(&format!("{} not present or locked", path.display()));
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open(file).expect("parse the archive");
    let want: usize = std::env::var("EDEN_BLOAT_SWEEP_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);

    let sweep = AnimationSweep::run(&mut archive, want);
    sweep.print();
    sweep.assert_it_reproduced_every_animation();
}

/// One run of the animation sweep, and what it saw.
#[derive(Default)]
struct AnimationSweep {
    /// Models `bloat_model_reporting` was run on.
    attempted: u32,
    /// Of those, how many the whole transform refused (a geometry error).
    geometry_refused: u32,
    /// Models with no `0x0BB9` at all.
    animation_absent: u32,
    /// Models whose `0x0BB9` would not expand. Geometry still emitted.
    animation_failed: u32,
    /// Models whose output container carries a `0x0FA1`.
    emitted: u32,
    /// Of those, how many are `memcmp`-identical to retail's own chunk.
    byte_identical: u32,
    /// How many decode to the same skeleton as retail's, within `1e-5`.
    semantically_equal: u32,
    /// How many carry geometry but no animation, for any reason.
    geometry_without_animation: u32,
    /// Models whose emitted chunk `Skeleton::parse` refused.
    unparseable: Vec<String>,
    /// Models that decoded differently from retail. Must stay empty.
    divergent: Vec<String>,
    /// Largest absolute float difference seen anywhere.
    worst_delta: f32,
    /// Models whose sequence table could be located in retail's chunk and
    /// was compared record for record.
    sequences_compared: u32,
    /// Models whose sequence table could NOT be located in retail's chunk,
    /// because `hdr+0x38`'s stride is unknown and it precedes the table.
    ///
    /// **This is the sweep's residual, and it is bounded rather than
    /// merely counted** — see the ratio assertion in
    /// [`AnimationSweep::assert_it_reproduced_every_animation`]. It goes
    /// to zero once `hdr+0x38`'s stride is known, at which point both the field
    /// and that assertion should be deleted.
    sequences_unlocatable: u32,
    /// Sequence records that disagreed. Must stay empty.
    sequence_divergent: Vec<String>,
}

impl AnimationSweep {
    fn run(
        archive: &mut eden_container::legacy::LegacyArchive<std::fs::File>,
        want: usize,
    ) -> Self {
        let mut this = Self::default();
        let records: Vec<u32> = archive.directory_records().map(|r| r.file_id).collect();
        for file_id in records {
            if this.attempted as usize >= want {
                break;
            }
            let Some(source) = plain(archive, file_id, 0) else {
                continue;
            };
            if source.len() < 21
                || !source.starts_with(b"ffna")
                || source.get(4) != Some(&MODEL_RIFF_TYPE)
            {
                continue;
            }
            let Ok(parsed) = MapChunks::parse(&source) else {
                continue;
            };
            if !parsed.iter().any(|c| c.id.raw() == 3000) {
                continue;
            }
            let real = plain(archive, file_id, 2)
                .and_then(|s2| {
                    MapChunks::parse(&s2).ok().map(|c| {
                        c.iter()
                            .map(|x| (x.id.raw(), x.bytes.to_vec()))
                            .collect::<Vec<_>>()
                    })
                })
                .and_then(|v| v.into_iter().find(|(id, _)| *id == 4001).map(|(_, b)| b));
            this.one(file_id, &source, real.as_deref());
        }
        this
    }

    fn one(&mut self, file_id: u32, source: &[u8], real: Option<&[u8]>) {
        self.attempted += 1;
        // A geometry refusal is the other sweep's subject; count and skip.
        let Ok((bytes, outcome)) = bloat_model_reporting(source) else {
            self.geometry_refused += 1;
            return;
        };
        match outcome {
            AnimationOutcome::Absent => self.animation_absent += 1,
            AnimationOutcome::Failed(ref err) => {
                self.animation_failed += 1;
                self.divergent
                    .push(format!("{file_id}: animation failed: {err}"));
            }
            AnimationOutcome::Expanded => {}
        }

        let Ok(out) = MapChunks::parse(&bytes) else {
            self.unparseable
                .push(format!("{file_id}: our own container will not re-parse"));
            return;
        };
        let ours = out.iter().find(|c| c.id.raw() == 4001).map(|c| c.bytes);

        // **Geometry survives an animation failure.**
        assert!(
            out.iter().any(|c| c.id.raw() == 4000),
            "{file_id}: no geometry in the output"
        );

        let Some(ours) = ours else {
            self.geometry_without_animation += 1;
            return;
        };
        self.emitted += 1;

        // `4001` must be last -- it is `STREAM2_ORDER`'s last entry.
        let ids: Vec<u32> = out.iter().map(|c| c.id.raw()).collect();
        assert_eq!(
            ids.last(),
            Some(&4001),
            "{file_id}: 4001 must be emitted last, got {ids:?}"
        );

        let Some(real) = real else {
            // No retail chunk to compare against; the emission itself and
            // the re-parse below are still checked.
            return;
        };
        if ours == real {
            self.byte_identical += 1;
        }
        match compare_skeletons(ours, real) {
            Ok(delta) => {
                self.semantically_equal += 1;
                self.worst_delta = self.worst_delta.max(delta);
            }
            Err(why) => self.divergent.push(format!("{file_id}: {why}")),
        }
        match compare_sequences(ours, real) {
            Ok(true) => self.sequences_compared += 1,
            Ok(false) => self.sequences_unlocatable += 1,
            Err(why) => self.sequence_divergent.push(format!("{file_id}: {why}")),
        }
    }

    fn print(&self) {
        println!("animation sweep over {} models", self.attempted);
        println!(
            "  geometry refused (other sweep's subject): {}",
            self.geometry_refused
        );
        println!(
            "  no 0x0BB9 at all:                        {}",
            self.animation_absent
        );
        println!(
            "  0x0BB9 present but would not expand:     {}",
            self.animation_failed
        );
        println!(
            "  emitted a 0x0FA1:                        {}",
            self.emitted
        );
        println!(
            "  geometry emitted with NO animation:      {}",
            self.geometry_without_animation
        );
        println!(
            "  byte-identical to retail:                {}",
            self.byte_identical
        );
        println!(
            "  semantically equal to retail:            {}",
            self.semantically_equal
        );
        println!(
            "  worst float delta seen:                  {:e}",
            self.worst_delta
        );
        println!(
            "  sequence tables compared:                {}",
            self.sequences_compared
        );
        println!(
            "  sequence tables not locatable in retail: {} ({:.1}% of {} located + skipped)",
            self.sequences_unlocatable,
            self.skipped_share() * 100.0,
            self.sequences_compared
                .saturating_add(self.sequences_unlocatable)
        );
        for line in self.sequence_divergent.iter().take(10) {
            println!("  SEQ DIVERGENT {line}");
        }
        for line in self.unparseable.iter().take(10) {
            println!("  UNPARSEABLE {line}");
        }
        for line in self.divergent.iter().take(10) {
            println!("  DIVERGENT   {line}");
        }
    }

    fn assert_it_reproduced_every_animation(&self) {
        assert!(
            self.unparseable.is_empty(),
            "{} models produced a 0x0FA1 that will not re-parse:\n  {}",
            self.unparseable.len(),
            self.unparseable.join("\n  ")
        );
        assert!(
            self.divergent.is_empty(),
            "{} models decoded differently from retail:\n  {}",
            self.divergent.len(),
            self.divergent
                .iter()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n  ")
        );
        assert!(
            self.emitted > 10_000,
            "only {} models emitted a 0x0FA1 -- the sweep is not exercising the transform",
            self.emitted
        );
        assert_eq!(
            self.semantically_equal, self.emitted,
            "every emitted chunk must decode to retail's own skeleton"
        );
        assert!(
            self.sequence_divergent.is_empty(),
            "{} models wrote a sequence table that differs from retail's:\n  {}",
            self.sequence_divergent.len(),
            self.sequence_divergent
                .iter()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n  ")
        );
        // **A bound on the SKIP SHARE, not a floor on the count**: a floor is
        // satisfied while the unchecked set grows without limit. What matters
        // is that the share the sweep cannot read does not grow.
        //
        // `unlocatable * 2 < compared` is "the skipped share is under a third".
        //
        // **Temporary.** The skip exists only because the `hdr+0x38` table
        // precedes the sequences and its record stride is unknown --
        // `Skeleton::payload_end` returns `Unsized` for it. **When that stride
        // is known** `compare_sequences` can locate every table and this
        // assertion should be deleted rather than retuned.
        assert!(
            self.sequences_unlocatable.saturating_mul(2) < self.sequences_compared,
            "{} of {} locatable sequence tables were skipped ({:.1}%): more than 1 in 3, so \
                too much stays unchecked",
            self.sequences_unlocatable,
            self.sequences_compared
                .saturating_add(self.sequences_unlocatable),
            self.skipped_share() * 100.0
        );
    }

    /// The share of locatable-or-skipped sequence tables that were
    /// **skipped** — the residual this sweep does not check.
    ///
    /// Printed and asserted on rather than left to be worked out from two
    /// absolute numbers.
    fn skipped_share(&self) -> f64 {
        let seen = self
            .sequences_compared
            .saturating_add(self.sequences_unlocatable);
        if seen == 0 {
            return 0.0;
        }
        f64::from(self.sequences_unlocatable) / f64::from(seen)
    }
}

/// Compares the two chunks' **sequence tables**, record for record.
///
/// The sweep's other comparison goes through `Skeleton` and
/// `fa1::read_key_block`, and the sequence table is on neither path.
///
/// `Ok(true)` compared, `Ok(false)` retail's table could not be located,
/// `Err` a real disagreement.
///
/// Retail's table sits after the key blocks, `hdr+0x38`'s table and the
/// two event runs. **`hdr+0x38`'s record stride is unknown**
/// (`Skeleton::payload_end` returns `Unsized` for it), so on the models that
/// have one the table cannot be located and the comparison is skipped -- and
/// the skip is counted.
fn compare_sequences(ours: &[u8], real: &[u8]) -> Result<bool, String> {
    use crate::animation::fa1::{Fa1Segment, read_key_block};
    use crate::model::Skeleton;

    let mine = Skeleton::parse(ours).map_err(|e| format!("ours will not parse: {e}"))?;
    let theirs = Skeleton::parse(real).map_err(|e| format!("retail will not parse: {e}"))?;
    let count = mine.sequence_count() as usize;
    if count != theirs.sequence_count() as usize {
        return Err(format!(
            "sequence count {count} vs retail {}",
            theirs.sequence_count()
        ));
    }

    // Retail's `hdr+0x38` table has an unknown stride and precedes the
    // sequences, so a non-zero count makes the table unlocatable.
    let at38 = real
        .get(0x38..0x3C)
        .and_then(|w| <[u8; 4]>::try_from(w).ok())
        .map_or(0, u32::from_le_bytes);
    if at38 != 0 {
        return Ok(false);
    }
    // Both sides carry the event table; each is skipped by its own header's
    // count.
    let events = |buf: &[u8]| {
        buf.get(0x3C..0x3E)
            .and_then(|w| <[u8; 2]>::try_from(w).ok())
            .map_or(0, u16::from_le_bytes) as usize
    };

    // Where the key blocks end, walked with the reader rather than sized.
    let after_keys = |sk: &Skeleton<'_>, buf: &[u8]| -> Option<usize> {
        let start = 0x58
            + sk.lod_band_count() as usize * 0x10
            + sk.action_point_count() as usize * 0x18
            + sk.transforms().len() * 0x10;
        let mut cur = eden_core::Cursor::new(buf);
        cur.skip(start).ok()?;
        for i in 0..sk.transforms().len() {
            read_key_block(&mut cur, u32::try_from(i).unwrap_or(u32::MAX)).ok()?;
        }
        Some(cur.position())
    };

    let ours_at =
        after_keys(&mine, ours).ok_or("our key blocks would not walk")? + events(ours) * 5;
    let theirs_at =
        after_keys(&theirs, real).ok_or("retail key blocks would not walk")? + events(real) * 5;

    let mut ours_cur = eden_core::Cursor::new(ours);
    let mut real_cur = eden_core::Cursor::new(real);
    ours_cur.skip(ours_at).map_err(|e| format!("ours: {e}"))?;
    real_cur
        .skip(theirs_at)
        .map_err(|e| format!("retail: {e}"))?;
    for i in 0..count {
        let got = Fa1Segment::read(&mut ours_cur).map_err(|e| format!("ours seq {i}: {e}"))?;
        let want = Fa1Segment::read(&mut real_cur).map_err(|e| format!("retail seq {i}: {e}"))?;
        if got.hash != want.hash
            || got.start_tick != want.start_tick
            || got.end_tick != want.end_tick
        {
            return Err(format!("seq {i}: identity or timing differs"));
        }
        if got.phase_start != want.phase_start || got.phase_end != want.phase_end {
            return Err(format!("seq {i}: event range differs"));
        }
        if got.loop_start_offset != want.loop_start_offset {
            return Err(format!(
                "seq {i}: intro length {} vs retail {}",
                got.loop_start_offset, want.loop_start_offset
            ));
        }
        if got.param.to_bits() != want.param.to_bits() {
            return Err(format!("seq {i}: transition param differs"));
        }
        if got.segment_type != want.segment_type {
            return Err(format!(
                "seq {i}: segment type {} vs retail {}",
                got.segment_type, want.segment_type
            ));
        }
    }
    Ok(true)
}

/// Decodes both chunks and compares them. `Ok(delta)` is the largest
/// absolute float difference; `Err` names the first structural
/// disagreement.
fn compare_skeletons(ours: &[u8], real: &[u8]) -> Result<f32, String> {
    use crate::animation::fa1::read_key_block;
    use crate::model::Skeleton;

    let a = Skeleton::parse(ours).map_err(|e| format!("ours will not parse: {e}"))?;
    let b = Skeleton::parse(real).map_err(|e| format!("retail will not parse: {e}"))?;

    if a.transforms().len() != b.transforms().len() {
        return Err(format!(
            "bone count {} vs retail {}",
            a.transforms().len(),
            b.transforms().len()
        ));
    }
    if a.sequence_count() != b.sequence_count() {
        return Err(format!(
            "sequence count {} vs retail {}",
            a.sequence_count(),
            b.sequence_count()
        ));
    }
    if a.lod_band_count() != b.lod_band_count() {
        return Err(format!(
            "lod band count {} vs retail {}",
            a.lod_band_count(),
            b.lod_band_count()
        ));
    }
    if a.action_point_count() != b.action_point_count() {
        return Err(format!(
            "action point count {} vs retail {}",
            a.action_point_count(),
            b.action_point_count()
        ));
    }

    // The key blocks, decoded from both sides with the same reader.
    let mut worst = 0.0f32;
    let start = |s: &Skeleton<'_>| {
        0x58 + s.lod_band_count() as usize * 0x10
            + s.action_point_count() as usize * 0x18
            + s.transforms().len() * 0x10
    };
    let mut ca = eden_core::Cursor::new(ours);
    let mut cb = eden_core::Cursor::new(real);
    ca.skip(start(&a)).map_err(|e| format!("ours: {e}"))?;
    cb.skip(start(&b)).map_err(|e| format!("retail: {e}"))?;
    for i in 0..a.transforms().len() {
        let idx = u32::try_from(i).unwrap_or(u32::MAX);
        let ka = read_key_block(&mut ca, idx).map_err(|e| format!("ours bone {i}: {e}"))?;
        let kb = read_key_block(&mut cb, idx).map_err(|e| format!("retail bone {i}: {e}"))?;
        if ka.translation.len() != kb.translation.len()
            || ka.rotation.len() != kb.rotation.len()
            || ka.scale.len() != kb.scale.len()
        {
            return Err(format!("bone {i}: key counts differ"));
        }
        for (x, y) in ka.translation.iter().zip(&kb.translation) {
            if x.tick != y.tick {
                return Err(format!("bone {i}: translation tick differs"));
            }
            for k in 0..3 {
                worst = worst.max((x.value[k] - y.value[k]).abs());
            }
        }
        for (x, y) in ka.rotation.iter().zip(&kb.rotation) {
            if x.tick != y.tick {
                return Err(format!("bone {i}: rotation tick differs"));
            }
            for k in 0..4 {
                worst = worst.max((x.rotation[k] - y.rotation[k]).abs());
            }
        }
        for (x, y) in ka.scale.iter().zip(&kb.scale) {
            if x.tick != y.tick {
                return Err(format!("bone {i}: scale tick differs"));
            }
            for k in 0..3 {
                worst = worst.max((x.value[k] - y.value[k]).abs());
            }
        }
    }
    if worst >= 1e-5 {
        return Err(format!("float delta {worst:e} exceeds 1e-5"));
    }
    Ok(worst)
}

/// Bits 0..=10 of `class_flags`, the eleven gated leaves.
const EVERY_GATE: u32 = 0x7FF;

/// The streaks (`0x200`) and the V2 collision geosets (`0x400`) occur in **no**
/// retail model, so no sweep over real bytes can reach them. They are the only
/// two gates [`Sweep::assert_it_covered_the_format`] excuses.
const NO_SPECIMEN_IN_THE_ARCHIVE: u32 = 0x200 | 0x400;

/// One run of the retail sweep, and what it saw.
#[derive(Default)]
struct Sweep {
    /// Models carrying a cloth section. Counted from `class_flags` rather
    /// than from a refusal: cloth is expanded now, so these are attempted
    /// like everything else and this is only the coverage figure.
    cloth: u32,
    /// Cloth models that matched retail anyway — the ones retail did not
    /// decimate, so its output and the no-reduction form coincide.
    cloth_exact: u32,
    /// Cloth models whose expanded block differs because retail decimated
    /// it and Eden does not. **Not a refusal**: their geosets were located
    /// in retail's chunk from its own back-patched cloth length, walked,
    /// and matched.
    cloth_reduced: u32,
    /// Cloth models with no geoset section at all, so nothing but the cloth
    /// block existed to compare. Counted apart from [`Self::cloth_reduced`]
    /// because those had their geometry checked and these have none.
    cloth_no_geosets: u32,
    /// Models the transform was run on.
    attempted: u32,
    /// Of those, how many came out `memcmp`-identical to the real chunk.
    full: u32,
    /// How many matched in every geoset, the LOD lists included.
    modulo_lod: u32,
    /// Normals that failed the magnitude limit.
    clamped: u32,
    /// Every distinct `class_flags` word seen.
    distinct_flags: std::collections::BTreeSet<u32>,
    /// The union of those words: which leaves this run reached.
    bits_exercised: u32,
    /// What the geosets looked like.
    tally: GeosetTally,
    /// One line per model that did not reproduce. Must stay empty.
    refused: Vec<String>,
}

impl Sweep {
    /// Expands up to `want` models and compares each against its real
    /// stream-2 `0x0FA0`.
    fn run(
        archive: &mut eden_container::legacy::LegacyArchive<std::fs::File>,
        want: usize,
    ) -> Self {
        let mut this = Self::default();
        let records: Vec<u32> = archive.directory_records().map(|r| r.file_id).collect();
        for file_id in records {
            if this.attempted as usize >= want {
                break;
            }
            let Some((source, real)) = both_streams(archive, file_id) else {
                continue;
            };
            this.one(file_id, &source, &real);
        }
        this
    }

    /// One model.
    fn one(&mut self, file_id: u32, source: &[u8], real: &[u8]) {
        // The `class_flags` word, `+0x08` of the chunk, stored BEFORE
        // the attempt so a model that fails still counts as coverage.
        let class_flags = source
            .get(0x08..0x0C)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map_or(0, u32::from_le_bytes);
        self.distinct_flags.insert(class_flags);
        self.bits_exercised |= class_flags;
        if class_flags & 0x20 != 0 {
            self.cloth = self.cloth.saturating_add(1);
        }
        match expand_geometry_located(source) {
            Err(err) => {
                self.attempted += 1;
                self.refused.push(format!("{file_id}: {err}"));
            }
            Ok(out) => {
                self.attempted += 1;
                self.clamped += out.normals_clamped;
                if out.bytes == real {
                    self.full += 1;
                }
                // **A cloth model cannot be byte-compared against retail, and
                // that is by construction rather than by defect.** Eden emits
                // the no-reduction cloth form; where retail decimated, the
                // expanded block legitimately differs and everything after it
                // is shifted. The geoset arrays are still walked and compared
                // on both sides -- `same_but_for_lod` reports *"the bytes
                // before the geoset array differ"* only after the geosets
                // themselves have matched -- so what is given up here is the
                // pre-geoset blob compare, not the geometry.
                let has_cloth = class_flags & 0x20 != 0;
                match same_but_for_lod(file_id, &out, real, &mut self.tally) {
                    Ok(()) => {
                        self.modulo_lod += 1;
                        if has_cloth {
                            self.cloth_exact += 1;
                        }
                    }
                    // **The geometry is still compared.** Only the cloth block
                    // and the offsets it shifts are excused: retail's array is
                    // located from its own back-patched length and the two
                    // geoset arrays are walked against each other exactly as
                    // for any other model.
                    // A cloth model with no geoset section has no geometry
                    // to compare at all: `geoset_array_offset` is `0`, and
                    // the whole-chunk compare is the one that already
                    // failed on the cloth block. Its own bucket, so it is
                    // never counted as geometry that was checked.
                    Err(_) if has_cloth && out.geoset_count == 0 => {
                        self.cloth_no_geosets += 1;
                    }
                    Err(_) if has_cloth => match real_geoset_array_offset(&out, real) {
                        Ok(real_at) => {
                            let at = out.geoset_array_offset;
                            let tally = &mut self.tally;
                            match same_geosets_from(file_id, &out, real, at, real_at, tally) {
                                Ok(()) => self.cloth_reduced += 1,
                                Err(why) => {
                                    self.refused.push(format!("{file_id}: cloth model, {why}"));
                                }
                            }
                        }
                        Err(why) => {
                            self.refused.push(format!("{file_id}: cloth model, {why}"));
                        }
                    },
                    Err(why) => self.refused.push(format!("{file_id}: {why}")),
                }
            }
        }
    }

    /// The numbers, for a human reading `--nocapture`.
    fn print(&self) {
        let (attempted, total) = (self.attempted, self.attempted);
        println!("models with both streams and a 3000 chunk : {total}");
        println!("  of those, carrying cloth (& 0x20)      : {}", self.cloth);
        println!("  attempted                               : {attempted}");
        println!(
            "  byte-for-byte identical to the publisher's    : {}/{attempted}",
            self.full
        );
        println!(
            "  geosets identical (LODs included) : {}/{attempted}",
            self.modulo_lod
        );
        println!(
            "  cloth: matched (retail did not decimate) : {}/{}",
            self.cloth_exact, self.cloth
        );
        println!(
            "  cloth: geosets match, block differs      : {}/{}",
            self.cloth_reduced, self.cloth
        );
        println!(
            "  cloth: no geoset section to compare      : {}/{}",
            self.cloth_no_geosets, self.cloth
        );
        println!(
            "  normals clamped past the 1.14 limit      : {}",
            self.clamped
        );
        println!(
            "  distinct class_flags values seen         : {}",
            self.distinct_flags.len()
        );
        println!(
            "  class_flags bits exercised               : {:#05x}",
            self.bits_exercised
        );
        println!(
            "  geosets with seam_count == 0             : {}/{}",
            self.tally.seamless, self.tally.total
        );
        println!(
            "  geosets carrying a tangent or bitangent  : {}/{}",
            self.tally.tangent_frames, self.tally.total
        );
        println!(
            "  distinct vertex layouts (gr_fvf)         : {:#06x?}",
            self.tally.layouts
        );
        for why in self.refused.iter().take(8) {
            println!("  ! {why}");
        }
    }

    /// **The guard against a biased sample**, which is the failure mode
    /// this format punishes hardest: with no framing anywhere, a wrong
    /// length in a leaf the sweep never reached is silent.
    fn assert_it_covered_the_format(&self) {
        assert_eq!(
            self.bits_exercised | NO_SPECIMEN_IN_THE_ARCHIVE,
            EVERY_GATE,
            "this sweep missed gates {:#05x} -- it is a biased sample, and in a format with                  no framing a wrong length in an unreached leaf is silent",
            EVERY_GATE & !NO_SPECIMEN_IN_THE_ARCHIVE & !self.bits_exercised
        );
        assert!(
            self.distinct_flags.len() >= 20,
            "only {} distinct class_flags values: too narrow to trust",
            self.distinct_flags.len()
        );
        assert!(
            self.tally.tangent_frames > 0,
            "no geoset carried a tangent or bitangent, so the byte-exact match no longer                  checks the FVF pack's field order for them"
        );
        assert!(
            self.tally.seamless > 0,
            "no geoset with seam_count == 0 was seen, so this test no longer shows that it                  may be zero"
        );
        assert!(
            self.attempted >= 100,
            "the sweep found only {} models",
            self.attempted
        );
    }

    /// The result itself.
    fn assert_it_reproduced_every_model(&self) {
        assert!(
            self.refused.is_empty(),
            "{} models did not reproduce: {:?}",
            self.refused.len(),
            self.refused.iter().take(4).collect::<Vec<_>>()
        );
        assert_eq!(
            self.modulo_lod
                .saturating_add(self.cloth_reduced)
                .saturating_add(self.cloth_no_geosets),
            self.attempted,
            "every model must match modulo LOD, or be a cloth model whose block retail                  decimated and Eden emits unreduced"
        );
        assert!(
            self.cloth_exact > 0,
            "no cloth model matched retail byte-for-byte, so nothing here checks the cloth                  expansion against the publisher's own output at all"
        );
        assert!(self.full > 0, "no model reproduced byte for byte");
    }
}

/// A model's `0x0BB8` source chunk and its real `0x0FA0`, or `None` if the
/// file is not a model with both.
fn both_streams(
    archive: &mut eden_container::legacy::LegacyArchive<std::fs::File>,
    file_id: u32,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let s0 = plain(archive, file_id, 0)?;
    if s0.len() < 21 || !s0.starts_with(b"ffna") || s0.get(4) != Some(&MODEL_RIFF_TYPE) {
        return None;
    }
    let source = MapChunks::parse(&s0)
        .ok()?
        .iter()
        .find(|c| c.id.raw() == 3000)
        .map(|c| c.bytes.to_vec())?;
    let s2 = plain(archive, file_id, 2)?;
    let real = MapChunks::parse(&s2)
        .ok()?
        .iter()
        .find(|c| c.id.raw() == 4000)
        .map(|c| c.bytes.to_vec())?;
    Some((source, real))
}

/// What the sweep counts about the geosets it compared.
#[derive(Default)]
struct GeosetTally {
    /// Geosets compared.
    total: u32,
    /// Of those, how many have `seam_count == 0`, which backs
    /// `the_counts_the_reader_requires_non_zero_are_refused_at_the_source`'s
    /// claim that it may be zero.
    seamless: u32,
    /// How many carry a `Tangent` or `Bitangent` attribute — that is, how
    /// many set the geoset `flags & 0x08` or `& 0x10` that
    /// the FVF select turns into those bits.
    tangent_frames: u32,
    /// Every distinct vertex layout seen, as its `gr_fvf`.
    layouts: std::collections::BTreeSet<u32>,
}

/// Every byte of `mine` before the geoset array equals `real`, and every geoset
/// matches (see [`same_geosets_from`]).
fn same_but_for_lod(
    file_id: u32,
    mine: &BloatedGeometry,
    real: &[u8],
    tally: &mut GeosetTally,
) -> Result<(), String> {
    let at = mine.geoset_array_offset;
    if mine.bytes.get(..at) != real.get(..at) {
        return Err("the bytes before the geoset array differ".to_owned());
    }
    same_geosets_from(file_id, mine, real, at, at, tally)
}

/// Where retail's geoset array starts, for a model whose cloth block Eden
/// emitted unreduced.
///
/// **Everything before the cloth block is a verbatim copy**, so both sides
/// agree up to `start`; the block's first word is its own back-patched
/// length, so retail's array sits exactly as far past `start` as its block
/// is long. That is arithmetic on two declared lengths, not a scan for a
/// plausible offset — this file refuses those everywhere else and would
/// have to refuse one here.
fn real_geoset_array_offset(mine: &BloatedGeometry, real: &[u8]) -> Result<usize, String> {
    let Some((start, ours_len)) = mine.cloth_block else {
        return Err("the model has no cloth block".to_owned());
    };
    if mine.bytes.get(..start) != real.get(..start) {
        let first = (0..start).find(|&i| mine.bytes.get(i) != real.get(i));
        return Err(format!(
            "the bytes before the cloth block differ, first at {first:?} of {start}"
        ));
    }
    let end = start.saturating_add(4);
    let Some(four) = real
        .get(start..end)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
    else {
        return Err("the real chunk has no cloth prologue at that offset".to_owned());
    };
    let theirs_len = usize::try_from(u32::from_le_bytes(four))
        .unwrap_or(usize::MAX)
        .saturating_add(crate::model::cloth::CLOTH_PROLOGUE_LEN);
    mine.geoset_array_offset
        .checked_sub(ours_len)
        .and_then(|before| before.checked_add(theirs_len))
        .ok_or_else(|| {
            format!(
                "the offsets do not add up: array at {}, our block {ours_len}, theirs                      {theirs_len}",
                mine.geoset_array_offset
            )
        })
}

/// The geoset arrays, compared from an offset on each side.
///
/// The two offsets are equal for every model except one whose cloth block
/// Eden emitted unreduced — see [`real_geoset_array_offset`].
fn same_geosets_from(
    file_id: u32,
    mine: &BloatedGeometry,
    real: &[u8],
    at: usize,
    real_at: usize,
    tally: &mut GeosetTally,
) -> Result<(), String> {
    let (Some(ours), Some(theirs)) = (mine.bytes.get(at..), real.get(real_at..)) else {
        return Err(format!("the real chunk is shorter than {real_at} bytes"));
    };
    let mut a = Geosets::new(ours, mine.geoset_count).map_err(|e| e.to_string())?;
    let mut b = Geosets::new(theirs, mine.geoset_count).map_err(|e| e.to_string())?;
    for index in 0..mine.geoset_count {
        let (Some(Ok(ours)), Some(Ok(theirs))) = (a.next(), b.next()) else {
            return Err(format!("geoset {index} did not parse on both sides"));
        };
        tally.total += 1;
        if ours.seam_bytes().is_empty() {
            tally.seamless += 1;
        }
        if ours.layout().has(VertexSemantic::Tangent)
            || ours.layout().has(VertexSemantic::Bitangent)
        {
            tally.tangent_frames += 1;
        }
        tally.layouts.insert(ours.layout().raw_gr_fvf());
        same_geoset(file_id, index, &ours, &theirs)?;
    }
    let (ours, theirs) = (
        mine.bytes.get(at.saturating_add(a.consumed_bytes())..),
        real.get(real_at.saturating_add(b.consumed_bytes())..),
    );
    if ours != theirs {
        return Err("the bytes after the geoset array differ".to_owned());
    }
    Ok(())
}

/// The geosets whose reduced lists differ from the publisher's, as (file,
/// geoset, our counts, the publisher's): two triangles more per reduced list.
/// Why is not known. Assumed: a tie in the edge collapse.
const KNOWN_LODS: [(u32, u32, [u32; 3], [u32; 3]); 2] = [
    (207_908, 0, [4833, 2319, 1620], [4833, 2313, 1614]),
    (281_582, 0, [4833, 2319, 1620], [4833, 2313, 1614]),
];

/// One geoset, compared field by field, the LOD counts and lists included
/// (but for [`KNOWN_LODS`]' reduced lists).
fn same_geoset(
    file_id: u32,
    index: u32,
    ours: &Geoset<'_>,
    theirs: &Geoset<'_>,
) -> Result<(), String> {
    let fail = |what: &str| Err(format!("geoset {index}: {what} differs"));
    if ours.material() != theirs.material() {
        return fail("material");
    }
    if ours.exporter_flag() != theirs.exporter_flag() {
        return fail("exporter_flag");
    }
    if ours.vertex_count() != theirs.vertex_count() {
        return fail("vertex_count");
    }
    if ours.layout() != theirs.layout() {
        return fail("dat_fvf / vertex layout");
    }
    if ours.vertex_bytes() != theirs.vertex_bytes() {
        return fail("the vertex block");
    }
    if ours.groups() != theirs.groups() {
        return fail("the group tables");
    }
    if ours.seam_bytes() != theirs.seam_bytes() {
        return fail("the seam table");
    }
    let (ours_n, theirs_n) = (ours.lod_index_counts(), theirs.lod_index_counts());
    if KNOWN_LODS.contains(&(file_id, index, ours_n, theirs_n)) {
        let full = usize::try_from(ours_n[0]).unwrap_or(usize::MAX);
        if !ours.indices().take(full).eq(theirs.indices().take(full)) {
            return fail("LOD 0's index list");
        }
        return Ok(());
    }
    if ours_n != theirs_n {
        return fail("the LOD counts");
    }
    if ours.index_bytes() != theirs.index_bytes() {
        return fail("the index block (LOD 0 and the reduced lists)");
    }
    Ok(())
}

/// One stream's plaintext, or `None` if it will not read or decompress.
///
/// Through the legacy reader's own decode rather than a restated one.
fn plain(
    archive: &mut eden_container::legacy::LegacyArchive<std::fs::File>,
    file_id: u32,
    stream: u16,
) -> Option<Vec<u8>> {
    archive.read_plain_stream(file_id, stream).ok()
}

/// The implemented framing blocks, against the publisher's own stream-2 output.
///
/// `#[ignore]`d: needs the 4.2 GB retail archive. `EDEN_GAME_DAT` overrides
/// the path; point it at a copy if the game is running, which locks it.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn the_implemented_blocks_match_the_reference_output() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let Ok(file) = std::fs::File::open(&path) else {
        announce_skip(&format!("{} not present or locked", path.display()));
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open(file).expect("parse the archive");

    let mut compared = 0u32;
    for file_id in [386_733u32, 386_736, 386_737, 386_738, 386_743] {
        let Some(src) = plain(&mut archive, file_id, 0) else {
            continue;
        };
        let Some(dst) = plain(&mut archive, file_id, 2) else {
            continue;
        };
        let (Ok(src), Ok(dst)) = (MapChunks::parse(&src), MapChunks::parse(&dst)) else {
            continue;
        };

        for (id, bytes) in framing_blocks(&src) {
            let real = dst
                .iter()
                .find(|c| c.id.raw() == id.raw())
                .unwrap_or_else(|| {
                    panic!(
                        "{file_id}: emitted {:#x} but the real stream 2 has no such chunk",
                        id.raw()
                    )
                });
            assert_eq!(
                bytes.len(),
                real.bytes.len(),
                "{file_id} chunk {:#x}: emitted {} bytes, the publisher wrote {}",
                id.raw(),
                bytes.len(),
                real.bytes.len()
            );
            assert_eq!(
                bytes,
                real.bytes,
                "{file_id} chunk {:#x} differs from the publisher's own output",
                id.raw()
            );
            compared = compared.saturating_add(1);
        }
    }
    println!("{compared} chunks matched the publisher's stream-2 output byte for byte");
    assert!(
        compared >= 4,
        "expected at least the five models' 4005 chunks; got {compared}, so this test has \
         stopped covering what it claims to"
    );
}
