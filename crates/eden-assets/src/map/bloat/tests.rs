#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "hand-built containers: every value is a small literal"
)]

use super::{
    BLOAT_STAGE, BloatLimits, BloatedMap, LocationsBloatError, MapBloatError, STRIP_STAGE,
    SightBloatError, chunk_id,
};
use crate::map::{ChunkId, MapChunks, write_container};

/// [`super::bloat_map`] with no prop models to serve.
fn bloat_map(stage1: &[u8], limits: &BloatLimits) -> Result<BloatedMap, MapBloatError> {
    super::bloat_map(stage1, &mut |_| None, limits)
}

/// A stage-1 map container of `(base, variant, payload)`.
fn strip(chunks: &[(u32, u8, Vec<u8>)]) -> Vec<u8> {
    let records: Vec<(ChunkId, &[u8])> = chunks
        .iter()
        .map(|(base, variant, bytes)| (chunk_id(*base, *variant, STRIP_STAGE), bytes.as_slice()))
        .collect();
    write_container(3, &records).expect("small")
}

/// `(base, variant, stage, payload)` of every chunk in a bloated container.
fn chunks_of(bytes: &[u8]) -> Vec<(u32, u8, u8, Vec<u8>)> {
    MapChunks::parse(bytes)
        .expect("parses")
        .iter()
        .map(|c| (c.id.base.id(), c.id.variant, c.id.stage, c.bytes.to_vec()))
        .collect()
}

/// A valid path table holding `names`.
fn path_table(signature: u32, names: &[&str]) -> Vec<u8> {
    let mut b = signature.to_le_bytes().to_vec();
    b.push(1);
    for name in names {
        for unit in name.encode_utf16().chain([0]) {
            b.extend_from_slice(&unit.to_le_bytes());
        }
    }
    b
}

/// A stage-1 locations chunk with one point list.
fn locations(points: &[([u8; 8], u8, u16)]) -> Vec<u8> {
    let mut b = 0x0909_23F8_u32.to_le_bytes().to_vec();
    b.extend_from_slice(&0_u32.to_le_bytes());
    b.push(1);
    b.extend_from_slice(&u16::try_from(points.len()).expect("few").to_le_bytes());
    for (xy, a, bb) in points {
        b.extend_from_slice(xy);
        b.push(*a);
        b.extend_from_slice(&bb.to_le_bytes());
    }
    b.push(0xFF);
    b
}

/// **A path table sits directly after its variant 0**, is re-emitted with
/// signature A (a signature-B table round-trips as A), and is written even
/// when its variant 0 is absent — beside an empty variant 0 for a
/// pass-through base. An invalid table is not emitted. A filtered base whose
/// variant 0 is absent gets zero bytes, as in the client: Sight's stub check
/// then fails the map. Fails on tables at the end, a table dropped with its
/// absent sibling, a signature copied through, or a Sight table alone passed or
/// dropped.
#[test]
fn path_tables_follow_their_variant_0() {
    let table = path_table(0x2993_9830, &["a.dat", "bb"]);
    assert_eq!(
        bloat_map(&strip(&[(17, 1, table.clone())]), &BloatLimits::default()).map(|_| ()),
        Err(MapBloatError::Sight(SightBloatError::Stub))
    );
    let input = vec![
        (9, 1, path_table(0x7698_1124, &["sky"])),
        (6, 1, table.clone()),
        (16, 1, vec![1, 2, 3]),
        (9, 0, vec![9]),
    ];
    let out = bloat_map(&strip(&input), &BloatLimits::default()).expect("bloats");
    let got: Vec<(u32, u8, Vec<u8>)> = chunks_of(&out.bytes)
        .into_iter()
        .map(|(base, variant, _, bytes)| (base, variant, bytes))
        .collect();
    assert_eq!(
        got,
        vec![
            (6, 0, Vec::new()),
            (6, 1, table.clone()),
            (9, 0, vec![9]),
            (9, 1, path_table(0x2993_9830, &["sky"])),
        ]
    );
    assert_eq!(out.missing, []);
}

