//! Unit tests for the zone scatter's driver, chunk maps, partition and
//! bitmap test.

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    reason = "test fixtures of known sizes, compared exactly"
)]

use super::{
    ChunkMap, ChunkProp, ChunkSlot, IntensityRounding, MapDetail, Partition, ScatterError, bounds,
    intersects, window_scale,
};
use crate::map::WorldRect;

const RECT: WorldRect = WorldRect {
    min_x: -5000.0,
    min_y: -5000.0,
    max_x: 5000.0,
    max_y: 5000.0,
};

/// **The chunk maps' windows** (at size 1):
/// `(WINDOW_DIST / WINDOW_CELL + WINDOW_PAD) · 2` chunks per mip, and the range
/// is the float-to-int of `rect / cell`. "Maximum detail" doubles the windows
/// (the size factor `2`): `(2 · WINDOW_DIST / WINDOW_CELL + WINDOW_PAD) · 2`
/// chunks, and mip 0 takes `2 · 0xF00` as its distance. Fails on a window one
/// table entry off (the window walk, and so every record's order, moves), floor
/// instead of round, a detail that does not reach the chunk maps, or mip 0
/// doubled from its table entry instead of `0xF00`.
#[test]
fn the_chunk_windows_follow_the_client_tables_and_double_at_maximum_detail() {
    let at = |detail| -> Vec<u32> {
        (0..=4)
            .map(|m| ChunkMap::new(RECT, m, IntensityRounding::HalfAway, window_scale(detail)).w)
            .collect()
    };
    assert_eq!(at(MapDetail::Normal), [48, 48, 40, 34, 22]);
    // 7680 / 96 + 4 = 84; 8832 / 192 + 1 = 47; 14592 / 384 + 1 = 39;
    // 24576 / 768 + 1 = 33; 30720 / 1536 + 1 = 21; each times two.
    assert_eq!(at(MapDetail::Maximum), [168, 94, 78, 66, 42]);
    // 5000 / 384 = 13.02 rounds to 13; -5000 / 384 to -13.
    let m2 = ChunkMap::new(RECT, 2, IntensityRounding::HalfAway, 1);
    assert_eq!(m2.range, [-13, -13, 13, 13]);
    // 5000 / 1536 = 3.26: 3, where floor of -3.26 would be -4.
    let m4 = ChunkMap::new(RECT, 4, IntensityRounding::HalfAway, 1);
    assert_eq!(m4.range, [-3, -3, 3, 3]);
}

/// **A chunk map's ring wraps an offset once, and a read past its table is
/// refused**: an out-of-window chunk aliases a slot; one before the window is
/// refused. Fails on a modulo (wraps any distance), no wrap, or an alias
/// treated as empty.
#[test]
fn a_ring_slot_wraps_once_and_refuses_past_the_table() {
    let mut map = ChunkMap::new(RECT, 4, IntensityRounding::HalfAway, 1);
    map.origin = [10, 10];
    assert_eq!(map.slot([10, 10]), Some(0));
    assert_eq!(map.slot([11, 12]), Some(22 * 2 + 1));
    // One window past wraps to the same slot.
    assert_eq!(map.slot([10 + 22, 10]), Some(0));
    // Two windows past wraps once only: column 22 of row 0 is row 1's slot 0.
    assert_eq!(map.slot([10 + 44, 10]), Some(22));
    assert_eq!(map.slot([9, 10]), None);
    map.slots[0] = Some(ChunkSlot {
        props: vec![ChunkProp {
            x: 1.0,
            y: 2.0,
            exclusion: 3.0,
        }],
        mask: 1,
    });
    assert!(map.props([10 + 22, 10]).is_ok_and(|s| s.is_some()));
    assert_eq!(map.props([10, 9]).err(), Some(ScatterError::Ring));
}

