//! Animation keyframes: the compressed `0x0BB9` chunk, the expanded `0x0FA1`
//! records, and the two variable-length codecs between them.
//!
//! A model file carries its animation in one of **two forms of the same
//! data**, and the first expands into the second:
//!
//! * **`0x0BB9`** — the compressed form. A 44-byte header, then flag-selected
//!   sections, of which the bone section is variable-length: key *times* are
//!   delta-delta VLE coded and rotation keys are **three interleaved
//!   signed-delta VLE `u16` Euler angle streams**, not quaternions.
//! * **`0x0FA1`** — the expanded form. An 88-byte header whose first 44 bytes
//!   are the `0x0BB9` header verbatim, 16-byte per-bone records, and raw
//!   fixed-stride key blocks with the angles already resolved to quaternions.
//!
//! [`bb9`] decodes the first, [`fa1`] reads the records of the second, and
//! both produce the same owned [`BoneRecord`] / [`BoneKeys`] pair, because
//! the two hold the same data.
//!
//! # What this module is not
//!
//! **It is not an evaluator, and that is deliberate.** Nothing here
//! interpolates, blends, composes a hierarchy, or produces a matrix palette.
//! The evaluator sits outside the decoder; it belongs in `eden-compat`,
//! consuming that crate's existing tick module rather than restating the clock
//! constant.
//!
//! Three further things are recorded rather than built:
//!
//! * **The bone hierarchy.** [`BoneRecord::flags`] is carried as a raw `u32`
//!   and no parent array is computed. What the low bits mean is the skeleton's
//!   call.
//! * **Where a `0x0FA1` chunk's sections begin.** See [`fa1`]: the record
//!   layouts are known; the skeleton parse walks the tail up to the first track
//!   table, and the animation merge walks all of it.
//! * **Which `.dat` file holds a given clip.** A character's animation set is
//!   a *graph* of files, reached through chunk `0x0FA8`
//!   of the model's own file. This module is handed one chunk's bytes.
//! # The five parser questions
//!
//! Answered here; [`bb9`] and [`fa1`] repeat
//! the parts specific to each.
//!
//! 1. **Minimum valid input.** 44 bytes for [`bb9::Bb9Chunk::parse`] — a
//!    header whose flags select no section and whose segment count is zero.
//!    88 bytes for [`fa1::Fa1Header::parse`].
//! 2. **Maximum allocation.** Bounded by the input, never by a declared
//!    count. Every count is passed through `Cursor::bounded_count` against
//!    the smallest encoding of one element before it reserves anything: 24
//!    bytes per sequence, 22 per bone record and per segment, 5 per phase
//!    entry, 12 per translation or scale key, and — the tight one — **1 byte
//!    per key time and 3 bytes per rotation key**, which are the shortest
//!    legal VLE encodings. A 44-byte header claiming 65,535 rotation keys
//!    therefore reserves nothing.
//! 3. **Truncation.** Every read goes through `Cursor`, so a short input
//!    returns [`AnimationError::Cursor`] rather than reading, panicking or
//!    wrapping. The VLE decoders bounds-check **each continuation byte**
//!    separately.
//! 4. **Unknown version.** [`fa1::Fa1Header::parse`] rejects a version word
//!    other than [`fa1::FA1_VERSION`]. [`bb9::Bb9Chunk::parse`] applies **no**
//!    version gate: the word is copied through to the expanded header, where
//!    the gate above then sees it.
//! 5. **Invalid offset.** There are no offsets in this format. Every position
//!    is the sum of the lengths before it, which is why a single wrong size
//!    term silently mislocates everything after it rather than failing — and
//!    why [`bb9::Bb9Chunk::consumed_bytes`] exists.
//!
//! # Two machine-checkable invariants, both enforced
//!
//! This parser refuses input that fails either, because a stream misread by one
//! byte still decodes into plausible numbers:
//!
//! * **Key times are non-decreasing.** A time below its predecessor is
//!   [`AnimationError::TimesNotMonotonic`].
//! * **Decoded rotations are unit quaternions**, a squared magnitude within 0.1
//!   of 1 → [`AnimationError::RotationNotUnit`]. It catches a misread in the
//!   `0x0FA1` path only: a `0x0BB9` rotation is built from three rotation
//!   matrices, so it is unit whatever its words.

pub mod bb9;
pub mod bloat;
pub mod cloud_scale;
pub mod color_anim;
pub mod constant_anim;
pub mod fa1;
pub mod merge;
pub mod sounds;
pub mod tex_anim;
pub mod vis;
pub mod vle;

use eden_core::{Cursor, CursorError};

/// Bytes of one expanded per-bone record: three `f32` and a flags word.
///
/// The first 16 bytes of each 22-byte compressed record.
pub const BONE_RECORD_LEN: usize = 0x10;

