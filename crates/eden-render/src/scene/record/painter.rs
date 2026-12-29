//! Where a draw stands in a painter-sorted band: its distance, its sibling key and the screen it covers.

use super::cull::leaves_box;
use crate::mesh::DrawBand;

/// A draw's painter keys for [`queue_order`]: its `distance` and
/// [`sibling_key`], and its [`footprint`] of `bounds` grown by `reach`
/// ([`WHOLE_SCREEN`] for a posed part, whose palette leaves its loaded box).
/// Only a painter-sorted band reads the sibling key and the footprint
/// (`sorted`; the sort, `batch_painter`, the translated parts' places), so
/// elsewhere they are left at `0` and [`WHOLE_SCREEN`] uncomputed.
pub(super) fn painter_keys(
    (sorted, sight): (bool, Sight<'_>),
    part: &crate::scene::SubjectPart,
    (distance, bounds, reach): (f32, ([f32; 3], [f32; 3]), f32),
) -> (PainterKey, Footprint) {
    if !sorted {
        return ((distance, 0.0), WHOLE_SCREEN);
    }
    let print = part_print(sight.view_proj, part, bounds, reach);
    (painter_key(sight, part, distance), print)
}

/// The screen `part` covers over `bounds` grown by `reach`: [`WHOLE_SCREEN`]
/// for one that [`leaves_box`].
pub(super) fn part_print(
    view_proj: &[f32; 16],
    part: &crate::scene::SubjectPart,
    bounds: ([f32; 3], [f32; 3]),
    reach: f32,
) -> Footprint {
    if leaves_box(part) {
        WHOLE_SCREEN
    } else {
        footprint(view_proj, bounds, reach)
    }
}

/// A draw's place in a painter-sorted band: its [`queue_distance`] and its
/// [`sibling_key`].
pub(in crate::scene) type PainterKey = (f32, f32);

/// Where the painter order is taken from: the eye, the view projection and the
/// [`tied_hazes`].
#[derive(Clone, Copy)]
pub(super) struct Sight<'a> {
    pub(super) eye: [f32; 3],
    pub(super) view_proj: &'a [f32; 16],
    pub(super) hazes: &'a [Haze],
}

/// The nearest see-through prop part of a band among those tied at the eye:
/// the band and the part's [`view_distance_sq`].
pub(super) type Haze = (DrawBand, f32);

/// Whether `part` only adds light.
pub(super) fn adds_light(part: &crate::scene::SubjectPart) -> bool {
    !part.depth.write
        && part
            .appearance
            .blend
            .is_some_and(|blend| blend.dst == crate::mesh::BlendFactor::One)
}

/// Of each band's `parts` that cover the light behind them as a whole (no
/// cut-out) and whose bound reaches behind the eye, the nearest.
pub(super) fn tied_hazes<'a>(
    at: ([f32; 3], &[f32; 16]),
    parts: impl Iterator<Item = &'a crate::scene::SubjectPart>,
) -> Vec<Haze> {
    let mut hazes: Vec<Haze> = Vec::new();
    for part in parts.filter(|part| {
        part.sort_bound.is_some()
            && part.band.sorted_by_distance()
            && (part.soft == crate::scene::types::SoftAlpha::Whole || !part.depth.write)
            && !adds_light(part)
            && queue_distance(at, part.band, part) <= 0.0
    }) {
        let distance = view_distance_sq(at.0, part.bounds);
        match hazes.iter_mut().find(|(band, _)| *band == part.band) {
            Some((_, least)) => *least = least.min(distance),
            None => hazes.push((part.band, distance)),
        }
    }
    hazes
}

/// `part`'s [`PainterKey`] at `distance`. Props whose bounds all reach behind
/// the eye tie at 0; they go by their boxes' centres, but one that only adds
/// light goes after every haze of its band. OURS: the client orders the ties by
/// shader and texture-set numbers handed out as things load, so they differ
/// from one session to the next; what is lit must not depend on that.
pub(super) fn painter_key(
    sight: Sight<'_>,
    part: &crate::scene::SubjectPart,
    distance: f32,
) -> PainterKey {
    let sibling = match part.sibling {
        None if distance <= 0.0 && part.sort_bound.is_some() => {
            let own = view_distance_sq(sight.eye, part.bounds);
            sight
                .hazes
                .iter()
                .filter(|(band, _)| *band == part.band && adds_light(part))
                .fold(own, |least, (_, haze)| least.min(haze.next_down()))
        }
        sibling => sibling_key(sight.view_proj, sibling),
    };
    (distance, sibling)
}

/// `part`'s [`PainterKey`] in its own band.
pub(super) fn own_key(sight: Sight<'_>, part: &crate::scene::SubjectPart) -> PainterKey {
    let at = (sight.eye, sight.view_proj);
    painter_key(sight, part, queue_distance(at, part.band, part))
}

/// A painter-sorted band's order, stage draws and translated parts alike: far
/// first by distance, and a tie (one agent's parts share its box) far first by
/// [`sibling_key`]. `total_cmp`, so a NaN cannot panic the sort or break its
/// ordering.
pub(in crate::scene) fn far_first(a: PainterKey, b: PainterKey) -> std::cmp::Ordering {
    b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1))
}

