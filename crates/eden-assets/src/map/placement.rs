//! The three placement chunks: `Light` (15), `Sound` (18) and `CubeMap` (19).
//!
//! Three small formats that answer the same question — *where does a thing
//! stand in the world*. They share a module because they share the framing
//! trap below and nothing else; each has its own magic, its own version width,
//! its own record stride and its own error type.
//!
//! | | [`LightChunk`] | [`SoundChunk`] | [`CubeMapChunk`] |
//! |---|---|---|---|
//! | `baseId` | 15 | 18 | 19 |
//! | Magic / version | `LITE`, **`u8` 2** | `dnsm`, `u32` 2 | `CUBE`, `u32` 2 |
//! | Record | 24 B, fixed | 24 B, fixed | 20 B **+ an inline blob** |
//! | Position | `i32` x, y, z | `i32` x, y — **no z** | **`f32`** x, y, z |
//! | Framing | one flat array | bare record tags | bare record tags |
//! | Retail | every map, stage twins | every map, stage twins | some maps |
//!
//! # ⚠ Framing differs per chunk, not per tag or container
//!
//! Sound and `CubeMap` records start with a **bare `u8` tag with no size field
//! at all**, even inside stage-2 containers, where other chunks use
//! `u8 tag + u32 size`. Nothing in this module ever reads a declared
//! sub-record size, because there is none on disk to read.
//!
//! Light has no sub-records: it is a single flat array, which is why it has no
//! tag bytes.
//!
//! # Two choices worth knowing
//!
//! **1. A `CubeMap` blob size that would wrap past the end is refused.** Eden's
//! blob is read through [`eden_core::Cursor::take`], whose bound is a
//! `checked_add`, so such a payload is [`CubeMapError::Cursor`].
//! `a_blob_size_that_wraps_the_clients_thirty_two_bit_check_is_rejected` pins
//! it.
//!
//! **2. The colour intensity is signed and is not clamped.** `raw * 15/64 - 30`
//! is negative for every `raw < 128`. [`LightPlacement::intensity`] keeps it;
//! a parser that clamped at zero would silently delete a representable
//! authored value.
//!
//! # There is no partial-map path
//!
//! When any chunk fails to load, **the whole map** is rejected, not the one
//! chunk. So every error these three parsers return must propagate to the map
//! load. A chunk that is *absent* is a different and benign case, and the
//! caller simply does not call `parse`.
//!
//! The one exception is inside Sound: a record failing the audibility filter
//! is **silently skipped** and the load continues (see
//! [`SoundPlacement::is_audible`]). `CubeMap` has a second: a blob that fails
//! to *decode* gets the fallback texture, so a non-DDS blob must not fail the
//! parse either — this module carries every blob through untouched.
//!
//! # `CubeMap` carries pixels, and this module does not decode them
//!
//! The blob following each 20-byte record is a plain inline Microsoft `DDS `
//! container — 128×128 DXT1 (BC1) cube, 6 faces, 8 mip levels, 65,744 bytes.
//! It is not a handle, not a `.dat` file id and not a path-table name; the
//! chunk addresses nothing outside itself. It is also **not ATEX/ATTX**, so
//! `crates/eden-assets/src/texture/` is the wrong decoder for it.
//!
//! [`CubeMapSample::texture`] is therefore a **borrow of the payload**, kept
//! compressed. That is the ownership rule applied
//! literally — the value handed back *is* the on-disk bytes at their on-disk
//! stride — and it is also the whole allocation answer for this format:
//! decoding BC1 to RGBA8 here would multiply the pixel bytes by **8** and
//! would decide a
//! rendering question `eden-assets` does not own. `eden-render` is the only
//! crate that may reach a GPU, and it can have the BC1 blocks as they shipped.
//!
//! # The three parser questions
//!
//! ## 1. Minimum valid input
//!
//! | Format | Minimum | What it is |
//! |---|---|---|
//! | Light | [`LIGHT_MIN_PAYLOAD_LEN`] = **7** | `LITE`, `u8 2`, `u16 0` |
//! | Sound | [`SOUND_MIN_PAYLOAD_LEN`] = **17** | magic, version, tags 0 and 1, `0xFF` |
//! | `CubeMap` | [`CUBE_MAP_MIN_PAYLOAD_LEN`] = **12** | `43 55 42 45 02 00 00 00 00 00 00 ff` |
//!
//! An empty chunk is normal, not degenerate: most maps ship all three of them
//! empty. The 12-byte `CubeMap` payload only parses under the bare-tag
//! reading.
//!
//! ## 2. Maximum induced allocation
//!
//! Stated against the **decoded** form. Every count is a `u16`, and every one
//! of them is refused through [`eden_core::Cursor::bounded_count`] against the
//! bytes actually remaining *before* it sizes a `Vec`, so the operative bound
//! is always the payload length rather than the declared count.
//!
//! | Format | Per record | Ceiling | vs. payload |
//! |---|---|---|---|
//! | Light | 24 B decoded from 24 B | 65,535 × 24 = 1,572,840 B | **1.0×** |
//! | Sound | 28 B decoded from 24 B | 65,535 × 28 = 1,834,980 B | **1.17×**, reserved once |
//! | `CubeMap` | 32 B decoded from 20 B **+ 0 B of blob** | 65,535 × 32 = 2,097,120 B | **≈0×** of the blob bytes |
//!
//! Three things that table is deliberately precise about:
//!
//! - **Light is 1.0×.** Eden stores the 24 on-disk bytes and computes
//!   [`LightPlacement::intensity`] and [`LightPlacement::linear_colour`] on
//!   demand, so the derived form is never allocated at all.
//! - **Sound has no 2× peak.** Eden reserves the bounded count exactly once
//!   and never grows, so 1.17× is both the steady and the peak figure. Skipped
//!   records make the reservation an over-estimate, never an under-.
//! - **`CubeMap`'s amplifier is the texture, and it is not taken.** The blob is
//!   borrowed, so a chunk of 8 samples costs **256 bytes** of heap here. Any
//!   budget written against a *decoded* cube map is a budget for
//!   `eden-render`, and is 8× larger.
//!   `blobs_are_borrowed_not_copied` and
//!   `decoded_records_stay_within_the_documented_bounds` pin all three rows.
//!
//! ## 3. Truncation, unknown version, invalid offset
//!
//! - **Truncation** is [`LightError::Cursor`] / [`SoundError::Cursor`] /
//!   [`CubeMapError::Cursor`] at every length, never a partial record. Light
//!   is pre-checked once against `7 + 24*count`; Sound and `CubeMap` are
//!   re-checked per record, so a short payload stops at the first record that
//!   would overrun.
//! - **Version** is an **exact equality** in all three — not a minimum. There
//!   is no alternate layout to fall back to, and a guessed stride would
//!   produce a plausible wrong parse instead of a refusal. Note Light's
//!   version is a **`u8`**: reading it four bytes wide swallows the record
//!   count.
//! - **Invalid offset**: there are none. Every length in all three formats is
//!   relative to the cursor — a record count, a blob size — so there is no
//!   file-relative offset for a hostile file to lie about. The one genuine
//!   index hazard is Sound's `u16` name indices, which address a path table
//!   this module is not given; [`SoundChunk::check_name_indices`] is the seam
//!   for range-checking them, and an out-of-range one fails the whole map.
//!
//! # `baseId 22` `PathEngine` is not implemented, and that is deliberate
//!
//! This chunk is for a third-party pathfinding library that does not ship with
//! the game. It is rare — a development scene — so Eden carries it as opaque
//! bytes like any tag it does not decode.

