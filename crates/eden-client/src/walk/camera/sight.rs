//! The follow camera's occlusion pull-in:
//! the sight intersect (mask `0x4`) over the map's `Sight` chunk
//! (`eden_assets::map::SightChunk`) — the first entry of the look-at → eye
//! segment into a convex hull of class `0x4`, as a fraction of the segment.
//!
//! - The intersect: the
//!   `from == to` early out; mask `0x10` (terrain) is the audio's, not the
//!   camera's, and is not built.
//! - The query: mask
//!   `0` → `8`, `frac = 1`, the minimum over every hull the walk reaches.
//! - The k-d walk: X then Y alternating, the straddling
//!   segment split at the plane; every node's own instances tested. Eden
//!   walks with its own stack (the result is order-free).
//! - The narrow phase: the segment into the instance's
//!   space (world → local, row-major, never transposed), the hull's class
//!   and state gates. Eden drops the per-instance query stamp (the
//!   same `min`).
//! - The segment-hull clip, with `EPS = 1e-8`.
//!
//! The per-instance state (the sight state update, `StoC` 273) is [`state`]:
//! a hull with flag `0x1` blocks only while its instance is `1`, one with
//! `0x2` only while it is `2`, and neither in state `0` (the map's load,
//! before its first 273). **Eden's**: a non-finite plane or matrix is
//! skipped (the client would follow NaN branches; retail has none).
//!
//! **Precision:** `f32` per operation in the client's order (the dot stored
//! before `+ d`; left to right sums).

use eden_assets::map::{Hull, KdNode, SightChunk};

pub mod state;

/// The map's `Sight` chunk and its per-instance state array
/// ([`state::SightState::states`]), as the camera's query reads them.
#[derive(Debug, Clone, Copy)]
pub struct CameraSight<'a> {
    /// The chunk.
    pub chunk: &'a SightChunk,
    /// Per instance; missing entries read `0`.
    pub state: &'a [u32],
}

/// The camera's class mask.
pub const SIGHT_MASK_CAMERA: u32 = 0x4;
/// What mask `0` means.
pub const SIGHT_MASK_DEFAULT: u32 = 0x8;
/// The two class bits a hull's flags are tested against.
pub const SIGHT_CLASS_MASK: u32 = 0xC;
/// The segment-hull clip's bias.
pub const CLIP_EPSILON: f32 = 1e-8;
/// The instance state a [`Hull::FLAG_STATE_1`] hull needs ("open").
const STATE_1: u32 = 1;
/// The instance state a [`Hull::FLAG_STATE_2`] hull needs ("closed").
const STATE_2: u32 = 2;

/// The sight intersect: the entry fraction of the first qualifying hull along
/// `from → to`, `None` for no hit. `state` is the per-instance state array
/// (missing entries read `0`).
#[must_use]
pub fn sight_intersect(
    chunk: &SightChunk,
    state: &[u32],
    from: [f32; 3],
    to: [f32; 3],
    mask: u32,
) -> Option<f32> {
    #[allow(clippy::float_cmp, reason = "the client's three exact compares")]
    if from == to {
        return None;
    }
    chunk.root()?;
    let mask = if mask == 0 { SIGHT_MASK_DEFAULT } else { mask };
    let mut frac = 1.0_f32;
    // (node, p0, p1, axis is X)
    let mut stack: Vec<(u32, [f32; 3], [f32; 3], bool)> = vec![(0, from, to, true)];
    while let Some((mut index, p0, p1, mut axis_x)) = stack.pop() {
        while let Some(node) = chunk.nodes.get(usize_of(index)) {
            narrow_phase(chunk, node, state, from, to, mask, &mut frac);
            let axis = usize::from(!axis_x);
            #[allow(clippy::indexing_slicing, reason = "axis is 0 or 1")]
            let (a0, a1) = (p0[axis] - node.split, p1[axis] - node.split);
            let next = if a0 > 0.0 && a1 > 0.0 {
                node.high_child()
            } else if a0 > 0.0 || a0.is_nan() || a1 > 0.0 {
                // Straddles: split the steering segment at the plane.
                let f = a0 / (a0 - a1);
                let m = [
                    (p1[0] - p0[0]) * f + p0[0],
                    (p1[1] - p0[1]) * f + p0[1],
                    (p1[2] - p0[2]) * f + p0[2],
                ];
                let (low, high) = if a0 < a1 {
                    ((p0, m), (m, p1))
                } else {
                    ((m, p1), (p0, m))
                };
                for (child, (s0, s1)) in [(node.low_child(), low), (node.high_child(), high)] {
                    if let Some(child) = child {
                        stack.push((child, s0, s1, !axis_x));
                    }
                }
                break;
            } else {
                node.low_child()
            };
            let Some(next) = next else {
                break;
            };
            // Down a one-sided branch the steering segment is unchanged.
            index = next;
            axis_x = !axis_x;
        }
    }
    (frac < 1.0).then_some(frac)
}

