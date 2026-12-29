//! GWToolbox's navmesh overlay on the ground. The loaded
//! navmesh's edges (`eden_client::navmesh_overlay::edges`, once per map)
//! whose first end lies within the render distance of the player are
//! draped on their own plane's surface, one sample every
//! `navmesh_sample_spacing` units (the surface nearest the last sample where
//! the plane has none, [`super::ribbon::surface`]), and drawn as one-pixel
//! lines in their wall / connection colour, faded over the render distance
//! like the quest line and depth tested by the same `occlude_behind_terrain`
//! (GWToolbox draws them in that shared pipeline). The list is picked again
//! when the player has moved [`REBUILD_DISTANCE`] or a setting changes; the
//! new set drapes at most [`SAMPLES_PER_FRAME`] samples a frame while the
//! last one stays drawn (GWToolbox's staged batch). A draped line keeps only
//! the samples where the ground bends by more than [`FLAT`] units (Eden's:
//! fewer triangles, the same line). With the world map open, the whole
//! map's edges are drawn on it flat, in the same colours
//! ([`NavmeshOverlay::world_lines`]).
//!
//! Source: GWToolbox++ `GWToolboxdll/Windows/Pathfinding/PathfindingWindow.cpp`
//! (`UpdateNavmeshOverlay`) and `GWToolboxdll/Widgets/Minimap/GameWorldRenderer.cpp`
//! (`StepNavmeshBatchBuild`, `DrawNavmeshBatch`) (727a07bbb).

use super::strip::rgba_bytes;
use eden_client::maps::overlay::{OverlayPrim, Polyline, Space};
use eden_client::navmesh_overlay::{self as nav, Edge, NavmeshOverlayPrefs, REBUILD_DISTANCE};
use eden_client::options::QuestPathPrefs;
use eden_client::pick::{MapPick, POINT_RADIUS};
use eden_client::quest_path::drape::{self, LineStyle, LineView};
use eden_pathing::{MapPoint, PathMap};
use eden_render::scene::particles::ParticleVertex;

/// The most samples draped in one frame.
pub const SAMPLES_PER_FRAME: usize = 50_000;
/// How far, in game units, the ground between two kept samples may leave
/// the straight line between them.
pub const FLAT: f32 = 0.5;

/// One draped edge.
#[derive(Debug)]
struct Line {
    points: Vec<[f32; 3]>,
    rgba: [u8; 4],
}

/// What a draped set was built for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    file: u32,
    at: [f32; 2],
    prefs: NavmeshOverlayPrefs,
    range: u32,
}

/// A set being draped.
#[derive(Debug)]
struct Pending {
    key: Key,
    queue: Vec<Edge>,
    cursor: usize,
    lines: Vec<Line>,
}

/// The map's edges, the drawn and the next draped set, and this frame's
/// vertices.
#[derive(Debug, Default)]
pub struct NavmeshOverlay {
    edges: Option<(u32, Vec<Edge>)>,
    built: Option<Key>,
    live: Vec<Line>,
    pending: Option<Pending>,
    vertices: Vec<ParticleVertex>,
    drawn_for: Option<(LineView, LineStyle)>,
}

/// The line's style: one pixel, solid, the quest line's distance and fog.
fn style(quest: QuestPathPrefs) -> LineStyle {
    LineStyle {
        thickness_px: 1.0,
        dotted: false,
        ..super::ribbon::line_style(quest)
    }
}

/// The most samples one kept run spans before a sample is kept anyway: a
/// long flat edge then costs O(n · `MAX_RUN`), not O(n²), inside the frame's
/// sample budget.
const MAX_RUN: usize = 64;

/// `points` (each with its place along the edge, `0..=1`) without the
/// samples the straight line between their kept neighbours passes within
/// [`FLAT`] of.
pub fn simplify(points: &[(f32, [f32; 3])]) -> Vec<[f32; 3]> {
    let Some(&(_, first)) = points.first() else {
        return Vec::new();
    };
    let mut out = vec![first];
    let mut anchor = 0;
    for j in 2..points.len() {
        let Some(&(ta, a)) = points.get(anchor) else {
            break;
        };
        let Some(&(tj, b)) = points.get(j) else {
            break;
        };
        // A run past `MAX_RUN` samples keeps one anyway, so each sample is
        // tested against at most `MAX_RUN` others.
        let bent = j.saturating_sub(anchor) > MAX_RUN
            || points
                .get(anchor.saturating_add(1)..j)
                .unwrap_or_default()
                .iter()
                .any(|&(t, p)| {
                    let f = if tj > ta { (t - ta) / (tj - ta) } else { 0.0 };
                    (p[2] - (b[2] - a[2]).mul_add(f, a[2])).abs() > FLAT
                });
        if bent {
            anchor = j.saturating_sub(1);
            if let Some(&(_, p)) = points.get(anchor) {
                out.push(p);
            }
        }
    }
    if points.len() > 1
        && let Some(&(_, last)) = points.last()
    {
        out.push(last);
    }
    out
}

/// `edge` draped on `pick`: its own plane's height at each sample, else
/// the surface nearest the last sample; samples with neither are left out.
#[allow(clippy::many_single_char_names, reason = "point names")]
fn drape_edge(edge: &Edge, spacing: u32, pick: &MapPick, map: &PathMap) -> Vec<(f32, [f32; 3])> {
    let (dx, dy) = (edge.b[0] - edge.a[0], edge.b[1] - edge.a[1]);
    let steps = nav::sample_count(dx.hypot(dy), spacing);
    let mut prev = None;
    let mut out = Vec::new();
    for s in 0..=steps {
        #[allow(clippy::cast_precision_loss, reason = "at most 1_000_000 steps")]
        let t = s as f32 / steps.max(1) as f32;
        let (x, y) = (dx.mul_add(t, edge.a[0]), dy.mul_add(t, edge.a[1]));
        let p = MapPoint::new(x, y, edge.plane);
        let z = pick
            .altitude_known(p, POINT_RADIUS)
            .or_else(|| super::ribbon::surface(Some(map), pick, p, prev))
            .or(prev);
        if let Some(z) = z {
            out.push((t, [x, y, z]));
            prev = Some(z);
        }
    }
    out
}

