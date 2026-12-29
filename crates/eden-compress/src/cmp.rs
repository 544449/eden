//! The client's decompressor — the entry point and its format dispatch.

use crate::bits::BitReader;
use crate::delta::decode_delta;
use crate::error::{Alphabet, CompressError};
use crate::huffman::{Scratch, Tree};
use crate::tables::{
    DIST_BASE, DIST_EXTRA_BITS, FIRST_LENGTH_SYMBOL, LENGTH_BASE, LENGTH_EXTRA_BITS,
};

/// Decodes `src` into `dst`, which must already be exactly the decompressed
/// length.
///
/// **`dst.len()` is the output length**, supplied by the caller and never
/// discovered from the input. This crate allocates nothing, so
/// there is no allocation for a hostile length field to influence; deciding
/// and bounding that length is the caller's job, and the two callers bound it
/// differently — `eden-container` against `MAX_ASSET_BYTES`, `eden-network`
/// against the protocol's `0x3f00000`.
///
/// `old_source` is the delta base for format nibble `1`: an older copy of the
/// same file, which the stream is a patch against. Nibble `0` ignores it.
/// Nibble `1` **requires** it — a delta with no base is
/// [`CompressError::DeltaBaseMissing`], because the format carries nothing
/// with which to identify or reconstruct the base it wants.
///
/// # Errors
///
/// On error the contents of `dst` are unspecified: a prefix may be decoded,
/// and the LZ fast path (`copy_match`) may have written up to 15 bytes past
/// the last complete match. Every caller discards `dst` on error; one that
/// does not must not read it.
///
/// See [`CompressError`]. In particular `compressed_len > dst.len()` is
/// [`CompressError::CompressedLongerThanOutput`] rather than the process
/// abort retail performs.
pub fn decompress_into(
    src: &[u8],
    dst: &mut [u8],
    old_source: Option<&[u8]>,
) -> Result<(), CompressError> {
    decompress_until(src, dst, dst.len(), old_source)
}

/// [`decompress_into`] that stops once `dst[..prefix]` is final: the first
/// `prefix` bytes of the output, for a caller that reads only a header (the
/// map sweep's five-byte `ffna` test).
///
/// **`dst` is still the WHOLE output length**, and that is the point. A match
/// is checked against `dst.len()` and may run past `prefix`, and the stored
/// rule compares `src.len()` with `dst.len()`: decoding into a `prefix`-sized
/// buffer instead would refuse a match that straddles the cut and could take
/// the stored path for a stream that is not stored. Here every step up to the
/// cut is the step [`decompress_into`] takes, against the same budget, so
/// `dst[..prefix]` equals its output's first `prefix` bytes and an error here
/// is one it raises too. The bytes past the cut are unspecified.
///
/// A `prefix` at or past `dst.len()` is [`decompress_into`]. Nibble `1` (a
/// delta) always decodes whole.
///
/// # Errors
///
/// As [`decompress_into`], for the steps taken before the cut.
pub fn decompress_prefix_into(
    src: &[u8],
    dst: &mut [u8],
    prefix: usize,
    old_source: Option<&[u8]>,
) -> Result<(), CompressError> {
    decompress_until(src, dst, prefix.min(dst.len()), old_source)
}

/// [`decompress_into`]'s body, decoding nibble `0` until `stop <= dst.len()`
/// bytes are produced.
fn decompress_until(
    src: &[u8],
    dst: &mut [u8],
    stop: usize,
    old_source: Option<&[u8]>,
) -> Result<(), CompressError> {
    if src.len() > dst.len() {
        return Err(CompressError::CompressedLongerThanOutput {
            compressed_len: to_u32(src.len()),
            output_len: to_u32(dst.len()),
        });
    }
    if src.len() == dst.len() {
        // The client: equal lengths means the payload was stored, not
        // compressed, and the client just copies it.
        dst.copy_from_slice(src);
        return Ok(());
    }

    let (reader, nibble) = BitReader::prime(src);
    match nibble {
        0 => decode_huffman_lz(reader, dst, stop),
        1 => decode_delta(reader, dst, old_source),
        other => Err(CompressError::UnknownFormat { nibble: other }),
    }
}

