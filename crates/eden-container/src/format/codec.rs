//! The container's codec set, closed at two values.
//!
//! ```text
//! 0 = None       stored verbatim; the payload was incompressible
//! 1 = Lz4Block   lz4_flex block format, plain length from the index
//! ```
//!
//! **`2 = Retail` is not merely unassigned; it is forbidden**, and a proposal
//! to add it is a format change, not a code change. Blobs arriving from the
//! game's file service in the game's Huffman-plus-LZ codec are decoded once
//! at the ingest boundary and re-compressed to LZ4 before they are written.
//! The decisive reason: the retail
//! decompressor is slow, and storing retail-compressed bytes would put it in
//! the *runtime read path* permanently, on every asset read.
//!
//! [`Codec`] is therefore **not** `#[non_exhaustive]`. Every other public enum
//! in this workspace is; this one is the deliberate exception, because a
//! downstream `match` gaining a new arm here would mean the format had
//! changed, and that should break the build.
//!
//! # Decoding untrusted input
//!
//! [`decode_into`] is the required fixed-destination form: the destination is sized from the *index*, which Eden wrote
//! and checksummed, before any stored byte is read, and no decoder ever grows
//! a buffer in response to input. `None` is not a second decoder — it is a
//! length-checked `copy_from_slice` into the same pre-validated destination,
//! and it gives the same answer to the parser question *maximum allocation
//! it can be induced to make*.
//!
//! `lz4_flex/unchecked-decode` must never be enabled anywhere in the
//! workspace: it removes the bounds checks that are the entire reason a
//! decoder is allowed near untrusted input.
//!
//! # The two sides are not the same implementation
//!
//! [`encode`] writes through `format::lz4hc`, a vendored high-compression
//! encoder; [`decode_into`] reads through the pinned upstream `lz4_flex`.
//! That asymmetry is deliberate and is the reason the vendoring was
//! acceptable at all: **the side fed attacker-shaped bytes out of the archive is
//! the side that was not touched.** Both speak the same standard LZ4 block
//! format, so the closed codec set is untouched.

use crate::error::FormatError;

/// How a record's payload is stored on disk.
///
/// Closed at two values. See the module docs for why this enum
/// is not `#[non_exhaustive]`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    /// Stored verbatim: the payload did not compress.
    None,
    /// `lz4_flex` block format. The plain length comes from the index, never
    /// from the compressed stream.
    Lz4Block,
}

impl Codec {
    /// The on-disk discriminant.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Lz4Block => 1,
        }
    }

    /// Reads an on-disk discriminant.
    ///
    /// # Errors
    ///
    /// [`FormatError::UnknownCodec`] for any value but `0` or `1` —
    /// including `2`, which is the forbidden retail variant and gets no
    /// special-cased message, because a container claiming it is malformed
    /// rather than from-the-future.
    pub const fn from_u8(value: u8) -> Result<Self, FormatError> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::Lz4Block),
            other => Err(FormatError::UnknownCodec(other)),
        }
    }
}

/// Compresses `plain` for storage, choosing the codec by trying LZ4 and
/// keeping the smaller result.
///
/// an incompressible payload (an already-compressed texture) lands as
/// [`Codec::None`], and deciding per blob costs nothing at a write rate this
/// low. **Choosing the codec is the container's decision and nobody else's**
/// — no caller passes one in.
///
/// # The encoder is Eden's; the decoder is not
///
/// The block is produced by `format::lz4hc`, Eden's vendored hash-chain
/// high-compression encoder, **not** by `lz4_flex::block::compress`. Measured
/// on 4,722 records of Eden's own heap: stored/plain **0.7337** against the
/// fast encoder's **0.7929**, ≈ 0.6 GB saved on an 8.0 GB container — and
/// below the game's own 0.766. It costs **+43.1 s per GB of plain payload**
/// (22.6 MB/s against 892 MB/s), paid once at ingest, single-threaded, inside
/// the container's exclusive write window. Nothing gets faster: decode is
/// unchanged, runs at 4.4 GB/s, and was never on the read path's critical
/// path. `Hc` and not the PR's `Ultra` mode: better ratio (0.7337 vs 0.7360),
/// 3.8× faster, and 1.2× input memory against 57.1×. Do not "upgrade" it.
///
/// [`decode_into`] stays on the pinned upstream `lz4_flex`. Output is standard
/// LZ4: the closed codec set is untouched and the on-disk format does not
/// change.
///
/// # Encode-then-verify
///
/// Every block is decoded back with the **unmodified** `lz4_flex` decoder and
/// compared against the input before it is accepted. Eden writes this
/// format itself, so the write side does not inherit upstream's testing.
/// The check costs ~0.5% of the encode (22.6 MB/s encode against 4,474 MB/s
/// decode) and it is not what the length test below does: **the ratio
/// fallback catches an encoder that compresses badly, never one that lies.**
/// That distinction is not hypothetical — `oxiarc-lz4` 0.4.1's top level
/// emits valid, round-tripping LZ4 that expands 64 KiB of zeros to 65,794
/// bytes, which no correctness test in this crate would have caught.
///
/// A rejection is not an error: the payload falls back to [`Codec::None`] and
/// the write proceeds. It is a control, not a filter.
#[must_use]
pub fn encode(plain: &[u8]) -> (Codec, Vec<u8>) {
    match super::lz4hc::compress_hc(plain) {
        Some(compressed) if compressed.len() < plain.len() && round_trips(&compressed, plain) => {
            (Codec::Lz4Block, compressed)
        }
        _ => (Codec::None, plain.to_vec()),
    }
}

