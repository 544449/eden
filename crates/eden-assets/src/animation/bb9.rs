//! The compressed animation chunk, `0x0BB9` — the form that is actually on
//! disk.
//!
//! `0x0BB9` expands into **`0x0FA1`** — same 44 leading header bytes, same
//! records, key times decoded and Euler angle triples resolved to quaternions.
//! [`Bb9Chunk::parse`] performs the same expansion, straight into owned Rust
//! values.
//!
//! # Section order
//!
//! In file order:
//!
//! | # | Section | Present when | Stride |
//! |---|---|---|---|
//! | 1 | Header | always | [`BB9_HEADER_LEN`] = 44 |
//! | 2 | Bounding cylinders | `count > 0` at `+0x14` | 16, contents unknown |
//! | 3 | Action points | flags `0x0008` | `u32` count, then 24 |
//! | 4 | Bones | flags `0x0010` | `u32` count, one `u32` more, then variable |
//! | 5 | Phase timing | flags `0x0100` | `u32` count, then 5 |
//! | 6 | Segments | `count > 0` at `+0x18` — **no flag** | 22 |
//!
//! Sections 5 and 6 are read whether or not `0x0010` selected section 4.
//!
//! **TEN further flag bits select further sections and this parser stops
//! before them** — see [`BB9_FLAGS_UNPARSED_TAIL`]. Each adds a block to the
//! expanded chunk after the segments. They bound what
//! [`Bb9Chunk::consumed_bytes`] means: it is the offset those sections begin
//! at, not the end of the chunk.
//!
//! # The bone section is the whole format
//!
//! Per bone, a 22-byte header — the 16 bytes of [`BoneRecord`] plus three
//! `u16` key counts — and then six runs in a fixed order, times before values
//! in each pair:
//!
//! 1. translation times, delta-delta VLE ([`vle::expand_times`]);
//! 2. translation values, **uncompressed** `f32` triples;
//! 3. rotation times, delta-delta VLE;
//! 4. rotation values, **three interleaved signed-delta VLE `u16` Euler
//!    angles per key** — see [`Bb9Chunk::parse`];
//! 5. scale times, delta-delta VLE;
//! 6. scale values, uncompressed `f32` triples.
//!
//! In the expanded block a translation or scale key is 16 bytes (a `u32` tick
//! and three `f32`) and a rotation key 20 (a tick and four `f32`), after the
//! three `u16` counts.
//!
//! # The five parser questions
//!
//! See [`super`]; the answers specific to this chunk:
//!
//! 1. **Minimum valid input.** 44 bytes: a header selecting no section, with
//!    both counts zero.
//! 2. **Maximum allocation.** Proportional to the input. Every count is
//!    checked against the bytes remaining at the smallest stride the section
//!    can have before anything is reserved, and the tight cases are the VLE
//!    runs at one byte per key time and three bytes per rotation key.
//! 3. **Truncation.** [`AnimationError::Cursor`], at the first read that
//!    would run past the chunk.
//! 4. **Unknown version.** Not gated here; see [`Bb9Chunk::version`].
//! 5. **Invalid offset.** None exist — the format has no offset table, only
//!    lengths. [`Bb9Chunk::consumed_bytes`] is the handle for that.

use std::sync::OnceLock;

use eden_core::Cursor;

use super::{
    AnimationError, BONE_RECORD_LEN, BoneKeys, BoneRecord, QuatKey, Vec3Key, saturating_u32, vle,
};

/// RIFF chunk id of the compressed animation chunk.
pub const BB9_CHUNK_ID: u32 = 0x0000_0BB9;

/// Bytes of the compressed chunk's header.
///
/// The expanded header ([`super::fa1::FA1_HEADER_LEN`]) begins with these bytes,
/// verbatim.
pub const BB9_HEADER_LEN: usize = 0x2C;

/// Bytes of one bounding-cylinder record. Contents unknown.
pub const BOUNDING_CYLINDER_LEN: usize = 0x10;

/// Bytes of one action-point record.
///
/// Under flag [`BB9_FLAG_ACTION_POINTS`] a `u32` count precedes the records,
/// which are copied verbatim.
pub const ACTION_POINT_LEN: usize = 0x18;

/// Bytes of one compressed per-bone header: [`BoneRecord`] plus three `u16`
/// key counts.
pub const BONE_HEADER_LEN: usize = 0x16;

