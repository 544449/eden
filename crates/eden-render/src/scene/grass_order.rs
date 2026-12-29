//! The grass in the client's painter order while the frame has no OIT pair.
//!
//! The client queues each plant as a draw of its own, so a band's plants go
//! down far to near whatever their kind. A kind here is one instanced draw
//! ([`super::Scene::add_instance`]) and stood at its farthest plant: when a
//! plant far away came into view its whole kind moved in the order, and the
//! nearly clear texels of its near tufts, which write depth, hid the tufts
//! behind them from one frame to the next. The kinds are merged by plant
//! instead: runs of plants of one kind, one instanced draw each.

use std::ops::Range;

/// Plants nearer than this are merged exactly.
const EXACT: f32 = 2048.0;
/// OURS: from [`EXACT`] on, the plants of one slab of this depth go kind by
/// kind, for fewer draws: a tuft is a few pixels there.
const SLAB: f32 = 512.0;

/// A depth's place in the order: larger is drawn earlier.
pub(super) fn place(depth: f32) -> i32 {
    super::record::total_key(if depth < EXACT {
        depth
    } else {
        (depth / SLAB).floor() * SLAB
    })
}

/// The drawing order of the plants of several kinds, `kinds[k]` the depths of
/// kind `k`'s plants far to near: runs `(k, plants)`, far to near.
pub(super) fn runs<I: Iterator<Item = f32>>(
    kinds: impl Iterator<Item = I>,
) -> Vec<(usize, Range<usize>)> {
    let mut order: Vec<(i32, usize, usize)> = Vec::new();
    for (k, depths) in kinds.enumerate() {
        order.extend(depths.enumerate().map(|(i, depth)| (place(depth), k, i)));
    }
    order.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut out: Vec<(usize, Range<usize>)> = Vec::new();
    for (_, k, i) in order {
        match out.last_mut() {
            Some((last, run)) if *last == k && run.end == i => run.end = i.saturating_add(1),
            _ => out.push((k, i..i.saturating_add(1))),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{EXACT, SLAB, runs};

    fn order(kinds: &[&[f32]]) -> Vec<(usize, std::ops::Range<usize>)> {
        runs(kinds.iter().map(|k| k.iter().copied()))
    }

    /// **The near plants go far to near across the kinds, and a plant far away
    /// moves none of them.** Catches a kind kept whole at its farthest plant.
    #[test]
    fn a_far_plant_moves_no_near_one() {
        let near = order(&[&[900.0, 300.0], &[600.0, 500.0]]);
        assert_eq!(near, [(0, 0..1), (1, 0..2), (0, 1..2)]);
        let far = order(&[&[900.0, 300.0], &[6794.0, 600.0, 500.0]]);
        assert_eq!(far, [(1, 0..1), (0, 0..1), (1, 1..3), (0, 1..2)]);
    }

    /// **Far away, a slab's plants go kind by kind; the slabs stay far to
    /// near and every plant is drawn once.** Catches an exact merge everywhere
    /// (thousands of draws), or a slab reaching below [`EXACT`].
    #[test]
    fn a_far_slab_goes_kind_by_kind() {
        let at = |slab: f32, in_it: f32| slab.mul_add(SLAB, EXACT + in_it);
        let a = [at(1.0, 90.0), at(0.0, 90.0), at(0.0, 10.0), EXACT - 1.0];
        let b = [at(0.0, 50.0), EXACT - 0.5, EXACT - 2.0];
        assert_eq!(
            order(&[&a, &b]),
            [(0, 0..3), (1, 0..2), (0, 3..4), (1, 2..3)]
        );
    }
}
