//! The caster cull: the agent cut and the box-against-cascade test.

use super::{
    math::{V3, dot, narrow, widen},
    uniform::ShadowFrame,
};

/// How far living agents cast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AgentCut {
    /// Where it is measured from: the camera, or what it looks at.
    pub(crate) from: [f32; 3],
    /// An agent whose bound is farther casts nothing; `None`: no agent casts.
    pub(crate) reach: Option<f32>,
}

impl AgentCut {
    /// Whether an agent with `bounds` casts nothing.
    #[must_use]
    pub(crate) fn drops(&self, bounds: ([f32; 3], [f32; 3])) -> bool {
        self.reach
            .is_none_or(|reach| beyond_agent_cut(self.from, bounds, reach))
    }

    /// Its bits, for a kept plan's key.
    #[must_use]
    pub(super) fn bits(&self) -> [u32; 4] {
        let [x, y, z] = self.from.map(f32::to_bits);
        [x, y, z, self.reach.map_or(u32::MAX, f32::to_bits)]
    }
}

/// The test on one bound: farther than `cut` from `eye`, measured from
/// the bound's sphere (`|centre - eye| - radius`).
#[must_use]
pub(crate) fn beyond_agent_cut(eye: [f32; 3], (min, max): ([f32; 3], [f32; 3]), cut: f32) -> bool {
    let (mut radius_sq, mut distance_sq) = (0.0_f32, 0.0_f32);
    for ((lo, hi), at) in min.into_iter().zip(max).zip(eye) {
        let half = (hi - lo) * 0.5;
        let d = f32::midpoint(lo, hi) - at;
        radius_sq += half * half;
        distance_sq += d * d;
    }
    distance_sq.sqrt() - radius_sq.sqrt() > cut
}

/// A world box widened once for [`FrameTest::keeps`] against
/// several frames: its centre and half extents, in f64.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WideBox {
    mid: [f64; 3],
    half: [f64; 3],
}

impl WideBox {
    /// The box `min`..`max`.
    #[must_use]
    pub(crate) fn of(min: [f32; 3], max: [f32; 3]) -> Self {
        Self {
            mid: [
                f64::midpoint(f64::from(min[0]), f64::from(max[0])),
                f64::midpoint(f64::from(min[1]), f64::from(max[1])),
                f64::midpoint(f64::from(min[2]), f64::from(max[2])),
            ],
            half: [
                (f64::from(max[0]) - f64::from(min[0])).abs() * 0.5,
                (f64::from(max[1]) - f64::from(min[1])).abs() * 0.5,
                (f64::from(max[2]) - f64::from(min[2])).abs() * 0.5,
            ],
        }
    }
}

/// The most edges the shadow of a view slice's eight corners has.
const SEEN_EDGES: usize = 8;

/// The part of a cascade's box its view slice covers, seen along the sun. The
/// box is fitted round a sphere, so its texels stay still; the slice itself
/// covers well under half of it. A caster whose sweep along the sun misses the
/// slice shadows nothing in view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeenPart {
    /// The slice's outline across the light: `n.x * right + n.y * up <= d`
    /// for each edge, relative to the box's origin.
    edges: [[f32; 3]; SEEN_EDGES],
    /// The deepest visible point along the sun's travel.
    depth: f32,
    /// How far the part was grown past `corners`.
    margin: f32,
    /// The slice's corners, world.
    corners: [[f32; 3]; SEEN_EDGES],
}

impl SeenPart {
    /// The part under `corners` (right, up, travel from the box's origin; in
    /// the `world` beside them), grown by `margin` world units. `None` for a
    /// slice with no area.
    pub(super) fn of(
        corners: &[V3; SEEN_EDGES],
        world: &[V3; SEEN_EDGES],
        margin: f64,
    ) -> Option<Self> {
        // An edge between two corners is on the outline when every corner
        // lies on its inner side.
        const INSIDE: f64 = 1e-6;
        let mut edges = [[0.0_f32, 0.0, f32::INFINITY]; SEEN_EDGES];
        let mut free = edges.iter_mut();
        for (i, a) in corners.iter().enumerate() {
            for (j, b) in corners.iter().enumerate() {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let len = dx.hypot(dy);
                if i == j || len < 1e-3 {
                    continue;
                }
                let n = [dy / len, -dx / len];
                let d = n[0] * a[0] + n[1] * a[1];
                let slack = INSIDE * (1.0 + d.abs());
                if corners
                    .iter()
                    .all(|c| n[0] * c[0] + n[1] * c[1] <= d + slack)
                {
                    // A full list (corners on one line) keeps what it has: fewer
                    // edges only keep more casters.
                    if let Some(edge) = free.next() {
                        *edge = [narrow(n[0]), narrow(n[1]), narrow(d + margin)];
                    }
                }
            }
        }
        let depth = corners.iter().map(|c| c[2]).fold(f64::MIN, f64::max);
        depth.is_finite().then(|| Self {
            edges,
            depth: narrow(depth + margin),
            margin: narrow(margin),
            corners: world.map(super::math::narrow3),
        })
    }
}

