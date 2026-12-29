//! The client's particle simulation (the client's cloud).
//!
//! One cloud owns a flat array of particles, a set of emitters that spawn
//! into it, and a set of static obstacle planes. Everything a particle
//! becomes visually — its size, its colour, its flipbook frame — is a pure
//! function of its **age**, evaluated at draw time; there is no per-particle
//! rotation, colour or size *state* to integrate. This module is therefore
//! the whole simulation: positions, velocities, lifetimes, and a bounding box.
//!
//! Nothing here is renderer code and nothing here may become renderer code.
//! The output is positions and attributes.
//!
//! # Placement: why a rendering simulation is not in `eden-math`
//!
//! Eden puts bit-exactness on the pathfinding/collision side and
//! everything else — rendering explicitly included — on the tolerance side,
//! nominally in `eden-math`. This crate is on the tolerance side and is
//! nonetheless not there, for two reasons:
//!
//! 1. **`eden-math`'s own module doc forbids it**: "Client *compatibility*
//!    semantics live in `eden-compat`, not here. Do not bend this crate to
//!    reproduce quirks." This simulation is nothing but quirks — a backward
//!    walk that only works because removal is swap-with-last, a `speed` that
//!    multiplies an un-normalised vector, a catch-up loop that extrapolates
//!    the spawn spline *backwards* after a stall.
//! 2. **The random stream is genuinely a compatibility artefact** and is
//!    inseparable from the simulation: which draws happen is part of the
//!    spawn algorithm, not a detail underneath it. The MSVC generator
//!    lives here with the spawner that draws from it.
//!
//! `Range2f` lives here with the simulation. `eden_assets::particles` defines a second `Range2f`
//! because the two are different forms: the file's `{min, max}` there, the
//! runtime's `{min, max - min}` here.
//!
//! # Evaluation model: `f32` per operation, which is the client's own
//!
//! The client computes these routines in single precision, so plain `f32` arithmetic in the
//! client's operation order is the client's arithmetic, not an approximation of it (the operation
//! order is assumed). This side is tolerance-permitted all the same; more to the point, the
//! particle system's own random stream diverges between two runs of the client, so a rounding model
//! that bought bit-exactness would buy nothing observable. What the code below does preserve is the
//! *shape* of each expression as the client writes it — `(a - drag*v)*dt`, not `dt*a - dt*drag*v` —
//! because association changes results at a scale that is cheap to keep and awkward to recover
//! later.
//!
//! # What is exact, what is not
//!
//! **Bit-exactness is unreachable and does not matter; structural fidelity is
//! required.** The specific structures that are not negotiable, each of which
//! an independently-written implementation gets wrong by default:
//!
//! - the **backward** particle walk ([`Cloud::advance`]);
//! - **swap-with-last** removal, with no reprocessing of the swapped-in slot;
//! - `age > lifetime`, tested **after** the increment, strictly;
//! - emitters advanced in **descending** index order;
//! - the accumulator clamp subtracting **whole periods**, preserving phase;
//! - `speed` multiplying the **un-normalised** shape offset;
//! - the two distributions inside [`rng::random_in_sphere`];
//! - the 10 microsecond tick, the 5 millisecond gate and the jitter table
//!   ([`clock`]).
//!
//! The routines are the client's: the
//! cloud's advance, particle advance, emitter advance and obstacle processing, the cubic-Hermite
//! coefficient build and position eval, the range's random sphere and hemisphere selection, and
//! the MSVC CRT `rand`.

pub mod clock;
pub mod rng;
#[cfg(test)]
mod tests;

pub use clock::{ModelClock, PROP_JITTER, prop_jitter};
pub use rng::MsvcRand;

/// A three-component vector in whatever space its holder is in.
pub type Coord3f = [f32; 3];

/// An interval the way the runtime range holds it: a minimum and a
/// **width**.
///
/// This is not the file's form. `eden_assets::particles::Range2f` is the
/// file's `{min, max}`, and [`Range2f::from_min_max`] is the conversion; see
/// this module's placement note for why there are two. A `range` of exactly
/// zero is not a degenerate interval, it is an instruction to **skip the
/// draw** — see [`MsvcRand::draw`].
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Range2f {
    /// The lower bound.
    pub min: f32,
    /// The width, `max - min`.
    pub range: f32,
}

impl Range2f {
    /// A range with both halves zero.
    pub const ZERO: Self = Self {
        min: 0.0,
        range: 0.0,
    };

    /// Constructs from a minimum and a width.
    #[must_use]
    pub const fn new(min: f32, range: f32) -> Self {
        Self { min, range }
    }

    /// Constructs from an authored `{min, max}` pair, storing `max - min` as
    /// the client does. The `max < min` check is the caller's.
    #[must_use]
    pub const fn from_min_max(min: f32, max: f32) -> Self {
        Self {
            min,
            range: max - min,
        }
    }

    /// Whether both halves are exactly zero. Exact on purpose: the client's
    /// guards are literal comparisons against `0.0`, and the difference is
    /// which draws happen, not how big a number is.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "the client's guard is an exact compare; see the doc comment"
    )]
    pub fn is_zero(self) -> bool {
        self.min == 0.0 && self.range == 0.0
    }

    /// The interval's upper bound, `min + range`.
    #[must_use]
    pub fn max(self) -> f32 {
        self.min + self.range
    }
}

