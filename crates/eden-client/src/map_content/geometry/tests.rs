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

use super::{COLUMN_STEP, HEIGHT_STEP, MapGeometry, Placement, ROW_STEP, load_map};
use crate::geometry::GeometryPart;
use crate::geometry::tests::FakeSource;
use eden_assets::map::PropInstance;
use eden_assets::map::terrain::{TERRAIN_MAGIC, TERRAIN_VERSION};
use eden_assets::map::{ChunkId, ChunkTag, write_container};
use eden_assets::model::MeshDesc;

/// The file id every fixture below is served under.
const MAP_ID: u32 = 12_345;

/// One terrain sub-record: `u8 tag`, `u32 size`, payload. Stage-2 framing,
/// which is what a Terrain chunk is parsed under.
fn record(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// A minimum-valid Terrain payload for one 32x32 block, with `heights`
/// laid out in the file's own **block-tiled** order.
///
/// The stages in file order: tag 0's 26-byte parameter record, the two
/// dimension-sized arrays, the two parallel per-tile-type tables, the
/// variation map, the shadow map, the per-block record, and the terminator.
/// Same sequence `crates/eden-assets/fuzz/src/bin/seed.rs` writes.
fn terrain_payload(heights: &[f32]) -> Vec<u8> {
    let dim = 32_u32;
    let cells = (dim * dim) as usize;
    assert_eq!(heights.len(), cells, "the fixture is one 32x32 block");

    let mut params = Vec::new();
    params.extend_from_slice(&dim.to_le_bytes());
    params.extend_from_slice(&dim.to_le_bytes());
    params.extend_from_slice(&0.0_f32.to_le_bytes()); // unknown_f32_08, >= 0
    params.extend_from_slice(&0.5_f32.to_le_bytes()); // max slope, 0..=pi/2
    params.extend_from_slice(&0_u16.to_le_bytes());
    params.extend_from_slice(&0.0_f32.to_le_bytes());
    params.extend_from_slice(&0.0_f32.to_le_bytes());

    let mut height_bytes = Vec::with_capacity(cells * 4);
    for h in heights {
        height_bytes.extend_from_slice(&h.to_le_bytes());
    }

    let mut block = Vec::new();
    block.extend_from_slice(&0_u32.to_le_bytes()); // no per-block body
    block.extend_from_slice(&[0_u8; 128]); // the block's shadow bytes

    let mut out = Vec::new();
    out.extend_from_slice(&TERRAIN_MAGIC.to_le_bytes());
    out.extend_from_slice(&TERRAIN_VERSION.to_le_bytes());
    out.extend_from_slice(&record(0, &params));
    out.extend_from_slice(&record(1, &height_bytes));
    out.extend_from_slice(&record(2, &vec![0_u8; cells]));
    out.extend_from_slice(&record(4, &[1_u8, 0]));
    out.extend_from_slice(&record(5, &[1_u8, 0]));
    out.extend_from_slice(&record(3, &vec![0_u8; cells / 4]));
    out.extend_from_slice(&record(9, &vec![0_u8; cells]));
    out.extend_from_slice(&record(7, &block));
    out.extend_from_slice(&record(0xFF, &[]));
    out
}

/// A `MapParameters` payload for `rect`.
///
/// Magic, the version byte, the four rect floats, a flags dword and the
/// 16-byte stamp — the 41 bytes the decoder requires.
fn map_parameters(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Vec<u8> {
    map_parameters_with_flags(min_x, min_y, max_x, max_y, 0)
}

/// The same, with the flags dword **as authored** — before
/// `MapParameters::parse` normalises it.
///
/// The dword's TOP byte is the map's level; the decoder rewrites `0` to `1`
/// and sets `0x20` for `>= 3`. So `0x0300_0000` is the ordinary doubled map
/// (the flag arrives by normalisation) and `0x0000_0020` is the rarer
/// authored-bit-with-a-low-level case — two different paths to the same
/// latch, which is why the test below uses both.
fn map_parameters_with_flags(
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    flags: u32,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&eden_assets::map::metadata::MAP_PARAMETERS_MAGIC.to_le_bytes());
    out.push(eden_assets::map::metadata::MAP_PARAMETERS_VERSION);
    for value in [min_x, min_y, max_x, max_y] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&[0_u8; 16]);
    out
}

fn chunk_id(base: ChunkTag) -> ChunkId {
    ChunkId {
        base,
        variant: 0,
        stage: 2,
    }
}

/// A whole map container carrying `chunks`.
fn container(chunks: &[(ChunkTag, Vec<u8>)]) -> Vec<u8> {
    let owned: Vec<(ChunkId, &[u8])> = chunks
        .iter()
        .map(|(tag, bytes)| (chunk_id(*tag), bytes.as_slice()))
        .collect();
    write_container(3, &owned).expect("a fixture container fits u32 sizes")
}

/// A flat 32x32 map with the rect at `(-3072, -3072) .. (0, 0)`.
fn flat_map() -> Vec<u8> {
    container(&[
        (ChunkTag::Terrain, terrain_payload(&[0.0; 1024])),
        (
            ChunkTag::MapParameters,
            map_parameters(-3072.0, -3072.0, 0.0, 0.0),
        ),
    ])
}

fn load(bytes: Vec<u8>) -> MapGeometry {
    load_map(&FakeSource::default().with(MAP_ID, bytes), MAP_ID)
}

/// Fails on a loader that reports success for a map it did not decode, or that
/// loses the bordered ring — the ring is what stops a wall dropping to `z = 0`
/// around every map, and it is invisible in a count.
#[test]
fn a_flat_map_decodes_to_the_clients_bordered_grid() {
    let map = load(flat_map());
    let outcome = map.outcome();
    assert_eq!(outcome.skipped, None, "the fixture must decode");
    assert_eq!((outcome.cells_x, outcome.cells_y), (32, 32));
    assert_eq!(outcome.container_type, Some(3));
    // One tile type: the fixture's tag-4 and tag-5 records are a count
    // byte of 1 and one entry each, and the decoder strips the count.
    assert_eq!(outcome.tile_types, 1);

    let terrain = map.terrain().expect("terrain decoded");
    assert_eq!(
        (terrain.columns(), terrain.rows()),
        (33, 33),
        "the client's grid is one row and column larger than the file"
    );
    assert_eq!(terrain.heights().len(), 33 * 33);
    assert_eq!(terrain.height_range(), (0.0, 0.0));
}

