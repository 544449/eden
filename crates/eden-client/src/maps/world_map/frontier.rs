//! The Factions frontier line: the
//! glowing red / blue strips along the border between Luxon and Kurzick
//! ground on Cantha's world map and Mission Map.
//!
//! | Rule |
//! |---|
//! | World 2 only; regions 0 and 1 (= faction ids 0 Kurzick, 1 Luxon), textures 265588 / 265590 |
//! | A control point per world mission with an icon point (both coordinates non-zero) and a controlling faction; at `(x, −y)` |
//! | The raster: bounds ± 1000 around the points, 25-unit cells, nodes from `min + 25` |
//! | The field at a node: per point within 1000, `w = 1/(0.05 d + 1)` (d < 500) or `1/13 − 7.692e-5 d`; own and other sums; `v = (1 − 1/(S_own + 1)) − (1 − 1/(S_other + 1))`; the stored gradient `G_own·f_own/S_own − G_other·f_other/S_other`, `G = Σ (c − p)·w'/d` |
//! | A point on every grid edge whose ends' `v` have opposite signs (strict), at the linear zero; gradient and `S_other` interpolated |
//! | The points linked into chains: Eden joins the edge points of each square into polylines (marching squares) |
//! | A closed chain ends on its head again |
//! | The strip: per point the outer edge at `p + normalize(g) · −32` (v = 1), the line at `p` (v = 0); alpha `255·(S_other − 0.17)/(0.18 − 0.17)` floored, 0 / 255 outside; white `alpha << 24 \| 0xffffff`; a segment with both alphas 0 is skipped; a drawn one shares the previous pair unless that was skipped or `u` wrapped; two triangles `n−4, n−3, n−2` / `n−2, n−3, n−1` |
//! | The along-line `u`: `+= \|Δmid\| / \|mean offset\| · 0.5`, the mids at half the offset; wrapped by ±1000 past ±1000 |
//! | The client draws it on the world map only; the Mission Map's frontier is **OURS** (the mission map shows the faction borders too) |

use std::collections::HashMap;

/// The world with a frontier (Cantha).
pub const FRONTIER_WORLD: u32 = 2;
/// The strips' textures by region (0 Kurzick blue, 1 Luxon red).
pub const STRIP_FILES: [u32; 2] = [265_588, 265_590];
/// Raster cell, world-map units.
const CELL: f32 = 25.0;
/// Bounds margin.
const MARGIN: f32 = 1000.0;
/// Near falloff slope, split distance, far slope and intercept, max distance².
const NEAR_SLOPE: f32 = 0.05;
const SPLIT: f32 = 500.0;
const FAR_SLOPE: f32 = f32::from_bits(0x38a1_51c4);
const FAR_INTERCEPT: f32 = f32::from_bits(0x3d9d_89d9);
const MAX_D2: f32 = 1_000_000.0;
/// The iso threshold.
const THRESHOLD: f32 = 0.0;
/// The alpha ramp over the other side's sum.
const ALPHA_FROM: f32 = 0.17;
const ALPHA_TO: f32 = 0.18;
/// The strip's width, world-map units (`g` scaled to `−32`).
const WIDTH: f32 = -32.0;
/// The along-line texture scale.
const U_SCALE: f32 = 0.5;
/// `u` past ±this restarts the strip shifted back by it.
const U_WRAP: f32 = 1000.0;
/// A runaway guard on the grid (OURS): the Cantha map is ~10⁴ units, so
/// ≤ 10⁶ nodes in practice.
const MAX_NODES: usize = 4_000_000;

/// One control point: a town's icon point in the raster's frame `(x, −y)`,
/// and its region (its controlling faction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlPoint {
    /// The icon point as `(x, −y)`.
    pub at: [f32; 2],
    /// 0 Kurzick, 1 Luxon.
    pub region: u32,
}

/// The control points: world 2's missions with an icon point and a
/// controlling faction (`faction(m)`, 4 = none), in mission order.
#[must_use]
pub fn control_points(
    zones: &[super::ZoneMapData],
    faction: &dyn Fn(u32) -> u32,
) -> Vec<ControlPoint> {
    #[allow(clippy::cast_precision_loss, reason = "world-map units")]
    let f = |v: u32| v as f32;
    zones
        .iter()
        .enumerate()
        .filter(|(_, z)| z.world == FRONTIER_WORLD && z.icon[0] != 0 && z.icon[1] != 0)
        .filter_map(|(m, z)| {
            let region = faction(u32::try_from(m).ok()?);
            (region < 2).then(|| ControlPoint {
                at: [f(z.icon[0]), -f(z.icon[1])],
                region,
            })
        })
        .collect()
}