/// One live particle.
///
/// Two fields the integrator never touches are here because the *spawner*
/// writes them and the *draw* path reads them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Particle {
    /// World-space position.
    pub position: Coord3f,
    /// World-space velocity.
    pub velocity: Coord3f,
    /// **Constant for the particle's whole life**. Written once at spawn as
    /// `accel_b + inv_mass * accel_a` and never recomputed: there is no
    /// per-frame force accumulation, no wind field sampled per frame, no curl
    /// noise. The only thing that ever modifies it afterwards is an obstacle
    /// hit.
    pub acceleration: Coord3f,
    /// `1 / mass`. A spawn-time quantity only: it is folded into `acceleration`
    /// immediately and the integrator never reads it. Kept because the obstacle
    /// path and any future draw path may want it.
    pub inv_mass: f32,
    /// Seconds lived, incremented before the death test.
    pub age: f32,
    /// Seconds to live, drawn from the **cloud's** lifetime range, not the
    /// emitter's.
    pub lifetime: f32,
    /// `rand() & 0xF`, fixed at spawn and never animated. Selects one of
    /// sixteen 22.5-degree sprite rotations at draw time; the sprite does not
    /// spin over its life, the index only decorrelates it from its neighbours.
    pub rotation_index: u32,
}

/// What an obstacle plane does to a particle that crosses it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ObstacleKind {
    /// Mirror-reflect the velocity about the plane, **then fall through into
    /// [`ObstacleKind::Slide`]**. As in the client, bounce always also damps
    /// and re-advances, so `velocity_loss` is the restitution.
    Bounce,
    /// Damp by `1 - velocity_loss` and re-advance by the unspent fraction of
    /// the step.
    Slide,
    /// Zero velocity **and acceleration**; the particle freezes at the
    /// contact point and ages out normally.
    Stick,
    /// Kill the particle.
    Kill,
}

/// A static plane the cloud's particles collide with.
///
/// Obstacles are **authored data baked into the model**, installed once at
/// cloud creation, static in the cloud's frame, and never updated at runtime.
/// Planes are the only primitive in the whole system: there are no spheres,
/// no boxes, no terrain and no mesh collision, and the cloud code never
/// queries the map's collision data.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Obstacle {
    /// The plane normal; the allowed side is `dot(normal, p) + d > 0`.
    pub normal: Coord3f,
    /// The plane constant: the plane is `dot(normal, x) + d == 0`.
    pub d: f32,
    /// What a crossing does.
    pub kind: ObstacleKind,
    /// Fraction of speed removed on contact. `0` is lossless, `1` stops dead.
    pub velocity_loss: f32,
}

/// The cloud-level simulation parameters, from the model file's cloud
/// export, at cloud creation.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CloudParams {
    /// A **force**: scaled by each particle's `1/mass` at spawn.
    pub accel_a: Coord3f,
    /// A plain acceleration (gravity, wind): added unscaled.
    pub accel_b: Coord3f,
    /// Linear velocity damping, and the only simulation-tuning scalar a
    /// cloud has. Applied against the **pre-step** velocity, with no
    /// stability clamp: `dt * drag > 2` oscillates and the client does not
    /// guard it.
    pub drag: f32,
    /// The particle lifetime distribution. It lives on the cloud, so every
    /// emitter on it shares one distribution — and its maximum is what bounds
    /// the spawner's catch-up loop.
    pub lifetime: Range2f,
    /// The sprite's base size. Used here only to pad the bounding box, by
    /// `base_scale * 1.5` symmetrically.
    pub base_scale: f32,
}

/// The emitter's spawn-volume shape.
///
/// This is the **runtime** emitter shape. The value stored in the model
/// file is different: `eden_assets::particles::EmitterShape::from_file`
/// applies a remap in which 3 and 4 are swapped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum EmitterShape {
    /// A disc/ring in the plane of the transform's first two axes.
    Disc,
    /// A line along the transform's first axis.
    Axis,
    /// A random vertex of a random submodel, in world space, perturbed over
    /// the hemisphere about that vertex's normal.
    ModelVertices,
    /// A rectangle with half-extents `(min + range, min)` along the
    /// transform's first two axes.
    Rectangle,
    /// A point from [`rng::random_in_sphere`].
    Sphere,
}

/// The emitter's per-frame world transform, `3` rows of `4` — the client's
/// matrix prefix, row-major, translation in the last column.
///
/// A point `p` stands at `rows · (p, 1)`, so the frame's axes are its
/// columns, and the spawner here spreads particles along them. The client's
/// spawner reads the first two *rows* of the matrix it holds instead, the
/// axes of the turn undone: [`Self::spread_along_rows`] is that matrix.
///
/// This transform is **not authored**. It is rewritten every frame from the
/// skeleton's animated action-point pose, which is why a re-simulation of a
/// culled prop needs a pose evaluator as well as this module.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct EmitterTransform {
    /// Rows 0..3, each `[x, y, z, translation]`.
    pub rows: [[f32; 4]; 3],
}

impl EmitterTransform {
    /// The identity rotation at the origin.
    pub const IDENTITY: Self = Self {
        rows: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    };

    /// The translation column, `(m[3], m[7], m[11])` — the emitter's world
    /// position, and the spawner's `p1`.
    #[must_use]
    pub fn translation(self) -> Coord3f {
        [self.rows[0][3], self.rows[1][3], self.rows[2][3]]
    }

