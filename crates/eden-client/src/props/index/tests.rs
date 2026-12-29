//! The prop index: the placement read over a hand-built map container, its
//! refusals, the two queries, and a background build over a fixture source.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "fixture offsets"
)]

use std::sync::Arc;

use eden_assets::map::prop_lightmaps::{SECTION_END, SECTION_PROPS, SECTION_TAGS, VERSION_MIN};
use eden_assets::map::props::PROPS_MAGIC;
use eden_assets::map::{ChunkId, ChunkTag, write_container};

use super::{MapPlacement, MapPlacements, PropIndex, PropIndexBuild, read_map_placements};
use crate::geometry::tests::FakeSource;

const MAP_A: u32 = 1_000;
const MAP_B: u32 = 2_000;
const MISSING: u32 = 3_000;
const MODEL_X: u32 = 386_733;
const MODEL_Y: u32 = 10_682;

fn section(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A `Props` chunk placing one instance per `(filename index, x)` at
/// `(x, 2x, 3x)`, and a section 4 of `tags` (`tag`, `prop`).
fn props_chunk(placed: &[(u16, f32)], tags: &[(u16, u16)]) -> Vec<u8> {
    let mut array = u16::try_from(placed.len())
        .unwrap_or(0)
        .to_le_bytes()
        .to_vec();
    for &(name, x) in placed {
        array.extend_from_slice(&name.to_le_bytes());
        for v in [x, 2.0 * x, 3.0 * x, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0] {
            array.extend_from_slice(&v.to_le_bytes()); // position, A, B, scale, unknown
        }
        array.extend_from_slice(&[0, 0]); // flags, no footprint
    }
    let mut four = u16::try_from(tags.len())
        .unwrap_or(0)
        .to_le_bytes()
        .to_vec();
    for (tag, prop) in tags {
        four.extend_from_slice(&tag.to_le_bytes());
        four.extend_from_slice(&prop.to_le_bytes());
    }
    let mut out = PROPS_MAGIC.to_le_bytes().to_vec();
    out.push(VERSION_MIN);
    out.extend(section(SECTION_PROPS, &array));
    out.extend(section(SECTION_TAGS, &four));
    out.extend(section(SECTION_END, &[]));
    out
}

/// A path table naming `ids` (`id = n0 + n1 * 0xff00 - 0xff00ff`, inverted).
fn path_table(ids: &[u32]) -> Vec<u8> {
    let mut out = eden_assets::map::water_shore::PATH_TABLE_SIGNATURE_A
        .to_le_bytes()
        .to_vec();
    out.push(eden_assets::map::water_shore::PATH_TABLE_VERSION);
    for id in ids {
        let v = id + 0x00ff_00ff;
        let n1 = u16::try_from(v / 0xff00).unwrap_or(0);
        let n0 = u16::try_from(v - u32::from(n1) * 0xff00).unwrap_or(0);
        for unit in [n0, n1, 0] {
            out.extend_from_slice(&unit.to_le_bytes());
        }
    }
    out
}

fn props_id(variant: u8) -> ChunkId {
    ChunkId {
        base: ChunkTag::Props,
        variant,
        stage: 2,
    }
}

/// A map container with the instance array and, when `table` is given, the
/// path table.
fn map_file(props: &[u8], table: Option<&[u8]>) -> Vec<u8> {
    let mut chunks = vec![(props_id(0), props)];
    if let Some(table) = table {
        chunks.push((props_id(1), table));
    }
    write_container(3, &chunks).expect("the fixture fits")
}

/// Map A: X, Y, X, an entry past the table, X; prop 2 tagged twice, prop 9
/// (of 5) tagged. Map B: one Y.
fn source() -> FakeSource {
    let table = path_table(&[MODEL_X, MODEL_Y]);
    let a = props_chunk(
        &[(0, 1.0), (1, 2.0), (0, 3.0), (7, 4.0), (0, 5.0)],
        &[(0x40, 2), (0x41, 2), (0x50, 9)],
    );
    let b = props_chunk(&[(1, 8.0)], &[]);
    FakeSource::default()
        .with(MAP_A, map_file(&a, Some(&table)))
        .with(MAP_B, map_file(&b, Some(&table)))
}

fn placed(model: u32, instance: usize, x: f32, tag: Option<u16>) -> MapPlacement {
    MapPlacement {
        model,
        instance,
        position: [x, 2.0 * x, 3.0 * x],
        tag,
    }
}

/// Fails on the path table not applied (filename indices as models), an entry
/// past the table placed anyway or panicking, the tag taken from the first of
/// two records (the client keeps the last) or from a record past the array, the
/// list not sorted by model.
#[test]
fn a_map_s_placements_resolve_through_its_path_table_with_their_tags() {
    let read = read_map_placements(&source(), MAP_A).expect("the fixture reads");
    // Sorted by `(model, instance)`: `MODEL_Y` < `MODEL_X`.
    assert_eq!(
        read,
        MapPlacements {
            placements: vec![
                placed(MODEL_Y, 1, 2.0, None),
                placed(MODEL_X, 0, 1.0, None),
                placed(MODEL_X, 2, 3.0, Some(0x41)),
                placed(MODEL_X, 4, 5.0, None),
            ],
            unnamed: 1,
        }
    );
}

/// Fails on a malformed or missing map panicking, or reading as an empty map
/// rather than a reason.
#[test]
fn a_map_that_will_not_read_says_why() {
    let props = props_chunk(&[(0, 1.0)], &[]);
    let source = FakeSource::default()
        .with(1, map_file(&props, None))
        .with(2, vec![0_u8; 7])
        .with(
            3,
            map_file(&props[..props.len() / 2], Some(&path_table(&[MODEL_X]))),
        );
    assert_eq!(read_map_placements(&source, 1), Err("no props path table"));
    assert_eq!(read_map_placements(&source, 2), Err("not a map container"));
    assert_eq!(
        read_map_placements(&source, 3),
        Err("props would not decode")
    );
    assert_eq!(read_map_placements(&source, MISSING), Err("fetch failed"));
}

/// Fails on: `maps_with` counting every placement or the wrong model's, a map
/// without the model listed with 0, `instances` leaking a neighbour model's
/// rows; a failure kept after the same map later read.
#[test]
fn the_index_answers_which_maps_place_a_model_and_where() {
    let source = source();
    let mut index = PropIndex::default();
    index.insert(MAP_A, read_map_placements(&source, MAP_A));
    index.insert(MAP_B, read_map_placements(&source, MAP_B));
    index.insert(MISSING, read_map_placements(&source, MISSING));

    assert_eq!(index.maps_with(MODEL_X), [(MAP_A, 3)]);
    assert_eq!(index.maps_with(MODEL_Y), [(MAP_A, 1), (MAP_B, 1)]);
    assert!(index.maps_with(42).is_empty(), "no map places model 42");
    let instances: Vec<usize> = index
        .instances(MAP_A, MODEL_X)
        .iter()
        .map(|p| p.instance)
        .collect();
    assert_eq!(instances, [0, 2, 4]);
    assert_eq!(index.instances(MAP_B, MODEL_X), []);
    assert_eq!(index.instances(MISSING, MODEL_X), []);
    assert_eq!(index.failed(), [(MISSING, "fetch failed")]);
    assert_eq!(index.len(), 3);

    index.insert(MISSING, Ok(MapPlacements::default()));
    assert!(index.failed().is_empty(), "no map failed");
    assert_eq!(index.len(), 3);
}

/// Fails on the build never reaching `done`, a duplicate map counted twice in
/// `total`, a failed map not counted as read, the handle's queries missing the
/// workers' results.
#[test]
fn a_background_build_reads_every_asked_map_and_finishes() {
    let build = PropIndexBuild::start(Arc::new(source()), vec![MAP_A, MAP_B, MAP_A, MISSING]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !build.progress().done {
        assert!(
            std::time::Instant::now() < deadline,
            "the build never finished"
        );
        std::thread::yield_now();
    }
    let progress = build.progress();
    assert_eq!((progress.read, progress.total), (3, 3));
    assert_eq!(build.maps_with(MODEL_Y), [(MAP_A, 1), (MAP_B, 1)]);
    assert_eq!(
        build.instances(MAP_B, MODEL_Y),
        [placed(MODEL_Y, 0, 8.0, None)]
    );
    assert_eq!(build.failed(), [(MISSING, "fetch failed")]);
    assert_eq!(build.snapshot().len(), 3);
}

/// Fails on an empty map list leaving `done` false forever (a search over an
/// empty explorer would spin its progress line).
#[test]
fn an_empty_build_is_done_at_once_or_soon() {
    let build = PropIndexBuild::start(Arc::new(FakeSource::default()), Vec::new());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !build.progress().done {
        assert!(
            std::time::Instant::now() < deadline,
            "the build never finished"
        );
        std::thread::yield_now();
    }
    assert_eq!(build.progress().total, 0);
    assert!(build.snapshot().is_empty());
}
