//! The quest path draped on the ground (drawn as GWToolbox draws it): the route's centre
//! line draped once, then each frame a thin camera-facing line of world triangles the
//! agent view draws as one more particle batch. Pure: the height source and the camera
//! are parameters.
//!
//! | GWToolbox (`Widgets/Minimap/GameWorldRenderer.cpp`) | Here |
//! |---|---|
//! | `GenericPolyRenderable::Draw` (`:382-397`): each segment split into `max(lerp_steps_per_line, len / sample_spacing)` steps, `sample_spacing = 50` (`:384`), `lerp_steps_per_line = 10` (`:27`) | [`samples`] |
//! | `AddPolyToDevice` (`:291-305`): each vertex `nav->DrapeHeightAt(x, y, prev)` (`:298`), the walkable surface nearest the previous height (`NavMesh.cpp:667-702`: every navmesh trapezoid holding the point, `QueryAltAt` on its plane, the nearest to `prev`); an unknown holds `prev`; the seed is the first point's own plane | [`heights`], [`drape_height_at`] |
//! | `:309-320`: leading unknowns backfilled with the first known height, then `z -= z_lift` (2, `:38`; up is −z) | [`heights`] |
//! | `:404-440` `from_player_pos`: any player move re-samples the line from the player, seeded with `player->z` | [`Drape::update`] (the line's head is the player) |
//! | `D3DPT_LINESTRIP` (`:461`), anti-aliased (`GameWorldCompositor.cpp` `D3DRS_ANTIALIASEDLINEENABLE`), one pixel wide | [`line_triangles`]: [`LineStyle::thickness_px`] |
//! | `game_world_renderer_dotted_ps.hlsl`: `discard` at `dist ≥ max_dist`; dotted (`CustomLine::dotted`, `true` for toolbox lines): `fmod(dist, 200) > 100` discards; past `fog_starts_at` the colour lerps to `(0, 0, 0, 0)`; `dist` from the camera's look-at target (`GameWorldCompositor::SetDistanceFog`, `max − max · fog_factor`) | [`line_triangles`], [`shown_triangles`], [`RENDER_MAX_DISTANCE`], [`FOG_FACTOR`], [`DASH_PERIOD`], [`DASH_ON`] |
//! | `QuestModule::GetQuestLineColor`: `color_quest_line` `0xFF22EF22` (`SymbolsRenderer.h:22`) | `quest_path::ACTIVE_RGBA` (the caller's colour) |
//!
//! # Where Eden's rules replace GWToolbox's
//!
//! - **Samples where the ground bends (else it clips with the terrain).** GWToolbox draws over
//!   everything (`occlude_behind_terrain` is `false` by default); Eden's line is depth tested, so
//!   a chord between two samples could cut through a ridge. Besides GWToolbox's samples,
//!   [`samples`] adds one wherever the segment crosses an edge of the terrain's triangles
//!   ([`Lattice`]: the 96-unit cells and their NE-SW diagonal, `eden_compat::intersect`
//!   `chunk_altitude`), where the heightfield is linear between them: the line then lies
//!   [`Z_LIFT`] above the terrain all along. A prop deck is sampled at the 50 units only (assumed
//!   flat between them).
//! - **A camera-facing strip, not a line primitive**: [`LineStyle::thickness_px`] pixels wide
//!   at every distance (an Eden pref; GWToolbox draws a width in pixels 1 wide). A width in game
//!   units is a flat strip on the ground, as GWToolbox's ([`shown_triangles`] cuts its dashes).
//! - **The dashes and the fade are cut on the CPU**: each segment is split where its distance
//!   to the target crosses a dash edge, the fog start or the far limit, and the fade is
//!   interpolated between those cuts rather than per pixel.
//! - **Samples run from each segment's start to its end** (GWToolbox's `lerp(points[i],
//!   points[i - 1], j / steps)` emits them end-first inside a segment), and the whole line
//!   re-drapes when the player moves, not only segment 0.
//!
//! Source: sampling, drape, lift, dash and fade constants transcribed from GWToolbox++
//! (MIT). The lattice samples and the strip are Eden's own.

