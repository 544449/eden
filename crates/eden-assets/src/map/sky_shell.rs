//! The sky shell the client's sky generates **in code** — 264 vertices, 1380 indices,
//! from an 11-row ring profile ([`RINGS`], built from its rule).
//!
//! The ring and segment counts, the `i / 23.0` divisor, the vertex field
//! order, the `u = 1 - t` mapping, the `-(a * R)` sign, the diffuse formula, the index winding and
//! the whole wall-only variant with its two remap constants are the client's.
//!
//! # Scope: this is the **map**'s sky, and it is NOT the pregame's
//!
//! **The pregame never builds an `Environments`, so it never builds a sky and
//! never draws this shell.** Its only map reach is the water.
//!
//! **So nothing here explains, or fixes, the pregame's sky.** Model `386743`
//! is a pregame scene model reached from `pregame::chapters::CH1_MODELS`; what
//! its two shells composite against is its chapter's backdrop and clear
//! colour, not this geometry.
//!
//! # What the shell is
//!
//! A **closed cylinder with a flat lid**, not a dome and not a box. Rings 0 to
//! 5 are the wall — radius stays `R` while height climbs `0 -> R`, covering 45
//! degrees of elevation — and rings 5 to 10 are the lid at height `R`, radius
//! collapsing `R -> 0`.
//!
//! **Up is `-Z`**: the client writes `z = -(a * R)`, so every vertex has `z <=
//! 0`. This is the same convention as Eden's world space, so no conversion
//! happens here.
//!
//! # The `/ 23.0` divisor, and what it actually means
//!
//! There are **24 vertices per ring** but the angle is `2*pi * i / 23.0`, so
//! ring vertex **23 lands at exactly `2*pi` and coincides positionally with
//! vertex 0**. It is a UV seam vertex: it carries `u = 0.0` where vertex 0
//! carries `u = 1.0`, and the ring is therefore closed by *duplication* rather
//! than by wrapping.
//!
//! **The obvious wrong repair is `/ 24.0`**, which would leave vertex 23 at
//! 345 degrees and open a real 15-degree hole in the shell. It is guarded by
//! `the_seam_vertex_closes_the_ring_positionally_and_opens_it_in_u`, which
//! asserts both halves — position coincidence *and* `u == 0.0` — because
//! either one alone passes under some wrong variant.
//!
//! Consequently there are **23 quads per band, not 24**, and the client's own
//! index-buffer reservation says so: it allocates `bands * 0x8a` shorts, and
//! `0x8a = 138 = 23 * 6`.
//!
//! # `u = 1 - t` is the trap
//!
//! **`u` DECREASES as azimuth increases**: `u = 1 - i / 23`. A caller that
//! reconstructs `u` as `atan2(y, x) / 2*pi` gets a **mirrored** sky, and
//! because the shell is a surface of revolution the mirror is invisible in the
//! silhouette — it shows up only as clouds scrolling the wrong way.
//!
//! # `x` is `cos` and `y` is `sin`
//!
//! The client computes `x = cos(ang) * b * R` and `y = sin(ang) * b * R`.
//!
//! The opposite table (`x = sin`, `y = cos`) is an easy bug whose only
//! symptom is *"sky clouds drift the wrong way"*. **`x = cos` is what this
//! module implements.**
//!
//! # Input, allocation, failure
//!
//! This module reads **no untrusted bytes** — it has no parser and no input
//! but a `f32` radius and a [`ShellKind`] — so the three parser questions
//! are answered trivially and are recorded rather than
//! omitted: the minimum valid input is any `f32`; the **maximum allocation is
//! fixed at compile time** at 264 vertices and 1380 indices, reachable by no
//! argument; and there is no truncation, version or offset to be invalid.
//! A non-finite radius propagates into the positions and is the caller's to
//! reject — [`SkyShell::build`] does not silently substitute a value.

// Every integer expression in this module is over compile-time constants with
// no input-derived term: the ring count is at most 11, the segment count is
// 24, and the largest value any of it produces is the vertex index 263. There
// is no offset here that an attacker could wrap into an out-of-bounds read,
// which is the hazard `arithmetic_side_effects` exists to catch in this
// crate's parsers. `indexing_slicing` stays ON, so a miscount is still a panic
// rather than a bad read.
#![allow(clippy::arithmetic_side_effects)]

