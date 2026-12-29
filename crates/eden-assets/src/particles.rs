//! The authored particle-cloud table inside a model's geometry chunk.
//!
//! A game particle effect is **not** code-spawned: every cloud, every
//! emitter and every obstacle plane is authored data baked into a `.mdl`
//! file. Snow, rain, torch smoke and falling leaves are all props whose model
//! carries emitters; spell effects are models the effect table names by file
//! id. There is no weather subsystem and no agent particle system.
//!
//! # Where these bytes are
//!
//! A model is an FFNA container ([`crate::map::MapChunks`] already walks that
//! framing). Chunk id `0x0000_0FA0`
//! holds the geometry, gated on its first `u32` being `0x26`. Inside that
//! chunk is a sequence of sub-tables; one of them is the particle-cloud table
//! this module parses.
//!
//! **This module parses that one sub-table's payload.** It does not locate it:
//! the three counts and the payload slice come from the enclosing geometry
//! header, which is a separate parser (the geometry chunk's internal offsets
//! are not yet decoded).
//! The payload is one flat blob whose
//! total size is fully determined by the three counts — see
//! [`ParticleClouds::parse`].
//!
//! # These are archive records, not runtime structures
//!
//! These are what the **file** stores. Runtime cloud and emitter structures are
//! built from them; most of their content is computed at load or is pure
//! simulation state.
//!
//! **There is no RNG seed in this format.** Particle spawns draw from one shared
//! random stream; an emitter "seed" field would be invented. See
//! `eden_particles::rng`.
//!
//! # The layout, and why it is a verbatim image
//!
//! The records are used as they sit in the payload:
//!
//! ```text
//! cloud   clouds  [cloud_count]     stride 0x58
//! emitter emitters[emitter_count]   stride 0x50
//! plane   planes  [obstacle_count]  stride 0x10   (float n[3]; float d)
//! float   losses  [obstacle_count]  stride 0x04   (velocity loss)
//! u32     kinds   [obstacle_count]  stride 0x04   (obstacle type)
//! ```
//!
//! and `size` must equal the sum of those five runs **exactly** (see
//! [`ParticleClouds::parse`]).
//!
//! # The two load-time transformations
//!
//! Reading the records is not enough; loading also *rewrites*
//! two things, and an importer that skips either produces a wrong model:
//!
//! 1. **The emitter array is sorted by action-point index** ([`EmitterOrder`]).
//!    Every per-frame consumer depends on it.
//! 2. **Both enum fields are remapped through a small table**, and the emitter
//!    one is **not the identity**: file shape `3` becomes runtime `4` and file
//!    shape `4` becomes runtime `3` ([`EmitterShape::from_file`]). Treating
//!    the file byte as the runtime enum swaps every rectangle emitter with
//!    every sphere emitter.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** An empty payload (`bytes.is_empty()`), which
//!    is a model with no particle data: `size == 0` is checked before anything
//!    else, as in
//!    [`ParticleClouds::parse`]. The smallest *non-empty* valid input is one
//!    cloud plus one emitter and no obstacles: `0x58 + 0x50 = 0xA8` bytes.
//!    Zero clouds or zero emitters with a non-empty payload is rejected.
//! 2. **Maximum allocation.** Bounded by the input, with **no** attacker-
//!    controlled multiplication. The exact-size equation above is checked
//!    *before any allocation happens*, so a hostile `cloud_count` cannot
//!    reserve memory it has no bytes to back: the three counts are only
//!    trusted once `cloud_count*0x58 + emitter_count*0x50 +
//!    obstacle_count*0x18 == bytes.len()` holds, and each count is
//!    additionally passed through [`eden_core::Cursor::bounded_count`] before
//!    it sizes a `Vec`. The two `Vec<u8>` index maps are `emitter_count`
//!    entries each. Nothing here reads a count and multiplies it by a
//!    per-element size to allocate ahead of the bytes that justify it.
//! 3. **Truncation.** Any truncation shows up as the size equation failing,
//!    which is a hard [`ParticleCloudsError::SizeMismatch`] — not a partial
//!    parse. Every field read additionally goes through
//!    [`eden_core::Cursor`], so a short buffer is a clean error rather than a
//!    panic.
//! 4. **Unknown version.** There is no version field at this layer. The
//!    version gate (`0x26`) belongs to the enclosing `0x0FA0` chunk. An
//!    unrecognised emitter shape or obstacle type is **not** an
//!    error: out-of-range values take a default (sphere and bounce
//!    respectively), preserving the
//!    raw file value alongside so a caller can tell.
//! 5. **Invalid offset.** There are no offsets in this format — every array
//!    position is derived from the three counts and the fixed strides. The
//!    one index-like field, `action_point_index`, is not dereferenced here;
//!    it is carried through and validated by whoever owns the skeleton.

use eden_core::{Cursor, CursorError};

/// Byte stride of one cloud record.
pub const CLOUD_STRIDE: usize = 0x58;

/// Byte stride of one emitter record.
pub const EMITTER_STRIDE: usize = 0x50;

/// Bytes one obstacle costs across the three parallel arrays: a `0x10`-byte
/// plane, a `4`-byte velocity-loss scalar and a `4`-byte type word.
///
/// There is no single `0x18`-byte obstacle record on disk — the three arrays are
/// separate. `0x18` is only their combined cost, which is what the size equation
/// needs.
pub const OBSTACLE_BYTES: usize = 0x18;

/// `0x0FA0` header offset of the particle table's byte size.
pub const TABLE_SIZE_OFFSET: usize = 0x34;

/// `0x0FA0` header offset of the cloud count; the emitter and obstacle counts
/// follow as the next two `u32`s.
pub const CLOUD_COUNT_OFFSET: usize = 0x38;

/// A `Range2f` as the file stores it: a minimum and a **maximum**.
///
/// The pair is read as min and max, `max < min` is rejected and the runtime
/// range is `{min, width}`; that is
/// `eden_particles::Range2f`, built by `eden_particles::Range2f::from_min_max`.
/// The width is load-bearing: one of exactly zero (`max == min`) **removes a
/// random draw** from the spawn sequence.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Range2f {
    /// The interval's lower bound.
    pub min: f32,
    /// The interval's upper bound. Not a width.
    pub max: f32,
}