use eden_core::{Cursor, CursorError};

/// Tag `0xFF`: the record-stream terminator Sound and `CubeMap` both end with.
///
/// Private, and duplicated rather than shared with [`super::terrain`]'s own:
/// there is no framing module for it to live in. If one is ever written, this
/// is one of the three definitions that moves into it.
const TAG_TERMINATOR: u8 = 0xFF;

/// Reads one **bare** record tag byte and checks it against `expect`.
///
/// One byte, and only one: Sound and `CubeMap` have no `u32` size after the
/// tag. `mismatch` builds the caller's own error so the two formats keep
/// separate error types.
fn bare_tag<E>(
    cur: &mut Cursor<'_>,
    expect: u8,
    mismatch: impl FnOnce(u8, u8) -> E,
) -> Result<(), E>
where
    E: From<CursorError>,
{
    let found = cur.u8()?;
    if found == expect {
        Ok(())
    } else {
        Err(mismatch(expect, found))
    }
}

// ---------------------------------------------------------------------------
// baseId 15 -- Light
// ---------------------------------------------------------------------------

/// `LITE`, the `u32` at the head of a Light payload.
pub const LIGHT_MAGIC: u32 = u32::from_le_bytes(*b"LITE");

/// The only accepted Light version.
///
/// A **`u8`**, unlike Sound's and `CubeMap`'s `u32`: the two bytes that follow
/// are the record count, and a four-byte read here swallows them.
pub const LIGHT_VERSION: u8 = 2;

