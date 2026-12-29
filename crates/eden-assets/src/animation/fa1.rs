//! The expanded animation chunk, `0x0FA1` — record layouts only.
//!
//! This is the form everything downstream reads: a [`super::bb9`] chunk
//! expanded, and accepted only with version [`FA1_VERSION`]. Nothing in the
//! expanded form is compressed: key times are plain `u32`, rotations are plain
//! four-float quaternions, and every record is fixed-stride.
//!
//! # What this module provides, and the one thing it does not
//!
//! **Record readers, not a chunk walker.** [`Fa1Header::parse`] decodes the
//! 88-byte header, [`Fa1Segment::read`] one 23-byte segment,
//! [`read_key_block`] one bone's key block, and
//! [`BoneRecord::read`](super::BoneRecord::read) one 16-byte bind-pose
//! record.
//!
//! **Where each section begins inside a `0x0FA1` chunk** is the callers'
//! job, so this module does not walk one:
//! [`crate::model::skeleton::Skeleton::parse`] walks the header and the tail
//! up to the first track table, and the animation merge walks the whole
//! tail. The bind-pose array is immediately followed by the key blocks, one per
//! bone in order.
//!
//! This format has no offset table, so a wrong section start fails silently;
//! the readers take the caller's slice, exactly as
//! [`Geosets::new`](crate::model::Geosets::new) does for the same reason.

use eden_core::Cursor;

use super::{AnimationError, BoneKeys, BoneRecord, QuatKey, Vec3Key, saturating_u32};

/// RIFF chunk id of the expanded animation chunk.
pub const FA1_CHUNK_ID: u32 = 0x0000_0FA1;

/// Bytes of the expanded chunk's header.
///
/// The expanded header is 88 bytes and **its first 44 are the compressed
/// header** ([`BB9_HEADER_LEN`](super::bb9::BB9_HEADER_LEN)), **verbatim**.
pub const FA1_HEADER_LEN: usize = 0x58;

/// The only accepted version word; with any other the whole model is discarded.
pub const FA1_VERSION: u32 = 0x26;

/// Bytes of one expanded segment record: one byte more than its compressed
/// counterpart.
pub const FA1_SEGMENT_LEN: usize = 0x17;

/// Bytes of the fixed part of one bone's key block: three `u16` counts.
pub const KEY_BLOCK_HEADER_LEN: usize = 6;

/// The expanded 88-byte header.
///
/// Its first eleven words are the compressed header verbatim, see
/// [`Bb9Header`](super::bb9::Bb9Header). Of the 44 appended bytes, some are
/// filled by sections this parser does not decode.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fa1Header {
    /// `+0x00` — always [`FA1_VERSION`] for an accepted chunk.
    pub version: u32,
    /// `+0x04` — Carried verbatim; meaning unknown.
    pub word_04: u32,
    /// `+0x08` — the section flags, **copied verbatim from the compressed
    /// chunk**, so these are [`super::bb9`]'s bits with [`super::bb9`]'s
    /// meanings.
    pub flags: u32,
    /// `+0x0C` and `+0x10` — copied verbatim; see
    /// [`Bb9Header::header_words`](super::bb9::Bb9Header::header_words).
    pub header_words: [u32; 2],
    /// `+0x14` — bounding-cylinder count, copied verbatim.
    pub bounding_cylinder_count: u32,
    /// `+0x18` — segment count, copied verbatim as a **`u32`**.
    pub segment_count: u32,
    /// `+0x1C` .. `+0x2B` — copied verbatim; no established meaning.
    pub reserved: [u32; 4],
    /// `+0x2C` — how many 16-byte [`BoneRecord`] entries the bind-pose array
    /// holds.
    ///
    /// The compressed chunk's bone count.
    pub bind_pose_bone_count: u32,
    /// `+0x30` — the second word of the compressed bone section, passed
    /// through. Meaning unknown. It is often 3.
    pub bone_section_word: u32,
    /// `+0x34` — how many 24-byte action-point records the chunk holds.
    pub action_point_count: u32,
    /// `+0x38` — the visibility-track record count.
    pub unknown_38: u32,
    /// `+0x3C` — its **low 16 bits are the phase-timing entry count**;
    /// the high 16 are the file-trigger count, always 0 in retail.
    ///
    /// Use [`Fa1Header::phase_count`].
    pub phase_word: u32,
    /// `+0x40` .. `+0x57` — six words this parser does not interpret.
    ///
    /// Zero unless filled by the sections the ten unparsed flag bits select
    /// (see [`super::bb9`]): the sound, texture-animation, deformer and
    /// track-table counts that [`super::bloat`] stamps. This parser does not
    /// read them.
    pub unknown_tail: [u32; 6],
}

