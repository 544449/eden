// Test scaffolding: exact float compares assert the client's arithmetic bit
// for bit, and index arithmetic builds small fixtures.
#![allow(
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::integer_division,
    clippy::indexing_slicing
)]

use super::{
    CHUNK_SIZE, ChainGeometry, ChunkGrid, WATER_EDGE_COLOUR, build_chain_geometry, foam_ambient,
    foam_tint, land_colour, period_seconds, side_vector,
};
use crate::map_content::sky::MapTerrainLight;
use eden_assets::map::WorldRect;

const EVERYWHERE: [f32; 4] = [-1.0e9, -1.0e9, 1.0e9, 1.0e9];
const TEX: [u32; 2] = [256, 128];

/// Band width for [`TEX`]: `128 * 96 / 112`.
fn band() -> f32 {
    (128.0 * 96.0) / 112.0
}

/// z of the second triangle of quad `q`'s face normal (negative = facing up in the game's `-Z`-up
/// world).
fn second_triangle_nz(g: &ChainGeometry, q: usize) -> f32 {
    let i = &g.indices[q * 6 + 3..q * 6 + 6];
    let p = |k: usize| g.vertices[usize::from(i[k])].position;
    let (v0, v1, v2) = (p(0), p(1), p(2));
    (v2[0] - v1[0]) * (v0[1] - v1[1]) - (v2[1] - v1[1]) * (v0[0] - v1[0])
}

#[test]
fn an_open_chain_is_one_vertex_pair_per_point_and_six_indices_per_segment() {
    let points = [[0.0, 0.0], [96.0, 0.0], [192.0, 0.0]];
    let g = build_chain_geometry(EVERYWHERE, &points, -10.0, false, TEX, 1.0);
    assert_eq!(g.vertices.len(), 6);
    assert_eq!(g.indices, vec![0, 3, 1, 0, 2, 3, 2, 5, 3, 2, 4, 5]);
}

#[test]
fn the_water_edge_is_band_wide_on_the_left_and_half_as_high() {
    let points = [[0.0, 0.0], [96.0, 0.0]];
    let g = build_chain_geometry(EVERYWHERE, &points, -10.0, false, TEX, 1.0);
    // Travel +x, left normal +y. Water first, land second, per point.
    let (water, land) = (g.vertices[0], g.vertices[1]);
    assert_eq!(land.position, [0.0, 0.0, -11.0]);
    assert_eq!(water.position[0], 0.0);
    assert_eq!(water.position[1], band());
    assert_eq!(water.position[2], -5.5);
}

#[test]
fn u_runs_along_the_shore_in_texture_widths_and_v_across_it() {
    let points = [[0.0, 0.0], [96.0, 0.0], [96.0, 192.0]];
    let g = build_chain_geometry(EVERYWHERE, &points, -1.0, false, TEX, 1.0);
    let us: Vec<f32> = g.vertices.iter().map(|v| v.uv[0]).collect();
    let step1 = 112.0 / 256.0;
    let step2 = step1 + (2.0 * 112.0) / 256.0;
    assert_eq!(us, vec![0.0, 0.0, step1, step1, step2, step2]);
    for pair in g.vertices.as_chunks::<2>().0 {
        assert_eq!(
            (pair[0].uv[1], pair[1].uv[1]),
            (1.0, 0.0),
            "water v=1, land v=0"
        );
    }
}

#[test]
fn an_open_chain_fades_at_both_ends_and_a_closed_one_does_not() {
    let points = [[0.0, 0.0], [96.0, 0.0], [192.0, 0.0]];
    let open = build_chain_geometry(EVERYWHERE, &points, -1.0, false, TEX, 0.5);
    let land: Vec<u32> = open
        .vertices
        .iter()
        .skip(1)
        .step_by(2)
        .map(|v| v.colour)
        .collect();
    assert_eq!(
        land,
        vec![WATER_EDGE_COLOUR, land_colour(0.5), WATER_EDGE_COLOUR]
    );
    assert_eq!(land_colour(0.5), 0x7FFF_FFFF);
    assert!(
        open.vertices
            .iter()
            .step_by(2)
            .all(|v| v.colour == WATER_EDGE_COLOUR)
    );

    let closed = build_chain_geometry(EVERYWHERE, &points, -1.0, true, TEX, 0.5);
    assert!(
        closed
            .vertices
            .iter()
            .skip(1)
            .step_by(2)
            .all(|v| v.colour == land_colour(0.5))
    );
}

