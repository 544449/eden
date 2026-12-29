//! The markers file's shapes "draw on terrain"
//! (`GameWorldRenderer.cpp` d67747b9b `SyncLines` / `SyncPolys` /
//! `SyncMarkers` 745-853, `GenericPolyRenderable::Draw` 377-479).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`Shapes::ground_shapes`] | the three `Sync*` passes: `draw_on_terrain && visible`, map 0 or the current map, nothing in a Domain of Anguish outpost; lines, then polygons, then markers |
//! | a marker's ring | `circular_points_from_marker` (246-258): 48 points and the first again; no alpha: the fallback colour; filled for `FullCircle` (`IsFilled`) |
//! | [`strip_triangles`] | `D3DThickPolyline` (`D3DContainers.cpp` 426-496): an outline of a width in game units (`thickness`, the playbooks') |
//! | [`fill_triangles`] | the filled branch of `Draw` (380-397): each edge cut in [`LERP_STEPS`] (`lerp_steps_per_line` 10), then `mapbox::earcut` |
//!
//! **OURS**: Eden's ear clipping stands in for `mapbox::earcut` (no holes
//! either way). The triangles it chooses can differ; the area covered is the
//! same.
//!
//! Source: transcribed from GWToolbox++ `GameWorldRenderer.cpp` and
//! `D3DContainers.cpp`.

use super::shapes::{MarkerShape, Shapes, marker_colour};

/// `lerp_steps_per_line` (10).
pub const LERP_STEPS: u16 = 10;
/// `circular_points_from_marker`'s `num_points_per_circle`.
pub const MARKER_POINTS: u16 = 48;

/// One shape to drape: its points (game units), colour and fill.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundShape {
    /// The outline (a closed ring repeats its first point).
    pub points: Vec<[f32; 2]>,
    /// `0xAARRGGBB`.
    pub argb: u32,
    /// A filled area (triangles), else a line strip.
    pub filled: bool,
    /// A line strip's width in game units (`thickness`); `None`: a line of
    /// the quest line's width in pixels.
    pub width: Option<f32>,
}

/// `circular_points_from_marker`.
fn marker_ring(c: [f32; 2], size: f32) -> Vec<[f32; 2]> {
    let slice = std::f32::consts::TAU / f32::from(MARKER_POINTS);
    let mut out: Vec<[f32; 2]> = (0..MARKER_POINTS)
        .map(|i| {
            let (sin, cos) = (slice * f32::from(i)).sin_cos();
            [size.mul_add(cos, c[0]), size.mul_add(sin, c[1])]
        })
        .collect();
    out.extend(out.first().copied());
    out
}

impl Shapes {
    /// The shapes drawn on the ground of map `map_id` (`doa_outpost`:
    /// none), in GWToolbox's order; `fallback` a marker's colour when its own
    /// has no alpha.
    #[must_use]
    pub fn ground_shapes(&self, map_id: u32, doa_outpost: bool, fallback: u32) -> Vec<GroundShape> {
        if doa_outpost {
            return Vec::new();
        }
        let here = |map: u32| map == 0 || map == map_id;
        let lines = self
            .lines
            .iter()
            .filter(|l| l.draw_on_terrain && l.visible && here(l.map))
            .map(|l| GroundShape {
                points: vec![l.p1, l.p2],
                argb: l.colour,
                filled: false,
                width: None,
            });
        let polygons = self
            .polygons
            .iter()
            .filter(|p| p.draw_on_terrain && p.visible && !p.points.is_empty() && here(p.map))
            .map(|p| GroundShape {
                points: p.points.clone(),
                argb: p.colour,
                filled: p.filled,
                width: None,
            });
        let markers = self
            .markers
            .iter()
            .filter(|m| m.draw_on_terrain && m.visible && here(m.map))
            .map(|m| GroundShape {
                points: marker_ring(m.pos, m.size),
                argb: marker_colour(m.colour, fallback),
                filled: m.shape == MarkerShape::FullCircle,
                width: None,
            });
        lines.chain(polygons).chain(markers).collect()
    }
}

/// A joint's normals this close to cancelling have no bisector (`1e-4f`).
const MIN_BISECTOR: f32 = 1e-4;
/// The least cosine of half a joint's turn: a sharper corner's miter stops
/// at twice the half width (`0.5f`).
const MIN_HALF_ANGLE_COS: f32 = 0.5;