use eden_math::v3::{cross as cross3, dot as dot3, sub as sub3};
use eden_pathing::MapPoint;

use crate::maps::overlay::Polyline;

/// `sample_spacing`: game units between samples along a segment (`:390`).
pub const SAMPLE_SPACING: f32 = 50.0;
/// The most steps a segment is cut into: [`SAMPLE_SPACING`] apart that is
/// over 200,000 units, beyond any map; longer (corrupt) segments step wider.
pub const MAX_SEGMENT_STEPS: u32 = 4096;
/// The most terrain cells one step's lattice walk crosses per axis; a step is
/// at most [`SAMPLE_SPACING`] long, under one cell, unless the segment is
/// past [`MAX_SEGMENT_STEPS`].
const MAX_STEP_CELLS: f32 = 16.0;
/// `lerp_steps_per_line`: the fewest steps a segment is split into (`:27`).
pub const LERP_STEPS: u32 = 10;
/// `lerp_steps_per_line`'s range ("Interpolation granularity", `DragInt` 0..100, `:521`).
pub const LERP_STEPS_RANGE: (u32, u32) = (0, 100);
/// `z_lift`: the drape is raised this far above the ground (`:38`; up is −z). The
/// default of [`Drape::set_lift`] (`EdenPref::QuestLineLift`).
pub const Z_LIFT: f32 = 2.0;
/// `z_lift`'s range (`DragFloat` 0..200, `:595`), whole units in Eden's row.
pub const Z_LIFT_RANGE: (u32, u32) = (0, 200);
/// `render_max_distance` (`:28`): nothing is drawn this far from the target or farther. The
/// default of [`LineStyle::max_distance`] (`EdenPref::QuestLineDistance`).
pub const RENDER_MAX_DISTANCE: f32 = 5000.0;
/// `render_max_distance`'s range (`DragFloat` 0..10000 at `:589`, `LoadSettings` clamps to
/// at least 10 at `:577`).
pub const RENDER_DISTANCE_RANGE: (u32, u32) = (10, 10_000);
/// `fog_factor` (`:29`): the share of [`RENDER_MAX_DISTANCE`] the fade covers. The default
/// of [`LineStyle::fog_factor`] (`EdenPref::QuestLineFog`, percent).
pub const FOG_FACTOR: f32 = 0.5;
/// The dotted shader's period (`fmod(pixel_dist, 200.0)`)…
pub const DASH_PERIOD: f32 = 200.0;
/// …and the part of it drawn (`pattern > 100.0` discards).
pub const DASH_ON: f32 = 100.0;
/// The terrain's cell (`eden_compat::intersect::CELL_SIZE`).
pub const CELL: f32 = 96.0;
/// Below this a direction or a parameter step is degenerate.
const EPSILON: f32 = 1.0e-6;

/// One point the path is draped at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Game coordinates.
    pub at: [f32; 2],
    /// The path plane: where the seed is asked, and the hint without a navmesh.
    pub plane: u32,
}

/// The terrain's triangle edges: cells of 96 from `(min_x, max_y)` (x east, row 0 north), each
/// split NE-SW.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lattice {
    /// The heightfield's west edge.
    pub min_x: f32,
    /// Its north edge.
    pub max_y: f32,
}

impl Lattice {
    /// `(u, v)`: cells east of the west edge, south of the north edge.
    fn uv(self, p: [f32; 2]) -> [f32; 2] {
        [(p[0] - self.min_x) / CELL, (self.max_y - p[1]) / CELL]
    }