/// One sample of the field.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    v: f32,
    g: [f32; 2],
    other: f32,
}

/// The field at `p` for `region`.
#[allow(clippy::many_single_char_names, reason = "the formulas' short names")]
fn sample(points: &[ControlPoint], region: u32, p: [f32; 2]) -> Sample {
    let (mut s_own, mut s_other) = (0.0_f32, 0.0_f32);
    let (mut g_own, mut g_other) = ([0.0_f32; 2], [0.0_f32; 2]);
    for c in points {
        let (dx, dy) = (c.at[0] - p[0], c.at[1] - p[1]);
        let d2 = dx * dx + dy * dy;
        if d2 >= MAX_D2 {
            continue;
        }
        let d = d2.sqrt();
        let (w, dw) = if d < SPLIT {
            let w = 1.0 / (d * NEAR_SLOPE + 1.0);
            (w, NEAR_SLOPE * w * -w)
        } else {
            (FAR_INTERCEPT - d * FAR_SLOPE, -FAR_SLOPE)
        };
        // The client divides by `d`; a node on a town (d = 0) adds no slope.
        let k = if d > 0.0 { dw / d } else { 0.0 };
        let (s, g) = if c.region == region {
            (&mut s_own, &mut g_own)
        } else {
            (&mut s_other, &mut g_other)
        };
        *s += w;
        g[0] += dx * k;
        g[1] += dy * k;
    }
    let f_own = 1.0 - 1.0 / (s_own + 1.0);
    let f_other = 1.0 - 1.0 / (s_other + 1.0);
    let ratio = |f: f32, s: f32| if s > 0.0 { f / s } else { 0.0 };
    let (a, b) = (ratio(f_own, s_own), ratio(f_other, s_other));
    Sample {
        v: f_own - f_other - THRESHOLD,
        g: [g_own[0] * a - g_other[0] * b, g_own[1] * a - g_other[1] * b],
        other: s_other,
    }
}

/// One frontier point: where the line crosses a grid edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrontierPoint {
    /// Raster frame `(x, −y)`.
    pub at: [f32; 2],
    /// The stored gradient.
    pub g: [f32; 2],
    /// The other side's sum.
    pub other: f32,
}

fn lerp_point(a: (&Sample, [f32; 2]), b: (&Sample, [f32; 2])) -> FrontierPoint {
    let t = -a.0.v / (b.0.v - a.0.v);
    let l = |x: f32, y: f32| x + t * (y - x);
    FrontierPoint {
        at: [l(a.1[0], b.1[0]), l(a.1[1], b.1[1])],
        g: [l(a.0.g[0], b.0.g[0]), l(a.0.g[1], b.0.g[1])],
        other: l(a.0.other, b.0.other),
    }
}

