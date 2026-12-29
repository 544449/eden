// Test scaffolding: fixture packing and pixel arithmetic over literal
// extents, where an overflow or a truncating divide would be a bug in the
// TEST rather than a parse hazard. `clippy.toml` grants
// unwrap/expect/indexing inside `#[test]` functions and scopes that grant
// to the functions themselves, so the helpers they call need this. The same
// allow and the same reasoning as this crate's `mesh_picture_tests.rs`.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::similar_names,
    clippy::too_many_lines,
    reason = "test scaffolding over literal extents; see the note above"
)]

use super::{
    DEFAULT_PATCH_CELLS, GridPlacement, HeightGrid, MAX_PATCH_CELLS, TerrainMeshError,
    VERTEX_STRIDE, build,
};

/// The game's own placement. The origin is the
/// map rect's top-left; these tests use `(0, 0, 0)` so a position is the
/// grid term alone.
fn game_placement() -> GridPlacement {
    GridPlacement::new(
        [0.0, 0.0, 0.0],
        [96.0, 0.0, 0.0],
        [0.0, -96.0, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("The game's own placement is valid")
}

fn position_of(vertices: &[u8], index: usize) -> [f32; 3] {
    read3(vertices, index * VERTEX_STRIDE as usize)
}

fn normal_of(vertices: &[u8], index: usize) -> [f32; 3] {
    read3(vertices, index * VERTEX_STRIDE as usize + 12)
}

fn read3(bytes: &[u8], at: usize) -> [f32; 3] {
    let mut out = [0.0_f32; 3];
    for (axis, slot) in out.iter_mut().enumerate() {
        let start = at + axis * 4;
        let word: [u8; 4] = bytes[start..start + 4].try_into().expect("four bytes");
        *slot = f32::from_le_bytes(word);
    }
    out
}

fn indices_of(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|w| u16::from_le_bytes([w[0], w[1]]))
        .collect()
}

/// Fails on a `MAX_PATCH_CELLS` raised to 255, which makes the last vertex of a
/// full patch index 65,536 and wrap to 0 — a patch that draws with one corner
/// folded into the opposite corner, which looks like a decode fault.
#[test]
fn the_patch_cap_is_the_largest_side_that_fits_a_u16_index() {
    // The largest INDEX, not the count: a patch of `n` cells has
    // `(n + 1)^2` vertices, whose last index is `(n + 1)^2 - 1`.
    let vertices_per_side = u64::from(MAX_PATCH_CELLS) + 1;
    let last_index = vertices_per_side * vertices_per_side - 1;
    assert!(
        u16::try_from(last_index).is_ok(),
        "a {MAX_PATCH_CELLS}-cell patch's last index {last_index} does not fit a u16"
    );
    let next_last_index = (u64::from(MAX_PATCH_CELLS) + 2).pow(2) - 1;
    assert!(
        u16::try_from(next_last_index).is_err(),
        "MAX_PATCH_CELLS must be the LARGEST such side, not merely a safe one"
    );
}

/// Fails on a grid constructor that accepts a height slice longer or shorter
/// than its dimensions, which is what a wrong stride hands it.
#[test]
fn a_height_slice_must_match_its_dimensions_exactly() {
    let nine = [0.0_f32; 9];
    assert!(HeightGrid::new(&nine, 3, 3).is_ok());
    assert!(matches!(
        HeightGrid::new(&nine, 3, 2),
        Err(TerrainMeshError::HeightCountMismatch {
            expected: 6,
            found: 9,
            ..
        })
    ));
    assert!(matches!(
        HeightGrid::new(&nine, 4, 3),
        Err(TerrainMeshError::HeightCountMismatch {
            expected: 12,
            found: 9,
            ..
        })
    ));
    assert!(matches!(
        HeightGrid::new(&[0.0], 1, 1),
        Err(TerrainMeshError::GridTooSmall { .. })
    ));
}

/// Fails on a placement whose two grid steps are parallel, which makes every
/// normal the zero vector and every lit pixel ambient — a picture that reads as
/// a lighting bug rather than a placement one.
#[test]
fn a_degenerate_or_non_finite_placement_is_refused() {
    assert!(matches!(
        GridPlacement::new(
            [0.0; 3],
            [96.0, 0.0, 0.0],
            [192.0, 0.0, 0.0],
            [0.0, 0.0, 1.0]
        ),
        Err(TerrainMeshError::PlacementDegenerate)
    ));
    assert!(matches!(
        GridPlacement::new([0.0; 3], [96.0, 0.0, 0.0], [0.0; 3], [0.0, 0.0, 1.0]),
        Err(TerrainMeshError::PlacementDegenerate)
    ));
    assert!(matches!(
        GridPlacement::new(
            [f32::NAN, 0.0, 0.0],
            [96.0, 0.0, 0.0],
            [0.0, -96.0, 0.0],
            [0.0, 0.0, 1.0]
        ),
        Err(TerrainMeshError::PlacementNotFinite)
    ));
}

/// The placement arithmetic, on the one mapping a wrong sign is invisible
/// in.
///
/// Fails on a row step applied with `+y` instead of `−y`, which mirrors the map
/// north-to-south. A mirrored heightfield is exactly the defect that is **not**
/// obvious, unlike an on-its-side one. It also catches a height applied to the
/// wrong axis.
#[test]
fn a_vertex_lands_where_the_game_placement_says_it_does() {
    let placement = game_placement();
    assert_eq!(placement.position(0, 0, 0.0), [0.0, 0.0, 0.0]);
    assert_eq!(placement.position(1, 0, 0.0), [96.0, 0.0, 0.0]);
    // The minus: row 1 is 96 units SOUTH, i.e. at -96.
    assert_eq!(placement.position(0, 1, 0.0), [0.0, -96.0, 0.0]);
    // A stored height is the world z, unscaled and unnegated. Under
    // `up = -Z` that puts +500 five hundred units BELOW the datum.
    assert_eq!(placement.position(2, 3, 500.0), [192.0, -288.0, 500.0]);
}

/// Fails on a normal computed with the row difference's sign flipped, or with
/// `cross` in the other order — either points the surface into the ground, and
/// with `abs(dot(N, L))` in the shader neither is visible in a picture.
#[test]
fn the_game_placement_reduces_to_the_client_face_normal() {
    // A 3x3 grid with a constant slope in x: height rises by 10 per column.
    let heights = [0.0, 10.0, 20.0, 0.0, 10.0, 20.0, 0.0, 10.0, 20.0];
    let grid = HeightGrid::new(&heights, 3, 3).expect("a 3x3 grid");
    let mesh = build(&grid, &game_placement(), DEFAULT_PATCH_CELLS).expect("it builds");
    let patch = &mesh.patches()[0];

    // `TerrainDrape.cpp`: dzdx = (zB - zA) / kTile, dzdy = -(zC - zA) /
    // kTile, normal = normalize(dzdx, dzdy, -1).
    let dzdx = (10.0_f32 - 0.0) / 96.0;
    let dzdy = -(0.0_f32 - 0.0) / 96.0;
    let inv = 1.0 / (dzdx * dzdx + dzdy * dzdy + 1.0).sqrt();
    let expected = [dzdx * inv, dzdy * inv, -inv];

    // The centre vertex, whose central difference spans the whole slope.
    let centre = normal_of(patch.vertices(), 4);
    for axis in 0..3 {
        assert!(
            (centre[axis] - expected[axis]).abs() < 1e-6,
            "normal axis {axis}: {} vs the client's {}",
            centre[axis],
            expected[axis]
        );
    }
    // And the sign that matters: up is -Z, so a ground normal's z is
    // negative. A flipped cross product passes every magnitude check and
    // fails this one.
    assert!(centre[2] < 0.0, "a ground normal must point up, i.e. -z");
}

/// Fails on a `cross` whose operand order, or a `height_step` whose sense, is
/// baked into this module rather than taken from the placement.
#[test]
fn the_normal_sense_follows_the_supplied_placement() {
    let heights = [0.0, 10.0, 20.0, 0.0, 10.0, 20.0, 0.0, 10.0, 20.0];
    let grid = HeightGrid::new(&heights, 3, 3).expect("a 3x3 grid");

    let normal = |row_step: [f32; 3]| {
        let placement = GridPlacement::new([0.0; 3], [96.0, 0.0, 0.0], row_step, [0.0, 0.0, 1.0])
            .expect("a valid placement");
        let mesh = build(&grid, &placement, DEFAULT_PATCH_CELLS).expect("it builds");
        normal_of(mesh.patches()[0].vertices(), 4)
    };

    let gw = normal([0.0, -96.0, 0.0]);
    let mirrored = normal([0.0, 96.0, 0.0]);
    for axis in 0..3 {
        assert!(
            (gw[axis] + mirrored[axis]).abs() < 1e-6,
            "mirroring the row step must negate the normal, axis {axis}: \
             {} vs {}",
            gw[axis],
            mirrored[axis]
        );
    }
}

/// The cell topology, against the client's own diagonal.
///
/// Fails on the other diagonal (`A-B-D`, `A-D-C`), which disagrees with the
/// client wherever a cell's corners are not coplanar — most of a landscape —
/// and which nothing else here would notice.
#[test]
fn a_cell_is_two_triangles_split_on_the_b_c_diagonal() {
    let heights = [0.0_f32; 4];
    let grid = HeightGrid::new(&heights, 2, 2).expect("a 2x2 grid");
    let mesh = build(&grid, &game_placement(), DEFAULT_PATCH_CELLS).expect("it builds");
    assert_eq!(mesh.patches().len(), 1);
    let patch = &mesh.patches()[0];
    // A = 0, B = 1, C = 2, D = 3.
    assert_eq!(indices_of(patch.indices()), vec![0, 1, 2, 1, 3, 2]);
    assert_eq!(patch.desc().index_count, 6);
    assert_eq!(patch.desc().vertex_count, 4);
    assert_eq!(patch.triangles(), 2);
}

/// The seam test, and the reason patches read from the whole grid.
///
/// Fails on a normal computed from the patch's own vertices instead of the
/// grid's, which puts a one-sided difference on every patch edge and a visible
/// crease along every patch boundary — the classic terrain artefact, and one
/// that looks like a decode seam.
#[test]
fn a_patch_edge_normal_matches_the_same_vertex_in_a_single_patch_build() {
    // 9x9 vertices = 8x8 cells. Built once whole, once in 4x4-cell
    // patches, so the interior patch boundary lands on grid column 4.
    let mut heights = Vec::new();
    for row in 0..9_u32 {
        for column in 0..9_u32 {
            heights.push((column as f32) * 13.0 - (row as f32) * 7.0);
        }
    }
    let grid = HeightGrid::new(&heights, 9, 9).expect("a 9x9 grid");
    let placement = game_placement();

    let whole = build(&grid, &placement, DEFAULT_PATCH_CELLS).expect("one patch");
    assert_eq!(whole.patches().len(), 1);
    let split = build(&grid, &placement, 4).expect("four patches");
    assert_eq!(split.patches().len(), 4);

    // Grid vertex (4, 4) is the shared corner of all four patches.
    let whole_normal = normal_of(whole.patches()[0].vertices(), 4 * 9 + 4);
    for patch in split.patches() {
        let local_column = 4 - patch.first_column();
        let local_row = 4 - patch.first_row();
        let index = (local_row * patch.columns() + local_column) as usize;
        let edge_normal = normal_of(patch.vertices(), index);
        assert_eq!(
            edge_normal,
            whole_normal,
            "patch at ({}, {}) disagrees about the shared vertex's normal",
            patch.first_column(),
            patch.first_row()
        );
        assert_eq!(
            position_of(patch.vertices(), index),
            position_of(whole.patches()[0].vertices(), 4 * 9 + 4),
            "and about its position"
        );
    }
}

/// Fails on a patch walk that drops the remainder when the grid is not a
/// multiple of the patch side — the commonest off-by-one here, and it leaves a
/// strip of the map simply missing.
#[test]
fn a_grid_that_is_not_a_multiple_of_the_patch_side_keeps_its_remainder() {
    // 10x6 vertices = 9x5 cells, in 4-cell patches: 3 across (4, 4, 1) and
    // 2 down (4, 1).
    let heights = vec![0.0_f32; 10 * 6];
    let grid = HeightGrid::new(&heights, 10, 6).expect("a 10x6 grid");
    let mesh = build(&grid, &game_placement(), 4).expect("it builds");
    assert_eq!(mesh.patches().len(), 6);
    assert_eq!(
        mesh.triangles(),
        9 * 5 * 2,
        "every cell must be drawn exactly once"
    );
    let sides: Vec<(u32, u32)> = mesh
        .patches()
        .iter()
        .map(|p| (p.columns(), p.rows()))
        .collect();
    assert_eq!(
        sides,
        vec![(5, 5), (5, 5), (2, 5), (5, 2), (5, 2), (2, 2)],
        "the remainder patches are 1 cell wide and 1 cell tall"
    );
}

/// Fails on a non-finite height reaching a vertex buffer, which makes the whole
/// patch's clip-space `NaN` and drops every triangle in it — the map loses a
/// 64-cell square and nothing says why.
#[test]
fn a_non_finite_height_is_counted_and_drawn_flat() {
    let heights = [0.0, f32::NAN, 0.0, f32::INFINITY];
    let grid = HeightGrid::new(&heights, 2, 2).expect("a 2x2 grid");
    let mesh = build(&grid, &game_placement(), DEFAULT_PATCH_CELLS).expect("it builds");
    assert_eq!(mesh.non_finite_heights(), 2);
    for index in 0..4 {
        let position = position_of(mesh.patches()[0].vertices(), index);
        assert!(
            position.iter().all(|c| c.is_finite()),
            "vertex {index} is {position:?}"
        );
    }
}

/// Fails on a patch side of zero, which loops forever, or one past the cap,
/// which wraps a `u16` index.
#[test]
fn an_unusable_patch_side_is_refused() {
    let heights = [0.0_f32; 4];
    let grid = HeightGrid::new(&heights, 2, 2).expect("a 2x2 grid");
    assert!(matches!(
        build(&grid, &game_placement(), 0),
        Err(TerrainMeshError::PatchSide { patch_cells: 0, .. })
    ));
    assert!(matches!(
        build(&grid, &game_placement(), MAX_PATCH_CELLS + 1),
        Err(TerrainMeshError::PatchSide { .. })
    ));
}

/// Fails on a bounding box taken from the grid's corners rather than from its
/// vertices, which is wrong for every map whose highest point is not on an edge
/// — and a wrong box is a wrong camera, which reads as *"nothing drew"*.
#[test]
fn the_bounds_are_the_union_of_the_vertices_and_include_the_height_extremes() {
    let heights = [0.0, 5.0, -3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let grid = HeightGrid::new(&heights, 3, 3).expect("a 3x3 grid");
    let mesh = build(&grid, &game_placement(), 1).expect("four patches");
    let (min, max) = mesh.bounds();
    assert_eq!(min, [0.0, -192.0, -3.0]);
    assert_eq!(max, [192.0, 0.0, 5.0]);
}

/// **A textured vertex carries each layer's coordinate inside its tile and
/// its slice word; an unused slot's word is `NO_LAYER_SLICE`.** Two cells,
/// tile types 0 and 1: cell 0's corners 1 and 3 (the second cell's column,
/// and the clamped row below) are type 1, mask 10, one shape `R2`.
#[test]
fn a_textured_vertex_carries_the_layers_coordinates_and_slice_words() {
    use super::texture::{TerrainSurface, TerrainTextureLayout};
    use super::{
        LAYER_SLICES_OFFSET, NO_LAYER_SLICE, TEXCOORD0_OFFSET, TEXTURED_VERTEX_STRIDE,
        build_textured,
    };

    let layout = TerrainTextureLayout::new(&[70, 71], &[0, 1]).expect("palette");
    let surface = TerrainSurface::new(layout, &[0, 1], &[2, 2], 2, 1).expect("surface");
    let heights = [0.0_f32; 6];
    let grid = HeightGrid::new(&heights, 3, 2).expect("grid");
    let mesh = build_textured(&grid, &game_placement(), &surface, 8).expect("mesh");
    let vertices = mesh.patches()[0].vertices();
    assert_eq!(vertices.len(), 8 * TEXTURED_VERTEX_STRIDE as usize);

    let u16_at = |at: usize| u16::from_le_bytes([vertices[at], vertices[at + 1]]);
    // Corner 0 of cell 0: base quarter 2 at its top left, then `R2`'s corner
    // 0, which is quarter 2's bottom right.
    let uv = |layer: usize| {
        let at = usize::from(TEXCOORD0_OFFSET) + layer * 4;
        [u16_at(at), u16_at(at + 2)].map(|w| f32::from(w) / f32::from(u16::MAX) * 256.0)
    };
    for (layer, want) in [(0, [8.5, 136.5]), (1, [119.5, 247.5]), (2, [0.0, 0.0])] {
        let got = uv(layer);
        assert!(
            (got[0] - want[0]).abs() < 0.01 && (got[1] - want[1]).abs() < 0.01,
            "layer {layer}: {got:?}, want {want:?}"
        );
    }
    let slices = LAYER_SLICES_OFFSET as usize;
    let words = [0, 1, 2, 3].map(|i| u16_at(slices + i * 2));
    assert_eq!(words, [1, 2, NO_LAYER_SLICE, NO_LAYER_SLICE]);
}
