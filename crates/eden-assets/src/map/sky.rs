//! Sky, cloud, haze and wind parameters authored in a map's `Environment` chunk.
//!
//! A map's sky is authored in **one** top-level map chunk:
//! [`ChunkTag::Environment`](super::ChunkTag::Environment),
//! `baseId` 9 (raw chunk id `0x2000_0009` — stage nibble 2, see
//! [`super::ChunkId`]). Its payload is a self-contained little container with
//! its own magic and version, holding thirteen tagged sub-chunks; the sky's
//! own sub-chunk is **tag 5**.
//!
//! This module walks that container and decodes the seven record arrays that
//! carry sky-, lighting-, post- and water-related parameters — skies (tag 5),
//! cloud sheets (tag 0), **the post block (tag 1, [`EffectRecord`])**, haze
//! (tag 2), **lights (tag 3)**, **water (tag 6)** and wind (tag 7) — plus the
//! two records that say *which* of them each zone selects: the map-wide
//! defaults (tag 8) and the per-zone environment volumes (tag 9). Sub-chunk 4
//! (sounds) is walked but not decoded; its record count is kept so a zone's
//! selector indices can be range-checked. Sub-chunks 11 and 12 are read
//! leniently — see [`EnvironmentChunk::parse`].
//!
//! # Tag 6 is the water, and `baseId 6` is not
//!
//! The numeral six names two unrelated things in a map container.
//! [`WaterRecord`] — this chunk's tag 6, 57 bytes — carries the plane height,
//! the bob and every shading parameter. The top-level chunk *called* `Water`
//! (`baseId 6`, [`crate::map::water_shore`]) carries a reflection-detail flag
//! and 32 noise-texture names, and no geometry at all.
//!
//! # The light array is only *half* of a `light`
//!
//! [`LightRecord`] is tag 3's 8-byte record and it decodes to an ambient
//! colour and intensity, then a directional colour and intensity. A whole
//! light also needs the sun angle, which is **not in this array**: it comes
//! from the tag-8 defaults record's trailing byte, already decoded as
//! [`GlobalRecord::sun_angle_raw`]. A consumer wanting the whole light needs
//! both records, which is the reason tag 3 is decoded here rather than in a
//! module of its own.
//!
//! # Scope: this is the **map**'s lighting, and it is not the pregame's
//!
//! The map's light array is not where the pregame scene's lights come from.
//!
//! Tag-3 lights are **map machinery**, reached only through the zone
//! selectors. The pregame scene uses none of them; only the water.
//!
//! The pregame scene's lights come from a **different, unparsed source**:
//! every model carries its own light table in its `0x0FA0` geometry header —
//! a `u8` count at **`+0x30`**, then `count * 0x1C` bytes from `+0x54`. A
//! sibling per-keyframe colour/intensity/attenuation animation table sits at
//! header `+0x50`. Eden **already walks both and decodes neither**: they are
//! [`GeometryHeader::lights_count`](crate::material::GeometryHeader::lights_count)
//! and `table_18_count`.
//!
//! The two sources are **not competing conventions**. A model's lights and a
//! map's both land in the **same global light zone**, so they **add** to one
//! another, and neither supersedes the other. [`EnvLightZone`]'s `Fill` and
//! `Sun` are zones this container's own light creates on top of that, not a
//! replacement for it.
//!
//! What this module claims, then, is exactly: it parses the **map
//! `Environment` chunk's** light array. Nothing here is the pregame's lighting
//! path, and nothing here should be wired to one.
//!
//! Nothing here renders, animates or simulates. The per-frame behaviour
//! (cloud scroll accumulators, the two shells' draw order, the haze
//! reconciliation at the horizon) belongs to whatever owns the frame loop.
//!
//! # Format
//!
//! - the container: magic + version + 13 sub-chunk kinds;
//! - the sub-chunk framing (bare `u8 tag`, at stage 1);
//! - the sky array, tag 5, 15-byte and 16-byte records;
//! - the cloud array, tag 0, 10-byte records;
//! - the light array, tag 3, 8-byte records, each record two lights;
//! - the colour byte order, and each colour as three floats;
//! - the zone-vertex array, tag 12.
//!
//! # Sub-chunk framing: the size field is a property of the *stage*
//!
//! **The format has a size field. This container is read at a stage that does
//! not use it.** The shorthand "these sub-chunks have no size" is true here
//! and false one layer up.
//!
//! - stage **0 or 2**: `u8 tag` then a `u32 size`;
//! - **any other stage**: the tag byte alone.
//!
//! **This container is read at stage 1**, so its sub-chunk headers are one
//! byte wide: `u8 tag` and then the `u16` count immediately.
//!
//! The map's *top-level* chunks are the other layer and **do** carry a size —
//! `ChunkTag::Environment` is stage nibble 2.
//!
//! So anything below that says "no size field" means *at this stage*. A second
//! consumer of the chunk header must carry its own stage with it; it cannot
//! inherit this module's conclusion.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** [`MIN_PAYLOAD_LEN`] = **174 bytes**: the
//!    8-byte header, then eight counted sub-chunks (tags 0..=7) holding
//!    **one record each**, the fixed 18-byte defaults sub-chunk (tag 8,
//!    `1 + 17`), and an empty zone sub-chunk (`1 + 2`). Every sub-chunk is
//!    mandatory and they must appear in ascending tag order. The arrays cannot
//!    be empty either: the defaults record names an index in all eight and all
//!    eight are range-checked, so record `0` — the neutral "none" slot — must
//!    exist in each.
//! 2. **Maximum allocation.** Seven `Vec`s of fixed-size records plus one of
//!    zone records. Every count is a `u16` validated with
//!    [`eden_core::Cursor::bounded_count`] against the bytes actually
//!    remaining *before* the `Vec` is sized: an array claiming more records
//!    than its own bytes could hold is
//!    [`eden_core::CursorErrorKind::ImplausibleCount`] and nothing is
//!    allocated. There is no field that multiplies another, and no count is
//!    read twice.
//!
//!    The record count is therefore bounded by `input.len() / 4` (wind, the
//!    smallest stride). **The heap bound is not `input.len()`, because the
//!    decoded records are wider than their on-disk form**: wind is 4 bytes on
//!    disk and 16 in memory, the worst of the decoded records (an effect
//!    record is 6 on disk, 16 in memory). The arrays are disjoint
//!    regions of the input, so the total is bounded by
//!    `4 * input.len()` — an all-wind payload being the worst case. The
//!    per-record factors are pinned by
//!    `decoded_records_are_wider_than_their_on_disk_form`, so adding a field
//!    to a record cannot move this bound silently.
//! 3. **Truncation.** Any short read is a hard [`EnvError::Cursor`]. It does
//!    not panic and it is not recovered from: a partial environment is
//!    discarded whole. A truncation that happens to land on a tag byte
//!    surfaces as [`EnvError::UnexpectedTag`] instead, which is the same
//!    all-or-nothing outcome.
//! 4. **Unknown version.** The 32-bit version word's **low 16 bits must be
//!    `0x0010`**; anything else is [`EnvError::UnsupportedVersion`]. The
//!    **high 16 bits select the sky record size**: zero means 15-byte records,
//!    non-zero means 16-byte records whose extra trailing byte carries the sky
//!    haze bias. This is the only format switch in the container.
//! 5. **Invalid offset.** There are no offsets in this format — and *at this
//!    stage* no lengths either. A sub-chunk states only its tag and, where it
//!    has an array, a `u16` count; its extent is `2 + count * stride` and
//!    nothing else, all consumed through a [`eden_core::Cursor`]. Since no
//!    sub-chunk here declares an extent, none can declare a wrong one: the
//!    only way to desynchronise the walk is a bad count or a bad stride, and
//!    both surface at the next tag byte as [`EnvError::UnexpectedTag`] rather
//!    than being followed. (At stage 0/2 there *is* a length and it must be
//!    bounds-checked — see the framing section.)
//!
//! # Selector checks
//!
//! Selector indices are range-checked and reported as
//! [`EnvError::SelectorOutOfRange`], and the whole environment is discarded.

use std::fmt;

use eden_core::{Cursor, CursorError};

/// The `Environment` chunk payload's own 4-byte magic, read as a
/// little-endian `u32`.
///
/// A payload that does not start with it is not an environment.
pub const ENV_MAGIC: u32 = 0x9299_1030;

/// The value the version word's low 16 bits must hold.
pub const ENV_VERSION_LOW: u16 = 0x0010;

/// On-disk size of a sky record when the version word's high half is zero.
pub const SKY_RECORD_LEN_V0: usize = 15;

/// On-disk size of a sky record when the version word's high half is
/// non-zero: [`SKY_RECORD_LEN_V0`] plus one trailing byte carrying
/// [`SkyRecord::haze_bias`].
pub const SKY_RECORD_LEN_V1: usize = 16;

/// On-disk size of a cloud-sheet record (sub-chunk tag 0).
pub const CLOUD_RECORD_LEN: usize = 10;

/// On-disk size of an effect record (sub-chunk tag 1), decoded by
/// [`EffectRecord`].
pub const EFFECT_RECORD_LEN: usize = 6;

/// On-disk size of a haze record (sub-chunk tag 2).
pub const HAZE_RECORD_LEN: usize = 19;

/// On-disk size of a light record (sub-chunk tag 3), decoded by
/// [`LightRecord`].
pub const LIGHT_RECORD_LEN: usize = 8;

/// On-disk size of a sound record (sub-chunk tag 4). Walked, not decoded.
pub const SOUND_RECORD_LEN: usize = 2;

/// On-disk size of a water record (sub-chunk tag 6), decoded by
/// [`WaterRecord`]. `0x39`.
pub const WATER_RECORD_LEN: usize = 57;