    /// The frame with its turn undone (the linear part transposed), at the
    /// same place: its axes are this one's rows. Twice is the frame itself.
    #[must_use]
    pub fn spread_along_rows(self) -> Self {
        // Column 2, beside the two that have a name.
        let axis_z = [self.rows[0][2], self.rows[1][2], self.rows[2][2]];
        let [at_x, at_y, at_z] = self.translation();
        let row = |[x, y, z]: Coord3f, at: f32| [x, y, z, at];
        Self {
            rows: [
                row(self.axis_x(), at_x),
                row(self.axis_y(), at_y),
                row(axis_z, at_z),
            ],
        }
    }

    /// Column 0: where the spread's X axis points.
    #[must_use]
    pub fn axis_x(self) -> Coord3f {
        [self.rows[0][0], self.rows[1][0], self.rows[2][0]]
    }

    /// Column 1: where the spread's Y axis points.
    #[must_use]
    pub fn axis_y(self) -> Coord3f {
        [self.rows[0][1], self.rows[1][1], self.rows[2][1]]
    }
}

/// The emitter's authored parameters, from the model file's emitter export
/// via the emitter add.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EmitterParams {
    /// The spawn volume.
    pub shape: EmitterShape,
    /// Seconds between spawns; it must be positive.
    pub period: f32,
    /// The shape's extent — **and the length of the vector [`Self::speed`]
    /// multiplies**. A zero spread therefore nullifies `speed` entirely: a
    /// point emitter with a directional speed is not expressible in this
    /// format.
    pub spread: Range2f,
    /// A constant velocity added to every particle.
    pub base_velocity: Coord3f,
    /// The fraction of the emitter's own interpolated velocity a new particle
    /// inherits.
    pub emitter_velocity_scale: Range2f,
    /// Speed along the un-normalised shape offset.
    pub speed: Range2f,
    /// An extra isotropic random velocity.
    pub random_velocity: Range2f,
    /// Particle mass; the reciprocal reaches the particle.
    pub particle_mass: Range2f,
}

/// One emitter: its parameters, its live world transform, and the three
/// pieces of state it carries between frames.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Emitter {
    /// Authored parameters.
    pub params: EmitterParams,
    /// The transform pushed in each frame by the pose evaluator. Set it
    /// through [`Cloud::set_emitter_transform`], not directly, or the
    /// first-frame warm start is lost.
    pub transform: EmitterTransform,
    accumulator: f32,
    prev_pos: Coord3f,
    prev_vel: Coord3f,
}

impl Emitter {
    /// A fresh emitter, warm-started at the origin.
    ///
    /// The client initialises the accumulator to `period` so the emitter
    /// fires on its very first tick rather than after one period of silence.
    #[must_use]
    pub fn new(params: EmitterParams) -> Self {
        Self {
            accumulator: params.period,
            params,
            transform: EmitterTransform::IDENTITY,
            prev_pos: [0.0; 3],
            prev_vel: [0.0; 3],
        }
    }

    /// Seconds banked toward the next spawn.
    #[must_use]
    pub fn accumulator(&self) -> f32 {
        self.accumulator
    }

    /// The emitter's world position as of the last frame it actually fired.
    ///
    /// Deliberately not updated on quiet frames — see [`Cloud::advance`].
    #[must_use]
    pub fn previous_position(&self) -> Coord3f {
        self.prev_pos
    }
}

/// One world-space vertex of a submodel, as emitter shape 2 consumes it.
///
/// The client takes these already transformed to world space, once per frame
/// per shape-2 emitter — a heap allocation and a free every frame, which is why
/// shape-2 emitters are rare.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ModelVertex {
    /// World-space position.
    pub position: Coord3f,
    /// World-space normal; the axis the hemisphere perturbation is taken
    /// about.
    pub normal: Coord3f,
}

/// Supplies emitter shape 2 with a model's world-space vertices.
///
/// The submodel index is **drawn inside the simulation** (one `rand()` per
/// shape-2 emitter per frame), so it cannot be resolved by the caller ahead
/// of time; hence a lookup rather than a slice. Implement it over whatever
/// holds the model's geosets. Use [`NoEmitterVertices`] when no cloud in play
/// uses shape 2.
pub trait EmitterVertices {
    /// How many submodels emitter `emitter_index`'s model has. Returning `0`
    /// disables shape 2 for that emitter **and takes no draw**.
    ///
    /// The client would divide by zero here; refusing to draw is the deliberate
    /// divergence.
    fn submodel_count(&self, emitter_index: usize) -> u32;

    /// The world-space vertices of one submodel. An empty slice makes the
    /// spawn fall back to the plain spline position, which is exactly what
    /// the client does when the converted vertex array came back empty.
    fn submodel_vertices(&self, emitter_index: usize, submodel: u32) -> &[ModelVertex];
}

/// The no-geometry case: every emitter reports zero submodels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct NoEmitterVertices;

impl EmitterVertices for NoEmitterVertices {
    fn submodel_count(&self, _emitter_index: usize) -> u32 {
        0
    }

    fn submodel_vertices(&self, _emitter_index: usize, _submodel: u32) -> &[ModelVertex] {
        &[]
    }
}

