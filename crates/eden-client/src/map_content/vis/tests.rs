//! `MapVis` against synthetic terrain.

#![allow(
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::integer_division,
    reason = "tests on small fixed grids; heights are exact"
)]

use super::{MapVis, PropVis, VisTerrain, VisType, octant_offsets};
use crate::map_content::geometry::VIS_CELL_SAMPLES;

/// Map side in tiles: 8 blocks.
const TILES: u32 = 256;
/// The eye's tile, both axes: the map's middle.
const EYE_TILE: u32 = 128;
/// The window starts 12 blocks before the eye's block 4: tile -256.
const WINDOW: i32 = -256;
/// A sea far below everything.
const DRY: f32 = 10_000.0;

/// `(TILES + 1)^2` heights from `f(column, row)`.
fn heights(f: impl Fn(u32, u32) -> f32) -> Vec<f32> {
    let side = TILES + 1;
    (0..side * side).map(|i| f(i % side, i / side)).collect()
}

/// Flat ground with a wall 3000 high across every row at tiles 150..=154.
fn ridge() -> Vec<f32> {
    heights(|column, _| {
        if (150..=154).contains(&column) {
            -3000.0
        } else {
            0.0
        }
    })
}

fn terrain<'a>(heights: &'a [f32], floors: &'a [[f32; VIS_CELL_SAMPLES]]) -> VisTerrain<'a> {
    VisTerrain {
        heights,
        columns: TILES + 1,
        rows: TILES + 1,
        origin: [0.0, TILES as f32 * 96.0],
        floors,
        max_agent_height: 240.0,
    }
}

/// World `(x, y)` of tile `(tx, ty)`.
fn world(tx: u32, ty: u32) -> [f32; 2] {
    [tx as f32 * 96.0 + 1.0, (TILES - ty) as f32 * 96.0 - 1.0]
}

/// The eye over the map's middle at height `z`.
fn eye(z: f32) -> [f32; 3] {
    let [x, y] = world(EYE_TILE, EYE_TILE);
    [x, y, z]
}

/// The level-0 cell of tile `(tx, ty)`.
fn cell(tx: u32, ty: u32) -> [i32; 2] {
    [(tx as i32 - WINDOW) / 2, (ty as i32 - WINDOW) / 2]
}

#[test]
fn before_the_first_update_every_cell_is_set() {
    let h = heights(|_, _| -100.0);
    let vis = MapVis::new(terrain(&h, &[]));
    assert_eq!(vis.prop(world(10, 10)), PropVis::ALL);
    assert!(vis.any_reflected());
}

#[test]
fn flat_ground_is_visible_and_not_reflected() {
    let h = heights(|_, _| -100.0);
    let mut vis = MapVis::new(terrain(&h, &[]));
    let update = vis.update(eye(-1000.0), DRY);
    assert!(update.dirty);
    for t in (0..TILES).step_by(2) {
        for (tx, ty) in [(t, EYE_TILE), (EYE_TILE, t), (t, t), (t, TILES - 1 - t)] {
            assert_eq!(
                vis.bit(VisType::Normal, 0, cell(tx, ty)),
                Some(true),
                "{tx},{ty}"
            );
            assert_eq!(
                vis.bit(VisType::Reflected, 0, cell(tx, ty)),
                Some(false),
                "{tx},{ty}"
            );
        }
    }
    assert_eq!(
        vis.prop(world(20, 200)),
        PropVis {
            normal: true,
            reflected: false
        }
    );
}

/// A prop's cell rect: the square clamped to the map rect, `[floor, ceil)` in 1536-unit cells from
/// the top-left, y flipped; empty after the clamp = no cell.
///
/// Fails when y is not flipped, the end is a floor, the clamp is missing, or an
/// outside prop gets cells.
#[test]
fn a_prop_sits_in_every_partition_cell_its_square_touches() {
    let h = heights(|_, _| -100.0);
    let vis = MapVis::new(terrain(&h, &[]));
    let top = TILES as f32 * 96.0;
    // x 1500..1600 straddles cells 0 and 1; y top-100..top is row 0.
    let cells = vis
        .prop_cells([1550.0, top - 50.0], 50.0)
        .expect("on the map");
    assert_eq!((cells.min, cells.max), ([0, 0], [2, 1]));
    // A big square at the map's corner is clamped to it.
    let corner = vis.prop_cells([0.0, 0.0], 2000.0).expect("overlaps");
    let rows = (TILES * 96).div_ceil(1536) as i32;
    assert_eq!((corner.min, corner.max), ([0, rows - 2], [2, rows]));
    // Wholly off the map: in no cell.
    assert_eq!(vis.prop_cells([-500.0, 100.0], 100.0), None);
}

