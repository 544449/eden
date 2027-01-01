//! The map mods' output: one primitive list, projected onto
//! each of the three surfaces (compass, mission map, world map). Renderer-neutral: plain
//! numbers, no asset type.
//!
//! [`OverlayPrim::Polyline`] is the quest path's; [`OverlayPrim::Ring`] and
//! [`OverlayPrim::Polygon`] GWToolbox's playbook drawings (`PlaybooksWindow.cpp`
//! `DrawCard`: an outline, and a fill when the drawing is filled). A ring is
//! [`RING_POINTS`] points round (`CirclePoints`).
//!
//! A path's head is re-anchored to the player **in the model**, so a
//! polyline is a static list here. The compass clip is done on the CPU: a
//! polyline is cut at the [`COMPASS_REACH`] disc, a fill's triangles are cut
//! to it ([`fills_on_compass`]).

use crate::maps::line_width::{LineWidth, pixels_per_gwinch};
use crate::maps::transform::{
    COMPASS_REACH, CompassBasis, GamePos, Rect4f, Rect4u, WorldMapPos, game_to_world_map,
    world_to_compass,
};

/// The coordinates a primitive's points are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// The current map's game units.
    Game,
    /// World-map units (another map's leg).
    WorldMap,
}

/// A line through `points`.
#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    /// The points, in `space`.
    pub points: Vec<[f32; 2]>,
    /// Each point's path plane (for a terrain drape), or empty.
    pub planes: Vec<u32>,
    /// The points' space.
    pub space: Space,
    /// Width: pixels (frame units), or gwinches scaled by each surface.
    pub width: LineWidth,
    /// `0xAARRGGBB`.
    pub rgba: u32,
}

/// A circle, game units.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    /// The centre.
    pub centre: [f32; 2],
    /// The radius.
    pub radius: f32,
    /// The outline's width.
    pub width: LineWidth,
    /// `0xAARRGGBB`, the outline's and the fill's.
    pub rgba: u32,
    /// Filled as well as outlined.
    pub filled: bool,
}

/// A closed polygon, game units (the closing point not repeated).
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon {
    /// The corners, at least three.
    pub points: Vec<[f32; 2]>,
    /// The outline's width; `None`: no outline.
    pub width: Option<LineWidth>,
    /// `0xAARRGGBB`, the outline's and the fill's.
    pub rgba: u32,
    /// Filled as well as outlined.
    pub filled: bool,
}

/// One mod primitive.
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayPrim {
    /// A line.
    Polyline(Polyline),
    /// A circle.
    Ring(Ring),
    /// A polygon.
    Polygon(Polygon),
}

/// `CirclePoints`' `segments`.
pub const RING_POINTS: u16 = 48;

impl OverlayPrim {
    /// The line, when it is one.
    #[must_use]
    pub const fn polyline(&self) -> Option<&Polyline> {
        match self {
            Self::Polyline(p) => Some(p),
            Self::Ring(_) | Self::Polygon(_) => None,
        }
    }

    /// The outline as a line: a polyline itself, a ring or polygon closed
    /// (`CardOutline`: the first point repeated); `None` for a polygon of
    /// fewer than three corners or no width (a fill only: an arrow).
    #[must_use]
    pub fn outline(&self) -> Option<std::borrow::Cow<'_, Polyline>> {
        let closed = |mut points: Vec<[f32; 2]>, width, rgba| {
            points.extend(points.first().copied());
            Polyline {
                points,
                planes: Vec::new(),
                space: Space::Game,
                width,
                rgba,
            }
        };
        match self {
            Self::Polyline(p) => Some(std::borrow::Cow::Borrowed(p)),
            Self::Ring(r) => Some(std::borrow::Cow::Owned(closed(
                ring_points(r.centre, r.radius),
                r.width,
                r.rgba,
            ))),
            Self::Polygon(p) => p
                .width
                .filter(|_| p.points.len() >= 3)
                .map(|width| std::borrow::Cow::Owned(closed(p.points.clone(), width, p.rgba))),
        }
    }

    /// The filled area's corners (`CardFill`) and colour; `None` unfilled.
    #[must_use]
    pub fn fill(&self) -> Option<(Vec<[f32; 2]>, u32)> {
        match self {
            Self::Polyline(_) => None,
            Self::Ring(r) => r.filled.then(|| (ring_points(r.centre, r.radius), r.rgba)),
            Self::Polygon(p) => {
                (p.filled && p.points.len() >= 3).then(|| (p.points.clone(), p.rgba))
            }
        }
    }
}