impl Range2f {
    /// Whether both halves are exactly zero — the state in which a
    /// spread/speed/velocity-scale term is skipped altogether rather than adding
    /// a zero.
    ///
    /// The comparison is exact on purpose: there is no epsilon, and the
    /// difference is observable rather than cosmetic: an exactly-zero width
    /// **removes a draw from the shared random stream**, while a denormal one
    /// does not.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "the client's guard is an exact compare; an epsilon would change which draws happen"
    )]
    pub fn is_zero(self) -> bool {
        self.min == 0.0 && self.max == 0.0
    }
}

/// The emitter's spawn-volume shape, as the *runtime* emitter shape.
///
/// **The file does not store this enum directly.** The file's `u32` passes
/// through a five-entry table, and that table is not the identity — see
/// [`EmitterShape::from_file`]. The names here describe the geometry each case
/// produces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum EmitterShape {
    /// Runtime `0`. A disc/ring in the plane of the emitter transform's first
    /// two rows: angle uniform on `[0, 2*pi)`, radius drawn from `spread`.
    Disc,
    /// Runtime `1`. A line along the emitter transform's first row, length
    /// drawn from `spread`.
    Axis,
    /// Runtime `2`. A random vertex of a random submodel's geoset, in world
    /// space, perturbed over the hemisphere about that vertex's normal. This
    /// is the one shape that needs live geometry, and the one that
    /// **overwrites** rather than offsets the spawn position.
    ModelVertices,
    /// Runtime `3`. A rectangle with half-extents `(max, min)` of `spread` along
    /// the transform's first two rows respectively — note the asymmetry: this
    /// is not a range, it is two different extents.
    Rectangle,
    /// Runtime `4`. A point drawn by the range's sphere draw,
    /// which is two different distributions depending on whether `spread.min`
    /// is zero. Also the fallback for an unrecognised file value.
    Sphere,
}

impl EmitterShape {
    /// The file-to-runtime remap table: `{0, 1, 2, 4, 3}`.
    ///
    /// A value of 5 or more falls through to `4`.
    ///
    /// **Entries 3 and 4 are swapped.** This is the single easiest thing to
    /// get wrong in the whole format, and it is silent: a model authored with
    /// rectangle emitters renders spheres and vice versa, with no error
    /// anywhere.
    pub const FILE_REMAP: [u8; 5] = [0, 1, 2, 4, 3];

    /// Applies [`Self::FILE_REMAP`] to a raw file value, defaulting to
    /// [`EmitterShape::Sphere`] for anything `>= 5`.
    ///
    /// The default is `4` (sphere), **not** `0`. It differs from the obstacle
    /// table's default, which is `0`; the two are not the same rule.
    #[must_use]
    pub fn from_file(raw: u32) -> Self {
        let runtime = usize::try_from(raw)
            .ok()
            .and_then(|i| Self::FILE_REMAP.get(i).copied())
            .unwrap_or(4);
        match runtime {
            0 => Self::Disc,
            1 => Self::Axis,
            2 => Self::ModelVertices,
            3 => Self::Rectangle,
            _ => Self::Sphere,
        }
    }
}

/// What an obstacle plane does to a particle that crosses it.
///
/// The load-time remap is the identity `{0, 1, 2, 3}`, with everything `>= 4`
/// mapped to `0`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ObstacleKind {
    /// `0` — mirror-reflect the velocity about the plane, **then fall through
    /// into [`ObstacleKind::Slide`]'s damping and re-advance.** Bounce always
    /// also damps.
    Bounce,
    /// `1` — scale the velocity by `1 - velocity_loss` and re-advance by the
    /// unused fraction of the step.
    Slide,
    /// `2` — zero both velocity and acceleration; the particle freezes at the
    /// contact point and still ages out normally.
    Stick,
    /// `3` — kill the particle immediately.
    Kill,
}

impl ObstacleKind {
    /// Applies the load-time remap: `0..=3` map to themselves, everything
    /// else to [`ObstacleKind::Bounce`].
    #[must_use]
    pub fn from_file(raw: u32) -> Self {
        match raw {
            1 => Self::Slide,
            2 => Self::Stick,
            3 => Self::Kill,
            _ => Self::Bounce,
        }
    }
}

/// The flipbook fields of a cloud record, present only when `cell_x != 0`.
///
/// When `cell_x == 0` the other four must be zero, so `cell_x == 0` is the only
/// encoding of "no flipbook". A flipbook also forces the
/// cloud's quad-geometry flag on at setup.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FlipBook {
    /// Sheet columns. Non-zero whenever this struct exists.
    pub cell_x: u32,
    /// Sheet rows.
    pub cell_y: u32,
    /// Index of the first cell used.
    pub start: u32,
    /// How many cells the animation cycles through.
    pub count: u32,
    /// Cells per second. The animation is open-loop off particle age and
    /// wraps with `%`; it does not stop on the last frame.
    pub fps: f32,
}

/// One authored particle cloud, [`CLOUD_STRIDE`] bytes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CloudRecord {
    /// `+0x00` — the cloud's flags. Bit 0 is quad geometry (4 vertices +
    /// 6 indices per particle rather than 3 vertices and no index buffer); bit
    /// 1 selects rotated ground-parallel sprites and forces bit 0 on at
    /// creation. Draw-side only — nothing here affects the simulation.
    pub flags: u32,
    /// `+0x04` — which of the model's transforms composes into this cloud's
    /// emitter matrices. **Negative means "use the model default"**; the test is
    /// `< 0`, not `== -1`.
    pub transform_index: i32,
    /// `+0x08` — index into the *concatenation* of the model's layered
    /// material array and its binary (`.amat`) material array, in that order.
    /// Supplies the blend mode, the sort bucket and the colour ramp.
    pub material_index: u32,
    /// `+0x0c` — id of a cloud scale animation held on the skeleton, matched
    /// by linear search; `0` means none. A non-zero id that matches nothing
    /// is a logged warning, not a failure.
    pub scale_anim_id: u32,
    /// `+0x10` — the sprite's base size, and the amount the cloud's bounding
    /// box is padded by (`base_scale * 1.5`, symmetric). Must be
    /// `>= 0`.
    pub scale: f32,
    /// `+0x14` — not used. Carried verbatim so a round-trip
    /// is possible and so nobody assumes it is zero.
    pub unknown_14: u32,
    /// `+0x18` — the linear velocity-damping coefficient, and **the only
    /// simulation-tuning scalar on a cloud**. Applied as
    /// `a_eff = a - drag * v_old`, with no stability clamp anywhere:
    /// `dt * drag > 2` oscillates and nothing guards it.
    pub drag: f32,
    /// `+0x1c` — behaves as a **force**: multiplied by the particle's
    /// `1/mass` once at spawn.
    pub accel_a: [f32; 3],
    /// `+0x28` — behaves as a plain acceleration (gravity, wind), added
    /// unscaled.
    pub accel_b: [f32; 3],
    /// `+0x34` — the particle lifetime distribution. Note this lives on the
    /// **cloud**, not the emitter: every emitter on a cloud shares it. It
    /// also bounds the emitter catch-up loop.
    pub lifetime: Range2f,
    /// `+0x3c`..`+0x4c` — the flipbook, or `None` when `cell_x == 0`.
    pub flipbook: Option<FlipBook>,
    /// `+0x50` — how many of the flat emitter array belong to this cloud.
    /// Emitters are consumed **sequentially**, so cloud `i` owns the run
    /// starting after every previous cloud's run.
    pub emitter_count: u32,
    /// `+0x54` — how many of the flat obstacle arrays belong to this cloud,
    /// again consumed as a sequential run.
    pub obstacle_count: u32,
}