use core::num::NonZeroU16;

use eden_math::v3::{cross, scale};

use crate::model::MeshDesc;

/// One row of the ring table: `{heightFrac, radiusFrac, v}`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ring {
    /// Fraction of the radius this ring sits at, **before** the `-Z`
    /// negation. `0.0` at the base rim, `1.0` from ring 5 upward.
    pub height: f32,
    /// Fraction of the radius this ring's circle has. `1.0` through the wall,
    /// collapsing to `0.0` at the pole.
    pub radius: f32,
    /// The texture `v` coordinate written verbatim into every vertex of the
    /// ring, and the input to the baked haze weight.
    ///
    /// **Not** an analytic function of elevation: the client interpolates it
    /// *linearly across bands*, so the wall band from 14 to 45 degrees has a
    /// deliberately non-physical gradient that an analytic `v = f(elevation)`
    /// does not reproduce.
    pub v: f32,
}

impl Ring {
    /// One row.
    #[must_use]
    pub const fn new(height: f32, radius: f32, v: f32) -> Self {
        Self { height, radius, v }
    }
}

/// The ring table, built by `rings`: rings 0..=4 are the wall (radius 1,
/// height 0, then 2^-5 up to 2^-2, `v = 1 - height`); rings 5..=10 are the lid
/// (height 1, radius 1 halving to 1/16, then 0, `v = radius / 4`).
///
/// Every value is an exact dyadic rational except the pole's `v`, which is
/// the `f32` of the 6-digit decimal `0.001953` (just under `1/512`); rounding
/// it to `0.001953125` would be a plausible-looking change that nothing
/// downstream would flag.
pub const RINGS: [Ring; FULL_RING_COUNT as usize] = rings();

/// The pole ring's `v`: the 6-digit decimal of `1/512`.
const POLE_V: f32 = 0.001_953;

/// Builds [`RINGS`].
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "a const build of 11 rows; the shifts are below 6"
)]
const fn rings() -> [Ring; FULL_RING_COUNT as usize] {
    /// The wall's rings before the lid's first, and the lid's last halving.
    const WALL: usize = 5;
    const POLE: usize = FULL_RING_COUNT as usize - 1;
    /// `v` per unit of lid radius.
    const LID_V_PER_RADIUS: f32 = 0.25;
    let mut out = [Ring::new(0.0, 0.0, 0.0); FULL_RING_COUNT as usize];
    let mut i = 0;
    while i < WALL {
        // 0, then 2^-5 .. 2^-2.
        let height = if i == 0 {
            0.0
        } else {
            1.0 / (1_u32 << (WALL + 1 - i)) as f32
        };
        out[i] = Ring::new(height, 1.0, 1.0 - height);
        i += 1;
    }
    while i < POLE {
        // 1, then 1/2 .. 1/16.
        let radius = 1.0 / (1_u32 << (i - WALL)) as f32;
        out[i] = Ring::new(1.0, radius, radius * LID_V_PER_RADIUS);
        i += 1;
    }
    out[POLE] = Ring::new(1.0, 0.0, POLE_V);
    out
}

/// Rings in the full shell: **11**.
pub const FULL_RING_COUNT: u16 = 11;

/// Rings in the wall-only shell: **6** — the wall, with no lid.
pub const WALL_RING_COUNT: u16 = 6;

/// Vertices per ring: **24**.
pub const SEGMENT_COUNT: u16 = 24;

/// Quads per band: **23**, one fewer than [`SEGMENT_COUNT`].
///
/// The last vertex of a ring is a seam duplicate of the first, so the band is
/// already closed at `j = 22` and there is no wrapping quad.
pub const QUAD_COUNT: u16 = SEGMENT_COUNT - 1;

/// The divisor the azimuth uses: **23.0**, not 24.0.
///
/// Numerically equal to [`QUAD_COUNT`], and
/// `the_angle_divisor_is_the_quad_count_not_the_segment_count` asserts that
/// rather than leaving the two numbers to drift. See the module docs for why
/// `24.0` is the wrong repair.
pub const ANGLE_DIVISOR: f32 = 23.0;