/// On-disk size of a wind record (sub-chunk tag 7).
pub const WIND_RECORD_LEN: usize = 4;

/// On-disk size of the map-wide defaults record (sub-chunk tag 8): eight
/// selector indices plus one trailing angle byte.
pub const GLOBAL_RECORD_LEN: usize = 17;

/// On-disk size of a per-zone environment volume record (sub-chunk tag 9).
pub const ZONE_RECORD_LEN: usize = 32;

/// The smallest payload [`EnvironmentChunk::parse`] can accept: the 8-byte
/// header, then the ten mandatory sub-chunks with **one** record in each of
/// the eight arrays and no zones, at the 15-byte sky stride.
///
/// The arrays cannot be empty. The map-wide defaults record always names one
/// index in each of the eight arrays, and the client range-checks all eight
/// (`count <= index` is a hard failure), so index `0` only validates when a
/// record `0` exists. Record `0` is therefore the neutral "none" slot, and
/// absence is expressed by the flag word ([`Selectors::flags`]) rather than by
/// an empty array.
///
/// Derived rather than written down, so it cannot drift from the strides
/// above: 8 header bytes, eight counted sub-chunks each carrying a 1-byte
/// header, a `u16` count and one record (`8 * 3 + 121`), then the defaults
/// sub-chunk (`1 + 17`) and an empty zone sub-chunk (`1 + 2`). It comes to
/// **174**.
///
/// **Tag 5's stride is version-dependent**, so this is the minimum at
/// [`SKY_RECORD_LEN_V0`] — the smaller of the two. A payload whose version
/// selects [`SKY_RECORD_LEN_V1`] has a floor one byte higher (175), which
/// still clears this one, so a single constant is a sound lower bound for
/// both. It is documentation and a test anchor only: [`EnvironmentChunk::parse`]
/// never gates on it, and rejects a short payload through the cursor instead.
///
/// The smallest retail `Environment` payload is 178 bytes. **Those four extra
/// bytes are not slack.** This constant counts only what
/// [`EnvironmentChunk::parse`] consumes, and the walk stops after tag 9; a
/// complete payload continues with tag 11 (a 1-byte tag and a `u16` count)
/// and a 1-byte `0xFF` terminator.
/// `174 + 3 + 1 = 178`, so a real minimal map has **zero** true headroom over its
/// own floor — the apparent margin is exactly the structure this parser skips.
/// Do not cite it as safety margin.
///
/// A `1 + 4` sub-chunk header would put the floor at 214 and reject every
/// real map with small arrays.
pub const MIN_PAYLOAD_LEN: usize = 8
    + 8 * (SUBCHUNK_HEADER_LEN + 2)
    + CLOUD_RECORD_LEN
    + EFFECT_RECORD_LEN
    + HAZE_RECORD_LEN
    + LIGHT_RECORD_LEN
    + SOUND_RECORD_LEN
    + SKY_RECORD_LEN_V0
    + WATER_RECORD_LEN
    + WIND_RECORD_LEN
    + (SUBCHUNK_HEADER_LEN + GLOBAL_RECORD_LEN)
    + (SUBCHUNK_HEADER_LEN + 2);

/// Bytes of sub-chunk header before every record array: the tag byte, and
/// nothing else.
///
/// This container is read at stage **1**. This constant is the header width
/// *at that stage*, not a constant of the chunk framing — stages 0 and 2 add a
/// `u32 size` and belong to the top-level chunk layer. See the module docs'
/// framing section.
const SUBCHUNK_HEADER_LEN: usize = 1;

/// Fixed-point scale for the many `u8` fields: `2^-8`, so `v / 256.0` is exact
/// in `f32`.
fn q8(v: u8) -> f32 {
    f32::from(v) / 256.0
}

/// Fixed-point scale for the two cloud scroll rates: `raw * 2^-15 - 1.0`.
/// Every `u16` is exactly representable in `f32`, so the whole expression is
/// exact and `0x8000` decodes to precisely `0.0`.
fn q15_biased(v: u16) -> f32 {
    f32::from(v) / 32768.0 - 1.0
}

/// A byte-encoded angle: `v * 2*pi / 256`. Dividing `f32::consts::TAU` by 256
/// is exact (a power of two).
fn angle256(v: u8) -> f32 {
    f32::from(v) * (std::f32::consts::TAU / 256.0)
}

/// An index into the map's wide-string table, which this module does not own.
///
/// The `Environment` chunk stores every texture and sound filename as a
/// `u16` index into the map's wide-string table. `0xFFFF` means "absent".
///
/// Resolving one to a filename is deliberately out of scope here: this module
/// is given the chunk's bytes and nothing else.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StringIndex(u16);

impl StringIndex {
    /// The "absent" sentinel (`0xFFFF`).
    pub const ABSENT: u16 = 0xFFFF;

    /// Wraps a raw `u16`, mapping the `0xFFFF` sentinel to `None`.
    #[must_use]
    pub const fn new(raw: u16) -> Option<Self> {
        if raw == Self::ABSENT {
            None
        } else {
            Some(Self(raw))
        }
    }

    /// The raw index, for a caller that owns the string table.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for StringIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "string[{}]", self.0)
    }
}

/// One authored sky.
///
/// Field order below does not follow the on-disk record, which interleaves its
/// scalars and its string indices.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SkyRecord {
    /// Record byte 0. Drives the **second** (cloud) shell's uniform scale: it
    /// is drawn at `0.5 + 0.5 * min(s, 0.95)` times the shell radius, so the
    /// two cloud layers parallax as the camera climbs. Range `[0, 255/256]`.
    pub cloud_shell_scale: f32,
    /// Record byte 15 — **only present in 16-byte records**; `0.0` for 15-byte
    /// ones. Subtracted from the shell's fog factor.
    pub haze_bias: f32,
    /// Record byte 9. The elevation over which the sky fades out of the haze
    /// colour: the shell's fog factor is `((1 - v) / height)^2 - bias`. **`0.0`
    /// is meaningful** — `1e8` stands in for `1/height^2`, saturating the
    /// factor, which is the authored "no sky haze at all" switch.
    pub haze_height: f32,
    /// Record bytes 1..3. The atmosphere ramp texture: a 1-D elevation gradient
    /// that carries the zone's identity.
    pub ramp_texture: Option<StringIndex>,
    /// Record bytes 3..5. Cloud layer 1, drawn on the atmosphere shell.
    pub cloud_texture_0: Option<StringIndex>,
    /// Record bytes 5..7. Cloud layer 2. Its presence is what gates the second
    /// shell entirely.
    pub cloud_texture_1: Option<StringIndex>,
    /// Record bytes 10..12. Layer 1's azimuthal scroll rate, `[-1, 1)` in steps
    /// of `1/32768`; `0x8000` on disk is exactly zero. Sign is meaningful: it
    /// is the direction of rotation.
    pub cloud_scroll_0: f32,
    /// Record bytes 12..14. Layer 2's scroll rate.
    pub cloud_scroll_1: f32,
    /// Record byte 14, times `25000.0`: the sun sprite's half-extent in world
    /// units. Zero suppresses the sun.
    pub sun_size: f32,
    /// Record bytes 7..9. The sun sprite texture. Absent also suppresses the
    /// sun.
    pub sun_texture: Option<StringIndex>,
}

impl SkyRecord {
    /// Decodes one record. `bytes` must be at least [`SKY_RECORD_LEN_V0`]
    /// long; byte 15 is read only when `bytes.len() >= SKY_RECORD_LEN_V1`.
    fn read(cur: &mut Cursor<'_>, stride: usize) -> Result<Self, CursorError> {
        let cloud_shell_scale = q8(cur.u8()?);
        let ramp_texture = StringIndex::new(cur.u16_le()?);
        let cloud_texture_0 = StringIndex::new(cur.u16_le()?);
        let cloud_texture_1 = StringIndex::new(cur.u16_le()?);
        let sun_texture = StringIndex::new(cur.u16_le()?);
        let haze_height = q8(cur.u8()?);
        let cloud_scroll_0 = q15_biased(cur.u16_le()?);
        let cloud_scroll_1 = q15_biased(cur.u16_le()?);
        let sun_size = q8(cur.u8()?);
        let haze_bias = if stride >= SKY_RECORD_LEN_V1 {
            q8(cur.u8()?)
        } else {
            0.0
        };
        Ok(Self {
            cloud_shell_scale,
            haze_bias,
            haze_height,
            ramp_texture,
            cloud_texture_0,
            cloud_texture_1,
            cloud_scroll_0,
            cloud_scroll_1,
            sun_size,
            sun_texture,
        })
    }

    /// The fog pair of the sky shell, from exactly these two fields.
    ///
    /// `x` is `1 / height^2`, with `1e8` substituted when `height` is zero —
    /// the authored "clear sky" switch, which saturates the shell's fog
    /// factor so no haze colour reaches the sky at all. `y` is `-bias`.
    ///
    /// Kept here rather than in a renderer because the zero case is a trap: a
    /// naive `1.0 / (h * h)` yields `+inf`, which is not what the game draws
    /// and does not survive interpolation the same way.
    #[must_use]
    pub fn haze_scale(self) -> (f32, f32) {
        let x = if self.haze_height == 0.0 {
            1e8
        } else {
            1.0 / (self.haze_height * self.haze_height)
        };
        (x, -self.haze_bias)
    }
}

