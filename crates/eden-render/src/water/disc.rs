//! The map environment's own geometry: the water surface.
//!
//! A game map's water is **real geometry, not a screen-space effect**,
//! and it is not authored: it is one disc, made at load and never deformed.
//! This module reproduces that disc as
//! [`MeshDesc`] descriptors and vertex/index byte blocks — the same door
//! [`crate::terrain`] uses, so water enters the renderer through
//! [`MeshPass::upload_mesh`](crate::MeshPass::upload_mesh) and
//! [`Scene::load`](crate::Scene::load) and adds no second one.
//!
//! # What crosses into this module, and what deliberately does not
//!
//! `crates/eden-assets/src/map/sky.rs` decodes the authored parameters into a
//! `WaterRecord`. **Its types do not appear here.** The crate
//! boundary rules let this crate name `eden-assets` only for the declared seam set
//! (`TextureDesc`, `TextureFormat`, `MeshDesc`), and a
//! parser output type is never admissible. So the inputs are scalars: a radius,
//! a [`PlanePlacement`], and — for [`WaterBob`] — the two floats the client's
//! own update reads. Nothing in this file is an `eden-assets` type and nothing
//! here forces one into the seam set.
//!
//! # The placement is DATA, and the normal is NOT derivable from it
//!
//! Eden's world space **is** the game's, and no crate re-bases the data.
//! This module therefore does not know that the game's world up is `−Z` or that the
//! disc lies in the XY plane; both arrive as [`PlanePlacement`], the same
//! reason [`crate::terrain::GridPlacement`] takes step vectors.
//!
//! **The normal is a separate field rather than `cross(axis_u, axis_v)`, and
//! that is forced rather than a matter of taste.** The disc's vertices are
//! `(r·cos θ, r·sin θ, 0)` and every normal is `(0, 0, −1)`, which is
//! **minus** the cross product of that parameterisation.
//! Deriving the normal here would point every water
//! vertex at the sea floor, silently, on a mesh whose shape is otherwise
//! correct. `the_stored_normal_is_not_the_parameterisation_cross_product` pins
//! it.
//!
//! # The disc
//!
//! The disc has 385 vertices and 2142 indices. It is
//! built at z 0 with radius [`WATER_DISC_RADIUS`] (33941) and translated to `(0, 0,
//! sea_level)`; the per-frame bob moves only that translation. `28072.0`
//! ([`WATER_PLACEHOLDER_RADIUS`]) is not the drawn radius.

use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;
use eden_math::v3::cross;

/// Rings of vertices, **including the degenerate ring 0**.
///
/// `i` runs `0..=15`.
pub const DISC_RINGS: u32 = 16;

/// Vertices per ring.
pub const DISC_SEGMENTS: u32 = 24;

/// The divisor in the radius law, `r = (i / 15)² · radius`.
///
/// **`15`, not `DISC_RINGS`.** The outermost ring (`i = 15`) therefore sits at
/// exactly `radius`, and the spacing is quadratic — dense at the centre, coarse
/// at the horizon.
pub const DISC_RING_DIVISOR: f32 = 15.0;

/// The divisor in the angle law, `θ = 2π · (j / 23)`.
///
/// **`23`, not `DISC_SEGMENTS`, and this is not an off-by-one.** At `j = 23`
/// the angle is exactly `2π`, so the last vertex of every ring is a **seam
/// duplicate** of the first. That is why a band spans 23 quads rather than 24
/// and needs no wrap-around index.
pub const DISC_SEGMENT_DIVISOR: f32 = 23.0;

/// Vertices in the disc: one centre plus `DISC_RINGS × DISC_SEGMENTS`.
pub const DISC_VERTICES: u32 = 1 + DISC_RINGS * DISC_SEGMENTS;

/// Triangles in the disc: a 24-triangle centre fan plus 15 bands of 23 quads.
pub const DISC_TRIANGLES: u32 = DISC_SEGMENTS + (DISC_RINGS - 1) * 23 * 2;

/// Indices in the disc, `3 × `[`DISC_TRIANGLES`].
pub const DISC_INDICES: u32 = DISC_TRIANGLES * 3;