/// Bytes of fixed Light header: magic, version byte, `u16` count.
pub const LIGHT_HEADER_LEN: usize = 7;

/// The smallest Light payload [`LightChunk::parse`] accepts — the header
/// alone, declaring no lights.
pub const LIGHT_MIN_PAYLOAD_LEN: usize = LIGHT_HEADER_LEN;

/// On-disk size of one Light record.
pub const LIGHT_RECORD_LEN: usize = 24;

/// One authored light placement: the whole 24-byte record, undecoded.
///
/// Every field is stored as it sits on disk. The two derived values — the
/// intensity and the linear colour — are
/// [`LightPlacement::intensity`] and [`LightPlacement::linear_colour`], and
/// are computed on demand rather than stored, which is why the decoded record
/// is exactly its on-disk size.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LightPlacement {
    /// `+0x00`, `+0x04`, `+0x08` — world position as three **signed 32-bit
    /// integers**, `z` the height axis, in the direct unscaled world units
    /// Terrain and Props use (96 per terrain cell).
    ///
    /// Integers, not floats: read as `f32` bits they are nonsense.
    pub position: [i32; 3],
    /// `+0x0C` — a radius, `0` in every retail record.
    ///
    /// Assumed: an inner/outer attenuation pair with
    /// [`LightPlacement::radius_b`], by analogy with Sound's three radii.
    /// Carried uninterpreted.
    pub radius_a: u32,
    /// `+0x10` — the other radius. Range `19 .. 16,093` world units, which is
    /// radius-shaped; still uninterpreted here.
    pub radius_b: u32,
    /// `+0x14 .. +0x17` — colour as three contiguous bytes, **B, G, R**.
    ///
    /// The order is BGR, as in the `Environment` chunk's own light record — see [`LightRecord::ambient_bgr`](super::sky::LightRecord::ambient_bgr).
    pub colour_bgr: [u8; 3],
    /// `+0x17` — the intensity byte, **encoded**. Decode it with
    /// [`LightPlacement::intensity`]; the raw byte is not a brightness.
    pub intensity_raw: u8,
}

impl LightPlacement {
    /// The decoded intensity: `raw * 15/64 - 30`.
    ///
    /// The range is `[-30.0, +29.765625]`, `raw == 128` is exactly `0.0`, and
    /// **negative values are representable and reachable**. Retail's most
    /// common byte is `255`, but the whole `0..=255` range occurs.
    ///
    /// Not clamped: a lamp with a negative intensity subtracts light, and
    /// deleting that here would be a silent difference in the one direction
    /// nobody would look.
    #[must_use]
    pub fn intensity(self) -> f32 {
        f32::from(self.intensity_raw) * 0.234_375 - 30.0
    }

    /// The linear colour of the light, **returned R, G, B**:
    /// `channel * intensity / 255`.
    ///
    /// Two orders meet here and both are deliberate. The **input** is BGR,
    /// because that is what the file stores — see
    /// [`LightPlacement::colour_bgr`]. The **output** is RGB, because a
    /// renderer's channel order is the renderer's. `map::sky`'s
    /// [`scale_bgr`](super::sky::LightRecord::ambient_rgb) does exactly the
    /// same reversal for the same reason.
    ///
    /// The *arithmetic* order is kept: multiplying before dividing is not the
    /// same `f32` as scaling a normalised channel. Negative for a negative
    /// [`LightPlacement::intensity`], which is the point of it.
    #[must_use]
    pub fn linear_colour(self) -> [f32; 3] {
        let intensity = self.intensity();
        let [b, g, r] = self.colour_bgr;
        [
            f32::from(r) * intensity / 255.0,
            f32::from(g) * intensity / 255.0,
            f32::from(b) * intensity / 255.0,
        ]
    }