/// `CirclePoints`: [`RING_POINTS`] points round `centre`.
#[must_use]
pub fn ring_points(centre: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    let step = std::f32::consts::TAU / f32::from(RING_POINTS);
    (0..RING_POINTS)
        .map(|i| {
            let (sin, cos) = (step * f32::from(i)).sin_cos();
            [
                radius.mul_add(cos, centre[0]),
                radius.mul_add(sin, centre[1]),
            ]
        })
        .collect()
}

/// A filled area as one surface draws it: a triangle list in that surface's
/// units, three points per triangle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceFill {
    /// The corners.
    pub triangles: Vec<[f32; 2]>,
    /// `0xAARRGGBB`.
    pub rgba: u32,
}

/// A primitive as one surface draws it: `points` in that surface's units (see each projector).
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceLine {
    /// The projected points.
    pub points: Vec<[f32; 2]>,
    /// Width, frame units.
    pub width_px: f32,
    /// `0xAARRGGBB`.
    pub rgba: u32,
}

/// The clip radius: a hair inside [`COMPASS_REACH`], so a point on the cut is not culled by
/// [`world_to_compass`]'s own rim test.
const COMPASS_CLIP: f32 = COMPASS_REACH * 0.999_9;

/// The compass's lines: the [`Space::Game`] polylines cut at the disc around `origin`, as
/// normalised canvas positions (`CompassCanvas` `u, v`; `(0.5, 0.5)` the viewpoint). Other
/// maps' legs are not on the compass. A gwinch width is drawn one pixel wide
/// ([`on_compass_sized`] scales it).
#[must_use]
pub fn on_compass(prims: &[OverlayPrim], origin: GamePos, basis: CompassBasis) -> Vec<SurfaceLine> {
    on_compass_sized(prims, origin, basis, 0.0)
}

/// [`on_compass`] on a canvas `side` frame units across: a gwinch width
/// scales with the compass's zoom ([`LineWidth::on_surface`]).
#[must_use]
pub fn on_compass_sized(
    prims: &[OverlayPrim],
    origin: GamePos,
    basis: CompassBasis,
    side: f32,
) -> Vec<SurfaceLine> {
    let uv = |p: [f32; 2]| {
        world_to_compass(origin, basis, GamePos { x: p[0], y: p[1] }).map(|c| [c.u, c.v])
    };
    let ppg = pixels_per_gwinch([origin.x, origin.y], &uv) * side;
    let mut out = Vec::new();
    for p in prims.iter().filter_map(OverlayPrim::outline) {
        if p.space != Space::Game {
            continue;
        }
        for run in clip_to_disc(&p.points, [origin.x, origin.y], COMPASS_CLIP) {
            let points: Vec<[f32; 2]> = run
                .iter()
                .filter_map(|&[x, y]| world_to_compass(origin, basis, GamePos { x, y }))
                .map(|c| [c.u, c.v])
                .collect();
            if points.len() >= 2 {
                out.push(SurfaceLine {
                    points,
                    width_px: p.width.on_surface(ppg),
                    rgba: p.rgba,
                });
            }
        }
    }
    out
}

/// A map frame's lines (mission map or world map): `game` and `world` take a point to the
/// frame's units, `None` where the surface cannot place it (no world-map rect); a polyline with
/// an unplaceable point is not drawn. A gwinch width scales by the current
/// map's pixels per gwinch (`game` is affine: one scale for the map; another
/// map's leg takes it too, as GWToolbox's world map takes the player's).
#[must_use]
pub fn on_frame(
    prims: &[OverlayPrim],
    game: &dyn Fn([f32; 2]) -> Option<[f32; 2]>,
    world: &dyn Fn(WorldMapPos) -> Option<[f32; 2]>,
) -> Vec<SurfaceLine> {
    placed(prims, game, world, None)
}