/// Bytes per vertex: **24** (`0x18`), matching game vertex format `0x109`.
///
/// A [`NonZeroU16`] because that is what [`MeshDesc`]'s stride needs, and a
/// second copy of the number would be a second thing to get wrong.
pub const VERTEX_STRIDE: NonZeroU16 = match NonZeroU16::new(0x18) {
    Some(stride) => stride,
    // Unreachable: `0x18` is a nonzero literal and this arm is resolved at
    // compile time. `NonZeroU16::MIN` rather than a panic, so the constant is
    // panic-free by construction rather than by assertion.
    None => NonZeroU16::MIN,
};

/// Byte offset of the position within a vertex: `0x00`, three `f32`.
pub const POSITION_OFFSET: u16 = 0x00;

/// Byte offset of the `D3DCOLOR` diffuse within a vertex: `0x0c`.
pub const DIFFUSE_OFFSET: u16 = 0x0c;

/// Byte offset of texcoord set 0 within a vertex: `0x10`, two `f32`.
pub const TEXCOORD0_OFFSET: u16 = 0x10;

/// The game vertex format id the client creates the geoset with: `0x109`.
///
/// Carried as a constant because the sun sprite uses the same one, and because
/// a renderer that grows a format-keyed pipeline cache will want it.
pub const VERTEX_FORMAT: u32 = 0x109;

/// Which of the client's two shells to build.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShellKind {
    /// 11 rings, wall and lid, `v` used exactly as the table stores it.
    Full,
    /// The first **6** rings only — the wall, no lid — with `v` remapped `(v -
    /// 0.25) / 0.75` so it still spans `1.0` down to `0.0`.
    ///
    /// Assumed unused by the client.
    WallOnly,
}

impl ShellKind {
    /// How many rings this shell has.
    #[must_use]
    pub const fn ring_count(self) -> u16 {
        match self {
            Self::Full => FULL_RING_COUNT,
            Self::WallOnly => WALL_RING_COUNT,
        }
    }

    /// How many vertices this shell has: `rings * 24`.
    #[must_use]
    pub const fn vertex_count(self) -> u16 {
        self.ring_count() * SEGMENT_COUNT
    }

    /// How many indices this shell has: `(rings - 1) * 23 * 6`.
    #[must_use]
    pub const fn index_count(self) -> u16 {
        (self.ring_count() - 1) * QUAD_COUNT * 6
    }

    /// This ring's `v`, after the wall-only remap where one applies.
    fn remap_v(self, v: f32) -> f32 {
        match self {
            Self::Full => v,
            Self::WallOnly => (v - 0.25) / 0.75,
        }
    }
}

/// One shell vertex, in the client's own 24-byte layout.
///
/// `#[repr(C)]` records the intent, but nothing here transmutes: the byte image
/// is produced field by field in [`SkyShell::vertex_bytes`], so the layout is a
/// documented fact about the *output bytes* rather than a promise about this
/// struct's memory.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(C)]
pub struct ShellVertex {
    /// `+0x00`, three `f32`, in game world space with up as `-Z`.
    ///
    /// `x = cos(ang) * b * R`, `y = sin(ang) * b * R`, `z = -(a * R)`.
    pub position: [f32; 3],
    /// `+0x0c`, a `D3DCOLOR` as the client packs it: `0xAARRGGBB` as a `u32`,
    /// which is B, G, R, A in memory once written little-endian.
    ///
    /// The three colour channels are always equal, so the byte order is
    /// unobservable here — it is stated because the next vertex format to reuse
    /// this code may not have that property.
    pub diffuse: u32,
    /// `+0x10`, two `f32`. `u = 1 - i / 23`, `v` from the ring table.
    pub texcoord: [f32; 2],
}

