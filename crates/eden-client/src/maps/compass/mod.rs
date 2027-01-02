//! The compass rotation model: per-frame origin and basis, the rotation-lock preference, the facing
//! arrow, the rose texture transform and the observer-mode origin spring. Pure and
//! renderer-neutral: it names no graphics type and reads no wire data. The transforms it feeds are
//! `crate::maps::transform`'s; this module owns only the per-frame state and the two small draw
//! descriptions the compass needs beyond them.
//!
//! # Reverse camera
//!
//! The rose's basis is the camera's view direction, normalised, unless the rotation is locked: the
//! compass turns with whatever the camera shows, a reversed view included. Eden feeds the drawn
//! camera's direction, so no separate flip exists. Assumed: the reverse view is the same camera's
//! own eye and target.
//!
//! The rose's letters turn with [`rose_transform`]; the bezel and sphere keep [`ROSE_NORTH_UP`]
//! ([`ROSE_LAYERS`]).
//!
//! The arrow's vertices, UVs and indices are the client's; their on-screen winding is the
//! renderer's to settle (whether canvas `v` grows downward).
//!
//! # Precision
//!
//! Every step is one `f32` operation in the client's order (no `mul_add`). The spring's reciprocal
//! series is `1 / (1 + x(1 + x(0.5 + x/6)))`, deliberately not `expf`.

pub use crate::maps::transform::{
    COMPASS_REACH, CompassBasis, CompassCanvas, CompassFacing, GamePos, Rect4f, Rect4u,
    compass_to_world,
};

use crate::maps::transform::world_to_compass;

/// The spring period the client initialises.
pub const SPRING_PERIOD: f32 = 0.5;

/// One layer of the rose's three-layer material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoseLayer {
    /// The layer's texture file id.
    pub file: u32,
    /// The layer's texture-stage op (7 alpha, 14 mod2x).
    pub tex_op: u32,
    /// The texture-transform slot: 0 = [`rose_transform`], set every frame;
    /// 1 = [`ROSE_NORTH_UP`], set once.
    pub slot: usize,
}

/// The rose's layers: the bezel, the letters, the sphere.
pub const ROSE_LAYERS: [RoseLayer; 3] = [
    RoseLayer {
        file: 143_016,
        tex_op: 7,
        slot: 1,
    },
    RoseLayer {
        file: 143_015,
        tex_op: 7,
        slot: 0,
    },
    RoseLayer {
        file: 143_017,
        tex_op: 14,
        slot: 1,
    },
];

/// Facing-arrow texture when the client is observing.
pub const ARROW_TEXTURE_OBSERVER: u32 = 158_487;
/// Facing-arrow texture otherwise.
pub const ARROW_TEXTURE_PLAYER: u32 = 23_867;

/// The critically-damped observer-mode origin spring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObserverSpring {
    /// The period.
    pub period: f32,
    /// The smoothed origin.
    pub cur: [f32; 2],
    /// The velocity.
    pub vel: [f32; 2],
}

impl ObserverSpring {
    /// A spring at rest at `at`, with the client's period.
    #[must_use]
    pub fn new(at: GamePos) -> Self {
        Self {
            period: SPRING_PERIOD,
            cur: [at.x, at.y],
            vel: [0.0, 0.0],
        }
    }

    /// One frame toward `target`, the client's arithmetic:
    ///
    /// ```text
    /// k = 2 / period; x = dt·k
    /// d = 1 / (1 + x·(1 + x·(0.5 + x·0.16666667))) // 3rd-order 1/exp(x)
    /// delta = cur − target; tmp = dt·(vel + k·delta)
    /// vel = d·(vel − k·tmp); cur = d·(delta + tmp) + target
    /// ```
    pub fn step(&mut self, dt: f32, target: GamePos) {
        let k = 2.0_f32 / self.period;
        let x = dt * k;
        let d = 1.0_f32 / (1.0 + x * (1.0 + x * (0.5 + x * 0.166_666_67)));
        let [cx, cy] = self.cur;
        let [vx, vy] = self.vel;
        let (cx, vx) = axis_step(cx, vx, target.x, k, d, dt);
        let (cy, vy) = axis_step(cy, vy, target.y, k, d, dt);
        self.cur = [cx, cy];
        self.vel = [vx, vy];
    }
}