    /// Reads one 24-byte record.
    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let position = [cur.i32_le()?, cur.i32_le()?, cur.i32_le()?];
        let radius_a = cur.u32_le()?;
        let radius_b = cur.u32_le()?;
        // Three contiguous bytes.
        let colour_bgr = cur.array::<3>()?;
        let intensity_raw = cur.u8()?;
        Ok(Self {
            position,
            radius_a,
            radius_b,
            colour_bgr,
            intensity_raw,
        })
    }
}

/// A decoded `Light` chunk payload — `baseId 15`, the flat light-placement
/// array.
///
/// Present in every retail container; most maps carry at least one light and
/// the largest holds 88. Every map ships twice and both halves give identical
/// counts.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct LightChunk {
    /// Every light, in file order.
    pub lights: Vec<LightPlacement>,
}

impl LightChunk {
    /// Decodes a [`ChunkTag::Light`](super::ChunkTag::Light) payload.
    ///
    /// A flat parse: magic, version byte, `u16` count, then `count` fixed
    /// 24-byte records. There are no sub-record tags in this format — the
    /// framing discussion in the module docs is about the other two.
    ///
    /// Bytes after the array are ignored; the one bound check is
    /// `base + 7 + count*24 <= end`.
    ///
    /// # Errors
    ///
    /// [`LightError::BadMagic`], [`LightError::UnsupportedVersion`], or
    /// [`LightError::Cursor`] for a truncated payload or a count the payload
    /// could not hold.
    pub fn parse(payload: &[u8]) -> Result<Self, LightError> {
        let mut cur = Cursor::new(payload);

        let magic = cur.u32_le()?;
        if magic != LIGHT_MAGIC {
            return Err(LightError::BadMagic { found: magic });
        }
        let version = cur.u8()?;
        if version != LIGHT_VERSION {
            return Err(LightError::UnsupportedVersion { found: version });
        }
        let count = usize::from(cur.u16_le()?);

        // The one-shot bound, `base + 7 + count*24 <= end`, expressed as the
        // check that also refuses to size a Vec from an unbacked count.
        let count = cur.bounded_count(count, LIGHT_RECORD_LEN)?;
        let mut lights = Vec::with_capacity(count);
        for _ in 0..count {
            lights.push(LightPlacement::read(&mut cur)?);
        }

        Ok(Self { lights })
    }
}

/// What can go wrong decoding a `Light` chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LightError {
    /// A read ran past the end of the payload, or the record count could not
    /// fit in the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`LIGHT_MAGIC`].
    #[error("bad light magic: expected {LIGHT_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version byte is not [`LIGHT_VERSION`].
    #[error("unsupported light version {found}: only {LIGHT_VERSION} is known")]
    UnsupportedVersion {
        /// The version byte actually present.
        found: u8,
    },
}

// ---------------------------------------------------------------------------
// baseId 18 -- Sound
// ---------------------------------------------------------------------------

/// `dnsm`, the `u32` at the head of a Sound payload — those four bytes in that
/// order on disk.
pub const SOUND_MAGIC: u32 = u32::from_le_bytes(*b"dnsm");

/// The only accepted Sound version. A `u32` here, unlike Light's `u8`.
pub const SOUND_VERSION: u32 = 2;

/// The smallest Sound payload [`SoundChunk::parse`] accepts: magic, version,
/// the ambient record and an empty emitter array with its terminator.
pub const SOUND_MIN_PAYLOAD_LEN: usize = 17;

/// On-disk size of one Sound emitter record.
pub const SOUND_RECORD_LEN: usize = 24;

/// The `u16` that means "no name": both ambient indices and both per-record
/// name indices use it, and it resolves to no name before any range check.
pub const SOUND_NAME_ABSENT: u16 = 0xFFFF;

/// Record tag `0`: the ambient pair.
const SOUND_TAG_AMBIENT: u8 = 0;

/// Record tag `1`: the counted emitter array.
const SOUND_TAG_EMITTERS: u8 = 1;