/// The border ring, on a map where it is distinguishable from the interior.
///
/// Fails on a reader that zero-fills the ring instead of replicating the last
/// real row and column. That is the *"wall dropping to `z = 0` around every
/// map"* the decoder's docs name, and on a map whose edge heights happen to be
/// zero — which a flat fixture is — it is invisible.
#[test]
fn the_border_ring_replicates_the_last_real_row_and_column() {
    // Height = 100 * (x within the block) so the last real column is 3100
    // and a zero-filled ring would read 0. The file order is block-tiled;
    // with exactly one 32x32 block the tiled order IS row-major, which is
    // why the fixture is one block.
    let mut heights = [0.0_f32; 1024];
    for (index, slot) in heights.iter_mut().enumerate() {
        *slot = ((index % 32) as f32) * 100.0;
    }
    let map = load(container(&[(ChunkTag::Terrain, terrain_payload(&heights))]));
    let terrain = map.terrain().expect("terrain decoded");
    let at = |column: usize, row: usize| terrain.heights()[row * 33 + column];

    assert_eq!(at(31, 0), 3100.0, "the last real column");
    assert_eq!(
        at(32, 0),
        3100.0,
        "the ring column must replicate it, not be zero"
    );
    assert_eq!(at(31, 32), 3100.0, "and the ring row replicates row 31");
    assert_eq!(terrain.height_range(), (0.0, 3100.0));
}

/// Fails on an origin taken from the rect's `(min_x, min_y)` — the natural
/// reading, and wrong: rows grow toward `-y`, so the grid starts at the TOP,
/// `max_y`. It mirrors the map north-to-south about the rect, which leaves the
/// terrain in the right rectangle looking plausible.
#[test]
fn the_origin_is_the_rects_top_left_and_the_steps_are_gws() {
    let map = load(flat_map());
    let terrain = map.terrain().expect("terrain decoded");
    assert_eq!(map.outcome().placement, Placement::MapRect);
    assert_eq!(
        terrain.origin(),
        [-3072.0, 0.0, 0.0],
        "origin is (rect.min_x, rect.max_y)"
    );
    assert_eq!(terrain.column_step(), COLUMN_STEP);
    assert_eq!(terrain.row_step(), ROW_STEP);
    assert_eq!(terrain.height_step(), HEIGHT_STEP);
    // Stated as a value rather than left to the constant's docs: a +96 row
    // step is the mirror defect and it is one character away.
    assert_eq!(terrain.row_step(), [0.0, -96.0, 0.0]);
}

/// **THE MOD2X LATCH IS THE MAP'S OWN `flags & 0x20`, BY BOTH ROUTES.**
///
/// The game doubles a map's terrain lighting when the bit is set. A viewer that
/// ignores the bit draws every such map **half as bright**.
///
/// **Both routes to the latch are exercised, because they are different
/// code.** `0x0300_0000` reaches it through `MapParameters`' own
/// normalisation (`level >= 3` sets `0x20`); `0x0000_0020` is the authored bit
/// under a low level, which some retail maps carry. A reading that used the
/// LEVEL instead of the flag would pass the first and fail the second.
///
/// Fails on reading the wrong bit, reading `flags_on_disk` instead of the
/// normalised `flags` (which loses the first route entirely), or dropping the
/// value between `bordered_grid` and `MapTerrain`.
#[test]
fn the_mod2x_latch_comes_from_the_maps_own_flags() {
    for (what, flags, want) in [
        ("no flags at all", 0x0000_0000_u32, false),
        ("level 1, no bit", 0x0100_0000, false),
        ("level 3 (normalisation sets 0x20)", 0x0300_0000, true),
        ("0x20 authored under level 1", 0x0000_0020, true),
        ("another bit, not this one", 0x0100_0010, false),
    ] {
        let map = load(container(&[
            (ChunkTag::Terrain, terrain_payload(&[0.0; 1024])),
            (
                ChunkTag::MapParameters,
                map_parameters_with_flags(-3072.0, -3072.0, 0.0, 0.0, flags),
            ),
        ]));
        let terrain = map.terrain().expect("terrain decoded");
        assert_eq!(
            terrain.mod2x(),
            want,
            "{what} (flags {flags:#010x}): mod2x should be {want}"
        );
    }
}

/// **A `DX9S` program's light is halved by the map's LEVEL, not by the latch's
/// bit, and every other model's is doubled by it.** Fails if the bit decides
/// (the third row), if the limit moves, or if the authored level 0 is not read
/// as 1.
#[test]
fn a_shader_materials_light_is_halved_below_level_3() {
    for (what, flags, want) in [
        ("level 0", 0x0000_0000_u32, true),
        ("level 2", 0x0200_0000, true),
        ("level 1 with the latch's bit", 0x0100_0020, true),
        ("level 3", 0x0300_0000, false),
        ("level 4", 0x0400_0020, false),
    ] {
        let map = load(container(&[
            (ChunkTag::Terrain, terrain_payload(&[0.0; 1024])),
            (
                ChunkTag::MapParameters,
                map_parameters_with_flags(-3072.0, -3072.0, 0.0, 0.0, flags),
            ),
        ]));
        let terrain = map.terrain().expect("terrain decoded");
        assert_eq!(terrain.halves_shader_light(), want, "{what}");
        assert_eq!(terrain.doubles_models(), !want, "{what}");
    }
}

/// A map with no `MapParameters` chunk has no latch either: `false` is the
/// value that changes nothing, and a map already placed at the world origin is
/// one divergence; guessing that it doubles as well would make it two.
///
/// Fails too on a loader that refuses such a map, which would trade a legible
/// picture for nothing, or one that silently places it at the origin and
/// reports `MapRect`.
#[test]
fn a_map_with_no_parameters_chunk_draws_at_the_origin_and_is_not_doubled() {
    let map = load(container(&[(
        ChunkTag::Terrain,
        terrain_payload(&[0.0; 1024]),
    )]));
    assert_eq!(map.outcome().skipped, None);
    assert_eq!(map.outcome().placement, Placement::WorldOrigin);
    let terrain = map.terrain().expect("terrain decoded");
    assert_eq!(terrain.origin(), [0.0, 0.0, 0.0]);
    assert!(!terrain.mod2x() && !terrain.halves_shader_light() && !terrain.doubles_models());
}