/// `usize` from a `u32` index (every target Eden builds for is ≥ 32-bit).
fn usize_of(i: u32) -> usize {
    usize::try_from(i).unwrap_or(usize::MAX)
}

/// The narrow phase: each of the node's instances, its hulls.
fn narrow_phase(
    chunk: &SightChunk,
    node: &KdNode,
    state: &[u32],
    from: [f32; 3],
    to: [f32; 3],
    mask: u32,
    frac: &mut f32,
) {
    for &idx in chunk.instances_of(node) {
        let Some(inst) = chunk.instances.get(usize_of(idx)) else {
            continue;
        };
        let m = inst.world_to_local;
        if m.iter().any(|v| !v.is_finite()) {
            continue;
        }
        let l0 = transform(&m, from);
        let l1 = transform(&m, to);
        let st = state.get(usize_of(idx)).copied().unwrap_or(0);
        let Some(list) = chunk.hull_lists.get(usize_of(inst.list)) else {
            continue;
        };
        for &h in chunk.hulls_of(list) {
            let Some(hull) = chunk.hulls.get(usize_of(h)) else {
                continue;
            };
            let f = hull.flags;
            if f & mask & SIGHT_CLASS_MASK == 0
                || (f & Hull::FLAG_STATE_1 != 0 && st != STATE_1)
                || (f & Hull::FLAG_STATE_2 != 0 && st != STATE_2)
            {
                continue;
            }
            if let Some(t) = clip_segment_hull(chunk, hull, l0, l1)
                && t < *frac
            {
                *frac = t;
            }
        }
    }
}

/// The world → local 3 × 4 affine, row-major, left-to-right sums.
fn transform(m: &[f32; 12], p: [f32; 3]) -> [f32; 3] {
    let row = |r: usize| {
        let at = |i: usize| {
            m.get(r.saturating_mul(4).saturating_add(i))
                .copied()
                .unwrap_or(0.0)
        };
        p[0] * at(0) + p[1] * at(1) + p[2] * at(2) + at(3)
    };
    [row(0), row(1), row(2)]
}

/// The segment-hull clip: the entry `t` in `[0, 1]` of `p0 → p1` into the hull
/// (`n·p + d <= 0` inside), `None` for a miss.
#[must_use]
pub fn clip_segment_hull(
    chunk: &SightChunk,
    hull: &Hull,
    p0: [f32; 3],
    p1: [f32; 3],
) -> Option<f32> {
    let planes = chunk.planes_of(hull);
    if planes.is_empty() {
        return None;
    }
    let mut t_enter = -1.0_f32;
    let mut t_exit = 1.0_f32;
    let mut starts_out = false;
    let mut ends_out = false;
    for plane in planes {
        let [nx, ny, nz] = plane.normal;
        if ![nx, ny, nz, plane.distance].iter().all(|v| v.is_finite()) {
            return None;
        }
        let dot = |p: [f32; 3]| nx * p[0] + ny * p[1] + nz * p[2];
        let d0 = dot(p0) + plane.distance;
        let d1 = dot(p1) + plane.distance;
        if d0 > 0.0 {
            if d1 > 0.0 {
                return None;
            }
            starts_out = true;
        }
        if d1 > 0.0 {
            ends_out = true;
        }
        if d0 >= 0.0 || d1 >= 0.0 {
            if d0 <= d1 {
                let tt = (d0 + CLIP_EPSILON) / (d0 - d1);
                if tt < t_exit {
                    t_exit = tt;
                }
            } else {
                let tt = (d0 - CLIP_EPSILON) / (d0 - d1);
                if tt > t_enter {
                    t_enter = tt;
                }
            }
        }
    }
    (starts_out && (t_enter < t_exit || !ends_out) && t_enter > -1.0).then_some(t_enter.max(0.0))
}