impl ShellVertex {
    /// The grey the client bakes into every channel: `max(255 * (1 - v)^2, 1)`
    /// truncated to a byte, with alpha `0xFF`.
    ///
    /// This is the **baked horizon-haze weight** and the only input to the sky
    /// shaders' fog term, so it is geometry-time data rather than decoration:
    /// 1.0 at the bottom rim where the sky is fully replaced by the haze
    /// colour, falling to ~0 at the zenith.
    ///
    /// The client clamps only the **low** end, at 1.0, and this reproduces
    /// that. The high end needs no clamp: `v` is in `0..=1` throughout the
    /// table, so `(1 - v)^2 <= 1` and the product cannot exceed 255. That
    /// structural bound is why no upper clamp appears here — adding one the
    /// client does not have would hide a bad `v` rather than surface it.
    #[must_use]
    pub fn haze_diffuse(v: f32) -> u32 {
        let weight = 255.0 * (1.0 - v) * (1.0 - v);
        let clamped = if weight < 1.0 { 1.0 } else { weight };
        // The client converts this float to a byte with a truncating helper,
        // so truncation is the behaviour being reproduced rather than a
        // rounding decision taken here. `clamped` is >= 1.0 by the line above
        // and <= 255.0 by the bound in the doc comment, so neither the sign nor
        // the width can be lost.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 1.0..=255.0 above; truncation is the client's own conversion"
        )]
        let grey = clamped as u32;
        0xFF00_0000 | (grey << 16) | (grey << 8) | grey
    }
}

/// A generated sky shell: the vertices and indices the shell create hands to
/// the geometry create.
#[derive(Clone, PartialEq, Debug)]
pub struct SkyShell {
    kind: ShellKind,
    radius: f32,
    vertices: Vec<ShellVertex>,
    indices: Vec<u16>,
}

impl SkyShell {
    /// Build the shell, reproducing the shell create `(radius, full)`.
    ///
    /// `radius` is the shell radius. Passing `1.0` and applying the radius as a
    /// uniform scale in the transform is equivalent and is what the cloud shell
    /// needs anyway, since the sky's render draws the same mesh again at `0.5 +
    /// 0.5 * s`.
    ///
    /// A non-finite `radius` produces non-finite positions rather than an error
    /// or a substituted default; see the module docs.
    #[must_use]
    pub fn build(radius: f32, kind: ShellKind) -> Self {
        let ring_count = kind.ring_count();
        let mut vertices = Vec::with_capacity(usize::from(kind.vertex_count()));

        for ring in RINGS.iter().take(usize::from(ring_count)) {
            let v = kind.remap_v(ring.v);
            let diffuse = ShellVertex::haze_diffuse(v);
            let z = -(ring.height * radius);
            let ring_radius = ring.radius * radius;

            for i in 0..SEGMENT_COUNT {
                // t = i / 23.0, so t reaches exactly 1.0 at i = 23 and the seam
                // vertex lands on top of vertex 0. See the module docs.
                let t = f32::from(i) / ANGLE_DIVISOR;
                let angle = 2.0 * core::f32::consts::PI * t;
                vertices.push(ShellVertex {
                    // x is cos and y is sin. Module docs.
                    position: [angle.cos() * ring_radius, angle.sin() * ring_radius, z],
                    diffuse,
                    texcoord: [1.0 - t, v],
                });
            }
        }

        let mut indices = Vec::with_capacity(usize::from(kind.index_count()));
        for r in 0..ring_count - 1 {
            let r0 = r * SEGMENT_COUNT;
            let r1 = r0 + SEGMENT_COUNT;
            for j in 0..QUAD_COUNT {
                // The client writes `(j + 1) % 24`. With j <= 22 the modulo
                // never fires; it is kept so the arithmetic matches literally and
                // so nobody "discovers" it is missing and adds a 24th quad.
                let jn = (j + 1) % SEGMENT_COUNT;
                indices.extend_from_slice(&[r0 + j, r1 + jn, r0 + jn]);
                indices.extend_from_slice(&[r0 + j, r1 + j, r1 + jn]);
            }
        }

        Self {
            kind,
            radius,
            vertices,
            indices,
        }
    }

    /// Which shell this is.
    #[must_use]
    pub const fn kind(&self) -> ShellKind {
        self.kind
    }

    /// The radius it was built at.
    #[must_use]
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// The vertices, in ring-major order: ring 0's 24, then ring 1's, and so
    /// on. Vertex `r * 24 + i` is ring `r`, segment `i`.
    #[must_use]
    pub fn vertices(&self) -> &[ShellVertex] {
        &self.vertices
    }

    /// The triangle list, three indices per triangle, into
    /// [`vertices`](SkyShell::vertices).
    #[must_use]
    pub fn indices(&self) -> &[u16] {
        &self.indices
    }