/// One authored overhead cloud sheet.
///
/// This is a **separate subsystem** from the sky shell's cloud layers — a
/// flat, world-locked, fading disc drawn under the sky, not on it. It is the
/// only sky-adjacent thing driven by the map's wind vector.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CloudRecord {
    /// Record byte 0. Peak alpha, before the altitude-difference fade and the
    /// zone blend weight.
    pub max_opacity: f32,
    /// Record byte 1. Its use is unknown.
    pub unknown_1: f32,
    /// Record bytes 2..6, an unsigned 32-bit value converted straight to `f32`.
    /// Positive-up: the sheet is placed at world `z = -altitude`.
    pub altitude: f32,
    /// Record byte 6, decoded as `1 + b * 15/256` — note the `+1` bias and the
    /// `15/256` step, not `1/256`. Scales the sheet's texture transform.
    pub uv_scale: f32,
    /// Record byte 7. Scroll rate, blended across the selected zones and then
    /// driven **along the map's wind direction**.
    pub scroll_rate: f32,
    /// Record bytes 8..10. The sheet texture. Absent means this zone has no
    /// overhead sheet, and none is drawn.
    pub texture: Option<StringIndex>,
}

impl CloudRecord {
    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let max_opacity = q8(cur.u8()?);
        let unknown_1 = q8(cur.u8()?);
        #[allow(
            clippy::cast_precision_loss,
            reason = "reproduces the client's own (float)(unsigned) conversion, \
                      rounding included; a lossless widening would be a different value"
        )]
        let altitude = cur.u32_le()? as f32;
        let uv_scale = f32::from(cur.u8()?) * (15.0 / 256.0) + 1.0;
        let scroll_rate = q8(cur.u8()?);
        let texture = StringIndex::new(cur.u16_le()?);
        Ok(Self {
            max_opacity,
            unknown_1,
            altitude,
            uv_scale,
            scroll_rate,
            texture,
        })
    }
}

/// The floor of the global haze multiplier: `max(param, 0.1)`.
pub const HAZE_MULTIPLIER_FLOOR: f32 = 0.1;

/// One authored haze (fog) setting.
///
/// The same colour tints distant world geometry *and* the bottom rim of the
/// sky shell, which is how there is no seam at the
/// horizon. Anything that reads one of the two from a different source will
/// show that seam immediately.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HazeRecord {
    /// Record bytes 0..3, **in the on-disk order B, G, R** — byte 0 is blue.
    /// No alpha byte is authored here.
    ///
    /// `eden_client::map_content::sky::MapSky::haze_color` reads it, and feeds
    /// both the sky shell's horizon and the world's fog.
    ///
    /// Named `_bgr` for [`LightRecord::ambient_bgr`]'s reason: a consumer that
    /// wants the raw bytes gets them unreordered, and one that wants colour has
    /// to say which order it means.
    pub color_bgr: [u8; 3],
    /// Record bytes 3..7, unsigned 32-bit → `f32`. Assumed: the haze **start**
    /// distance.
    pub start: f32,
    /// Record bytes 7..11, unsigned 32-bit → `f32`. Assumed: the haze **end**
    /// distance; it is scaled by a global multiplier before use.
    pub end: f32,
    /// Record bytes 11..15, **signed** 32-bit → `f32`. The first height-haze
    /// argument, used **negated** (`-Z` is up).
    pub height_0: f32,
    /// Record bytes 15..19, **signed** 32-bit → `f32`. The second height-haze
    /// argument, also negated.
    pub height_1: f32,
}

impl HazeRecord {
    /// The fog operands: `xy` the depth haze, applied to **view-space depth**,
    /// `zw` the height haze (its own section below).
    ///
    /// `xy = (A, B)` such that `f = z_view * A + B`, clamped to `0..=1`, with the
    /// convention **`1` = clear, `0` = fully fogged**.
    ///
    /// # Haze arithmetic
    ///
    /// ```text
    /// enabled  = (end != 0.0) && (start <= end)
    /// B        = end / (end - start)
    /// A        = -1  / (end - start)
    /// ```
    ///
    /// It is applied to view-space z in the **vertex** stage, and the blend is
    /// `mix(fogColor.rgb, fragColor.rgb, clamp(v_fog, 0, 1))`. Reading `start`
    /// and `end` as distances is assumed — see the two fields. Swap them and the
    /// fog runs backwards, thickening as you approach.
    ///
    /// # Disabled is `(0, 1, 0, 0)`
    ///
    /// A record that is refused returns `[0.0, 1.0, 0.0, 0.0]`, so `f == 1`
    /// everywhere and the mix is a no-op, and a consumer needs no branch.
    ///
    /// # `start == end` is refused
    ///
    /// Equality would divide by zero — `+inf` for `B`, and `inf - z*inf` is a
    /// `NaN` fog factor. Eden treats that single case as disabled. A `NaN`
    /// reaching a shader is undefined at the driver and can take a whole frame
    /// with it.
    ///
    /// # `zw`: the height haze
    ///
    /// `[_, _, 1/d, top/d]` with `bottom = -height_0`, `top = -height_1`,
    /// `d = top - bottom`, and `[_, _, 0, 0]` when the height term is not
    /// armed ([`HazeRecord::height_haze_enabled`]). The consumer's rule, with
    /// `W` the game world position and `Zv` view depth:
    ///
    /// ```text
    /// depth  = Zv * x + y                      // depth haze, as above
    /// height = w - W.z * z                     // (top - W.z) / d
    /// near   = 1 - Zv * z / 2                  // 1 - Zv / (2d)
    /// f      = z > 0 ? max(min(depth, height), near) : depth
    /// ```
    ///
    /// Clear at or above elevation `height_0` and fully hazed at or below
    /// `height_1` (elevation is `-z`). The near ramp keeps the height term off
    /// anything within `2d` of the eye. Eden derives `1/(2d)` from `1/d` in the
    /// shader, because `zw` is all the room the block has.
    ///
    /// # Why one function returns both
    ///
    /// The height haze only applies while the depth haze is on. **So a record
    /// whose depth haze is refused gets no height haze either**, however its
    /// heights are armed. It returns `[0, 1, 0, 0]`.
    ///
    /// # The global multiplier is the caller's
    ///
    /// The gate and both operands see the scaled end, `end * multiplier`.
    /// Apply it first with [`HazeRecord::with_haze_multiplier`]; this function
    /// reads the record as given.
    #[must_use]
    pub fn fog_params(self) -> [f32; 4] {
        let span = self.end - self.start;
        if self.end == 0.0 || self.start > self.end || span <= 0.0 || !span.is_finite() {
            return [0.0, 1.0, 0.0, 0.0];
        }
        let [z, w] = self.height_params();
        [-1.0 / span, self.end / span, z, w]
    }

    /// The record with `end` scaled by the global haze multiplier, floored at
    /// [`HAZE_MULTIPLIER_FLOOR`]; `start` and the heights unchanged.
    ///
    /// The blended record is scaled after the zone blend, which is linear, so
    /// scaling a blended record is the same.
    #[must_use]
    pub fn with_haze_multiplier(self, multiplier: f32) -> Self {
        Self {
            end: self.end * multiplier.max(HAZE_MULTIPLIER_FLOOR),
            ..self
        }
    }

    /// `[1/d, top/d]` for an armed height term, else `[0, 0]`. See
    /// [`HazeRecord::fog_params`]' `zw`.
    fn height_params(self) -> [f32; 2] {
        if !self.height_haze_enabled() {
            return [0.0, 0.0];
        }
        let top = -self.height_1;
        let d = top - -self.height_0;
        // Both heights are i32-sourced, so an armed band is at least one unit
        // thick and `1/d` is finite.
        [1.0 / d, top / d]
    }

    /// Whether the **height** haze is armed for this map — the `zw` of
    /// [`HazeRecord::fog_params`], which also needs the depth haze on.
    ///
    /// It takes `bottom = -height_0`, `top = -height_1` and enables on
    /// `bottom < top`. Substituting the two negations, that is
    /// `height_0 > height_1` in stored terms — which is why this predicate
    /// looks inverted and is not.
    #[must_use]
    pub fn height_haze_enabled(self) -> bool {
        self.height_0 > self.height_1
    }

    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let b = cur.u8()?;
        let g = cur.u8()?;
        let r = cur.u8()?;
        #[allow(
            clippy::cast_precision_loss,
            reason = "reproduces the client's own (float)(unsigned)/(float)(int) conversions"
        )]
        let (start, end, height_0, height_1) = (
            cur.u32_le()? as f32,
            cur.u32_le()? as f32,
            cur.i32_le()? as f32,
            cur.i32_le()? as f32,
        );
        Ok(Self {
            // Stored AS THEY LIE, so the array is byte 0, 1, 2 — which under
            // the names above is `[b, g, r]`, not `[r, g, b]`. Writing the
            // latter reverses the storage instead of naming it.
            color_bgr: [b, g, r],
            start,
            end,
            height_0,
            height_1,
        })
    }
}