/// A particle cloud: parameters, emitters, obstacles and the live particles.
#[derive(Clone, PartialEq, Debug)]
pub struct Cloud {
    /// Cloud-level simulation parameters.
    pub params: CloudParams,
    /// The emitters, in **authored (sorted) order**. Index `i` here is the
    /// slot `set_emitter_transform` addresses.
    pub emitters: Vec<Emitter>,
    /// Static obstacle planes.
    pub obstacles: Vec<Obstacle>,
    /// The live particles. Order is **not stable across frames** — deaths
    /// permute the array.
    pub particles: Vec<Particle>,
    /// The padded bounding box from the last advance, or `None` when the
    /// cloud has no particles or has produced coordinates the client
    /// considers insane (any component at or beyond `1e6`).
    pub bounds: Option<(Coord3f, Coord3f)>,
    advanced_ever: bool,
}

impl Cloud {
    /// A cloud with no emitters, obstacles or particles.
    #[must_use]
    pub fn new(params: CloudParams) -> Self {
        Self {
            params,
            emitters: Vec::new(),
            obstacles: Vec::new(),
            particles: Vec::new(),
            bounds: None,
            advanced_ever: false,
        }
    }

    /// Whether this cloud has ever been advanced. Latched on at the top of
    /// the first [`Self::advance`] and never cleared.
    #[must_use]
    pub fn advanced_ever(&self) -> bool {
        self.advanced_ever
    }

    /// Moves the cloud with its model by `m` (the model's world motion since
    /// the last step): positions and the emitters' previous positions by the
    /// whole affine, velocities and accelerations by its linear part.
    ///
    /// The client keeps a cloud in its model's space: the action-point pass
    /// sets each emitter transform under the model's restored world
    /// transform and an inverted pop, so live
    /// particles ride the model when it moves. Eden simulates in world space
    /// and carries them instead; the two agree.
    pub fn carry(&mut self, m: &EmitterTransform) {
        let point = |[x, y, z]: Coord3f| -> Coord3f {
            m.rows.map(|[a, b, c, t]| a * x + b * y + c * z + t)
        };
        let vector =
            |[x, y, z]: Coord3f| -> Coord3f { m.rows.map(|[a, b, c, _]| a * x + b * y + c * z) };
        for p in &mut self.particles {
            p.position = point(p.position);
            p.velocity = vector(p.velocity);
            p.acceleration = vector(p.acceleration);
        }
        for e in &mut self.emitters {
            e.prev_pos = point(e.prev_pos);
            e.prev_vel = vector(e.prev_vel);
        }
    }

    /// Pushes the pose evaluator's action-point transform into emitter `slot`,
    /// the way the client's emitter-transform set does — including the warm start.
    ///
    /// **The warm start is not optional.** While the cloud has never been
    /// advanced, this also seeds the emitter's previous position from the
    /// same transform, so the emitter's first frame sees `p0 == p1` and
    /// inherits no motion. An implementation that leaves `prev_pos` at the
    /// origin launches its first particles at map-origin-relative speed —
    /// a spray of particles fired at the world origin on the frame a torch
    /// comes into view.
    ///
    /// An out-of-range `slot` is a silent no-op, matching the client.
    pub fn set_emitter_transform(&mut self, slot: usize, transform: EmitterTransform) {
        let advanced = self.advanced_ever;
        if let Some(emitter) = self.emitters.get_mut(slot) {
            emitter.transform = transform;
            if !advanced {
                emitter.prev_pos = transform.translation();
            }
        }
    }

    /// The client's emitter clear: every emitter goes,
    /// the live particles stay and run out their lives. Returns the longest
    /// life left, `max(0, lifetime - age)` over the particles: `0.0` with
    /// none.
    pub fn clear_emitters(&mut self) -> f32 {
        self.emitters.clear();
        self.particles
            .iter()
            .fold(0.0, |left, p| (p.lifetime - p.age).max(left))
    }

    /// One simulation step. Returns whether the cloud still holds particles,
    /// which is what the client uses to decide a finished one-shot cloud can
    /// be torn down.
    ///
    /// `enabled[i]` gates emitter `i`: a disabled emitter is skipped
    /// entirely and **its accumulator does not advance**, which is how the
    /// client makes a torch stop smoking without popping the smoke already in
    /// the air. `enabled` shorter than [`Self::emitters`] truncates the loop,
    /// exactly as the client's minimum of the enabled and emitter counts does.
    ///
    /// # Order of operations, and why each part is not negotiable
    ///
    /// ```text
    /// 1. latch advanced_ever                       (unconditional, before the dt test)
    /// 2. if dt == 0.0 -> return, touching nothing  (EXACT compare, no epsilon)
    /// 3. advance every existing particle
    /// 4. run emitters in DESCENDING index order
    /// 5. pad the bounds by base_scale * 1.5, or empty them
    /// ```
    ///
    /// Step 2's exact compare is what makes `dt = 0` a clean, fully
    /// state-preserving pause. Step 4's descending order is the order the
    /// emitters' spawn draws hit the shared random stream.
    pub fn advance(
        &mut self,
        dt: f32,
        enabled: &[bool],
        vertices: &dyn EmitterVertices,
        rng: &mut MsvcRand,
    ) -> bool {
        self.advanced_ever = true;
        #[allow(
            clippy::float_cmp,
            reason = "the client's own exact compare; a paused-but-nonzero dt still steps"
        )]
        let paused = dt == 0.0;
        if paused {
            return !self.particles.is_empty();
        }

        let mut bounds = Bounds::seeded();
        advance_particles(
            &self.params,
            &self.obstacles,
            &mut self.particles,
            0,
            dt,
            &mut bounds,
        );

        let count = enabled.len().min(self.emitters.len());
        for index in (0..count).rev() {
            if enabled.get(index).copied() != Some(true) {
                continue;
            }
            let Some(emitter) = self.emitters.get_mut(index) else {
                continue;
            };
            advance_emitter(
                emitter,
                index,
                &self.params,
                &self.obstacles,
                &mut self.particles,
                dt,
                vertices,
                rng,
                &mut bounds,
            );
        }

        self.bounds = bounds.finish(self.params.base_scale);
        !self.particles.is_empty()
    }
}