impl Fa1Header {
    /// Decodes the 88-byte header from the start of a `0x0FA1` chunk.
    ///
    /// # Errors
    ///
    /// [`AnimationError::Cursor`] if fewer than [`FA1_HEADER_LEN`] bytes are
    /// available, and [`AnimationError::UnsupportedVersion`] if the leading
    /// word is not [`FA1_VERSION`] — the gate that comes before anything is
    /// parsed.
    pub fn parse(payload: &[u8]) -> Result<Self, AnimationError> {
        let mut cur = Cursor::new(payload);
        let version = cur.u32_le()?;
        if version != FA1_VERSION {
            return Err(AnimationError::UnsupportedVersion {
                found: version,
                expected: FA1_VERSION,
            });
        }
        Ok(Self {
            version,
            word_04: cur.u32_le()?,
            flags: cur.u32_le()?,
            header_words: [cur.u32_le()?, cur.u32_le()?],
            bounding_cylinder_count: cur.u32_le()?,
            segment_count: cur.u32_le()?,
            reserved: [cur.u32_le()?, cur.u32_le()?, cur.u32_le()?, cur.u32_le()?],
            bind_pose_bone_count: cur.u32_le()?,
            bone_section_word: cur.u32_le()?,
            action_point_count: cur.u32_le()?,
            unknown_38: cur.u32_le()?,
            phase_word: cur.u32_le()?,
            unknown_tail: [
                cur.u32_le()?,
                cur.u32_le()?,
                cur.u32_le()?,
                cur.u32_le()?,
                cur.u32_le()?,
                cur.u32_le()?,
            ],
        })
    }

    /// The phase-timing entry count: the low 16 bits of
    /// [`Fa1Header::phase_word`].
    #[must_use]
    pub const fn phase_count(self) -> u16 {
        #[expect(clippy::cast_possible_truncation, reason = "extracting the low half")]
        {
            self.phase_word as u16
        }
    }
}

/// One 23-byte expanded segment record.
///
/// The same six fields as [`SegmentEntry`](super::bb9::SegmentEntry) plus a
/// leading selector byte, and **the two fields easily read the wrong way
/// round on the compressed side are in this order here**.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Fa1Segment {
    /// `+0x00` — A **1-based index into the additional animation files** (the
    /// `0x0FA8` path table), `0` meaning this model's own tracks; expanding a
    /// file writes `0`. The same byte as
    /// [`Sequence::animation_file`](crate::model::Sequence::animation_file).
    pub segment_type: u8,
    /// `+0x01` — **The identifier the table is SORTED BY** (with ties).
    ///
    /// **It is not a sequence index**, which is a plain 0-based position. Two
    /// entry points, two spaces; conflating them plays the wrong animation.
    pub hash: u32,
    /// `+0x05` — start time, in ticks of 1/100000 s.
    pub start_tick: u32,
    /// `+0x09` — end time, in ticks of 1/100000 s.
    pub end_tick: u32,
    /// `+0x0D` — **The first EVENT index.** A sequence owns the half-open event
    /// slice `[first, last)` of the `hdr+0x3C` table.
    pub phase_start: u8,
    /// `+0x0E` — one past the last event index. See
    /// [`Fa1Segment::phase_start`]; both are
    /// [`Sequence::first_event`](crate::model::Sequence::first_event) and
    /// [`last_event`](crate::model::Sequence::last_event) decoded on the
    /// consumer side.
    pub phase_end: u8,
    /// `+0x0F` — **An intro length**, not a loop-start offset:
    /// `loopPoint = start + this`, and playback wraps with `t = loopPoint +
    /// (t - loopPoint) % (end - loopPoint)`. The modulo is relative to
    /// `loopPoint`, not to `start`, so `[start, loopPoint)` plays once and is
    /// never returned to. A loop-*start* offset would replay the head every
    /// cycle. Same two numbers, different animation.
    ///
    /// The compressed record's `+0x12`.
    pub loop_start_offset: u32,
    /// `+0x13` — Meaning unknown. The compressed record's `+0x0E`, an `f32`.
    pub param: f32,
}