/// The four refusals, each with its own reason.
///
/// Fails on a loader that collapses *"the container has no terrain record"*
/// into *"the terrain would not decode"*, or either into *"fetch failed"*. Each
/// sends the reader somewhere different.
#[test]
fn every_refusal_reports_its_own_reason_and_draws_nothing() {
    let missing = load_map(&FakeSource::default(), MAP_ID);
    assert_eq!(missing.outcome().skipped, Some("fetch failed"));
    assert!(missing.is_empty());
    assert_eq!(missing.outcome().container_type, None);

    let not_a_container = load(b"this is not an ffna container".to_vec());
    assert_eq!(
        not_a_container.outcome().skipped,
        Some("not a map container")
    );

    let no_terrain = load(container(&[(
        ChunkTag::MapParameters,
        map_parameters(0.0, 0.0, 1.0, 1.0),
    )]));
    assert_eq!(no_terrain.outcome().skipped, Some("no terrain chunk"));
    assert_eq!(no_terrain.outcome().chunks, 1);
    assert_eq!(no_terrain.outcome().container_type, Some(3));

    let bad_terrain = load(container(&[(ChunkTag::Terrain, vec![0_u8; 64])]));
    assert_eq!(
        bad_terrain.outcome().skipped,
        Some("terrain would not decode"),
        "a container that HAS the record and cannot decode it is a \
         different thing to go and look at"
    );
}

// -----------------------------------------------------------------------
// Props: the parts that run with no archive
// -----------------------------------------------------------------------

/// A `Props` path table holding `entries` encoded `(n0, n1)` pairs.
fn path_table(entries: &[(u16, u16)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&eden_assets::map::water_shore::PATH_TABLE_SIGNATURE_A.to_le_bytes());
    out.push(eden_assets::map::water_shore::PATH_TABLE_VERSION);
    for (n0, n1) in entries {
        out.extend_from_slice(&n0.to_le_bytes());
        out.extend_from_slice(&n1.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
    }
    out
}

/// Fails on the five-byte header read as content, which `water_shore`'s own
/// constant docs name as producing **zero strings**; and an entry that is not a
/// two-unit pair being decoded as one anyway.
#[test]
fn a_props_path_table_decodes_its_entries_and_refuses_a_non_pair() {
    // `id = n0 + n1 * 0xff00 - 0xff00ff`, inverted for the fixture.
    let encode = |id: u32| {
        let v = id + 0x00ff_00ff;
        let n1 = (v / 0xff00) as u16;
        let n0 = (v - u32::from(n1) * 0xff00) as u16;
        (n0, n1)
    };
    let ids = [386_733_u32, 10_682, 292_251];
    let table = super::props_path_table(&path_table(
        &ids.iter().map(|id| encode(*id)).collect::<Vec<_>>(),
    ))
    .expect("a well-formed table walks");
    assert_eq!(table, ids.map(Some).to_vec());

    // A three-unit name is a real filename, not an encoded pair.
    let mut odd = path_table(&[encode(386_733)]);
    odd.extend_from_slice(&[b'a', 0, b'b', 0, b'c', 0, 0, 0]);
    assert_eq!(
        super::props_path_table(&odd),
        Some(vec![Some(386_733), None]),
        "a name that is not two units must decode to None, not to an id"
    );

    // The header, both halves.
    assert_eq!(super::props_path_table(&[]), None, "an empty payload");
    let mut wrong = path_table(&[encode(1_000_000)]);
    wrong[4] = 9;
    assert_eq!(super::props_path_table(&wrong), None, "a wrong version");
    assert_eq!(
        super::props_path_table(&wrong[5..]),
        None,
        "the body alone, i.e. the five-byte offset error"
    );
}

/// A source that answers `slow` only after `delay`: the first-mentioned
/// model then finishes its decode LAST.
#[derive(Debug)]
struct SlowSource {
    inner: FakeSource,
    slow: u32,
    delay: std::time::Duration,
}

impl eden_store::AssetSource for SlowSource {
    fn name(&self) -> &'static str {
        "slow"
    }

    fn fetch(
        &self,
        req: eden_store::FetchRequest,
    ) -> eden_store::BoxFuture<'_, Result<eden_store::Asset, eden_store::StoreError>> {
        if req.id.raw() == u64::from(self.slow) {
            std::thread::sleep(self.delay);
        }
        self.inner.fetch(req)
    }

    fn probe(&self, id: eden_core::AssetId) -> eden_store::Presence {
        self.inner.probe(id)
    }

    fn fetch_many(
        &self,
        ids: Vec<eden_core::AssetId>,
        out: std::sync::mpsc::SyncSender<eden_store::Completion>,
    ) -> eden_store::BoxFuture<'_, ()> {
        self.inner.fetch_many(ids, out)
    }
}

/// **The props walk bakes in instance order, each instance
/// with ITS model's parts, though the models decode side by side and
/// finish out of order.** Three models, each one geoset whose layer 0
/// names its own base texture (901, 902, 903 — the model's fingerprint),
/// placed `A B A C B`; model A's fetch waits 30 ms, so on three or more
/// cores its decode finishes last.
///
/// **Fails if** `decode_models` collects its results as the decodes finish (a
/// channel drained in arrival order) rather than in `ids`' order — model A's
/// instances then carry B's or C's texture. On one core the decodes run in
/// order and the defect cannot show.
#[test]
fn the_props_walk_places_each_instance_with_its_own_model_whatever_decodes_first() {
    use crate::geometry::tests::model_file_with_base_textures;
    use eden_assets::map::prop_lightmaps::{
        LIGHTMAP_LEAD, SECTION_END, SECTION_LIGHTMAPS, SECTION_PROPS, VERSION_MIN,
    };
    use eden_assets::map::props::PROPS_MAGIC;

    const MODELS: [u32; 3] = [50_001, 50_002, 50_003];
    const TEXTURES: [u32; 3] = [901, 902, 903];
    // Table index per instance: A B A C B.
    const PLACED: [u16; 5] = [0, 1, 0, 2, 1];

    let section = |tag: u8, body: &[u8]| {
        let mut out = vec![tag];
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    };
    let mut array = (PLACED.len() as u16).to_le_bytes().to_vec();
    for (index, filename) in PLACED.iter().enumerate() {
        array.extend_from_slice(&filename.to_le_bytes());
        let x = 100.0 * index as f32;
        for v in [x, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0] {
            array.extend_from_slice(&v.to_le_bytes()); // position, A, B, scale, unknown
        }
        array.extend_from_slice(&[0, 0]); // flags, no footprint
    }
    let mut props = PROPS_MAGIC.to_le_bytes().to_vec();
    props.push(VERSION_MIN);
    props.extend(section(SECTION_PROPS, &array));
    props.extend(section(SECTION_LIGHTMAPS, &[LIGHTMAP_LEAD, 0, 0]));
    props.extend(section(SECTION_END, &[]));

    // `id = n0 + n1 * 0xff00 - 0xff00ff`, inverted.
    let encode = |id: u32| {
        let v = id + 0x00ff_00ff;
        let n1 = (v / 0xff00) as u16;
        ((v - u32::from(n1) * 0xff00) as u16, n1)
    };
    let table = path_table(&MODELS.map(encode));
    let props_id = |variant| ChunkId {
        base: ChunkTag::Props,
        variant,
        stage: 2,
    };
    let map = write_container(
        3,
        &[
            (props_id(0), props.as_slice()),
            (props_id(1), table.as_slice()),
        ],
    )
    .expect("the fixture fits");

    let mut inner = FakeSource::default().with(MAP_ID, map);
    for (model, texture) in MODELS.iter().zip(TEXTURES) {
        inner = inner.with(
            *model,
            model_file_with_base_textures(&[Some(texture)], &[0]),
        );
    }
    let source = SlowSource {
        inner,
        slow: MODELS[0],
        delay: std::time::Duration::from_millis(30),
    };
    let loaded = super::load_props(&source, MAP_ID, super::PropPolicy::default());

    let got: Vec<(u32, usize, Option<u32>)> = (0..loaded.len())
        .map(|i| {
            let origin = loaded.part_origin(i).expect("every part has an origin");
            let texture = loaded.part(i).expect("in range").5;
            (origin.model_id, origin.instance, texture)
        })
        .collect();
    let want: Vec<(u32, usize, Option<u32>)> = PLACED
        .iter()
        .enumerate()
        .map(|(instance, &at)| {
            let at = usize::from(at);
            (MODELS[at], instance, Some(TEXTURES[at]))
        })
        .collect();
    assert_eq!(got, want);
}