/// The bounding box `Advance` accumulates, seeded the client's way.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: Coord3f,
    max: Coord3f,
}

impl Bounds {
    /// Seeded at `+INF` / `-INF`, so a cloud with no particles leaves the
    /// seed intact and the sanity test below empties the box.
    fn seeded() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }

    /// Seeds from particle zero's **pre-integration** position, which is what
    /// the particle advance does when it is called with `first_index == 0`.
    fn seed_from(&mut self, position: Coord3f) {
        self.min = position;
        self.max = position;
    }

    /// Accumulates one position, per axis, with `else if`.
    ///
    /// The `else if` is the client's, and it is reproduced literally. With a
    /// correct seed it is equivalent to two independent `if`s; it differs
    /// only when `min > max` on entry, which is exactly the state the `+INF`
    /// seed creates for a cloud whose first call had no particles.
    fn accumulate(&mut self, position: Coord3f) {
        let [x, y, z] = position;
        if x < self.min[0] {
            self.min[0] = x;
        } else if x > self.max[0] {
            self.max[0] = x;
        }
        if y < self.min[1] {
            self.min[1] = y;
        } else if y > self.max[1] {
            self.max[1] = y;
        }
        if z < self.min[2] {
            self.min[2] = z;
        } else if z > self.max[2] {
            self.max[2] = z;
        }
    }

    /// Pads by `base_scale * 1.5`, or reports "empty" when any component has
    /// reached the client's `1e6` insanity limit — which also covers the
    /// never-written case, since `+INF` fails the test.
    fn finish(self, base_scale: f32) -> Option<(Coord3f, Coord3f)> {
        let sane = self
            .min
            .iter()
            .chain(self.max.iter())
            .all(|v| v.abs() < 1e6);
        if !sane {
            return None;
        }
        let pad = base_scale * 1.5;
        Some((
            [self.min[0] - pad, self.min[1] - pad, self.min[2] - pad],
            [self.max[0] + pad, self.max[1] + pad, self.max[2] + pad],
        ))
    }
}

/// The client's particle advance.
///
/// Walks **backward** from the last particle down to `first_index`. That
/// direction is not a style choice: removal is swap-with-last and the
/// swapped-in record is **not** reprocessed, which is only correct because
/// the record coming from the tail has already been advanced this frame. The
/// obvious forward loop with the same removal double-advances or skips
/// particles on every death — a silent correctness bug with no symptom until
/// someone notices the smoke is wrong.
///
/// `first_index` exists because the spawner re-enters this function to
/// integrate a single newly-born particle by its remaining sub-frame time.
fn advance_particles(
    params: &CloudParams,
    obstacles: &[Obstacle],
    particles: &mut Vec<Particle>,
    first_index: usize,
    dt: f32,
    bounds: &mut Bounds,
) {
    if particles.is_empty() {
        // The client leaves the caller's min/max completely untouched here,
        // so the +INF seed survives into an empty bounding box.
        return;
    }
    if let (0, Some(first)) = (first_index, particles.first()) {
        bounds.seed_from(first.position);
    }

    let drag = params.drag;
    let has_obstacles = !obstacles.is_empty();
    let mut index = particles.len();
    while index > first_index {
        index = index.saturating_sub(1);
        let Some(particle) = particles.get_mut(index) else {
            break;
        };

        particle.age += dt;
        if particle.age > particle.lifetime {
            particles.swap_remove(index);
            continue;
        }

        let old_position = particle.position;
        let old_velocity = particle.velocity;

        // Explicit kick-drift with a constant acceleration and linear
        // damping against the PRE-step velocity. Written in the client's
        // association: `(a - drag*v)*dt`, then `(0.5*dv + v)*dt`. Position is
        // updated before velocity, and both use the same `dv`.
        let a = particle.acceleration;
        let v = particle.velocity;
        let dv = [
            (a[0] - drag * v[0]) * dt,
            (a[1] - drag * v[1]) * dt,
            (a[2] - drag * v[2]) * dt,
        ];
        particle.position[0] += (dv[0] * 0.5 + v[0]) * dt;
        particle.position[1] += (dv[1] * 0.5 + v[1]) * dt;
        particle.position[2] += (dv[2] * 0.5 + v[2]) * dt;
        particle.velocity[0] = v[0] + dv[0];
        particle.velocity[1] = v[1] + dv[1];
        particle.velocity[2] = v[2] + dv[2];

        if has_obstacles && !process_obstacles(particle, obstacles, dt, old_position, old_velocity)
        {
            particles.swap_remove(index);
            continue;
        }

        let position = particle.position;
        bounds.accumulate(position);
    }
}