/// [`on_frame`] on a frame `size` units across, from `(0, 0)`: a line wholly
/// past one of its sides is left out (a map's navmesh has many edges, a
/// zoomed-in world map shows few of them).
///
/// Source: GWToolbox `WorldMapWidget.cpp` (`WorldMapWidget::Draw`).
#[must_use]
pub fn on_frame_within(
    prims: &[OverlayPrim],
    game: &dyn Fn([f32; 2]) -> Option<[f32; 2]>,
    world: &dyn Fn(WorldMapPos) -> Option<[f32; 2]>,
    size: [f32; 2],
) -> Vec<SurfaceLine> {
    placed(prims, game, world, Some(size))
}

/// The least a line reaches past its points when it is tested against the
/// frame, frame units: a thin line is drawn a whole pixel wide.
const LINE_REACH: f32 = 2.0;

fn placed(
    prims: &[OverlayPrim],
    game: &dyn Fn([f32; 2]) -> Option<[f32; 2]>,
    world: &dyn Fn(WorldMapPos) -> Option<[f32; 2]>,
    size: Option<[f32; 2]>,
) -> Vec<SurfaceLine> {
    let ppg = pixels_per_gwinch([0.0, 0.0], game);
    prims
        .iter()
        .filter_map(OverlayPrim::outline)
        .filter_map(|p| {
            let place = |&[x, y]: &[f32; 2]| match p.space {
                Space::Game => game([x, y]),
                Space::WorldMap => world(WorldMapPos { x, y }),
            };
            let width_px = p.width.on_surface(ppg);
            if let Some([w, h]) = size {
                let reach = width_px.max(LINE_REACH);
                // Past the left, right, bottom, top side: every point so far.
                let mut past = [true; 4];
                for at in &p.points {
                    let [x, y] = place(at)?;
                    past[0] &= x < -reach;
                    past[1] &= x > w + reach;
                    past[2] &= y < -reach;
                    past[3] &= y > h + reach;
                    if past == [false; 4] {
                        break;
                    }
                }
                if past.contains(&true) {
                    return None;
                }
            }
            let points = p.points.iter().map(place).collect::<Option<Vec<_>>>()?;
            (points.len() >= 2).then_some(SurfaceLine {
                points,
                width_px,
                rgba: p.rgba,
            })
        })
        .collect()
}

/// The compass's fills: each filled area ear-clipped, its triangles cut to
/// the disc around `origin` (`MinimapRenderer` draws them under the disc's
/// stencil), as normalised canvas positions.
#[must_use]
pub fn fills_on_compass(
    prims: &[OverlayPrim],
    origin: GamePos,
    basis: CompassBasis,
) -> Vec<SurfaceFill> {
    let disc = ring_points([origin.x, origin.y], COMPASS_CLIP);
    prims
        .iter()
        .filter_map(OverlayPrim::fill)
        .filter_map(|(ring, rgba)| {
            let mut triangles = Vec::new();
            for tri in crate::maps::ground_shapes::fill_triangles_stepped(&ring, 1) {
                let cut = clip_convex(&tri, &disc);
                let placed: Vec<[f32; 2]> = cut
                    .iter()
                    .filter_map(|&[x, y]| world_to_compass(origin, basis, GamePos { x, y }))
                    .map(|c| [c.u, c.v])
                    .collect();
                if placed.len() != cut.len() {
                    continue;
                }
                // The cut is convex: a fan from its first corner.
                if let Some((&first, rest)) = placed.split_first() {
                    for pair in rest.windows(2) {
                        if let &[b, c] = pair {
                            triangles.extend([first, b, c]);
                        }
                    }
                }
            }
            (!triangles.is_empty()).then_some(SurfaceFill { triangles, rgba })
        })
        .collect()
}

/// A map frame's fills (mission map or world map), `game` placing a point as
/// for [`on_frame`]; an area with an unplaceable point is not drawn.
#[must_use]
pub fn fills_on_frame(
    prims: &[OverlayPrim],
    game: &dyn Fn([f32; 2]) -> Option<[f32; 2]>,
) -> Vec<SurfaceFill> {
    prims
        .iter()
        .filter_map(OverlayPrim::fill)
        .filter_map(|(ring, rgba)| {
            let triangles = crate::maps::ground_shapes::fill_triangles_stepped(&ring, 1)
                .into_iter()
                .flatten()
                .map(game)
                .collect::<Option<Vec<_>>>()?;
            (!triangles.is_empty()).then_some(SurfaceFill { triangles, rgba })
        })
        .collect()
}

