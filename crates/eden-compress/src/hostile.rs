//! The bounds neither reference implementation has.
//!
//! Every case here is a well-formed stream right up to the point where it
//! asks the decoder to do something out of range. They are the same synthetic
//! kind as `fixtures.rs` — minted by a scratch encoder, never lifted out of
//! the archive — but with the expectation inverted: the expectation is a specific
//! typed error, and what the *reference* does with each is recorded on the
//! test.
//!
//! Cross-check on the premise: none of these shapes occurs in the retail
//! archive. All 137,371 compressed extents in the real archive decode
//! without reaching any of them, so refusing them cannot cost compatibility.

use crate::error::{Alphabet, CompressError};
use crate::{MAX_SYMBOL_COUNT, decompress_into};

/// One literal, then a length-3 match at distance 4 — three bytes before the
/// start of the output.
///
/// Returning success here with a partly-written buffer would hand a caller
/// uninitialised bytes and call them decoded. Retail returns failure; so does
/// Eden.
const UNDERRUN: &[u8] = &[
    0x06, 0x03, 0x01, 0x00, 0x08, 0x21, 0x84, 0x90, 0x21, 0x84, 0x10, 0x42, 0x84, 0x10, 0x42, 0x08,
    0x10, 0x42, 0x1b, 0x20, 0x42, 0x08, 0x21, 0x84, 0x04, 0x00, 0x89, 0x10, 0x00, 0x00, 0x85, 0x0a,
];

/// A literal-tree symbol of `0x11D` — one past the 29-entry length alphabet.
///
/// Retail indexes past the table and reads whatever follows it.
const BAD_LENGTH_SYMBOL: &[u8] = &[
    0x06, 0x1e, 0x01, 0x00, 0x08, 0x21, 0x84, 0x90, 0x21, 0x84, 0x10, 0x42, 0x84, 0x10, 0x42, 0x08,
    0x20, 0x41, 0x08, 0x21, 0x21, 0x84, 0x10, 0xda, 0x84, 0x10, 0x42, 0x08, 0x85, 0x0c, 0x00, 0x48,
];

/// A valid length symbol followed by distance symbol `30` — one past the
/// 30-entry distance alphabet.
///
/// Retail reads past its distance table and gets a distance of `0x0100`. Silent
/// misdecode, not a crash, which is worse.
const BAD_DIST_SYMBOL: &[u8] = &[
    0x06, 0x01, 0x01, 0x00, 0x08, 0x21, 0x84, 0x90, 0x21, 0x84, 0x10, 0x42, 0x84, 0x10, 0x42, 0x08,
    0x21, 0xb4, 0xc1, 0x03, 0x84, 0x10, 0x42, 0x08, 0x01, 0x90, 0x08, 0x21, 0x40, 0x08, 0x6d, 0xf0,
    0x00, 0x00, 0x2c, 0x3c,
];

fn decode_err(src: &[u8], output_len: usize) -> CompressError {
    let mut dst = vec![0u8; output_len];
    decompress_into(src, &mut dst, None).expect_err("this stream must be refused")
}

#[test]
fn a_back_reference_before_the_start_of_the_output_is_refused() {
    assert_eq!(
        decode_err(UNDERRUN, 64),
        CompressError::BackReferenceOutOfRange {
            distance: 4,
            count: 3,
            produced: 1,
            remaining: 63,
        }
    );
}

#[test]
fn a_length_symbol_past_the_alphabet_is_refused_not_looked_up() {
    assert_eq!(
        decode_err(BAD_LENGTH_SYMBOL, 64),
        CompressError::SymbolOutOfAlphabet {
            symbol: 0x11D,
            alphabet: Alphabet::LiteralLength,
        }
    );
}

#[test]
fn a_distance_symbol_past_the_alphabet_is_refused_not_looked_up() {
    assert_eq!(
        decode_err(BAD_DIST_SYMBOL, 64),
        CompressError::SymbolOutOfAlphabet {
            symbol: 30,
            alphabet: Alphabet::Distance,
        }
    );
}