/// One axis of [`ObserverSpring::step`]: returns `(cur, vel)`.
fn axis_step(cur: f32, vel: f32, goal: f32, k: f32, d: f32, dt: f32) -> (f32, f32) {
    let delta = cur - goal;
    let tmp = dt * (vel + k * delta);
    (d * (delta + tmp) + goal, d * (vel - k * tmp))
}

/// One frame's inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompassInput {
    /// Frame time, seconds.
    pub dt: f32,
    /// The camera's view direction, `x`, `y`.
    pub camera: [f32; 2],
    /// The viewpoint agent's position, if one exists.
    pub viewpoint_agent: Option<GamePos>,
    /// The viewpoint marker's position (the fallback origin).
    pub viewpoint_marker: Option<GamePos>,
    /// The rotation is locked, north-up.
    pub rotation_locked: bool,
    /// Whether the client observes.
    pub observer: bool,
}

/// The compass per-frame state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompassState {
    /// The last accepted facing, initially `(0, 1)`.
    pub facing: CompassFacing,
    /// The unsmoothed origin target.
    pub raw_origin: GamePos,
    /// The origin used for drawing.
    pub origin: GamePos,
    spring: ObserverSpring,
}

impl Default for CompassState {
    fn default() -> Self {
        let zero = GamePos { x: 0.0, y: 0.0 };
        Self {
            facing: CompassFacing::INITIAL,
            raw_origin: zero,
            origin: zero,
            spring: ObserverSpring::new(zero),
        }
    }
}

impl CompassState {
    /// The origin (viewpoint agent, else marker, else the previous target; spring in observer mode,
    /// snap otherwise), then the facing and the basis used for drawing.
    ///
    /// Outside observer mode the spring is re-seated at the snapped origin
    /// (Assumed; re-seating means entering observer mode never springs from a
    /// stale origin).
    pub fn update(&mut self, input: &CompassInput) -> CompassBasis {
        if let Some(p) = input.viewpoint_agent.or(input.viewpoint_marker) {
            self.raw_origin = p;
        }
        if input.observer {
            self.spring.step(input.dt, self.raw_origin);
            self.origin = GamePos {
                x: self.spring.cur[0],
                y: self.spring.cur[1],
            };
        } else {
            self.origin = self.raw_origin;
            self.spring = ObserverSpring::new(self.origin);
        }
        self.facing = self.facing.update(input.camera[0], input.camera[1]);
        self.facing.basis(input.rotation_locked)
    }
}

/// The facing arrow is shown iff the rotation is locked and a viewpoint
/// agent exists.
#[must_use]
pub fn arrow_shown(rotation_locked: bool, viewpoint_agent_exists: bool) -> bool {
    rotation_locked && viewpoint_agent_exists
}

/// Whether the viewpoint agent is drawn among the dots: it is removed in exactly the case the arrow
/// is shown. The dots ask this per frame.
#[must_use]
pub fn viewpoint_in_dots(rotation_locked: bool, viewpoint_agent_exists: bool) -> bool {
    !arrow_shown(rotation_locked, viewpoint_agent_exists)
}

/// The arrow mesh's four vertices, in
/// arrow-local units before the `U`/`V` transform and scale.
pub const ARROW_VERTICES: [[f32; 2]; 4] =
    [[-16.0, 20.5], [16.0, 20.5], [-16.0, -11.5], [16.0, -11.5]];