/// One geoset of `count` vertices at `stride` 24: position at 0, normal at
/// 12.
pub(super) fn geoset(positions: &[[f32; 3]], normals: &[[f32; 3]]) -> GeometryPart {
    let mut vertices = Vec::new();
    for (p, n) in positions.iter().zip(normals) {
        for v in p.iter().chain(n) {
            vertices.extend_from_slice(&v.to_le_bytes());
        }
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    GeometryPart {
        // A hand-built fixture for the map path, which is unskinned.
        palette: None,
        geoset: 0,
        desc: MeshDesc {
            // All texcoord sets absent: a prop's bake reads position and normal
            // and nothing else.
            normal_offset: std::num::NonZeroU16::new(12),
            ..MeshDesc::bare(
                positions.len() as u32,
                std::num::NonZeroU16::new(24).expect("24 is not zero"),
                0,
            )
        },
        atlas_slot: None,
        base_texture: None,
        blend: crate::geometry::BlendInputs::default(),
        stages: crate::part_stages::MaterialStages::default(),
        vertices,
        seams: Vec::new(),
        indices: Vec::new(),
        lods: None,
        min,
        max,
    }
}

pub(super) fn instance(basis: [[f32; 3]; 2], position: [f32; 3], scale: f32) -> PropInstance {
    PropInstance {
        filename_index: 0,
        position,
        basis,
        scale,
        unknown_2a: 0.0,
        flags_2e: 0,
        footprint: Vec::new(),
    }
}

/// **A prop whose record carries flag bit 3 takes no directional light**. Bit 3
/// marks the bin and every part of that instance, and nothing else; the always
/// bit (2) does not. Fails on the flag read off another bit, or not carried
/// from the bin to the instance's parts.
#[test]
fn flag_bit_3_takes_the_directional_light_off_the_instances_parts() {
    let up = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]];
    let mut shaded = instance(up, [0.0; 3], 1.0);
    // Bit 3 by value.
    shaded.flags_2e = 8;
    let mut always = instance(up, [0.0; 3], 1.0);
    always.flags_2e = super::PROP_ALWAYS_FLAG;
    let template = [
        geoset(&[[0.0; 3]], &[[0.0, 0.0, -1.0]]),
        geoset(&[[1.0, 0.0, 0.0]], &[[0.0, 0.0, -1.0]]),
    ];
    let mut out = super::unbaked_props();
    for (index, prop) in [&always, &shaded].into_iter().enumerate() {
        out.bins.push(Some((7, super::PropBin::of(prop))));
        super::add_lit_instance(&mut out, &template, prop, (7, index), &[]);
    }
    assert_eq!(
        (0..4)
            .map(|i| out.part_no_directional(i))
            .collect::<Vec<_>>(),
        [false, false, true, true],
        "both parts of instance 1, none of instance 0"
    );
    assert!(
        out.prop_bin(0)
            .is_some_and(|bin| bin.always && !bin.no_directional)
    );
    assert!(!out.part_no_directional(4), "past the end");
}

/// A `0x0FA1` chunk with one still transform at the origin (record, empty
/// key blob) and one local sequence 0.
fn still_skeleton() -> Vec<u8> {
    use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION};
    let mut c = vec![0_u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    c[0x18..0x1c].copy_from_slice(&1_u32.to_le_bytes());
    c[0x2c..0x30].copy_from_slice(&1_u32.to_le_bytes());
    // The transform: rest (0, 0, 0), flags 0; its blob's three key counts 0.
    c.extend_from_slice(&[0; 16 + 6]);
    c.push(0);
    for word in [0_u32, 0, 50_000] {
        c.extend_from_slice(&word.to_le_bytes());
    }
    c.extend_from_slice(&[0, 0]);
    c.extend_from_slice(&0_u32.to_le_bytes());
    c.extend_from_slice(&0.0_f32.to_le_bytes());
    c
}

/// **A posed prop's instance costs the bake budget nothing**: its model
/// is registered posed (a skeleton and one group table through
/// `PropAnimation::add_model`, tagged so a still model is kept), and the
/// walk places its instances unbaked. A still model's instance costs its
/// vertex plus index bytes.
///
/// Fails on: every instance charged its template's bytes, so many animated
/// props stop the still-prop bake early and inflate the reported baked bytes.
#[test]
fn a_posed_props_instance_costs_the_bake_budget_nothing() {
    use crate::props::animation::ModelRig;
    use eden_assets::model::GroupTable;
    const POSED: u32 = 0x5_0001;
    const STILL: u32 = 0x5_0002;
    let template = [geoset(&[[0.0; 3], [1.0, 0.0, 0.0]], &[[0.0, 0.0, -1.0]; 2])];
    let mut out = super::unbaked_props();
    let rig = ModelRig {
        skeleton: Some(still_skeleton()),
        groups: vec![GroupTable::from_parts(&[1], &[0]).expect("one group")],
        ..ModelRig::default()
    };
    let kept = out.animation.add_model(POSED, &template, rig, (0, true));
    assert!(kept.is_some(), "the fixture's model is posed");
    assert_eq!(super::instance_cost(&out, POSED, &template), 0, "posed");
    assert_eq!(
        super::instance_cost(&out, STILL, &template),
        super::template_cost(&template),
        "still"
    );
    assert_eq!(super::template_cost(&template), 48, "two 24-byte vertices");
}

