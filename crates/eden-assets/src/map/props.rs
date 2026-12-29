//! The `Props` chunk (`baseId 4`) -- **authored** static prop placement.
//!
//! This is the placement chunk that ships instances. A map states, for every
//! prop an artist put down, which model file it uses, where it stands, how it
//! is oriented and how big it is; exactly those are placed and no others.
//!
//! # Props are not foliage, and this module is not the foliage path
//!
//! The distinction is the
//! trap worth naming first, because the two systems sit one `baseId` apart:
//!
//! | | **Props** -- `baseId 4`, this module | **Foliage** -- `baseId 3`, [`super::zones`] |
//! |---|---|---|
//! | Placement | explicit authored instance list | procedural scatter at load |
//! | Per-instance data in the file | yes -- 297,916 instances | **none** |
//! | RNG | none | one random draw, seeded per zone |
//!
//! Nothing in this module is generated, seeded or reproducible-by-stream.
//! A prop is where the file says it is. Conversely nothing here decodes
//! foliage: a reader that expected an instance list in the `Zones` chunk, or
//! a scatter seed in this one, is looking at the wrong system.
//!
//! # Orientation is an orthonormal basis, not `sin`/`cos`
//!
//! Each record stores **two** 3-vectors, `A` at `+0x0E` and `B` at `+0x1A`.
//! In all 297,916 retail instances `|A| = 1`, `|B| = 1` and `A . B = 0`, worst
//! deviation `8.94e-8`. They are two columns of a rotation basis; the third is
//! `A x B`, **constructed at use and never stored**
//! ([`PropInstance::basis_c`]).
//!
//! A reader that took the two floats at `+0x1A`/`+0x1E` for a yaw's sine and
//! cosine (a pure-yaw prop has `B = (-sin, cos, 0)`) would lose every tilted
//! prop; `basis_is_the_sin_cos_reading_would_lose` pins the difference.
//!
//! Eden **does not reject** a record whose basis is not orthonormal: the game
//! loads such bytes. [`PropInstance::basis_error`] reports the deviation and
//! [`PropInstance::is_orthonormal`] tests it against a tolerance, so a
//! consumer that relies on the invariant can decide for itself.
//!
//! # What this module does not decode, stated plainly
//!
//! - **`unknown_2a` (`f32 @ +0x2A`) and `flags_2e` (`u8 @ +0x2E`) keep
//!   names that claim nothing** (see the fields): `+0x2A` is the prop's
//!   partition radius and two flag bits are known; the other flag bits are
//!   not.
//! - **Sections 1-6 after the array are other parsers' business.** The
//!   payload is a section stream; this parser reads
//!   section 0 and stops at the end of the prop array, reporting where
//!   ([`PropsChunk::consumed_bytes`]); `super::prop_lightmaps` walks the rest.
//! - **[`PropsChunk::prop_array_size`] bounds nothing.** It is section 0's
//!   `u32` size. It is only checked to fit in the payload; the records are
//!   then walked by the cursor, and every read here is a [`Cursor`] read.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** [`MIN_PAYLOAD_LEN`] = **12 bytes**: the
//!    `u32` signature, `u8` version, section 0's `u8` tag and `u32` size, and
//!    the `u16` prop count, with no instances. A map with no props is
//!    structurally well-formed.
//! 2. **Maximum induced allocation.** Two levers, both bounded against the
//!    payload before they size anything.
//!
//!    - The instance array. `prop_count` is a `u16`, so the format's own
//!      ceiling is 65,535 records. **The on-disk record is 48 bytes and the
//!      decoded one is not** -- [`PropInstance`] measures 72 bytes on a
//!      64-bit target, because the `u8` footprint count becomes a `Vec` with
//!      a pointer, a length and a capacity. Quoting the on-disk figure
//!      (`65535 * 48` = 3.1 MiB) understates the heap by **1.5x**; the honest
//!      ceiling is `65535 * size_of::<PropInstance>()` = **~4.5 MiB**.
//!      `decoded_records_are_wider_than_their_on_disk_form` pins that ratio,
//!      so adding a field to the record moves the bound here first.
//!    - The footprint polygons. Each is a `u8` count of 8-byte vertices, so
//!      at most 2,040 bytes per instance -- but in the abstract
//!      `65535 * 255 * 8` is **127 MiB**, which is why the count is never
//!      trusted on its own.
//!
//!    Neither is allocated from a raw count. Both go through
//!    [`Cursor::bounded_count`] against the bytes actually remaining, so a
//!    count larger than the payload could ever fill is
//!    [`eden_core::CursorErrorKind::ImplausibleCount`] and nothing is
//!    reserved. **The operative bound is therefore the payload length**: the
//!    instance array cannot exceed `payload / 48 * 72` = 1.5x the payload,
//!    the footprints cannot exceed the payload, and peak heap stays under
//!    **2.5x the payload length**. Retail's largest map holds 3,776
//!    instances.
//! 3. **Truncation.** Every field is read through the bounds-checked cursor;
//!    a short payload is [`PropsError::Cursor`] and never a partial instance.
//!    All-or-nothing: a failed chunk is discarded whole.
//! 4. **Unknown version.** The `u8` versions `0x11` and `0x12` are accepted
//!    and read with one record layout; any other is
//!    [`PropsError::UnsupportedVersion`]. A section tag other than 0 is
//!    [`PropsError::BadSectionTag`].
//! 5. **Invalid offset.** There are none. Every length in this chunk is
//!    relative to the cursor -- a record count, a vertex count -- so there is
//!    no offset for a hostile file to lie about. The one *declared* length
//!    ([`PropsChunk::prop_array_size`]) positions nothing; one larger than
//!    the bytes after it is [`PropsError::SectionOverrun`].
//!
//! # Streams
//!
//! Every map ships as two streams of one MFT chain. The chain head (stream 1)
//! carries the stage-2 chunks and the prop instances; the stage-1 `Props` chunks
//! are empty.