/// Bytes of one phase-timing entry.
///
/// The block is copied verbatim; see [`PhaseBlock`] for the split.
pub const PHASE_ENTRY_LEN: usize = 5;

/// Bytes of one compressed segment record.
///
/// A record expands to 23 bytes.
pub const SEGMENT_LEN: usize = 0x16;

/// Header flag `0x0008` — an action-point section follows the bounding
/// cylinders.
///
/// The records are the expanded chunk's action points.
pub const BB9_FLAG_ACTION_POINTS: u32 = 0x0008;

/// Header flag `0x0010` — a bone/keyframe section follows.
pub const BB9_FLAG_BONES: u32 = 0x0010;

/// Header flag `0x0100` — a phase-timing block follows.
pub const BB9_FLAG_PHASE_TIMING: u32 = 0x0100;

/// The flag bits that select sections **after** the segments, which this
/// parser does not decode.
///
/// Recorded because a caller that sees one of these set knows
/// [`Bb9Chunk::consumed_bytes`] will fall well short of the chunk length for a
/// reason other than a short read.
///
/// Eight of the ten select animation blocks, of which one (texture animation) is compressed with the VLE codec [`crate::animation::vle`] implements; the other two are sounds and sequence deformers. The login scene uses some: file `386733` carries colour and cloud-scale animations, and the sky `386743` texture animations.
pub const BB9_FLAGS_UNPARSED_TAIL: u32 =
    0x0020 | 0x0040 | 0x0080 | 0x0200 | 0x0400 | 0x0800 | 0x1000 | 0x2000 | 0x4000 | 0x8000;

/// `2 * pi / 65535` — the scale from an angle word to radians.
///
/// `angle = word * SCALE - pi`. It is `2*pi / 65535`, **not** `2*pi / 65536`:
/// the mapping is `[0, 65535] -> [-pi, +pi]` with both endpoints exact.
///
/// `2*pi / 65536` is close but wrong (relative error 1.5e-5, worst-case
/// 9.6e-5 rad).
pub const ANGLE_SCALE: f32 = 9.587_526_4e-5;

/// The bias applied after [`ANGLE_SCALE`]. The `f32` nearest `-pi`.
pub const ANGLE_BIAS: f32 = -std::f32::consts::PI;

/// One compressed animation chunk, decoded.
///
/// Everything variable-length is owned; the two sections the expansion copies
/// verbatim and this module does not interpret are borrowed views into the
/// caller's buffer.
#[derive(Clone, PartialEq, Debug)]
pub struct Bb9Chunk<'a> {
    header: Bb9Header,
    bounding_cylinders: &'a [u8],
    action_points: Vec<ActionPointEntry>,
    bones: Vec<Bone>,
    bone_section_word: Option<u32>,
    phase: Option<PhaseBlock<'a>>,
    segments: Vec<SegmentEntry>,
    consumed_bytes: usize,
}

/// The 44-byte header, decoded.
///
/// Only three of its eleven words have a known meaning; the rest carry neutral
/// names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bb9Header {
    /// `+0x00` — the version word.
    ///
    /// **Not gated here.** It is copied through to the expanded header, and the
    /// gate is on the *expanded* chunk ([`super::fa1::FA1_VERSION`]). A caller
    /// that wants that gate applies it to this value.
    pub version: u32,
    /// `+0x04` — Carried verbatim; meaning unknown.
    pub word_04: u32,
    /// `+0x08` — the section flags. Bits `0x0008`, `0x0010` and `0x0100` select
    /// sections.
    pub flags: u32,
    /// `+0x0C` and `+0x10` — two words of unknown meaning, carried verbatim;
    /// nothing here uses them.
    pub header_words: [u32; 2],
    /// `+0x14` — how many 16-byte bounding-cylinder records follow the
    /// header.
    pub bounding_cylinder_count: u32,
    /// `+0x18` — how many 22-byte [`SegmentEntry`] records the chunk ends
    /// with.
    ///
    /// **No flag gates the segment section**; this count alone decides it.
    pub segment_count: u32,
    /// `+0x1C` .. `+0x2B` — four words of unknown meaning, carried verbatim.
    pub reserved: [u32; 4],
}