#[test]
fn a_closed_chain_wraps_to_its_first_point_with_u_continuing() {
    let square = [[0.0, 0.0], [96.0, 0.0], [96.0, 96.0], [0.0, 96.0]];
    let g = build_chain_geometry(EVERYWHERE, &square, -1.0, true, TEX, 1.0);
    // Four segments: four start pairs plus the closing end pair.
    assert_eq!(g.vertices.len(), 10);
    assert_eq!(g.indices.len(), 24);
    let end_land = g.vertices[9];
    assert_eq!([end_land.position[0], end_land.position[1]], [0.0, 0.0]);
    assert_eq!(
        end_land.uv[0],
        4.0 * 112.0 / 256.0,
        "U is the perimeter, not 0"
    );
}

#[test]
fn a_straight_run_needs_no_repair_in_either_direction() {
    for points in [[[0.0, 0.0], [96.0, 0.0]], [[96.0, 0.0], [0.0, 0.0]]] {
        let g = build_chain_geometry(EVERYWHERE, &points, -1.0, false, TEX, 1.0);
        assert!(second_triangle_nz(&g, 0) < 0.0, "{points:?}");
        assert_eq!(g.vertices[0].uv[0], 0.0, "no record was swapped");
    }
}

#[test]
fn the_winding_pass_swaps_vertex_records_not_indices() {
    // One quad whose water edge has folded: W_next sits behind W_cur, so the
    // second triangle [W_cur, W_next, L_next] faces down (nz > 0).
    let v = |x: f32, y: f32, u: f32| super::ShoreVertex {
        position: [x, y, 0.0],
        colour: 0,
        uv: [u, 0.0],
    };
    let mut g = ChainGeometry {
        vertices: vec![
            v(96.0, 50.0, 0.0),
            v(0.0, 0.0, 0.0),
            v(0.0, 50.0, 1.0),
            v(96.0, 0.0, 1.0),
        ],
        indices: vec![0, 3, 1, 0, 2, 3],
    };
    assert!(second_triangle_nz(&g, 0) > 0.0, "the fixture is folded");
    super::fix_winding(&mut g);
    assert_eq!(
        g.indices,
        vec![0, 3, 1, 0, 2, 3],
        "indices are never rewritten"
    );
    assert_eq!(
        g.vertices[0].position[0], 0.0,
        "W_cur now holds W_next's record"
    );
    assert_eq!(g.vertices[2].position[0], 96.0);
    assert_eq!(g.vertices[0].uv[0], 1.0, "the UV moved with it");
    assert!(second_triangle_nz(&g, 0) < 0.0);
    // An unfolded quad is left alone.
    let before = g.clone();
    super::fix_winding(&mut g);
    assert_eq!(g, before);
}

#[test]
fn the_side_vector_sums_two_segments_each_way_except_on_small_closed_loops() {
    // Open: window [i-2, i+2) -- at point 2 that is all four segments.
    let points = [
        [0.0, 0.0],
        [10.0, 0.0],
        [20.0, 0.0],
        [20.0, 10.0],
        [20.0, 20.0],
    ];
    let s = side_vector(&points, 2, false);
    // sum dx = 20, sum dy = 20 -> (-20, 20) normalised.
    let r = std::f32::consts::FRAC_1_SQRT_2;
    assert!((s[0] + r).abs() < 1e-6 && (s[1] - r).abs() < 1e-6, "{s:?}");
    // A closed triangle uses w = 1: the central difference.
    let tri = [[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]];
    let s = side_vector(&tri, 0, true);
    let expect = super::normalise([-(0.0 - 10.0), 10.0 - 0.0]);
    assert_eq!(s, expect);
}

#[test]
fn a_zero_side_vector_stays_zero() {
    let points = [[5.0, 5.0], [5.0, 5.0]];
    assert_eq!(side_vector(&points, 0, false), [0.0, 0.0]);
}