/// `subject` (convex) cut to the convex counter-clockwise polygon `clip`
/// (Sutherland–Hodgman).
fn clip_convex(subject: &[[f32; 2]], clip: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut out = subject.to_vec();
    // The subject counter-clockwise too, so "inside" is the left side.
    let area = |p: &[[f32; 2]]| -> f32 {
        p.iter()
            .zip(p.iter().cycle().skip(1))
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum()
    };
    if area(&out) < 0.0 {
        out.reverse();
    }
    let side = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    for (&a, &b) in clip.iter().zip(clip.iter().cycle().skip(1)) {
        let input = std::mem::take(&mut out);
        for (&p, &q) in input.iter().zip(input.iter().cycle().skip(1)) {
            let (sp, sq) = (side(a, b, p), side(a, b, q));
            if sp >= 0.0 {
                out.push(p);
            }
            if (sp >= 0.0) != (sq >= 0.0) {
                let t = sp / (sp - sq);
                out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
            }
        }
        if out.is_empty() {
            break;
        }
    }
    out
}

/// A game point of the loaded map (`map`, its rect) on the world map through the zone's
/// rect (the map's world position); `None` on a degenerate zone rect, where the client would
/// collapse every point onto the rect's origin.
#[must_use]
pub fn game_to_world(zone: Rect4u, map: Rect4f, [x, y]: [f32; 2]) -> Option<WorldMapPos> {
    (zone.x1 > zone.x0 && zone.y1 > zone.y0).then(|| game_to_world_map(zone, map, GamePos { x, y }))
}

/// The runs of `points` inside the disc of `radius` around `centre`.
fn clip_to_disc(points: &[[f32; 2]], centre: [f32; 2], radius: f32) -> Vec<Vec<[f32; 2]>> {
    let mut runs = Vec::new();
    let mut run: Vec<[f32; 2]> = Vec::new();
    let lerp =
        |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    for w in points.windows(2) {
        let &[a, b] = w else {
            continue;
        };
        let Some((t0, t1)) = segment_in_disc(a, b, centre, radius) else {
            if run.len() >= 2 {
                runs.push(std::mem::take(&mut run));
            }
            run.clear();
            continue;
        };
        if t0 > 0.0 && !run.is_empty() {
            if run.len() >= 2 {
                runs.push(std::mem::take(&mut run));
            }
            run.clear();
        }
        if run.is_empty() {
            run.push(lerp(a, b, t0));
        }
        run.push(lerp(a, b, t1));
        if t1 < 1.0 {
            if run.len() >= 2 {
                runs.push(std::mem::take(&mut run));
            }
            run.clear();
        }
    }
    if run.len() >= 2 {
        runs.push(run);
    }
    runs
}