/// **The path-table load rules**: a short header, another signature, another
/// version, no terminated string or an empty first string all load as an
/// empty table; bytes after the last terminated string are dropped on export.
/// Fails on a malformed table copied through, or trailing bytes kept.
#[test]
fn path_table_load_rules() {
    let export = super::export_path_table;
    assert_eq!(export(&[0x30, 0x98, 0x93, 0x29]), None);
    assert_eq!(export(&path_table(0x1234_5678, &["x"])), None);
    let mut version = path_table(0x2993_9830, &["x"]);
    version[4] = 2;
    assert_eq!(export(&version), None);
    assert_eq!(export(&path_table(0x2993_9830, &[])), None);
    assert_eq!(export(&path_table(0x2993_9830, &["", "x"])), None);
    let mut tail = path_table(0x2993_9830, &["x"]);
    tail.extend_from_slice(&[b'y', 0, 7]);
    assert_eq!(export(&tail), Some(path_table(0x2993_9830, &["x"])));
}

/// **One byte changed in a pass-through base changes exactly that chunk.**
/// Fails when a filter runs over a pass-through base.
#[test]
fn a_pass_through_byte_changes_only_its_chunk() {
    let input = |b: u8| {
        strip(&[
            (0, 0, vec![1, 2, 3]),
            (19, 0, vec![4, b, 6]),
            (21, 0, vec![7]),
        ])
    };
    let a = chunks_of(
        &bloat_map(&input(5), &BloatLimits::default())
            .expect("a")
            .bytes,
    );
    let b = chunks_of(
        &bloat_map(&input(99), &BloatLimits::default())
            .expect("b")
            .bytes,
    );
    let differ: Vec<u32> = a
        .iter()
        .zip(&b)
        .filter(|(x, y)| x != y)
        .map(|(x, _)| x.0)
        .collect();
    assert_eq!(differ, [19]);
}

/// **Only a stage-1 map is bloated**: another container type, a map already
/// at stage 2, and a truncated container are refused. Fails on a model or a
/// stage-2 map run through the filters, or a panic on truncation.
#[test]
fn only_a_strip_map_is_bloated() {
    let limits = BloatLimits::default();
    let one = |container: u8, stage: u8| {
        write_container(container, &[(chunk_id(0, 0, stage), &[1, 2][..])]).expect("small")
    };
    assert_eq!(
        bloat_map(&one(2, STRIP_STAGE), &limits),
        Err(MapBloatError::NotAMap { container_type: 2 })
    );
    assert_eq!(
        bloat_map(&one(3, BLOAT_STAGE), &limits),
        Err(MapBloatError::NotStrip)
    );
    let mut cut = one(3, STRIP_STAGE);
    cut.pop();
    assert!(matches!(
        bloat_map(&cut, &limits),
        Err(MapBloatError::Container(_))
    ));
    assert!(matches!(
        bloat_map(b"ffn", &limits),
        Err(MapBloatError::Container(_))
    ));
}

/// **Locations dequantise to the client's constants**: `b = 65535` →
/// `65534.0`, `a = 128` → `f32` π exactly (`π/128 × 128`), `x, y` copied by
/// bits; each list is `u16 count, 16 B per point`, then `FF, u32 0`.
/// Fails on constants written in decimal and rounded differently, the `a` and
/// `b` outputs swapped, or `x`/`y` passed through a float.
#[test]
fn locations_dequantise_to_the_clients_constants() {
    let nan = [0x01, 0x00, 0x80, 0x7F, 0x00, 0x00, 0x80, 0x3F]; // sNaN bits, 1.0
    let input = strip(&[(10, 0, locations(&[(nan, 128, 65535)]))]);
    let out = bloat_map(&input, &BloatLimits::default()).expect("bloats");
    let chunks = chunks_of(&out.bytes);
    let payload = &chunks[0].3;
    let mut want = 0x0909_23F8_u32.to_le_bytes().to_vec();
    want.extend_from_slice(&0_u32.to_le_bytes());
    want.push(1);
    want.extend_from_slice(&18_u32.to_le_bytes());
    want.extend_from_slice(&1_u16.to_le_bytes());
    want.extend_from_slice(&nan);
    want.extend_from_slice(&65534.0_f32.to_le_bytes());
    want.extend_from_slice(&std::f32::consts::PI.to_le_bytes());
    want.push(0xFF);
    want.extend_from_slice(&0_u32.to_le_bytes());
    assert_eq!(payload, &want);
}