/// One authored lighting setting.
///
/// This is the map's **global** lighting — one ambient term and one
/// directional term, both authored per zone. It is not the map's `'LITE'`
/// chunk ([`ChunkTag::Light`](super::ChunkTag::Light), `baseId` 15), which
/// carries *placed* point lights and is a different subsystem entirely.
///
/// # Every one of the eight bytes
///
/// The record has no padding and no reserved field.
///
/// | Record byte | Field | Decode |
/// |---|---|---|
/// | 0..3 | [`ambient_bgr`](Self::ambient_bgr) | 3 raw bytes |
/// | 3 | [`ambient_intensity`](Self::ambient_intensity) | `b / 256` |
/// | 4..7 | [`color_bgr`](Self::color_bgr) | 3 raw bytes |
/// | 7 | [`intensity`](Self::intensity) | `b / 256` |
///
/// The first half is the light's ambient term; the second is its directional
/// light, whose direction is [`GlobalRecord::sun_direction`].
///
/// # The colour is **B, G, R**, not R, G, B
///
/// This module stores the bytes **as they lie on disk**, named `_bgr` so the
/// order cannot be misread, and does the reorder in
/// [`LightRecord::ambient_rgb`] / [`LightRecord::color_rgb`]. A consumer that
/// wants the raw bytes gets them unreordered; a consumer that wants colour gets
/// it named.
///
/// **Both three-byte colours in this chunk are B, G, R** (see
/// [`HazeRecord::color_bgr`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LightRecord {
    /// Record bytes 0..3. The ambient colour, **in the on-disk order B, G, R**
    /// — see the type docs.
    pub ambient_bgr: [u8; 3],
    /// Record byte 3, decoded as `b / 256`. The ambient term's scale. Range
    /// `[0, 255/256]`, so an authored ambient can never quite reach the full
    /// byte colour.
    pub ambient_intensity: f32,
    /// Record bytes 4..7. The directional light's colour, **B, G, R**.
    pub color_bgr: [u8; 3],
    /// Record byte 7, decoded as `b / 256`. The directional term's scale.
    ///
    /// It is used at two strengths: the main light and
    /// [`EnvLightZone::Sun`]'s light take it whole, while
    /// [`EnvLightZone::Fill`]'s white light takes `intensity * 0.35`. That
    /// `0.35` is not authored, and is reproduced by
    /// [`LightRecord::FILL_INTENSITY_SCALE`].
    pub intensity: f32,
}

impl LightRecord {
    /// The factor applied to [`LightRecord::intensity`] for the white light in
    /// [`EnvLightZone::Fill`].
    ///
    /// Applied to the *directional* intensity and paired with a fixed
    /// `{255, 255, 255}` colour rather than with [`LightRecord::color_bgr`].
    pub const FILL_INTENSITY_SCALE: f32 = 0.35;

    /// The ambient colour as three floats, **in R, G, B order**:
    /// `ambient_intensity * component / 255`.
    ///
    /// Two conversions are folded in and both are easy to get wrong alone:
    /// the on-disk bytes are reversed to R, G, B, and the divisor is **255**
    /// while the intensity's own divisor was **256**.
    #[must_use]
    pub fn ambient_rgb(self) -> [f32; 3] {
        scale_bgr(self.ambient_bgr, self.ambient_intensity)
    }

    /// The directional colour as three floats, in R, G, B order. See
    /// [`LightRecord::ambient_rgb`].
    #[must_use]
    pub fn color_rgb(self) -> [f32; 3] {
        scale_bgr(self.color_bgr, self.intensity)
    }

    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let ambient_bgr = [cur.u8()?, cur.u8()?, cur.u8()?];
        let ambient_intensity = q8(cur.u8()?);
        let color_bgr = [cur.u8()?, cur.u8()?, cur.u8()?];
        let intensity = q8(cur.u8()?);
        Ok(Self {
            ambient_bgr,
            ambient_intensity,
            color_bgr,
            intensity,
        })
    }
}

/// Reverses the bytes to R, G, B and scales each component by
/// `intensity / 255`.
fn scale_bgr(bgr: [u8; 3], intensity: f32) -> [f32; 3] {
    let [b, g, r] = bgr;
    [
        intensity * f32::from(r) / 255.0,
        intensity * f32::from(g) / 255.0,
        intensity * f32::from(b) / 255.0,
    ]
}

/// Which of the two light zones a draw call is lit by.
///
/// Both zones are built from **one** [`LightRecord`], so this enum selects
/// between two renderings of the same authored light rather than between two
/// authored lights.
///
/// The variant names describe what each zone *contains*.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u32)]
pub enum EnvLightZone {
    /// `0` — no zone; the un-zoned light applies, which has the authored colour,
    /// the authored intensity and [`GlobalRecord::sun_direction`].
    Unselected = 0,
    /// `1` — a **white** `{255, 255, 255}` directional light at
    /// [`LightRecord::FILL_INTENSITY_SCALE`] times the authored intensity. The
    /// authored colour does not reach this zone at all.
    Fill = 1,
    /// `2` — a directional light at the authored colour and full authored
    /// intensity, sharing the un-zoned light's direction and ambient term.
    Sun = 2,
}

/// Which of the four water materials a [`WaterRecord`] selects.
///
/// The selection:
///
/// ```text
/// t = 3; if (specular_intensity != 0.0) t = 4;
/// u = (bump_env_scale > 0.0) ? 2 : 1;
/// if (fresnel_const <= 0.0) t = u;
/// ```
///
/// The three floats it reads are [`WaterRecord::bump_env_scale`],
/// [`WaterRecord::fresnel_const`] and [`WaterRecord::specular_intensity`].
///
/// Value **`0`** stands for *no water drawn* and is not a variant here: this
/// enum is what an authored record *selects*.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u32)]
pub enum WaterTechnique {
    /// `1` — the plain pattern material. The fallback when neither
    /// [`WaterRecord::fresnel_const`] nor [`WaterRecord::bump_env_scale`] is
    /// positive.
    Pattern = 1,
    /// `2` — the bump-environment material, selected by a positive
    /// [`WaterRecord::bump_env_scale`] when `fresnel_const` is not positive.
    BumpEnv = 2,
    /// `3` — the Fresnel material, selected by a positive
    /// [`WaterRecord::fresnel_const`] with
    /// [`WaterRecord::specular_intensity`] exactly zero.
    Fresnel = 3,
    /// `4` — Fresnel plus the sun-glitter lobe, selected by a positive
    /// `fresnel_const` with a non-zero `specular_intensity`.
    FresnelGlitter = 4,
}

/// One authored water setting, from sub-chunk tag 6's 57-byte record.
///
/// # This is the water. The chunk *named* `Water` is not.
///
/// `baseId 6` — [`crate::map::water_shore`] — is a reflection-detail flag and
/// 32 noise-texture names. The plane, its height and every shading parameter
/// are here, in the `Environment` chunk.
///
/// The last two fields are [`WaterRecord::pattern_texture`] and
/// [`WaterRecord::perturb_texture`] (the two slots in order; not a
/// *"colour"* and a *"distortion"* texture).
///
/// # Field roles
///
/// The colours are in **B, G, R, A** byte order. The roles of `base_height`,
/// `bob_amplitude`, `bump_env_scale`, `fresnel_const` and `specular_intensity`
/// are known; the other five are assumed — see each field.
///
/// # The blend does not reach every field
///
/// The zone blend covers record bytes `+0x09` onward, up to the texture
/// indices. [`WaterRecord::base_height`] is **not blended**, so a map's water
/// height is not cross-faded between zones the way its colours are. `mode`,
/// `flags` and the textures are likewise untouched.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WaterRecord {
    /// Record byte 0. An enumerated mode, and the one validity test on this
    /// record: a value of 4 or more discards the whole environment. See
    /// [`WaterRecord::MODE_COUNT`] and [`EnvError::WaterMode`].
    ///
    /// What the four values mean is not known. They are not [`WaterTechnique`],
    /// which is computed from the floats.
    pub mode: u8,
    /// Record bytes 1..5 read as a `u32`, masked to its low three bits.
    ///
    /// **Read as four bytes, not one**: bytes 1..4 are one field and record
    /// byte 5 begins [`WaterRecord::base_height`]. `u8 flags; u8 pad[3]` would
    /// decode identically for every value kept but describes the wrong number
    /// of bytes.
    ///
    /// Only `raw & 7` is kept. Bits 1..2 are the reflect flags.
    ///
    /// What each bit means is not known.
    pub flags: u32,
    /// Record bytes 5..9. **The plane's height, negated.**
    ///
    /// The disc is moved to `z = 2 * sum * bob_amplitude - base_height` (`z`
    /// only). So a still surface sits at world `z = -base_height`, and the sign
    /// is not a convention this module chose. See
    /// [`WaterRecord::still_plane_z`].
    ///
    /// **Not blended between zones** — see the type docs.
    pub base_height: f32,
    /// Record bytes 9..13. Half the peak vertical swing of the whole disc.
    ///
    /// It is the multiplier in `2 * sum * amplitude`. There is **no per-vertex
    /// displacement**: the sum is a scalar and the entire plane translates by
    /// it, so this is a bob and not a surface ripple.
    pub bob_amplitude: f32,
    /// Record bytes 13..17. The UV scale of the perturbation layer.
    ///
    /// Assumed role. The applied factor is **×0.0005**, and **×0.001 for
    /// [`WaterTechnique::Pattern`]**.
    pub perturb_uv_scale: f32,
    /// Record bytes 17..21. Positive selects [`WaterTechnique::BumpEnv`] when
    /// [`WaterRecord::fresnel_const`] is not positive — the *role* is the
    /// branch, not the name.
    ///
    /// The applied factor is **×0.04**.
    pub bump_env_scale: f32,
    /// Record bytes 21..25. The perturbation layer's scroll rate.
    ///
    /// Assumed role: `dt × 0.02 × v`, **subtracted** along the flow vector —
    /// the opposite sign to
    /// [`WaterRecord::pattern_scroll_speed`], which is what makes the two
    /// layers shear rather than move together.
    pub perturb_scroll_speed: f32,
    /// Record bytes 25..29. The UV scale of the pattern layer (assumed); the
    /// applied factor is **×0.00025**.
    pub pattern_uv_scale: f32,
    /// Record bytes 29..33. The pattern layer's scroll rate (assumed):
    /// `dt × 0.01 × v`, **added** along the flow vector.
    pub pattern_scroll_speed: f32,
    /// Record bytes 33..37. Positive selects [`WaterTechnique::Fresnel`] or
    /// [`WaterTechnique::FresnelGlitter`]; not positive falls back to the
    /// bump-env test.
    pub fresnel_const: f32,
    /// Record bytes 37..41. Non-zero is what separates
    /// [`WaterTechnique::FresnelGlitter`] from [`WaterTechnique::Fresnel`].
    /// Note the branch tests `!= 0.0`, not `> 0.0`, unlike the other two.
    pub specular_intensity: f32,
    /// Record bytes 41..45. Assumed: the angular width of the sun-glitter lobe used by
    /// [`WaterTechnique::FresnelGlitter`].
    pub glitter_width: f32,
    /// Record bytes 45..49, in **B, G, R, A** order.
    ///
    /// A four-byte colour. Assumed: the depth-absorption tint.
    ///
    /// **The alpha is clamped at use, not at parse**, to `[1, 254]`, so the raw
    /// `0` and
    /// `255` reachable here are legal on disk and must not be rejected.
    pub absorption_bgra: [u8; 4],
    /// Record bytes 49..53, in **B, G, R, A** order. Assumed: it tints the
    /// pattern layer.
    pub pattern_bgra: [u8; 4],
    /// Record bytes 53..55. Index into the same string table every other record
    /// in this chunk indexes, `0xFFFF` meaning absent.
    ///
    /// Assumed: the **pattern** texture. It is the *first* of the two.
    pub pattern_texture: Option<StringIndex>,
    /// Record bytes 55..57. The second of the two, same sentinel and same
    /// table. Assumed: the perturbation texture.
    pub perturb_texture: Option<StringIndex>,
}