#[test]
fn a_segment_belongs_to_the_chunk_holding_its_start_point() {
    let grid = ChunkGrid::new(WorldRect {
        min_x: -3072.0,
        min_y: -3072.0,
        max_x: 3072.0,
        max_y: 3072.0,
    });
    assert_eq!(grid.dims, [2, 2]);
    let points = [[-96.0, 10.0], [0.0, 10.0], [96.0, 10.0]];
    let left = build_chain_geometry(grid.rect(0, 1), &points, -1.0, false, TEX, 1.0);
    let right = build_chain_geometry(grid.rect(1, 1), &points, -1.0, false, TEX, 1.0);
    // Segment 0 is left's, segment 1 is right's; x = 0 is duplicated.
    assert_eq!((left.vertices.len(), left.indices.len()), (4, 6));
    assert_eq!((right.vertices.len(), right.indices.len()), (4, 6));
    assert_eq!(left.vertices[3].position, right.vertices[1].position);
    // U advances only on segments the chunk builds, so it restarts per chunk.
    assert_eq!(
        right.vertices[0].uv[0], 0.0,
        "U counts from the chunk's first segment"
    );
    assert_eq!(grid.rect(1, 0), [0.0, -3072.0, CHUNK_SIZE, 0.0]);
}

/// A shore payload with one open chain through `points` (texture 0), and a
/// one-entry foam table for it.
fn one_chain_shore(points: &[[f32; 2]]) -> (Vec<u8>, Vec<u8>) {
    use eden_assets::map::water_shore::{
        PATH_TABLE_SIGNATURE_A, PATH_TABLE_VERSION, SHORE_MAGIC, SHORE_VERSION,
    };
    /// File id 10052 in the table's pair encoding.
    const FOAM_PAIR: (u16, u16) = (0x2843, 0x0100);
    /// The payload's terminator tag.
    const TERMINATOR: u8 = 0xFF;
    let mut table = PATH_TABLE_SIGNATURE_A.to_le_bytes().to_vec();
    table.push(PATH_TABLE_VERSION);
    for unit in [FOAM_PAIR.0, FOAM_PAIR.1, 0] {
        table.extend_from_slice(&unit.to_le_bytes());
    }
    let mut payload = SHORE_MAGIC.to_le_bytes().to_vec();
    payload.extend_from_slice(&SHORE_VERSION.to_le_bytes());
    payload.extend_from_slice(&1_u32.to_le_bytes());
    payload.extend_from_slice(&0_u32.to_le_bytes()); // flags: open
    for value in [-1.0_f32, 1.0, 0.0] {
        payload.extend_from_slice(&value.to_le_bytes()); // land z, alpha, rate
    }
    payload.extend_from_slice(&u32::try_from(points.len()).unwrap_or(0).to_le_bytes());
    for p in points {
        payload.extend_from_slice(&p[0].to_le_bytes());
        payload.extend_from_slice(&p[1].to_le_bytes());
    }
    payload.extend_from_slice(&0_u32.to_le_bytes()); // texture 0
    payload.push(TERMINATOR);
    payload.extend_from_slice(&0_u32.to_le_bytes());
    (payload, table)
}

/// A map rect far larger than its chains (a malformed map: 4096 x 4096
/// chunks) builds the same ribbons as a small one, at once: only the chunks
/// around a chain point are visited (every chunk scanning every chain's
/// points would be about 3.4e9 point tests here).
#[test]
fn a_huge_map_rect_visits_only_the_chunks_its_chains_reach() {
    use eden_assets::map::ShoreChunk;
    let points: Vec<[f32; 2]> = (0..200).map(|k| [100.0 + k as f32 * 10.0, 100.0]).collect();
    let (payload, table) = one_chain_shore(&points);
    let chunk = ShoreChunk::parse(&payload, Some(&table)).expect("the fixture parses");
    let dims = |_| Some((0, TEX));
    let small = ChunkGrid {
        origin: [0.0, 0.0],
        dims: [2, 2],
    };
    let huge = ChunkGrid {
        origin: [0.0, 0.0],
        dims: [4096, 4096],
    };
    let started = std::time::Instant::now();
    let (wide, _) = super::build_ribbons(&chunk, huge, dims);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    let (narrow, _) = super::build_ribbons(&chunk, small, dims);
    assert_ne!(narrow, []);
    assert_eq!(wide, narrow);
}