/// Format nibble `0`: two alternating canonical Huffman trees driving an LZ
/// back-reference loop.
///
/// Source: transcribed from Headquarter's `docs/compress.c` (`DecompressFile`, MIT).
///
/// Stops once `stop` bytes are produced (`dst.len()` for a whole decode,
/// [`decompress_prefix_into`]'s cut otherwise); `produced` never exceeds
/// `dst.len()`, so `< dst.len()` is the original `!= dst.len()`.
fn decode_huffman_lz(
    mut bits: BitReader<'_>,
    dst: &mut [u8],
    stop: usize,
) -> Result<(), CompressError> {
    // A single stream-wide bias added to every match length, read once
    // immediately after the format nibble. This nibble is not the format
    // nibble — that is the one the priming already consumed. See the module
    // docs.
    let length_bias = bits.take(4);

    let mut literals = Tree::empty();
    let mut distances = Tree::empty();
    let mut scratch = Scratch::new();

    let mut produced: usize = 0;
    let limit = step_budget(dst.len());
    let mut budget = limit;

    while produced < stop {
        // Rebuilds are charged to the budget as well as decode steps. Each
        // one walks the whole declared alphabet, so a stream of one-byte
        // blocks would otherwise buy `2 * output_len` tree builds for free —
        // termination without a bound on the work is not enough when a
        // remote peer chooses the input.
        budget = budget
            .checked_sub(2)
            .ok_or(CompressError::StepBudgetExceeded { budget: limit })?;
        literals.rebuild(&mut bits, &mut scratch)?;
        distances.rebuild(&mut bits, &mut scratch)?;

        // Blocks are counted in decode *steps*, not output bytes: `(n + 1)`
        // times 4096 iterations of the loop below, after which a fresh tree
        // pair is read.
        let steps = bits.take(4).wrapping_add(1).wrapping_mul(4096);

        for _ in 0..steps {
            if produced >= stop {
                break;
            }
            budget = budget
                .checked_sub(1)
                .ok_or(CompressError::StepBudgetExceeded { budget: limit })?;
            let before = produced;

            let symbol = literals.next_symbol(&mut bits)?;
            if symbol < FIRST_LENGTH_SYMBOL {
                let slot = dst.get_mut(produced).ok_or(CompressError::NoProgress)?;
                // `symbol < 0x100`, so this cannot truncate.
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "guarded by the branch condition"
                )]
                {
                    *slot = symbol as u8;
                }
                produced = produced.wrapping_add(1);
            } else {
                produced = copy_match(&mut bits, dst, produced, symbol, length_bias, &distances)?;
            }

            if produced <= before {
                // The progress invariant, checked rather
                // than argued: every iteration must write at least one byte.
                return Err(CompressError::NoProgress);
            }
        }
    }
    Ok(())
}

