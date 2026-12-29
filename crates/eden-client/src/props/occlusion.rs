//! **The client's occluder prop fade** — the decision half: which props the
//! drawn camera segment passes through, and the opacity each one fades to.
//!
//! Each frame the map keeps the drawn segment `eye → look-at` ([`CameraSegment`]). For
//! each prop in the culled working set whose model is taller than 36 (bounding-cylinder
//! slot 0 `top`) and not `model_flags & 0x40`, the client tests an XY circle of the
//! model's **unscaled** radius ([`segment_circle`]), then the ray against the prop's
//! drawn, front-facing triangles nearer than the segment's length ([`ray_hits`], in ray
//! space). [`FadeState`] is the opacity and timer: fade to 0.2 at 2/s after the timer
//! runs down (1.5 s from fully opaque), back up at 4/s after a 0.5 s hold, latch 1.5 at
//! 1.0. The drawn alpha is `round(255 · opacity) / 255` (the model's opacity is set as a
//! rounded byte).
//!
//! The caller (`eden-cli`'s prop clock) owns the props, the working set and
//! the draw (`Scene::set_opacity`, the transparent-set route).
//!
//! Scattered foliage runs its own copy: [`FoliageZone`] (beyond the keep
//! radius, on the distance ramp, inside its start), [`FoliageOccluder`] (the
//! layer's radius, mip ≥ 2, the loaded model's top and never-fade bit) and
//! [`FadeState::step_foliage`] (the machine with its two guards).

use eden_math::v3::{cross, dot};

/// A model is tested only when its slot-0 cylinder's `top` is above this
/// (strict).
pub const OCCLUDER_MIN_TOP: f32 = 36.0;
/// `model_flags` bit: the model never fades.
pub const NEVER_FADE_FLAG: u32 = 0x40;
/// The opacity a fading prop stops at (`0.2`; gate 51).
pub const FADE_FLOOR: f32 = 0.2;
/// The fade-in speed, per second (`o + 4·dt`).
pub const FADE_IN_PER_S: f32 = 4.0;
/// The hold before a fade-in (`timer < 0.5`).
pub const HOLD_S: f32 = 0.5;
/// The timer latched at a full fade-in and at creation: the hold before a
/// fully opaque prop starts to fade.
pub const LATCH_S: f32 = 1.5;
/// The unit-direction check: `|dir|²` in `[0.8, 1.2]`.
const DIR_SQ_RANGE: (f32, f32) = (0.8, 1.2);

/// A prop model's occluder data: its bounding cylinder slot 0 (unscaled)
/// and whether its geometry flags forbid the fade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropOccluder {
    /// Slot 0's radius, NOT scaled by the instance (the fade test does not).
    pub radius: f32,
    /// Slot 0's top.
    pub top: f32,
    /// `model_flags & 0x40`.
    pub never: bool,
}

impl PropOccluder {
    /// The occluder of a model with `cylinder` (slot 0) and geometry flags
    /// `flags` (`None`: unread, as 0).
    #[must_use]
    pub fn of(
        cylinder: eden_assets::model::collision::BoundingCylinder,
        flags: Option<u32>,
    ) -> Self {
        Self {
            radius: cylinder.radius,
            top: cylinder.top,
            never: flags.is_some_and(|f| f & NEVER_FADE_FLAG != 0),
        }
    }

    /// Whether the fade tests this model at all.
    #[must_use]
    pub fn tested(&self) -> bool {
        !self.never && self.top > OCCLUDER_MIN_TOP
    }
}

/// The lowest scatter mip the prop fade step runs the
/// occlusion test for (mip 0..1: opacity 1 inside the fade start), i.e. a layer
/// radius of 19.2 or more (`ZoneLayer::mip`).
pub const FOLIAGE_OCCLUDER_MIN_MIP: u32 = 2;

/// A scattered placement's occluder operands. The circle is the **layer's**
/// radius (the value its mip comes from), not the model's cylinder; the height
/// gate and the never-fade bit are the model def's ([`FoliageModelDef`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoliageOccluder {
    /// The layer's radius: the XY circle's.
    pub radius: f32,
    /// The layer's mip.
    pub mip: u32,
    /// The placed model's model def.
    pub model: FoliageModelDef,
}

impl FoliageOccluder {
    /// Whether the prop fade step tests this placement inside its fade start:
    /// mip 2 or more, no never-fade bit and a top above 36 (strict). The
    /// fade-enable and model-count gates are the caller's.
    #[must_use]
    pub fn tested(&self) -> bool {
        self.mip >= FOLIAGE_OCCLUDER_MIN_MIP
            && !self.model.never
            && self.model.top > OCCLUDER_MIN_TOP
    }
}