/// The client's obstacle processing. Returns `false` to
/// kill the particle.
///
/// Four details a from-scratch implementation gets wrong by default, all of
/// them reproduced verbatim:
///
/// 1. **The test is a sign *crossing*, not a penetration test.** A particle
///    that spawned already on the negative side is never affected by that
///    plane, ever.
/// 2. **`old_position` is captured once per step and never refreshed between
///    planes.** After plane A moves the particle, plane B is still tested
///    against the original pre-step position. With several planes that is
///    order-dependent and physically wrong; it is also mandatory.
/// 3. **`old_velocity` *is* refreshed** — every hit modifies the local copy.
///    The two are treated inconsistently.
/// 4. **Bounce falls through into slide.** There is no `break` out of the
///    plane loop either: every remaining plane is still tested.
fn process_obstacles(
    particle: &mut Particle,
    obstacles: &[Obstacle],
    dt: f32,
    old_position: Coord3f,
    old_velocity: Coord3f,
) -> bool {
    let mut old_velocity = old_velocity;
    for obstacle in obstacles {
        let n = obstacle.normal;
        let s_new = dot(n, particle.position) + obstacle.d;
        if s_new > 0.0 {
            continue;
        }
        let s_old = dot(n, old_position) + obstacle.d;
        if s_old <= 0.0 {
            continue;
        }
        if obstacle.kind == ObstacleKind::Kill {
            return false;
        }

        let t = s_old / (s_old - s_new);
        let u = 1.0 - t;
        particle.position = lerp(particle.position, old_position, t, u);
        particle.velocity = lerp(particle.velocity, old_velocity, t, u);

        // A rare guard: if the interpolated state is already heading back out
        // of the plane, strip the normal component from velocity,
        // acceleration and the running old-velocity copy. Note it adds a
        // velocity to a position -- dimensionally inconsistent, so its
        // trigger threshold scales with the unit system. Reproduced as
        // written; in practice the velocity points into the plane right after
        // a crossing and the guard is false.
        if dot(n, add(particle.position, particle.velocity)) + obstacle.d > 0.0 {
            particle.velocity = strip(particle.velocity, n, 1.0);
            old_velocity = strip(old_velocity, n, 1.0);
            particle.acceleration = strip(particle.acceleration, n, 1.0);
        }

        match obstacle.kind {
            ObstacleKind::Stick => {
                particle.acceleration = [0.0; 3];
                particle.velocity = [0.0; 3];
                old_velocity = [0.0; 3];
                // No damping, no re-advance: the particle is parked.
                continue;
            }
            ObstacleKind::Bounce => {
                particle.velocity = strip(particle.velocity, n, 2.0);
                old_velocity = strip(old_velocity, n, 2.0);
                // ...and fall through into the slide arm's damping.
            }
            ObstacleKind::Slide | ObstacleKind::Kill => {}
        }

        // `v -= loss*v`, written that way by the client rather than as `v *=
        // (1 - loss)`; the two round differently.
        let loss = obstacle.velocity_loss;
        particle.velocity[0] -= particle.velocity[0] * loss;
        particle.velocity[1] -= particle.velocity[1] * loss;
        particle.velocity[2] -= particle.velocity[2] * loss;
        old_velocity[0] -= old_velocity[0] * loss;
        old_velocity[1] -= old_velocity[1] * loss;
        old_velocity[2] -= old_velocity[2] * loss;

        let remaining = dt * u;
        particle.position[0] += particle.velocity[0] * remaining;
        particle.position[1] += particle.velocity[1] * remaining;
        particle.position[2] += particle.velocity[2] * remaining;
    }
    true
}