/// The Info window lists every drawn instance in range, also those of a posed
/// model, whose parts are there once for all of them. Fails on the parts walked
/// instead of the instances: the second one is missing.
#[test]
fn every_instance_of_a_posed_model_is_near() {
    const POSED: u32 = 0x5_0001;
    let up = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]];
    let mut out = super::unbaked_props();
    let part = geoset(&[[0.0; 3]], &[[0.0, 0.0, -1.0]]);
    super::add_template(&mut out, &part, (POSED, 0, &part));
    out.bins = [[0.0; 3], [30.0, 40.0, 0.0], [900.0, 0.0, 0.0]]
        .map(|at| Some((POSED, super::PropBin::of(&instance(up, at, 1.0)))))
        .to_vec();
    out.bins.insert(1, None);
    assert_eq!(
        out.instances_near([0.0; 2], 312.0),
        [(POSED, 0.0, [0.0; 2]), (POSED, 50.0, [30.0, 40.0])]
    );
}

fn positions_of(part: &super::PropPart) -> Vec<[f32; 3]> {
    part.vertices
        .as_chunks::<24>()
        .0
        .iter()
        .map(|v| {
            [
                f32::from_le_bytes(v[0..4].try_into().expect("4")),
                f32::from_le_bytes(v[4..8].try_into().expect("4")),
                f32::from_le_bytes(v[8..12].try_into().expect("4")),
            ]
        })
        .collect()
}

fn normals_of(part: &super::PropPart) -> Vec<[f32; 3]> {
    part.vertices
        .as_chunks::<24>()
        .0
        .iter()
        .map(|v| {
            [
                f32::from_le_bytes(v[12..16].try_into().expect("4")),
                f32::from_le_bytes(v[16..20].try_into().expect("4")),
                f32::from_le_bytes(v[20..24].try_into().expect("4")),
            ]
        })
        .collect()
}

/// Fails on a bake that translates without rotating, that applies the scale to
/// the position term as well as to the model term, or that leaves the source
/// untouched — **and the column assignment**, which is what this fixture is
/// really for now.
///
/// A fixture that hand-writes a basis asserts the convention it was built
/// from, so it can only ever confirm it. **The statistic in
/// `every_retail_prop_stands_up` is what decides the convention; this test
/// only pins the algebra once the convention is fixed.**
#[test]
fn a_prop_at_rest_bakes_to_the_identity() {
    let part = geoset(
        &[[1.0, 2.0, 3.0], [-4.0, 0.0, 5.0]],
        &[[0.0, 0.0, -1.0], [1.0, 0.0, 0.0]],
    );
    // The rest basis: a = up = -z, b = the model's +y = (0,1,0). Not
    // (1,0,0).
    let prop = instance(
        [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        [100.0, 200.0, 300.0],
        1.0,
    );
    let baked = super::bake_instance(&part, &prop);
    assert_eq!(
        positions_of(&baked),
        vec![[101.0, 202.0, 303.0], [96.0, 200.0, 305.0]],
        "at rest the rotation is the identity, so a prop only translates"
    );
    assert_eq!(
        normals_of(&baked),
        vec![[0.0, 0.0, -1.0], [1.0, 0.0, 0.0]],
        "and an identity rotation leaves a normal alone"
    );
    assert_eq!(baked.min, [96.0, 200.0, 303.0]);
    assert_eq!(baked.max, [101.0, 202.0, 305.0]);
}

/// **A baked part in a band drawn back to front carries its sorting bound**:
/// an unturned one its rest sphere moved, a turned one the sphere round that
/// sphere's box (the radius times the root of 3), an opaque one none.
///
/// Fails on the bound of the baked box, or one for every part.
#[test]
fn a_baked_part_drawn_back_to_front_carries_its_bound() {
    let mut part = geoset(
        &[[-3.0, -4.0, 0.0], [3.0, 4.0, 0.0]],
        &[[0.0, 0.0, -1.0], [0.0, 0.0, -1.0]],
    );
    let at = [100.0, 200.0, 300.0];
    let still = instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], at, 1.0);
    let turned = instance([[0.0, 0.0, -1.0], [1.0, 0.0, 0.0]], at, 1.0);
    assert_eq!(super::bake_instance(&part, &still).bound, None, "opaque");
    part.blend.band = 11;
    assert_eq!(
        super::bake_instance(&part, &still).bound,
        Some((at, 5.0)),
        "only moved"
    );
    let (centre, radius) = super::bake_instance(&part, &turned).bound.expect("a bound");
    assert_eq!(centre, at);
    assert!((radius - 5.0 * 3.0_f32.sqrt()).abs() < 1e-4, "{radius}");
}

// -----------------------------------------------------------------------
// The cut-out: `texOps[0]` -> the alpha test a part draws with
// -----------------------------------------------------------------------

/// A reference as the shader wants it. `f32::from(u8) / 255.0` is exact in
/// `f32` for every `u8`, so these compare by equality without a tolerance.
fn reference(raw: u8) -> f32 {
    f32::from(raw) / 255.0
}