/// The model-load fields the foliage fade reads: the top ([`model_def_top`])
/// and the never-fade bit (`flags & 0x40`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoliageModelDef {
    /// The top; `0` with no collision data or no cylinder record.
    pub top: f32,
    /// `flags & 0x40`.
    pub never: bool,
}

impl FoliageModelDef {
    /// The model def of a model whose cylinder records are `(kind, top)` in
    /// file order and whose geometry flags are `flags` (`None`: unread, as 0).
    #[must_use]
    pub fn of(records: impl IntoIterator<Item = (u32, f32)>, flags: Option<u32>) -> Self {
        Self {
            top: model_def_top(records),
            never: flags.is_some_and(|f| f & NEVER_FADE_FLAG != 0),
        }
    }
}

/// The walk over a model's cylinder records, `(kind, top)` in file order: a
/// kind-0 record sets the top while it is still `0.0`, a kind-1 record
/// overwrites it, any other kind is skipped. So the last kind-1's top, else the
/// first non-zero kind-0's; `0.0` with no records.
#[must_use]
pub fn model_def_top(records: impl IntoIterator<Item = (u32, f32)>) -> f32 {
    let mut top = 0.0_f32;
    for (kind, record_top) in records {
        match kind {
            #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
            0 if top == 0.0 => top = record_top,
            1 => top = record_top,
            _ => {}
        }
    }
    top
}

/// Bytes of one cylinder record `{u32 kind, f32 radius, f32 top, f32 bottom}`
/// (`eden_assets::model::skeleton::LOD_BAND_LEN`).
const CYLINDER_RECORD_LEN: usize = 16;

/// The cylinder records `(kind, top)` of a runtime-form skeleton chunk
/// (`0x0FA1`): the `u32` count at `+0x14`, records at `+0x58`. Bounds-checked:
/// a chunk shorter than the count word, or a count whose records overrun it,
/// yields none (the client takes none); the allocation is at most one entry
/// per 16 chunk bytes. The skeleton version is not checked (the client takes
/// the records before it validates the skeleton).
#[must_use]
pub fn skeleton_cylinder_records(chunk: &[u8]) -> Vec<(u32, f32)> {
    let at = eden_assets::model::collision::CYLINDER_COUNT_OFFSET;
    let count = chunk
        .get(at..at.saturating_add(4))
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map(u32::from_le_bytes)
        .and_then(|n| usize::try_from(n).ok());
    let start = eden_assets::model::SKELETON_HEADER_LEN;
    let Some(body) = count
        .and_then(|n| n.checked_mul(CYLINDER_RECORD_LEN))
        .and_then(|len| chunk.get(start..start.checked_add(len)?))
    else {
        return Vec::new();
    };
    body.as_chunks::<CYLINDER_RECORD_LEN>()
        .0
        .iter()
        .map(
            |&[k0, k1, k2, k3, _, _, _, _, t0, t1, t2, t3, _, _, _, _]| {
                (
                    u32::from_le_bytes([k0, k1, k2, k3]),
                    f32::from_le_bytes([t0, t1, t2, t3]),
                )
            },
        )
        .collect()
}

/// Where a scattered placement stands this frame for
/// the prop fade step, by the 2-D distance² from the eye to its origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FoliageZone {
    /// `d² >= end²`: the client does not animate it and its opacity routine
    /// does not run (the state is kept).
    Beyond,
    /// `start² < d²`: the distance ramp sets the opacity (no time term).
    Ramp(f32),
    /// Inside `start` at mip 0..1: opacity `1.0`, no test.
    Opaque,
    /// Inside `start` at mip 2..4: the occlusion machine runs.
    Inside,
}

impl FoliageZone {
    /// The zone of a placement at distance² `d2` whose fade starts at
    /// `start` and ends at `end` (the keep radius), at `mip`. The ramp is
    /// `clamp((end − √d²) / (end − start), 0, 1)`.
    #[must_use]
    #[allow(clippy::neg_cmp_op_on_partial_ord, reason = "a NaN distance is Beyond")]
    pub fn of(d2: f32, (start, end): (f32, f32), mip: u32) -> Self {
        // `d² < end²`; NaN is not animated.
        if !(d2 < end * end) {
            return Self::Beyond;
        }
        if start * start < d2 {
            return Self::Ramp(((end - d2.sqrt()) / (end - start)).clamp(0.0, 1.0));
        }
        if mip < FOLIAGE_OCCLUDER_MIN_MIP {
            Self::Opaque
        } else {
            Self::Inside
        }
    }
}