/// **The partition counts rows from the map's top and keeps each cell's
/// zones in insertion order** (tail insert; a query reads one cell).
/// Fails on rows from the bottom, a head insert (zone order reversed), or the
/// cell rect's ceil and floor swapped.
#[test]
fn the_partition_counts_rows_from_the_top_in_insertion_order() {
    let rect = WorldRect {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 3072.0,
        max_y: 3072.0,
    };
    let mut p = Partition::new(rect, IntensityRounding::HalfAway).expect("2 x 2");
    assert_eq!(p.dims, [2, 2]);
    // Near the bottom-left: row 1 (the lower row), column 0.
    p.insert(0, [100.0, 100.0, 200.0, 200.0]).expect("inserts");
    p.insert(1, [0.0, 0.0, 3072.0, 3072.0]).expect("inserts");
    // Straddles the column boundary on the top row only.
    p.insert(2, [1500.0, 3000.0, 1600.0, 3050.0])
        .expect("inserts");
    assert_eq!(p.query(0, 1), [0, 1]);
    assert_eq!(p.query(0, 0), [1, 2]);
    assert_eq!(p.query(1, 0), [1, 2]);
    assert_eq!(p.query(1, 1), [1]);
    assert_eq!(p.query(2, 0), []);
    // Outside the map: never inserted.
    p.insert(3, [4000.0, 0.0, 5000.0, 100.0]).expect("inserts");
    assert!(p.cells.iter().all(|c| !c.contains(&3)));
}

/// A zone bitmap of `w` x `rows` cells from 2-bit states, high bits first.
fn bitmap(cells: &[u8]) -> Vec<u8> {
    cells
        .chunks(4)
        .map(|q| q.iter().fold(0_u8, |b, &c| (b << 2) | c) << (2 * (4 - q.len())))
        .collect()
}

/// **A chunk meets a zone by its 2-bit bitmap**: any partial
/// cell is 1; all-inside cells are 3 only when the chunk lies wholly in the
/// bitmap, else 1; no cell inside is 0. A mip-`m` chunk spans
/// `2^(m-1)` cells. Fails on inside without the whole-chunk test (the
/// containment test skipped at a bitmap edge), partial read as inside, or cells
/// counted from the wrong end of the byte.
#[test]
fn a_chunk_meets_a_zone_by_its_bitmap() {
    // 4 x 2 cells at (0, 0): row 0 inside, inside, partial, outside; row 1
    // inside x 4.
    let bits = bitmap(&[3, 3, 1, 0, 3, 3, 3, 3]);
    let rect = [0, 0, 4, 2];
    // Mip 2: 2 x 2 cells per chunk. Chunk (0, 0) covers cells 0-1 x 0-1.
    assert_eq!(intersects(&bits, 0, rect, 2, [0, 0]), Ok(3));
    // Chunk (1, 0) covers the partial cell.
    assert_eq!(intersects(&bits, 0, rect, 2, [1, 0]), Ok(1));
    // Mip 1: one cell per chunk; cell (3, 0) is outside.
    assert_eq!(intersects(&bits, 0, rect, 1, [3, 0]), Ok(0));
    assert_eq!(intersects(&bits, 0, rect, 1, [3, 1]), Ok(3));
    // Mip 3: 4 x 4 cells; the bitmap covers only half of it, so even the
    // inside cells of chunk (0, 0) ... meet a partial one first.
    assert_eq!(intersects(&bits, 0, rect, 3, [0, 0]), Ok(1));
    // An all-inside bitmap smaller than the chunk is 1, not 3.
    let inside = bitmap(&[3, 3, 3, 3]);
    assert_eq!(intersects(&inside, 0, [0, 0, 4, 1], 2, [0, 0]), Ok(1));
    // Outside the bitmap rect: 0 without a read.
    assert_eq!(intersects(&[], 0, rect, 2, [5, 5]), Ok(0));
    assert_eq!(
        intersects(&[], 0, rect, 2, [0, 0]),
        Err(ScatterError::Bitmap)
    );
}

/// The zone place's bounds are the vertices' min and max.
#[test]
fn zone_bounds_are_the_vertex_extremes() {
    assert_eq!(
        bounds(&[[1.0, 5.0], [-2.0, 3.0], [4.0, -1.0]]),
        [-2.0, -1.0, 4.0, 5.0]
    );
}