/// The planes in the same cells: a prop behind the ridge is in a cell whose
/// normal bit is clear; `None` before the first sweep. The eye under its own
/// cell's lowest vertex is buried.
///
/// Fails when the window offset is not divided into prop cells, or the planes
/// are handed out before a sweep.
#[test]
fn the_prop_planes_share_the_prop_cells_grid() {
    let h = ridge();
    let mut vis = MapVis::new(terrain(&h, &[]));
    assert_eq!(vis.prop_planes(), None);
    vis.update(eye(-200.0), DRY);
    let planes = vis.prop_planes().expect("swept");
    assert_eq!(planes.origin, [WINDOW / 16, WINDOW / 16]);
    let side = planes.side;
    let bit = |p: [f32; 2]| {
        let c = vis.prop_cells(p, 1.0).expect("on the map").min;
        let (column, row) = (c[0] - planes.origin[0], c[1] - planes.origin[1]);
        planes.normal[row as usize * side + column as usize]
    };
    assert!(bit(world(136, EYE_TILE)), "in front of the ridge");
    assert!(!bit(world(200, EYE_TILE)), "behind it");
    assert!(!vis.eye_buried(eye(-200.0)));
    assert!(vis.eye_buried(eye(50.0)), "below the ground at z 0");
}

/// The foliage chunk query: `cell` at level `L` plus `level_planes(L)`
/// reads the same bit as `bit(kind, L, ..)` in window cells.
///
/// Fails when the window offset is not divided into level-`L` cells, the words
/// are indexed by column instead of row, or y is not flipped.
#[test]
fn a_level_cell_reads_its_bit_in_the_level_planes() {
    let h = ridge();
    let mut vis = MapVis::new(terrain(&h, &[]));
    assert_eq!(vis.level_planes(0), None);
    vis.update(eye(-200.0), DRY);
    for level in [0, 1, 3] {
        let planes = vis.level_planes(level).expect("swept");
        assert_eq!(
            planes.origin,
            [WINDOW >> (level + 1), WINDOW >> (level + 1)]
        );
        let bit = |p: [f32; 2]| {
            let c = vis.cell(p, level).expect("finite");
            let (column, row) = (c[0] - planes.origin[0], c[1] - planes.origin[1]);
            let word = planes.normal[row as usize * planes.words + (column as usize >> 5)];
            word & (1 << (column & 31)) != 0
        };
        assert!(
            bit(world(136, EYE_TILE)),
            "level {level}: in front of the ridge"
        );
        assert!(!bit(world(200, EYE_TILE)), "level {level}: behind it");
    }
    let c = vis.cell(world(200, 10), 0).expect("finite");
    assert_eq!(c, [100, 5], "192-unit cells from the top-left, y down");
    assert_eq!(vis.level_planes(super::LEVELS), None);
}

/// The agent working set: 768-unit cells `[eye - 7, eye + 7)` around the eye's cell, a cell kept
/// when one of its 192-unit cells has a plane bit (and meets the view's footprint, when one is
/// given); an agent in any cell its square touches. Before a sweep there is no set (every agent
/// kept).
///
/// Fails when the window is symmetric or inclusive (cell 23 kept), the radius
/// is ignored (tile 71 culled), the planes are not read (behind the ridge
/// kept), the footprint is not `ANDed` (behind the eye kept), or the eye cell
/// is taken in another unit. The eye's cell is 16.
#[test]
fn an_agent_is_kept_within_seven_cells_of_the_eye_where_the_view_sees() {
    use super::{AGENT_CULL_CELLS, AGENT_LEVEL};
    let h = ridge();
    let mut vis = MapVis::new(terrain(&h, &[]));
    let set = |vis: &MapVis, z: f32, view: Option<&crate::props::effects::Footprint>| {
        vis.working_cells(AGENT_LEVEL, eye(z), AGENT_CULL_CELLS, view)
    };
    let kept = |set: &super::WorkingCells, vis: &MapVis, tx: u32, radius: f32| {
        vis.agent_cells(world(tx, EYE_TILE), radius)
            .is_some_and(|cells| set.holds(cells))
    };
    assert_eq!(set(&vis, -200.0, None), None, "before a sweep");
    vis.update(eye(-200.0), DRY);
    let all = set(&vis, -200.0, None).expect("swept");
    // Eye tile 128: cell 16, kept cells 9..23.
    assert!(kept(&all, &vis, 72, 1.0), "cell 9");
    assert!(!kept(&all, &vis, 70, 1.0), "cell 8");
    assert!(
        kept(&all, &vis, 71, 100.0),
        "cell 8, its square reaching cell 9"
    );
    assert!(kept(&all, &vis, 136, 1.0), "in front of the ridge");
    assert!(!kept(&all, &vis, 160, 1.0), "behind the ridge");
    // A view looking +x from the eye: what lies behind it is culled.
    let [x, y] = world(EYE_TILE, EYE_TILE);
    let ahead = crate::props::effects::Footprint::from_points(vec![
        [x, y],
        [x + 20_000.0, y - 8_000.0],
        [x + 20_000.0, y + 8_000.0],
    ]);
    let viewed = set(&vis, -200.0, Some(&ahead)).expect("swept");
    assert!(kept(&viewed, &vis, 136, 1.0), "ahead");
    assert!(!kept(&viewed, &vis, 100, 1.0), "behind the eye");
    assert!(kept(&all, &vis, 100, 1.0), "behind the eye, no view");
    // Above the wall the far side is seen: kept up to cell 22, not 23.
    vis.update(eye(-20_000.0), DRY);
    let high = set(&vis, -20_000.0, None).expect("swept");
    assert!(kept(&high, &vis, 160, 1.0), "seen over it");
    assert!(kept(&high, &vis, 183, 1.0), "cell 22");
    assert!(!kept(&high, &vis, 184, 1.0), "cell 23");
}