    /// Where `a..b` crosses a cell line (`u` or `v` whole) or a diagonal (`u + v` whole), as
    /// parameters strictly inside `(0, 1)`, sorted.
    fn crossings(self, a: [f32; 2], b: [f32; 2]) -> Vec<f32> {
        let (ua, ub) = (self.uv(a), self.uv(b));
        let mut ts = Vec::new();
        for (from, to) in [
            (ua[0], ub[0]),
            (ua[1], ub[1]),
            (ua[0] + ua[1], ub[0] + ub[1]),
        ] {
            let d = to - from;
            let (lo, hi) = (from.min(to), from.max(to));
            // Past this span (or not finite) `k += 1` may no longer move `k`.
            let span = hi - lo;
            if d.abs() < EPSILON || span.is_nan() || span > MAX_STEP_CELLS {
                continue;
            }
            let mut k = lo.floor() + 1.0;
            while k < hi {
                ts.push((k - from) / d);
                k += 1.0;
            }
        }
        ts.retain(|t| *t > EPSILON && *t < 1.0 - EPSILON);
        ts.sort_by(f32::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < EPSILON);
        ts
    }

    /// `(u, v)` back to game coordinates.
    fn xy(self, uv: [f32; 2]) -> [f32; 2] {
        [
            uv[0].mul_add(CELL, self.min_x),
            (-uv[1]).mul_add(CELL, self.max_y),
        ]
    }
}

/// The most terrain cells a fill is cut along, by area or by a triangle's span on either
/// axis: past it the fill keeps its own triangles (a corrupt or map-sized shape).
pub const MAX_FILL_CELLS: f32 = 65_536.0;

/// The convex polygon `poly` less the side of the line `n · p = k` that `keep_below` drops
/// (Sutherland-Hodgman, one edge).
fn clip_half(poly: &[[f32; 2]], n: [f32; 2], k: f32, keep_below: bool) -> Vec<[f32; 2]> {
    let side = |p: [f32; 2]| {
        let s = n[0].mul_add(p[0], n[1] * p[1]) - k;
        if keep_below { s } else { -s }
    };
    let mut out = Vec::with_capacity(poly.len().saturating_add(2));
    for (&a, &b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let (sa, sb) = (side(a), side(b));
        if sa <= 0.0 {
            out.push(a);
        }
        if (sa < 0.0 && sb > 0.0) || (sa > 0.0 && sb < 0.0) {
            let t = sa / (sa - sb);
            out.push([
                (b[0] - a[0]).mul_add(t, a[0]),
                (b[1] - a[1]).mul_add(t, a[1]),
            ]);
        }
    }
    out
}

/// A filled shape's triangles (game units) cut along the terrain's triangles ([`Lattice`]),
/// so each piece lies inside one of them, where the heightfield is linear: corners draped on
/// the ground then hold the whole fill at the lift above it, as [`samples`] does for a
/// line. Past [`MAX_FILL_CELLS`] (or with a non-finite corner), `tris` as given.
#[must_use]
pub fn clip_to_lattice(tris: &[[[f32; 2]; 3]], lattice: Lattice) -> Vec<[[f32; 2]; 3]> {
    let uv: Vec<[[f32; 2]; 3]> = tris.iter().map(|t| t.map(|p| lattice.uv(p))).collect();
    let span = |t: &[[f32; 2]; 3], axis: usize| {
        let vals = t.map(|p| p.get(axis).copied().unwrap_or(f32::NAN));
        let lo = vals.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        (lo, hi)
    };
    let cells: f32 = uv
        .iter()
        .map(|[a, b, c]| {
            ((b[0] - a[0]).mul_add(c[1] - a[1], -((b[1] - a[1]) * (c[0] - a[0])))).abs() * 0.5
        })
        .sum();
    let too_wide = uv.iter().any(|t| {
        [0, 1].iter().any(|&axis| {
            let (lo, hi) = span(t, axis);
            !(lo.is_finite() && hi.is_finite()) || hi - lo > MAX_FILL_CELLS
        })
    });
    if !cells.is_finite() || cells > MAX_FILL_CELLS || too_wide {
        return tris.to_vec();
    }
    let mut out = Vec::new();
    for t in &uv {
        let (v0, v1) = span(t, 1);
        let mut row = v0.floor();
        while row < v1 {
            let band = clip_half(
                &clip_half(t, [0.0, 1.0], row, false),
                [0.0, 1.0],
                row + 1.0,
                true,
            );
            if band.len() >= 3 {
                let lo = band.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
                let hi = band.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
                let mut col = lo.floor();
                while col < hi {
                    let cell = clip_half(
                        &clip_half(&band, [1.0, 0.0], col, false),
                        [1.0, 0.0],
                        col + 1.0,
                        true,
                    );
                    let diagonal = col + row + 1.0;
                    for keep_below in [true, false] {
                        let piece = clip_half(&cell, [1.0, 1.0], diagonal, keep_below);
                        let Some((&first, rest)) = piece.split_first() else {
                            continue;
                        };
                        for pair in rest.windows(2) {
                            let &[b, c] = pair else {
                                continue;
                            };
                            let twice = (b[0] - first[0])
                                .mul_add(c[1] - first[1], -((b[1] - first[1]) * (c[0] - first[0])));
                            if twice.abs() > EPSILON {
                                out.push([first, b, c].map(|p| lattice.xy(p)));
                            }
                        }
                    }
                    col += 1.0;
                }
            }
            row += 1.0;
        }
    }
    out
}