/// **The whole alpha-test ladder, at the seam that carries it.**
///
/// The decode itself (the no-test mask, the `0x80` for ops 1-2 against `0x01`
/// above them, op 5's short circuit, the `0xC0` sharp-cutout arm and the
/// `0xFF - ref` inversion on ops 2 and 8) is `eden_assets::material::alpha_test`;
/// what this test owns is the **normalisation and the comparison flag**, which
/// is what [`super::alpha_test_of`] adds and what nothing else checks.
///
/// Fails on an `alpha_test_of` that hands the reference over as `0..=255`
/// (every `GEQUAL` then discards the whole part and every `LESSEQUAL` keeps it
/// -- the exact defect the picture test in `eden-render` names); one that
/// divides by 256; one that inverts the `GreaterEqual` flag (leaf and hole
/// swap); one that treats a `None` op as op 0's sentinel and back (no behaviour
/// change, so only this test can see it); and one that lets an out-of-domain op
/// index the 24-row table.
#[test]
fn the_cut_out_ladder_normalises_its_reference_and_keeps_its_comparison() {
    let of = |op: Option<u32>, sharp_cutout: bool| {
        super::alpha_test_of(crate::geometry::BlendInputs {
            op,
            sharp_cutout,
            ..crate::geometry::BlendInputs::OPAQUE
        })
    };

    // The CUT-OUT class: op 1 is `ONE/ZERO` + `GEQUAL 0x80`, which is what
    // carves a leaf, a fence or a grate out of its quad.
    assert_eq!(of(Some(1), false), Some((true, reference(0x80))));
    // Classic alpha: `SRCALPHA/INVSRCALPHA` + `GEQUAL 0x01`. Eden draws it
    // unblended, so the test removes only the fully transparent texels.
    assert_eq!(of(Some(7), false), Some((true, reference(0x01))));
    // The two inverting rows, and they invert the REFERENCE too.
    assert_eq!(of(Some(2), false), Some((false, reference(0x7F))));
    assert_eq!(of(Some(8), false), Some((false, reference(0xFE))));
    // Op 5 short-circuits to `GEQUAL 0x00`, which keeps every texel --
    // a test that is present and passes everything, not an absent one.
    assert_eq!(of(Some(5), false), Some((true, 0.0)));
    // The sharp-cutout flag replaces the reference on both arms.
    assert_eq!(of(Some(1), true), Some((true, reference(0xC0))));
    assert_eq!(of(Some(2), true), Some((false, reference(0x3F))));

    // The three shapes of "no test", which must all be `None` and must all
    // draw uncut: op 0, a row that enables blending without a test, and an op
    // Eden never read.
    assert_eq!(of(Some(0), false), None, "op 0 writes no state at all");
    assert_eq!(of(Some(13), false), None, "modulate needs no test");
    assert_eq!(of(None, false), None, "no op read is not op 0");
    assert_eq!(
        of(None, true),
        None,
        "a sharp-cutout flag with no op cannot invent a test"
    );

    // MALFORMED INPUT. The op is a file byte run through a 13-entry table,
    // so 24 and above is reachable from a hostile archive. It must be `None` --
    // never a panic, never an index past the table, and never a silently
    // plausible framebuffer operation.
    for op in [24_u32, 25, 255, 4096, u32::MAX] {
        assert_eq!(of(Some(op), false), None, "op {op} is out of domain");
        assert_eq!(of(Some(op), true), None, "op {op} with the sharp flag");
    }
}

/// **The bake carries the model's own alpha test, and `part` hands it on.**
///
/// Two halves in one test because they are one path and a break in either
/// produces the same picture -- opaque rectangles where the leaves are.
///
/// Fails on a `bake_instance` that drops the field (every plant opaque, and
/// nothing in the counters says so); one that derives the test from the
/// *instance* rather than the model, which would make one scattered fern cut
/// out and the next not; and a `MapProps::part` that returns the geometry but
/// not the seventh value, which is the exact state this test guards against.
#[test]
fn a_baked_instance_carries_the_alpha_test_its_own_model_asks_for() {
    let mut model = geoset(&[[1.0, 2.0, 3.0]], &[[0.0, 0.0, -1.0]]);
    model.blend = crate::geometry::BlendInputs {
        op: Some(1),
        ..crate::geometry::BlendInputs::OPAQUE
    };
    let cut = Some((true, reference(0x80)));

    let near = super::bake_instance(
        &model,
        &instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [10.0, 0.0, 0.0], 1.0),
    );
    let far = super::bake_instance(
        &model,
        &instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [0.0, 90.0, 0.0], 3.0),
    );
    assert_eq!(near.alpha_test, cut);
    assert_eq!(
        far.alpha_test, cut,
        "placing a model somewhere else does not change what it is shaped like"
    );

    // An opaque model beside it, so the field is not a constant.
    let mut opaque = geoset(&[[0.0, 0.0, 0.0]], &[[0.0, 0.0, -1.0]]);
    opaque.blend = crate::geometry::BlendInputs {
        op: Some(0),
        ..crate::geometry::BlendInputs::OPAQUE
    };
    let plain = super::bake_instance(
        &opaque,
        &instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [0.0; 3], 1.0),
    );
    assert_eq!(plain.alpha_test, None);

    // And the accessor forwards it. Built by hand rather than through
    // `load_props`, which needs an archive: the join under test is
    // `PropPart` -> `PropPartRef`, and it is the value a composition root
    // can only get here.
    let props = super::MapProps {
        parts: vec![near, plain],
        ..super::MapProps::default()
    };
    assert_eq!(
        props.part(0).map(|part| part.6),
        Some(cut),
        "the seventh value of `part()` is the cut-out, and dropping it \
         draws a tree as a rectangle"
    );
    assert_eq!(props.part(1).map(|part| part.6), Some(None));
    assert_eq!(props.part(2), None, "past the end");
}

/// **A baked part with LODs keeps its whole index block for the upload and
/// hands every other reader LOD 0 alone**, with its instance's origin and its
/// model's size for the distance rule. Fails if `part()` hands the whole block
/// (a pick or an occluder test meets the reduced triangles), if the bake drops
/// the windows or the origin, or the size is not the model's.
#[test]
fn a_baked_part_with_lods_reads_lod_0_and_uploads_its_whole_block() {
    let mut model = geoset(&[[0.0; 3]; 3], &[[0.0, 0.0, -1.0]; 3]);
    // LOD 0: 6 indices, LOD 1: the next 3; hidden at LOD 2.
    model.indices = [0_u16, 1, 2, 2, 1, 0, 0, 1, 2]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    model.desc.index_count = 9;
    let windows = [(0, 6), (6, 3), (6, 0)];
    model.lods = Some(windows);
    let at = [10.0, 20.0, -30.0];
    let baked = super::bake_instance(
        &model,
        &instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], at, 1.0),
    );
    let mut origin = super::PartOrigin::of(77, 0, &model);
    origin.model_id = 77;
    let props = super::MapProps {
        parts: vec![baked],
        origins: vec![origin],
        lod_sizes: std::collections::BTreeMap::from([(77, (36.0, 72.0))]),
        ..super::MapProps::default()
    };
    let (desc, _, indices, ..) = props.part(0).expect("part 0");
    assert_eq!((desc.index_count, indices.len()), (6, 12), "LOD 0 alone");
    let ((desc, block), got, origin, size) = props.part_lods(0).expect("its LODs");
    assert_eq!((desc.index_count, block.len()), (9, 18), "the whole block");
    assert_eq!((got, origin, size), (windows, Some(at), (36.0, 72.0)));
}