#[test]
fn a_sixteen_bit_alphabet_field_cannot_size_anything() {
    // 0xFFFF symbols: retail alloca()s 256 KiB of stack from this, twice per
    // block. The field sits immediately after the format nibble.
    let src = [0x00u8, 0xFF, 0xFF, 0x0F, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(
        decode_err(&src, 64),
        CompressError::SymbolCountTooLarge {
            count: 0xFFFF,
            max: MAX_SYMBOL_COUNT,
        }
    );
}

#[test]
fn a_truncated_stream_terminates_rather_than_reading_past_the_end() {
    // Every prefix of a good stream must terminate. Retail zero-fills once
    // the input runs out and keeps decoding until the output is full, so the
    // result is wrong bytes rather than an error -- but it must never hang,
    // panic, or read out of bounds. `eden-network`'s transfer CRC is what
    // catches the wrong bytes.
    const GOOD: &[u8] = &[
        0x0b, 0x45, 0x00, 0x00, 0x10, 0xda, 0x40, 0x83, 0x44, 0x08, 0x21, 0x84, 0x52, 0xc8, 0x00,
        0x80, 0x5d, 0x80, 0x74, 0x01, 0x05, 0x48, 0x17, 0x20, 0x80, 0x74, 0x01, 0xd2, 0x48, 0x17,
        0x20, 0x5d, 0x00, 0x00, 0x80, 0x05,
    ];
    for cut in 0..GOOD.len() {
        let mut dst = vec![0u8; 64];
        // Either outcome is acceptable; not terminating is not.
        let _ = decompress_into(&GOOD[..cut], &mut dst, None);
    }
}

#[test]
fn an_all_zero_stream_terminates_at_every_output_length() {
    // Zeros declare an empty alphabet, which the tree fixup turns into a
    // single zero-bit code: the decoder consumes no input at all and is
    // driven purely by the output cursor. It is the shape most likely to spin
    // in a decoder that terminates on its input, and it crosses the 4096-step
    // block boundary at the larger lengths, so a second tree pair is read
    // from bits that no longer exist.
    // One word, so `compressed_len < output_len` even at the shortest length
    // and the stored-copy path is not what is under test.
    for len in [5usize, 63, 4095, 4096, 4097, 12_000] {
        let mut dst = vec![0xA5u8; len];
        decompress_into(&[0u8; 4], &mut dst, None)
            .unwrap_or_else(|e| panic!("output length {len}: {e}"));
        assert!(
            dst.iter().all(|&b| b == 0),
            "output length {len} not filled"
        );
    }
}

/// A minimal nibble-1 header: format nibble `1`, then zeros.
///
/// The two 4-bit biases and all three tree descriptors read as zero, which
/// declares three empty alphabets. As in nibble 0 that is not an error — the
/// flat table resolves to symbol 0 at a zero-bit code — so the stream decodes
/// to literal zeros and terminates on the output cursor without consuming a
/// bit. It is the shape most likely to spin in a decoder that terminates on
/// its input, and nibble 1 reads *three* trees per block rather than two.
const EMPTY_DELTA: &[u8] = &[0x00, 0x00, 0x00, 0x10];

#[test]
fn a_delta_with_no_base_is_refused_by_name_rather_than_decoded_against_nothing() {
    // Retail asserts only `oldSourceData || !oldSourceBytes`
    // and then lets the decode run: with a zero-length base
    // every delta reference fails the length guard and the whole decode
    // returns "corrupt data", so the diagnosis is lost. A stream with no delta
    // symbol at all would decode *successfully* against no base, which is
    // worse — it would hand back a buffer built from half a patch.
    let mut dst = vec![0u8; 64];
    assert_eq!(
        decompress_into(EMPTY_DELTA, &mut dst, None).unwrap_err(),
        CompressError::DeltaBaseMissing
    );
}

#[test]
fn an_all_zero_delta_stream_terminates_at_every_output_length() {
    let old = vec![0xC3u8; 256];
    for len in [5usize, 63, 4095, 4096, 4097, 12_000] {
        let mut dst = vec![0xA5u8; len];
        decompress_into(EMPTY_DELTA, &mut dst, Some(&old))
            .unwrap_or_else(|e| panic!("output length {len}: {e}"));
        assert!(
            dst.iter().all(|&b| b == 0),
            "output length {len} not filled"
        );
    }
}

#[test]
fn a_truncated_delta_stream_terminates_rather_than_reading_past_the_end() {
    let old = vec![0x5Au8; 4096];
    for cut in 0..EMPTY_DELTA.len() {
        let mut dst = vec![0u8; 64];
        // Either outcome is acceptable; not terminating is not.
        let _ = decompress_into(&EMPTY_DELTA[..cut], &mut dst, Some(&old));
    }
}

/// Property tests, the house pattern (`eden-core`'s cursor, `eden-container`'s
/// legacy reader): quickcheck on stable as the primary defence because it
/// runs on every push, with `fuzz/` as the deeper sweep.
mod properties {
    use crate::decompress_into;

    quickcheck::quickcheck! {
        /// The headline invariant. Arbitrary bytes, arbitrary output length:
        /// no panic, no hang, no out-of-bounds write. Either a decode or a
        /// typed error.
        fn qc_arbitrary_input_never_panics(src: Vec<u8>, out_len: u16) -> bool {
            let mut dst = vec![0u8; usize::from(out_len)];
            let _ = decompress_into(&src, &mut dst, None);
            true
        }

        /// Every prefix of every input terminates. Truncation is the single
        /// most common way a hostile or damaged transfer arrives, and it is
        /// where a bit reader that trusts its own end pointer spins.
        fn qc_every_prefix_terminates(src: Vec<u8>, cut: u8) -> bool {
            let cut = usize::from(cut).checked_rem(src.len().saturating_add(1)).unwrap_or(0);
            let mut dst = vec![0u8; 2048];
            let _ = decompress_into(src.get(..cut).unwrap_or(&[]), &mut dst, None);
            true
        }

        /// Decoding is a pure function of `(src, dst.len())`.
        ///
        /// This is what makes a fixture meaningful at all, and it is not
        /// free: the decoder reuses two multi-kilobyte tree structures and a
        /// scratch buffer across blocks, so a field left over from the
        /// previous block would make the second decode differ from the
        /// first. Pre-filling the two destinations with *different* sentinels
        /// also catches any byte the decoder reports as written but does not
        /// actually write.
        fn qc_decoding_is_deterministic_and_writes_every_byte(src: Vec<u8>, out_len: u16) -> bool {
            let out_len = usize::from(out_len);
            let mut first = vec![0x00u8; out_len];
            let mut second = vec![0xFFu8; out_len];
            let a = decompress_into(&src, &mut first, None);
            let b = decompress_into(&src, &mut second, None);
            if a != b {
                return false;
            }
            a.is_err() || first == second
        }

        /// A stored payload round-trips exactly, for any input.
        fn qc_equal_lengths_always_copy_verbatim(src: Vec<u8>) -> bool {
            let mut dst = vec![0u8; src.len()];
            decompress_into(&src, &mut dst, None).is_ok() && dst == src
        }

        /// The headline invariant again, with a base — the delta branch, where
        /// the stream chooses a **signed** position into a buffer it does not
        /// own. Retail's guard here bounds only the upper end, so an input
        /// that walks the cursor negative reads before the base; the shapes
        /// that do that are exactly the shapes this property generates.
        fn qc_arbitrary_delta_input_never_panics(src: Vec<u8>, old: Vec<u8>, out_len: u16) -> bool {
            let mut src = src;
            if src.len() < 4 {
                src.resize(4, 0);
            }
            // Force the delta branch rather than waiting for the nibble to
            // come up by chance: one input in sixteen is not a sweep.
            src[3] = (src[3] & 0x0F) | 0x10;
            let mut dst = vec![0u8; usize::from(out_len).max(src.len().saturating_add(1))];
            let _ = decompress_into(&src, &mut dst, Some(&old));
            true
        }

        /// A delta decode is a pure function of `(src, dst.len(), old_source)`,
        /// and it never leaves a byte of `dst` unwritten.
        ///
        /// Three trees and a shared scratch are rebuilt every block, and a
        /// cursor carries state across every symbol — far more per-decode state
        /// than nibble 0 has — so a field left over from a previous block would
        /// show up as the second decode differing from the first.
        fn qc_delta_decoding_is_deterministic(src: Vec<u8>, old: Vec<u8>, out_len: u16) -> bool {
            let out_len = usize::from(out_len);
            let mut first = vec![0x00u8; out_len];
            let mut second = vec![0xFFu8; out_len];
            let a = decompress_into(&src, &mut first, Some(&old));
            let b = decompress_into(&src, &mut second, Some(&old));
            if a != b {
                return false;
            }
            a.is_err() || first == second
        }

        /// Nibble 0 ignores the base entirely: passing one must not change a
        /// single byte of what it produces.
        ///
        /// The parameter has been on this signature since before the branch
        /// existed, and this is what keeps it inert on the path that does not
        /// want it.
        fn qc_a_base_does_not_change_a_nibble_zero_decode(src: Vec<u8>, old: Vec<u8>, out_len: u16) -> bool {
            let mut src = src;
            if src.len() < 4 {
                src.resize(4, 0);
            }
            src[3] &= 0x0F;
            let out_len = usize::from(out_len).max(src.len().saturating_add(1));
            let mut without = vec![0u8; out_len];
            let mut with = vec![0u8; out_len];
            let a = decompress_into(&src, &mut without, None);
            let b = decompress_into(&src, &mut with, Some(&old));
            a == b && without == with
        }

        /// `compressed_len > output_len` is always the recoverable error and
        /// never anything else, as a property rather than one example.
        fn qc_oversized_input_is_always_rejected(src: Vec<u8>, shrink: u16) -> bool {
            if src.is_empty() {
                return true;
            }
            let wobble = usize::from(shrink).checked_rem(src.len()).unwrap_or(0);
            let out_len = src.len().saturating_sub(wobble.saturating_add(1));
            let mut dst = vec![0u8; out_len];
            matches!(
                decompress_into(&src, &mut dst, None),
                Err(crate::CompressError::CompressedLongerThanOutput { .. })
            )
        }
    }
}