/// One sound emitter. **Two-dimensional: there is no `z`.**
///
/// Attenuation is a horizontal-plane distance in this system, which is a real
/// behavioural difference from [`LightPlacement`] and [`CubeMapSample`] rather
/// than a field nobody found. The record is 24 bytes and every one of them is
/// accounted for: two name indices, two coordinates, three radii.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SoundPlacement {
    /// `+0x00` — first name index into this map's path table, or `None` for
    /// [`SOUND_NAME_ABSENT`].
    ///
    /// does not hold the table, which is the variant-1 sibling chunk
    /// (`0x?1000012`). Range-check it with
    /// [`SoundChunk::check_name_indices`] before using it — an out-of-range
    /// index fails the whole map.
    pub name_a: Option<u16>,
    /// `+0x02` — second name index, same rules.
    pub name_b: Option<u16>,
    /// `+0x04` — world X, a signed 32-bit integer.
    pub x: i32,
    /// `+0x08` — world Y. The last coordinate: nothing at `+0x0C` is a height.
    pub y: i32,
    /// `+0x0C` — inner radius, unsquared as it sits on disk. Retail range
    /// `31 .. 15,664`.
    pub inner: u32,
    /// `+0x10` — outer radius. Retail range `61 .. 17,317`.
    ///
    /// Note the disk order: outer comes **before** middle, so the
    /// `inner <= middle <= outer` filter reads out of sequence.
    pub outer: u32,
    /// `+0x14` — middle radius. Retail range `43 .. 16,638`.
    pub middle: u32,
}

impl SoundPlacement {
    /// The record filter.
    ///
    /// A record failing it is **silently skipped** and the load continues; it
    /// is not an error and must not become one. Every retail record passes,
    /// so retail never exercises the skip path —
    /// [`SoundChunk::skipped_emitters`] counts what a non-retail payload
    /// loses.
    #[must_use]
    pub fn is_audible(self) -> bool {
        self.inner != 0 && self.inner <= self.middle && self.middle <= self.outer
    }

    /// The squared inner radius: converted to `f32`, then multiplied by
    /// itself.
    ///
    /// The radii are squared at load, so a consumer compares against squared
    /// distances and never takes a square root. Doing it the other way round —
    /// squaring in `u32`, or square-rooting a distance — is where precision
    /// is lost.
    #[must_use]
    pub fn inner_sq(self) -> f32 {
        squared(self.inner)
    }

    /// The squared middle radius.
    #[must_use]
    pub fn middle_sq(self) -> f32 {
        squared(self.middle)
    }

    /// The squared outer radius.
    #[must_use]
    pub fn outer_sq(self) -> f32 {
        squared(self.outer)
    }

    /// Reads one 24-byte record.
    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let name_a = name_index(cur.u16_le()?);
        let name_b = name_index(cur.u16_le()?);
        let x = cur.i32_le()?;
        let y = cur.i32_le()?;
        let inner = cur.u32_le()?;
        let outer = cur.u32_le()?;
        let middle = cur.u32_le()?;
        Ok(Self {
            name_a,
            name_b,
            x,
            y,
            inner,
            outer,
            middle,
        })
    }
}

/// `(r as f32)` squared, in that order.
fn squared(r: u32) -> f32 {
    #[allow(
        clippy::cast_precision_loss,
        reason = "the client converts the unsigned radius to float before squaring"
    )]
    let r = r as f32;
    r * r
}

/// [`SOUND_NAME_ABSENT`] becomes `None`; anything else is an index still to be
/// range-checked against the path table.
fn name_index(raw: u16) -> Option<u16> {
    if raw == SOUND_NAME_ABSENT {
        None
    } else {
        Some(raw)
    }
}

/// A decoded `Sound` chunk payload — `baseId 18`.
///
/// Present in every retail container; a minority of maps carry any emitter
/// and the largest holds 16.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct SoundChunk {
    /// The ambient record's first name index, or `None`.
    ///
    /// It is the template every per-emitter entry is copied from. Retail is
    /// mostly `(0, 1)`, sometimes `(None, None)` or `(0, None)`.
    pub ambient_a: Option<u16>,
    /// The ambient record's second name index, or `None`.
    pub ambient_b: Option<u16>,
    /// Every emitter that passed [`SoundPlacement::is_audible`], in file
    /// order.
    ///
    /// Records failing the filter are **not here** — this list is what the map
    /// actually gets.
    pub emitters: Vec<SoundPlacement>,
    /// How many records the audibility filter dropped.
    ///
    /// `0` for every retail map. A non-zero value means the payload carried
    /// emitters the filter discarded; it is reported rather than logged because
    /// this module has no logging channel, and silently losing records is the
    /// one thing a skip-on-failure rule must not do quietly.
    pub skipped_emitters: u16,
}