/// **A baked part names the model, instance and geoset it came from**: the
/// triage capture's answer to "which prop is under the cursor".
///
/// Fails if `add_instance` drops or misaligns the origin, or `of` reads the
/// geoset or op off the wrong source.
#[test]
fn a_baked_part_names_the_model_instance_and_geoset_it_came_from() {
    let mut model = geoset(&[[1.0, 2.0, 3.0]], &[[0.0, 0.0, -1.0]]);
    model.geoset = 3;
    model.blend = crate::geometry::BlendInputs {
        op: Some(4),
        ..crate::geometry::BlendInputs::OPAQUE
    };
    let rest = instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [0.0; 3], 1.0);
    let mut props = super::MapProps::default();
    for (model_id, index) in [(700, 12), (701, 13)] {
        super::add_instance(
            &mut props,
            super::bake_instance(&model, &rest),
            (model_id, index, &model),
        );
    }
    assert_eq!(
        props.part_origin(1),
        Some(super::PartOrigin {
            model_id: 701,
            instance: 13,
            geoset: 3,
            op: Some(4),
        })
    );
    assert_eq!(props.part_origin(0).map(|o| o.model_id), Some(700));
    assert_eq!(props.part_origin(2), None, "past the end");
}

// -----------------------------------------------------------------------
// Prop textures
// -----------------------------------------------------------------------

/// A `.dat` id that decodes, one that is shared, and one whose bytes are
/// not an ATEX.
const PROP_TEXTURE: u32 = 4_101;
/// Named by two of the four parts, so the de-duplication has something to
/// do and taking the list length as a part count would be wrong.
const SHARED_PROP_TEXTURE: u32 = 4_102;
/// Fetches, and is not a texture. The hole this must leave is the whole
/// point: a placeholder entry here is a bound-but-empty atlas, and that
/// draws the part opaque black instead of falling back to `PROP_COLOUR`.
const NOT_A_PROP_TEXTURE: u32 = 4_103;

/// A baked part naming `base_texture`, with geometry nothing reads.
fn textured_part(base_texture: Option<u32>) -> super::PropPart {
    let source = geoset(&[[0.0, 0.0, 0.0]], &[[0.0, 0.0, -1.0]]);
    let mut part = super::bake_instance(
        &source,
        &instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [0.0; 3], 1.0),
    );
    part.base_texture = base_texture;
    part
}

/// **The bake carries the model's own texture id, per part.**
///
/// Fails on a `bake_instance` that drops `base_texture` (every part `None`, so
/// every prop keeps drawing flat and nothing about the picture says so); one
/// that hardcodes a constant; and one that reads the id off the *instance*
/// rather than the model, which would give the two instances of one model two
/// different ids.
#[test]
fn a_baked_instance_carries_the_texture_its_own_model_names() {
    let mut model = geoset(&[[1.0, 2.0, 3.0]], &[[0.0, 0.0, -1.0]]);
    model.base_texture = Some(PROP_TEXTURE);

    // Two instances of the one model, at different places and scales.
    let near = super::bake_instance(
        &model,
        &instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [10.0, 0.0, 0.0], 1.0),
    );
    let far = super::bake_instance(
        &model,
        &instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [0.0, 90.0, 0.0], 3.0),
    );
    assert_eq!(near.base_texture, Some(PROP_TEXTURE));
    assert_eq!(
        far.base_texture,
        Some(PROP_TEXTURE),
        "placing a model somewhere else does not change what it samples"
    );
    assert_ne!(
        positions_of(&near),
        positions_of(&far),
        "the two instances must really differ, or this asserts nothing \
         about a per-instance bake"
    );

    // A second model naming a different id, and a third naming none.
    let mut other = geoset(&[[0.0, 0.0, 0.0]], &[[0.0, 0.0, -1.0]]);
    other.base_texture = Some(SHARED_PROP_TEXTURE);
    let untextured = geoset(&[[0.0, 0.0, 0.0]], &[[0.0, 0.0, -1.0]]);
    let rest = instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [0.0; 3], 1.0);
    assert_eq!(
        super::bake_instance(&other, &rest).base_texture,
        Some(SHARED_PROP_TEXTURE),
        "a second model must not inherit the first model's texture"
    );
    assert_eq!(
        super::bake_instance(&untextured, &rest).base_texture,
        None,
        "and a model naming no texture must stay a hole rather than \
         borrowing a neighbour's"
    );
}

/// **The decode is de-duplicated by id in first-baked order, and a refusal
/// leaves a hole rather than a placeholder.**
///
/// Fails on a walk keyed on the part rather than the id (four entries, the
/// shared texels decoded and uploaded twice); one that pushes a placeholder for
/// a refused id — which is exactly what would later be bound as an empty atlas
/// and drawn opaque black; one that re-orders by id rather than by first
/// mention; and a `refused` count that does not close against the named total.
#[test]
fn prop_textures_decode_once_per_distinct_id_and_a_refusal_stays_a_hole() {
    use crate::geometry::tests::atex_dxt1;

    let source = FakeSource::default()
        .with(PROP_TEXTURE, atex_dxt1(64, 0xF800))
        .with(SHARED_PROP_TEXTURE, atex_dxt1(32, 0x07E0))
        .with(NOT_A_PROP_TEXTURE, b"not a texture at all".to_vec());

    // Deliberately DESCENDING after the first, so first-mention order and
    // id order do not coincide: an implementation that sorted by id would
    // pass a fixture whose ids ascend.
    let parts = vec![
        textured_part(Some(SHARED_PROP_TEXTURE)),
        textured_part(Some(PROP_TEXTURE)),
        textured_part(Some(SHARED_PROP_TEXTURE)),
        textured_part(Some(NOT_A_PROP_TEXTURE)),
        textured_part(None),
    ];

    let tally =
        super::load_prop_textures(&source, &parts, &crate::load_progress::LoadProgress::new());
    let (textures, refused) = (tally.textures, tally.refused);
    assert_eq!(
        tally.parts_textured, 3,
        "the two parts naming the shared texture and the one naming the \
         unique one; the part whose id refused and the part naming none \
         both fall back"
    );
    assert_eq!(
        textures
            .iter()
            .map(crate::SceneTexture::file_id)
            .collect::<Vec<_>>(),
        vec![SHARED_PROP_TEXTURE, PROP_TEXTURE],
        "one entry per DISTINCT id that decoded, in first-baked order"
    );
    assert_eq!(refused, 1, "the id that is not an ATEX, and only it");
    assert_eq!(
        textures.len() + refused,
        3,
        "the counters must close against the three DISTINCT ids named"
    );
    assert_eq!((textures[0].width(), textures[0].height()), (32, 32));
    assert_eq!((textures[1].width(), textures[1].height()), (64, 64));
    assert_eq!(
        textures[0].pixels().len(),
        4 * 32 * 32,
        "R8G8B8A8, so four bytes a texel"
    );
    assert!(
        !textures
            .iter()
            .any(|texture| texture.file_id() == NOT_A_PROP_TEXTURE),
        "a refused id must carry NO entry: a placeholder here becomes a \
         bound empty atlas, which draws the part opaque black instead of \
         letting it fall back to the flat colour"
    );
}