/// The client's emitter advance.
///
/// The spawner. Its shape, in order:
///
/// ```text
/// A = accumulator + dt
/// if A < period -> bank it and return, WITHOUT rolling prev_pos/prev_vel forward
/// (shape 2 only) pick a random submodel -- one draw per FRAME, not per spawn
/// build the cubic Hermite through (prev_pos, p1) with tangents (prev_vel*dt, p1-prev_pos)
/// clamp: while A > max_lifetime, subtract WHOLE periods
/// while A >= period:
///     A -= period; u = (dt - A)/dt
///     spawn one particle at Hermite(u) + shapeOffset
///     integrate it by the remaining A
/// prev_vel = (p1 - prev_pos)/dt ; prev_pos = p1
/// ```
#[allow(
    clippy::too_many_arguments,
    reason = "the client's own parameter set, plus the borrow-splitting the integrator needs"
)]
fn advance_emitter(
    emitter: &mut Emitter,
    emitter_index: usize,
    cloud: &CloudParams,
    obstacles: &[Obstacle],
    particles: &mut Vec<Particle>,
    dt: f32,
    vertices: &dyn EmitterVertices,
    rng: &mut MsvcRand,
    bounds: &mut Bounds,
) {
    let period = emitter.params.period;
    let mut accumulated = emitter.accumulator + dt;
    if accumulated < period {
        // A quiet frame: bank the time and leave. prev_pos and prev_vel are
        // deliberately NOT rolled forward, so the next firing frame's spline
        // spans the whole interval since the last one.
        emitter.accumulator = accumulated;
        return;
    }

    let p0 = emitter.prev_pos;
    let p1 = emitter.transform.translation();

    // Shape 2's per-FRAME submodel pick, taken before anything else and
    // exactly once however many particles this frame spawns.
    let mut world_vertices: &[ModelVertex] = &[];
    if emitter.params.shape == EmitterShape::ModelVertices {
        let submodels = vertices.submodel_count(emitter_index);
        if submodels != 0 {
            let pick = rng.next().checked_rem(submodels).unwrap_or(0);
            world_vertices = vertices.submodel_vertices(emitter_index, pick);
        }
    }

    // v1 uses the CURRENT frame's dt even when p0 is several frames old. For
    // a slow emitter that systematically overestimates its speed by
    // elapsed/dt. It is a client bug and it shapes every trail; keep it.
    let v1 = [
        (p1[0] - p0[0]) / dt,
        (p1[1] - p0[1]) / dt,
        (p1[2] - p0[2]) / dt,
    ];
    let m0 = scale(emitter.prev_vel, dt);
    let m1 = scale(v1, dt);
    let spline = Hermite::build(p0, p1, m0, m1);

    emitter.accumulator = accumulated;

    // The only clamp in the whole particle system, and it is a clamp on the
    // SPAWN COUNT, not on the step size. It subtracts an integral number of
    // periods rather than saturating, which preserves the emitter's
    // sub-period phase; `A = min(A, max_life)` would shift the phase forever.
    let max_lifetime = cloud.lifetime.range + cloud.lifetime.min;
    if max_lifetime < accumulated {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "the client truncates here too and converts back to float; Rust saturates where C is undefined"
        )]
        let dropped = {
            let whole = ((accumulated - max_lifetime) / period) as u32;
            whole as f32 * period
        };
        accumulated -= dropped;
        emitter.accumulator = accumulated;
    }

    while period <= accumulated {
        accumulated -= period;
        emitter.accumulator = accumulated;
        let new_index = particles.len();

        // The sub-frame birth fraction, and it is always in [0, 1].
        //
        // It is never negative, even after the clamp: an emitter always enters a
        // frame with `accumulator < period`, so `A < period + dt` and the first
        // subtraction leaves `A < dt`; the clamp only ever reduces A
        // (`tests::a_stall_never_extrapolates_the_spawn_spline_outside_the_segment`).
        let u = (dt - accumulated) / dt;

        let (position, offset) = spawn_position(
            &emitter.params,
            emitter.transform,
            &spline,
            u,
            world_vertices,
            rng,
        );

        let mut particle = Particle {
            position,
            velocity: emitter.params.base_velocity,
            acceleration: [0.0; 3],
            inv_mass: 0.0,
            age: 0.0,
            lifetime: 0.0,
            rotation_index: 0,
        };

        // 1. inherit the emitter's own motion, from the spline's analytic
        //    derivative. The outer guard is on BOTH halves; the inner draw
        //    only happens when the width is non-zero.
        let scale_range = emitter.params.emitter_velocity_scale;
        if !scale_range.is_zero() {
            let s = rng.draw(scale_range);
            let derivative = spline.velocity(u, dt);
            particle.velocity = add(particle.velocity, scale(derivative, s));
        }

        // 2. speed along the SHAPE OFFSET, which is not normalised. For a
        //    disc with spread {2,3} the effective launch speed varies by 2.5x
        //    across the radius; for a zero spread the offset is exactly zero
        //    and `speed` contributes nothing at all.
        let speed_range = emitter.params.speed;
        if !speed_range.is_zero() {
            let s = rng.draw(speed_range);
            particle.velocity = add(particle.velocity, scale(offset, s));
        }

        // 3. an isotropic random velocity -- 3 to unbounded draws.
        let random_range = emitter.params.random_velocity;
        if !random_range.is_zero() {
            let r = rng::random_in_sphere(rng, random_range);
            particle.velocity = add(particle.velocity, r);
        }

        // 4. mass. Note the guard here is on the WIDTH only, unlike 1 and 2.
        let mass = rng.draw(emitter.params.particle_mass);
        particle.inv_mass = 1.0 / mass;

        // 5. lifetime, from the CLOUD.
        particle.lifetime = rng.draw(cloud.lifetime);

        // 6. acceleration, folded once and never recomputed. `accel_a` is a
        //    force (scaled by 1/mass); `accel_b` is a plain acceleration.
        let inv_mass = particle.inv_mass;
        particle.acceleration = [
            cloud.accel_b[0] + inv_mass * cloud.accel_a[0],
            cloud.accel_b[1] + inv_mass * cloud.accel_a[1],
            cloud.accel_b[2] + inv_mass * cloud.accel_a[2],
        ];

        // 7. the draw-time sprite rotation. Unconditional, so it is the one
        //    draw every spawn always takes -- a fully degenerate emitter
        //    consumes exactly this one.
        particle.rotation_index = rng.next() & 0xF;

        particles.push(particle);

        // 8. integrate the newborn by the remaining sub-frame time. Only this
        //    particle: `new_index` is the low bound of the backward walk.
        advance_particles(cloud, obstacles, particles, new_index, accumulated, bounds);
    }

    emitter.prev_vel = v1;
    emitter.prev_pos = p1;
}