/// `GenericPolyRenderable::Draw`'s line samples: each segment from its start (on the start
/// waypoint's plane) in `max(LERP_STEPS, len / SAMPLE_SPACING)` equal steps, then the last
/// point on its own plane; with a `lattice`, one more wherever a step crosses a terrain
/// triangle's edge (module docs). A point equal to the one before it is dropped. A missing
/// plane is the terrain's.
#[must_use]
pub fn samples(points: &[[f32; 2]], planes: &[u32], lattice: Option<Lattice>) -> Vec<Sample> {
    samples_stepped(points, planes, lattice, LERP_STEPS)
}

/// [`samples`] with `lerp_steps` in place of [`LERP_STEPS`]
/// (`EdenPref::QuestLineLerp`); a segment always takes at least one step.
#[must_use]
pub fn samples_stepped(
    points: &[[f32; 2]],
    planes: &[u32],
    lattice: Option<Lattice>,
    lerp_steps: u32,
) -> Vec<Sample> {
    let mut ways: Vec<Sample> = Vec::with_capacity(points.len());
    for (i, &at) in points.iter().enumerate() {
        if ways
            .last()
            .is_some_and(|w| w.at.map(f32::to_bits) == at.map(f32::to_bits))
        {
            continue;
        }
        let plane = planes.get(i).copied().unwrap_or(0);
        ways.push(Sample { at, plane });
    }
    let lerp =
        |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let mut out = Vec::new();
    for pair in ways.windows(2) {
        let &[a, b] = pair else {
            continue;
        };
        let len = (b.at[0] - a.at[0]).hypot(b.at[1] - a.at[1]);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a finite, non-negative step count; `as` saturates, as the C++ cast"
        )]
        let steps = lerp_steps
            .max((len / SAMPLE_SPACING) as u32)
            .clamp(1, MAX_SEGMENT_STEPS);
        for j in 0..steps {
            #[allow(clippy::cast_precision_loss, reason = "a step index")]
            let (t0, t1) = (
                j as f32 / steps as f32,
                j.saturating_add(1) as f32 / steps as f32,
            );
            let (p0, p1) = (lerp(a.at, b.at, t0), lerp(a.at, b.at, t1));
            out.push(Sample {
                at: p0,
                plane: a.plane,
            });
            for t in lattice.map_or_default(|l| l.crossings(p0, p1)) {
                out.push(Sample {
                    at: lerp(p0, p1, t),
                    plane: a.plane,
                });
            }
        }
    }
    out.extend(ways.last().copied());
    out
}