/// One bone's static half: where it sits in the bind pose, and its flags.
///
/// Identical on both sides of the conversion — the FA1 bind-pose entry is the
/// leading 16 bytes of the BB9 bone header, copied straight over.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BoneRecord {
    /// `+0x00` — the bind-pose position, **absolute**, not parent-relative.
    ///
    /// A bone with no translation keys in either clip sits at exactly this
    /// value. That is what makes a static bind-pose render possible, and it is
    /// why the field is absolute.
    pub pivot: [f32; 3],

    /// `+0x0C` — flags. **Carried raw; this module interprets no bit.**
    ///
    /// What is known, none of it applied here:
    ///
    /// * **Bits 30 and 31 are the billboard flags**: a node with either set
    ///   faces the camera instead of using its own rotation.
    /// * **Assumed: the low bits are a transform-stack pop count**, which would
    ///   make the record array a depth-first pre-order flattening of the tree.
    ///   Three incompatible readings of the low byte as a hierarchy byte exist;
    ///   see the module docs.
    /// * Bits 8..=29 are unread. `0x1000_0000` may be an "intermediate bone"
    ///   marker.
    pub flags: u32,
}

impl BoneRecord {
    /// Reads one 16-byte expanded record.
    ///
    /// # Errors
    ///
    /// [`AnimationError::Cursor`] if fewer than [`BONE_RECORD_LEN`] bytes
    /// remain.
    pub fn read(cur: &mut Cursor<'_>) -> Result<Self, AnimationError> {
        Ok(Self {
            pivot: [cur.f32_le()?, cur.f32_le()?, cur.f32_le()?],
            flags: cur.u32_le()?,
        })
    }

    /// The low byte of [`BoneRecord::flags`].
    ///
    /// **Deliberately unnamed** (module docs on the hierarchy). Exposed so a
    /// caller that has settled the question need not re-extract it; **not**
    /// resolved into a parent array here.
    #[must_use]
    pub const fn hierarchy_byte(self) -> u8 {
        // The truncation *is* the operation: this field is defined as the
        // low byte of the flags word.
        #[expect(clippy::cast_possible_truncation, reason = "extracting the low byte")]
        {
            self.flags as u8
        }
    }

    /// Whether either billboard bit — 30 or 31 — is set.
    ///
    /// A caller that ignores this renders those nodes with their authored
    /// rotation instead of facing the camera.
    #[must_use]
    pub const fn is_billboard(self) -> bool {
        self.flags & 0xC000_0000 != 0
    }
}

/// One translation or scale key: a tick and three floats.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Vec3Key {
    /// The key time, in ticks of **1/100000 s**.
    ///
    /// A `u32`: times are validated unsigned, while playback searches them as
    /// `int32`, so a track whose times exceed `i32::MAX` (about 5.96 hours of
    /// animation time) would decode here and misbehave there. No retail track
    /// comes near it; the mismatch is recorded rather than papered over.
    pub tick: u32,
    /// The value. Uncompressed on disk — plain `f32` triples.
    pub value: [f32; 3],
}

/// One rotation key: a tick and a unit quaternion.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct QuatKey {
    /// The key time, in ticks of 1/100000 s. See [`Vec3Key::tick`].
    pub tick: u32,
    /// `(x, y, z, w)`, **`w` last**, unit magnitude within the 0.1 tolerance.
    ///
    /// In the game's own space. **Do not apply a coordinate swap here.**
    /// Rewriting every quaternion as `(x, -z, y, w)` and negating all three
    /// Euler angles reaches a Y-up renderer's axes; that is a renderer's
    /// adaptation, not the game's convention, and inheriting it arrives with a
    /// transpose bug pre-cancelled and impossible to reason about.
    /// Convert once at the renderer boundary.
    pub rotation: [f32; 4],
}

/// One bone's three key tracks, decoded.
///
/// Any of the three may be empty; all three empty is normal for a bone that
/// only contributes its pivot.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct BoneKeys {
    /// Translation keys, in file order — which is time order, since
    /// [`AnimationError::TimesNotMonotonic`] rejects anything else.
    pub translation: Vec<Vec3Key>,
    /// Rotation keys, in time order.
    pub rotation: Vec<QuatKey>,
    /// Scale keys, in time order.
    pub scale: Vec<Vec3Key>,
}

impl BoneKeys {
    /// Whether this bone animates at all.
    #[must_use]
    pub fn is_static(&self) -> bool {
        self.translation.is_empty() && self.rotation.is_empty() && self.scale.is_empty()
    }
}