/// Decodes one length/distance pair and performs the copy.
///
/// Returns the new output position.
///
/// Shared with nibble 1, whose window branch is byte-identical: the same two
/// tables, the same two guards, the same overlapping copy.
/// Sharing it rather than restating it
/// is deliberate.
pub(crate) fn copy_match(
    bits: &mut BitReader<'_>,
    dst: &mut [u8],
    produced: usize,
    length_symbol: u32,
    length_bias: u32,
    distances: &Tree,
) -> Result<usize, CompressError> {
    let length_index = length_symbol.wrapping_sub(FIRST_LENGTH_SYMBOL) as usize;
    let (base, extra) = LENGTH_BASE
        .get(length_index)
        .zip(LENGTH_EXTRA_BITS.get(length_index))
        // Retail indexes both tables with the raw symbol and reads whatever
        // follows them.
        .ok_or(CompressError::SymbolOutOfAlphabet {
            symbol: length_symbol,
            alphabet: Alphabet::LiteralLength,
        })?;
    let count = length_bias
        .wrapping_add(u32::from(*base) | bits.take(u32::from(*extra)))
        .wrapping_add(1) as usize;

    let distance_symbol = distances.next_symbol(bits)?;
    let distance_index = distance_symbol as usize;
    let (dist_base, dist_extra) = DIST_BASE
        .get(distance_index)
        .zip(DIST_EXTRA_BITS.get(distance_index))
        .ok_or(CompressError::SymbolOutOfAlphabet {
            symbol: distance_symbol,
            alphabet: Alphabet::Distance,
        })?;
    let back = (u32::from(*dist_base) | bits.take(u32::from(*dist_extra))) as usize;

    // Both halves of the check retail performs: returning success with a short
    // buffer here would hand a caller a partly-uninitialised asset and call it
    // decoded.
    let end = produced.checked_add(count);
    let start = produced.checked_sub(back).and_then(|p| p.checked_sub(1));
    let (Some(end), Some(start)) = (end, start) else {
        return Err(out_of_range(back, count, produced, dst.len()));
    };
    if end > dst.len() {
        return Err(out_of_range(back, count, produced, dst.len()));
    }

    // Sixteen bytes at a time when the source runs at least sixteen bytes
    // behind the destination: every chunk read is then already final, even
    // when the match overlaps its own output, so the result is the byte
    // loop's. The last chunk may run up to 15 bytes past `end`; those bytes are
    // rewritten by the decode that follows, so it is taken only when they
    // exist inside `dst`. (After an *error* they differ from the byte loop's;
    // every caller discards `dst` on error.) Measured: +7.6 to +10.3%
    // (one `u64` chunk: +6.9%; 16 then 8: +5%).
    // The fast path (memcpy for non-overlapping copies) is widened to
    // overlapping ones.
    if copy_words::<WIDE_CHUNK>(dst, start, produced, count)? {
        return Ok(end);
    }

    // Otherwise the match overlaps its own output closer than a chunk
    // (distance 1 is a run of one byte), so it cannot be one `memmove`. It is
    // a repeat of the `distance` bytes behind it, though, and every byte
    // copied extends that repeat: copy as much as is already final, then
    // twice that, and so on — the byte loop's result in log2 steps.
    let mut done = 0usize;
    while done < count {
        let to = produced.wrapping_add(done);
        let ready = to.wrapping_sub(start).min(count.wrapping_sub(done));
        let (head, tail) = dst
            .split_at_mut_checked(to)
            .ok_or(CompressError::NoProgress)?;
        let from = head
            .get(start..start.wrapping_add(ready))
            .ok_or(CompressError::NoProgress)?;
        tail.get_mut(..ready)
            .ok_or(CompressError::NoProgress)?
            .copy_from_slice(from);
        done = done.wrapping_add(ready);
    }
    Ok(end)
}

/// `copy_match`'s fast-path step, used when the source is at least this far
/// back. Measured against 8 (one `u64`) and 16-then-8: 16 alone was fastest.
const WIDE_CHUNK: usize = 16;

/// Copies `count` bytes from `start` to `produced` in `N`-byte steps if the
/// distance is at least `N` and the rounded-up span fits in `dst`; returns
/// whether it did. See `copy_match` for why that equals the byte loop.
fn copy_words<const N: usize>(
    dst: &mut [u8],
    start: usize,
    produced: usize,
    count: usize,
) -> Result<bool, CompressError> {
    let chunks = count.div_ceil(N);
    let fits = produced.wrapping_sub(start) >= N
        && chunks
            .checked_mul(N)
            .and_then(|span| produced.checked_add(span))
            .is_some_and(|stop| stop <= dst.len());
    if !fits {
        return Ok(false);
    }
    for k in 0..chunks {
        let offset = k.wrapping_mul(N);
        let from = start.wrapping_add(offset);
        let to = produced.wrapping_add(offset);
        let word: [u8; N] = dst
            .get(from..from.wrapping_add(N))
            .and_then(|w| w.try_into().ok())
            .ok_or(CompressError::NoProgress)?;
        dst.get_mut(to..to.wrapping_add(N))
            .ok_or(CompressError::NoProgress)?
            .copy_from_slice(&word);
    }
    Ok(true)
}

fn out_of_range(back: usize, count: usize, produced: usize, len: usize) -> CompressError {
    CompressError::BackReferenceOutOfRange {
        distance: to_u32(back.saturating_add(1)),
        count: to_u32(count),
        produced: to_u32(produced),
        remaining: to_u32(len.saturating_sub(produced)),
    }
}