impl NavmeshOverlay {
    /// A set is still being draped.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn building(&self) -> bool {
        self.pending.is_some()
    }

    /// One frame (`UpdateNavmeshOverlay`, then the batch's draw): the edges
    /// of `map` (file `file`) near the player `me`, draped on `pick`, as
    /// triangles for `view`. Off, or without a map, a pick or a player:
    /// nothing, and every set is dropped.
    #[allow(clippy::similar_names, reason = "a style and the styles")]
    pub fn frame(
        &mut self,
        (prefs, quest): (NavmeshOverlayPrefs, QuestPathPrefs),
        (pick, map, file): (Option<&MapPick>, Option<&PathMap>, Option<u32>),
        me: Option<[f32; 3]>,
        view: Option<&LineView>,
    ) -> &[ParticleVertex] {
        let (Some(pick), Some(map), Some(file), Some([mx, my, _])) = (pick, map, file, me) else {
            *self = Self::default();
            return &self.vertices;
        };
        if !prefs.enabled {
            *self = Self::default();
            return &self.vertices;
        }
        if self.edges.as_ref().is_none_or(|(f, _)| *f != file) {
            *self = Self {
                edges: Some((file, nav::edges(map))),
                ..Self::default()
            };
        }
        // The In-game rendering module off: the edges stay for the world
        // map, nothing is drawn in the game world.
        if !prefs.in_world {
            return &[];
        }
        let key = Key {
            file,
            at: [mx, my],
            prefs,
            range: quest.line_distance,
        };
        let stale = |k: &Key| {
            k.file != key.file
                || k.prefs != key.prefs
                || k.range != key.range
                || (k.at[0] - mx).hypot(k.at[1] - my) >= REBUILD_DISTANCE
        };
        let pending_stale = self.pending.as_ref().is_some_and(|p| stale(&p.key));
        if pending_stale || (self.pending.is_none() && self.built.as_ref().is_none_or(stale)) {
            #[allow(clippy::cast_precision_loss, reason = "a distance under 2^24")]
            let range = quest.line_distance as f32;
            let queue = self
                .edges
                .as_ref()
                .map_or_default(|(_, e)| nav::near(e, [mx, my], range).copied().collect());
            self.pending = Some(Pending {
                key,
                queue,
                cursor: 0,
                lines: Vec::new(),
            });
        }
        self.step(pick, map);
        let style = style(quest);
        let Some(view) = view else {
            self.vertices.clear();
            return &self.vertices;
        };
        if self.drawn_for != Some((*view, style)) {
            self.vertices.clear();
            for line in &self.live {
                let rgba = line.rgba;
                self.vertices.extend(
                    drape::line_triangles(&line.points, view, &style)
                        .into_iter()
                        .map(|(position, f)| ParticleVertex {
                            position,
                            colour: rgba.map(|c| {
                                #[allow(
                                    clippy::cast_possible_truncation,
                                    clippy::cast_sign_loss,
                                    reason = "a byte times a factor in 0..=1"
                                )]
                                let v = (f32::from(c) * f).round() as u8;
                                v
                            }),
                            uv: [0.0, 0.0],
                        }),
                );
            }
            self.drawn_for = Some((*view, style));
        }
        &self.vertices
    }

    /// Drapes the pending set's next edges, up to [`SAMPLES_PER_FRAME`]
    /// samples; a finished set replaces the drawn one.
    fn step(&mut self, pick: &MapPick, map: &PathMap) {
        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        let spacing = pending.key.prefs.sample_spacing;
        let mut samples = 0usize;
        while let Some(edge) = pending.queue.get(pending.cursor) {
            if samples >= SAMPLES_PER_FRAME {
                return;
            }
            let draped = drape_edge(edge, spacing, pick, map);
            samples = samples.saturating_add(draped.len());
            let points = simplify(&draped);
            if points.len() > 1 {
                pending.lines.push(Line {
                    points,
                    rgba: rgba_bytes(pending.key.prefs.argb(edge)),
                });
            }
            pending.cursor = pending.cursor.saturating_add(1);
        }
        if let Some(done) = self.pending.take() {
            self.live = done.lines;
            self.built = Some(done.key);
            self.drawn_for = None;
        }
    }

    /// The whole map's edges, flat, for the world map
    /// (`SetNavmeshWorldMapLines`): lines in game space, in their
    /// colours, `navmesh_world_map_line_width` wide. Off, or before the
    /// map's edges are read: none.
    pub fn world_lines(
        &self,
        prefs: NavmeshOverlayPrefs,
    ) -> impl Iterator<Item = OverlayPrim> + '_ {
        self.edges
            .iter()
            .filter(move |_| prefs.enabled)
            .flat_map(|(_, edges)| edges)
            .map(move |e| {
                OverlayPrim::Polyline(Polyline {
                    points: vec![e.a, e.b],
                    planes: Vec::new(),
                    space: Space::Game,
                    width: prefs.world_width(),
                    rgba: prefs.argb(e),
                })
            })
    }
}

#[cfg(test)]
mod tests;