impl SoundChunk {
    /// Decodes a [`ChunkTag::Sound`](super::ChunkTag::Sound) payload.
    ///
    /// The record stream is `tag 0` + ambient pair, `tag 1` + `u16 count` +
    /// records, `0xFF`. Every tag is a **bare byte**, so there is no declared
    /// size anywhere in it. The order is fixed, so a tag out of place is an
    /// error rather than an absent optional record.
    ///
    /// # Errors
    ///
    /// [`SoundError::BadMagic`], [`SoundError::UnsupportedVersion`],
    /// [`SoundError::UnexpectedTag`] (a missing terminator included), or
    /// [`SoundError::Cursor`] for a truncated payload or a count the payload
    /// could not hold. Never [`SoundError::NameIndexOutOfRange`] — that needs
    /// the path table, which `parse` is not given.
    pub fn parse(payload: &[u8]) -> Result<Self, SoundError> {
        let mut cur = Cursor::new(payload);

        let magic = cur.u32_le()?;
        if magic != SOUND_MAGIC {
            return Err(SoundError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != SOUND_VERSION {
            return Err(SoundError::UnsupportedVersion { found: version });
        }

        bare_tag(&mut cur, SOUND_TAG_AMBIENT, |expected, found| {
            SoundError::UnexpectedTag { expected, found }
        })?;
        let ambient_a = name_index(cur.u16_le()?);
        let ambient_b = name_index(cur.u16_le()?);

        bare_tag(&mut cur, SOUND_TAG_EMITTERS, |expected, found| {
            SoundError::UnexpectedTag { expected, found }
        })?;
        let count = usize::from(cur.u16_le()?);
        // Refused against the bytes remaining before the Vec is sized. The
        // reservation is made once and never grown.
        let count = cur.bounded_count(count, SOUND_RECORD_LEN)?;
        let mut emitters = Vec::with_capacity(count);
        let mut skipped = 0u16;
        for _ in 0..count {
            let record = SoundPlacement::read(&mut cur)?;
            if record.is_audible() {
                emitters.push(record);
            } else {
                // `count` came from a u16, so this cannot pass 65,535.
                skipped = skipped.saturating_add(1);
            }
        }

        bare_tag(&mut cur, TAG_TERMINATOR, |expected, found| {
            SoundError::UnexpectedTag { expected, found }
        })?;

        Ok(Self {
            ambient_a,
            ambient_b,
            emitters,
            skipped_emitters: skipped,
        })
    }

    /// Range-checks every name index — the ambient pair included — against a
    /// path table of `table_len` entries.
    ///
    /// Not done at parse time, because the table is the variant-1 sibling
    /// chunk and this module is handed one chunk's bytes. It is still
    /// **required** before an index is used: an out-of-range one rejects the
    /// whole map.
    ///
    /// Skipped emitters are not checked, because they are not retained.
    ///
    /// # Errors
    ///
    /// [`SoundError::NameIndexOutOfRange`] naming the first index the table
    /// cannot resolve.
    pub fn check_name_indices(&self, table_len: usize) -> Result<(), SoundError> {
        let ambient = [self.ambient_a, self.ambient_b];
        for index in ambient.into_iter().flatten() {
            check_index(index, None, table_len)?;
        }
        for (position, emitter) in self.emitters.iter().enumerate() {
            for index in [emitter.name_a, emitter.name_b].into_iter().flatten() {
                check_index(index, Some(saturating_u32(position)), table_len)?;
            }
        }
        Ok(())
    }
}

/// One name index against the path table's length. `emitter` is `None` for the
/// ambient pair, which belongs to no emitter.
fn check_index(index: u16, emitter: Option<u32>, table_len: usize) -> Result<(), SoundError> {
    if usize::from(index) >= table_len {
        return Err(SoundError::NameIndexOutOfRange {
            emitter,
            index,
            table_len: saturating_u32(table_len),
        });
    }
    Ok(())
}

/// Saturating `usize` → `u32` for the counters carried in [`SoundError`],
/// which is `Copy` and allocation-free. Both callers are bounded by a `u16`
/// record count or by a payload far under 4 GiB, so saturation is defensive.
fn saturating_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// What can go wrong decoding a `Sound` chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SoundError {
    /// A read ran past the end of the payload, or the record count could not
    /// fit in the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`SOUND_MAGIC`].
    #[error("bad sound magic: expected {SOUND_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`SOUND_VERSION`].
    #[error("unsupported sound version {found}: only {SOUND_VERSION} is known")]
    UnsupportedVersion {
        /// The version actually present.
        found: u32,
    },
    /// A bare record tag byte is not the one the fixed sequence requires. The
    /// missing `0xFF` terminator arrives here too, as `expected: 255`.
    #[error("expected sound record tag {expected}, found {found}")]
    UnexpectedTag {
        /// The tag the sequence requires at this position.
        expected: u8,
        /// The tag byte actually present.
        found: u8,
    },
    /// A name index addresses a path-table entry that does not exist. Raised
    /// only by [`SoundChunk::check_name_indices`], never by
    /// [`SoundChunk::parse`], which does not hold the table.
    #[error("sound name index {index} needs a path table of more than {table_len} entries")]
    NameIndexOutOfRange {
        /// Position in [`SoundChunk::emitters`], or `None` for the ambient
        /// pair.
        emitter: Option<u32>,
        /// The index read from the file.
        index: u16,
        /// How many entries the path table actually holds.
        table_len: u32,
    },
}

// ---------------------------------------------------------------------------
// baseId 19 -- CubeMap
// ---------------------------------------------------------------------------

/// `CUBE`, the `u32` at the head of a `CubeMap` payload.
pub const CUBE_MAP_MAGIC: u32 = u32::from_le_bytes(*b"CUBE");

/// The only accepted `CubeMap` version.
pub const CUBE_MAP_VERSION: u32 = 2;

/// The smallest `CubeMap` payload [`CubeMapChunk::parse`] accepts: magic,
/// version, tag `0`, a zero count and the terminator —
/// `43 55 42 45 02 00 00 00 00 00 00 ff`.
///
/// Only the bare-tag framing consumes these twelve bytes exactly: under the
/// 5-byte reading the tag would be followed by a `u32` size.
pub const CUBE_MAP_MIN_PAYLOAD_LEN: usize = 12;

/// On-disk size of one `CubeMap` record, **before** its blob.
pub const CUBE_MAP_RECORD_LEN: usize = 20;

/// The four bytes every retail cube-map blob begins with — Microsoft's `DDS `
/// container magic, space included.
pub const DDS_MAGIC: [u8; 4] = *b"DDS ";

/// Record tag `0`: the counted sample array.
const CUBE_MAP_TAG_SAMPLES: u8 = 0;

/// One cube-map sample point and the texture that belongs to it.
///
/// The lifetime is the payload's: [`CubeMapSample::texture`] is a borrow of
/// the caller's buffer, never a copy. See the module docs for why that is the
/// whole allocation story for this format.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CubeMapSample<'a> {
    /// `+0x04`, `+0x08`, `+0x0C` — world position as three **`f32`**.
    ///
    /// ⚠ **Floats here, integers in [`LightPlacement`] and
    /// [`SoundPlacement`].** Do not generalise from Light to `CubeMap` — the
    /// same bytes read as `i32` give enormous nonsense coordinates, and the
    /// reverse gives denormals.
    pub position: [f32; 3],
    /// `+0x10` — a flag, **meaning unknown**: almost always `0`, rarely `1`.
    /// Carried verbatim here under a name that claims nothing.
    pub flag: u32,
    /// The `blob_size` bytes following the record: an **inline Microsoft
    /// `DDS ` container**, borrowed from the payload and left compressed.
    ///
    /// Retail is 128×128 DXT1 (BC1) cube, 6 faces, 8 mip levels, and the size
    /// is exactly reproducible: `8192+2048+512+128+32+8+8+8 = 10,936` bytes a
    /// face, `× 6 = 65,616`, `+ 128` of header `= 65,744`.
    ///
    /// **Not validated, and deliberately so.** A blob that fails to decode
    /// gets the fallback texture and does **not** fail the map. Use
    /// [`CubeMapSample::has_dds_magic`] to find out what you have.
    pub texture: &'a [u8],
}