/// The shore's rect is the last data `MapParameters` record, as the terrain
/// load's: a container with two (and a path-table one after them) places the
/// shore by the second.
#[test]
fn the_shore_takes_the_last_map_parameters_record() {
    use eden_assets::map::metadata::{MAP_PARAMETERS_MAGIC, MAP_PARAMETERS_VERSION};
    use eden_assets::map::{ChunkId, ChunkTag, MapChunks, write_container};
    let params = |min_x: f32| {
        let mut out = MAP_PARAMETERS_MAGIC.to_le_bytes().to_vec();
        out.push(MAP_PARAMETERS_VERSION);
        for value in [min_x, 0.0, min_x + 3072.0, 3072.0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&[0_u8; 20]);
        out
    };
    let id = |variant: u8| ChunkId {
        base: ChunkTag::MapParameters,
        variant,
        stage: 2,
    };
    let (first, last, table) = (params(-100.0), params(200.0), params(900.0));
    let bytes = write_container(
        3,
        &[
            (id(0), first.as_slice()),
            (id(0), last.as_slice()),
            (id(1), table.as_slice()),
        ],
    )
    .expect("a small container");
    let container = MapChunks::parse(&bytes).expect("it walks");
    let picked = super::map_parameters(&container).expect("a record");
    assert_eq!(picked.rect.min_x, 200.0);
}

#[test]
fn fewer_than_two_points_build_nothing() {
    let g = build_chain_geometry(EVERYWHERE, &[[0.0, 0.0]], -1.0, false, TEX, 1.0);
    assert!(g.vertices.is_empty() && g.indices.is_empty());
}

#[test]
fn a_zero_rate_is_a_still_ribbon_not_a_division() {
    assert_eq!(period_seconds(0.0), 0.0);
    assert_eq!(period_seconds(0.1), 10.0);
}

#[test]
fn the_foam_tint_is_ambient_plus_sun_times_dir_z_floored_to_a_byte() {
    let light = MapTerrainLight {
        sun_bgr: [0, 100, 200],
        sun_intensity: 1.0,
        ambient_bgr: [50, 50, 50],
        ambient_intensity: 0.5,
        sun_direction: [0.0, 0.0, 0.5],
    };
    let t = foam_tint(&light);
    // R: 25 + 100 = 125; G: 25 + 50 = 75; B: 25 + 0 = 25.
    assert_eq!(t, [125.0 / 255.0, 75.0 / 255.0, 25.0 / 255.0]);
    let below = MapTerrainLight {
        sun_direction: [0.0, 0.0, -1.0],
        ..light
    };
    assert_eq!(
        foam_tint(&below)[0],
        0.0,
        "a sun below the horizon floors at 0"
    );
}

#[test]
fn the_foam_ambient_is_the_tints_ambient_share_in_rgb_order() {
    let light = MapTerrainLight {
        sun_bgr: [0, 100, 200],
        sun_intensity: 1.0,
        ambient_bgr: [10, 20, 40],
        ambient_intensity: 0.5,
        sun_direction: [0.0, 0.0, 0.5],
    };
    // BGR bytes in, RGB out, times the intensity, not floored to a byte.
    assert_eq!(
        foam_ambient(&light),
        [20.0 / 255.0, 10.0 / 255.0, 5.0 / 255.0]
    );
    // What the tint holds above it is the sun share: R 100/255 at dir.z 0.5.
    let sun_r = foam_tint(&light)[0] - foam_ambient(&light)[0];
    assert!((sun_r - 100.0 / 255.0).abs() < 1.0 / 255.0, "{sun_r}");
}