/// One authored emitter, [`EMITTER_STRIDE`] bytes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EmitterRecord {
    /// `+0x00`..`+0x10` — the emitter's own action point in a composite:
    /// `u32` owning transform, then a three-float local position.
    /// A composite gets one action point per part-file emitter from these words,
    /// and the cloud's `+0x10` is rewritten to it. A model of one file does not
    /// read them. Decoded by
    /// `eden_client::agent_model::clouds::EmitterAnchor`.
    pub unknown_00: [u8; 16],
    /// `+0x10` — **the attachment**: which skeleton action point supplies
    /// this emitter's world transform every frame. Also the load-time sort
    /// key, truncated to a byte to sort — see
    /// [`EmitterOrder`].
    pub action_point_index: u32,
    /// `+0x14`, after [`EmitterShape::from_file`].
    pub shape: EmitterShape,
    /// `+0x14` exactly as stored, before the remap. Kept because the remap is
    /// lossy for values `>= 5` and because a re-export must write this back.
    pub raw_shape: u32,
    /// `+0x18` — seconds between spawns. Must be positive.
    pub period: f32,
    /// `+0x1c` — the shape's extent, **and** the magnitude of the vector
    /// `speed` multiplies. A zero spread therefore silently nullifies
    /// `speed`: a point emitter with a speed is not expressible.
    pub spread: Range2f,
    /// `+0x24` — a constant velocity added to every particle.
    pub base_velocity: [f32; 3],
    /// `+0x30` — the fraction of the emitter's own interpolated velocity a
    /// new particle inherits.
    pub emitter_velocity_scale: Range2f,
    /// `+0x38` — speed along the (un-normalised) shape offset vector.
    pub speed: Range2f,
    /// `+0x40` — an extra isotropic random velocity, drawn by
    /// The sphere draw.
    pub random_velocity: Range2f,
    /// `+0x48` — particle mass; the reciprocal is what reaches the particle.
    /// The minimum must be positive. This is the last field:
    /// `0x48 + 8 == 0x50`, so the record has no trailing slack.
    pub particle_mass: Range2f,
}

/// One authored obstacle: a plane, what crossing it does, and how much speed
/// crossing it costs.
///
/// Stored on disk as three **parallel arrays**, not as a record; this struct
/// is the join. Obstacles are static in the cloud's frame and are installed
/// once at creation — nearby geometry is not gathered per frame, and the map's
/// collision data is not queried. Planes are the only primitive.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ObstacleRecord {
    /// The plane normal. The allowed side is where `dot(n, p) + d > 0`.
    pub normal: [f32; 3],
    /// The plane constant: the plane is `dot(n, x) + d == 0`.
    pub d: f32,
    /// What crossing does, after the load-time remap.
    pub kind: ObstacleKind,
    /// Exactly as stored, before the remap.
    pub raw_kind: u32,
    /// Fraction of speed removed on contact: `v -= loss * v`. `0` is
    /// lossless, `1` stops the particle dead.
    pub velocity_loss: f32,
}

/// Where one emitter ended up after the load-time sort: which cloud owns it,
/// and its slot within that cloud.
///
/// Both are `u8`, `emitter_count` of each. That is a real limit on the format,
/// not a storage choice: a model with more than 256 clouds cannot express its
/// emitter-to-cloud mapping, and the sort key itself is the action-point
/// index **truncated to a byte**.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EmitterOrder {
    /// Index into [`ParticleClouds::clouds`].
    pub cloud: u8,
    /// The emitter's index *within* its cloud, assigned in sorted order —
    /// this is what the cloud emitter-transform set addresses each frame.
    pub slot: u8,
}

/// A model's complete authored particle data, after the two
/// load-time transformations.
///
/// [`Self::emitters`] is in **sorted** order (see [`Self::parse`]), which is
/// the order every runtime consumer assumes; [`Self::emitter_order`] is
/// parallel to it.
#[derive(Clone, PartialEq, Debug)]
pub struct ParticleClouds {
    /// One entry per cloud, in file order.
    pub clouds: Vec<CloudRecord>,
    /// One entry per emitter, **sorted by action-point index byte**.
    pub emitters: Vec<EmitterRecord>,
    /// Parallel to [`Self::emitters`]: the cloud/slot each one belongs to.
    pub emitter_order: Vec<EmitterOrder>,
    /// One entry per obstacle, in file order. Cloud `i` owns the run of
    /// `clouds[i].obstacle_count` entries starting after every previous
    /// cloud's run.
    pub obstacles: Vec<ObstacleRecord>,
}

impl ParticleClouds {
    /// The particle table of a whole `0x0FA0` geometry chunk: its last
    /// `hdr[0x34]` bytes, the chunk's last section, which the walk
    /// must end on exactly.
    ///
    /// # Errors
    ///
    /// [`ParticleCloudsError::Cursor`] when the header is short or the size
    /// exceeds the chunk; otherwise as [`Self::parse`].
    pub fn of_geometry_chunk(chunk: &[u8]) -> Result<Self, ParticleCloudsError> {
        let size = Cursor::new(chunk).at(TABLE_SIZE_OFFSET)?.u32_le()?;
        let mut counts = Cursor::new(chunk).at(CLOUD_COUNT_OFFSET)?;
        let (clouds, emitters, obstacles) = (counts.u32_le()?, counts.u32_le()?, counts.u32_le()?);
        let len = usize::try_from(size).unwrap_or(usize::MAX);
        // A size past the chunk leaves `start` at 0 and the window refuses it.
        let start = chunk.len().saturating_sub(len);
        let table = Cursor::new(chunk).window(start, len)?.take(len)?;
        Self::parse(table, clouds, emitters, obstacles)
    }