impl Fa1Segment {
    /// Reads one 23-byte record.
    ///
    /// # Errors
    ///
    /// [`AnimationError::Cursor`] if fewer than [`FA1_SEGMENT_LEN`] bytes
    /// remain.
    pub fn read(cur: &mut Cursor<'_>) -> Result<Self, AnimationError> {
        Ok(Self {
            segment_type: cur.u8()?,
            hash: cur.u32_le()?,
            start_tick: cur.u32_le()?,
            end_tick: cur.u32_le()?,
            phase_start: cur.u8()?,
            phase_end: cur.u8()?,
            loop_start_offset: cur.u32_le()?,
            param: cur.f32_le()?,
        })
    }
}

/// Reads one bone's expanded key block: three `u16` counts, then times and
/// values for each of the three channels.
///
/// The block is `nTrans * 0x10 + nRot * 0x14 + nScale * 0x10 + 6` bytes, in the
/// order counts, translation times, translation values, rotation times,
/// rotation quaternions, scale times, scale values. `0x10` is a `u32` tick plus
/// three `f32`; `0x14` is a tick plus four `f32`.
///
/// Blocks are stored one per bone, in bone order, immediately after the
/// bind-pose array.
///
/// # Errors
///
/// [`AnimationError::Cursor`] for a truncated block or a count the input
/// could not hold, [`AnimationError::TimesNotMonotonic`] for a track whose
/// times decrease, and [`AnimationError::RotationNotUnit`] for a rotation key
/// that is not a rotation.
///
/// **The last two checks** are the ones the compressed path makes on the same
/// bytes: times never decrease and rotations are unit. `bone` is the index
/// reported in either error.
pub fn read_key_block(cur: &mut Cursor<'_>, bone: u32) -> Result<BoneKeys, AnimationError> {
    let translation_count = usize::from(cur.u16_le()?);
    let rotation_count = usize::from(cur.u16_le()?);
    let scale_count = usize::from(cur.u16_le()?);

    let translation = read_vec3_channel(cur, translation_count)?;
    let rotation = read_quat_channel(cur, rotation_count, bone)?;
    let scale = read_vec3_channel(cur, scale_count)?;

    Ok(BoneKeys {
        translation,
        rotation,
        scale,
    })
}

fn read_times(cur: &mut Cursor<'_>, count: usize) -> Result<Vec<u32>, AnimationError> {
    let capacity = cur.bounded_count(count, 4)?;
    let mut out: Vec<u32> = Vec::with_capacity(capacity);
    for index in 0..count {
        let tick = cur.u32_le()?;
        if let Some(&previous) = out.last()
            && tick < previous
        {
            return Err(AnimationError::TimesNotMonotonic {
                index: saturating_u32(index),
                previous,
                found: tick,
            });
        }
        out.push(tick);
    }
    Ok(out)
}

fn read_vec3_channel(cur: &mut Cursor<'_>, count: usize) -> Result<Vec<Vec3Key>, AnimationError> {
    let times = read_times(cur, count)?;
    let capacity = cur.bounded_count(count, 12)?;
    let mut out = Vec::with_capacity(capacity);
    for tick in times {
        out.push(Vec3Key {
            tick,
            value: [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?],
        });
    }
    Ok(out)
}

fn read_quat_channel(
    cur: &mut Cursor<'_>,
    count: usize,
    bone: u32,
) -> Result<Vec<QuatKey>, AnimationError> {
    let times = read_times(cur, count)?;
    let capacity = cur.bounded_count(count, 16)?;
    let mut out = Vec::with_capacity(capacity);
    for (index, tick) in times.into_iter().enumerate() {
        let rotation = [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?, cur.f32_le()?];
        let mag_sq = rotation.iter().map(|c| c * c).sum::<f32>();
        // A NaN component makes `mag_sq` NaN, which no comparison refuses.
        if mag_sq.is_nan() || (1.0 - mag_sq).abs() >= 0.1 {
            return Err(AnimationError::RotationNotUnit {
                bone,
                key: saturating_u32(index),
                mag_sq,
            });
        }
        out.push(QuatKey { tick, rotation });
    }
    Ok(out)
}

/// The bytes one bone's key block occupies, given its three counts — what a
/// caller needs to walk from one block to the next.
///
/// Returns `None` on overflow rather than wrapping.
#[must_use]
pub fn key_block_len(translation: u16, rotation: u16, scale: u16) -> Option<usize> {
    let translation = usize::from(translation).checked_mul(0x10)?;
    let rotation = usize::from(rotation).checked_mul(0x14)?;
    let scale = usize::from(scale).checked_mul(0x10)?;
    translation
        .checked_add(rotation)?
        .checked_add(scale)?
        .checked_add(KEY_BLOCK_HEADER_LEN)
}