/// `region`'s frontier as chains of points (raster frame).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::arithmetic_side_effects,
    reason = "grid counts and edge ids from finite bounds, capped by MAX_NODES"
)]
pub fn chains(points: &[ControlPoint], region: u32) -> Vec<Vec<FrontierPoint>> {
    let Some(first) = points.first() else {
        return Vec::new();
    };
    let mut lo = first.at;
    let mut hi = first.at;
    for c in points {
        lo = [lo[0].min(c.at[0]), lo[1].min(c.at[1])];
        hi = [hi[0].max(c.at[0]), hi[1].max(c.at[1])];
    }
    let (x0, y0) = (lo[0] - MARGIN, lo[1] - MARGIN);
    let nx = ((hi[0] + MARGIN - x0) / CELL).ceil().max(0.0) as usize;
    let ny = ((hi[1] + MARGIN - y0) / CELL).ceil().max(0.0) as usize;
    if nx < 2 || ny < 2 || nx.saturating_mul(ny) > MAX_NODES {
        return Vec::new();
    }
    let node = |i: usize, j: usize| [x0 + CELL * (i + 1) as f32, y0 + CELL * (j + 1) as f32];
    let grid: Vec<Sample> = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .map(|(i, j)| sample(points, region, node(i, j)))
        .collect();
    let at = |i: usize, j: usize| grid.get(j * nx + i);
    // Edge ids: horizontal (i, j)-(i+1, j) = 2·(j·nx + i), vertical
    // (i, j)-(i, j+1) = 2·(j·nx + i) + 1.
    let mut crossing: HashMap<usize, FrontierPoint> = HashMap::new();
    for j in 0..ny {
        for i in 0..nx {
            let Some(a) = at(i, j) else { continue };
            if let Some(b) = (i + 1 < nx).then(|| at(i + 1, j)).flatten()
                && a.v * b.v < 0.0
            {
                crossing.insert(
                    2 * (j * nx + i),
                    lerp_point((a, node(i, j)), (b, node(i + 1, j))),
                );
            }
            if let Some(b) = (j + 1 < ny).then(|| at(i, j + 1)).flatten()
                && a.v * b.v < 0.0
            {
                crossing.insert(
                    2 * (j * nx + i) + 1,
                    lerp_point((a, node(i, j)), (b, node(i, j + 1))),
                );
            }
        }
    }
    // Marching squares: each cell links its crossed edges in pairs.
    let mut links: HashMap<usize, Vec<usize>> = HashMap::new();
    for j in 0..ny.saturating_sub(1) {
        for i in 0..nx.saturating_sub(1) {
            let edges = [
                2 * (j * nx + i),         // bottom
                2 * (j * nx + i + 1) + 1, // right
                2 * ((j + 1) * nx + i),   // top
                2 * (j * nx + i) + 1,     // left
            ];
            let hit: Vec<usize> = edges
                .into_iter()
                .filter(|e| crossing.contains_key(e))
                .collect();
            for &[a, b] in hit.as_chunks::<2>().0 {
                links.entry(a).or_default().push(b);
                links.entry(b).or_default().push(a);
            }
        }
    }
    // Walk the links into chains, starting at the ends, then the loops.
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut starts: Vec<usize> = links
        .iter()
        .filter(|(_, l)| l.len() == 1)
        .map(|(&e, _)| e)
        .collect();
    starts.sort_unstable();
    let mut rest: Vec<usize> = links.keys().copied().collect();
    rest.sort_unstable();
    for start in starts.into_iter().chain(rest) {
        if seen.contains(&start) {
            continue;
        }
        let mut chain = Vec::new();
        let mut cur = Some(start);
        let mut last = start;
        while let Some(e) = cur {
            if !seen.insert(e) {
                break;
            }
            if let Some(p) = crossing.get(&e) {
                chain.push(*p);
            }
            last = e;
            cur = links
                .get(&e)
                .and_then(|l| l.iter().find(|n| !seen.contains(*n)).copied());
        }
        // A loop ends on its head again, as the client's closed chain.
        let closes = chain.len() > 2
            && links.get(&start).is_some_and(|l| l.len() == 2)
            && links.get(&last).is_some_and(|l| l.contains(&start));
        if closes && let Some(&head) = chain.first() {
            chain.push(head);
        }
        if chain.len() >= 2 {
            out.push(chain);
        }
    }
    out
}

/// One strip vertex, world-map units (y back down: `(x, −y)` undone).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripVertex {
    /// World-map position.
    pub at: [f32; 2],
    /// Texture `[u, v]`: `v` 0 on the line, 1 at the outer edge.
    pub uv: [f32; 2],
    /// Vertex alpha.
    pub alpha: u8,
}

/// A region's strip: triangles over [`StripVertex`]es.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strip {
    /// 0 Kurzick, 1 Luxon.
    pub region: u32,
    /// The vertices.
    pub vertices: Vec<StripVertex>,
    /// Triangle list.
    pub indices: Vec<u32>,
}

fn alpha(other: f32) -> u8 {
    if other <= ALPHA_FROM {
        return 0;
    }
    if other >= ALPHA_TO {
        return u8::MAX;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..255, floored as the client's unsigned floor"
    )]
    let a = ((other - ALPHA_FROM) / (ALPHA_TO - ALPHA_FROM) * 255.0).floor() as u8;
    a
}