/// The share of a map's radius its view may move by while the map is kept.
pub(super) const KEEP_SLACK: f32 = 0.04;

impl ShadowFrame {
    /// Whether the map drawn for this frame still serves `now`, a later fit of
    /// the same cascade: the same size, and the view moved within the slack the
    /// casters were gathered with ([`KEEP_SLACK`]).
    pub(super) fn serves(&self, now: &Self) -> bool {
        let slack = self.radius * KEEP_SLACK;
        let (Some(drawn), Some(seen)) = (self.seen.as_ref(), now.seen.as_ref()) else {
            return false;
        };
        let near = |a: &[f32; 3], b: &[f32; 3]| {
            a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() <= slack * slack
        };
        self.radius.to_bits() == now.radius.to_bits()
            && near(&self.origin, &now.origin)
            && drawn
                .corners
                .iter()
                .zip(&seen.corners)
                .all(|(a, b)| near(a, b))
    }
}

/// [`ShadowFrame::overlaps`]' frame side widened once, for the
/// many boxes a gather tests against one frame (the same f64 operations,
/// so the same answers).
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameTest {
    origin: [f64; 3],
    axes: [[f64; 3]; 3],
    abs: [[f64; 3]; 3],
    limits: [(f64, f64); 3],
    seen: Option<SeenPart>,
}

impl FrameTest {
    /// `frame`'s test.
    #[must_use]
    pub(crate) fn of(frame: &ShadowFrame) -> Self {
        let r = f64::from(frame.radius);
        let near = if frame.pancake {
            f64::NEG_INFINITY
        } else {
            f64::from(frame.depth[0])
        };
        let axes = frame.axes.map(widen);
        Self {
            origin: widen(frame.origin),
            axes,
            abs: axes.map(|a| a.map(f64::abs)),
            limits: [
                (-r, r),
                (-r, r),
                (
                    near,
                    f64::from(
                        frame
                            .seen
                            .map_or(frame.depth[1], |seen| seen.depth.min(frame.depth[1])),
                    ),
                ),
            ],
            seen: frame.seen,
        }
    }

    /// [`ShadowFrame::overlaps`] for the widened `boxed`.
    #[must_use]
    pub(crate) fn keeps(&self, boxed: &WideBox) -> bool {
        let centre = [
            boxed.mid[0] - self.origin[0],
            boxed.mid[1] - self.origin[1],
            boxed.mid[2] - self.origin[2],
        ];
        let half = boxed.half;
        self.axes
            .iter()
            .zip(&self.abs)
            .zip(self.limits)
            .all(|((&a, abs), (low, high))| {
                let c = dot(centre, a);
                let e = half[0] * abs[0] + half[1] * abs[1] + half[2] * abs[2];
                c + e >= low && c - e <= high
            })
            && self.seen.is_none_or(|seen| {
                let across = |axis: Option<&[f64; 3]>, of: V3| axis.map_or(0.0, |a| dot(of, *a));
                let at = [
                    across(self.axes.first(), centre),
                    across(self.axes.get(1), centre),
                ];
                let [right, up, _] = self.axes;
                seen.edges.iter().all(|&[x, y, d]| {
                    let (x, y) = (f64::from(x), f64::from(y));
                    // The box's own reach along the edge's normal.
                    let reach: f64 = (0..3)
                        .filter_map(|k| {
                            Some((right.get(k)? * x + up.get(k)? * y).abs() * half.get(k)?)
                        })
                        .sum();
                    at[0] * x + at[1] * y - reach <= f64::from(d)
                })
            })
    }
}