/// **Retail survey of maps with shore data**, over the archive's maps.
///
/// ```text
/// EDEN_GAME_DAT=<copy> cargo test -p eden-client --lib map_content::shore::tests::survey -- --ignored --nocapture
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn survey() {
    let Some(path) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    };
    let provisioning = eden_store::bootstrap_legacy_archive(&path).expect("the archive opens");
    let source = provisioning.source();
    // The archive's own map list (no checked-in table).
    let ids: Vec<u32> = crate::map_content::sweep::SweepArchive::open(&path)
        .expect("the archive opens")
        .sweep(&|| false)
        .expect("not cancelled")
        .into_iter()
        .map(|m| m.file_id)
        .collect();
    let (mut with_shore, mut chains, mut ribbons, mut no_water, mut no_tex) = (0, 0, 0, 0, 0);
    let mut sample = Vec::new();
    for id in &ids {
        let Some(shore) = super::load_map_shore(source.as_ref(), *id) else {
            continue;
        };
        with_shore += 1;
        let distinct: std::collections::BTreeSet<usize> =
            shore.ribbons.iter().map(|r| r.chain).collect();
        chains += distinct.len();
        ribbons += shore.ribbons.len();
        no_tex += shore.chains_without_texture;
        let water = crate::map_content::water::load_map_water(source.as_ref(), *id);
        if water.is_none() {
            no_water += 1;
        }
        let verts: usize = shore
            .ribbons
            .iter()
            .map(|r| r.geometry.vertices.len())
            .sum();
        let first = shore
            .ribbons
            .first()
            .and_then(|r| r.geometry.vertices.get(1))
            .map(|v| v.position);
        sample.push(format!(
            "{id}: chains {} ribbons {} verts {verts} first land {first:?} textures {:?} water {}",
            distinct.len(),
            shore.ribbons.len(),
            shore
                .textures
                .iter()
                .map(|t| (t.file_id, t.width, t.height))
                .collect::<Vec<_>>(),
            water.map_or("none".to_owned(), |w| format!("{}", -w.base_height)),
        ));
    }
    for line in &sample {
        println!("SHORE {line}");
    }
    println!(
        "SHORE SURVEY: {} maps, {with_shore} with shore chains, {chains} chains drawn, \
         {ribbons} (chunk, chain) ribbons, {no_tex} chains without a decoded texture, \
         {no_water} shore maps with no drawn water",
        ids.len()
    );
    assert!(with_shore > 0, "no map carried shore data");
    assert_eq!(no_tex, 0, "every foam texture decodes");
}

/// **A foam texture keeps every level its ATEX stores, unchanged**, as the
/// scene's textures do (`SceneTexture::load`): map 165811's foam carries the
/// file's level count, each level byte for byte the file's decoded level, and
/// the chain reaches `1x1` (the renderer then uploads the blocks,
/// `shore::uploads_blocks`), not level 0 alone with every lower level generated
/// by a box blit.
///
/// Fails on a decode with `blocks: None`.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored a_foam_texture_keeps
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn a_foam_texture_keeps_its_stored_levels() {
    use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};
    let Some(path) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    };
    let provisioning = eden_store::bootstrap_legacy_archive(&path).expect("the archive opens");
    let source = provisioning.source();
    let shore = super::load_map_shore(source.as_ref(), 165_811).expect("165811 has a shore");
    let foam = shore.textures.first().expect("a foam texture");
    let file = crate::geometry::fetch(source.as_ref(), foam.file_id).expect("the foam file");
    let image = AtexImage::parse(&file, DEFAULT_DIMENSION_CAP).expect("an ATEX");
    let desc = image.desc();
    let (kind, levels) = foam
        .blocks
        .as_ref()
        .expect("a block format keeps its blocks");
    println!(
        "foam file {}: {:?} as {kind:?}, {} stored levels, {}x{}",
        foam.file_id,
        desc.format,
        levels.len(),
        foam.width,
        foam.height
    );
    assert_eq!(levels.len(), image.levels().len(), "every stored level");
    for (level, kept) in levels.iter().enumerate() {
        let level = u8::try_from(level).expect("few levels");
        let mut stored = vec![0_u8; usize::try_from(desc.level_bytes(level)).expect("small")];
        image
            .decode_level_into(level, &mut stored)
            .expect("decodes");
        assert_eq!(kept, &stored, "level {level} unchanged");
    }
    let full = u32::try_from(levels.len()).expect("few") > foam.width.max(foam.height).ilog2();
    assert!(full, "the chain reaches 1x1");
}