/// The geoset: `region`'s strip over its chains. Per point the
/// offset `normalize(g) · −32` (a zero `g` stays zero);
/// per segment `du = |mid_b − mid_a| / |(off_a + off_b) / 2| · 0.5` (the
/// mids at half the offset), `u` wrapped by ±1000 past ±1000; a drawn segment
/// adds its far pair and shares its near pair with the segment before, unless
/// that one was skipped or `u` wrapped.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    reason = "n ≥ 4: a segment's four vertices were just pushed"
)]
pub fn strip(region: u32, chains: &[Vec<FrontierPoint>]) -> Strip {
    let mut s = Strip {
        region,
        ..Strip::default()
    };
    let offset = |p: &FrontierPoint| {
        let len = p.g[0].hypot(p.g[1]);
        let k = if len > 0.0 { WIDTH / len } else { 0.0 };
        [p.g[0] * k, p.g[1] * k]
    };
    let add = |p: [f32; 2], d: [f32; 2], k: f32| [p[0] + d[0] * k, p[1] + d[1] * k];
    // Raster `(x, −y)` back to world-map units.
    let wm = |p: [f32; 2]| [p[0], -p[1]];
    for chain in chains {
        let Some((head, rest)) = chain.split_first() else {
            continue;
        };
        let mut prev = head;
        let mut off_prev = offset(head);
        let mut mid_prev = add(head.at, off_prev, 0.5);
        let mut alpha_prev = alpha(head.other);
        let mut u = 0.0_f32;
        let mut restart = true;
        for cur in rest {
            let u0 = if u > U_WRAP {
                restart = true;
                u - U_WRAP
            } else if u < -U_WRAP {
                restart = true;
                u + U_WRAP
            } else {
                u
            };
            let off = offset(cur);
            let mid = add(cur.at, off, 0.5);
            let along = (mid[0] - mid_prev[0]).hypot(mid[1] - mid_prev[1]);
            let across =
                f32::midpoint(off_prev[0], off[0]).hypot(f32::midpoint(off_prev[1], off[1]));
            // The client divides unguarded; OURS: a zero width adds no `u`.
            let du = if across > 0.0 {
                along / across * U_SCALE
            } else {
                0.0
            };
            let a = alpha(cur.other);
            u = u0 + du;
            if a | alpha_prev != 0 {
                if restart {
                    s.vertices.extend([
                        StripVertex {
                            at: wm(add(prev.at, off_prev, 1.0)),
                            uv: [u0, 1.0],
                            alpha: alpha_prev,
                        },
                        StripVertex {
                            at: wm(prev.at),
                            uv: [u0, 0.0],
                            alpha: alpha_prev,
                        },
                    ]);
                }
                s.vertices.extend([
                    StripVertex {
                        at: wm(add(cur.at, off, 1.0)),
                        uv: [u, 1.0],
                        alpha: a,
                    },
                    StripVertex {
                        at: wm(cur.at),
                        uv: [u, 0.0],
                        alpha: a,
                    },
                ]);
                let Ok(n) = u32::try_from(s.vertices.len()) else {
                    return s;
                };
                s.indices.extend([n - 4, n - 3, n - 2, n - 2, n - 3, n - 1]);
                restart = false;
            } else {
                restart = true;
            }
            prev = cur;
            off_prev = off;
            mid_prev = mid;
            alpha_prev = a;
        }
    }
    s
}

/// Both regions' strips; empty off world 2's data.
#[must_use]
pub fn strips(points: &[ControlPoint]) -> Vec<Strip> {
    (0..2)
        .map(|region| strip(region, &chains(points, region)))
        .filter(|s| !s.indices.is_empty())
        .collect()
}

/// A strip placed in a map frame (frame units, y up).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FramedStrip {
    /// 0 Kurzick, 1 Luxon ([`STRIP_FILES`]).
    pub region: u32,
    /// Positions.
    pub positions: Vec<[f32; 2]>,
    /// Texture coordinates.
    pub uv: Vec<[f32; 2]>,
    /// Vertex alphas.
    pub alpha: Vec<u8>,
    /// Triangle list.
    pub indices: Vec<u32>,
}