/// The drawn camera segment: origin, delta, length, unit direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraSegment {
    /// The drawn eye.
    pub origin: [f32; 3],
    /// `target − eye`.
    pub delta: [f32; 3],
    /// `|target − eye|`.
    pub len: f32,
    /// `delta / len`.
    pub dir: [f32; 3],
}

impl CameraSegment {
    /// The segment from `eye` to `target`; `None` when its direction fails
    /// the unit check (the client asserts; Eden skips the frame's tests).
    #[must_use]
    pub fn new(eye: [f32; 3], target: [f32; 3]) -> Option<Self> {
        let delta = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
        let len = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
        let dir = delta.map(|v| v / len);
        let sq = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
        (DIR_SQ_RANGE.0..=DIR_SQ_RANGE.1)
            .contains(&sq)
            .then_some(Self {
                origin: eye,
                delta,
                len,
                dir,
            })
    }
}

/// Whether the 2-D segment `p + t·d`, `t ∈ [0, 1]`, meets the circle.
#[must_use]
#[allow(
    clippy::many_single_char_names,
    reason = "the segment's and circle's own terms"
)]
pub fn segment_circle(centre: [f32; 2], r: f32, p: [f32; 2], d: [f32; 2]) -> bool {
    let q = [p[0] - centre[0], p[1] - centre[1]];
    let a = d[1] * d[1] + d[0] * d[0];
    #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
    if a == 0.0 {
        return false;
    }
    let b = (d[1] * q[1] + d[0] * q[0]) * -2.0;
    let disc = b * b - (a * 4.0) * ((q[1] * q[1] + q[0] * q[0]) - r * r);
    // `!(0.0 <= disc)`: NaN misses.
    if disc.is_nan() || disc < 0.0 {
        return false;
    }
    let s = disc.sqrt() / (a + a);
    let m = b / (a + a);
    let (t0, t1) = (m - s, m + s);
    (0.0..=1.0).contains(&t0) || (0.0..1.0).contains(&t1) || (t0 < 0.0 && t1 > 1.0)
}

/// The ray space: rows `(X, −X·o)`, `(Y, −Y·o)`, `(Z, −Z·o)`, `Z = dir`.
struct RayBasis {
    rows: [[f32; 4]; 3],
}

impl RayBasis {
    fn new(o: [f32; 3], dir: [f32; 3]) -> Self {
        let h = if dir[1].abs() <= dir[0].abs() {
            [0.0, 1.0, 0.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let x = normalised(cross(h, dir));
        let y = normalised(cross(dir, x));
        let row = |a: [f32; 3]| [a[0], a[1], a[2], -dot(a, o)];
        Self {
            rows: [row(x), row(y), row(dir)],
        }
    }

    fn apply(&self, v: [f32; 3]) -> [f32; 3] {
        self.rows
            .map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + r[3])
    }
}

/// `v` at unit length (the basis normalisation).
fn normalised(v: [f32; 3]) -> [f32; 3] {
    let inv = 1.0 / dot(v, v).sqrt();
    v.map(|c| c * inv)
}

///The outcode of a ray-space vertex against `x = 0`, `y = 0`, `z = 0` and `z =
///t`.
#[allow(
    clippy::many_single_char_names,
    reason = "one bit per axis, as the client"
)]
fn outcode(v: [f32; 3], t: f32) -> u8 {
    let x = if v[0] < 0.0 { 1 } else { 2 };
    let y = if v[1] < 0.0 { 4 } else { 8 };
    let z = if v[2] < 0.0 {
        0x10
    } else if v[2] <= t {
        0
    } else {
        0x20
    };
    x | y | z
}

/// The ray (the ray-space `z` axis) against one triangle; lowers `t` to the
/// crossing's `z` when it passes inside or on every edge.
#[allow(clippy::many_single_char_names, reason = "vector components")]
fn triangle_z(v: [[f32; 3]; 3], t: &mut f32) {
    let [v0, v1, v2] = v;
    // Each edge function `> 0` rejects: the origin `(0, 0)` on the inner
    // side of a clockwise (the one-sided test's) triangle.
    let edge = |p: [f32; 3], q: [f32; 3]| (q[0] - p[0]) * -p[1] - (q[1] - p[1]) * -p[0];
    if edge(v0, v1) > 0.0 || edge(v1, v2) > 0.0 || edge(v2, v0) > 0.0 {
        return;
    }
    let a = [v0[0] - v1[0], v0[1] - v1[1], v0[2] - v1[2]];
    let b = [v2[0] - v1[0], v2[1] - v1[1], v2[2] - v1[2]];
    let n = cross(a, b);
    let inv = eden_compat::table_inv_sqrt(dot(n, n));
    let n = n.map(|c| c * inv);
    let (lo, hi) = (v0[2].min(v1[2]).min(v2[2]), v0[2].max(v1[2]).max(v2[2]));
    #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
    let z = if n[2] == 0.0 {
        lo
    } else {
        (dot(n, v0) / n[2]).clamp(lo, hi)
    };
    if z.is_nan() {
        return;
    }
    *t = t.min(z);
}