use eden_core::{Cursor, CursorError};

/// The `u32` signature at the head of the payload, the same in every retail
/// map container carrying this chunk.
pub const PROPS_MAGIC: u32 = 0x3958_3392;

/// The usual `u8` version at `+0x04`, the same in every retail map container
/// carrying this chunk.
pub const PROPS_VERSION: u8 = 0x11;

/// The other `u8` version accepted, read with the same record layout.
pub const PROPS_VERSION_ALT: u8 = 0x12;

/// Section 0's `u8` tag at `+0x05`: the instance array.
pub const PROPS_SECTION_TAG: u8 = 0;

/// Bytes of fixed header before the first instance: signature, version,
/// section 0's tag and size, prop count.
pub const HEADER_LEN: usize = 12;

/// The smallest payload [`PropsChunk::parse`] accepts: the header alone,
/// declaring no instances.
pub const MIN_PAYLOAD_LEN: usize = HEADER_LEN;

/// On-disk size of one instance record's fixed head, `+0x00..+0x30`, up to
/// and including the `u8` footprint-vertex count.
///
/// The record's full stride is `PROP_RECORD_HEAD_LEN + n * FOOTPRINT_VERTEX_LEN`.
pub const PROP_RECORD_HEAD_LEN: usize = 48;

/// On-disk size of one footprint vertex: two `f32`.
pub const FOOTPRINT_VERTEX_LEN: usize = 8;