    /// The vertices as the 24-byte-stride image the client uploads.
    ///
    /// Little-endian throughout, which is both the client's order and Vulkan's
    /// expectation, so this buffer is directly uploadable.
    #[must_use]
    pub fn vertex_bytes(&self) -> Vec<u8> {
        vertex_bytes(&self.vertices)
    }

    /// The indices as little-endian `u16`, the width the game's geosets use.
    #[must_use]
    pub fn index_bytes(&self) -> Vec<u8> {
        index_bytes(&self.indices)
    }

    /// The renderer-neutral shape of this shell.
    ///
    /// # Why this is a second `MeshDesc` construction site
    ///
    /// [`MeshDesc`]'s docs name [`Geoset::mesh_desc`](crate::model::Geoset)
    /// *"and nowhere else"* as its constructor, as a convention rather than a
    /// mechanism. The convention's purpose is that a `MeshDesc`
    /// assembled by a **caller in another crate** out of a parser type's
    /// `vertex_bytes()` / `index_bytes()` / `layout()` would move the
    /// temptation one crate over instead of removing it.
    ///
    /// This site does not do that. It is **inside `eden-assets`**, and it
    /// describes geometry this module generated rather than anything a parser
    /// borrowed from an archive buffer — so the shell's bytes are owned, carry
    /// no lifetime into the seam, and expose no parser type.
    #[must_use]
    pub fn mesh_desc(&self) -> MeshDesc {
        MeshDesc {
            vertex_count: u32::from(self.kind.vertex_count()),
            stride: VERTEX_STRIDE,
            position_offset: POSITION_OFFSET,
            group_offset: None,
            // The shell has no normal: game vertex format 0x109 is position,
            // diffuse and one texcoord pair, and the sky shaders light nothing.
            normal_offset: None,
            texcoord0_offset: NonZeroU16::new(TEXCOORD0_OFFSET),
            // Sets 1 and 2 exist for the TERRAIN blend's three layers and for
            // nothing else. Game vertex format 0x109 carries one texcoord pair,
            // so `None` here is the format, not an omission.
            texcoord1_offset: None,
            texcoord2_offset: None,
            texcoord3_offset: None,
            texcoord4_offset: None,
            texcoord5_offset: None,
            tangent_offset: None,
            bitangent_offset: None,
            index_count: u32::from(self.kind.index_count()),
            index_width: 2,
        }
    }
}

/// Writes vertices as the 24-byte-stride image the client uploads.
///
/// Shared by [`SkyShell`] and [`SunSprite`] rather than written twice: the
/// stride and the field order are a fact about game vertex format
/// [`VERTEX_FORMAT`], and two copies of one layout
/// is a drift nothing checks.
fn vertex_bytes(vertices: &[ShellVertex]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vertices.len() * usize::from(VERTEX_STRIDE.get()));
    for vertex in vertices {
        for component in vertex.position {
            out.extend_from_slice(&component.to_le_bytes());
        }
        out.extend_from_slice(&vertex.diffuse.to_le_bytes());
        for component in vertex.texcoord {
            out.extend_from_slice(&component.to_le_bytes());
        }
    }
    out
}

