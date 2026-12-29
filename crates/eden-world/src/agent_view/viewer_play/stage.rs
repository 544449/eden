//! The stage's look and live numbers: a floor disc under each dummy, markers at
//! the attach points, the play's live particle count and its particles' box
//! (the window's "frame" camera fits it).
//!
//! Everything drawn here is a triangle list handed to the agent view with
//! the ground rings (depth tested, alpha blended), rebuilt each frame from
//! the dummies' feet.

use eden_render::scene::particles::ParticleVertex;

use super::{AttachPoint, Live};

/// The floor disc's radius, world units.
const FLOOR_RADIUS: f32 = 70.0;
/// The floor disc's colour, RGBA (a dark, half-clear grey).
const FLOOR_COLOUR: [u8; 4] = [20, 24, 30, 140];
/// The floor disc's lift off the ground (up is `-z`).
const FLOOR_LIFT: f32 = 1.0;
/// An attach marker's radius and half width, world units.
const MARKER_RADIUS: f32 = 7.0;
const MARKER_HALF_WIDTH: f32 = 1.5;
/// The markers' colour, RGBA (cyan).
const MARKER_COLOUR: [u8; 4] = [80, 230, 255, 230];
/// Segments around a disc or a band.
const SEGMENTS: u16 = 48;

/// What the stage shows besides the dummies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StageLook {
    /// Markers at the attach points.
    pub markers: bool,
    /// A floor disc under each dummy.
    pub floor: bool,
    /// A/B: a second dummy to the left playing the same effect on the same
    /// clock, with the live edit (B) next to the original (A).
    pub ab: bool,
}

/// The B dummy's distance to the left of the A dummy, world units.
pub const AB_GAP: f32 = 180.0;

/// The B dummy's ground point: [`AB_GAP`] to the left of `foot` facing
/// `facing` (up is `-z`, so left of `(x, y)` is `(-y, x)`).
pub fn ab_xy(foot: [f32; 3], facing: [f32; 2]) -> [f32; 2] {
    [foot[0] - facing[1] * AB_GAP, foot[1] + facing[0] * AB_GAP]
}

/// The play's live numbers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StageStats {
    /// Live particles over the play's ghosts.
    pub particles: usize,
    /// Their box, if any.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// The B dummy's foot, while A/B is on.
    pub ab_foot: Option<[f32; 3]>,
}

/// The point at `angle` (a turn of [`SEGMENTS`]) `r` from `centre`.
fn around(centre: [f32; 3], k: u16, r: f32) -> (f32, f32) {
    let angle = f32::from(k) * std::f32::consts::TAU / f32::from(SEGMENTS);
    (centre[0] + r * angle.cos(), centre[1] + r * angle.sin())
}

/// A flat band (annulus) around `centre`, draped on `height(x, y)`.
#[allow(clippy::arithmetic_side_effects, reason = "small segment index")]
pub fn band(
    (centre, radius, half_width): ([f32; 3], f32, f32),
    colour: [u8; 4],
    segments: u16,
    height: impl Fn(f32, f32) -> f32,
) -> Vec<ParticleVertex> {
    let at = |k: u16, r: f32| {
        let angle = f32::from(k) * std::f32::consts::TAU / f32::from(segments.max(3));
        let (x, y) = (centre[0] + r * angle.cos(), centre[1] + r * angle.sin());
        ParticleVertex {
            position: [x, y, height(x, y)],
            colour,
            uv: [0.0, 0.0],
        }
    };
    let (inner, outer) = ((radius - half_width).max(0.0), radius + half_width);
    let mut triangles = Vec::with_capacity(usize::from(segments) * 6);
    for k in 0..segments.max(3) {
        let (a, b) = (at(k, inner), at(k, outer));
        let (c, d) = (at(k + 1, inner), at(k + 1, outer));
        triangles.extend([a, b, d, a, d, c]);
    }
    triangles
}

/// A filled disc around `centre` of `radius` at `centre`'s height lifted.
#[allow(clippy::arithmetic_side_effects, reason = "small segment index")]
pub fn disc(centre: [f32; 3], radius: f32, colour: [u8; 4]) -> Vec<ParticleVertex> {
    let z = centre[2] - FLOOR_LIFT;
    let vertex = |(x, y): (f32, f32)| ParticleVertex {
        position: [x, y, z],
        colour,
        uv: [0.0, 0.0],
    };
    let mid = vertex((centre[0], centre[1]));
    (0..SEGMENTS)
        .flat_map(|k| {
            [
                mid,
                vertex(around(centre, k, radius)),
                vertex(around(centre, k + 1, radius)),
            ]
        })
        .collect()
}

/// The stage's extra triangles for a dummy at `foot` facing `facing` (and a
/// target at `target`), by `look`.
pub fn look_triangles(
    look: StageLook,
    foot: [f32; 3],
    facing: [f32; 2],
    target: Option<[f32; 3]>,
) -> Vec<ParticleVertex> {
    let mut out = Vec::new();
    let feet = std::iter::once(foot).chain(target);
    for at in feet {
        if look.floor {
            out.extend(disc(at, FLOOR_RADIUS, FLOOR_COLOUR));
        }
        if look.markers {
            for point in [
                AttachPoint::Ground,
                AttachPoint::Body,
                AttachPoint::Overhead,
                AttachPoint::Launch,
            ] {
                let p = point.at(at, facing);
                let z = p[2] - FLOOR_LIFT;
                let shape = (p, MARKER_RADIUS, MARKER_HALF_WIDTH);
                out.extend(band(shape, MARKER_COLOUR, 16, |_, _| z));
            }
        }
    }
    out
}

/// Grows `into` by the box `b`.
#[allow(clippy::indexing_slicing, reason = "fixed [_; 3] arrays")]
pub fn union(into: Option<([f32; 3], [f32; 3])>, b: ([f32; 3], [f32; 3])) -> ([f32; 3], [f32; 3]) {
    match into {
        None => b,
        Some((lo, hi)) => (
            [0, 1, 2].map(|i| lo[i].min(b.0[i])),
            [0, 1, 2].map(|i| hi[i].max(b.1[i])),
        ),
    }
}

impl Live {
    /// The stage's frame: the live numbers over the play's ghosts, then the
    /// overlay triangles (the area ring and the look).
    pub(super) fn viewer_stage_frame(&mut self) {
        let mut stats = StageStats::default();
        if let Some(current) = self.viewer.current.as_ref() {
            for &id in &current.ghosts {
                if self.ghosts.get(id).is_none() {
                    continue;
                }
                let (count, bounds) = self.world.cloud_stats(super::super::ghost_agent_id(id));
                stats.particles = stats.particles.saturating_add(count);
                if let Some(b) = bounds {
                    stats.bounds = Some(union(stats.bounds, b));
                }
            }
        }
        stats.ab_foot = self.viewer.ab_foot;
        self.viewer.stats = stats;
        let mut overlay = self.viewer.ring.clone();
        if let Some(foot) = self.viewer.foot {
            let facing = self.viewer.facing();
            overlay.extend(look_triangles(
                self.viewer.look,
                foot,
                facing,
                self.viewer.target_foot,
            ));
            if let Some(ab) = self.viewer.ab_foot {
                overlay.extend(look_triangles(self.viewer.look, ab, facing, None));
            }
        }
        self.viewer.overlay = overlay;
    }
}