/// Reads a run of `count` 16-byte bind-pose records — the expanded form of
/// the compressed chunk's per-bone headers.
///
/// # Errors
///
/// [`AnimationError::Cursor`] if the run does not fit in the bytes remaining.
pub fn read_bind_pose(
    cur: &mut Cursor<'_>,
    count: usize,
) -> Result<Vec<BoneRecord>, AnimationError> {
    let capacity = cur.bounded_count(count, super::BONE_RECORD_LEN)?;
    let mut out = Vec::with_capacity(capacity);
    for _ in 0..count {
        out.push(BoneRecord::read(cur)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{
        FA1_HEADER_LEN, FA1_SEGMENT_LEN, FA1_VERSION, Fa1Header, Fa1Segment, KEY_BLOCK_HEADER_LEN,
        key_block_len, read_bind_pose, read_key_block,
    };
    use crate::animation::{AnimationError, BONE_RECORD_LEN};
    use eden_core::Cursor;

    /// Exact bitwise comparison; see the same helper in [`super::super::bb9`].
    fn bits<const N: usize>(values: [f32; N]) -> [u32; N] {
        values.map(f32::to_bits)
    }

    fn header_bytes(version: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(FA1_HEADER_LEN);
        let words: [u32; 22] = [
            version,
            0xdead_beef,
            0x0118,
            0x1111_1111,
            0x2222_2222,
            2,
            3,
            0,
            0,
            0,
            0,
            17,
            3,
            5,
            0,
            0x0000_0007,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        for word in words {
            out.extend_from_slice(&word.to_le_bytes());
        }
        assert_eq!(out.len(), FA1_HEADER_LEN);
        out
    }

    #[test]
    fn the_header_fields_land_at_their_offsets() {
        let bytes = header_bytes(FA1_VERSION);
        let header = Fa1Header::parse(&bytes).expect("a well-formed header");
        assert_eq!(header.version, FA1_VERSION);
        assert_eq!(header.flags, 0x0118);
        assert_eq!(header.bounding_cylinder_count, 2);
        assert_eq!(header.segment_count, 3);
        assert_eq!(header.bind_pose_bone_count, 17);
        assert_eq!(header.bone_section_word, 3);
        assert_eq!(header.action_point_count, 5);
        assert_eq!(header.phase_count(), 7);
    }

    #[test]
    fn a_wrong_version_is_refused_before_anything_else() {
        let bytes = header_bytes(0x25);
        assert!(matches!(
            Fa1Header::parse(&bytes),
            Err(AnimationError::UnsupportedVersion {
                found: 0x25,
                expected: 0x26
            })
        ));
    }

    #[test]
    fn every_truncation_of_the_header_is_refused() {
        let full = header_bytes(FA1_VERSION);
        for len in 0..FA1_HEADER_LEN {
            let short = full.get(..len).expect("a prefix");
            assert!(Fa1Header::parse(short).is_err(), "{len} bytes");
        }
    }

    #[test]
    fn a_segment_record_is_twenty_three_bytes() {
        let mut bytes = vec![1u8];
        bytes.extend_from_slice(&0xCAFE_0003u32.to_le_bytes());
        bytes.extend_from_slice(&10u32.to_le_bytes());
        bytes.extend_from_slice(&20u32.to_le_bytes());
        bytes.push(4);
        bytes.push(5);
        bytes.extend_from_slice(&777u32.to_le_bytes());
        bytes.extend_from_slice(&0.5f32.to_le_bytes());
        assert_eq!(bytes.len(), FA1_SEGMENT_LEN);

        let mut cur = Cursor::new(&bytes);
        let segment = Fa1Segment::read(&mut cur).expect("a full record");
        // Exact: this is a byte round-trip, not an approximation.
        assert_eq!(segment.param.to_bits(), 0.5f32.to_bits());
        assert_eq!(segment.segment_type, 1);
        assert_eq!(segment.hash, 0xCAFE_0003);
        assert_eq!(segment.start_tick, 10);
        assert_eq!(segment.end_tick, 20);
        assert_eq!(segment.phase_start, 4);
        assert_eq!(segment.phase_end, 5);
        assert_eq!(segment.loop_start_offset, 777);
        assert!(cur.is_empty());

        for len in 0..FA1_SEGMENT_LEN {
            let short = bytes.get(..len).expect("a prefix");
            let mut cur = Cursor::new(short);
            assert!(Fa1Segment::read(&mut cur).is_err(), "{len} bytes");
        }
    }

    #[test]
    fn a_key_block_matches_the_clients_size_expression() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        // translation
        bytes.extend_from_slice(&5u32.to_le_bytes());
        for f in [1.0f32, 2.0, 3.0] {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        // rotation
        bytes.extend_from_slice(&6u32.to_le_bytes());
        for f in [0.0f32, 0.0, 0.0, 1.0] {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        // scale
        bytes.extend_from_slice(&7u32.to_le_bytes());
        bytes.extend_from_slice(&8u32.to_le_bytes());
        for f in [1.0f32, 1.0, 1.0, 2.0, 2.0, 2.0] {
            bytes.extend_from_slice(&f.to_le_bytes());
        }

        assert_eq!(bytes.len(), key_block_len(1, 1, 2).expect("no overflow"));

        let mut cur = Cursor::new(&bytes);
        let keys = read_key_block(&mut cur, 0).expect("a well-formed block");
        assert!(cur.is_empty());
        let translation = keys.translation.first().expect("one translation key");
        let rotation = keys.rotation.first().expect("one rotation key");
        let scale = keys.scale.get(1).expect("a second scale key");
        assert_eq!(keys.translation.len(), 1);
        assert_eq!(translation.tick, 5);
        assert_eq!(bits(translation.value), bits([1.0, 2.0, 3.0]));
        assert_eq!(keys.rotation.len(), 1);
        assert_eq!(rotation.tick, 6);
        assert_eq!(bits(rotation.rotation), bits([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(keys.scale.len(), 2);
        assert_eq!(scale.tick, 8);
        assert_eq!(bits(scale.value), bits([2.0, 2.0, 2.0]));
    }

    #[test]
    fn an_empty_key_block_is_six_bytes() {
        let bytes = [0u8; KEY_BLOCK_HEADER_LEN];
        assert_eq!(bytes.len(), key_block_len(0, 0, 0).expect("no overflow"));
        let mut cur = Cursor::new(&bytes);
        let keys = read_key_block(&mut cur, 0).expect("an empty block");
        assert!(keys.is_static());
        assert!(cur.is_empty());
    }

    #[test]
    fn a_hostile_key_count_reserves_nothing() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&u16::MAX.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            read_key_block(&mut cur, 0),
            Err(AnimationError::Cursor(_))
        ));
    }

    #[test]
    fn a_non_unit_rotation_is_refused() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        for f in [0.0f32, 0.0, 0.0, 0.5] {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            read_key_block(&mut cur, 3),
            Err(AnimationError::RotationNotUnit {
                bone: 3,
                key: 0,
                ..
            })
        ));
    }

    /// Fails if the unit check is a `>=` comparison alone: NaN compares false
    /// and the key is accepted.
    #[test]
    fn a_nan_rotation_is_refused() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        for f in [f32::NAN, 0.0, 0.0, 1.0] {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            read_key_block(&mut cur, 4),
            Err(AnimationError::RotationNotUnit { bone: 4, .. })
        ));
    }

    #[test]
    fn a_decreasing_key_time_is_refused() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&10u32.to_le_bytes());
        bytes.extend_from_slice(&9u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 24]);
        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            read_key_block(&mut cur, 0),
            Err(AnimationError::TimesNotMonotonic {
                index: 1,
                previous: 10,
                found: 9
            })
        ));
    }

    #[test]
    fn the_bind_pose_run_is_bounded_by_the_input() {
        let bytes = [0u8; BONE_RECORD_LEN * 2];
        let mut cur = Cursor::new(&bytes);
        assert_eq!(read_bind_pose(&mut cur, 2).expect("two records").len(), 2);

        let mut cur = Cursor::new(&bytes);
        assert!(matches!(
            read_bind_pose(&mut cur, usize::try_from(u32::MAX).expect("64-bit usize")),
            Err(AnimationError::Cursor(_))
        ));
    }

    mod properties {
        use super::super::{Fa1Header, read_key_block};
        use eden_core::Cursor;

        quickcheck::quickcheck! {
            /// No byte sequence makes either reader panic.
            fn qc_readers_never_panic(bytes: Vec<u8>) -> bool {
                let _ = Fa1Header::parse(&bytes);
                let mut cur = Cursor::new(&bytes);
                match read_key_block(&mut cur, 0) {
                    Ok(keys) => {
                        let len = bytes.len();
                        keys.translation.len() <= len
                            && keys.rotation.len() <= len
                            && keys.scale.len() <= len
                    }
                    Err(_) => true,
                }
            }
        }
    }
}