/// The client's band-sort key of a part's own bound ([`crate::SiblingBound`]):
/// the view depth of its nearest point, clip `w` of the centre minus the
/// radius; larger is farther. A part without a bound comes before its keyed
/// siblings, in the caller's order: a fading agent's solid parts, which draw
/// blended for as long as it fades, stay under its hair.
pub(super) fn sibling_key(view_proj: &[f32; 16], bound: Option<crate::SiblingBound>) -> f32 {
    bound.map_or(f32::INFINITY, |bound| near_depth(view_proj, bound))
}

/// The view depth of the nearest point of the sphere `(centre, radius)`;
/// infinite when that is not a number.
pub(super) fn near_depth(view_proj: &[f32; 16], ([x, y, z], radius): crate::SiblingBound) -> f32 {
    // Column-major: clip w is row 3, (m[3], m[7], m[11], m[15]).
    let [_, _, _, wx, _, _, _, wy, _, _, _, wz, _, _, _, ww] = *view_proj;
    let depth = wx.mul_add(x, wy.mul_add(y, wz.mul_add(z, ww)));
    if depth.is_finite() {
        depth - radius
    } else {
        f32::INFINITY
    }
}

/// [`near_depth`], 0 for a bound that reaches behind the eye, as the client
/// holds it.
pub(super) fn painter_depth(view_proj: &[f32; 16], bound: crate::SiblingBound) -> f32 {
    near_depth(view_proj, bound).max(0.0)
}

/// The sphere round a box.
pub(super) fn sphere_round(
    ([x0, y0, z0], [x1, y1, z1]): ([f32; 3], [f32; 3]),
) -> crate::SiblingBound {
    let centre = [x0.midpoint(x1), y0.midpoint(y1), z0.midpoint(z1)];
    let [x, y, z] = [(x1 - x0) * 0.5, (y1 - y0) * 0.5, (z1 - z0) * 0.5];
    (centre, x.hypot(y).hypot(z))
}

/// The squared distance from `eye` to the centre of `bounds`: the order of the
/// opaque group, near first.
pub(super) fn view_distance_sq(eye: [f32; 3], bounds: ([f32; 3], [f32; 3])) -> f32 {
    let (min, max) = bounds;
    eye.iter()
        .zip(min.iter().zip(max.iter()))
        .map(|(e, (lo, hi))| {
            let d = (lo + hi) * 0.5 - e;
            d * d
        })
        .sum()
}

/// How far `part` is for the order in `band`. In a painter-sorted band the
/// client's measure: the view depth of the NEAREST point of the part's bound
/// ([`crate::scene::Scene::set_sort_bound`], else the sphere round its box). A light
/// shaft the eye stands in is thus the nearest of all, wherever its centre is.
/// Elsewhere [`view_distance_sq`].
pub(super) fn queue_distance(
    (eye, view_proj): ([f32; 3], &[f32; 16]),
    band: DrawBand,
    part: &crate::scene::SubjectPart,
) -> f32 {
    if band.sorted_by_distance() {
        let bound = part.sort_bound.unwrap_or_else(|| sphere_round(part.bounds));
        painter_depth(view_proj, bound)
    } else {
        view_distance_sq(eye, part.bounds)
    }
}

/// A draw's screen footprint, NDC `[min x, min y, max x, max y]`.
pub(super) type Footprint = [f32; 4];

/// The footprint of a box that reaches behind the eye: all of the screen.
pub(super) const WHOLE_SCREEN: Footprint = [
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
    f32::INFINITY,
    f32::INFINITY,
];

/// The NDC rectangle the world box `bounds`, grown by `reach` on every side,
/// projects to under the column-major `view_proj`. Conservative:
/// [`WHOLE_SCREEN`] when a corner is not in front of the eye.
pub(super) fn footprint(
    view_proj: &[f32; 16],
    (min, max): ([f32; 3], [f32; 3]),
    reach: f32,
) -> Footprint {
    // Column-major, so row r is (m[r], m[4+r], m[8+r], m[12+r]).
    let [a0, a1, _, a3, b0, b1, _, b3, c0, c1, _, c3, d0, d1, _, d3] = *view_proj;
    let [lo_x, lo_y, lo_z] = min.map(|v| v - reach);
    let [hi_x, hi_y, hi_z] = max.map(|v| v + reach);
    let mut rect = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for x in [lo_x, hi_x] {
        for y in [lo_y, hi_y] {
            for z in [lo_z, hi_z] {
                let row =
                    |[m0, m1, m2, m3]: [f32; 4]| m0.mul_add(x, m1.mul_add(y, m2.mul_add(z, m3)));
                let w = row([a3, b3, c3, d3]);
                if w.partial_cmp(&f32::EPSILON) != Some(std::cmp::Ordering::Greater) {
                    return WHOLE_SCREEN;
                }
                let (sx, sy) = (row([a0, b0, c0, d0]) / w, row([a1, b1, c1, d1]) / w);
                if !(sx.is_finite() && sy.is_finite()) {
                    return WHOLE_SCREEN;
                }
                rect = [
                    rect[0].min(sx),
                    rect[1].min(sy),
                    rect[2].max(sx),
                    rect[3].max(sy),
                ];
            }
        }
    }
    rect
}

/// Whether two footprints share any point.
pub(in crate::scene) fn overlaps(a: Footprint, b: Footprint) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}