impl WaterRecord {
    /// How many [`WaterRecord::mode`] values are accepted: `0..4`.
    pub const MODE_COUNT: u8 = 4;

    /// Whether this record's [`WaterRecord::mode`] is accepted.
    ///
    /// A record failing this is only fatal **when a zone selects it**, since an
    /// unselected bad record is never read. [`EnvironmentChunk::parse`] applies
    /// exactly that scope.
    #[must_use]
    pub const fn mode_is_importable(self) -> bool {
        self.mode < Self::MODE_COUNT
    }

    /// The world `z` of the surface with the bob at zero phase-sum:
    /// `-base_height`.
    ///
    /// The full expression is `2 * sum * bob_amplitude - base_height`, and
    /// `sum` is zero at the start of the cycle. Kept here because
    /// the **negation** is the part a caller gets wrong, and because a caller
    /// that only needs a static plane should not have to own a phase.
    #[must_use]
    pub fn still_plane_z(self) -> f32 {
        -self.base_height
    }

    /// The material this record selects.
    ///
    /// Total: every record selects one. See [`WaterTechnique`] for the rule.
    #[must_use]
    pub fn technique(self) -> WaterTechnique {
        if self.fresnel_const > 0.0 {
            if self.specular_intensity == 0.0 {
                WaterTechnique::Fresnel
            } else {
                WaterTechnique::FresnelGlitter
            }
        } else if self.bump_env_scale > 0.0 {
            WaterTechnique::BumpEnv
        } else {
            WaterTechnique::Pattern
        }
    }

    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let mode = cur.u8()?;
        let flags = cur.u32_le()? & 0x7;
        let base_height = cur.f32_le()?;
        let bob_amplitude = cur.f32_le()?;
        let perturb_uv_scale = cur.f32_le()?;
        let bump_env_scale = cur.f32_le()?;
        let perturb_scroll_speed = cur.f32_le()?;
        let pattern_uv_scale = cur.f32_le()?;
        let pattern_scroll_speed = cur.f32_le()?;
        let fresnel_const = cur.f32_le()?;
        let specular_intensity = cur.f32_le()?;
        let glitter_width = cur.f32_le()?;
        let absorption_bgra = cur.array::<4>()?;
        let pattern_bgra = cur.array::<4>()?;
        let pattern_texture = StringIndex::new(cur.u16_le()?);
        let perturb_texture = StringIndex::new(cur.u16_le()?);
        Ok(Self {
            mode,
            flags,
            base_height,
            bob_amplitude,
            perturb_uv_scale,
            bump_env_scale,
            perturb_scroll_speed,
            pattern_uv_scale,
            pattern_scroll_speed,
            fresnel_const,
            specular_intensity,
            glitter_width,
            absorption_bgra,
            pattern_bgra,
            pattern_texture,
            perturb_texture,
        })
    }
}

/// One authored post-processing block (sub-chunk tag 1, 6 bytes): the values
/// of the bloom and the tint, applied every frame.
///
/// The record `Selectors::effect` names is used, index `0` included; bytes 0, 1
/// and 2 decode as `b / 256` and bytes 3..5 verbatim. Byte 0 is the bloom
/// amount, bytes 1 and 2 the tint's two terms, bytes 3..5 its colour.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EffectRecord {
    /// Record byte 0 / 256: the bloom amount. With post effects off the whole
    /// frame is scaled by it.
    pub bloom: f32,
    /// Record byte 1 / 256: the tint's desaturation term. `1.0` is neutral; the
    /// tint switches on below `0.98`.
    pub tint_b: f32,
    /// Record byte 2 / 256: the tint's colour amount. `0` is neutral.
    pub tint_a: f32,
    /// Record bytes 3..5 as authored, in the colour order **B, G, R**
    /// (see [`LightRecord`]).
    pub tint_colour_bgr: [u8; 3],
}

impl EffectRecord {
    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let bloom = q8(cur.u8()?);
        let tint_b = q8(cur.u8()?);
        let tint_a = q8(cur.u8()?);
        let tint_colour_bgr = [cur.u8()?, cur.u8()?, cur.u8()?];
        Ok(Self {
            bloom,
            tint_b,
            tint_a,
            tint_colour_bgr,
        })
    }
}

/// One authored wind setting.
///
/// The sky shell never reads this. The overhead cloud sheet, foliage sway,
/// cloth and water flow all do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WindRecord {
    /// Record byte 0 × `2*pi/256`, radians.
    pub azimuth: f32,
    /// Record byte 1 × `2*pi/256`, then **wrapped**: `2*pi` is subtracted when
    /// the result exceeds `pi/2`, putting the value in `(-3*pi/2, pi/2]`. That
    /// wrap is what makes the sign of `cos(elevation)` — and hence the direction
    /// of water flow — depend on the raw byte's band.
    pub elevation: f32,
    /// Record byte 2 / 256.
    pub blend: f32,
    /// Record byte 3 × `1000/256` = `3.90625`. Note this scale, not `1/256`:
    /// the range is `[0, 996.09]`.
    pub force: f32,
}

impl WindRecord {
    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let azimuth = angle256(cur.u8()?);
        let raw_elevation = angle256(cur.u8()?);
        let elevation = if raw_elevation > std::f32::consts::FRAC_PI_2 {
            raw_elevation - std::f32::consts::TAU
        } else {
            raw_elevation
        };
        let blend = q8(cur.u8()?);
        let force = f32::from(cur.u8()?) * (1000.0 / 256.0);
        Ok(Self {
            azimuth,
            elevation,
            blend,
            force,
        })
    }
}

/// The eight record indices every environment — the map-wide defaults and
/// each zone alike — uses to select its settings.
///
/// The index is also the *presence* flag: the flag word has one bit per
/// selector that is **non-zero**, so
/// record 0 of each array is the "none" slot. Bit 6 (`0x40`) is "this zone
/// carries a sky"; bit 0 (`0x01`) is "this zone carries a cloud sheet". There
/// is no bit 4 (`0x10`) — the sound selector maps to `0x20`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Selectors {
    /// Index into the cloud-sheet array (sub-chunk tag 0). Flag bit `0x01`.
    pub cloud: u16,
    /// Index into the effect array (tag 1, [`EffectRecord`]). Bit `0x02`.
    pub effect: u16,
    /// Index into the haze array (tag 2). Bit `0x04`.
    pub haze: u16,
    /// Index into the light array (tag 3). Bit `0x08`.
    pub light: u16,
    /// Index into the sound array (tag 4), not decoded here. Bit `0x20`.
    pub sound: u16,
    /// Index into the sky array (tag 5). Bit `0x40`.
    pub sky: u16,
    /// Index into the water array (tag 6), not decoded here. Bit `0x80`.
    pub water: u16,
    /// Index into the wind array (tag 7). Bit `0x100`.
    pub wind: u16,
}

impl Selectors {
    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        Ok(Self {
            cloud: cur.u16_le()?,
            effect: cur.u16_le()?,
            haze: cur.u16_le()?,
            light: cur.u16_le()?,
            sound: cur.u16_le()?,
            sky: cur.u16_le()?,
            water: cur.u16_le()?,
            wind: cur.u16_le()?,
        })
    }

    /// The flag word derived from these eight indices: one bit per non-zero
    /// selector.
    #[must_use]
    pub const fn flags(self) -> u32 {
        let mut f = 0u32;
        if self.cloud != 0 {
            f |= 0x001;
        }
        if self.effect != 0 {
            f |= 0x002;
        }
        if self.haze != 0 {
            f |= 0x004;
        }
        if self.light != 0 {
            f |= 0x008;
        }
        if self.sound != 0 {
            f |= 0x020;
        }
        if self.sky != 0 {
            f |= 0x040;
        }
        if self.water != 0 {
            f |= 0x080;
        }
        if self.wind != 0 {
            f |= 0x100;
        }
        f
    }
}