/// `D3DThickPolyline`: the strip `width` wide along `centre`, two triangles
/// a segment, its joints mitred; a path that ends where it starts is joined
/// there too. A point equal to the one before it is dropped; under two
/// points, none.
#[must_use]
pub fn strip_triangles(centre: &[[f32; 2]], width: f32) -> Vec<[[[f32; 2]; 3]; 2]> {
    let mut path = centre.to_vec();
    path.dedup();
    let closed = path.len() > 2 && path.first() == path.last();
    let normals: Vec<[f32; 2]> = path
        .windows(2)
        .filter_map(|pair| {
            let &[a, b] = pair else {
                return None;
            };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = dx.hypot(dy);
            (length > 0.0).then_some([-dy / length, dx / length])
        })
        .collect();
    if normals.is_empty() || normals.len().saturating_add(1) != path.len() {
        return Vec::new();
    }
    let half = width * 0.5;
    // The normals before and after each point; a closed path's ends are one joint.
    let (last, first) = (normals.last().copied(), normals.first().copied());
    let before = std::iter::once(last.filter(|_| closed)).chain(normals.iter().copied().map(Some));
    let after = (normals.iter().copied().map(Some)).chain([first.filter(|_| closed)]);
    let sides: Vec<[[f32; 2]; 2]> = path
        .iter()
        .zip(before.zip(after))
        .map(|(p, joint)| {
            let [x, y] = match joint {
                (Some(a), Some(b)) => miter(a, b),
                (Some(n), None) | (None, Some(n)) => n,
                (None, None) => [0.0, 0.0],
            }
            .map(|v| v * half);
            [[p[0] + x, p[1] + y], [p[0] - x, p[1] - y]]
        })
        .collect();
    sides
        .windows(2)
        .filter_map(|pair| match pair {
            &[[a_left, a_right], [b_left, b_right]] => {
                Some([[a_left, a_right, b_right], [a_left, b_right, b_left]])
            }
            _ => None,
        })
        .collect()
}

/// A joint's offset per unit of half width, between the normals `a` before
/// and `b` after it.
fn miter(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    let (x, y) = (a[0] + b[0], a[1] + b[1]);
    let length = x.hypot(y);
    if length < MIN_BISECTOR {
        return b;
    }
    let (x, y) = (x / length, y / length);
    let cos_half_angle = x.mul_add(b[0], y * b[1]).max(MIN_HALF_ANGLE_COS);
    [x / cos_half_angle, y / cos_half_angle]
}

/// The least doubled area of a corner taken as an ear, game units squared
/// (OURS: keeps the lerped points along one edge, collinear but for float
/// error, from making slivers).
const EAR_MIN: f32 = 1e-2;

/// The most outline points a fill is ear-clipped from (OURS: the clip is
/// quadratic or worse in them); past it each edge is cut in fewer steps.
const MAX_FILL_POINTS: usize = 4096;

/// Twice the signed area of `a, b, c` (positive counter-clockwise).
fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]).mul_add(c[1] - a[1], -((b[1] - a[1]) * (c[0] - a[0])))
}

/// Whether `p` lies inside or on triangle `a, b, c` (counter-clockwise).
fn inside(p: [f32; 2], [a, b, c]: [[f32; 2]; 3]) -> bool {
    cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
}

/// The outline with each listed edge cut in `steps` (the filled
/// branch's `lerp_points`, `lerp(cur, prev, t) = cur·t + prev·(1 − t)`), a
/// repeated closing point then dropped (the ring closes itself).
fn lerp_outline(points: &[[f32; 2]], steps: u16) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(points.len().saturating_mul(usize::from(steps.max(1))));
    out.extend(points.first().copied());
    for pair in points.windows(2) {
        let &[a, b] = pair else {
            continue;
        };
        for j in 1..steps {
            let t = f32::from(j) / f32::from(steps);
            out.push([
                (b[0] - a[0]).mul_add(t, a[0]),
                (b[1] - a[1]).mul_add(t, a[1]),
            ]);
        }
        out.push(b);
    }
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// A filled shape's triangles (game units): its outline cut per
/// `lerp_outline`, then ear-clipped; fewer than three points, none.
#[must_use]
pub fn fill_triangles(points: &[[f32; 2]]) -> Vec<[[f32; 2]; 3]> {
    fill_triangles_stepped(points, LERP_STEPS)
}

