//! A painter-sorted band rescheduled into runs of one pipeline, with the same pixels.

use super::painter::{Footprint, WHOLE_SCREEN, overlaps};
use crate::mesh::MeshDraw;

/// Cells per side of the NDC grid [`batch_painter`] finds overlapping pairs
/// with.
pub(super) const GRID: usize = 16;

/// The grid cells footprint `print` covers, `[x0, x1] x [y0, y1]` inclusive;
/// a part off screen clamps to the edge cells, so two overlapping footprints
/// always share one.
pub(super) fn grid_cells(print: Footprint) -> ([usize; 2], [usize; 2]) {
    let cell = |v: f32| {
        let scaled = (f32::midpoint(v, 1.0) * f32_of(GRID)).floor();
        if scaled.is_nan() || scaled < 0.0 {
            0
        } else {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0..GRID-1 just below"
            )]
            let at = scaled.min(f32_of(GRID - 1)) as usize;
            at
        }
    };
    (
        [cell(print[0]), cell(print[2])],
        [cell(print[1]), cell(print[3])],
    )
}

/// A small count as `f32`.
#[allow(
    clippy::cast_precision_loss,
    reason = "the grid side is far below f32's exact range"
)]
pub(super) const fn f32_of(n: usize) -> f32 {
    n as f32
}

/// A painter bucket (far to near) rescheduled into runs of one pipeline with
/// the SAME pixels: every pair that can share a pixel (overlapping footprints)
/// keeps its far-to-near order, and among the draws whose farther overlappers
/// are all recorded, the scheduler keeps taking the current pipeline's
/// farthest before switching to the farthest draw's pipeline. Draws that
/// cannot share a pixel commute (depth and blend act per pixel).
///
/// Why it is a schedule and not an append: vulkano's command-buffer
/// `build()` costs per COMMAND with every resource the bindless set names, so
/// the frame follows the run count.
/// On map 214476: 253 commands; `build()` 31-41 ms of a 47 ms frame,
/// the GPU 4 ms.
///
/// Returns the bucket's indices in recording order.
pub(super) fn batch_painter(bucket: &[(MeshDraw<'_>, Footprint)]) -> Vec<usize> {
    use std::collections::BTreeSet;
    let n = bucket.len();
    // Each draw's pipeline as a small index, hashed once
    // here (the loop below hashed the key on every lookup).
    let mut interned: crate::fast_hash::FastMap<crate::mesh::PipelineKey, usize> =
        crate::fast_hash::FastMap::default();
    let keys: Vec<usize> = bucket
        .iter()
        .map(|(draw, _)| {
            let air = crate::world_order::fogs_itself(draw.band);
            let state = (draw.blend, draw.depth, draw.cull, air);
            let key = draw.mesh.pipeline_key_with(state);
            let next = interned.len();
            *interned.entry(key).or_insert(next)
        })
        .collect();
    let prints: Vec<Footprint> = bucket.iter().map(|(_, print)| *print).collect();
    let (after, waiting) = painter_edges(&prints);
    let mut waiting = waiting;
    let mut by_key: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); interned.len()];
    let mut ready: BTreeSet<usize> = BTreeSet::new();
    for (i, (&count, &key)) in waiting.iter().zip(&keys).enumerate() {
        if count == 0 {
            if let Some(held) = by_key.get_mut(key) {
                held.insert(i);
            }
            ready.insert(i);
        }
    }
    let mut order = Vec::with_capacity(n);
    let mut current: Option<usize> = None;
    while let Some(&farthest) = ready.first() {
        let key = current
            .filter(|&key| by_key.get(key).is_some_and(|held| !held.is_empty()))
            .or_else(|| keys.get(farthest).copied());
        current = key;
        let Some(i) = key
            .and_then(|key| by_key.get_mut(key))
            .and_then(BTreeSet::pop_first)
        else {
            break;
        };
        ready.remove(&i);
        order.push(i);
        for &j in after.get(i).map_or(&[][..], Vec::as_slice) {
            if let Some(count) = waiting.get_mut(j) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    if let Some(held) = keys.get(j).and_then(|&key| by_key.get_mut(key)) {
                        held.insert(j);
                    }
                    ready.insert(j);
                }
            }
        }
    }
    // Unreachable (the edges only run far -> near, so some draw is always
    // ready), and still never a lost draw: any left go last, in caller order.
    let mut placed = vec![false; n];
    for &i in &order {
        if let Some(seen) = placed.get_mut(i) {
            *seen = true;
        }
    }
    order.extend((0..n).filter(|&i| !placed.get(i).copied().unwrap_or(true)));
    order
}