/// The map-wide default environment (sub-chunk tag 8), which every zone's
/// record starts as a copy of.
///
/// The defaults' selectors all count as present, index `0` included, so
/// [`Selectors::flags`] does **not** describe the defaults at runtime — see
/// [`EnvironmentChunk::defaults`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GlobalRecord {
    /// The eight selector indices.
    pub selectors: Selectors,
    /// Record byte 16, raw: **the sun's angle**, and the only thing in the
    /// whole map that positions the sun.
    ///
    /// It decodes as `b * 2*pi/256` and builds the sun's direction vector
    /// ([`GlobalRecord::sun_direction`]).
    ///
    /// It is authored **once per map**, in this record, never per zone, so
    /// every zone inherits this value from the defaults and blending it can
    /// only ever return it unchanged. That is the format-level reason there is
    /// exactly one fixed sun per map.
    pub sun_angle_raw: u8,
}

impl GlobalRecord {
    /// The sun's angle, `sun_angle_raw * 2*pi/256` radians.
    #[must_use]
    pub fn sun_angle(self) -> f32 {
        angle256(self.sun_angle_raw)
    }

    /// The sun's **direction of travel**:
    /// `(cos a, 0, sin a)`, with `a` = [`GlobalRecord::sun_angle`].
    ///
    /// This vector is **derived, never stored** — there is no direction in any
    /// on-disk record. The sky's sun sprite and the scene's sunlight both use
    /// it. Any reimplementation must compute it too, or the two suns disagree.
    ///
    /// Two properties that are easy to get wrong and are asserted in this
    /// module's tests: **`y` is always exactly zero**, and the up axis is
    /// `-Z`, so `z = sin a` is the sun's *elevation* term while `x = cos a`
    /// is its horizontal extent along a **fixed azimuth**. The sun sprite is
    /// then placed along `-direction`.
    ///
    /// The "elevation along a fixed azimuth" reading is assumed.
    #[must_use]
    pub fn sun_direction(self) -> [f32; 3] {
        let a = self.sun_angle();
        [a.cos(), 0.0, a.sin()]
    }

    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let selectors = Selectors::read(cur)?;
        let sun_angle_raw = cur.u8()?;
        Ok(Self {
            selectors,
            sun_angle_raw,
        })
    }
}

/// One per-zone environment volume (sub-chunk tag 9): a circular region of
/// the map and the settings that apply inside it.
///
/// Zones overlap deliberately. Every zone containing the camera is weighted,
/// **at most two** of the heaviest are kept, renormalised and cross-faded —
/// which is why a map may show two skies at once but never three.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ZoneRecord {
    /// The eight selector indices, record bytes 0..16.
    pub selectors: Selectors,
    /// Record bytes 16..20, signed 32-bit → `f32`. The volume centre's world
    /// X. A map-instance import offset, when one is supplied, is added to it.
    pub centre_x: f32,
    /// Record bytes 20..24, signed 32-bit → `f32`. World Y.
    pub centre_y: f32,
    /// Record bytes 24..28, unsigned 32-bit. Used **squared**, see
    /// [`ZoneRecord::inner_radius_sq`].
    pub inner_radius: u32,
    /// Record bytes 28..32, unsigned 32-bit, likewise used squared.
    pub outer_radius: u32,
}

impl ZoneRecord {
    /// The squared inner radius — `(inner_radius as f32)` squared, in that
    /// order.
    #[must_use]
    pub fn inner_radius_sq(self) -> f32 {
        #[allow(
            clippy::cast_precision_loss,
            reason = "reproduces the client's (float)(unsigned) conversion before squaring"
        )]
        let r = self.inner_radius as f32;
        r * r
    }

    /// The squared outer radius.
    #[must_use]
    pub fn outer_radius_sq(self) -> f32 {
        #[allow(
            clippy::cast_precision_loss,
            reason = "reproduces the client's (float)(unsigned) conversion before squaring"
        )]
        let r = self.outer_radius as f32;
        r * r
    }

    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let selectors = Selectors::read(cur)?;
        #[allow(
            clippy::cast_precision_loss,
            reason = "reproduces the client's own (float)(int) conversion"
        )]
        let (centre_x, centre_y) = (cur.i32_le()? as f32, cur.i32_le()? as f32);
        let inner_radius = cur.u32_le()?;
        let outer_radius = cur.u32_le()?;
        Ok(Self {
            selectors,
            centre_x,
            centre_y,
            inner_radius,
            outer_radius,
        })
    }
}

/// Record counts for the sub-chunk this module walks past without decoding.
/// Kept so a zone's selector indices can be range-checked in full.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct UndecodedCounts {
    /// Sound records (tag 4).
    pub sounds: u16,
}

/// A decoded `Environment` chunk payload, restricted to what the sky needs.
#[derive(Clone, PartialEq, Debug)]
pub struct EnvironmentChunk {
    /// The raw 32-bit version word. Its low half is always
    /// [`ENV_VERSION_LOW`]; its high half being non-zero is what selects
    /// 16-byte sky records.
    pub version: u32,
    /// Sub-chunk tag 5. Indexed by [`Selectors::sky`].
    pub skies: Vec<SkyRecord>,
    /// Sub-chunk tag 0. Indexed by [`Selectors::cloud`].
    pub clouds: Vec<CloudRecord>,
    /// Sub-chunk tag 2. Indexed by [`Selectors::haze`].
    pub hazes: Vec<HazeRecord>,
    /// Sub-chunk tag 3. Indexed by [`Selectors::light`].
    pub lights: Vec<LightRecord>,
    /// Sub-chunk tag 6. Indexed by [`Selectors::water`].
    ///
    /// **This is the map's water**, not [`crate::map::water_shore`]'s
    /// `baseId 6` chunk — see [`WaterRecord`].
    pub waters: Vec<WaterRecord>,
    /// Sub-chunk tag 7. Indexed by [`Selectors::wind`].
    pub winds: Vec<WindRecord>,
    /// Sub-chunk tag 1. Indexed by [`Selectors::effect`].
    pub effects: Vec<EffectRecord>,
    /// Counts for the arrays this module does not decode.
    pub undecoded: UndecodedCounts,
    /// Sub-chunk tag 8: the map-wide defaults every zone inherits.
    pub defaults: GlobalRecord,
    /// Sub-chunk tag 9, in file order.
    pub zones: Vec<ZoneRecord>,
    /// Per zone, parallel to [`EnvironmentChunk::zones`]: its boundary
    /// polygon from sub-chunk 12, empty for a
    /// circle volume. Read leniently past [`EnvironmentChunk::consumed_bytes`]:
    /// a tail that will not walk leaves every zone a circle.
    pub zone_polygons: Vec<Vec<[f32; 2]>>,
    /// Per zone: a sub-chunk 11 tag names it with flag bit 0 set, so the zone
    /// starts disabled. (The environment fade does not clear that flag; it
    /// copies a tagged volume's
    /// environment into another record, [`EnvironmentChunk::env_fade`].)
    pub zone_disabled: Vec<bool>,
    /// Sub-chunk 11's tags in file order, which the environment fade
    /// names ([`EnvironmentChunk::env_fade`]).
    pub zone_tags: Vec<EnvTag>,
    /// How many bytes of the payload the walk consumed — everything up to and
    /// including sub-chunk 9.
    ///
    /// The walk stops there (see [`EnvironmentChunk::parse`]), so this is the
    /// offset at which the *next* sub-chunk header begins. Exposed so a
    /// caller holding a real payload can check what actually follows: tag
    /// **11**, sub-chunk 10 having been retired.
    pub consumed_bytes: usize,
}

impl EnvironmentChunk {
    /// The environment fade, `(a, b, s)`.
    ///
    /// The time `s` has no effect. Tag `b` must name a volume, or nothing
    /// happens. The record tag `a` names (or the **defaults** when `a` names
    /// none, or names an index past the volumes) is overwritten with `b`'s
    /// environment. The volume's shape is kept. `a == b` only reselects.
    ///
    /// Eden holds the volumes as their [`Selectors`], so `a`'s selectors take
    /// `b`'s. Assumed: for the defaults target, a `b` selector of 0 (a volume's
    /// "inherit the defaults") keeps the defaults' own. Returns whether
    /// anything changed.
    pub fn env_fade(&mut self, a: u16, b: u16) -> bool {
        let find = |tag: u16| self.zone_tags.iter().find(|t| t.tag == tag).copied();
        let Some(source) = find(b).and_then(|t| self.zones.get(usize::from(t.index)).copied())
        else {
            return false;
        };
        let target = find(a)
            .map(|t| usize::from(t.index))
            .filter(|&i| i < self.zones.len());
        if target.is_some() && find(a).map(|t| t.index) == find(b).map(|t| t.index) {
            return false;
        }
        let from = source.selectors;
        if let Some(i) = target {
            let Some(zone) = self.zones.get_mut(i) else {
                return false;
            };
            zone.selectors = from;
        } else {
            let to = &mut self.defaults.selectors;
            let keep = |own: u16, theirs: u16| if theirs == 0 { own } else { theirs };
            *to = Selectors {
                cloud: keep(to.cloud, from.cloud),
                effect: keep(to.effect, from.effect),
                haze: keep(to.haze, from.haze),
                light: keep(to.light, from.light),
                sound: keep(to.sound, from.sound),
                sky: keep(to.sky, from.sky),
                water: keep(to.water, from.water),
                wind: keep(to.wind, from.wind),
            };
        }
        true
    }

    /// Whether this payload's version selects 16-byte sky records.
    #[must_use]
    pub const fn has_sky_haze_bias(&self) -> bool {
        self.version > 0xFFFF
    }

    /// The post block an environment uses: `effects[selectors.effect]`,
    /// **index `0` included**.
    ///
    /// Unlike [`EnvironmentChunk::zone_sky`] this ignores the presence flag,
    /// because the consumer does: the blended environment's bloom applies every
    /// frame with no flag test. `None` only for an index out of range, which
    /// [`EnvironmentChunk::parse`] has already refused.
    #[must_use]
    pub fn effect(&self, selectors: &Selectors) -> Option<&EffectRecord> {
        self.effects.get(usize::from(selectors.effect))
    }