    /// Parses the particle-cloud sub-table.
    ///
    /// `bytes` is the sub-table's payload; the three counts come from the
    /// enclosing geometry header.
    ///
    /// # The size equation is the format's own integrity check
    ///
    /// The obstacle *type* array must end exactly at the payload's end:
    ///
    /// ```text
    /// cloud_count*0x58 + emitter_count*0x50 + obstacle_count*0x18 == bytes.len()
    /// ```
    ///
    /// Because there is no offset table and no padding, an error in *any*
    /// count or stride makes this fail. Checking it first is what makes
    /// question 2 above answerable with "no amplification": the counts are
    /// not trusted until the bytes exist to back them.
    ///
    /// # Emitter ordering
    ///
    /// Emitters are sorted by `action_point_index as u8`, a byte. This module
    /// sorts **stably**. Two emitters sharing an action point read the same
    /// transform, but their order does decide the order their spawn draws hit
    /// the shared random stream.
    ///
    /// # Errors
    ///
    /// - [`ParticleCloudsError::SizeMismatch`] if the equation above does not
    ///   hold exactly.
    /// - [`ParticleCloudsError::NoClouds`] / [`ParticleCloudsError::NoEmitters`]
    ///   if a non-empty payload declares zero of either.
    /// - [`ParticleCloudsError::TooManyClouds`] if `cloud_count > 256`, which
    ///   the `u8` emitter-to-cloud map cannot address.
    /// - [`ParticleCloudsError::EmitterCountMismatch`] if the per-cloud
    ///   emitter counts do not sum to `emitter_count`. Rejecting an over-claim
    ///   is deliberate, matching the container parser's stance on leniency.
    /// - [`ParticleCloudsError::Cursor`] on any short read (unreachable once
    ///   the size equation holds, but not assumed away).
    pub fn parse(
        bytes: &[u8],
        cloud_count: u32,
        emitter_count: u32,
        obstacle_count: u32,
    ) -> Result<Self, ParticleCloudsError> {
        // `size == 0` short-circuits to success before the counts are looked at,
        // so a model can declare counts and still carry no
        // payload. Mirror that rather than reporting a size mismatch.
        if bytes.is_empty() {
            return Ok(Self {
                clouds: Vec::new(),
                emitters: Vec::new(),
                emitter_order: Vec::new(),
                obstacles: Vec::new(),
            });
        }
        if cloud_count == 0 {
            return Err(ParticleCloudsError::NoClouds);
        }
        if emitter_count == 0 {
            return Err(ParticleCloudsError::NoEmitters);
        }
        if cloud_count > 256 {
            return Err(ParticleCloudsError::TooManyClouds { cloud_count });
        }

        let clouds_len = usize::try_from(cloud_count).unwrap_or(usize::MAX);
        let emitters_len = usize::try_from(emitter_count).unwrap_or(usize::MAX);
        let obstacles_len = usize::try_from(obstacle_count).unwrap_or(usize::MAX);

        // The size equation, in checked arithmetic: any overflow is itself a
        // mismatch, since the real answer cannot exceed `bytes.len()`.
        let expected = clouds_len
            .checked_mul(CLOUD_STRIDE)
            .and_then(|n| n.checked_add(emitters_len.checked_mul(EMITTER_STRIDE)?))
            .and_then(|n| n.checked_add(obstacles_len.checked_mul(OBSTACLE_BYTES)?));
        if expected != Some(bytes.len()) {
            return Err(ParticleCloudsError::SizeMismatch {
                expected: expected.and_then(|n| u32::try_from(n).ok()),
                actual: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
            });
        }

        let mut cursor = Cursor::new(bytes);
        // Redundant now that the equation holds, and deliberately kept: it is
        // the check that makes the allocation bound structural rather than a
        // consequence of arithmetic done four lines earlier.
        cursor.bounded_count(clouds_len, CLOUD_STRIDE)?;
        let mut clouds = Vec::with_capacity(clouds_len);
        for _ in 0..clouds_len {
            clouds.push(parse_cloud(&mut cursor)?);
        }

        cursor.bounded_count(emitters_len, EMITTER_STRIDE)?;
        let mut emitters = Vec::with_capacity(emitters_len);
        for _ in 0..emitters_len {
            emitters.push(parse_emitter(&mut cursor)?);
        }

        cursor.bounded_count(obstacles_len, OBSTACLE_BYTES)?;
        let mut obstacles = Vec::with_capacity(obstacles_len);
        for _ in 0..obstacles_len {
            let normal = [cursor.f32_le()?, cursor.f32_le()?, cursor.f32_le()?];
            let d = cursor.f32_le()?;
            obstacles.push(ObstacleRecord {
                normal,
                d,
                kind: ObstacleKind::Bounce,
                raw_kind: 0,
                velocity_loss: 0.0,
            });
        }
        for obstacle in &mut obstacles {
            obstacle.velocity_loss = cursor.f32_le()?;
        }
        for obstacle in &mut obstacles {
            let raw = cursor.u32_le()?;
            obstacle.raw_kind = raw;
            obstacle.kind = ObstacleKind::from_file(raw);
        }

        let order = sort_emitters(&clouds, &mut emitters)?;
        Ok(Self {
            clouds,
            emitters,
            emitter_order: order,
            obstacles,
        })
    }

    /// The obstacle run belonging to cloud `index`, or `None` if the index is
    /// out of range or the run would leave the array.
    ///
    /// Obstacles are addressed by a running base: cloud `i` starts where
    /// cloud `i-1` ended.
    #[must_use]
    pub fn obstacles_for(&self, index: usize) -> Option<&[ObstacleRecord]> {
        let mut base: usize = 0;
        for (i, cloud) in self.clouds.iter().enumerate() {
            let count = usize::try_from(cloud.obstacle_count).ok()?;
            if i == index {
                let end = base.checked_add(count)?;
                return self.obstacles.get(base..end);
            }
            base = base.checked_add(count)?;
        }
        None
    }
}