/// One authored prop instance: the 48-byte record head and its footprint
/// polygon.
///
/// Explicit placement. Contrast [`super::zones::Zone`], which authors a
/// *generator* rather than instances -- a type that stored foliage instances
/// would misrepresent that format and invite a divergent scatter.
#[derive(Clone, PartialEq, Debug)]
pub struct PropInstance {
    /// `+0x00` -- index into this map's `Props` **path table**: the
    /// variant-1 sibling chunk of the same base tag, chunk id `0x2100_0004`
    /// (see [`super::ChunkId::is_path_table`]).
    ///
    /// Carried **raw and unresolved**: this module is given one chunk's bytes
    /// and does not hold the table. It is an attacker-controlled index; one
    /// past the table refuses the whole chunk, and
    /// [`PropsChunk::check_filename_indices`] is the seam for that.
    ///
    /// Resolving one runs `id = n0 + n1 * 0xff00 - 0xff00ff` on the table
    /// entry and yields a `.dat` file id naming an
    /// FFNA **model** file -- whose chunk vocabulary is *not* the map's
    /// 23-tag table. That is the boundary where map data crosses into the
    /// model domain.
    pub filename_index: u16,
    /// `+0x02` -- world position, three `f32`.
    pub position: [f32; 3],
    /// `+0x0E` and `+0x1A` -- orientation basis columns `A` and `B`.
    ///
    /// Orthonormal in retail data. The third column is **not stored**; see
    /// [`PropInstance::basis_c`]. These are not a sine and a cosine -- see the
    /// module docs.
    pub basis: [[f32; 3]; 2],
    /// `+0x26` -- **uniform** scale. There is no per-axis scale in this
    /// format. Retail range `0.498 .. 1.992`.
    pub scale: f32,
    /// `+0x2A` -- the prop's partition radius: when it is `0`, the model's
    /// radius times [`PropInstance::scale`] is used (or `200.0` when that is
    /// `0` too). Carried verbatim.
    pub unknown_2a: f32,
    /// `+0x2E` -- a byte of flags, carried verbatim. Two bits are known: bit 1
    /// puts the prop on the "always" list and bit 3 means no directional light
    /// (`eden-client` `map_content::geometry::PROP_ALWAYS_FLAG`,
    /// `PROP_NO_DIRECTIONAL_FLAG`); the rest are unknown.
    pub flags_2e: u8,
    /// `+0x30` -- the 2-D footprint polygon, `n` vertices where `n` is the
    /// `u8` at `+0x2F`, used for collision. Retail counts run 0
    /// (the common case) to 109.
    pub footprint: Vec<[f32; 2]>,
}

