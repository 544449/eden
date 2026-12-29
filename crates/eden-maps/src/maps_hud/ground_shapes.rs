//! The markers file's "draw on terrain" shapes on
//! the ground (`eden_client::maps::ground_shapes`; GWToolbox's
//! `GameWorldRenderer`, `GenericPolyRenderable::Draw` 377-479).
//!
//! A line, an outline polygon or an outline marker is draped as the quest line
//! is (`eden_client::quest_path::drape::Drape`: the walkable surface nearest
//! the last height, GWToolbox's `DrapeHeightAt`) and drawn with the quest
//! line's width, distance and fog, in its own colour. A filled polygon or
//! marker is its triangles cut along the terrain's (below), each corner on the highest surface
//! there ([`super::ribbon::highest`], GWToolbox's `HighestZOnPlanes`), a corner with none holding
//! the last known height (the backfill, 335-345). Both are lifted by the quest line's `z_lift` and
//! share its depth test (GWToolbox draws every `GameWorldRenderer` shape in one pipeline). The
//! drapes are rebuilt only when the shapes change; nothing is built without a pick.
//!
//! GWToolbox's `D3DPT_LINESTRIP` is one pixel wide; Eden draws the outline with
//! the quest line's width (`EdenQuestPathWidth`), as its quest line already is.
//!
//! A playbook's outline has a width in game units ([`GroundShape::width`]):
//! a strip on the ground ([`super::strip`]). Its heights start from the first
//! point's own ground, not from the player's height, so walking does not drape
//! it again.
//!
//! GWToolbox drapes only the fill's outline points (the lerped outline,
//! earcut), so on uneven ground its fill sinks under the terrain between them;
//! Eden cuts the triangles along the terrain's 96-unit cells and their
//! diagonals, where the heightfield is linear, so the fill stays at the lift
//! above the ground everywhere, as its draped line does. A strip is cut the
//! same way.
//!
//! Eden-original wiring; the rules are GWToolbox-derived (above).

use eden_client::maps::ground_shapes::{GroundShape, fill_triangles_stepped};
use eden_client::maps::overlay::{Polyline, Space};
use eden_client::options::QuestPathPrefs;
use eden_client::pick::MapPick;
use eden_client::quest_path::drape::{self, Drape, LineStyle, LineView};
use eden_pathing::{MapPoint, PathMap};
use eden_render::scene::particles::ParticleVertex;

use super::strip::{Strip, drape_strip, faded, rgba_bytes};

/// One built shape.
#[derive(Debug)]
enum Built {
    /// A draped line strip and its colour.
    Line(Drape, Polyline, [u8; 4]),
    /// Triangle-list corners and the colour.
    Fill(Vec<[f32; 3]>, [u8; 4]),
    /// An outline with a width in game units.
    Strip(Strip, [u8; 4]),
}

/// What the shapes were built with, besides themselves: the lift, the lerp
/// steps, whether there was a navmesh, and the terrain's corner.
type BuiltWith = (u32, u32, bool, Option<[u32; 2]>);

/// The ground shapes and this frame's vertices.
#[derive(Debug, Default)]
pub struct GroundShapes {
    input: Vec<GroundShape>,
    built_with: Option<BuiltWith>,
    built: Vec<Built>,
    vertices: Vec<ParticleVertex>,
}

/// A filled shape's triangles, cut along the terrain's triangles
/// (`drape::clip_to_lattice`) so the fill follows the ground between its
/// outline points, on the highest surface at each corner, `lift` above it
/// (game up is −z).
fn drape_fill(
    points: &[[f32; 2]],
    (lift, steps): (f32, u16),
    (pick, map): (&MapPick, Option<&PathMap>),
) -> Vec<[f32; 3]> {
    let tris = fill_triangles_stepped(points, steps);
    let tris = match super::ribbon::lattice(pick) {
        Some(lattice) => drape::clip_to_lattice(&tris, lattice),
        None => tris,
    };
    let corners: Vec<[f32; 2]> = tris.into_iter().flatten().collect();
    // A corner is shared by up to six pieces: one height query each.
    let mut known: std::collections::HashMap<[u32; 2], Option<f32>> =
        std::collections::HashMap::new();
    let heights: Vec<Option<f32>> = corners
        .iter()
        .map(|p| {
            *known
                .entry([p[0].to_bits(), p[1].to_bits()])
                .or_insert_with(|| super::ribbon::highest(map, pick, MapPoint::new(p[0], p[1], 0)))
        })
        .collect();
    // The backfill: the first known height, then the last one.
    let mut last = heights.iter().flatten().copied().next();
    corners
        .iter()
        .zip(heights)
        .map(|(p, h)| {
            last = h.or(last);
            [p[0], p[1], last.unwrap_or(0.0) - lift]
        })
        .collect()
}