/// One 24-byte action-point record.
///
/// Copied verbatim into the expanded chunk; a point is looked up by its `id`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ActionPointEntry {
    /// `+0x00` — the action point's id.
    pub id: u32,
    /// `+0x04` — its position.
    pub position: [f32; 3],
    /// `+0x10` — eight bytes of unknown meaning, carried verbatim.
    pub unknown: [u8; 8],
}

/// One 22-byte segment record — a named, timed window into the clip.
///
/// `+0x0E` is the `f32` `param` and `+0x12` the `loop_start_offset`; the
/// expanded record holds them the other way round.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SegmentEntry {
    /// `+0x00` — the sequence hash ([`super::fa1::Fa1Segment::hash`]).
    pub hash: u32,
    /// `+0x04` — start time, in ticks of 1/100000 s.
    pub start_tick: u32,
    /// `+0x08` — end time, in ticks of 1/100000 s.
    pub end_tick: u32,
    /// `+0x0C` — Assumed: first index into the [`PhaseBlock`].
    pub phase_start: u8,
    /// `+0x0D` — Assumed: one past the last phase index.
    pub phase_end: u8,
    /// `+0x0E`, read as an `f32`; meaning unknown.
    pub param: f32,
    /// `+0x12`, the intro length
    /// ([`super::fa1::Fa1Segment::loop_start_offset`]).
    pub loop_start_offset: u32,
}

/// The phase-timing block: a count, then `count * 5` bytes.
///
/// Assumed: `u32 times[count]` followed by `u8 flags[count]`, which fits the
/// size exactly. [`PhaseBlock::times`] and [`PhaseBlock::phase_flags`] apply
/// it; [`PhaseBlock::raw`] does not.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PhaseBlock<'a> {
    count: usize,
    time_bytes: &'a [u8],
    flag_bytes: &'a [u8],
}

impl<'a> PhaseBlock<'a> {
    /// How many entries the block declares.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.count
    }

    /// The whole block, `count * 5` bytes, exactly as stored. The one accessor
    /// here that assumes no split.
    #[must_use]
    pub const fn raw(&self) -> (&'a [u8], &'a [u8]) {
        (self.time_bytes, self.flag_bytes)
    }

    /// Assumed: the leading `count` `u32` phase times, in ticks of 1/100000 s.
    /// See the type docs before relying on this.
    pub fn times(&self) -> impl Iterator<Item = u32> + 'a {
        self.time_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
    }

    /// Assumed: the trailing `count` flag bytes. See the type docs before
    /// relying on this.
    #[must_use]
    pub const fn phase_flags(&self) -> &'a [u8] {
        self.flag_bytes
    }
}

/// One bone: its static record and its three decoded key tracks.
#[derive(Clone, PartialEq, Debug)]
pub struct Bone {
    /// The 16 bytes copied straight into the expanded chunk.
    pub record: BoneRecord,
    /// The three tracks, expanded.
    pub keys: BoneKeys,
}

impl<'a> Bb9Chunk<'a> {
    /// Decodes a `0x0BB9` chunk payload — the chunk's bytes, starting at its
    /// header, without the RIFF tag and length.
    ///
    /// The walk stops after the segment array; see the module docs on the
    /// ten further flag-gated sections and
    /// [`Bb9Chunk::consumed_bytes`].
    ///
    /// # Errors
    ///
    /// [`AnimationError::Cursor`] for a truncated chunk or a count the chunk
    /// could not hold, [`AnimationError::TimesNotMonotonic`] or one of the
    /// two overlong-VLE variants for a corrupt key stream, and
    /// [`AnimationError::RotationNotUnit`] for a rotation key whose magnitude
    /// is off (it cannot fire here, because a rotation built from three
    /// rotation matrices is unit whatever its words, so a misread stream is
    /// caught by the time and VLE checks only).
    pub fn parse(payload: &'a [u8]) -> Result<Self, AnimationError> {
        let mut cur = Cursor::new(payload);
        let header = Bb9Header::read(&mut cur)?;

        let cylinder_bytes = cur.bounded_count(
            usize::try_from(header.bounding_cylinder_count).unwrap_or(usize::MAX),
            BOUNDING_CYLINDER_LEN,
        )?;
        // `bounded_count` has already proved this product fits in the bytes
        // remaining, so the saturation is defensive rather than a real path.
        let bounding_cylinders = cur.take(cylinder_bytes.saturating_mul(BOUNDING_CYLINDER_LEN))?;

        let action_points = if header.flags & BB9_FLAG_ACTION_POINTS == 0 {
            Vec::new()
        } else {
            read_action_points(&mut cur)?
        };

        let (bone_section_word, bones) = if header.flags & BB9_FLAG_BONES == 0 {
            (None, Vec::new())
        } else {
            let count = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
            // The second word of the bone section, copied to the expanded
            // header. The section starts with eight bytes, not four.
            let word = cur.u32_le()?;
            (Some(word), read_bones(&mut cur, count)?)
        };

        let phase = if header.flags & BB9_FLAG_PHASE_TIMING == 0 {
            None
        } else {
            Some(read_phase(&mut cur)?)
        };

        let segments = read_segments(&mut cur, header.segment_count)?;

        Ok(Self {
            header,
            bounding_cylinders,
            action_points,
            bones,
            bone_section_word,
            phase,
            segments,
            consumed_bytes: cur.position(),
        })
    }