/// [`fill_triangles`] with each edge cut in `lerp_steps`
/// (`EdenPref::QuestLineLerp`; 0 or 1 cuts nothing, `lerp_steps_per_line > 0`).
#[must_use]
pub fn fill_triangles_stepped(points: &[[f32; 2]], lerp_steps: u16) -> Vec<[[f32; 2]; 3]> {
    // `Draw`'s `points.size >= 3`, the closing repeat not counted.
    let listed = points.len().saturating_sub(usize::from(
        points.len() > 1 && points.first() == points.last(),
    ));
    let most_steps = u16::try_from(
        MAX_FILL_POINTS
            .checked_div(listed.max(1))
            .unwrap_or(MAX_FILL_POINTS),
    )
    .unwrap_or(u16::MAX)
    .max(1);
    let ring = lerp_outline(points, lerp_steps.min(most_steps));
    if listed < 3 || ring.len() < 3 {
        return Vec::new();
    }
    // Counter-clockwise.
    let area: f32 = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| a[0].mul_add(b[1], -(b[0] * a[1])))
        .sum();
    let mut left: Vec<[f32; 2]> = ring;
    if area < 0.0 {
        left.reverse();
    }
    let mut out = Vec::with_capacity(left.len().saturating_sub(2));
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let at = |k: usize| {
                left.get(k.checked_rem(n).unwrap_or(0))
                    .copied()
                    .unwrap_or_default()
            };
            let tri = [
                at(i.saturating_add(n).saturating_sub(1)),
                at(i),
                at(i.saturating_add(1)),
            ];
            cross(tri[0], tri[1], tri[2]) > EAR_MIN
                && !left
                    .iter()
                    .filter(|p| !tri.contains(p))
                    .any(|&p| inside(p, tri))
        });
        // A degenerate remainder (collinear, self-touching): cut the first
        // corner so the loop ends.
        let i = ear.unwrap_or(0);
        let at = |k: usize| {
            left.get(k.checked_rem(n).unwrap_or(0))
                .copied()
                .unwrap_or_default()
        };
        let tri = [
            at(i.saturating_add(n).saturating_sub(1)),
            at(i),
            at(i.saturating_add(1)),
        ];
        if ear.is_some() {
            out.push(tri);
        }
        left.remove(i);
    }
    if let [a, b, c] = left[..]
        && cross(a, b, c) > EAR_MIN
    {
        out.push([a, b, c]);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, reason = "test fixtures")]

    use super::super::shapes::{Line, Marker, MarkerShape, Polygon, Shapes};
    use super::{GroundShape, MARKER_POINTS, fill_triangles};

    fn line(map: u32, on: bool) -> Line {
        Line {
            name: String::new(),
            p1: [0.0, 0.0],
            p2: [100.0, 0.0],
            colour: 0xFF00_FF00,
            map,
            visible: true,
            draw_on_terrain: on,
            width: super::super::line_width::LineWidth::default(),
        }
    }

    /// Only the visible "draw on terrain" shapes of this map (or map 0)
    /// come, lines then polygons then markers; a marker is a closed 48-point
    /// ring, filled for a full circle, white without alpha; a `DoA` outpost
    /// takes none. Fails when the `draw_on_terrain` filter is dropped.
    #[test]
    fn the_ground_takes_the_terrain_shapes_of_the_map() {
        let shapes = Shapes {
            lines: vec![line(7, true), line(7, false), line(8, true), line(0, true)],
            markers: vec![Marker {
                name: String::new(),
                pos: [10.0, 20.0],
                size: 300.0,
                shape: MarkerShape::FullCircle,
                colour: 0x00FF_FFFF,
                map: 7,
                visible: true,
                draw_on_terrain: true,
            }],
            polygons: vec![Polygon {
                name: String::new(),
                points: vec![[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]],
                colour: 0x8000_00FF,
                map: 7,
                visible: true,
                draw_on_terrain: true,
                filled: true,
            }],
        };
        let got = shapes.ground_shapes(7, false, 0xFFFF_FFFF);
        assert_eq!(got.len(), 4);
        assert_eq!(
            got[0],
            GroundShape {
                points: vec![[0.0, 0.0], [100.0, 0.0]],
                argb: 0xFF00_FF00,
                filled: false,
                width: None,
            }
        );
        assert!(got[2].filled && got[2].argb == 0x8000_00FF);
        let ring = &got[3];
        assert_eq!(ring.points.len(), usize::from(MARKER_POINTS) + 1);
        assert_eq!(ring.points.first(), ring.points.last());
        assert!(ring.filled);
        assert_eq!(ring.argb, 0xFFFF_FFFF);
        // The row's colour paints the marker; the line keeps its own.
        let blue = shapes.ground_shapes(7, false, 0xFF00_00FF);
        assert_eq!((blue[3].argb, blue[0].argb), (0xFF00_00FF, 0xFF00_FF00));
        assert_eq!(shapes.ground_shapes(7, true, 0xFFFF_FFFF), Vec::new());
    }

    /// A concave L's triangles cover exactly its area, in either winding,
    /// all counter-clockwise; two points fill nothing. Fails (area) when the
    /// reflex test (`cross > 0`) is dropped: an ear crosses the notch.
    #[test]
    fn a_concave_fill_covers_its_area() {
        let l = [
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 10.0],
            [10.0, 10.0],
            [10.0, 20.0],
            [0.0, 20.0],
        ];
        for points in [l.to_vec(), l.iter().rev().copied().collect()] {
            let tris = fill_triangles(&points);
            let area: f32 = tris
                .iter()
                .map(|[a, b, c]| super::cross(*a, *b, *c).abs() * 0.5)
                .sum();
            assert!((area - 300.0).abs() < 0.5, "{area}");
            assert!(tris.iter().all(|[a, b, c]| super::cross(*a, *b, *c) > 0.0));
        }
        // Granularity 0 cuts no edge: the six corners make four triangles.
        assert_eq!(super::fill_triangles_stepped(&l, 0).len(), 4);
        assert_eq!(
            fill_triangles(&[[0.0, 0.0], [1.0, 1.0]]),
            Vec::<[[f32; 2]; 3]>::new()
        );
    }

    /// `D3DThickPolyline`: a square ring 10 wide is joined all round, its
    /// corners on the diagonals; an open corner keeps its ends square; a
    /// hairpin's miter stops at the width; a repeated point changes nothing.
    /// Fails (the ring's first corner) when the closing joint is left open.
    #[test]
    fn a_strip_is_mitred_and_closed() {
        let square = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
        let mut ring = square.to_vec();
        ring.push(square[0]);
        let strip = super::strip_triangles(&ring, 10.0);
        assert_eq!(strip.len(), 4);
        for (segment, corner) in strip.iter().zip([
            [[5.0, 5.0], [-5.0, -5.0]],
            [[95.0, 5.0], [105.0, -5.0]],
            [[95.0, 95.0], [105.0, 105.0]],
            [[5.0, 95.0], [-5.0, 105.0]],
        ]) {
            let [[left, right, _], _] = segment;
            for (got, want) in [(left, corner[0]), (right, corner[1])] {
                let off = (got[0] - want[0]).hypot(got[1] - want[1]);
                assert!(off < 1e-3, "{got:?}, not {want:?}");
            }
        }
        let area = |strip: &[[[[f32; 2]; 3]; 2]]| -> f32 {
            let of = |t: &[[f32; 2]; 3]| super::cross(t[0], t[1], t[2]).abs() * 0.5;
            strip.iter().flatten().map(of).sum()
        };
        assert!((area(&strip) - 4000.0).abs() < 0.1, "{}", area(&strip));

        let open = super::strip_triangles(&square[..3], 10.0);
        assert_eq!(open.len(), 2);
        assert!((area(&open) - 2000.0).abs() < 0.1, "{}", area(&open));
        let doubled = [square[0], square[0], square[1], square[1], square[2]];
        assert_eq!(super::strip_triangles(&doubled, 10.0), open);

        let hairpin = super::strip_triangles(&[[0.0, 0.0], [100.0, 0.0], [0.0, 1.0]], 10.0);
        let far = hairpin.iter().flatten().flatten().map(|p| p[0]);
        assert!(far.fold(0.0, f32::max) <= 110.1, "{hairpin:?}");
        let point = super::strip_triangles(&[[1.0, 1.0]; 3], 10.0);
        assert_eq!(point.first(), None);
    }

    /// A 100-point fill at 100 steps an edge is clipped from at most
    /// `MAX_FILL_POINTS` points and still covers its whole area.
    #[test]
    fn a_large_lerped_fill_is_clipped_from_a_bounded_ring() {
        use std::f32::consts::TAU;
        const CORNERS: u16 = 100;
        const RADIUS: f32 = 1000.0;
        let turn = TAU / f32::from(CORNERS);
        let circle: Vec<[f32; 2]> = (0..CORNERS)
            .map(|k| {
                let (s, c) = (f32::from(k) * turn).sin_cos();
                [RADIUS * c, RADIUS * s]
            })
            .collect();
        let tris = super::fill_triangles_stepped(&circle, 100);
        assert!(tris.len() <= super::MAX_FILL_POINTS, "{}", tris.len());
        let area: f32 = tris
            .iter()
            .map(|[a, b, c]| super::cross(*a, *b, *c).abs() * 0.5)
            .sum();
        let polygon = 0.5 * f32::from(CORNERS) * RADIUS * RADIUS * turn.sin();
        assert!((area / polygon - 1.0).abs() < 1e-3, "{area} vs {polygon}");
    }
}