impl PropInstance {
    /// The third orientation basis column, `A x B`.
    ///
    /// **Constructed, never stored**: the file holds two vectors and the
    /// renderer needs three. The operand order is `c = a x b`
    /// -- `B x A` is the same axis negated and would mirror every prop.
    ///
    /// Well-defined for any input. For an orthonormal basis it is a unit
    /// vector; for a degenerate one (`A` parallel to `B`, either vector zero)
    /// it is the zero vector, and for a basis carrying a NaN it is NaN. None
    /// of those panic, and none is rejected at parse -- use
    /// [`PropInstance::basis_error`] to find out which you have.
    #[must_use]
    pub fn basis_c(&self) -> [f32; 3] {
        let [a, b] = self.basis;
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    /// How far this record's basis is from orthonormal: the largest of
    /// `||A| - 1|`, `||B| - 1|` and `|A . B|`.
    ///
    /// Zero for a perfect basis, and **NaN** if either vector carries one --
    /// so `error <= tolerance` is false for a NaN basis, which is the answer
    /// a caller wants.
    ///
    /// This exists because orthonormality is a property of retail
    /// data, not a checked property of the format: `basis_c` and any rotation
    /// matrix built from these columns rely on it, and a hostile or corrupt
    /// file is under no obligation to supply it.
    #[must_use]
    pub fn basis_error(&self) -> f32 {
        let [a, b] = self.basis;
        let dot = |u: [f32; 3], v: [f32; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
        let len_a = dot(a, a).sqrt();
        let len_b = dot(b, b).sqrt();
        let e = [(len_a - 1.0).abs(), (len_b - 1.0).abs(), dot(a, b).abs()];
        // `f32::max` propagates NaN only when *both* operands are NaN, so a
        // fold over it would hide a single NaN component. The explicit
        // `is_nan` keeps it, which is the reportable answer here.
        let mut worst = e[0];
        for v in e {
            if v.is_nan() || v > worst {
                worst = v;
            }
        }
        worst
    }

    /// Whether this record's basis is orthonormal to within `tolerance`:
    /// [`PropInstance::basis_error`] no greater than it.
    ///
    /// `false` for a basis carrying a NaN, since no comparison against one
    /// holds.
    #[must_use]
    pub fn is_orthonormal(&self, tolerance: f32) -> bool {
        self.basis_error() <= tolerance
    }

    /// Reads one 48-byte record head and its footprint polygon.
    fn read(cur: &mut Cursor<'_>) -> Result<Self, CursorError> {
        let filename_index = cur.u16_le()?;
        let position = vec3(cur)?;
        let basis = [vec3(cur)?, vec3(cur)?];
        let scale = cur.f32_le()?;
        let unknown_2a = cur.f32_le()?;
        let flags_2e = cur.u8()?;
        let vertex_count = usize::from(cur.u8()?);

        // At most 255 vertices, but 255 * 8 bytes need not be present: bound
        // the count against what is actually left before it sizes the Vec.
        let capacity = cur.bounded_count(vertex_count, FOOTPRINT_VERTEX_LEN)?;
        let mut footprint = Vec::with_capacity(capacity);
        for _ in 0..vertex_count {
            let x = cur.f32_le()?;
            let y = cur.f32_le()?;
            footprint.push([x, y]);
        }

        Ok(Self {
            filename_index,
            position,
            basis,
            scale,
            unknown_2a,
            flags_2e,
            footprint,
        })
    }
}

/// A decoded `Props` chunk payload, up to the end of the instance array.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct PropsChunk {
    /// The `u8` version, [`PROPS_VERSION`] or [`PROPS_VERSION_ALT`]. Kept so
    /// a caller can report what it parsed.
    pub version: u8,
    /// Section 0's `u32` size at `+0x06`: the bytes after it through the
    /// end of the array. Checked to fit in the payload and otherwise used for
    /// nothing -- the array is walked record by record through the cursor.
    pub prop_array_size: u32,
    /// Every authored instance, in file order.
    ///
    /// **The position in this `Vec` is the instance index**, which is how
    /// anything referring to a prop from elsewhere in the map addresses it.
    pub props: Vec<PropInstance>,
    /// How many bytes of the payload the walk consumed: the header plus every
    /// instance record.
    ///
    /// This is the offset at which section 1 begins, so
    /// `consumed_bytes < payload.len()` is the normal case for a retail map
    /// rather than a sign of a short read.
    pub consumed_bytes: usize,
}

impl PropsChunk {
    /// Decodes a `Props` chunk payload -- the raw bytes of the map
    /// container's [`ChunkTag::Props`](super::ChunkTag::Props) chunk at
    /// variant 0.
    ///
    /// The walk stops at the end of the instance array; the trailing
    /// sections are not decoded and their bytes are left to
    /// [`PropsChunk::consumed_bytes`].
    ///
    /// # Errors
    ///
    /// [`PropsError::BadMagic`], [`PropsError::UnsupportedVersion`],
    /// [`PropsError::BadSectionTag`], [`PropsError::SectionOverrun`], or
    /// [`PropsError::Cursor`] for a truncated payload or a record count the
    /// payload could not hold. See the module docs' five parser questions.
    pub fn parse(payload: &[u8]) -> Result<Self, PropsError> {
        let mut cur = Cursor::new(payload);

        let magic = cur.u32_le()?;
        if magic != PROPS_MAGIC {
            return Err(PropsError::BadMagic { found: magic });
        }
        let version = cur.u8()?;
        if version != PROPS_VERSION && version != PROPS_VERSION_ALT {
            return Err(PropsError::UnsupportedVersion { found: version });
        }
        let tag = cur.u8()?;
        if tag != PROPS_SECTION_TAG {
            return Err(PropsError::BadSectionTag { found: tag });
        }
        let prop_array_size = cur.u32_le()?;
        // The declared section must fit after its header.
        if !usize::try_from(prop_array_size).is_ok_and(|size| size <= cur.remaining()) {
            return Err(PropsError::SectionOverrun {
                declared: prop_array_size,
                available: saturating_u32(cur.remaining()),
            });
        }
        let count = usize::from(cur.u16_le()?);

        // A declared count is refused against the bytes actually remaining
        // before it reserves anything. Every record is at least
        // PROP_RECORD_HEAD_LEN bytes, so this is a sound lower bound even
        // though records are variable length.
        let capacity = cur.bounded_count(count, PROP_RECORD_HEAD_LEN)?;
        let mut props = Vec::with_capacity(capacity);
        for _ in 0..count {
            props.push(PropInstance::read(&mut cur)?);
        }

        Ok(Self {
            version,
            prop_array_size,
            props,
            consumed_bytes: cur.position(),
        })
    }