/// The arrow UVs: a `1/64` inset on the unit square
/// (which corner pairs with which vertex is the order of
/// [`ARROW_VERTICES`], assumed).
pub const ARROW_UVS: [[f32; 2]; 4] = [
    [1.0 / 64.0, 1.0 / 64.0],
    [63.0 / 64.0, 1.0 / 64.0],
    [1.0 / 64.0, 63.0 / 64.0],
    [63.0 / 64.0, 63.0 / 64.0],
];
/// The arrow indices.
pub const ARROW_INDICES: [u16; 6] = [0, 1, 2, 2, 1, 3];

/// The arrow draw description.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FacingArrow {
    /// The viewpoint agent projected like a dot; `None` when the dot
    /// projection culls it (outside the rim). The caller multiplies by the
    /// canvas size, as for dots.
    pub position: Option<CompassCanvas>,
    /// `U = (facing.y, facing.x)`, from the RAW facing, not the basis.
    pub u: [f32; 2],
    /// `V = (−facing.x, facing.y)`.
    pub v: [f32; 2],
    /// `min(w, h) · 0.6 / 256`.
    pub scale: f32,
    /// [`ARROW_TEXTURE_OBSERVER`] or [`ARROW_TEXTURE_PLAYER`].
    pub texture: u32,
}

/// The facing arrow for this frame, or `None` when hidden
/// ([`arrow_shown`]). `size` is the canvas `(w, h)`; `observer` picks the
/// texture (the client chooses it once). `origin` and
/// `basis` are the frame's ([`CompassState::origin`] and
/// [`CompassState::update`]'s result); `facing` is the RAW facing.
#[must_use]
pub fn facing_arrow(
    rotation_locked: bool,
    viewpoint_agent: Option<GamePos>,
    origin: GamePos,
    basis: CompassBasis,
    facing: CompassFacing,
    size: [f32; 2],
    observer: bool,
) -> Option<FacingArrow> {
    let agent = viewpoint_agent?;
    if !arrow_shown(rotation_locked, true) {
        return None;
    }
    Some(FacingArrow {
        position: world_to_compass(origin, basis, agent),
        u: [facing.y, facing.x],
        v: [-facing.x, facing.y],
        scale: size[0].min(size[1]) * 0.6 / 256.0,
        texture: if observer {
            ARROW_TEXTURE_OBSERVER
        } else {
            ARROW_TEXTURE_PLAYER
        },
    })
}

/// A rose texture-coordinate transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoseTransform {
    /// Row `U`.
    pub u: [f32; 4],
    /// Row `V`.
    pub v: [f32; 4],
    /// Scale, `0.5`.
    pub scale: f32,
}

/// The rose transform for a basis:
/// `U = (b.y, b.x, 0, 0.5)`, `V = (b.x, −b.y, 0, 0.5)`, scale `0.5`.
///
/// Slot 0: the letters' layer ([`ROSE_LAYERS`]).
#[must_use]
pub fn rose_transform(basis: CompassBasis) -> RoseTransform {
    RoseTransform {
        u: [basis.y, basis.x, 0.0, 0.5],
        v: [basis.x, -basis.y, 0.0, 0.5],
        scale: 0.5,
    }
}

/// The north-up matrix the client sets once: [`rose_transform`] at
/// [`CompassBasis::LOCKED`] (`U = (1, 0, 0, 0.5)`, `V = (0, −1, 0, 0.5)`).
pub const ROSE_NORTH_UP: RoseTransform = RoseTransform {
    u: [1.0, 0.0, 0.0, 0.5],
    v: [0.0, -1.0, 0.0, 0.5],
    scale: 0.5,
};

// GWToolbox's minimap click modifiers.
pub mod click_keys;
pub mod flags;
pub mod locator;
// GWToolbox's agent markers (the agent appearance rules' shapes).
pub mod markers;
pub mod pathing;
pub mod quest_effect;
// GWToolbox's conditional range circles.
pub mod ranges;
// The shadow-step marker and lines.
pub mod shadow_step;
// GWToolbox's minimap symbols layer.
pub mod symbols;
pub mod terrain;

#[cfg(test)]
mod tests;