    /// The decoded 44-byte header.
    #[must_use]
    pub const fn header(&self) -> &Bb9Header {
        &self.header
    }

    /// The header's version word. See [`Bb9Header::version`] — this parser
    /// does not gate on it.
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.header.version
    }

    /// The bounding-cylinder records, `16 * count` bytes, **uninterpreted**.
    #[must_use]
    pub const fn bounding_cylinders(&self) -> &'a [u8] {
        self.bounding_cylinders
    }

    /// The action-point records, empty when flag [`BB9_FLAG_ACTION_POINTS`] is clear.
    #[must_use]
    pub fn action_points(&self) -> &[ActionPointEntry] {
        &self.action_points
    }

    /// The bones, in file order — which is the order any hierarchy encoding
    /// in [`BoneRecord::flags`] is relative to. Empty when flag
    /// [`BB9_FLAG_BONES`] is clear.
    #[must_use]
    pub fn bones(&self) -> &[Bone] {
        &self.bones
    }

    /// The second `u32` of the bone section, present only when that section
    /// is. Meaning unknown; often 3.
    #[must_use]
    pub const fn bone_section_word(&self) -> Option<u32> {
        self.bone_section_word
    }

    /// The phase-timing block, present only when flag
    /// [`BB9_FLAG_PHASE_TIMING`] is set.
    #[must_use]
    pub const fn phase(&self) -> Option<PhaseBlock<'a>> {
        self.phase
    }

    /// The segment records. Gated by a count, not a flag.
    #[must_use]
    pub fn segments(&self) -> &[SegmentEntry] {
        &self.segments
    }

    /// How many bytes of the payload the walk consumed.
    ///
    /// This is the offset at which the ten **unparsed** flag-gated sections
    /// begin (see the module docs), so `consumed_bytes < payload.len()` is
    /// the normal case for a retail chunk rather than a sign of a short read.
    #[must_use]
    pub const fn consumed_bytes(&self) -> usize {
        self.consumed_bytes
    }
}

impl Bb9Header {
    /// Reads the 44-byte header.
    fn read(cur: &mut Cursor<'_>) -> Result<Self, AnimationError> {
        Ok(Self {
            version: cur.u32_le()?,
            word_04: cur.u32_le()?,
            flags: cur.u32_le()?,
            header_words: [cur.u32_le()?, cur.u32_le()?],
            bounding_cylinder_count: cur.u32_le()?,
            segment_count: cur.u32_le()?,
            reserved: [cur.u32_le()?, cur.u32_le()?, cur.u32_le()?, cur.u32_le()?],
        })
    }
}

fn read_action_points(cur: &mut Cursor<'_>) -> Result<Vec<ActionPointEntry>, AnimationError> {
    let count = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
    let capacity = cur.bounded_count(count, ACTION_POINT_LEN)?;
    let mut out = Vec::with_capacity(capacity);
    for _ in 0..count {
        out.push(ActionPointEntry {
            id: cur.u32_le()?,
            position: [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?],
            unknown: cur.array::<8>()?,
        });
    }
    Ok(out)
}

fn read_segments(cur: &mut Cursor<'_>, count: u32) -> Result<Vec<SegmentEntry>, AnimationError> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    let capacity = cur.bounded_count(count, SEGMENT_LEN)?;
    let mut out = Vec::with_capacity(capacity);
    for _ in 0..count {
        out.push(SegmentEntry {
            hash: cur.u32_le()?,
            start_tick: cur.u32_le()?,
            end_tick: cur.u32_le()?,
            phase_start: cur.u8()?,
            phase_end: cur.u8()?,
            param: cur.f32_le()?,
            loop_start_offset: cur.u32_le()?,
        });
    }
    Ok(out)
}