/// Total work a decode may do, in decode steps plus tree rebuilds.
///
/// The decoder has **both** a progress invariant and a step budget,
/// because a progress invariant in a hand-written decoder is easily subtly
/// wrong. They are not redundant here, and it is worth being precise about
/// which does what:
///
/// - The **progress invariant** is what guarantees termination. Every decode
///   step writes at least one byte or is refused as
///   [`CompressError::NoProgress`], so a decode cannot take more steps than
///   the output has bytes.
/// - The **budget** bounds *work*, which termination alone does not. A stream
///   of one-byte blocks terminates perfectly well while buying two full tree
///   rebuilds per output byte, and a tree rebuild walks the whole declared
///   alphabet. Charging rebuilds against the same budget is what makes that
///   bounded rather than merely finite.
///
/// **It is unreachable as the loop stands, and that is stated here rather
/// than discovered later.** A block's size nibble buys `(n + 1) * 4096`
/// decode steps, so the smallest possible block is 4096 steps and a decode of
/// `len` bytes costs at most `len` steps plus `2 * ceil(len / 4096) + 2`
/// rebuilds — far under `4 * len + 1024`. Nothing a stream can say changes
/// that, because the 4096 floor is not negotiable. The budget stays because
/// it is the backstop *in case the reasoning above is wrong*,
/// and because a future change to the block structure would otherwise remove
/// the bound silently. [`budget_has_headroom_over_the_worst_legal_stream`]
/// is the test that keeps the two in step.
///
/// Shared with nibble 1, which charges **three** rebuilds per block rather
/// than two. The headroom argument survives that unchanged: the 4096-step
/// floor is what carries it, not the tree count.
pub(crate) fn step_budget(output_len: usize) -> u32 {
    to_u32(output_len.saturating_mul(4).saturating_add(1024))
}

/// Saturating cast for the counters carried in [`CompressError`]. Both
/// callers bound their lengths far below `u32::MAX` before calling
/// so saturation is a defensive bound rather than a path.
fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::{decompress_into, step_budget};
    use crate::error::CompressError;

    /// The budget must never fire on a stream the format allows, or a valid
    /// asset would fail to decode. This is the arithmetic in `step_budget`'s
    /// doc comment, written down where a change to the block structure or to
    /// the budget will break it.
    #[test]
    fn budget_has_headroom_over_the_worst_legal_stream() {
        /// Smallest block a size nibble can express, in decode steps.
        const MIN_BLOCK_STEPS: usize = 4096;
        for len in [0usize, 1, 63, 4095, 4096, 4097, 100_000, 6_000_000] {
            // Worst case: one step per output byte, plus two tree rebuilds
            // for every block, plus the final pass that finds the output
            // already full.
            let blocks = len.div_ceil(MIN_BLOCK_STEPS) + 1;
            let worst = len + 2 * blocks;
            assert!(
                worst < step_budget(len) as usize,
                "no headroom at output length {len}: worst {worst}, budget {}",
                step_budget(len)
            );
        }
    }

    #[test]
    fn compressed_longer_than_output_is_an_error_not_an_abort() {
        // Retail asserts here and the fatal assertion aborts the process. One
        // hostile FileInfoResponse reaches it.
        let src = [0u8; 16];
        let mut dst = [0u8; 8];
        let err = decompress_into(&src, &mut dst, None).unwrap_err();
        assert_eq!(
            err,
            CompressError::CompressedLongerThanOutput {
                compressed_len: 16,
                output_len: 8,
            }
        );
    }

    #[test]
    fn empty_input_and_empty_output_is_the_stored_case() {
        let mut dst: [u8; 0] = [];
        decompress_into(&[], &mut dst, None).expect("0 == 0 is the stored case");
    }

    #[test]
    fn a_nibble_one_stream_with_a_base_is_never_refused_as_unsupported() {
        // `DeltaFormatUnsupported` must be unreachable. This stream is not
        // well-formed — it is zeros — so it may fail for some other reason or
        // decode to zeros, but it must never be refused for being nibble 1.
        let mut src = vec![0u8; 8];
        src[3] = 0x10;
        let mut dst = vec![0u8; 64];
        let old = vec![0u8; 64];
        let outcome = decompress_into(&src, &mut dst, Some(&old));
        assert_ne!(outcome, Err(CompressError::DeltaFormatUnsupported));
    }

    #[test]
    fn unknown_format_nibbles_are_rejected_as_a_closed_enum() {
        // `0` or `1`, anything else is corrupt data.
        for nibble in 2u8..16 {
            let mut src = vec![0u8; 8];
            src[3] = nibble << 4;
            let mut dst = vec![0u8; 64];
            let err = decompress_into(&src, &mut dst, None).unwrap_err();
            assert_eq!(err, CompressError::UnknownFormat { nibble });
        }
    }
}