/// The parameter interval `[t0, t1] ⊆ [0, 1]` of `a → b` inside the disc, if any.
fn segment_in_disc(
    from: [f32; 2],
    to: [f32; 2],
    centre: [f32; 2],
    radius: f32,
) -> Option<(f32, f32)> {
    let dir = [to[0] - from[0], to[1] - from[1]];
    let off = [from[0] - centre[0], from[1] - centre[1]];
    let qa = dir[0] * dir[0] + dir[1] * dir[1];
    let qb = 2.0 * (off[0] * dir[0] + off[1] * dir[1]);
    let qc = off[0] * off[0] + off[1] * off[1] - radius * radius;
    if qa <= 0.0 {
        return (qc <= 0.0).then_some((0.0, 1.0));
    }
    let disc = qb * qb - 4.0 * qa * qc;
    if disc.is_nan() || disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    let t0 = ((-qb - root) / (2.0 * qa)).max(0.0);
    let t1 = ((-qb + root) / (2.0 * qa)).min(1.0);
    (t0 < t1).then_some((t0, t1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[[f32; 2]], space: Space) -> OverlayPrim {
        OverlayPrim::Polyline(Polyline {
            points: points.to_vec(),
            planes: Vec::new(),
            space,
            width: LineWidth::pixels(1.5),
            rgba: 0xFF22_EF22,
        })
    }

    const NORTH: CompassBasis = CompassBasis { x: 0.0, y: 1.0 };

    #[test]
    fn compass_cuts_a_line_at_the_disc() {
        let o = GamePos { x: 0.0, y: 0.0 };
        let lines = on_compass(&[line(&[[0.0, 0.0], [9000.0, 0.0]], Space::Game)], o, NORTH);
        assert_eq!(lines.len(), 1);
        let pts = &lines[0].points;
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[0], [0.5, 0.5]);
        // The cut lies on the rim, not at 9000.
        let r = ((pts[1][0] - 0.5).powi(2) + (pts[1][1] - 0.5).powi(2)).sqrt();
        assert!(
            (r - crate::maps::transform::COMPASS_RIM).abs() < 1e-3,
            "{r}"
        );
    }

    #[test]
    fn compass_splits_a_line_that_leaves_and_comes_back() {
        let o = GamePos { x: 0.0, y: 0.0 };
        let path = [
            [-1000.0, 0.0],
            [-1000.0, 8000.0],
            [1000.0, 8000.0],
            [1000.0, 0.0],
        ];
        let lines = on_compass(&[line(&path, Space::Game)], o, NORTH);
        assert_eq!(lines.len(), 2);
        // A segment wholly outside draws nothing; world-map legs are not on the compass.
        let far = [[6000.0, 0.0], [6000.0, 100.0]];
        assert_eq!(on_compass(&[line(&far, Space::Game)], o, NORTH), vec![]);
        let leg = line(&[[0.0, 0.0], [1.0, 1.0]], Space::WorldMap);
        assert_eq!(on_compass(&[leg], o, NORTH), vec![]);
    }

    #[test]
    fn a_frame_drops_a_line_it_cannot_place() {
        let prims = [
            line(&[[0.0, 0.0], [10.0, 0.0]], Space::Game),
            line(&[[1.0, 1.0], [2.0, 2.0]], Space::WorldMap),
        ];
        let game = |p: [f32; 2]| Some([p[0] * 2.0, p[1]]);
        let lines = on_frame(&prims, &game, &|_| None);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].points, vec![[0.0, 0.0], [20.0, 0.0]]);
        assert_eq!(on_frame(&prims, &|_| None, &|_| None), vec![]);
        // One unplaceable point drops the whole line, never a shortened one.
        let partly = [line(&[[0.0, 0.0], [1.0, 0.0], [10.0, 0.0]], Space::Game)];
        let near = |p: [f32; 2]| (p[0] < 5.0).then_some(p);
        assert_eq!(on_frame(&partly, &near, &|_| None), vec![]);
    }

    /// A line is left out only when all of it is past one side of the
    /// frame. Fails when a line is judged by its ends being outside (one that
    /// crosses the frame disappears) or without its width (one along the
    /// border loses its visible half).
    #[test]
    fn only_lines_wholly_past_a_side_are_left_out() {
        let size = [100.0, 50.0];
        let id = |p: [f32; 2]| Some(p);
        let kept = |points: &[[f32; 2]]| {
            let prims = [line(points, Space::Game)];
            let all = on_frame(&prims, &id, &|_| None);
            let seen = on_frame_within(&prims, &id, &|_| None, size);
            assert!(seen.is_empty() || seen == all, "a kept line is unchanged");
            !seen.is_empty()
        };
        assert!(kept(&[[10.0, 10.0], [20.0, 20.0]]), "inside");
        assert!(
            kept(&[[-50.0, 25.0], [150.0, 25.0]]),
            "across, ends outside"
        );
        assert!(kept(&[[-50.0, 25.0], [50.0, 90.0]]), "round a corner");
        assert!(kept(&[[-1.0, 0.0], [-1.0, 50.0]]), "along the border");
        assert!(
            kept(&[[-50.0, 10.0], [-40.0, 10.0], [50.0, 10.0]]),
            "comes in at its last point"
        );
        for outside in [
            [[-50.0, 10.0], [-10.0, 20.0]],
            [[110.0, 10.0], [150.0, 20.0]],
            [[10.0, -50.0], [20.0, -10.0]],
            [[10.0, 60.0], [20.0, 90.0]],
        ] {
            assert!(!kept(&outside), "{outside:?}");
        }
    }

    /// **A ring and a polygon draw their outline closed and their fill**:
    /// the outline repeats its first point (a ring 48 round); a fill is the
    /// area's triangles (their area the polygon's), none unfilled; on the
    /// compass a fill past the rim is cut to the disc, never squeezed or
    /// dropped. Fails if the outline stays open, a fill is drawn unfilled or
    /// the compass keeps a corner past the rim.
    #[test]
    fn rings_and_polygons_draw_closed_outlines_and_cut_fills() {
        let square = OverlayPrim::Polygon(Polygon {
            points: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            width: Some(LineWidth::pixels(1.0)),
            rgba: 0x8000_FF00,
            filled: true,
        });
        let ring = OverlayPrim::Ring(Ring {
            centre: [0.0, 0.0],
            radius: 100.0,
            width: LineWidth::pixels(1.0),
            rgba: 0xFFFF_0000,
            filled: false,
        });
        let id = |p: [f32; 2]| Some(p);
        let lines = on_frame(&[square.clone(), ring.clone()], &id, &|_| None);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].points.len(), 5);
        assert_eq!(lines[0].points.first(), lines[0].points.last());
        assert_eq!(lines[1].points.len(), usize::from(RING_POINTS) + 1);
        let fills = fills_on_frame(&[square, ring], &id);
        assert_eq!(fills.len(), 1, "the unfilled ring has none");
        let area: f32 = fills[0]
            .triangles
            .chunks(3)
            .map(|t| {
                ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1])
                    - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1]))
                    .abs()
                    / 2.0
            })
            .sum();
        assert!((area - 100.0).abs() < 1e-3, "{area}");
        // A filled square half past the compass rim: cut to the disc.
        let big = OverlayPrim::Polygon(Polygon {
            points: vec![
                [0.0, -500.0],
                [9000.0, -500.0],
                [9000.0, 500.0],
                [0.0, 500.0],
            ],
            width: Some(LineWidth::pixels(1.0)),
            rgba: 0x8000_FF00,
            filled: true,
        });
        let o = GamePos { x: 0.0, y: 0.0 };
        let cut = fills_on_compass(&[big], o, NORTH);
        assert_eq!(cut.len(), 1);
        let rim = crate::maps::transform::COMPASS_RIM;
        let far = cut[0]
            .triangles
            .iter()
            .map(|p| (p[0] - 0.5).hypot(p[1] - 0.5))
            .fold(0.0_f32, f32::max);
        assert!(far <= rim + 1e-4 && far > rim * 0.99, "{far}");
    }

    /// **A gwinch width scales with the surface, a pixel width does not**
    /// (`ToPixels` with `PixelsPerGwinch`). Fails if the frame or compass
    /// ignores the unit, or a zoomed-out gwinch line drops under a pixel.
    #[test]
    fn gwinch_widths_scale_with_the_surface() {
        let with = |width| {
            OverlayPrim::Polyline(Polyline {
                points: vec![[0.0, 0.0], [100.0, 0.0]],
                planes: Vec::new(),
                space: Space::Game,
                width,
                rgba: 0xFFFF_FFFF,
            })
        };
        let prims = [with(LineWidth::gwinches(4.0)), with(LineWidth::pixels(3.0))];
        let half = |p: [f32; 2]| Some([p[0] * 0.5, p[1] * 0.5]);
        let lines = on_frame(&prims, &half, &|_| None);
        assert!(
            (lines[0].width_px - 2.0).abs() < 1e-5,
            "{}",
            lines[0].width_px
        );
        assert!((lines[1].width_px - 3.0).abs() < 1e-5);
        let o = GamePos { x: 0.0, y: 0.0 };
        let ppg = crate::maps::transform::COMPASS_RIM / COMPASS_REACH;
        let wide = on_compass_sized(&prims, o, NORTH, 4000.0);
        let want = (4.0 * ppg * 4000.0).max(1.0);
        assert!(
            (wide[0].width_px - want).abs() < 1e-3,
            "{}",
            wide[0].width_px
        );
        assert!((wide[1].width_px - 3.0).abs() < 1e-5);
        assert!((on_compass(&prims, o, NORTH)[0].width_px - 1.0).abs() < 1e-6);
    }
}