/// `strip` through a map's world-map → frame transform; `None` when a
/// vertex has no frame point.
#[must_use]
pub fn frame_strip(
    strip: &Strip,
    to_frame: impl Fn(super::WorldMapPos) -> Option<[f32; 2]>,
) -> Option<FramedStrip> {
    let positions = strip
        .vertices
        .iter()
        .map(|v| {
            to_frame(super::WorldMapPos {
                x: v.at[0],
                y: v.at[1],
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(FramedStrip {
        region: strip.region,
        positions,
        uv: strip.vertices.iter().map(|v| v.uv).collect(),
        alpha: strip.vertices.iter().map(|v| v.alpha).collect(),
        indices: strip.indices.clone(),
    })
}

impl super::WorldMapView {
    /// The view shows Cantha, the world with a frontier.
    #[must_use]
    pub const fn shows_frontier(&self) -> bool {
        self.world == FRONTIER_WORLD
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlPoint, FrontierPoint, alpha, chains, sample, strip, strips};

    fn town(x: f32, y: f32, region: u32) -> ControlPoint {
        ControlPoint { at: [x, y], region }
    }

    /// The field: on a lone own town `v > 0`, on a lone other town `v < 0`;
    /// midway between one of each `v = 0` and the slope points at the own
    /// town's side. `w(0) = 1`, `v = 0.5 − 0`.
    #[test]
    fn the_field_favours_the_own_towns() {
        let pts = [town(0.0, 0.0, 0), town(200.0, 0.0, 1)];
        assert!(sample(&pts, 0, [0.0, 0.0]).v > 0.0);
        assert!(sample(&pts, 0, [200.0, 0.0]).v < 0.0);
        let mid = sample(&pts, 0, [100.0, 0.0]);
        assert!(mid.v.abs() < 1e-6, "{mid:?}");
        // The stored gradient is −∇v: it points away from the own town.
        assert!(mid.g[0] > 0.0, "{mid:?}");
    }

    /// Two towns 190 apart: region 0's chain is the perpendicular bisector
    /// (x = 95 within a cell's interpolation; a node exactly on `v = 0`
    /// makes no crossing, the client's strict test) across the raster, and
    /// its strip lies on the own side (x < 95, the outer edge 32 out).
    /// **Fails if** the outer edge goes the other way.
    #[test]
    fn two_towns_make_one_straight_frontier() {
        let pts = [town(0.0, 0.0, 0), town(190.0, 0.0, 1)];
        let c = chains(&pts, 0);
        assert_ne!(c.len(), 0);
        let near: Vec<_> = c
            .iter()
            .flatten()
            .filter(|p| p.at[1].abs() < 100.0)
            .collect();
        assert_ne!(near.len(), 0);
        for p in &near {
            assert!((p.at[0] - 95.0).abs() < 1.0, "{p:?}");
        }
        let s = strips(&pts);
        let kurzick = s.iter().find(|s| s.region == 0).expect("region 0's strip");
        let outer = kurzick
            .vertices
            .iter()
            .find(|v| v.uv[1] > 0.5 && v.alpha > 0)
            .expect("an outer vertex");
        assert!((outer.at[0] - 63.0).abs() < 1.5, "{outer:?}");
    }

    /// No towns, or one region alone: no frontier.
    #[test]
    fn one_side_alone_has_no_frontier() {
        assert_eq!(strips(&[]), []);
        assert_eq!(strips(&[town(0.0, 0.0, 1), town(50.0, 0.0, 1)]), []);
    }

    fn point(x: f32, other: f32) -> FrontierPoint {
        FrontierPoint {
            at: [x, 0.0],
            g: [0.0, 1.0],
            other,
        }
    }

    /// A drawn segment shares the pair before it; `u` steps `|Δmid| / |offset|
    /// · 0.5` (10 / 32 · 0.5); the outer edge is 32 against `g`, in world-map
    /// units `(x, −y)`; a segment with both alphas 0 is skipped and the next
    /// one restarts. **Fails if** every segment gets four vertices, `u` steps
    /// by `/32`, or the skipped run is drawn.
    #[test]
    fn the_strip_shares_pairs_and_steps_u_by_half_a_width() {
        let s = strip(
            0,
            &[vec![point(0.0, 1.0), point(10.0, 1.0), point(20.0, 1.0)]],
        );
        assert_eq!(s.vertices.len(), 6, "{s:?}");
        assert_eq!(s.indices, [0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5]);
        let u: Vec<f32> = s.vertices.iter().map(|v| v.uv[0]).collect();
        assert_eq!(u, [0.0, 0.0, 0.156_25, 0.156_25, 0.3125, 0.3125]);
        assert_eq!(s.vertices[0].at, [0.0, 32.0], "outer: raster y −32");
        assert_eq!(s.vertices[1].at, [0.0, 0.0]);
        // 255, 0, 0, 255: the first and last segments, each with its own
        // start pair.
        let gap = strip(
            0,
            &[vec![
                point(0.0, 1.0),
                point(10.0, 0.0),
                point(20.0, 0.0),
                point(30.0, 1.0),
            ]],
        );
        assert_eq!(gap.vertices.len(), 8, "{gap:?}");
        assert_eq!(gap.indices.len(), 12);
        assert_eq!(gap.vertices[4].at, [20.0, 32.0], "the restart pair");
    }

    /// The alpha ramp over `S_other`: 0 at ≤ 0.17, 255 at ≥ 0.18, floored
    /// between.
    #[test]
    fn the_alpha_ramps_over_the_other_sum() {
        assert_eq!(alpha(0.17), 0);
        assert_eq!(alpha(0.175), 127);
        assert_eq!(alpha(0.18), 255);
        assert_eq!(alpha(2.0), 255);
    }

    /// A Kurzick town ringed by Luxon towns: region 0's frontier is one
    /// closed loop around it, ending on its head. **Fails if** the loop is
    /// left open (the client's walk draws the closing segment).
    #[test]
    fn a_ringed_town_has_a_closed_frontier() {
        let pts = [
            town(0.0, 0.0, 0),
            town(300.0, 0.0, 1),
            town(-300.0, 0.0, 1),
            town(0.0, 300.0, 1),
            town(0.0, -300.0, 1),
        ];
        let c = chains(&pts, 0);
        assert_eq!(c.len(), 1, "{}", c.len());
        let loop_ = &c[0];
        assert_eq!(loop_.first(), loop_.last());
        assert!(loop_.iter().all(|p| p.at[0].hypot(p.at[1]) < 300.0));
    }

    /// The capture state decides the side: a contested town between a fixed
    /// Kurzick and a fixed Luxon town (the controlling faction: Luxon
    /// iff `boundary <` the town's capture value) moves the frontier past
    /// itself. **Fails if** the boundary is ignored or the comparison reversed.
    #[test]
    fn the_capture_boundary_moves_the_frontier() {
        use super::super::ZoneMapData;
        use super::super::icons::{NO_FACTION, controlling_faction};
        use super::control_points;
        /// The capture value of the contested town.
        const CAPTURE: u32 = 5;
        let zone = |x: u32| ZoneMapData {
            world: super::FRONTIER_WORLD,
            icon: [x, 1000],
            ..Default::default()
        };
        let zones = [zone(1000), zone(1200), zone(1400)];
        // [faction, capture] per zone: Kurzick, contested, Luxon.
        let rows = [[0, 0], [NO_FACTION, CAPTURE], [1, 0]];
        let crossing_x = |boundary| {
            let f = |m: u32| {
                let [faction, capture] = rows[usize::try_from(m).unwrap()];
                controlling_faction(super::FRONTIER_WORLD, faction, capture, Some(boundary))
            };
            let pts = control_points(&zones, &f);
            assert_eq!(pts.len(), 3);
            assert_eq!(pts[0].at, [1000.0, -1000.0], "(x, −y)");
            chains(&pts, 0)
                .iter()
                .flatten()
                .find(|p| (p.at[1] + 1000.0).abs() < 13.0)
                .map(|p| p.at[0])
                .expect("a crossing on the towns' row")
        };
        assert!(crossing_x(9) > 1200.0, "boundary 9 ≥ 5: Kurzick");
        assert!(crossing_x(3) < 1200.0, "boundary 3 < 5: Luxon");
        // Off Cantha, or no faction: no control point.
        let off = [ZoneMapData {
            world: 0,
            ..zone(1000)
        }];
        assert_eq!(control_points(&off, &|_| 0), []);
        assert_eq!(control_points(&zones, &|_| NO_FACTION), []);
    }
}