/// Triangle-list `corners` in `colour`, faded with distance from the view's
/// target; a triangle wholly past the far limit is left out.
fn push_corners(
    out: &mut Vec<ParticleVertex>,
    corners: &[[f32; 3]],
    colour: [u8; 4],
    (view, style): (&LineView, &LineStyle),
) {
    let dist = |p: [f32; 3]| {
        let t = view.target;
        ((p[0] - t[0]).powi(2) + (p[1] - t[1]).powi(2) + (p[2] - t[2]).powi(2)).sqrt()
    };
    for tri in corners.as_chunks::<3>().0 {
        if tri.iter().all(|&p| dist(p) >= style.max_distance) {
            continue;
        }
        out.extend(tri.iter().map(|&position| ParticleVertex {
            position,
            colour: faded(colour, drape::fade(dist(position), style)),
            uv: [0.0, 0.0],
        }));
    }
}

impl GroundShapes {
    /// One frame: `shapes` built on `pick` and `map` when they changed
    /// (`seed`: the player's height), drawn for `view` with `prefs`' line
    /// style and lift. Without a pick or shapes: nothing, the drapes dropped.
    pub fn frame(
        &mut self,
        prefs: QuestPathPrefs,
        shapes: Vec<GroundShape>,
        (pick, map): (Option<&MapPick>, Option<&PathMap>),
        seed: Option<f32>,
        view: Option<&LineView>,
    ) -> &[ParticleVertex] {
        self.vertices.clear();
        let Some(pick) = pick.filter(|_| !shapes.is_empty()) else {
            self.input.clear();
            self.built.clear();
            return &self.vertices;
        };
        #[allow(clippy::cast_precision_loss, reason = "0..=200")]
        let lift = prefs.line_lift as f32;
        let lattice = super::ribbon::lattice(pick);
        let key = (
            prefs.line_lift,
            prefs.line_lerp,
            map.is_some(),
            lattice.map(|l| [l.min_x.to_bits(), l.max_y.to_bits()]),
        );
        let steps = u16::try_from(prefs.line_lerp).unwrap_or(u16::MAX);
        if shapes != self.input || self.built_with != Some(key) {
            self.built = shapes
                .iter()
                .map(|s| {
                    let colour = rgba_bytes(s.argb);
                    if s.filled {
                        Built::Fill(drape_fill(&s.points, (lift, steps), (pick, map)), colour)
                    } else if let Some(width) = s.width {
                        let key = (None, lift, prefs.line_lerp);
                        Built::Strip(
                            drape_strip((&s.points, &[]), width, key, (pick, map)),
                            colour,
                        )
                    } else {
                        let line = Polyline {
                            points: s.points.clone(),
                            planes: Vec::new(),
                            space: Space::Game,
                            width: eden_client::maps::line_width::LineWidth::pixels(1.0),
                            rgba: s.argb,
                        };
                        let mut drape = Drape::default();
                        drape.set_lift(lift);
                        drape.set_lerp_steps(prefs.line_lerp);
                        Built::Line(drape, line, colour)
                    }
                })
                .collect();
            self.input = shapes;
            self.built_with = Some(key);
        }
        let mut alt = |p, prev| super::ribbon::surface(map, pick, p, prev);
        for built in &mut self.built {
            if let Built::Line(drape, line, _) = built {
                drape.update(line, lattice, seed, &mut alt);
            }
        }
        let Some(view) = view else {
            return &self.vertices;
        };
        let style = LineStyle {
            dotted: false,
            ..super::ribbon::line_style(prefs)
        };
        for built in &self.built {
            match built {
                Built::Line(drape, _, colour) => self.vertices.extend(
                    drape::line_triangles(drape.line(), view, &style)
                        .into_iter()
                        .map(|(position, f)| ParticleVertex {
                            position,
                            colour: faded(*colour, f),
                            uv: [0.0, 0.0],
                        }),
                ),
                Built::Fill(corners, colour) => {
                    push_corners(&mut self.vertices, corners, *colour, (view, &style));
                }
                Built::Strip(strip, colour) => {
                    strip.push(&mut self.vertices, *colour, (view, &style));
                }
            }
        }
        &self.vertices
    }
}

#[cfg(test)]
mod tests;