/// The radius the client draws: **33941** (`f32` bits `0x47049500`).
///
/// **It does not come from the map.** No field of the 57-byte water record
/// reaches it, so this is one constant for every map — which is why
/// [`build_water_disc`] takes a radius rather than reading one.
///
/// # ⚠ 28072 is not the drawn radius
///
/// [`WATER_PLACEHOLDER_RADIUS`] never reaches a drawn disc. **A reader who
/// takes it shrinks every ocean by 17 %.**
pub const WATER_DISC_RADIUS: f32 = 33941.0;

/// A radius that is never drawn: **28072**.
///
/// Kept, and exported, so that it is not mistaken for [`WATER_DISC_RADIUS`]:
/// that would shrink the ocean by 17 %.
pub const WATER_PLACEHOLDER_RADIUS: f32 = 28072.0;

/// Bytes per water vertex: position then normal, three `f32` each.
///
/// Six floats. **There is no UV and no colour** — every water UV comes from the
/// water pass, never from vertex data.
pub const VERTEX_STRIDE: u16 = 24;

/// Byte offset of the position attribute within a water vertex.
pub const POSITION_OFFSET: u16 = 0;

/// Byte offset of the normal attribute within a water vertex.
pub const NORMAL_OFFSET: u16 = 12;

/// Why building a water disc failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EnvironmentMeshError {
    /// The radius is `NaN`, infinite, or not greater than zero.
    ///
    /// A zero radius would collapse all 385 vertices onto one point, which is
    /// a mesh the caller almost certainly did not mean and which no assertion
    /// downstream would question.
    #[error("water disc radius must be finite and positive")]
    RadiusNotPositive,
    /// A [`PlanePlacement`] component is `NaN` or infinite.
    #[error("water plane placement has a non-finite component")]
    PlacementNotFinite,
    /// A [`PlanePlacement`]'s two in-plane axes are parallel or one is zero,
    /// so they span no plane.
    #[error("water plane placement axes are parallel or zero")]
    PlacementDegenerate,
    /// A [`PlanePlacement`]'s normal is the zero vector.
    #[error("water plane placement normal is zero")]
    NormalZero,
}

/// Where a flat disc sits in the world, and which way its surface faces.
///
/// The disc is generated in its own 2-D frame — `(r·cos θ, r·sin θ)` — and this
/// maps that frame into game world space. The game's water is
/// `origin = (0, 0, z)`, `axis_u = (1, 0, 0)`, `axis_v = (0, 1, 0)` and
/// `normal = (0, 0, −1)`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PlanePlacement {
    origin: [f32; 3],
    axis_u: [f32; 3],
    axis_v: [f32; 3],
    normal: [f32; 3],
}

impl PlanePlacement {
    /// Validates a placement.
    ///
    /// `normal` is normalised here, once, so no shader and no per-vertex path
    /// has to — the same treatment [`crate::light`] gives the key light's
    /// stored direction.
    ///
    /// # Errors
    ///
    /// [`EnvironmentMeshError::PlacementNotFinite`] if any component is `NaN`
    /// or infinite, [`EnvironmentMeshError::PlacementDegenerate`] if the two
    /// axes are parallel or either is zero, and
    /// [`EnvironmentMeshError::NormalZero`] if the normal has no direction.
    pub fn new(
        origin: [f32; 3],
        axis_u: [f32; 3],
        axis_v: [f32; 3],
        normal: [f32; 3],
    ) -> Result<Self, EnvironmentMeshError> {
        let finite = origin
            .iter()
            .chain(&axis_u)
            .chain(&axis_v)
            .chain(&normal)
            .all(|v| v.is_finite());
        if !finite {
            return Err(EnvironmentMeshError::PlacementNotFinite);
        }
        if unit(cross(axis_u, axis_v)).is_none() {
            return Err(EnvironmentMeshError::PlacementDegenerate);
        }
        let normal = unit(normal).ok_or(EnvironmentMeshError::NormalZero)?;
        Ok(Self {
            origin,
            axis_u,
            axis_v,
            normal,
        })
    }