/// The props' cull radius at maximum detail: the fog end over the detail multiplier, times
/// `multiplier + 0.5`, capped at `min(2 × 21504, 36864)` = 36864, in 1536-unit cells rounded up; no
/// depth haze is the cap.
///
/// Fails when the multiplier is applied twice or not removed, the `+ 0.5` is
/// missing, the cap is missing or still 21504, or the cells are floored.
#[test]
fn the_props_cull_radius_follows_the_fog_end_to_the_cap() {
    use super::{PROP_VIEW_CAP, prop_cull_cells, prop_view_cap};
    let m = crate::map_content::sky::MAX_DETAIL_HAZE_MULTIPLIER;
    let fog = |end: f32| [-1.0 / (end * m), 1.0, 0.0, 0.0];
    // 5000 × 2.05 = 10250: 6.67 cells.
    assert_eq!(prop_cull_cells(fog(5000.0)), 7);
    // 10000 × 2.05 = 20500: 13.35 cells, under either cap.
    assert_eq!(prop_cull_cells(fog(10_000.0)), 14);
    // 20000 × 2.05 = 41000: the cap 36864, 24 cells.
    assert_eq!(prop_cull_cells(fog(20_000.0)), 24);
    assert_eq!(prop_cull_cells([0.0, 1.0, 0.0, 0.0]), 24, "no depth haze");
    assert_eq!(PROP_VIEW_CAP, 21_504.0);
    assert_eq!(prop_view_cap(1), 21_504.0);
    assert_eq!(prop_view_cap(2), 36_864.0);
}

/// Maximum detail off: the fog end stands unscaled and gets no `+ 0.5`.
///
/// Fails when the off state still scales by 1.55 or adds the half.
#[test]
fn the_props_cull_radius_without_maximum_detail_is_the_plain_fog_end() {
    use super::{PROP_VIEW_CAP, prop_cull_cells_with};
    let fog = |end: f32| [-1.0 / end, 1.0, 0.0, 0.0];
    // 10000 / 1536 = 6.51 cells.
    assert_eq!(prop_cull_cells_with(fog(10_000.0), 1.0, PROP_VIEW_CAP), 7);
    // 9216 is six cells exactly.
    assert_eq!(prop_cull_cells_with(fog(9216.0), 1.0, PROP_VIEW_CAP), 6);
    // Past 21504 the multiplier-1 cap: 14 cells.
    assert_eq!(prop_cull_cells_with(fog(30_000.0), 1.0, PROP_VIEW_CAP), 14);
}

#[test]
fn a_ridge_hides_the_low_ground_behind_it() {
    let h = ridge();
    let mut vis = MapVis::new(terrain(&h, &[]));
    vis.update(eye(-200.0), DRY);
    for tx in [132, 140, 146, 152] {
        assert_eq!(
            vis.bit(VisType::Normal, 0, cell(tx, EYE_TILE)),
            Some(true),
            "front {tx}"
        );
    }
    for tx in [160, 200, 250] {
        assert_eq!(
            vis.bit(VisType::Normal, 0, cell(tx, EYE_TILE)),
            Some(false),
            "behind {tx}"
        );
    }
    // Props by their 1536-unit cell: tiles 128..144 in front, 192..208 behind.
    assert!(vis.prop(world(136, EYE_TILE)).normal);
    assert!(!vis.prop(world(200, EYE_TILE)).normal);
    // Raising the eye above the wall shows the ground behind it again.
    let update = vis.update(eye(-20_000.0), DRY);
    assert!(update.dirty);
    assert_eq!(vis.bit(VisType::Normal, 0, cell(200, EYE_TILE)), Some(true));
}