/// `NavMesh::DrapeHeightAt(x, y, prev)`: of the heights `alt` answers on each of `planes` (the
/// navmesh planes whose trapezoids hold the point), the one nearest `prev`; `None` when none
/// answers. Without `prev` (the line's first point and no player): the point's own plane,
/// GWToolbox's `QueryAltAt(seed_pos, zplane)`.
pub fn drape_height_at(
    point: MapPoint,
    prev: Option<f32>,
    planes: impl IntoIterator<Item = u32>,
    alt: &mut dyn FnMut(MapPoint) -> Option<f32>,
) -> Option<f32> {
    let Some(prev) = prev else {
        return alt(point);
    };
    planes
        .into_iter()
        .filter_map(|plane| alt(MapPoint::new(point.x, point.y, plane)))
        .min_by(|a, b| (a - prev).abs().total_cmp(&(b - prev).abs()))
}

/// The drape's height source: a point (on its path plane) and the previous height, to the
/// walkable surface there ([`drape_height_at`] in Eden).
pub type Surface<'a> = dyn FnMut(MapPoint, Option<f32>) -> Option<f32> + 'a;

/// `AddPolyToDevice`'s heights: each sample's from `alt` given the previous height; an unknown
/// one holds the previous height (`seed` before the first, the player's); leading unknowns take
/// the first known height; every height lifted by [`Z_LIFT`]. `None` when no height is known.
pub fn heights(at: &[Sample], seed: Option<f32>, alt: &mut Surface<'_>) -> Option<Vec<f32>> {
    heights_lifted(at, seed, Z_LIFT, alt)
}

/// [`heights`] lifted by `lift` (the Options' `z_lift`).
pub fn heights_lifted(
    at: &[Sample],
    seed: Option<f32>,
    lift: f32,
    alt: &mut Surface<'_>,
) -> Option<Vec<f32>> {
    let mut prev = seed;
    let raw: Vec<Option<f32>> = at
        .iter()
        .map(|s| {
            let z = alt(MapPoint::new(s.at[0], s.at[1], s.plane), prev).or(prev);
            prev = z;
            z
        })
        .collect();
    let mut last = raw.iter().flatten().next().copied()?;
    Some(
        raw.into_iter()
            .map(|z| {
                last = z.unwrap_or(last);
                last - lift
            })
            .collect(),
    )
}

/// The draped centre line over `points` (each on its plane in `planes`): [`samples`] with their
/// [`heights`]. Empty under two distinct points or with no height known.
pub fn centre_line(
    points: &[[f32; 2]],
    planes: &[u32],
    lattice: Option<Lattice>,
    seed: Option<f32>,
    alt: &mut Surface<'_>,
) -> Vec<[f32; 3]> {
    centre_line_lifted(points, planes, (lattice, seed, Z_LIFT, LERP_STEPS), alt)
}

/// [`centre_line`] lifted by `lift`, each segment in at least `lerp_steps`
/// ([`samples_stepped`]).
pub fn centre_line_lifted(
    points: &[[f32; 2]],
    planes: &[u32],
    (lattice, seed, lift, lerp_steps): (Option<Lattice>, Option<f32>, f32, u32),
    alt: &mut Surface<'_>,
) -> Vec<[f32; 3]> {
    let s = samples_stepped(points, planes, lattice, lerp_steps);
    if s.len() < 2 {
        return Vec::new();
    }
    heights_lifted(&s, seed, lift, alt).map_or_else(Vec::new, |z| {
        s.iter()
            .zip(z)
            .map(|(s, z)| [s.at[0], s.at[1], z])
            .collect()
    })
}

/// How the line is seen this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineView {
    /// The camera's eye.
    pub eye: [f32; 3],
    /// Its look-at target: the dashes' and the fade's centre (`cam->look_at_target`).
    pub target: [f32; 3],
    /// World units one pixel spans per unit of distance from the eye: `2 tan(fov_y / 2) /
    /// viewport height`.
    pub px_per_distance: f32,
}

/// How the line is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineStyle {
    /// Its width on screen.
    pub thickness_px: f32,
    /// GWToolbox's dashes ([`DASH_PERIOD`], [`DASH_ON`]).
    pub dotted: bool,
    /// `render_max_distance` ([`RENDER_MAX_DISTANCE`] by default).
    pub max_distance: f32,
    /// `fog_factor`, `0..=1` ([`FOG_FACTOR`] by default).
    pub fog_factor: f32,
}