    /// The game's own water placement: the XY plane at world `z`, facing `−Z`.
    ///
    /// A convenience for a composition root, and the only place in this module
    /// where an axis is named. It is the caller's fact about the game's world, which
    /// belongs to the composition root rather than on the renderer —
    /// so a caller that wants the boundary kept sharp should build a
    /// [`PlanePlacement::new`] itself and treat this as documentation.
    ///
    /// # Errors
    ///
    /// [`EnvironmentMeshError::PlacementNotFinite`] if `plane_z` is `NaN` or
    /// infinite. The axes are constants and cannot fail the other checks.
    pub fn game_water(plane_z: f32) -> Result<Self, EnvironmentMeshError> {
        Self::new(
            [0.0, 0.0, plane_z],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0],
        )
    }

    /// World position of the disc-frame point `(u, v)`.
    #[must_use]
    pub fn position(&self, u: f32, v: f32) -> [f32; 3] {
        let mut out = [0.0_f32; 3];
        for axis in 0..3 {
            let o = self.origin.get(axis).copied().unwrap_or(0.0);
            let du = self.axis_u.get(axis).copied().unwrap_or(0.0);
            let dv = self.axis_v.get(axis).copied().unwrap_or(0.0);
            if let Some(slot) = out.get_mut(axis) {
                *slot = o + u * du + v * dv;
            }
        }
        out
    }

    /// The unit surface normal every vertex carries.
    #[must_use]
    pub const fn normal(&self) -> [f32; 3] {
        self.normal
    }

    /// The disc's world origin.
    #[must_use]
    pub const fn origin(&self) -> [f32; 3] {
        self.origin
    }
}

/// The client's water surface, ready to upload.
///
/// The first three accessors are `Scene::load`'s geometry arguments in order,
/// which is what lets a composition root forward a disc without naming
/// anything else.
#[derive(Clone, Debug)]
pub struct WaterDisc {
    desc: MeshDesc,
    vertices: Vec<u8>,
    indices: Vec<u8>,
    min: [f32; 3],
    max: [f32; 3],
}

impl WaterDisc {
    /// The renderer-neutral description of this mesh.
    #[must_use]
    pub const fn desc(&self) -> MeshDesc {
        self.desc
    }

    /// The packed vertex block: [`DISC_VERTICES`] vertices of
    /// [`VERTEX_STRIDE`] bytes.
    #[must_use]
    pub fn vertices(&self) -> &[u8] {
        &self.vertices
    }

    /// The packed index block: little-endian `u16`, [`DISC_INDICES`] of them.
    #[must_use]
    pub fn indices(&self) -> &[u8] {
        &self.indices
    }

    /// The disc's axis-aligned bounding box in world space, `(min, max)`.
    #[must_use]
    pub const fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.min, self.max)
    }
}