fn read_phase<'a>(cur: &mut Cursor<'a>) -> Result<PhaseBlock<'a>, AnimationError> {
    let count = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
    let count = cur.bounded_count(count, PHASE_ENTRY_LEN)?;
    // `bounded_count` has just proved `count * 5` fits in the bytes
    // remaining, so neither product can overflow.
    let time_bytes = cur.take(count.saturating_mul(4))?;
    let flag_bytes = cur.take(count)?;
    Ok(PhaseBlock {
        count,
        time_bytes,
        flag_bytes,
    })
}

fn read_bones(cur: &mut Cursor<'_>, count: usize) -> Result<Vec<Bone>, AnimationError> {
    let capacity = cur.bounded_count(count, BONE_HEADER_LEN)?;
    let mut out = Vec::with_capacity(capacity);
    for index in 0..count {
        out.push(read_bone(cur, saturating_u32(index))?);
    }
    Ok(out)
}

fn read_bone(cur: &mut Cursor<'_>, index: u32) -> Result<Bone, AnimationError> {
    let record = BoneRecord::read(cur)?;
    debug_assert_eq!(BONE_RECORD_LEN + 6, BONE_HEADER_LEN);
    let translation_count = usize::from(cur.u16_le()?);
    let rotation_count = usize::from(cur.u16_le()?);
    let scale_count = usize::from(cur.u16_le()?);

    let translation = read_vec3_track(cur, translation_count)?;
    let rotation = read_rotation_track(cur, rotation_count, index)?;
    let scale = read_vec3_track(cur, scale_count)?;

    Ok(Bone {
        record,
        keys: BoneKeys {
            translation,
            rotation,
            scale,
        },
    })
}

/// Times then values, the values uncompressed.
fn read_vec3_track(cur: &mut Cursor<'_>, count: usize) -> Result<Vec<Vec3Key>, AnimationError> {
    let times = vle::expand_times(cur, count)?;
    let capacity = cur.bounded_count(count, VEC3_VALUE_LEN)?;
    // `bounded_count` proved the whole run fits, so it is taken at once and
    // split: the same bytes as a read per key (one key is one time).
    let values = cur.take(capacity.saturating_mul(VEC3_VALUE_LEN))?;
    let mut out = Vec::with_capacity(capacity);
    for (tick, value) in times
        .into_iter()
        .zip(values.as_chunks::<VEC3_VALUE_LEN>().0.iter())
    {
        let f = |at: usize| {
            value
                .get(at..at.saturating_add(4))
                .and_then(|w| <[u8; 4]>::try_from(w).ok())
                .map_or(0.0, f32::from_le_bytes)
        };
        out.push(Vec3Key {
            tick,
            value: [f(0), f(4), f(8)],
        });
    }
    Ok(out)
}

/// Bytes of one uncompressed `[f32; 3]` key value.
const VEC3_VALUE_LEN: usize = 12;

/// Times, then three interleaved signed-delta VLE angle streams per key.
///
/// Each stream is seeded with **its own axis's** previous word, the first key
/// seeding from zero, so the three are decoded together key by key rather
/// than as three separate runs.
fn read_rotation_track(
    cur: &mut Cursor<'_>,
    count: usize,
    bone: u32,
) -> Result<Vec<QuatKey>, AnimationError> {
    let times = vle::expand_times(cur, count)?;
    // Three VLE values per key, each at least one byte.
    let capacity = cur.bounded_count(count, 3)?;
    let mut out: Vec<QuatKey> = Vec::with_capacity(capacity);

    // Every key's words off the bytes at once (`vle::angle_words`, for
    // speed); a word that will not decode is reported by the cursor walk
    // after it. A rotation that is not a rotation fails at the same key
    // either way: the words before it decode the same.
    if let Some((words, used)) =
        vle::remaining(cur).and_then(|rest| vle::angle_words(rest, times.len(), capacity))
    {
        cur.skip(used)?;
        for (index, (tick, words)) in times.into_iter().zip(words).enumerate() {
            push_rotation(&mut out, (bone, index), tick, words)?;
        }
        return Ok(out);
    }
    let mut words = [0u16; 3];
    for (index, tick) in times.into_iter().enumerate() {
        words[0] = vle::expand_angle(cur, words[0])?;
        words[1] = vle::expand_angle(cur, words[1])?;
        words[2] = vle::expand_angle(cur, words[2])?;
        push_rotation(&mut out, (bone, index), tick, words)?;
    }
    Ok(out)
}