/// The claim-and-sort pass: walk the clouds in
/// order, claim each one's run of emitters, tag every emitter with its cloud,
/// sort the whole array by the action-point index **byte**, then number the
/// slots within each cloud in the sorted order.
fn sort_emitters(
    clouds: &[CloudRecord],
    emitters: &mut [EmitterRecord],
) -> Result<Vec<EmitterOrder>, ParticleCloudsError> {
    let mut cloud_of = Vec::with_capacity(emitters.len());
    for (index, cloud) in clouds.iter().enumerate() {
        let count = usize::try_from(cloud.emitter_count).unwrap_or(usize::MAX);
        // `index < 256` holds: `parse` rejected `cloud_count > 256` above.
        let tag = u8::try_from(index).unwrap_or(u8::MAX);
        for _ in 0..count {
            if cloud_of.len() == emitters.len() {
                return Err(ParticleCloudsError::EmitterCountMismatch {
                    declared: u32::try_from(emitters.len()).unwrap_or(u32::MAX),
                    claimed: u32::try_from(cloud_of.len().saturating_add(1)).unwrap_or(u32::MAX),
                });
            }
            cloud_of.push(tag);
        }
    }
    if cloud_of.len() != emitters.len() {
        return Err(ParticleCloudsError::EmitterCountMismatch {
            declared: u32::try_from(emitters.len()).unwrap_or(u32::MAX),
            claimed: u32::try_from(cloud_of.len()).unwrap_or(u32::MAX),
        });
    }

    // One pass of (record, cloud) pairs, sorted on the low byte of the
    // action-point index only.
    let mut pairs: Vec<(EmitterRecord, u8)> = emitters
        .iter()
        .copied()
        .zip(cloud_of.iter().copied())
        .collect();
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the client's sort key IS the truncated byte; see EmitterOrder"
    )]
    pairs.sort_by_key(|(emitter, _)| emitter.action_point_index as u8);

    let mut next_slot = [0_u8; 256];
    let mut order = Vec::with_capacity(pairs.len());
    for (slot, (record, cloud)) in pairs.into_iter().enumerate() {
        // `slot` indexes `emitters`, whose length equals `pairs`' length.
        if let Some(dst) = emitters.get_mut(slot) {
            *dst = record;
        }
        let within = next_slot.get(usize::from(cloud)).copied().unwrap_or(0);
        if let Some(counter) = next_slot.get_mut(usize::from(cloud)) {
            *counter = counter.wrapping_add(1);
        }
        order.push(EmitterOrder {
            cloud,
            slot: within,
        });
    }
    Ok(order)
}

fn parse_cloud(cursor: &mut Cursor<'_>) -> Result<CloudRecord, CursorError> {
    let flags = cursor.u32_le()?;
    let transform_index = cursor.i32_le()?;
    let material_index = cursor.u32_le()?;
    let scale_anim_id = cursor.u32_le()?;
    let scale = cursor.f32_le()?;
    let unknown_14 = cursor.u32_le()?;
    let drag = cursor.f32_le()?;
    let accel_a = [cursor.f32_le()?, cursor.f32_le()?, cursor.f32_le()?];
    let accel_b = [cursor.f32_le()?, cursor.f32_le()?, cursor.f32_le()?];
    let lifetime = Range2f {
        min: cursor.f32_le()?,
        max: cursor.f32_le()?,
    };
    let cell_x = cursor.u32_le()?;
    let cell_y = cursor.u32_le()?;
    let start = cursor.u32_le()?;
    let count = cursor.u32_le()?;
    let fps = cursor.f32_le()?;
    let emitter_count = cursor.u32_le()?;
    let obstacle_count = cursor.u32_le()?;
    Ok(CloudRecord {
        flags,
        transform_index,
        material_index,
        scale_anim_id,
        scale,
        unknown_14,
        drag,
        accel_a,
        accel_b,
        lifetime,
        // `cell_x == 0` is the sole "no flipbook" encoding; the other four must
        // be zero in that case rather than ignored.
        flipbook: (cell_x != 0).then_some(FlipBook {
            cell_x,
            cell_y,
            start,
            count,
            fps,
        }),
        emitter_count,
        obstacle_count,
    })
}

fn parse_emitter(cursor: &mut Cursor<'_>) -> Result<EmitterRecord, CursorError> {
    let unknown_00 = cursor.array::<16>()?;
    let action_point_index = cursor.u32_le()?;
    let raw_shape = cursor.u32_le()?;
    let period = cursor.f32_le()?;
    let spread = Range2f {
        min: cursor.f32_le()?,
        max: cursor.f32_le()?,
    };
    let base_velocity = [cursor.f32_le()?, cursor.f32_le()?, cursor.f32_le()?];
    let emitter_velocity_scale = Range2f {
        min: cursor.f32_le()?,
        max: cursor.f32_le()?,
    };
    let speed = Range2f {
        min: cursor.f32_le()?,
        max: cursor.f32_le()?,
    };
    let random_velocity = Range2f {
        min: cursor.f32_le()?,
        max: cursor.f32_le()?,
    };
    let particle_mass = Range2f {
        min: cursor.f32_le()?,
        max: cursor.f32_le()?,
    };
    Ok(EmitterRecord {
        unknown_00,
        action_point_index,
        shape: EmitterShape::from_file(raw_shape),
        raw_shape,
        period,
        spread,
        base_velocity,
        emitter_velocity_scale,
        speed,
        random_velocity,
        particle_mass,
    })
}

/// Why [`ParticleClouds::parse`] failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ParticleCloudsError {
    /// The payload length does not equal
    /// `clouds*0x58 + emitters*0x50 + obstacles*0x18`. `expected` is `None`
    /// when the counts overflow `usize`, which is itself a mismatch.
    #[error("particle table size mismatch: expected {expected:?} bytes, have {actual}")]
    SizeMismatch {
        /// What the three counts imply, if it is representable.
        expected: Option<u32>,
        /// What the payload actually is.
        actual: u32,
    },
    /// A non-empty payload declared zero clouds.
    #[error("particle table has bytes but declares zero clouds")]
    NoClouds,
    /// A non-empty payload declared zero emitters.
    #[error("particle table has bytes but declares zero emitters")]
    NoEmitters,
    /// More clouds than the `u8` emitter-to-cloud map can address.
    #[error("particle table declares {cloud_count} clouds; the format's u8 map allows 256")]
    TooManyClouds {
        /// The declared cloud count.
        cloud_count: u32,
    },
    /// The per-cloud emitter counts do not sum to the declared total.
    #[error("per-cloud emitter counts claim {claimed}, header declares {declared}")]
    EmitterCountMismatch {
        /// The header's `emitter_count`.
        declared: u32,
        /// What the per-cloud counts add up to.
        claimed: u32,
    },
    /// A field read ran off the end of the payload.
    #[error(transparent)]
    Cursor(#[from] CursorError),
}