/// Builds the client's water disc.
///
/// # The shape is the client's, degeneracies included
///
/// Ring `0` has radius zero, so its 24 vertices all coincide with the centre
/// vertex — and the 24-triangle centre fan that references them is therefore
/// **entirely degenerate**. It is kept rather than optimised away, so vertex
/// numbering and counts match the client's disc. `DISC_VERTICES` and
/// `DISC_INDICES` are the counts a caller can assert on.
///
/// # Errors
///
/// [`EnvironmentMeshError::RadiusNotPositive`] for a radius that is not finite
/// and greater than zero. The placement was validated by its own constructor,
/// so nothing else here can fail.
pub fn build_water_disc(
    radius: f32,
    placement: &PlanePlacement,
) -> Result<WaterDisc, EnvironmentMeshError> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err(EnvironmentMeshError::RadiusNotPositive);
    }

    let normal = placement.normal();
    let mut vertices: Vec<u8> =
        Vec::with_capacity((DISC_VERTICES as usize).saturating_mul(VERTEX_STRIDE as usize));
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    let push = |vertices: &mut Vec<u8>, min: &mut [f32; 3], max: &mut [f32; 3], u: f32, v: f32| {
        let position = placement.position(u, v);
        for axis in 0..3 {
            let value = position.get(axis).copied().unwrap_or(0.0);
            if let Some(slot) = min.get_mut(axis) {
                *slot = slot.min(value);
            }
            if let Some(slot) = max.get_mut(axis) {
                *slot = slot.max(value);
            }
        }
        for value in position.iter().chain(&normal) {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    };

    // Vertex 0 is the centre, written before the ring loop.
    push(&mut vertices, &mut min, &mut max, 0.0, 0.0);

    for ring in 0..DISC_RINGS {
        // `(i / 15)²`, not `i / 15`: the squared ring index is what makes the
        // tessellation dense near the camera's usual position and coarse at the
        // horizon.
        let t = ring_fraction(ring);
        let r = t * t * radius;
        for segment in 0..DISC_SEGMENTS {
            let theta = segment_angle(segment);
            push(
                &mut vertices,
                &mut min,
                &mut max,
                r * theta.cos(),
                r * theta.sin(),
            );
        }
    }

    let mut indices: Vec<u8> = Vec::with_capacity((DISC_INDICES as usize).saturating_mul(2));
    // Indices are computed in `u32` and narrowed once. The largest is 384, so
    // the narrowing is lossless -- but it is `try_from` rather than `as`
    // because a later change to `DISC_RINGS` should surface as a wrong picture
    // at a known index, not as a silent wrap.
    let tri = |indices: &mut Vec<u8>, a: u32, b: u32, c: u32| {
        for index in [a, b, c] {
            let index = u16::try_from(index).unwrap_or(u16::MAX);
            indices.extend_from_slice(&index.to_le_bytes());
        }
    };

    // The centre fan: 23 triangles `(0, k + 2, k + 1)` for `k` in `0..=22`,
    // then one closing triangle `(0, 1, 24)`. All 24 are degenerate because
    // ring 0 sits at the origin; see the section above.
    for k in 0..DISC_SEGMENTS.saturating_sub(1) {
        tri(&mut indices, 0, k.saturating_add(2), k.saturating_add(1));
    }
    tri(&mut indices, 0, 1, DISC_SEGMENTS);

    // The bands. Vertex `1 + ring * 24 + segment`, so for band `b` and segment
    // `j`: inner `A = 1 + b*24 + j`, `B = A + 1`, outer `C = A + 24`, `D = C +
    // 1`. Each quad is `(A, B, D)` then `(A, D, C)` — split on the A–D diagonal
    // — and only `j` in `0..=22`, because segment 23 is the seam duplicate of
    // segment 0 and needs no wrap.
    for band in 0..DISC_RINGS.saturating_sub(1) {
        for segment in 0..DISC_SEGMENTS.saturating_sub(1) {
            let a = band
                .saturating_mul(DISC_SEGMENTS)
                .saturating_add(segment)
                .saturating_add(1);
            let b = a.saturating_add(1);
            let c = a.saturating_add(DISC_SEGMENTS);
            let d = c.saturating_add(1);
            tri(&mut indices, a, b, d);
            tri(&mut indices, a, d, c);
        }
    }

    Ok(WaterDisc {
        desc: DESC,
        vertices,
        indices,
        min,
        max,
    })
}

/// The disc's layout, the same at every radius.
pub(super) const DESC: MeshDesc = MeshDesc {
    vertex_count: DISC_VERTICES,
    // `VERTEX_STRIDE` is a non-zero literal, so this cannot be `None`; `1`
    // is the smallest legal stride and would draw nothing recognisable
    // rather than panic.
    stride: match NonZeroU16::new(VERTEX_STRIDE) {
        Some(stride) => stride,
        None => NonZeroU16::MIN,
    },
    position_offset: POSITION_OFFSET,
    group_offset: None,
    normal_offset: NonZeroU16::new(NORMAL_OFFSET),
    // No texcoord, and this is a property of the mesh rather than an omission:
    // a water vertex is six floats, and the water takes no UV from it.
    texcoord0_offset: None,
    // Forced by `MeshDesc` gaining the terrain blend's texcoord sets
    // 1 and 2. `None` is this geometry's
    // format, not an omission -- nothing here is terrain.
    texcoord1_offset: None,
    texcoord2_offset: None,
    texcoord3_offset: None,
    texcoord4_offset: None,
    texcoord5_offset: None,
    tangent_offset: None,
    bitangent_offset: None,
    index_count: DISC_INDICES,
    index_width: 2,
};

/// `i / 15` for ring `i`.
fn ring_fraction(ring: u32) -> f32 {
    #[allow(
        clippy::cast_precision_loss,
        reason = "ring is below DISC_RINGS = 16 and every integer under 2^24 is exact in f32"
    )]
    let numerator = ring as f32;
    numerator / DISC_RING_DIVISOR
}