/// One rotation key from its three angle words, checked and canonicalised
/// against the key before it, onto `out`.
fn push_rotation(
    out: &mut Vec<QuatKey>,
    (bone, index): (u32, usize),
    tick: u32,
    words: [u16; 3],
) -> Result<(), AnimationError> {
    let mut rotation = quaternion_from_angle_words(words);

    // The magnitude check comes before the hemisphere flip, which cannot
    // change a magnitude.
    let mag_sq = dot(rotation, rotation);
    // The bound is `|1 - m| <= 0.1f`, compared in `f64`.
    if (1.0 - f64::from(mag_sq)).abs() > f64::from(0.1_f32) {
        return Err(AnimationError::RotationNotUnit {
            bone,
            key: saturating_u32(index),
            mag_sq,
        });
    }

    // Canonicalisation, both halves. Skipping the first is harmless under
    // NLERP, and still a difference in the decoded data.
    let flip = match out.last() {
        None => rotation[3] < 0.0,
        Some(previous) => dot(rotation, previous.rotation) < 0.0,
    };
    if flip {
        rotation = [-rotation[0], -rotation[1], -rotation[2], -rotation[3]];
    }

    out.push(QuatKey { tick, rotation });
    Ok(())
}

/// `((a0·b0 + a1·b1) + a2·b2) + a3·b3` in `f64`, stored `f32`
/// (the magnitude and continuity tests).
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client rounds the f64 to f32"
)]
fn dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    let w = f64::from;
    (((w(a[0]) * w(b[0]) + w(a[1]) * w(b[1])) + w(a[2]) * w(b[2])) + w(a[3]) * w(b[3])) as f32
}

/// Converts one key's three angle words into its quaternion.
///
/// For the first, second and third angle streams `x`, `y`, `z`:
///
/// * the basis is `Rz(z) * Ry(y) * Rx(x)` — the streams are **X, Y, Z in
///   decode order**, composed **Z outermost**;
/// * a quaternion is extracted from that basis by the standard four-branch
///   trace method, selecting on the largest diagonal term;
/// * the result is the quaternion whose **column-vector** rotation matrix is
///   that basis.
///
/// Reading the same three streams as ZYX with all three angles negated and
/// an axis swap is a renderer's adaptation, **not** the game's convention.
///
/// **Precision:** `Rx`, `Ry`, `Rz` are built row-major (transposed form) and
/// multiplied `I · Rx · Ry · Rz` one matrix at a time, each element one `f64`
/// sum `(a0·b0 + a1·b1) + a2·b2` stored `f32`; the quaternion extraction
/// likewise rounds to `f32` at each store. The expanded keys match the
/// game's data bit for bit.
fn quaternion_from_angle_words(words: [u16; 3]) -> [f32; 4] {
    let (sin_x, cos_x) = angle_sin_cos(words[0]);
    let (sin_y, cos_y) = angle_sin_cos(words[1]);
    let (sin_z, cos_z) = angle_sin_cos(words[2]);
    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let rx = [[1.0, 0.0, 0.0], [0.0, cos_x, sin_x], [0.0, -sin_x, cos_x]];
    let ry = [[cos_y, 0.0, -sin_y], [0.0, 1.0, 0.0], [sin_y, 0.0, cos_y]];
    let rz = [[cos_z, sin_z, 0.0], [-sin_z, cos_z, 0.0], [0.0, 0.0, 1.0]];
    let m = mul3(mul3(mul3(identity, rx), ry), rz);
    quaternion_of_matrix(m)
}

/// The 3x3 product `a · b`, each element `f32((a0·b0 + a1·b1) + a2·b2)` in
/// `f64` (every product of two `f32` is exact there).
#[allow(
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "fixed 3x3 indices; the client stores an f32"
)]
fn mul3(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let w = f64::from;
    let mut c = [[0.0_f32; 3]; 3];
    for (r, row) in c.iter_mut().enumerate() {
        for (k, out) in row.iter_mut().enumerate() {
            *out = ((w(a[r][0]) * w(b[0][k]) + w(a[r][1]) * w(b[1][k])) + w(a[r][2]) * w(b[2][k]))
                as f32;
        }
    }
    c
}