    /// The sky a zone selects, or `None` if the zone selects none.
    ///
    /// **Selectors are plain 0-based indices; `skies[0]` is an ordinary
    /// record**, with **no `- 1`**.
    ///
    /// This returns `None` on `0` because it reports the **presence flag** (see
    /// [`Selectors::flags`]): a zone selecting `0` has its flag bit clear.
    ///
    /// The consequence is deliberate: **`skies[0]` is parsed and is
    /// unreachable through this accessor.**
    ///
    /// Indices are already known to be in range: [`EnvironmentChunk::parse`]
    /// rejects a payload whose selectors are not, discarding the whole
    /// environment.
    #[must_use]
    pub fn zone_sky(&self, zone: &ZoneRecord) -> Option<&SkyRecord> {
        if zone.selectors.sky == 0 {
            return None;
        }
        self.skies.get(usize::from(zone.selectors.sky))
    }

    /// The cloud sheet a zone selects, or `None` if it carries none.
    #[must_use]
    pub fn zone_cloud(&self, zone: &ZoneRecord) -> Option<&CloudRecord> {
        if zone.selectors.cloud == 0 {
            return None;
        }
        self.clouds.get(usize::from(zone.selectors.cloud))
    }

    /// The lighting a zone selects, or `None` if the zone carries none.
    ///
    /// Same contract as [`EnvironmentChunk::zone_sky`]: `None` reports the
    /// **presence flag**
    /// (bit `0x08`), so `lights[0]` is parsed and is unreachable here. Read
    /// that method's docs before assuming an off-by-one.
    #[must_use]
    pub fn zone_light(&self, zone: &ZoneRecord) -> Option<&LightRecord> {
        if zone.selectors.light == 0 {
            return None;
        }
        self.lights.get(usize::from(zone.selectors.light))
    }

    /// The map-wide lighting: the record the tag-8 defaults select, before any
    /// zone cross-fade.
    ///
    /// **Unlike [`EnvironmentChunk::zone_light`] this does not return `None`
    /// on selector `0`**, and the asymmetry is the game's, not a slip: the
    /// presence bits that make a *zone*'s selector `0` mean "none" are all set
    /// for the defaults record (see [`EnvironmentChunk::defaults`]), so
    /// `lights[0]` really is the map's global light. `None` here means only
    /// that the array is empty, which
    /// [`EnvironmentChunk::parse`] has already rejected.
    #[must_use]
    pub fn global_light(&self) -> Option<&LightRecord> {
        self.lights.get(usize::from(self.defaults.selectors.light))
    }

    /// The whole light of a zone: its
    /// [`LightRecord`] and the map's single sun angle, which lives in a
    /// different sub-chunk.
    ///
    /// The sun angle is authored **once per map**, in the tag-8 record, never
    /// per zone — so every zone's light shares one
    /// angle and this pairing is the only correct one. Provided so a caller
    /// cannot assemble the struct with a per-zone angle that does not exist.
    #[must_use]
    pub fn zone_light_full(&self, zone: &ZoneRecord) -> Option<(&LightRecord, f32)> {
        Some((self.zone_light(zone)?, self.defaults.sun_angle()))
    }

    /// Parses an `Environment` chunk payload.
    ///
    /// The payload is the raw bytes of the map container's
    /// [`ChunkTag::Environment`](super::ChunkTag::Environment) chunk — see
    /// [`super::MapChunks`]. Sub-chunks 0 through 9 are consumed; sub-chunks 11
    /// and 12 (tags and per-zone boundary polygons) are read leniently after
    /// them. As a result this parser does not observe the `0xFF` terminator
    /// sub-chunk, and cannot report a payload that is malformed only past
    /// tag 9.
    ///
    /// # Errors
    ///
    /// [`EnvError::BadMagic`], [`EnvError::UnsupportedVersion`],
    /// [`EnvError::UnexpectedTag`], [`EnvError::SelectorOutOfRange`], or
    /// [`EnvError::Cursor`] for any truncation. See the module docs' five
    /// parser questions.
    pub fn parse(bytes: &[u8]) -> Result<Self, EnvError> {
        let mut cur = Cursor::new(bytes);

        let magic = cur.u32_le()?;
        if magic != ENV_MAGIC {
            return Err(EnvError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the mask is exactly the low 16 bits, so the cast is lossless"
        )]
        let version_low = (version & 0xFFFF) as u16;
        if version_low != ENV_VERSION_LOW {
            return Err(EnvError::UnsupportedVersion { found: version });
        }
        let sky_stride = if version > 0xFFFF {
            SKY_RECORD_LEN_V1
        } else {
            SKY_RECORD_LEN_V0
        };

        let clouds = read_array(&mut cur, 0, CLOUD_RECORD_LEN, CloudRecord::read)?;
        let effects = read_array(&mut cur, 1, EFFECT_RECORD_LEN, EffectRecord::read)?;
        let hazes = read_array(&mut cur, 2, HAZE_RECORD_LEN, HazeRecord::read)?;
        let lights = read_array(&mut cur, 3, LIGHT_RECORD_LEN, LightRecord::read)?;
        let sounds = skip_array(&mut cur, 4, SOUND_RECORD_LEN)?;
        let skies = read_array(&mut cur, 5, sky_stride, |c| SkyRecord::read(c, sky_stride))?;
        let waters = read_array(&mut cur, 6, WATER_RECORD_LEN, WaterRecord::read)?;
        let winds = read_array(&mut cur, 7, WIND_RECORD_LEN, WindRecord::read)?;

        subchunk_header(&mut cur, 8)?;
        let defaults = GlobalRecord::read(&mut cur)?;

        let zones = read_array(&mut cur, 9, ZONE_RECORD_LEN, ZoneRecord::read)?;
        let consumed_bytes = cur.position();
        let (zone_polygons, zone_disabled, zone_tags) = read_zone_tail(&mut cur, zones.len())
            .unwrap_or_else(|_| {
                (
                    vec![Vec::new(); zones.len()],
                    vec![false; zones.len()],
                    Vec::new(),
                )
            });

        let undecoded = UndecodedCounts { sounds };
        let chunk = Self {
            version,
            skies,
            clouds,
            hazes,
            lights,
            waters,
            winds,
            effects,
            undecoded,
            defaults,
            zones,
            zone_polygons,
            zone_disabled,
            zone_tags,
            consumed_bytes,
        };
        chunk.check_selectors()?;
        Ok(chunk)
    }

    /// Range-checks every selector in the defaults record and in every zone,
    /// and rejects a selected water record whose [`WaterRecord::mode`] is not
    /// accepted.
    ///
    /// # The mode check is scoped to SELECTED records
    ///
    /// Each environment uses **one** water record — the one `Selectors::water`
    /// names — and a `mode >= 4` there discards the whole environment. A record
    /// no zone and no defaults record selects is never read, so rejecting a
    /// payload for one would refuse maps the client loads. The selector walk
    /// already names exactly the right subset.
    fn check_selectors(&self) -> Result<(), EnvError> {
        let limits = [
            (0u8, len_u16(self.clouds.len())),
            (1, len_u16(self.effects.len())),
            (2, len_u16(self.hazes.len())),
            (3, len_u16(self.lights.len())),
            (4, self.undecoded.sounds),
            (5, len_u16(self.skies.len())),
            (6, len_u16(self.waters.len())),
            (7, len_u16(self.winds.len())),
        ];
        let every = || {
            std::iter::once(&self.defaults.selectors).chain(self.zones.iter().map(|z| &z.selectors))
        };
        for sel in every() {
            let used = [
                sel.cloud, sel.effect, sel.haze, sel.light, sel.sound, sel.sky, sel.water, sel.wind,
            ];
            for (&(tag, count), &index) in limits.iter().zip(used.iter()) {
                if index >= count {
                    return Err(EnvError::SelectorOutOfRange { tag, index, count });
                }
            }
        }
        // Every `sel.water` is now known to be in range, so the lookup below
        // cannot miss; `and_then` rather than an index keeps that structural
        // instead of a panic path.
        for sel in every() {
            let index = sel.water;
            let bad = self
                .waters
                .get(usize::from(index))
                .filter(|w| !w.mode_is_importable());
            if let Some(record) = bad {
                return Err(EnvError::WaterMode {
                    index,
                    mode: record.mode,
                });
            }
        }
        Ok(())
    }
}

/// Saturating `usize` → `u16` for a record count that was itself read as a
/// `u16`, so saturation is unreachable in practice.
fn len_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// Reads and validates one sub-chunk header: a `u8` tag that must equal
/// `expect`, and nothing more.
///
/// At the stage this container is read at (1) there is no size field: the
/// header is exactly this one byte. Whatever follows the tag is the
/// sub-chunk's body, positioned by the records themselves.
///
/// This is *not* a general property of the format. At stages 0 and 2 a `u32`
/// size follows the tag; that is the map's top-level chunk layer, and a parser
/// for it must bounds-check what it declares.
fn subchunk_header(cur: &mut Cursor<'_>, expect: u8) -> Result<(), EnvError> {
    let tag = cur.u8()?;
    if tag != expect {
        return Err(EnvError::UnexpectedTag {
            expected: expect,
            found: tag,
        });
    }
    Ok(())
}

/// Sub-chunk tag 11: the volume tags.
const TAGS_TAG: u8 = 11;
/// One tag record: `u16` tag id, `u16` volume index (`0xFFFF` = the
/// defaults), `u8` flags.
const TAG_RECORD_LEN: usize = 5;
/// A tag's volume index naming the defaults, not a volume.
const TAG_DEFAULTS: u16 = 0xFFFF;
/// Tag flag bit 0: the volume starts disabled.
const TAG_DISABLED: u8 = 0x1;
/// Sub-chunk tag 12: the volume polygons.
const VERTS_TAG: u8 = 12;
/// One polygon vertex.
const COORD2F_LEN: usize = 8;