impl LineStyle {
    /// `SetDistanceFog`'s `fog_starts_at`: `max − max · fog_factor`.
    #[must_use]
    pub fn fog_start(&self) -> f32 {
        self.max_distance - self.max_distance * self.fog_factor.clamp(0.0, 1.0)
    }
}

fn along(a: [f32; 3], d: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

/// The pixel shader's visibility at distance `dist` from the target: inside the far limit and,
/// dotted, on a dash.
fn shown(dist: f32, style: &LineStyle) -> bool {
    dist < style.max_distance && (!style.dotted || dist.rem_euclid(DASH_PERIOD) <= DASH_ON)
}

/// What is left of the colour at `dist`: 1 up to the fog start, then down to 0 at the far
/// limit (the shader's lerp to `(0, 0, 0, 0)`).
#[must_use]
pub fn fade(dist: f32, style: &LineStyle) -> f32 {
    let start = style.fog_start();
    if dist <= start {
        return 1.0;
    }
    let span = style.max_distance - start;
    if span <= EPSILON {
        return 0.0;
    }
    (1.0 - (dist - start) / span).clamp(0.0, 1.0)
}

/// Where `a + t d` is `r` from `c`, for `t` in `(0, 1)`.
fn at_distance(a: [f32; 3], d: [f32; 3], c: [f32; 3], r: f32) -> [Option<f32>; 2] {
    let ac = sub3(a, c);
    let qa = dot3(d, d);
    let qb = 2.0 * dot3(ac, d);
    let qc = dot3(ac, ac) - r * r;
    let disc = qb * qb - 4.0 * qa * qc;
    if qa < EPSILON || disc < 0.0 {
        return [None, None];
    }
    let root = disc.sqrt();
    let inside = |t: f32| (t > 0.0 && t < 1.0).then_some(t);
    [
        inside((-qb - root) / (2.0 * qa)),
        inside((-qb + root) / (2.0 * qa)),
    ]
}

/// The line over `line` (the draped centre, [`centre_line`]) as a triangle list, each vertex
/// with what is left of the colour ([`fade`]): every segment cut where its distance to the
/// target crosses a dash edge, the fog start or the far limit, the shown pieces
/// [`LineStyle::thickness_px`] wide, facing the eye.
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the view's and line's vectors"
)]
pub fn line_triangles(
    line: &[[f32; 3]],
    view: &LineView,
    style: &LineStyle,
) -> Vec<([f32; 3], f32)> {
    let mut out = Vec::new();
    let c = view.target;
    let dist = |p: [f32; 3]| dot3(sub3(p, c), sub3(p, c)).sqrt();
    let (fog_start, max_distance) = (style.fog_start(), style.max_distance);
    for pair in line.windows(2) {
        let &[a, b] = pair else {
            continue;
        };
        let d = sub3(b, a);
        if dot3(d, d) < EPSILON {
            continue;
        }
        // The nearest and farthest distances along the segment bound the cuts.
        let t_near = (-dot3(sub3(a, c), d) / dot3(d, d)).clamp(0.0, 1.0);
        let (near, far) = (dist(along(a, d, t_near)), dist(a).max(dist(b)));
        if near >= max_distance {
            continue;
        }
        let mut radii = vec![fog_start, max_distance];
        if style.dotted {
            let mut k = (near / DASH_ON).floor();
            while k * DASH_ON <= far.min(max_distance) {
                radii.push(k * DASH_ON);
                k += 1.0;
            }
        }
        let mut ts = vec![0.0, 1.0];
        ts.extend(
            radii
                .into_iter()
                .flat_map(|r| at_distance(a, d, c, r))
                .flatten(),
        );
        ts.sort_by(f32::total_cmp);
        ts.dedup_by(|x, y| (*x - *y).abs() < EPSILON);
        for w in ts.windows(2) {
            let &[t0, t1] = w else {
                continue;
            };
            if !shown(dist(along(a, d, f32::midpoint(t0, t1))), style) {
                continue;
            }
            let ends = [along(a, d, t0), along(a, d, t1)].map(|p| {
                let to_eye = sub3(view.eye, p);
                let side = cross3(d, to_eye);
                let len = dot3(side, side).sqrt();
                let half =
                    style.thickness_px * 0.5 * view.px_per_distance * dot3(to_eye, to_eye).sqrt();
                (len > EPSILON).then(|| {
                    let s = side.map(|v| v / len * half);
                    (along(p, s, 1.0), along(p, s, -1.0), fade(dist(p), style))
                })
            });
            let [Some((l0, r0, f0)), Some((l1, r1, f1))] = ends else {
                continue;
            };
            out.extend([(l0, f0), (r0, f0), (l1, f1), (l1, f1), (r0, f0), (r1, f1)]);
        }
    }
    out
}