/// Matrix to quaternion: `[x, y, z, w]` of a row-major matrix by the
/// four-branch trace method, `f64` between `f32` stores: the trace and each
/// root's argument are stored before the root, the root (`sqrt` in `f64`) and
/// `0.5 / root` after; a zero root divides by nothing.
#[allow(clippy::indexing_slicing, reason = "fixed 3x3 indices")]
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client rounds the f64 to f32"
)]
fn quaternion_of_matrix(m: [[f32; 3]; 3]) -> [f32; 4] {
    let w = f64::from;
    let st = |v: f64| v as f32;
    let half_over = |r: f32| if r == 0.0 { r } else { st(0.5 / w(r)) };
    let [[m00, m01, m02], [m10, m11, m12], [m20, m21, m22]] = m;
    // Each root's argument `+ 1` is stored `f32`, then `sqrt` of it stored.
    let root_of = |chain: f64| st(w(st(chain + 1.0)).sqrt());
    let trace = st(w(m22) + (w(m11) + w(m00)));
    if trace > 0.0 {
        let r = root_of(w(trace));
        let inv = st(0.5 / w(r));
        return [
            st((w(m12) - w(m21)) * w(inv)),
            st((w(m20) - w(m02)) * w(inv)),
            st(w(inv) * (w(m01) - w(m10))),
            st(w(r) * 0.5),
        ];
    }
    // Here the difference and the `+ 1` are one chain, rounded once.
    if m11 < m00 && m22 < m00 {
        let r = root_of(w(m00) - (w(m11) + w(m22)));
        let inv = half_over(r);
        [
            st(w(r) * 0.5),
            st((w(m10) + w(m01)) * w(inv)),
            st(w(inv) * (w(m20) + w(m02))),
            st((w(m12) - w(m21)) * w(inv)),
        ]
    } else if m22 < m11 {
        let r = root_of(w(m11) - (w(m22) + w(m00)));
        let inv = half_over(r);
        [
            st(w(inv) * (w(m10) + w(m01))),
            st(w(r) * 0.5),
            st((w(m21) + w(m12)) * w(inv)),
            st((w(m20) - w(m02)) * w(inv)),
        ]
    } else {
        let r = root_of(w(m22) - (w(m11) + w(m00)));
        let inv = half_over(r);
        [
            st((w(m20) + w(m02)) * w(inv)),
            st(w(inv) * (w(m21) + w(m12))),
            st(w(r) * 0.5),
            st((w(m01) - w(m10)) * w(inv)),
        ]
    }
}

/// An angle word's angle (`word * ANGLE_SCALE + ANGLE_BIAS`), rounded to
/// `f32`, and its sine and cosine taken in `f64` and stored as `f32`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client rounds the f64 to f32"
)]
fn angle_sin_cos_computed(word: u16) -> (f32, f32) {
    // `f64` multiply and add, rounded once to `f32`; then `f64` `cos`/`sin` of
    // that `f32`, each rounded to `f32`.
    let angle =
        f64::from((f64::from(word) * f64::from(ANGLE_SCALE) + f64::from(ANGLE_BIAS)) as f32);
    (angle.sin() as f32, angle.cos() as f32)
}

/// [`angle_sin_cos_computed`] out of a table of all 65,536 words, built once
/// per process by the same function: the same bits, a lookup instead of two
/// transcendentals. Eden's, for speed: the 20 player skeleton families hold 6.3
/// M rotation keys of three words each, whose six calls per key cost 195 ms
/// alone against a 360 ms [`Bb9Chunk::parse`] of them; the table took that
/// decode to 301 ms (release).
fn angle_sin_cos(word: u16) -> (f32, f32) {
    static TABLE: OnceLock<Box<[(f32, f32)]>> = OnceLock::new();
    let table = TABLE.get_or_init(|| (0..=u16::MAX).map(angle_sin_cos_computed).collect());
    table
        .get(usize::from(word))
        .copied()
        .unwrap_or_else(|| angle_sin_cos_computed(word))
}

#[cfg(test)]
mod tests;