/// The per-shape spawn offset, and the position it produces.
///
/// Returns `(position, offset)`. `offset` is what `speed` multiplies and is
/// **never normalised**; every shape short-circuits it to zero when the
/// spread is entirely zero.
fn spawn_position(
    params: &EmitterParams,
    transform: EmitterTransform,
    spline: &Hermite,
    u: f32,
    vertices: &[ModelVertex],
    rng: &mut MsvcRand,
) -> (Coord3f, Coord3f) {
    let base = spline.position(u);
    let spread = params.spread;
    let axis_x = transform.axis_x();
    let axis_y = transform.axis_y();
    match params.shape {
        EmitterShape::Disc => {
            if spread.is_zero() {
                return (base, [0.0; 3]);
            }
            // theta is built as `(u01 * PI)` then self-added, not as a single
            // 2*PI literal -- the same idiom the lightning generator uses.
            let theta = rng.unit() * core::f32::consts::PI;
            let theta = theta + theta;
            let radius = rng.draw(spread);
            let (sin, cos) = theta.sin_cos();
            let offset = add(scale(axis_x, cos * radius), scale(axis_y, sin * radius));
            (add(base, offset), offset)
        }
        EmitterShape::Axis => {
            if spread.is_zero() {
                return (base, [0.0; 3]);
            }
            let length = rng.draw(spread);
            let offset = scale(axis_x, length);
            (add(base, offset), offset)
        }
        EmitterShape::ModelVertices => {
            if vertices.is_empty() {
                // The client falls back to the plain spline position, and
                // takes no draw at all.
                return (base, [0.0; 3]);
            }
            let count = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
            let pick = rng.next().checked_rem(count).unwrap_or(0);
            let Some(vertex) = vertices.get(usize::try_from(pick).unwrap_or(0)) else {
                return (base, [0.0; 3]);
            };
            // Shape 2 OVERWRITES the spline position rather than offsetting
            // it, so a model emitter inherits none of the emitter's sub-frame
            // motion in position -- only, via `emitter_velocity_scale`, in
            // velocity.
            if spread.is_zero() {
                return (vertex.position, [0.0; 3]);
            }
            let offset = rng::random_in_hemisphere(rng, spread, vertex.normal);
            (add(vertex.position, offset), offset)
        }
        EmitterShape::Rectangle => {
            if spread.is_zero() {
                return (base, [0.0; 3]);
            }
            // Two independent draws on [-1, 1], built as `(u01 - 0.5)` then
            // self-added. The axes are ASYMMETRIC: the first draw is scaled
            // by `min + range` and the second by `min` alone, so `spread`
            // encodes half-extents of `(min + range, min)` -- not a range.
            let a = rng.unit() - 0.5;
            let a = a + a;
            let b = rng.unit() - 0.5;
            let b = b + b;
            let offset = add(
                scale(axis_x, (spread.range + spread.min) * a),
                scale(axis_y, spread.min * b),
            );
            (add(base, offset), offset)
        }
        EmitterShape::Sphere => {
            if spread.is_zero() {
                return (base, [0.0; 3]);
            }
            let offset = rng::random_in_sphere(rng, spread);
            (add(base, offset), offset)
        }
    }
}

/// The cubic Hermite the spawner lays particles along, per axis.
///
/// Built by the client's coefficient build in the general form, with the derivative
/// coefficients pre-scaled by 1, 2 and 3 in a second pass:
///
/// ```text
/// c0 = p0
/// c1 = m0
/// c2 = 3*p1 - 3*p0 - 2*m0 - m1
/// c3 = 2*p0 - 2*p1 + m0 + m1
/// position(u) = ((c3*u + c2)*u + c1)*u + c0
/// velocity(u) = ((3*c3*u + 2*c2)*u + c1) / dt
/// ```
///
/// `position(0) == p0`, `position(1) == p1`, `velocity(0) == v0`,
/// `velocity(1) == v1` — all four hold algebraically, which is the check that
/// the coefficients are right.
#[derive(Clone, Copy, Debug)]
struct Hermite {
    /// Per axis: `[c0, c1, c2, c3]`.
    coefficients: [[f32; 4]; 3],
}

impl Hermite {
    fn build(p0: Coord3f, p1: Coord3f, m0: Coord3f, m1: Coord3f) -> Self {
        // In the client's own association, per axis.
        let axis = |a0: f32, a1: f32, t0: f32, t1: f32| {
            [
                a0,
                t0,
                ((a1 * 3.0 - a0 * 3.0) - (t0 + t0)) - t1,
                ((a0 + a0) - (a1 + a1)) + t0 + t1,
            ]
        };
        Self {
            coefficients: [
                axis(p0[0], p1[0], m0[0], m1[0]),
                axis(p0[1], p1[1], m0[1], m1[1]),
                axis(p0[2], p1[2], m0[2], m1[2]),
            ],
        }
    }

    fn position(&self, u: f32) -> Coord3f {
        let eval = |c: [f32; 4]| ((c[3] * u + c[2]) * u + c[1]) * u + c[0];
        [
            eval(self.coefficients[0]),
            eval(self.coefficients[1]),
            eval(self.coefficients[2]),
        ]
    }

    /// The analytic derivative, divided by `dt` to be a per-second velocity.
    fn velocity(&self, u: f32, dt: f32) -> Coord3f {
        let eval = |c: [f32; 4]| ((c[3] * 3.0 * u + c[2] * 2.0) * u + c[1]) / dt;
        [
            eval(self.coefficients[0]),
            eval(self.coefficients[1]),
            eval(self.coefficients[2]),
        ]
    }
}

fn dot(a: Coord3f, b: Coord3f) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: Coord3f, b: Coord3f) -> Coord3f {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: Coord3f, s: f32) -> Coord3f {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `a*t + b*u` — the contact-point interpolation.
fn lerp(a: Coord3f, b: Coord3f, t: f32, u: f32) -> Coord3f {
    [
        a[0] * t + b[0] * u,
        a[1] * t + b[1] * u,
        a[2] * t + b[2] * u,
    ]
}

/// `v -= k * dot(n, v) * n` — strips `k` times the normal component.
fn strip(v: Coord3f, n: Coord3f, k: f32) -> Coord3f {
    let projection = dot(n, v) * k;
    [
        v[0] - n[0] * projection,
        v[1] - n[1] * projection,
        v[2] - n[2] * projection,
    ]
}