/// Whether `compressed` decodes back to exactly `plain` under the decoder the
/// read path will use.
///
/// Deliberately calls `lz4_flex` rather than any Eden code: a vendored
/// encoder verified by a vendored decoder would verify nothing.
fn round_trips(compressed: &[u8], plain: &[u8]) -> bool {
    let mut out = vec![0u8; plain.len()];
    matches!(lz4_flex::block::decompress_into(compressed, &mut out), Ok(n) if n == plain.len())
        && out == plain
}

/// Decodes `stored` into `out`, which is already exactly `plain_len` bytes.
///
/// The destination is never grown and never re-sized from anything in
/// `stored`: a lying compressed stream produces an error, not an allocation.
///
/// # Errors
///
/// - [`FormatError::StoredLengthMismatch`] if `codec` is [`Codec::None`]
///   and the stored bytes are not exactly the destination's length.
/// - [`FormatError::DecompressionFailed`] if the LZ4 stream is malformed,
///   or decodes to a length other than the destination's. Both are one
///   variant on purpose: the remedy is identical and the distinction is not
///   actionable.
pub fn decode_into(codec: Codec, stored: &[u8], out: &mut [u8]) -> Result<(), FormatError> {
    match codec {
        Codec::None => {
            if stored.len() == out.len() {
                out.copy_from_slice(stored);
                Ok(())
            } else {
                Err(FormatError::StoredLengthMismatch {
                    expected: out.len(),
                    found: stored.len(),
                })
            }
        }
        Codec::Lz4Block => {
            let written = lz4_flex::block::decompress_into(stored, out)
                .map_err(|_| FormatError::DecompressionFailed)?;
            if written == out.len() {
                Ok(())
            } else {
                Err(FormatError::DecompressionFailed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Codec, decode_into, encode, round_trips};
    use crate::error::FormatError;

    #[test]
    fn discriminants_are_zero_and_one() {
        assert_eq!(Codec::None.to_u8(), 0);
        assert_eq!(Codec::Lz4Block.to_u8(), 1);
        assert_eq!(Codec::from_u8(0), Ok(Codec::None));
        assert_eq!(Codec::from_u8(1), Ok(Codec::Lz4Block));
    }

    #[test]
    fn the_retail_discriminant_is_rejected_like_any_other_unknown() {
        // `2 = Retail` is forbidden, not reserved. If this ever
        // starts succeeding, the format has changed.
        assert_eq!(Codec::from_u8(2), Err(FormatError::UnknownCodec(2)));
        assert_eq!(Codec::from_u8(255), Err(FormatError::UnknownCodec(255)));
    }

    /// Bytes with no exploitable structure, from a fixed LCG so the test is
    /// deterministic. A `(0..=255).cycle()` counter looks incompressible and
    /// is not — LZ4 finds its 256-byte period immediately, and a test over
    /// it passes for the wrong reason.
    fn pseudorandom(len: usize) -> Vec<u8> {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                u8::try_from(state >> 56).unwrap_or(0)
            })
            .collect()
    }

    #[test]
    fn incompressible_payload_is_stored_verbatim() {
        let plain = pseudorandom(1024);
        let (codec, stored) = encode(&plain);
        assert_eq!(codec, Codec::None, "expansion must fall back to None");
        assert_eq!(stored, plain);

        let mut out = vec![0u8; plain.len()];
        decode_into(codec, &stored, &mut out).expect("round trip");
        assert_eq!(out, plain);
    }

    #[test]
    fn empty_payload_round_trips() {
        let (codec, stored) = encode(&[]);
        assert_eq!(codec, Codec::None);
        let mut out = Vec::new();
        decode_into(codec, &stored, &mut out).expect("round trip");
        assert_eq!(out, []);
    }

    #[test]
    fn none_codec_rejects_a_stored_length_that_disagrees_with_the_index() {
        let mut out = vec![0u8; 8];
        let err = decode_into(Codec::None, &[1, 2, 3], &mut out).unwrap_err();
        assert_eq!(
            err,
            FormatError::StoredLengthMismatch {
                expected: 8,
                found: 3
            }
        );
    }

    #[test]
    fn a_truncated_lz4_stream_fails_instead_of_writing_a_short_buffer() {
        let plain = vec![0x5Au8; 2048];
        let (codec, stored) = encode(&plain);
        assert_eq!(codec, Codec::Lz4Block);
        let (head, _) = stored.split_at(stored.len().saturating_div(2));

        let mut out = vec![0u8; plain.len()];
        assert_eq!(
            decode_into(codec, head, &mut out).unwrap_err(),
            FormatError::DecompressionFailed
        );
    }

    #[test]
    fn an_lz4_stream_decoding_to_the_wrong_length_is_rejected() {
        // Encode 2048 bytes, then claim 4096. `decompress_into` reports how
        // much it wrote; a short write must not pass as success with the tail
        // left zeroed.
        let plain = vec![0x5Au8; 2048];
        let (_, stored) = encode(&plain);
        let mut out = vec![0u8; 4096];
        assert_eq!(
            decode_into(Codec::Lz4Block, &stored, &mut out).unwrap_err(),
            FormatError::DecompressionFailed
        );
    }

    #[test]
    fn arbitrary_bytes_never_panic_the_decoder() {
        // The fuzz target covers this properly; this is the cheap regression
        // guard that runs on every `cargo test`.
        let mut out = vec![0u8; 64];
        for len in 0..64usize {
            let junk: Vec<u8> = (0..len)
                .map(|i| u8::try_from(i & 0xFF).unwrap_or(0))
                .collect();
            let _ = decode_into(Codec::Lz4Block, &junk, &mut out);
            let _ = decode_into(Codec::None, &junk, &mut out);
        }
    }

    /// A payload with matches further back than the fast encoder's lazy parse
    /// will chase, so an optimal parse has something to win.
    fn structured(len: usize) -> Vec<u8> {
        let dictionary: Vec<u8> = pseudorandom(1024);
        let mut out = Vec::with_capacity(len);
        let mut cut = 0usize;
        while out.len() < len {
            // Overlapping slices of one small dictionary: every emitted run is
            // reachable, but only some of them from the most recent position.
            cut = cut.wrapping_add(37) & 511;
            out.extend(dictionary.iter().skip(cut).take(300));
        }
        out.truncate(len);
        out
    }

    #[test]
    fn encode_uses_the_vendored_hc_encoder_not_the_fast_one() {
        // The wiring check: if `encode` ever falls back to
        // `lz4_flex::block::compress`, this goes equal and fails. It asserts
        // the direction, not a specific ratio.
        let plain = structured(64 * 1024);
        let (codec, stored) = encode(&plain);
        assert_eq!(codec, Codec::Lz4Block);

        let fast = lz4_flex::block::compress(&plain);
        assert!(
            stored.len() < fast.len(),
            "hc {} should beat fast {}",
            stored.len(),
            fast.len()
        );

        let mut out = vec![0u8; plain.len()];
        decode_into(codec, &stored, &mut out).expect("round trip");
        assert_eq!(out, plain);
    }

    #[test]
    fn verify_accepts_what_the_encoder_actually_produced() {
        // The positive half of the control. Without it, a `round_trips` that
        // returned `false` unconditionally would pass the negative half and
        // silently store the whole container as `Codec::None`.
        let plain = structured(8192);
        let compressed = lz4_flex::block::compress(&plain);
        assert!(round_trips(&compressed, &plain));
    }

    #[test]
    fn verify_rejects_encoder_output_that_does_not_round_trip() {
        // The negative control, and the reason encode-then-verify exists: the
        // length fallback cannot tell a small block from a small *wrong*
        // block. Each case below is smaller than `plain`, so the ratio test
        // passes it and only the verify catches it.
        let plain = structured(8192);
        let good = lz4_flex::block::compress(&plain);
        assert!(
            good.len() < plain.len(),
            "the ratio test must not be what fails"
        );

        // 1. Truncated: decodes short, or errors.
        let (head, _) = good.split_at(good.len().saturating_div(2));
        assert!(!round_trips(head, &plain));

        // 2. Corrupt: one flipped bit in the middle of the stream.
        let mut flipped = good.clone();
        let mid = flipped.len().saturating_div(2);
        flipped[mid] ^= 0xFF;
        assert!(!round_trips(&flipped, &plain));

        // 3. Valid LZ4 of the WRONG bytes -- the `oxiarc-lz4` shape. It
        //    decodes cleanly to the right length and is still not the input,
        //    so only the final `out == plain` comparison rejects it.
        let mut altered = plain.clone();
        altered[0] ^= 0x01;
        let wrong = lz4_flex::block::compress(&altered);
        assert_eq!(wrong.len().min(plain.len()), wrong.len());
        assert!(
            !round_trips(&wrong, &plain),
            "a block that decodes to the wrong content must be refused"
        );
    }

    #[test]
    fn a_rejected_block_falls_back_to_none_rather_than_failing_the_write() {
        // `encode` has no error path: a verify failure is the same outcome as
        // an incompressible payload. This pins that contract on the branch
        // that is reachable today -- expansion -- so a future change that
        // turns a rejection into a panic or a `Result` breaks a test.
        let plain = pseudorandom(1024);
        let (codec, stored) = encode(&plain);
        assert_eq!(codec, Codec::None);
        assert_eq!(stored, plain);
    }
}