/// **The locations refusals**: a tag in `2..=0xFE`, a point list cut short,
/// a missing terminator and a bad header each fail the whole map. Fails when a
/// stray tag is skipped, or a short list is read as far as it goes.
#[test]
fn locations_refusals_fail_the_map() {
    let limits = BloatLimits::default();
    let run = |bytes: Vec<u8>| bloat_map(&strip(&[(10, 0, bytes)]), &limits);
    let good = locations(&[([0; 8], 1, 2)]);
    let mut stray = good.clone();
    let end = stray.len() - 1;
    stray[end] = 2;
    assert_eq!(
        run(stray),
        Err(MapBloatError::Locations(LocationsBloatError::Tag {
            tag: 2
        }))
    );
    let mut cut = good.clone();
    cut.truncate(cut.len() - 3);
    assert_eq!(
        run(cut),
        Err(MapBloatError::Locations(LocationsBloatError::Truncated))
    );
    let mut open = good.clone();
    open.pop();
    assert_eq!(
        run(open),
        Err(MapBloatError::Locations(LocationsBloatError::Truncated))
    );
    let mut header = good;
    header[4] = 1;
    assert_eq!(
        run(header),
        Err(MapBloatError::Locations(LocationsBloatError::Header))
    );
}

/// **The terrain reads the rect `MapParameters` left**: without a
/// `MapParameters` chunk the rect is zero and the terrain's span assert
/// fails the map. A Sight that is not the exact 9-byte stub fails it too. Fails
/// on a terrain bloated against no rect, or a bad stub passed.
#[test]
fn the_terrain_needs_the_map_parameters_rect() {
    let terrain = {
        let mut b = 0x8782_1134_u32.to_le_bytes().to_vec();
        b.extend_from_slice(&[0x11, 0, 0x81, 0x60, 0, 0, 0, 0, 0, 0, 0]);
        b
    };
    let input = strip(&[(2, 0, terrain), (8, 0, vec![2]), (17, 0, vec![3])]);
    assert!(matches!(
        bloat_map(&input, &BloatLimits::default()),
        Err(MapBloatError::Terrain(
            super::TerrainBloatError::Rect { .. }
        ))
    ));
    assert_eq!(
        bloat_map(&strip(&[(17, 0, vec![3])]), &BloatLimits::default()).map(|_| ()),
        Err(MapBloatError::Sight(SightBloatError::Stub))
    );
}

/// The path filter runs: a malformed path chunk fails the map, and so does a
/// path with no terrain to flood.
#[test]
fn the_path_is_rebuilt_and_its_refusal_fails_the_map() {
    assert_eq!(
        bloat_map(&strip(&[(8, 0, vec![2])]), &BloatLimits::default()),
        Err(MapBloatError::Path(super::PathBloatError::Header))
    );
    let mut path = 0xEEFE_704C_u32.to_le_bytes().to_vec();
    path.extend_from_slice(&[12, 0, 0, 0, 0, 7, 1, 0, 0, 0, 0x80, 0x3f, 0, 0, 0x80, 0x3f]);
    path.extend_from_slice(&[14, 0, 0, 0, 0, 0, 0xFF]);
    assert_eq!(
        bloat_map(&strip(&[(8, 0, path)]), &BloatLimits::default()),
        Err(MapBloatError::Path(super::PathBloatError::Inputs))
    );
}