/// Over world-space triangles: whether the segment's ray hits a front-facing
/// triangle nearer than `t`, lowering `t` to the nearest crossing. `triangles`
/// yields each triangle's corners in index order, posed and in world space.
pub fn ray_hits(
    segment: &CameraSegment,
    triangles: impl IntoIterator<Item = [[f32; 3]; 3]>,
    t: &mut f32,
) -> bool {
    let basis = RayBasis::new(segment.origin, segment.dir);
    let t0 = *t;
    for tri in triangles {
        let v = tri.map(|p| basis.apply(p));
        let codes = v.map(|p| outcode(p, *t));
        if codes[0] & codes[1] & codes[2] & 0x3F != 0 {
            continue;
        }
        let a = [v[0][0] - v[1][0], v[0][1] - v[1][1]];
        let b = [v[2][0] - v[1][0], v[2][1] - v[1][1]];
        // `!(a.y·b.x − a.x·b.y <= 0)`: a back face (and NaN) is skipped.
        let facing = a[1] * b[0] - a[0] * b[1];
        if facing.is_nan() || facing > 0.0 {
            continue;
        }
        triangle_z(v, t);
    }
    #[allow(clippy::float_cmp, reason = "the client tests t against its start")]
    let hit = *t != t0;
    hit
}

/// The triangles of a `u16`-indexed mesh whose vertex positions are three
/// `f32` at `position_at` in each `stride`-byte vertex (world space), in
/// index order; a malformed one is skipped.
pub fn mesh_triangles<'a>(
    vertices: &'a [u8],
    indices: &'a [u8],
    (stride, position_at): (usize, usize),
) -> impl Iterator<Item = [[f32; 3]; 3]> + 'a {
    let corner = move |pair: [u8; 2]| -> Option<[f32; 3]> {
        let start = usize::from(u16::from_le_bytes(pair))
            .checked_mul(stride)?
            .checked_add(position_at)?;
        let bytes = vertices.get(start..start.checked_add(12)?)?;
        let mut p = [0.0_f32; 3];
        for (slot, word) in p.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *slot = f32::from_le_bytes(*word);
        }
        Some(p)
    };
    indices.as_chunks::<6>().0.iter().filter_map(move |tri| {
        let pair = |k: usize| -> Option<[u8; 2]> { tri.get(k..k.checked_add(2)?)?.try_into().ok() };
        Some([corner(pair(0)?)?, corner(pair(2)?)?, corner(pair(4)?)?])
    })
}

/// The triangles of a **posed** part (a moving prop's
/// template, model space), in world space under its frame's `palette` —
/// `palette[k] · v`. Each vertex's group (a `u32` at `group_at`; group 0 for a
/// geoset with none, which has one group) picks its slot, clamped to the last
/// one as `mesh.vert` clamps, and the corner is `(row · (p, 1))` per row. A
/// malformed triangle, or an empty palette, is skipped.
pub fn posed_triangles<'a>(
    (vertices, indices): (&'a [u8], &'a [u8]),
    (stride, position_at, group_at): (usize, usize, Option<usize>),
    palette: &'a [[[f32; 4]; 3]],
) -> impl Iterator<Item = [[f32; 3]; 3]> + 'a {
    let word = move |at: usize| -> Option<[u8; 4]> {
        vertices.get(at..at.checked_add(4)?)?.try_into().ok()
    };
    let corner = move |pair: [u8; 2]| -> Option<[f32; 3]> {
        let base = usize::from(u16::from_le_bytes(pair)).checked_mul(stride)?;
        let mut p = [0.0_f32; 3];
        for (k, slot) in p.iter_mut().enumerate() {
            let at = base
                .checked_add(position_at)?
                .checked_add(k.checked_mul(4)?)?;
            *slot = f32::from_le_bytes(word(at)?);
        }
        let group = match group_at {
            Some(off) => usize::try_from(u32::from_le_bytes(word(base.checked_add(off)?)?)).ok()?,
            None => 0,
        };
        let rows = palette.get(group).or_else(|| palette.last())?;
        Some(rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]))
    };
    indices.as_chunks::<6>().0.iter().filter_map(move |tri| {
        let pair = |k: usize| -> Option<[u8; 2]> { tri.get(k..k.checked_add(2)?)?.try_into().ok() };
        Some([corner(pair(0)?)?, corner(pair(2)?)?, corner(pair(4)?)?])
    })
}