#[test]
fn ground_under_the_sea_is_reflected() {
    // The game's z is down: a sea at -50 lies 50 above ground at 0.
    let h = heights(|_, _| 0.0);
    let mut vis = MapVis::new(terrain(&h, &[]));
    let update = vis.update(eye(-500.0), -50.0);
    assert!(update.any_reflected);
    assert_eq!(vis.bit(VisType::Reflected, 0, cell(40, 40)), Some(true));
    assert!(vis.prop(world(40, 40)).reflected);
    // A sea below the ground: nothing on the map is reflected.
    vis.update(eye(-500.0), 100.0);
    assert_eq!(vis.bit(VisType::Reflected, 0, cell(40, 40)), Some(false));
}

/// Reflection visibility within the view: only reflected cells under the view's footprint count.
/// Fails when cells outside the footprint count, the y flip or the window offset is missed, or a
/// pre-sweep or empty footprint skips the reflection.
#[test]
fn any_reflected_counts_only_cells_under_the_footprint() {
    let h = heights(|_, _| 0.0);
    let mut vis = MapVis::new(terrain(&h, &[]));
    let looking = [world(EYE_TILE, EYE_TILE), world(100, 20), world(156, 20)];
    assert!(vis.any_reflected_in(&looking), "before the first sweep");
    vis.update(eye(-500.0), -50.0);
    assert!(vis.any_reflected_in(&looking), "the sea is under the view");
    assert!(vis.any_reflected_in(&[]), "no footprint: drawn");
    // A footprint entirely off the map's west edge (beyond tile 0).
    let off = [
        [-40_000.0, 10_000.0],
        [-30_000.0, 10_000.0],
        [-35_000.0, 12_000.0],
    ];
    assert!(!vis.any_reflected_in(&off), "nothing reflected out there");
    // The sea below the ground: nothing reflected anywhere.
    vis.update(eye(-500.0), 100.0);
    assert!(!vis.any_reflected_in(&looking));
}

#[test]
fn the_sweep_reruns_on_a_new_cell_a_rising_eye_or_a_new_sea() {
    let h = heights(|_, _| -100.0);
    let mut vis = MapVis::new(terrain(&h, &[]));
    assert!(vis.update(eye(-1000.0), DRY).dirty);
    // Same cell, lower eye, same sea: kept.
    assert!(!vis.update(eye(-990.0), DRY).dirty);
    // Rose less than 50 over the first sweep's eye: kept.
    assert!(!vis.update(eye(-1040.0), DRY).dirty);
    // Rose more than 50: swept.
    assert!(vis.update(eye(-1060.0), DRY).dirty);
    assert!(vis.update(eye(-1060.0), DRY + 1.0).dirty);
    let [x, y, z] = eye(-1060.0);
    assert!(vis.update([x + 192.0, y, z], DRY + 1.0).dirty);
}

#[test]
fn the_visdata_floor_lowers_only_the_cell_minimum() {
    let h = heights(|_, _| -100.0);
    let mut floors = vec![[f32::NAN; VIS_CELL_SAMPLES]; 64];
    floors[0][17] = -900.0;
    let vis = MapVis::new(terrain(&h, &floors));
    let block = &vis.blocks[0];
    assert_eq!(block.cells[17].min, -900.0);
    assert_eq!(block.cells[16].min, -340.0);
    assert_eq!(block.cells[17].max, -100.0);
    assert_eq!(block.min, -340.0);
}

#[test]
fn terrain_below_zero_counts_as_zero() {
    let h = heights(|_, _| 500.0);
    let vis = MapVis::new(terrain(&h, &[]));
    assert_eq!(vis.blocks[0].cells[0].max, 0.0);
    assert_eq!(vis.blocks[0].cells[0].min, -240.0);
}

#[test]
fn octant_offsets_match_the_client_table() {
    assert_eq!(octant_offsets(5, 2, true), ([-1, 0], [-1, 0]));
    assert_eq!(octant_offsets(2, 5, false), ([0, -1], [-1, 0]));
    assert_eq!(octant_offsets(0, 5, false), ([-1, -1], [-1, -1]));
    assert_eq!(octant_offsets(-5, 2, true), ([0, 0], [-1, -1]));
    assert_eq!(octant_offsets(-5, 0, true), ([0, -1], [0, -1]));
    assert_eq!(octant_offsets(-2, -5, false), ([-1, 0], [0, -1]));
    assert_eq!(octant_offsets(5, -2, true), ([-1, -1], [0, 0]));
    assert_eq!(octant_offsets(0, -5, false), ([0, 0], [0, 0]));
}