/// What can go wrong decoding animation data.
#[derive(Clone, Copy, PartialEq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AnimationError {
    /// A read ran past the end of the chunk, or a declared count could not
    /// fit in the bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// A key-time VLE value used its fifth byte with more than five payload
    /// bits set.
    ///
    /// A hard failure rather than a truncation. The encoding has `6 + 7 + 7 +
    /// 7 + 5 = 32` payload bits, so a larger fifth byte cannot be represented.
    #[error("key-time VLE continuation byte {found:#04x} exceeds the 5-bit final field")]
    TimeValueOverlong {
        /// The fifth byte actually present.
        found: u8,
    },

    /// An angle VLE value used its third byte with more than three payload
    /// bits set.
    ///
    /// A hard failure. The encoding has `6 + 7 + 3 = 16` payload bits.
    #[error("angle VLE continuation byte {found:#04x} exceeds the 3-bit final field")]
    AngleValueOverlong {
        /// The third byte actually present.
        found: u8,
    },

    /// A decoded key time was below its predecessor.
    ///
    /// The reconstructed value is below the one before it, compared unsigned.
    /// This is the format's cheapest misread detector: a stream read one byte
    /// out of phase produces a non-monotonic track almost immediately.
    #[error("key time {found} at index {index} is below its predecessor {previous}")]
    TimesNotMonotonic {
        /// Position in the track.
        index: u32,
        /// The preceding key's time.
        previous: u32,
        /// The time just decoded.
        found: u32,
    },

    /// A decoded rotation key was not a unit quaternion.
    ///
    /// The check on every decoded quaternion.
    #[error("bone {bone} rotation key {key} has squared magnitude {mag_sq}, expected 1.0 +/- 0.1")]
    RotationNotUnit {
        /// Position in the bone array.
        bone: u32,
        /// Position in the rotation track.
        key: u32,
        /// The squared magnitude actually decoded.
        mag_sq: f32,
    },

    /// A `0x0FA1` header's version word was not [`fa1::FA1_VERSION`].
    ///
    /// The chunk's first `u32` must be `0x26`, or the whole model is discarded.
    #[error("unsupported animation chunk version {found:#x}, expected {expected:#x}")]
    UnsupportedVersion {
        /// The word actually present.
        found: u32,
        /// The only accepted value.
        expected: u32,
    },
}

/// Saturating `usize` -> `u32` for the counters carried in
/// [`AnimationError`], which is `Copy` and allocation-free. Every caller is
/// bounded by a `u16` count or by a chunk far under 4 GiB, so saturation is
/// defensive rather than a real path.
fn saturating_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::{BONE_RECORD_LEN, BoneKeys, BoneRecord, QuatKey, Vec3Key};
    use eden_core::Cursor;

    #[test]
    fn bone_record_reads_sixteen_bytes() {
        let mut bytes = Vec::new();
        for f in [1.0f32, -2.0, 3.5] {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        bytes.extend_from_slice(&0x8000_0007u32.to_le_bytes());
        assert_eq!(bytes.len(), BONE_RECORD_LEN);

        let mut cur = Cursor::new(&bytes);
        let record = BoneRecord::read(&mut cur).expect("a full record");
        // Exact: a byte round-trip, compared as bit patterns.
        assert_eq!(
            record.pivot.map(f32::to_bits),
            [1.0f32, -2.0, 3.5].map(f32::to_bits)
        );
        assert_eq!(record.flags, 0x8000_0007);
        assert_eq!(record.hierarchy_byte(), 7);
        assert!(record.is_billboard());
        assert!(cur.is_empty());
    }

    #[test]
    fn billboard_is_either_top_bit_and_no_other() {
        let of = |flags| BoneRecord {
            pivot: [0.0; 3],
            flags,
        };
        assert!(of(0x8000_0000).is_billboard());
        assert!(of(0x4000_0000).is_billboard());
        assert!(of(0xC000_0000).is_billboard());
        assert!(!of(0x3FFF_FFFF).is_billboard());
        assert!(!of(0x2000_0000).is_billboard());
    }

    #[test]
    fn a_truncated_bone_record_is_refused() {
        for len in 0..BONE_RECORD_LEN {
            let bytes = vec![0u8; len];
            let mut cur = Cursor::new(&bytes);
            assert!(
                BoneRecord::read(&mut cur).is_err(),
                "{len} bytes must not decode a {BONE_RECORD_LEN}-byte record"
            );
        }
    }

    #[test]
    fn is_static_means_no_track_at_all() {
        let mut keys = BoneKeys::default();
        assert!(keys.is_static());
        keys.scale.push(Vec3Key {
            tick: 0,
            value: [1.0; 3],
        });
        assert!(!keys.is_static());

        let mut keys = BoneKeys::default();
        keys.rotation.push(QuatKey {
            tick: 0,
            rotation: [0.0, 0.0, 0.0, 1.0],
        });
        assert!(!keys.is_static());
    }
}