/// `2π · (j / 23)` for segment `j`, as `(j/23 + j/23) · π`.
///
/// Written in this order rather than as `2π · j / 23` because the two differ in
/// the last bit, and this one gives the client's vertices.
fn segment_angle(segment: u32) -> f32 {
    #[allow(
        clippy::cast_precision_loss,
        reason = "segment is below DISC_SEGMENTS = 24 and every integer under 2^24 is exact in f32"
    )]
    let numerator = segment as f32;
    let fraction = numerator / DISC_SEGMENT_DIVISOR;
    (fraction + fraction) * std::f32::consts::PI
}

/// The client's four-sine water bob.
///
/// Four phases advance at fixed rates, each wraps **once** past `2π`, and their
/// sines sum with fixed weights into a **scalar** that moves the whole disc in
/// z, to `(0, 0, sea_level)`.
///
/// # There is no wave. There is a bob.
///
/// The sum is one number for the entire surface, so the disc translates
/// rigidly; **no vertex moves relative to any other**. It is not a displacement
/// map or a vertex shader. This is also why [`build_water_disc`] can run once
/// per map.
///
/// # The fourth term is dead, and it is kept
///
/// The weights are `0.75, 0.5, 0.25, 0.0`. The fourth phase is advanced and
/// wrapped like the others and adds nothing; a weight for it is a one-constant
/// change.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct WaterBob {
    phases: [f32; 4],
}

impl WaterBob {
    /// Radians per second, one per phase.
    pub const RATES: [f32; 4] = [0.286_119_58, 0.933_608_53, 2.327_105_8, 4.586_267];

    /// The weight each phase's sine carries in the sum. The fourth is zero;
    /// see the type docs.
    pub const WEIGHTS: [f32; 4] = [0.75, 0.5, 0.25, 0.0];

    /// The wrap point. It is subtracted **once** per step rather than taken as
    /// a remainder, so a `dt` large enough to advance a phase by more than `2π`
    /// leaves it out of range: clamping it would change the surface's height on
    /// a long frame.
    pub const WRAP: f32 = std::f32::consts::TAU;

    /// A bob at phase zero, where the water starts.
    #[must_use]
    pub const fn new() -> Self {
        Self { phases: [0.0; 4] }
    }

    /// Advances every phase by `dt` seconds and returns the new weighted sine
    /// sum.
    ///
    /// The wrap is one-sided: `if (v < 2π) keep else v − 2π`.
    pub fn advance(&mut self, dt: f32) -> f32 {
        for slot in 0..4 {
            let rate = Self::RATES.get(slot).copied().unwrap_or(0.0);
            if let Some(phase) = self.phases.get_mut(slot) {
                let next = dt.mul_add(rate, *phase);
                *phase = if next < Self::WRAP {
                    next
                } else {
                    next - Self::WRAP
                };
            }
        }
        self.sum()
    }

    /// The weighted sine sum at the current phases, without advancing.
    #[must_use]
    pub fn sum(&self) -> f32 {
        let mut total = 0.0_f32;
        for slot in 0..4 {
            let weight = Self::WEIGHTS.get(slot).copied().unwrap_or(0.0);
            let phase = self.phases.get(slot).copied().unwrap_or(0.0);
            total = phase.sin().mul_add(weight, total);
        }
        total
    }

    /// The world `z` of the surface: `2 · sum · bob_amplitude − base_height`.
    ///
    /// Both arguments are the authored record's, in its own units and signs.
    #[must_use]
    pub fn sea_level(&self, base_height: f32, bob_amplitude: f32) -> f32 {
        let sum = self.sum();
        (sum + sum).mul_add(bob_amplitude, -base_height)
    }

    /// The four phases, for a caller that saves and restores simulation state.
    #[must_use]
    pub const fn phases(&self) -> [f32; 4] {
        self.phases
    }
}

/// `v / |v|`, or `None` when `v` has no usable direction.
fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let sum = v.iter().fold(0.0_f32, |acc, c| c.mul_add(*c, acc));
    let length = sum.sqrt();
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    let mut out = [0.0_f32; 3];
    for axis in 0..3 {
        let c = v.get(axis).copied().unwrap_or(0.0);
        if let Some(slot) = out.get_mut(axis) {
            *slot = c / length;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