#[cfg(test)]
// Every float below is an exact binary fraction written into a fixture and
// read straight back out. An exact compare is precisely the assertion being
// made -- that the parser moved the bytes to the right field -- so a
// tolerance would weaken it rather than make it robust.
#[allow(clippy::float_cmp)]
mod tests {
    use super::{
        CLOUD_STRIDE, EMITTER_STRIDE, EmitterShape, ObstacleKind, ParticleClouds,
        ParticleCloudsError, Range2f,
    };
    use eden_particles::MsvcRand;

    /// Builds one cloud record with the given emitter and obstacle counts,
    /// leaving every other field at a recognisable value.
    fn cloud_bytes(emitter_count: u32, obstacle_count: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&1_u32.to_le_bytes()); // +0x00 flags
        b.extend_from_slice(&(-1_i32).to_le_bytes()); // +0x04 transform_index
        b.extend_from_slice(&7_u32.to_le_bytes()); // +0x08 material_index
        b.extend_from_slice(&0_u32.to_le_bytes()); // +0x0c scale_anim_id
        b.extend_from_slice(&2.5_f32.to_le_bytes()); // +0x10 scale
        b.extend_from_slice(&0xDEAD_BEEF_u32.to_le_bytes()); // +0x14 unknown
        b.extend_from_slice(&0.25_f32.to_le_bytes()); // +0x18 drag
        for v in [1.0_f32, 2.0, 3.0] {
            b.extend_from_slice(&v.to_le_bytes()); // +0x1c accel_a
        }
        for v in [4.0_f32, 5.0, 6.0] {
            b.extend_from_slice(&v.to_le_bytes()); // +0x28 accel_b
        }
        b.extend_from_slice(&1.5_f32.to_le_bytes()); // +0x34 lifetime.min
        b.extend_from_slice(&2.0_f32.to_le_bytes()); // +0x38 lifetime.max
        for v in [0_u32, 0, 0, 0] {
            b.extend_from_slice(&v.to_le_bytes()); // +0x3c..+0x48 flipbook
        }
        b.extend_from_slice(&0.0_f32.to_le_bytes()); // +0x4c flipbook fps
        b.extend_from_slice(&emitter_count.to_le_bytes()); // +0x50
        b.extend_from_slice(&obstacle_count.to_le_bytes()); // +0x54
        assert_eq!(b.len(), CLOUD_STRIDE, "cloud record must be 0x58 bytes");
        b
    }

    /// Builds one emitter record bound to `action_point` with `raw_shape`.
    fn emitter_bytes(action_point: u32, raw_shape: u32) -> Vec<u8> {
        let mut b = vec![0_u8; 16]; // +0x00 unknown
        b.extend_from_slice(&action_point.to_le_bytes()); // +0x10
        b.extend_from_slice(&raw_shape.to_le_bytes()); // +0x14
        b.extend_from_slice(&0.03_f32.to_le_bytes()); // +0x18 period
        for v in [1.0_f32, 2.0] {
            b.extend_from_slice(&v.to_le_bytes()); // +0x1c spread
        }
        for v in [0.0_f32, 0.0, -1.0] {
            b.extend_from_slice(&v.to_le_bytes()); // +0x24 base_velocity
        }
        for _ in 0..8 {
            b.extend_from_slice(&0.0_f32.to_le_bytes()); // +0x30..+0x50 ranges
        }
        assert_eq!(b.len(), EMITTER_STRIDE, "emitter record must be 0x50 bytes");
        b
    }

    /// Builds the three obstacle arrays for `kinds.len()` obstacles.
    fn obstacle_bytes(kinds: &[u32]) -> Vec<u8> {
        let mut b = Vec::new();
        for (i, _) in kinds.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "tiny test indices")]
            let n = i as f32;
            for v in [0.0_f32, 0.0, 1.0, n] {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
        for (i, _) in kinds.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "tiny test indices")]
            let loss = i as f32 * 0.5;
            b.extend_from_slice(&loss.to_le_bytes());
        }
        for kind in kinds {
            b.extend_from_slice(&kind.to_le_bytes());
        }
        b
    }

    #[test]
    fn the_file_to_runtime_shape_remap_is_not_the_identity() {
        // The remap is `{0,1,2,4,3}`. If this assertion is ever "fixed" to the
        // identity, every rectangle emitter in the game becomes a sphere and
        // vice versa, silently.
        assert_eq!(EmitterShape::FILE_REMAP, [0, 1, 2, 4, 3]);
        assert_eq!(EmitterShape::from_file(0), EmitterShape::Disc);
        assert_eq!(EmitterShape::from_file(1), EmitterShape::Axis);
        assert_eq!(EmitterShape::from_file(2), EmitterShape::ModelVertices);
        assert_eq!(
            EmitterShape::from_file(3),
            EmitterShape::Sphere,
            "file 3 maps to runtime 4"
        );
        assert_eq!(
            EmitterShape::from_file(4),
            EmitterShape::Rectangle,
            "file 4 maps to runtime 3"
        );
        // Out of range falls back to 4 (sphere), NOT 0.
        assert_eq!(EmitterShape::from_file(5), EmitterShape::Sphere);
        assert_eq!(EmitterShape::from_file(u32::MAX), EmitterShape::Sphere);
    }

    #[test]
    fn obstacle_kind_remap_is_the_identity_with_a_zero_default() {
        assert_eq!(ObstacleKind::from_file(0), ObstacleKind::Bounce);
        assert_eq!(ObstacleKind::from_file(1), ObstacleKind::Slide);
        assert_eq!(ObstacleKind::from_file(2), ObstacleKind::Stick);
        assert_eq!(ObstacleKind::from_file(3), ObstacleKind::Kill);
        assert_eq!(ObstacleKind::from_file(4), ObstacleKind::Bounce);
        assert_eq!(ObstacleKind::from_file(u32::MAX), ObstacleKind::Bounce);
    }

    #[test]
    fn empty_payload_is_a_model_with_no_particles() {
        let parsed = ParticleClouds::parse(&[], 3, 4, 5).unwrap();
        assert_eq!(parsed.clouds, []);
        assert_eq!(parsed.emitters, []);
        assert_eq!(parsed.obstacles, []);
    }

    #[test]
    fn one_cloud_one_emitter_round_trips_every_field() {
        let mut buf = cloud_bytes(1, 0);
        buf.extend(emitter_bytes(9, 4));
        let parsed = ParticleClouds::parse(&buf, 1, 1, 0).unwrap();

        let cloud = parsed.clouds.first().copied().unwrap();
        assert_eq!(cloud.flags, 1);
        assert_eq!(cloud.transform_index, -1);
        assert_eq!(cloud.material_index, 7);
        assert_eq!(cloud.scale, 2.5);
        assert_eq!(cloud.unknown_14, 0xDEAD_BEEF);
        assert_eq!(cloud.drag, 0.25);
        assert_eq!(cloud.accel_a, [1.0, 2.0, 3.0]);
        assert_eq!(cloud.accel_b, [4.0, 5.0, 6.0]);
        assert_eq!(cloud.lifetime, Range2f { min: 1.5, max: 2.0 });
        assert!(cloud.flipbook.is_none(), "cell_x == 0 means no flipbook");
        assert_eq!(cloud.emitter_count, 1);

        let emitter = parsed.emitters.first().copied().unwrap();
        assert_eq!(emitter.action_point_index, 9);
        assert_eq!(emitter.raw_shape, 4);
        assert_eq!(emitter.shape, EmitterShape::Rectangle);
        assert_eq!(emitter.period, 0.03);
        assert_eq!(emitter.spread, Range2f { min: 1.0, max: 2.0 });
        assert_eq!(emitter.base_velocity, [0.0, 0.0, -1.0]);

        let order = parsed.emitter_order.first().copied().unwrap();
        assert_eq!(order.cloud, 0);
        assert_eq!(order.slot, 0);
    }

    #[test]
    fn flipbook_appears_only_when_cell_x_is_nonzero() {
        let mut buf = cloud_bytes(1, 0);
        // Overwrite +0x3c..+0x4c with a real flipbook.
        buf.splice(
            0x3C..0x50,
            [4_u32, 2, 1, 8]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .chain(12.0_f32.to_le_bytes()),
        );
        buf.extend(emitter_bytes(0, 0));
        let parsed = ParticleClouds::parse(&buf, 1, 1, 0).unwrap();
        let fb = parsed.clouds.first().unwrap().flipbook.unwrap();
        assert_eq!(fb.cell_x, 4);
        assert_eq!(fb.cell_y, 2);
        assert_eq!(fb.start, 1);
        assert_eq!(fb.count, 8);
        assert_eq!(fb.fps, 12.0);
    }

    #[test]
    fn emitters_are_sorted_by_action_point_and_slots_are_numbered_per_cloud() {
        // Two clouds; cloud 0 owns the first two emitters, cloud 1 the last.
        // Authored action points are 20, 5, 10 -- so the sort has to move
        // them, and the cloud tags must travel with the records.
        let mut buf = cloud_bytes(2, 0);
        buf.extend(cloud_bytes(1, 0));
        buf.extend(emitter_bytes(20, 0));
        buf.extend(emitter_bytes(5, 1));
        buf.extend(emitter_bytes(10, 2));
        let parsed = ParticleClouds::parse(&buf, 2, 3, 0).unwrap();

        let points: Vec<u32> = parsed
            .emitters
            .iter()
            .map(|e| e.action_point_index)
            .collect();
        assert_eq!(points, vec![5, 10, 20], "sorted by action-point index");

        let clouds: Vec<u8> = parsed.emitter_order.iter().map(|o| o.cloud).collect();
        assert_eq!(clouds, vec![0, 1, 0], "cloud tags travel with the records");

        let slots: Vec<u8> = parsed.emitter_order.iter().map(|o| o.slot).collect();
        // Cloud 0's two emitters get slots 0 and 1 in *sorted* order; cloud
        // 1's single emitter gets slot 0.
        assert_eq!(slots, vec![0, 0, 1]);
    }

    #[test]
    fn the_sort_key_is_the_low_byte_of_the_action_point_index() {
        // The sort key is a `u8`. 256 and 0 therefore tie, and 257
        // sorts below 2. Reproduce it: a "correct" full-width sort would order
        // these differently.
        let mut buf = cloud_bytes(2, 0);
        buf.extend(emitter_bytes(257, 0));
        buf.extend(emitter_bytes(2, 0));
        let parsed = ParticleClouds::parse(&buf, 1, 2, 0).unwrap();
        let points: Vec<u32> = parsed
            .emitters
            .iter()
            .map(|e| e.action_point_index)
            .collect();
        assert_eq!(points, vec![257, 2], "257 & 0xff == 1, which sorts below 2");
    }

    #[test]
    fn obstacles_parse_from_three_parallel_arrays() {
        let mut buf = cloud_bytes(1, 2);
        buf.extend(emitter_bytes(0, 0));
        buf.extend(obstacle_bytes(&[3, 1]));
        let parsed = ParticleClouds::parse(&buf, 1, 1, 2).unwrap();
        assert_eq!(parsed.obstacles.len(), 2);
        let first = parsed.obstacles.first().copied().unwrap();
        assert_eq!(first.normal, [0.0, 0.0, 1.0]);
        assert_eq!(first.d, 0.0);
        assert_eq!(first.velocity_loss, 0.0);
        assert_eq!(first.kind, ObstacleKind::Kill);
        let second = parsed.obstacles.get(1).copied().unwrap();
        assert_eq!(second.d, 1.0);
        assert_eq!(second.velocity_loss, 0.5);
        assert_eq!(second.kind, ObstacleKind::Slide);
        assert_eq!(parsed.obstacles_for(0).unwrap().len(), 2);
        assert!(parsed.obstacles_for(1).is_none());
    }

    #[test]
    fn one_byte_too_many_is_a_size_mismatch_not_a_partial_parse() {
        let mut buf = cloud_bytes(1, 0);
        buf.extend(emitter_bytes(0, 0));
        buf.push(0);
        let err = ParticleClouds::parse(&buf, 1, 1, 0).unwrap_err();
        assert!(matches!(err, ParticleCloudsError::SizeMismatch { .. }));
    }

    #[test]
    fn one_byte_too_few_is_a_size_mismatch() {
        let mut buf = cloud_bytes(1, 0);
        buf.extend(emitter_bytes(0, 0));
        buf.pop();
        let err = ParticleClouds::parse(&buf, 1, 1, 0).unwrap_err();
        assert!(matches!(err, ParticleCloudsError::SizeMismatch { .. }));
    }

    #[test]
    fn a_huge_cloud_count_cannot_induce_an_allocation() {
        // The whole point of the up-front checks: no count reaches a
        // `Vec::with_capacity` until the bytes exist to back it. A huge cloud
        // count is stopped by the format's own u8 map limit...
        let err = ParticleClouds::parse(&[0_u8; 8], u32::MAX, u32::MAX, u32::MAX).unwrap_err();
        assert!(matches!(err, ParticleCloudsError::TooManyClouds { .. }));
        // ...and the two counts that have no such cap are stopped by the
        // size equation, which is checked before any allocation.
        let err = ParticleClouds::parse(&[0_u8; 8], 1, u32::MAX, 0).unwrap_err();
        assert!(matches!(err, ParticleCloudsError::SizeMismatch { .. }));
        let err = ParticleClouds::parse(&[0_u8; 8], 1, 1, u32::MAX).unwrap_err();
        assert!(matches!(err, ParticleCloudsError::SizeMismatch { .. }));
    }

    #[test]
    fn zero_clouds_or_zero_emitters_with_bytes_is_rejected() {
        let buf = cloud_bytes(1, 0);
        assert!(matches!(
            ParticleClouds::parse(&buf, 0, 1, 0).unwrap_err(),
            ParticleCloudsError::NoClouds
        ));
        assert!(matches!(
            ParticleClouds::parse(&buf, 1, 0, 0).unwrap_err(),
            ParticleCloudsError::NoEmitters
        ));
    }

    #[test]
    fn per_cloud_emitter_counts_must_sum_to_the_header_count() {
        // Declares two emitters but the single cloud claims only one.
        let mut buf = cloud_bytes(1, 0);
        buf.extend(emitter_bytes(0, 0));
        buf.extend(emitter_bytes(1, 0));
        let err = ParticleClouds::parse(&buf, 1, 2, 0).unwrap_err();
        assert!(matches!(
            err,
            ParticleCloudsError::EmitterCountMismatch {
                declared: 2,
                claimed: 1
            }
        ));

        // ...and over-claiming is caught too.
        let mut buf = cloud_bytes(5, 0);
        buf.extend(emitter_bytes(0, 0));
        let err = ParticleClouds::parse(&buf, 1, 1, 0).unwrap_err();
        assert!(matches!(
            err,
            ParticleCloudsError::EmitterCountMismatch { declared: 1, .. }
        ));
    }

    #[test]
    fn more_than_256_clouds_cannot_be_addressed_by_the_formats_u8_map() {
        let buf = vec![0_u8; 257 * CLOUD_STRIDE + EMITTER_STRIDE];
        let err = ParticleClouds::parse(&buf, 257, 1, 0).unwrap_err();
        assert!(matches!(
            err,
            ParticleCloudsError::TooManyClouds { cloud_count: 257 }
        ));
    }

    #[test]
    fn range2f_is_the_files_min_and_max_not_a_width() {
        // The record's pair is `[0] = min, [1] = max`; the runtime range stores
        // `max - min`.
        // `{1.5, 2.0}`: width 0.5, so width, max and min all differ and
        // `max != 2 * min`; reading the pair as a width would draw up to 3.5.
        let mut buf = cloud_bytes(1, 0);
        buf.extend(emitter_bytes(0, 0));
        let parsed = ParticleClouds::parse(&buf, 1, 1, 0).unwrap();
        let lifetime = parsed.clouds[0].lifetime;
        assert_eq!(lifetime, Range2f { min: 1.5, max: 2.0 });

        let runtime = eden_particles::Range2f::from_min_max(lifetime.min, lifetime.max);
        let state_drawing = |target: u32| {
            (0..=u32::MAX)
                .find(|&s| MsvcRand::new(s).next() == target)
                .unwrap()
        };
        assert_eq!(MsvcRand::new(state_drawing(0)).draw(runtime), 1.5);
        assert_eq!(
            MsvcRand::new(state_drawing(MsvcRand::MAX)).draw(runtime),
            2.0,
            "the longest draw is the file's max"
        );
        assert!(!lifetime.is_zero());
        assert!(Range2f::default().is_zero());
    }

    mod properties {
        use super::super::{CLOUD_STRIDE, EMITTER_STRIDE, OBSTACLE_BYTES, ParticleClouds};

        quickcheck::quickcheck! {
            /// No byte sequence and no combination of counts makes `parse`
            /// panic -- including counts that overflow every intermediate.
            fn qc_parse_never_panics(bytes: Vec<u8>, c: u32, e: u32, o: u32) -> bool {
                let _ = ParticleClouds::parse(&bytes, c, e, o);
                true
            }

            /// A successful parse produces exactly the declared counts, and
            /// they are always backed by real bytes.
            fn qc_success_implies_exact_counts(clouds: u8, emitters: u8, obstacles: u8) -> bool {
                let clouds = (u32::from(clouds) % 4).saturating_add(1);
                let emitters = (u32::from(emitters) % 8).saturating_add(1);
                let obstacles = u32::from(obstacles) % 4;
                let cl = clouds as usize;
                let em = emitters as usize;
                let ob = obstacles as usize;
                let bytes = cl.saturating_mul(CLOUD_STRIDE)
                    .saturating_add(em.saturating_mul(EMITTER_STRIDE))
                    .saturating_add(ob.saturating_mul(OBSTACLE_BYTES));
                let mut buf = vec![0_u8; bytes];
                // Give the first cloud every emitter so the sum check passes.
                buf[0x50..0x54].copy_from_slice(&emitters.to_le_bytes());
                buf[0x54..0x58].copy_from_slice(&obstacles.to_le_bytes());
                match ParticleClouds::parse(&buf, clouds, emitters, obstacles) {
                    Ok(p) => {
                        p.clouds.len() == cl
                            && p.emitters.len() == em
                            && p.emitter_order.len() == em
                            && p.obstacles.len() == ob
                    }
                    // Multi-cloud cases legitimately fail the sum check,
                    // since only cloud 0 claims emitters.
                    Err(_) => clouds > 1,
                }
            }
        }
    }
}