/// Per zone, its polygon (empty: a circle) and whether a tag disables it;
/// and the tags.
type ZoneTail = (Vec<Vec<[f32; 2]>>, Vec<bool>, Vec<EnvTag>);

/// One sub-chunk 11 tag record.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EnvTag {
    /// The tag id the environment fade names.
    pub tag: u16,
    /// The volume it names; `0xFFFF` (or any index past the volumes) is the
    /// defaults record.
    pub index: u16,
    /// Bit 0: the volume starts disabled.
    pub flags: u8,
}

/// The optional tail after sub-chunk 9: tag 11's tags, then tag 12's
/// polygons, each read only when its tag byte is next. Tag 12 is a `u16`
/// count, then per entry `u8 n`, `u16` volume index, `n` x two `f32`, appended
/// to that volume's polygon. Assumed: no import origin offset (the zone
/// centres of tag 9 carry none either).
fn read_zone_tail(cur: &mut Cursor<'_>, zones: usize) -> Result<ZoneTail, EnvError> {
    let mut polygons = vec![Vec::new(); zones];
    let mut disabled = vec![false; zones];
    let mut tags = Vec::new();
    let next = |cur: &Cursor<'_>| cur.clone().u8().ok();
    if next(cur) == Some(TAGS_TAG) {
        subchunk_header(cur, TAGS_TAG)?;
        let count = usize::from(cur.u16_le()?);
        let count = cur.bounded_count(count, TAG_RECORD_LEN)?;
        for _ in 0..count {
            let tag = cur.u16_le()?;
            let index = cur.u16_le()?;
            let flags = cur.u8()?;
            tags.push(EnvTag { tag, index, flags });
            if index != TAG_DEFAULTS
                && let Some(slot) = disabled.get_mut(usize::from(index))
            {
                *slot = flags & TAG_DISABLED != 0;
            }
        }
    }
    if next(cur) == Some(VERTS_TAG) {
        subchunk_header(cur, VERTS_TAG)?;
        let count = cur.u16_le()?;
        for _ in 0..count {
            let n = usize::from(cur.u8()?);
            let index = usize::from(cur.u16_le()?);
            let n = cur.bounded_count(n, COORD2F_LEN)?;
            let mut points = Vec::with_capacity(n);
            for _ in 0..n {
                points.push([cur.f32_le()?, cur.f32_le()?]);
            }
            if let Some(polygon) = polygons.get_mut(index) {
                polygon.extend(points);
            }
        }
    }
    Ok((polygons, disabled, tags))
}

/// Reads one counted record array: sub-chunk header, `u16` count, then
/// `count` records of `stride` bytes each.
fn read_array<T, F>(
    cur: &mut Cursor<'_>,
    tag: u8,
    stride: usize,
    mut read: F,
) -> Result<Vec<T>, EnvError>
where
    F: FnMut(&mut Cursor<'_>) -> Result<T, CursorError>,
{
    subchunk_header(cur, tag)?;
    let count = usize::from(cur.u16_le()?);
    // Validates `count * stride` against the bytes actually left before the
    // Vec is sized, so a hostile count cannot induce an allocation the input
    // could never fill.
    let count = cur.bounded_count(count, stride)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(read(cur)?);
    }
    Ok(out)
}

/// Walks one counted record array without decoding it, returning its count.
fn skip_array(cur: &mut Cursor<'_>, tag: u8, stride: usize) -> Result<u16, EnvError> {
    subchunk_header(cur, tag)?;
    let raw = cur.u16_le()?;
    let count = cur.bounded_count(usize::from(raw), stride)?;
    // `bounded_count` has already proved `count * stride` neither overflows
    // nor exceeds what remains, so the saturation is unreachable; it is here
    // only so this multiply cannot be the one that wraps. A saturated value
    // would fail in `skip` as truncation, never silently.
    cur.skip(count.saturating_mul(stride))?;
    Ok(raw)
}

/// Why [`EnvironmentChunk::parse`] failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EnvError {
    /// A read ran past the end of the payload.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`ENV_MAGIC`].
    #[error("bad environment magic: expected {ENV_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word's low 16 bits are not [`ENV_VERSION_LOW`].
    #[error(
        "unsupported environment version {found:#010x}: low half must be {ENV_VERSION_LOW:#06x}"
    )]
    UnsupportedVersion {
        /// The whole version word, high half included — it selects the sky
        /// record size and is worth reporting even when the low half is wrong.
        found: u32,
    },
    /// Sub-chunks must appear in ascending tag order with none missing.
    #[error("expected sub-chunk tag {expected}, found {found}")]
    UnexpectedTag {
        /// The tag the fixed sequence requires at this position.
        expected: u8,
        /// The tag byte actually present.
        found: u8,
    },
    /// A zone (or the defaults record) names a record that does not exist.
    #[error("selector for sub-chunk {tag} is {index}, but only {count} records exist")]
    SelectorOutOfRange {
        /// Which record array the bad index addresses.
        tag: u8,
        /// The index read from the file.
        index: u16,
        /// How many records that array actually holds.
        count: u16,
    },
    /// A zone (or the defaults record) selects a water record whose
    /// [`WaterRecord::mode`] is refused.
    ///
    /// `mode` must be below [`WaterRecord::MODE_COUNT`], otherwise the whole
    /// environment is discarded — so this is the same class of refusal as
    /// [`EnvError::SelectorOutOfRange`], not a warning. Records nothing selects
    /// are **not** checked; see
    /// [`EnvironmentChunk::parse`]'s selector pass.
    #[error(
        "water record {index} has mode {mode}, but the client accepts only \
         0..{}",
        WaterRecord::MODE_COUNT
    )]
    WaterMode {
        /// The selected record's index in [`EnvironmentChunk::waters`].
        index: u16,
        /// The mode byte actually present.
        mode: u8,
    },
}

/// The sky shell's built-in ring profile — a fixed mesh, not authored per map.
///
/// It lives beside the parser because the authored parameters are meaningless
/// without it: `SkyRecord::haze_height` is compared against `1 - v`, and `v`
/// comes from this table.
pub mod shell {
    /// One ring of the sky shell: how far up it sits, how wide it is, and the
    /// texture `v` it carries. `height_frac` and `radius_frac` are fractions
    /// of the shell radius.
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct Ring {
        /// Height above the shell's base, as a fraction of the radius. World
        /// `z = -(height_frac * radius)`: up is `-Z`.
        pub height_frac: f32,
        /// Ring radius as a fraction of the shell radius.
        pub radius_frac: f32,
        /// Texture `v` at this ring.
        pub v: f32,
    }

    /// The eleven rings: [`crate::map::sky_shell::RINGS`] (built there from
    /// its rule) in this module's field names.
    ///
    /// Rings 0..=5 are the wall: the radius stays at 1 while the height climbs
    /// from 0 to 1, so the wall covers exactly the first 45 degrees of
    /// elevation. Rings 5..=10 are a **flat lid** at height 1 whose radius
    /// collapses to zero — the shell is a closed cylinder, not a dome and not
    /// a box.
    pub const RINGS: [Ring; 11] = from_shell(crate::map::sky_shell::RINGS);

    /// The shell module's rings as [`Ring`]s.
    #[allow(clippy::indexing_slicing, reason = "both arrays have 11 rows")]
    const fn from_shell(rings: [crate::map::sky_shell::Ring; 11]) -> [Ring; 11] {
        let mut out = [Ring {
            height_frac: 0.0,
            radius_frac: 0.0,
            v: 0.0,
        }; 11];
        let mut i = 0;
        while i < out.len() {
            out[i] = Ring {
                height_frac: rings[i].height,
                radius_frac: rings[i].radius,
                v: rings[i].v,
            };
            i = i.saturating_add(1);
        }
        out
    }

    /// Vertices per ring. The last one duplicates the first positionally and
    /// exists only to carry the texture seam.
    pub const VERTS_PER_RING: usize = 24;

    /// Quads per band, and the divisor in the azimuth:
    /// `angle = 2*pi*i/23`, so vertex 23 lands exactly back at vertex 0.
    pub const SEGMENTS: usize = 23;

    /// Total shell vertices, `RINGS.len() * VERTS_PER_RING`.
    pub const VERTEX_COUNT: usize = RINGS.len() * VERTS_PER_RING;

    /// Total shell indices: ten bands of 23 quads, two triangles each.
    pub const INDEX_COUNT: usize = (RINGS.len() - 1) * SEGMENTS * 6;

    /// The shell radius, the same value as the water disc's hard-coded radius.
    /// Not a constant of the format.
    pub const SHELL_RADIUS: f32 = 33941.0;

    /// The baked per-vertex grey of each ring: `max(255 * (1 - v)^2, 1.0)`,
    /// **truncated** toward zero, and replicated into R, G and B.
    ///
    /// This one byte is the only input to the sky's fog term in both shell
    /// shaders, which is why it is worth having in code rather than prose.
    #[must_use]
    pub fn ring_grey(v: f32) -> u8 {
        let t = 1.0 - v;
        let g = 255.0 * t * t;
        let g = if g < 1.0 { 1.0 } else { g };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "g is clamped to >= 1.0 and (1-v)^2 <= 1 for the authored v range, \
                      so g is in [1, 255]; truncation toward zero is the client's own behaviour"
        )]
        let out = g as u8;
        out
    }
}

#[cfg(test)]
mod tests;