/// [`batch_painter`]'s edges far -> near between overlapping `prints` (one
/// bucket's footprints, in draw order): `after[i]` the later draws that meet
/// draw `i`, ascending, and `waiting[j]` how many earlier draws meet draw `j`.
/// Found through the grid. The grid's members in one flat
/// array, cell by cell in draw order; draw `j` meets the members before it.
///
/// An earlier draw is tested against draw `j` once, the first time
/// they share a cell (its stamp marks it met), not once per shared cell: a
/// pair's overlap does not depend on the cell, so the edges are the same. Map
/// 289960 met ~140k members a frame for 441 painted draws, each reading the
/// earlier draw's footprint out of its ~170-byte queue entry; the footprints
/// are now one 16-byte array.
pub(super) fn painter_edges(prints: &[Footprint]) -> (Vec<Vec<usize>>, Vec<usize>) {
    let n = prints.len();
    let spans: Vec<([usize; 2], [usize; 2])> =
        prints.iter().map(|print| grid_cells(*print)).collect();
    let mut starts = vec![0_usize; GRID * GRID + 1];
    for &([x0, x1], [y0, y1]) in &spans {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let at = y.saturating_mul(GRID).saturating_add(x).saturating_add(1);
                if let Some(count) = starts.get_mut(at) {
                    *count = count.saturating_add(1);
                }
            }
        }
    }
    for at in 1..starts.len() {
        let before = starts.get(at.wrapping_sub(1)).copied().unwrap_or(0);
        if let Some(here) = starts.get_mut(at) {
            *here = here.saturating_add(before);
        }
    }
    let mut members = vec![usize::MAX; starts.last().copied().unwrap_or(0)];
    let mut filled: Vec<usize> = starts.clone();
    let mut stamp = vec![usize::MAX; n];
    let mut waiting = vec![0_usize; n];
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (j, &([x0, x1], [y0, y1])) in spans.iter().enumerate() {
        let print = prints.get(j).copied().unwrap_or(WHOLE_SCREEN);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let at = y.saturating_mul(GRID).saturating_add(x);
                let (Some(&first), Some(end)) = (starts.get(at), filled.get_mut(at)) else {
                    continue;
                };
                let cell = members.get(first..*end).unwrap_or_default();
                for &i in cell {
                    let Some(met) = stamp.get_mut(i).filter(|met| **met != j) else {
                        continue;
                    };
                    *met = j;
                    if prints.get(i).is_some_and(|p| overlaps(*p, print))
                        && let (Some(edges), Some(count)) = (after.get_mut(i), waiting.get_mut(j))
                    {
                        edges.push(j);
                        *count = count.saturating_add(1);
                    }
                }
                if let Some(slot) = members.get_mut(*end) {
                    *slot = j;
                }
                *end = end.saturating_add(1);
            }
        }
    }
    (after, waiting)
}

#[cfg(test)]
mod painter_edges_tests {
    #![allow(clippy::indexing_slicing, reason = "test fixture")]
    use super::{Footprint, GRID, WHOLE_SCREEN, grid_cells, overlaps, painter_edges};

    /// The edge search as it stood before (every shared cell re-tested
    /// the pair; a pair was stamped only when it made an edge): the reference.
    fn edges_per_cell(prints: &[Footprint]) -> (Vec<Vec<usize>>, Vec<usize>) {
        let n = prints.len();
        let spans: Vec<_> = prints.iter().map(|p| grid_cells(*p)).collect();
        let mut cells: Vec<Vec<usize>> = vec![Vec::new(); GRID * GRID];
        let mut stamp = vec![usize::MAX; n];
        let mut waiting = vec![0_usize; n];
        let mut after: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (j, &([x0, x1], [y0, y1])) in spans.iter().enumerate() {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let at = y.saturating_mul(GRID).saturating_add(x);
                    for &i in &cells[at] {
                        if stamp[i] != j && overlaps(prints[i], prints[j]) {
                            stamp[i] = j;
                            after[i].push(j);
                            waiting[j] = waiting[j].saturating_add(1);
                        }
                    }
                    cells[at].push(j);
                }
            }
        }
        (after, waiting)
    }

    /// A seeded footprint: small, large, off screen, whole screen or NaN.
    fn print(state: &mut u64) -> Footprint {
        let mut next = || {
            *state ^= *state << 13;
            *state ^= *state >> 7;
            *state ^= *state << 17;
            #[allow(clippy::cast_precision_loss, reason = "a test value")]
            let unit = (*state >> 11) as f32 / (1_u64 << 53) as f32;
            unit
        };
        let kind = next();
        if kind < 0.05 {
            return WHOLE_SCREEN;
        }
        if kind < 0.07 {
            return [f32::NAN, -0.5, 0.5, 0.5];
        }
        let span = if kind < 0.3 { 1.5 } else { 0.2 };
        let x = next().mul_add(3.0, -1.5);
        let y = next().mul_add(3.0, -1.5);
        [x, y, x + next() * span, y + next() * span]
    }

    /// **One test per pair gives the edges the per-cell search gave**, over 60
    /// seeded buckets of 1..700 footprints (whole-screen, NaN, off-screen and
    /// wide ones among them). Fails on the pair not marked met on its first
    /// shared cell (a wide footprint meets an earlier one in several cells):
    /// duplicate edges, `waiting` too high.
    #[test]
    fn one_test_per_pair_finds_the_per_cell_edges() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for round in 0..60_usize {
            let n = 1 + (round * 37) % 700;
            let prints: Vec<Footprint> = (0..n).map(|_| print(&mut state)).collect();
            assert_eq!(
                painter_edges(&prints),
                edges_per_cell(&prints),
                "round {round}, {n} footprints"
            );
        }
    }
}