    /// Range-checks every [`PropInstance::filename_index`] against a path
    /// table of `table_len` entries.
    ///
    /// Not done at parse time, because this module is handed one chunk's
    /// bytes and the table lives in the variant-1 sibling chunk. It is still
    /// **required** before an index is used: it comes straight out of the
    /// file, and the first bad one refuses the chunk.
    ///
    /// # Errors
    ///
    /// [`PropsError::FilenameIndexOutOfRange`] naming the first instance
    /// whose index the table cannot resolve.
    pub fn check_filename_indices(&self, table_len: usize) -> Result<(), PropsError> {
        for (i, prop) in self.props.iter().enumerate() {
            if usize::from(prop.filename_index) >= table_len {
                return Err(PropsError::FilenameIndexOutOfRange {
                    instance: saturating_u32(i),
                    index: prop.filename_index,
                    table_len: saturating_u32(table_len),
                });
            }
        }
        Ok(())
    }
}

/// Reads three consecutive little-endian `f32`. Rust evaluates array
/// elements left to right, so the components are read in file order.
fn vec3(cur: &mut Cursor<'_>) -> Result<[f32; 3], CursorError> {
    Ok([cur.f32_le()?, cur.f32_le()?, cur.f32_le()?])
}

/// Saturating `usize` -> `u32` for the counters carried in [`PropsError`],
/// which is `Copy` and allocation-free. Both callers are bounded by a `u16`
/// record count or by a payload far under 4 GiB, so saturation is defensive.
fn saturating_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// What can go wrong decoding a `Props` chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PropsError {
    /// A read ran past the end of the payload, or a record count could not
    /// fit in the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The payload does not begin with [`PROPS_MAGIC`].
    #[error("bad props magic: expected {PROPS_MAGIC:#010x}, found {found:#010x}")]
    BadMagic {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version byte is neither [`PROPS_VERSION`] nor [`PROPS_VERSION_ALT`].
    #[error("unsupported props version {found:#04x}: the client reads 0x11 and 0x12")]
    UnsupportedVersion {
        /// The version actually present.
        found: u8,
    },
    /// The first section is not [`PROPS_SECTION_TAG`].
    #[error("props section 0 expected, found tag {found}")]
    BadSectionTag {
        /// The tag actually present.
        found: u8,
    },
    /// Section 0 declares more bytes than follow its header.
    #[error("props section 0 declares {declared} bytes, {available} follow")]
    SectionOverrun {
        /// The declared size.
        declared: u32,
        /// The bytes after the section header.
        available: u32,
    },
    /// An instance names a path-table entry that does not exist. Raised only
    /// by [`PropsChunk::check_filename_indices`], never by `parse`, which
    /// does not hold the table.
    #[error("prop {instance} names filename index {index}, but the table holds {table_len}")]
    FilenameIndexOutOfRange {
        /// Position of the offending instance in [`PropsChunk::props`].
        instance: u32,
        /// The index read from the file.
        index: u16,
        /// How many entries the path table actually holds.
        table_len: u32,
    },
}

#[cfg(test)]
mod tests;