/// A point and how far it is from the target.
type Reached = ([f32; 3], f32);

/// How far a cut of [`shown_triangles`] may be off the pixel shader's circle.
const CUT_TOLERANCE: f32 = 1.0;
/// The most times [`shown_triangles`] halves a triangle.
const MAX_HALVINGS: u8 = 16;

/// The convex polygon `poly` (points with their distances) less what lies
/// past the distance `r`, or before it.
fn clip_at(poly: &[([f32; 3], f32)], r: f32, keep_inside: bool) -> Vec<([f32; 3], f32)> {
    let side = |d: f32| if keep_inside { d - r } else { r - d };
    let mut out = Vec::with_capacity(poly.len().saturating_add(1));
    for (&(a, da), &(b, db)) in poly.iter().zip(poly.iter().cycle().skip(1)) {
        let (sa, sb) = (side(da), side(db));
        if sa <= 0.0 {
            out.push((a, da));
        }
        if (sa < 0.0 && sb > 0.0) || (sa > 0.0 && sb < 0.0) {
            out.push((along(a, sub3(b, a), sa / (sa - sb)), r));
        }
    }
    out
}

/// The parts of the triangle list `corners` the pixel shader shows (`shown`),
/// each vertex with what is left of the colour ([`fade`]): a triangle that
/// crosses a dash edge or the far limit is halved until its sides are nearly
/// straight against that circle, then cut there.
#[must_use]
pub fn shown_triangles(
    corners: &[[f32; 3]],
    target: [f32; 3],
    style: &LineStyle,
) -> Vec<([f32; 3], f32)> {
    let max = style.max_distance;
    let dist = |p: [f32; 3]| dot3(sub3(p, target), sub3(p, target)).sqrt();
    let mut out = Vec::with_capacity(corners.len());
    let mut todo: Vec<([Reached; 3], u8)> = Vec::new();
    for &tri in corners.as_chunks::<3>().0 {
        todo.push((tri.map(|p| (p, dist(p))), 0));
        while let Some((tri, halvings)) = todo.pop() {
            let [a, b, c] = tri;
            let side = |a: Reached, b: Reached| {
                let d = sub3(b.0, a.0);
                dot3(d, d)
            };
            let (ab, bc, ca) = (side(a, b), side(b, c), side(c, a));
            let longest = ab.max(bc).max(ca);
            // Every point of it is between these: the nearest one is at most the
            // longest side over the root of 3 from a corner, square to the target.
            let corner = a.1.min(b.1).min(c.1);
            let near = (corner * corner - longest / 3.0).max(0.0).sqrt();
            let far = a.1.max(b.1).max(c.1);
            if near >= max || !far.is_finite() {
                continue;
            }
            #[allow(clippy::float_cmp, reason = "whole numbers, compared exactly")]
            let same_dash = !style.dotted || (near / DASH_ON).floor() == (far / DASH_ON).floor();
            if same_dash && far < max {
                if shown(far, style) {
                    out.extend(tri.map(|(p, d)| (p, fade(d, style))));
                }
                continue;
            }
            if longest > 8.0 * CUT_TOLERANCE * near.max(DASH_ON) && halvings < MAX_HALVINGS {
                // The longest side's middle, in the triangle's own turn.
                let (a, b, c) = if ab >= bc && ab >= ca {
                    (a, b, c)
                } else if bc >= ca {
                    (b, c, a)
                } else {
                    (c, a, b)
                };
                let mid = along(a.0, sub3(b.0, a.0), 0.5);
                let mid = (mid, dist(mid));
                let halvings = halvings.saturating_add(1);
                todo.extend([([a, mid, c], halvings), ([mid, b, c], halvings)]);
                continue;
            }
            let mut start = if style.dotted {
                (near / DASH_PERIOD).floor() * DASH_PERIOD
            } else {
                0.0
            };
            while start <= far && start < max {
                let end = if style.dotted { start + DASH_ON } else { max };
                let piece = clip_at(&clip_at(&tri, start, false), end.min(max), true);
                if let Some((&first, rest)) = piece.split_first() {
                    for pair in rest.windows(2) {
                        if let &[b, c] = pair {
                            out.extend([first, b, c].map(|(p, d)| (p, fade(d, style))));
                        }
                    }
                }
                start += DASH_PERIOD.max(end - start);
            }
        }
    }
    out
}