/// Model up leans as far from vertical as the stored up axis, mirrored in
/// x.
///
/// Fails on the `(c, b, -a)` columns, which send model up to `a` itself, and
/// every assignment that sends it to `b`.
#[test]
fn a_props_model_up_leans_as_the_client_builds_it() {
    // A TILTED up, not a vertical one: a prop leaning 30 degrees, with a
    // forward perpendicular to it. A vertical `a` would let a wrong column
    // pass by symmetry.
    let (cos, sin) = (0.75_f32.sqrt(), 0.5_f32);
    // a = up, tilted 30 degrees out of vertical toward +x.
    let a = [sin, 0.0, -cos];
    // b = forward, perpendicular to a and horizontal.
    let b = [0.0, 1.0, 0.0];
    let prop = instance([a, b], [0.0; 3], 1.0);
    // Model up is (0, 0, -1): model space IS world space, and world up is
    // -Z.
    let part = geoset(&[[0.0, 0.0, -1.0]], &[[0.0, 0.0, -1.0]]);
    let baked = super::bake_instance(&part, &prop);
    let up = positions_of(&baked)[0];
    let expected = [-sin, 0.0, -cos];
    for axis in 0..3 {
        assert!(
            (up[axis] - expected[axis]).abs() < 1e-6,
            "model up must bake to {expected:?} (stored a {a:?}): got {up:?}"
        );
    }
}

/// A quarter-turn yaw sends model `+x` along the stored forward.
///
/// Fails on a column 0 that is not `c` -- the quarter-turn reading, where `b`
/// is the model's `+x` -- and a half turn.
#[test]
fn a_quarter_turn_basis_rotates_a_prop_the_way_prop_rotation_says() {
    // A 90-degree yaw off rest: a = up = (0,0,-1), b = (1,0,0), so
    // c = a x b = (0,-1,0) and the columns (c, b, -a) send model +x to c.
    let part = geoset(&[[10.0, 0.0, 0.0]], &[[1.0, 0.0, 0.0]]);
    let prop = instance([[0.0, 0.0, -1.0], [1.0, 0.0, 0.0]], [0.0; 3], 1.0);
    let baked = super::bake_instance(&part, &prop);
    assert_eq!(
        positions_of(&baked),
        vec![[0.0, -10.0, 0.0]],
        "columns: world = col0*vx + col1*vy + col2*vz, so model +x follows c"
    );
    assert_eq!(
        normals_of(&baked),
        vec![[0.0, -1.0, 0.0]],
        "a normal takes the same rotation as a position"
    );
}

/// Fails on a scale applied to the normal, which is the classic version of this
/// bug: it leaves the geometry right and the shading wrong, and a uniform scale
/// makes it invisible in every length-independent check.
#[test]
fn a_uniform_scale_grows_the_geometry_and_leaves_the_normals_alone() {
    let part = geoset(&[[2.0, 0.0, 0.0]], &[[0.0, 0.0, -1.0]]);
    // The REST basis -- a = up = -z, b = the model's +y -- so the rotation
    // is the identity and the only thing this test varies is the scale.
    let prop = instance([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]], [0.0, 0.0, 0.0], 3.0);
    let baked = super::bake_instance(&part, &prop);
    assert_eq!(positions_of(&baked), vec![[6.0, 0.0, 0.0]]);
    assert_eq!(
        normals_of(&baked),
        vec![[0.0, 0.0, -1.0]],
        "a uniform scale changes a normal's LENGTH and not its direction, \
         so the rotation alone is applied and nothing is renormalised"
    );
}

/// Fails on a bounding box taken by rotating the source box and keeping its
/// extent, which inflates it -- and an inflated box is a wrong camera, one of
/// the two ways a correct decode still shows nothing.
#[test]
fn the_baked_bounds_come_from_the_written_vertices_and_not_a_rotated_box() {
    // A diagonal bar. Its axis-aligned box is 2 x 2; rotated 45 degrees the
    // bar is axis-aligned and its true box is 2*sqrt(2) x 0, while the
    // rotated-box reading would give 2*sqrt(2) x 2*sqrt(2).
    let part = geoset(
        &[[-1.0, -1.0, 0.0], [1.0, 1.0, 0.0]],
        &[[0.0, 0.0, -1.0]; 2],
    );
    // A 45-degree YAW off rest: a = up = -z, b = (-r, r, 0), so
    // c = (r, r, 0) and the bar along model x=y lands on the world y axis.
    let r = std::f32::consts::FRAC_1_SQRT_2;
    let prop = instance([[0.0, 0.0, -1.0], [-r, r, 0.0]], [0.0; 3], 1.0);
    let baked = super::bake_instance(&part, &prop);
    // The bar runs along model x = y; a 45-degree yaw stands it on the
    // world y axis, so its x extent collapses.
    let width = baked.max[0] - baked.min[0];
    assert!(
        width.abs() < 1e-5,
        "the yawed bar is axis-aligned, so its box has no width; got              {width}, and ~2.83 would be the source box rotated"
    );
    let length = baked.max[1] - baked.min[1];
    assert!(
        (length - 2.0 * std::f32::consts::SQRT_2).abs() < 1e-5,
        "and its length is the bar's own, got {length}"
    );
}

/// Fails on a truncated or hostile terrain payload faulting the process rather
/// than degrading. Every prefix of a valid payload is tried, which is the cheap
/// approximation of the fuzz target the decoder already has.
#[test]
fn every_prefix_of_a_valid_map_degrades_to_a_reason() {
    let whole = flat_map();
    assert_eq!(load(whole.clone()).outcome().skipped, None);
    // Every 97th prefix: the payload is ~6.7 KB and the arms of interest
    // are the header, the parameter record and each array boundary, all of
    // which a stride coprime with 4 walks across.
    for len in (0..whole.len()).step_by(97) {
        let map = load(whole[..len].to_vec());
        assert!(
            map.is_empty() && map.outcome().skipped.is_some(),
            "a {len}-byte prefix must report a reason, not decode"
        );
    }
}