/// One prop's fade, created at opacity 1 and timer 1.5.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FadeState {
    /// `0.2 ..= 1.0`.
    pub opacity: f32,
    /// The hold clock, seconds.
    pub timer: f32,
}

impl Default for FadeState {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            timer: LATCH_S,
        }
    }
}

impl FadeState {
    /// One frame of the fade: `occluding` this frame, `dt` seconds. Returns the
    /// new draw gate (`round(255 · opacity)`) when the opacity changed.
    pub fn step(&mut self, occluding: bool, dt: f32) -> Option<u8> {
        let old = self.opacity;
        if occluding {
            #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
            if self.timer == 0.0 {
                self.opacity -= dt + dt;
                if self.opacity <= FADE_FLOOR {
                    self.opacity = FADE_FLOOR;
                }
            } else {
                self.timer = (self.timer - dt).max(0.0);
            }
        } else if self.timer < HOLD_S {
            self.timer = (self.timer + dt).min(HOLD_S);
        } else {
            self.opacity += FADE_IN_PER_S * dt;
            if self.opacity >= 1.0 {
                self.opacity = 1.0;
                self.timer = LATCH_S;
            }
        }
        #[allow(clippy::float_cmp, reason = "the client compares the stored floats")]
        let changed = self.opacity != old;
        changed.then(|| self.gate())
    }

    /// One frame of the prop fade step's occlusion machine. The props'
    /// [`FadeState::step`] with two guards: occluding, it fades only while `opacity > 0.2`; not
    /// occluding past the hold, it fades in only while `opacity < 1`, so an opaque
    /// plant keeps its timer (no latch). Returns the new gate when the
    /// opacity changed.
    pub fn step_foliage(&mut self, occluding: bool, dt: f32) -> Option<u8> {
        let old = self.opacity;
        if occluding {
            #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
            if self.timer == 0.0 {
                if self.opacity > FADE_FLOOR {
                    self.opacity -= dt + dt;
                    if self.opacity <= FADE_FLOOR {
                        self.opacity = FADE_FLOOR;
                    }
                }
            } else {
                self.timer = (self.timer - dt).max(0.0);
            }
        } else if self.timer < HOLD_S {
            self.timer = (self.timer + dt).min(HOLD_S);
        } else if self.opacity < 1.0 {
            self.opacity += FADE_IN_PER_S * dt;
            if self.opacity >= 1.0 {
                self.opacity = 1.0;
                self.timer = LATCH_S;
            }
        }
        #[allow(clippy::float_cmp, reason = "the client compares the stored floats")]
        let changed = self.opacity != old;
        changed.then(|| self.gate())
    }

    /// One frame of the prop fade step for a placement in
    /// `zone`. `None` beyond the keep radius (not run, state kept); else the
    /// opacity its scene parts take on top of the renderer's distance ramp
    /// (`Scene::set_prop_fade`): `1.0` on the ramp, where the ramp alone is
    /// the client's opacity and the state takes it, and at mip 0..1 inside
    /// `start`; the machine's `round(255 · o) / 255` inside `start` at mip
    /// 2..4. `occluding` is asked only there.
    pub fn step_foliage_frame(
        &mut self,
        zone: FoliageZone,
        occluding: impl FnOnce() -> bool,
        dt: f32,
    ) -> Option<f32> {
        match zone {
            FoliageZone::Beyond => None,
            FoliageZone::Ramp(ramp) => {
                self.opacity = ramp;
                Some(1.0)
            }
            FoliageZone::Opaque => {
                self.opacity = 1.0;
                Some(1.0)
            }
            FoliageZone::Inside => {
                let _changed = self.step_foliage(occluding(), dt);
                Some(f32::from(self.gate()) / 255.0)
            }
        }
    }

    /// `opacity · 255` as a byte: rounded, not truncated.
    #[must_use]
    pub fn gate(&self) -> u8 {
        let v = (self.opacity * 255.0).round().clamp(0.0, 255.0);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255 just above"
        )]
        {
            v as u8
        }
    }
}

#[cfg(test)]
mod tests;