/// Writes indices as little-endian `u16`, the width the game's geosets use.
fn index_bytes(indices: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(indices.len() * 2);
    for index in indices {
        out.extend_from_slice(&index.to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// The sun sprite -- the sky's sprite create
// ---------------------------------------------------------------------------

/// The world up axis the sprite create builds the sprite's basis against.
///
/// The client uses `(0, 0, -1)`: Eden's `−Z` up.
pub const SPRITE_UP: [f32; 3] = [0.0, 0.0, -1.0];

/// The sprite's six indices, `{0, 1, 2, 2, 1, 3}`.
pub const SPRITE_INDICES: [u16; 6] = [0, 1, 2, 2, 1, 3];

/// How many vertices the sprite has.
pub const SPRITE_VERTEX_COUNT: u16 = 4;

/// How many indices the sprite has: [`SPRITE_INDICES`]'s length, as the width
/// [`MeshDesc`] wants it.
///
/// A literal with a **compile-time** assertion tying it to the array, rather
/// than `SPRITE_INDICES.len() as u32` — `usize` has no const fallible
/// conversion, and the cast that compiles is the narrowing one this crate's
/// lints refuse. The `const` block below is the check, so the two still cannot
/// drift; it just fails at build time instead of silently truncating.
pub const SPRITE_INDEX_COUNT: u32 = 6;

const _: () = assert!(
    SPRITE_INDEX_COUNT as usize == SPRITE_INDICES.len(),
    "SPRITE_INDEX_COUNT must be SPRITE_INDICES' length"
);

/// The `D3DCOLOR` every sprite vertex carries: opaque white.
///
/// The sun material is fixed-function with no program, so this is a real
/// modulate against the texture rather than an unread field.
pub const SPRITE_DIFFUSE: u32 = 0xFFFF_FFFF;

/// The sun billboard the sprite create generates: four vertices and six
/// indices, in the same vertex format as [`SkyShell`].
///
/// # What the client does
///
/// With `R` the **shell radius**:
///
/// ```text
/// V1 = cross(SPRITE_UP, dir)
/// V2 = cross(dir, V1)
/// A  = normalize(V1) * w      B = normalize(V2) * h      P = dir * R
/// v0 = P - A + B  uv(0,0)     v1 = P + A + B  uv(1,0)
/// v2 = P - A - B  uv(0,1)     v3 = P + A - B  uv(1,1)
/// ```
///
/// **`dir` here is already `-sunDirection`.** The sun build
/// negates the map's sun vector component by component before this call, so
/// the sprite sits *opposite* the direction the light travels — which is where
/// you look to see the sun. [`SunSprite::build`] takes the map's sun direction
/// and does the negation itself, so a caller cannot get the sign wrong by
/// passing the vector it already has.
///
/// **`w` and `h` are the same number.** The sun build computes
/// `sun_size * 25000.0` once and passes it twice, so the quad is square in
/// world units before projection.
///
/// # The `v` axis' sign
///
/// A roughly symmetric sprite hides it, but the client's vertex at `P - A - B`
/// carries `uv(0, 1)`. So **`v` increases along `-B`**.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SunSprite {
    vertices: [ShellVertex; SPRITE_VERTEX_COUNT as usize],
}

impl SunSprite {
    /// Builds the quad for a map's sun, or `None` when it is degenerate.
    ///
    /// `sun_direction` is the map's own `(cos a, 0, sin a)` — **not** already
    /// negated. `half_extent` is `sun_size × 25000`, and `radius` the shell's.
    ///
    /// # `None` is a DIVERGENCE from the client, and it is deliberate
    ///
    /// `V1 = cross(up, dir)` collapses to the zero vector only when `dir` is
    /// exactly parallel to [`SPRITE_UP`]. A decoded sun angle never gets
    /// there: at **angle byte 64 or 192** (a sun at the zenith) the `f32`
    /// cosine is about `-4.4e-8`, not zero, so the cross product is tiny but
    /// not zero and the sprite is built, as the client builds it (its `u` axis
    /// flips across the zenith). `None` is only for an exactly zero or
    /// non-finite length: the client has no guard, and its sun build would
    /// normalise unconditionally and write four non-finite vertices.
    ///
    /// Eden refuses instead. A `NaN` position is not a behaviour worth
    /// reproducing — it is undefined at the driver and can take a whole frame
    /// with it — so the sun is dropped and the rest of the sky draws. Recorded
    /// here rather than silently clamped, because a clamp would put the sun a
    /// hair off the zenith and look like a decode error.
    ///
    /// No decoded angle reaches the exact zero, so the refusal guards a
    /// direction passed in from elsewhere.
    #[must_use]
    pub fn build(sun_direction: [f32; 3], half_extent: f32, radius: f32) -> Option<Self> {
        // The sun build's negation, done here so a caller passes the vector it
        // already holds and cannot invert the sign by accident.
        let dir = [-sun_direction[0], -sun_direction[1], -sun_direction[2]];
        let across = unit(cross(SPRITE_UP, dir))?;
        let down = unit(cross(dir, across))?;
        if !half_extent.is_finite() || !radius.is_finite() {
            return None;
        }

        let a = scale(across, half_extent);
        let b = scale(down, half_extent);
        let p = scale(dir, radius);
        let corner = |sa: f32, sb: f32, u: f32, v: f32| ShellVertex {
            position: [
                sa.mul_add(a[0], p[0]) + sb * b[0],
                sa.mul_add(a[1], p[1]) + sb * b[1],
                sa.mul_add(a[2], p[2]) + sb * b[2],
            ],
            diffuse: SPRITE_DIFFUSE,
            texcoord: [u, v],
        };
        Some(Self {
            vertices: [
                corner(-1.0, 1.0, 0.0, 0.0),
                corner(1.0, 1.0, 1.0, 0.0),
                corner(-1.0, -1.0, 0.0, 1.0),
                corner(1.0, -1.0, 1.0, 1.0),
            ],
        })
    }

    /// The four corners, in the client's own order.
    #[must_use]
    pub const fn vertices(&self) -> &[ShellVertex; SPRITE_VERTEX_COUNT as usize] {
        &self.vertices
    }

    /// The vertices as the 24-byte-stride image, identical in layout to
    /// [`SkyShell::vertex_bytes`].
    #[must_use]
    pub fn vertex_bytes(&self) -> Vec<u8> {
        vertex_bytes(&self.vertices)
    }

    /// [`SPRITE_INDICES`] as little-endian `u16`.
    #[must_use]
    pub fn index_bytes(&self) -> Vec<u8> {
        index_bytes(&SPRITE_INDICES)
    }

    /// The renderer-neutral shape of the quad.
    ///
    /// A third `MeshDesc` construction site, and it is inside `eden-assets`
    /// for the reason [`SkyShell::mesh_desc`] spells out: the geometry is
    /// generated here, owns its bytes, carries no lifetime into the seam and
    /// exposes no parser type. Building it in `eden-client` instead would move
    /// the temptation one crate over, which is exactly what that section says
    /// not to do.
    #[must_use]
    pub fn mesh_desc(&self) -> MeshDesc {
        MeshDesc {
            vertex_count: u32::from(SPRITE_VERTEX_COUNT),
            stride: VERTEX_STRIDE,
            position_offset: POSITION_OFFSET,
            group_offset: None,
            // Format 0x109 has no normal, and the sun material is
            // fixed-function with no lighting.
            normal_offset: None,
            texcoord0_offset: NonZeroU16::new(TEXCOORD0_OFFSET),
            texcoord1_offset: None,
            texcoord2_offset: None,
            texcoord3_offset: None,
            texcoord4_offset: None,
            texcoord5_offset: None,
            tangent_offset: None,
            bitangent_offset: None,
            index_count: SPRITE_INDEX_COUNT,
            index_width: 2,
        }
    }
}

/// The overhead cloud sheet's world radius: a literal in the client's disc
/// builder, **not** the sky shell's radius.
pub const SHEET_RADIUS: f32 = 28072.0;

/// Rings after the centre vertex, `t = r / 6` for `r` in `0..7`.
pub const SHEET_RING_COUNT: u16 = 7;

/// One centre vertex plus [`SHEET_RING_COUNT`] rings of [`SEGMENT_COUNT`]: 169.
pub const SHEET_VERTEX_COUNT: u16 = 1 + SHEET_RING_COUNT * SEGMENT_COUNT;

/// The centre fan (24 triangles, degenerate in the client too) plus six bands
/// of 23 quads: 900.
pub const SHEET_INDEX_COUNT: u32 =
    SEGMENT_COUNT as u32 * 3 + (SHEET_RING_COUNT as u32 - 1) * QUAD_COUNT as u32 * 6;

const _: () = assert!(SHEET_VERTEX_COUNT == 169 && SHEET_INDEX_COUNT == 900);

/// The environment cloud sheet: a flat disc at `z = 0` (the renderer lifts
/// it to `-altitude`), centred on the camera's xy, white with a vertex alpha
/// that falls as `1 - t^2` from the centre to the rim. One mesh serves every
/// cloud.
///
/// The client's disc: a white centre vertex, then rings `r = 0..7` of 24
/// vertices with `t = r / 6`, radius `t * 28072`, uv radius `t * 0.5`, angle
/// `(q + q) * pi` with `q = j / 23` (every step rounded to `f32`; step 23
/// repeats step 0's position, the uv seam), position and uv the radii times
/// the `f32` cosine and sine, alpha `trunc((1 - t^2) * 255)`: 255, 247, 226,
/// 191, 141, 77, 0. Ring 0 sits at the origin, so the centre fan
/// `(0, j + 1, j + 2)`, `(0, 24, 1)` is degenerate, in the client too; each
/// band's quad is `(r0+j+1, r1+j+2, r0+j+2), (r0+j+1, r1+j+1, r1+j+2)`.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudSheet {
    vertices: Vec<ShellVertex>,
    indices: Vec<u16>,
}

impl CloudSheet {
    /// The client's sheet geometry. It takes no input: every number is a
    /// literal in the client's disc builder.
    #[must_use]
    pub fn build() -> Self {
        let mut vertices = Vec::with_capacity(usize::from(SHEET_VERTEX_COUNT));
        vertices.push(ShellVertex {
            position: [0.0; 3],
            diffuse: 0xFFFF_FFFF,
            texcoord: [0.0; 2],
        });
        let last = f32::from(SHEET_RING_COUNT - 1);
        for r in 0..SHEET_RING_COUNT {
            let t = f32::from(r) / last;
            let (world, uv) = (t * SHEET_RADIUS, t * 0.5);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the client's own u8 truncation of a clamped 0..=255"
            )]
            let alpha = ((1.0 - t * t) * 255.0).clamp(0.0, 255.0) as u32;
            let diffuse = (alpha << 24) | 0x00FF_FFFF;
            for i in 0..SEGMENT_COUNT {
                // `j / 23` doubled, then times pi, each step rounded to f32.
                let q = f32::from(i) / ANGLE_DIVISOR;
                let angle = (q + q) * core::f32::consts::PI;
                let (s, c) = angle.sin_cos();
                vertices.push(ShellVertex {
                    position: [world * c, world * s, 0.0],
                    diffuse,
                    texcoord: [uv * c, uv * s],
                });
            }
        }
        let mut indices = Vec::with_capacity(SHEET_INDEX_COUNT as usize);
        for j in 0..QUAD_COUNT {
            indices.extend_from_slice(&[0, j + 1, j + 2]);
        }
        indices.extend_from_slice(&[0, SEGMENT_COUNT, 1]);
        for r in 0..SHEET_RING_COUNT - 1 {
            let (r0, r1) = (r * SEGMENT_COUNT, (r + 1) * SEGMENT_COUNT);
            for j in 0..QUAD_COUNT {
                indices.extend_from_slice(&[
                    r0 + j + 1,
                    r1 + j + 2,
                    r0 + j + 2,
                    r0 + j + 1,
                    r1 + j + 1,
                    r1 + j + 2,
                ]);
            }
        }
        Self { vertices, indices }
    }

    /// The vertices as the 24-byte-stride image, the shell's layout.
    #[must_use]
    pub fn vertex_bytes(&self) -> Vec<u8> {
        vertex_bytes(&self.vertices)
    }

    /// The indices as little-endian `u16`.
    #[must_use]
    pub fn index_bytes(&self) -> Vec<u8> {
        index_bytes(&self.indices)
    }

    /// The renderer-neutral shape, format `0x109` like the shell and the sun.
    #[must_use]
    pub fn mesh_desc(&self) -> MeshDesc {
        MeshDesc {
            vertex_count: u32::from(SHEET_VERTEX_COUNT),
            stride: VERTEX_STRIDE,
            position_offset: POSITION_OFFSET,
            group_offset: None,
            normal_offset: None,
            texcoord0_offset: NonZeroU16::new(TEXCOORD0_OFFSET),
            texcoord1_offset: None,
            texcoord2_offset: None,
            texcoord3_offset: None,
            texcoord4_offset: None,
            texcoord5_offset: None,
            tangent_offset: None,
            bitangent_offset: None,
            index_count: SHEET_INDEX_COUNT,
            index_width: 2,
        }
    }
}

/// `v / |v|`, or `None` when that is not a finite unit vector.
///
/// The `None` is the whole of [`SunSprite::build`]'s degenerate case: the
/// client divides unconditionally and this refuses. See that function.
fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len_sq = v[0].mul_add(v[0], v[1].mul_add(v[1], v[2] * v[2]));
    if !len_sq.is_finite() || len_sq <= 0.0 {
        return None;
    }
    let len = len_sq.sqrt();
    let out = [v[0] / len, v[1] / len, v[2] / len];
    out.iter().all(|c| c.is_finite()).then_some(out)
}

#[cfg(test)]
mod tests;
