//! Unit tests for the scatter's terrain gate.

#![allow(
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "a 32 x 32 fixture"
)]

use super::{Ground, PLACE_REJECT};
use crate::map::terrain::{BLOCK_SHADOW_LEN, PARAMS_RECORD_LEN, TERRAIN_MAGIC, TERRAIN_VERSION};
use crate::map::{TerrainChunk, WorldRect};

/// The grid's side.
const DIM: u32 = 32;
/// The map rect: one block, 3072 square, from the origin.
const RECT: WorldRect = WorldRect {
    min_x: 0.0,
    min_y: 0.0,
    max_x: 3072.0,
    max_y: 3072.0,
};
/// Tile type 1's flags: water.
const WATER_TYPE: u8 = 1;

/// A stage-2 terrain record.
fn record(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&u32::try_from(body.len()).expect("small").to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A 32 x 32 terrain: `heights[y][x]` (row 0 at the top) and tile types,
/// with tile type 1 = water.
fn terrain(heights: &dyn Fn(u32, u32) -> f32, tiles: &dyn Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut params = Vec::new();
    params.extend_from_slice(&DIM.to_le_bytes());
    params.extend_from_slice(&DIM.to_le_bytes());
    params.extend_from_slice(&24576.0_f32.to_le_bytes());
    params.extend_from_slice(&1.0_f32.to_le_bytes());
    params.extend_from_slice(&0_u16.to_le_bytes());
    params.extend_from_slice(&1.0_f32.to_le_bytes());
    params.extend_from_slice(&1.0_f32.to_le_bytes());
    assert_eq!(params.len(), PARAMS_RECORD_LEN);
    let (mut h, mut t) = (Vec::new(), Vec::new());
    for y in 0..DIM {
        for x in 0..DIM {
            h.extend_from_slice(&heights(x, y).to_le_bytes());
            t.push(tiles(x, y));
        }
    }
    let cells = usize::try_from(DIM * DIM).expect("small");
    let mut blocks = 0_u32.to_le_bytes().to_vec();
    blocks.extend_from_slice(&[0_u8; BLOCK_SHADOW_LEN]);
    let mut out = TERRAIN_MAGIC.to_le_bytes().to_vec();
    out.extend_from_slice(&TERRAIN_VERSION.to_le_bytes());
    out.extend(record(0, &params));
    out.extend(record(1, &h));
    out.extend(record(2, &t));
    out.extend(record(4, &[2, 0, 0]));
    out.extend(record(5, &[2, 0x00, 0x02]));
    out.extend(record(3, &vec![0_u8; cells / 4]));
    out.extend(record(9, &vec![0_u8; cells]));
    out.extend(record(7, &blocks));
    out.extend(record(0xFF, &[]));
    out
}

fn flat(_: u32, _: u32) -> f32 {
    0.0
}

fn dry(_: u32, _: u32) -> u8 {
    0
}

fn gate(bytes: &[u8], p: [f32; 2], r: f32, place: f32, flags: u32) -> u32 {
    let t = TerrainChunk::parse(bytes).expect("parses");
    Ground::new(t, RECT)
        .place_flags(p, r, place, flags)
        .expect("no assert")
}

/// **Off the map is a reject; the upper edges are exclusive.** Fails on `<=`
/// for `<` on the far edges.
#[test]
fn the_gate_rejects_off_the_map() {
    let bytes = terrain(&flat, &dry);
    assert_eq!(gate(&bytes, [3072.0, 10.0], 1.0, 100.0, 0), PLACE_REJECT);
    assert_eq!(gate(&bytes, [10.0, 3072.0], 1.0, 100.0, 0), PLACE_REJECT);
    assert_eq!(gate(&bytes, [-0.5, 10.0], 1.0, 100.0, 0), PLACE_REJECT);
    assert_eq!(gate(&bytes, [0.0, 0.0], 1.0, 100.0, 0), 0);
}

/// **The footprint reaches 96 further east and south** (`p ± r`, then `+96`
/// on `x1`, `−96` on `y0`; rows from the top): around `(1000, 2000)`, `r =
/// 10`, the cells are columns 10–11, rows 11–12. Fails on the `+96`/`−96` on
/// the wrong sides, or rows from the bottom.
#[test]
fn the_footprint_reaches_further_east_and_south() {
    let at = |cx: u32, cy: u32| {
        let bytes = terrain(&flat, &move |x, y| {
            u8::from(x == cx && y == cy) * WATER_TYPE
        });
        gate(&bytes, [1000.0, 2000.0], 10.0, 100.0, 0)
    };
    assert_eq!(at(11, 12), PLACE_REJECT);
    assert_eq!(at(10, 11), PLACE_REJECT);
    assert_eq!(at(12, 11), 0);
    assert_eq!(at(9, 11), 0);
    assert_eq!(at(10, 10), 0);
    assert_eq!(at(10, 13), 0);
    // Water allowed.
    let bytes = terrain(&flat, &|x, y| u8::from(x == 11 && y == 12) * WATER_TYPE);
    assert_eq!(gate(&bytes, [1000.0, 2000.0], 10.0, 100.0, 0x200), 0);
}

/// **The three height arms** over the footprint: by default reject a height
/// above `place − 16`; `0xC0` below `place`; `0x100` below `place + 120`;
/// `0x1` none. Fails when an arm's comparison is reversed or its margin moved.
#[test]
fn the_height_arms() {
    // Everywhere `base`, `h` at cell (10, 12) of the footprint.
    let bytes =
        |base: f32, h: f32| terrain(&move |x, y| if x == 10 && y == 12 { h } else { base }, &dry);
    let p = [1000.0, 2000.0];
    assert_eq!(gate(&bytes(0.0, 84.0), p, 10.0, 100.0, 0), 0);
    assert_eq!(gate(&bytes(0.0, 84.5), p, 10.0, 100.0, 0), PLACE_REJECT);
    assert_eq!(gate(&bytes(0.0, 84.5), p, 10.0, 100.0, 0x1), 0);
    assert_eq!(gate(&bytes(150.0, 100.0), p, 10.0, 100.0, 0x40), 0);
    assert_eq!(
        gate(&bytes(150.0, 99.5), p, 10.0, 100.0, 0x40),
        PLACE_REJECT
    );
    assert_eq!(gate(&bytes(300.0, 220.0), p, 10.0, 100.0, 0x100), 0);
    assert_eq!(
        gate(&bytes(300.0, 219.5), p, 10.0, 100.0, 0x100),
        PLACE_REJECT
    );
}

/// **The normal is one of the cell's two triangles, by `fx <= fy`**:
/// with only the cell's far corner `(x+1, y+1)` raised, a
/// point nearer the top-left diagonal half reads the flat triangle and
/// passes the steep gate; one in the other half reads the tilted one and
/// is refused — and the flat gate is the mirror. Fails on the comparison
/// reversed, or `D` read for `A`.
#[test]
fn the_normal_takes_the_triangle_under_the_point() {
    let bytes = terrain(&|x, y| if x == 6 && y == 6 { 960.0 } else { 0.0 }, &dry);
    // Cell (5, 5): x 480..576, y from the top 2592..2496.
    let upper = [490.0, 2502.0];
    let lower = [570.0, 2582.0];
    let steep = 0x10 | 0x1;
    let flat_gate = 0x08 | 0x1;
    assert_eq!(gate(&bytes, upper, 1.0, 0.0, steep), 0);
    assert_eq!(gate(&bytes, lower, 1.0, 0.0, steep), PLACE_REJECT);
    assert_eq!(gate(&bytes, upper, 1.0, 0.0, flat_gate), PLACE_REJECT);
    assert_eq!(gate(&bytes, lower, 1.0, 0.0, flat_gate), 0);
}