/// One polyline's draped centre line, re-draped only when its input changes: the line (whose
/// head is the player, so any player move re-anchors it, GWToolbox's `from_player_pos`), its
/// planes, the seed or the lattice.
#[derive(Clone, Debug, Default)]
pub struct Drape {
    key: Option<DrapeKey>,
    line: Vec<[f32; 3]>,
    /// `z_lift` ([`Z_LIFT`] while `None`).
    lift: Option<f32>,
    /// `lerp_steps_per_line` ([`LERP_STEPS`] while `None`).
    lerp_steps: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DrapeKey {
    points: Vec<[u32; 2]>,
    planes: Vec<u32>,
    seed: Option<u32>,
    lattice: Option<[u32; 2]>,
}

impl Drape {
    /// Re-drapes `line` when its input changed; whether it did.
    pub fn update(
        &mut self,
        line: &Polyline,
        lattice: Option<Lattice>,
        seed: Option<f32>,
        alt: &mut Surface<'_>,
    ) -> bool {
        let key = DrapeKey {
            points: line.points.iter().map(|p| p.map(f32::to_bits)).collect(),
            planes: line.planes.clone(),
            seed: seed.map(f32::to_bits),
            lattice: lattice.map(|l| [l.min_x.to_bits(), l.max_y.to_bits()]),
        };
        if self.key.as_ref() == Some(&key) {
            return false;
        }
        let lift = self.lift.unwrap_or(Z_LIFT);
        let steps = self.lerp_steps.unwrap_or(LERP_STEPS);
        self.line = centre_line_lifted(
            &line.points,
            &line.planes,
            (lattice, seed, lift, steps),
            alt,
        );
        self.key = Some(key);
        true
    }

    /// Drapes from now on `lift` above the ground; a change
    /// re-drapes at the next [`Self::update`].
    pub fn set_lift(&mut self, lift: f32) {
        if self.lift.is_none_or(|l| l.to_bits() != lift.to_bits()) {
            self.lift = Some(lift);
            self.key = None;
        }
    }

    /// Cuts each segment in at least `steps` from now on (GWToolbox's
    /// `need_sync_markers` on a change: re-drapes at the next
    /// [`Self::update`]).
    pub fn set_lerp_steps(&mut self, steps: u32) {
        if self.lerp_steps != Some(steps) {
            self.lerp_steps = Some(steps);
            self.key = None;
        }
    }

    /// The draped centre line, world space.
    #[must_use]
    pub fn line(&self) -> &[[f32; 3]] {
        &self.line
    }
}

#[cfg(test)]
#[path = "drape_tests.rs"]
mod tests;