impl CubeMapSample<'_> {
    /// Whether [`CubeMapSample::texture`] begins with [`DDS_MAGIC`] — true for
    /// every retail sample.
    ///
    /// A report, not a gate: `parse` accepts a blob that fails this. It is here
    /// so a consumer that is about to hand the bytes to a DDS reader can take
    /// the other branch — the `0xFFFFFFFF` fallback texture — instead of
    /// erroring.
    #[must_use]
    pub fn has_dds_magic(&self) -> bool {
        self.texture.starts_with(&DDS_MAGIC)
    }
}

/// A decoded `CubeMap` chunk payload — `baseId 19`.
///
/// Carried by many retail maps, few of which hold a sample; a sampled chunk
/// has 1, 2, 3 or 8.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct CubeMapChunk<'a> {
    /// Every sample, in file order, each borrowing its own blob from the
    /// payload.
    pub samples: Vec<CubeMapSample<'a>>,
}

impl<'a> CubeMapChunk<'a> {
    /// Decodes a [`ChunkTag::CubeMap`](super::ChunkTag::CubeMap) payload.
    ///
    /// The record stream is `tag 0` + `u16 count` + `count ×` (20-byte record
    /// followed by its blob), then `0xFF`. The tag is a **bare byte** — this
    /// chunk's pipeline selects the 1-byte framing mode itself.
    ///
    /// Records are **unaligned**: the first begins at payload offset 11 and
    /// each later one is shifted by the preceding `blob_size`. Every field is
    /// read through the cursor a byte at a time, so alignment never arises.
    ///
    /// # Errors
    ///
    /// [`CubeMapError::BadMagic`], [`CubeMapError::UnsupportedVersion`],
    /// [`CubeMapError::UnexpectedTag`] (a missing terminator included), or
    /// [`CubeMapError::Cursor`] for a truncated payload, a count the payload
    /// could not hold, or a `blob_size` running past the end, the wrapping one
    /// included.
    pub fn parse(payload: &'a [u8]) -> Result<Self, CubeMapError> {
        let mut cur = Cursor::new(payload);

        let magic = cur.u32_le()?;
        if magic != CUBE_MAP_MAGIC {
            return Err(CubeMapError::BadMagic { found: magic });
        }
        let version = cur.u32_le()?;
        if version != CUBE_MAP_VERSION {
            return Err(CubeMapError::UnsupportedVersion { found: version });
        }

        bare_tag(&mut cur, CUBE_MAP_TAG_SAMPLES, |expected, found| {
            CubeMapError::UnexpectedTag { expected, found }
        })?;
        let count = usize::from(cur.u16_le()?);
        // Bounded by the *record* stride only: a record's blob is variable and
        // is bounded per record below, so this is a sound lower bound on what
        // the payload must hold.
        let count = cur.bounded_count(count, CUBE_MAP_RECORD_LEN)?;
        let mut samples = Vec::with_capacity(count);
        for _ in 0..count {
            let blob_size = cur.u32_le()?;
            let position = [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?];
            let flag = cur.u32_le()?;
            // `take` bounds `cursor + blob_size` with a `checked_add`, so a
            // huge size cannot wrap. The saturation below only matters on a
            // 32-bit target, where a `blob_size` above `usize::MAX` is
            // unrepresentable; `take` then fails it as truncation.
            let len = usize::try_from(blob_size).unwrap_or(usize::MAX);
            let texture = cur.take(len)?;
            samples.push(CubeMapSample {
                position,
                flag,
                texture,
            });
        }

        bare_tag(&mut cur, TAG_TERMINATOR, |expected, found| {
            CubeMapError::UnexpectedTag { expected, found }
        })?;

        Ok(Self { samples })
    }
}

/// What can go wrong decoding a `CubeMap` chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CubeMapError {
    /// A read ran past the end of the payload, the sample count could not fit
    /// in the bytes remaining, or a `blob_size` ran past the end.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`CUBE_MAP_MAGIC`].
    #[error("bad cube map magic: expected {CUBE_MAP_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version word is not [`CUBE_MAP_VERSION`].
    #[error("unsupported cube map version {found}: only {CUBE_MAP_VERSION} is known")]
    UnsupportedVersion {
        /// The version actually present.
        found: u32,
    },
    /// A bare record tag byte is not the one the fixed sequence requires. The
    /// missing `0xFF` terminator arrives here too, as `expected: 255`.
    #[error("expected cube map record tag {expected}, found {found}")]
    UnexpectedTag {
        /// The tag the sequence requires at this position.
        expected: u8,
        /// The tag byte actually present.
        found: u8,
    },
}

#[cfg(test)]
mod tests;