/// The path filter takes the level and the water bit from `MapParameters`'
/// flags: the one-block terrain floods differently with the water bit set.
/// Fails when the driver passes no flags.
#[test]
fn the_path_reads_the_map_parameters_flags() {
    let (terrain, rect) = super::terrain::tests::one_block_terrain();
    let mut path = 0xEEFE_704C_u32.to_le_bytes().to_vec();
    path.extend_from_slice(&[12, 0, 0, 0, 0, 7, 1, 0]);
    path.extend_from_slice(&(-1536.0_f32).to_le_bytes());
    path.extend_from_slice(&1536.0_f32.to_le_bytes());
    path.extend_from_slice(&[14, 0, 0, 0, 0, 0, 0xFF]);
    let map = |flags: u32| {
        let mut parameters = map_parameters(rect);
        parameters[21..25].copy_from_slice(&flags.to_le_bytes());
        strip(&[
            (12, 0, parameters),
            (4, 0, super::props::tests::minimal_props()),
            (2, 0, terrain.clone()),
            (8, 0, path.clone()),
        ])
    };
    let limits = BloatLimits::default();
    // Only the path chunk: `MapParameters` itself is copied verbatim.
    let path_of = |flags: u32| {
        bloat_map(&map(flags), &limits).map(|m| {
            chunks_of(&m.bytes)
                .into_iter()
                .find(|c| c.0 == 8)
                .map(|c| c.3)
        })
    };
    let wet = path_of(0x0100_0001);
    assert!(matches!(wet, Ok(Some(_))), "{wet:?}");
    assert_ne!(path_of(0x0100_0000), wet);
}

/// A stage-1 `MapParameters` payload (41 bytes) holding `rect`.
fn map_parameters(rect: crate::map::WorldRect) -> Vec<u8> {
    let mut b = 0x5943_EEEF_u32.to_le_bytes().to_vec();
    b.push(2);
    for v in [rect.min_x, rect.min_y, rect.max_x, rect.max_y] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&[0; 20]);
    b
}

/// **The output follows the client's list, not the file**: every handled base
/// in a scrambled stage-1 file comes out in the list order, the filtered ones
/// included (`MapParameters`, `Terrain`, `Collision`, `PathEngine`,
/// `Locations`, `Props`, `Zones`), every id at stage 2, pass-through payloads
/// byte-identical, unknown and unlisted bases dropped. Fails on two list
/// entries swapped (bases 2 and 7), output in file order, ids left at stage 1,
/// or an unlisted base (5, 11) copied.
#[test]
fn every_listed_base_follows_the_list_order() {
    const COPIED: [u32; 12] = [0, 6, 7, 9, 15, 16, 18, 19, 20, 21, 14, 22];
    let (terrain, rect) = super::terrain::tests::one_block_terrain();
    let mut input: Vec<(u32, u8, Vec<u8>)> = COPIED
        .iter()
        .chain(&[5, 11, 0x77])
        .map(|&base| (base, 0, vec![base as u8; 3]))
        .collect();
    input.push((12, 0, map_parameters(rect)));
    input.push((2, 0, terrain));
    input.push((10, 0, locations(&[])));
    input.push((4, 0, super::props::tests::minimal_props()));
    input.push((3, 0, super::zones::tests::minimal_zones()));
    input.reverse();
    input.swap(0, 7);
    input.swap(3, 12);
    let out = bloat_map(&strip(&input), &BloatLimits::default()).expect("bloats");
    let got: Vec<u32> = chunks_of(&out.bytes).iter().map(|c| c.0).collect();
    // The client's chunk list read independently of `CHUNK_ORDER`, less 8 and 17.
    assert_eq!(
        got,
        [0, 12, 4, 3, 14, 19, 2, 7, 6, 9, 10, 15, 16, 18, 20, 21, 22]
    );
    for (base, variant, stage, bytes) in chunks_of(&out.bytes) {
        assert_eq!((variant, stage), (0, BLOAT_STAGE), "base {base}");
        if COPIED.contains(&base) {
            assert_eq!(bytes, vec![base as u8; 3], "base {base}");
        }
    }
    assert_eq!(out.missing, []);
}
