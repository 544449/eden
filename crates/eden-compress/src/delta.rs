//! Format nibble `1`: a delta against an older copy of the same file.
//!
//! No reference implementation has a counterpart (`Headquarter/tools/inflate.py`'s
//! `inflate(input, decompressed_size)` has nowhere to pass an old source). The six
//! constant tables are in [`crate::tables`].
//!
//! # What the format is, in one paragraph
//!
//! Nibble 1 is nibble 0 **plus a third region of the tree-1 alphabet, a third
//! Huffman tree, and a signed cursor into the old source**. Everything else —
//! the bit reader, the canonical-Huffman builder, the block structure, the
//! literal path, the window-copy path — is shared, which is why the window
//! branch below calls straight into [`crate::cmp::copy_match`] rather than
//! restating it. After the format nibble the stream carries **two** 4-bit
//! match-length biases, not one: `biasWindow` then `biasDelta`. Each block
//! rebuilds three trees — literals-and-both-length-regions, window distances,
//! delta offsets — and then runs `(n + 1) * 4096` decode steps.
//!
//! A tree-1 symbol below `0x100` is a literal, below `0x11D` a back-reference
//! into the output already produced, and at or above `0x11D` a copy out of the
//! old source. The old source is addressed by a **predicted cursor plus a
//! signed correction** ([`SourceCursor`]), not by an absolute offset: for a
//! patch the old and new files run in lockstep, so the correction is usually
//! tiny.
//!
//! # The three parser questions
//!
//! **What is the minimum valid input?** A nibble-1 stream reaches here only
//! after [`crate::decompress_into`] has established `src.len() < dst.len()`,
//! and there is no further minimum: as in nibble 0 the bit reader zero-fills
//! past the end of the input rather than failing, so any prefix decodes to
//! wrong bytes and terminates. What this branch adds is that a base is
//! **mandatory** — nibble 1 with no `old_source` is
//! [`CompressError::DeltaBaseMissing`], never a decode against an empty
//! buffer, because the stream is a patch against one specific older copy and
//! the format carries no hash, no length echo and no id with which to check
//! that the caller supplied the right one.
//!
//! **What is the maximum allocation it can be induced to make?** None, as in
//! nibble 0. The three trees and the scratch are fixed-size stack state; the
//! output is the caller's `dst` and the base is the caller's slice. A declared
//! alphabet over [`crate::MAX_SYMBOL_COUNT`] is rejected before any work.
//!
//! **What happens on truncation, unknown version, invalid offset?**
//!
//! - *Truncation.* Wrong bytes, not an error, and always terminating — the
//!   same contract nibble 0 documents, caught downstream by the transfer CRC.
//! - *Unknown version.* Not reachable here: the format nibble is dispatched by
//!   [`crate::decompress_into`] as a closed enum.
//! - *Invalid offset.* Two distinct kinds, both bounded. A delta reference
//!   outside the base, at either end, is
//!   [`CompressError::DeltaSourceOutOfRange`]: a negative position is never
//!   read. A decoded symbol outside its alphabet is
//!   [`CompressError::SymbolOutOfAlphabet`].

use crate::bits::BitReader;
use crate::cmp::{copy_match, step_budget};
use crate::error::{Alphabet, CompressError};
use crate::huffman::{Scratch, Tree};
use crate::tables::{
    DELTA_CLOSED_FORM_FIRST_CODE, DELTA_OFFSET_EXTRA_BITS, DIST_BASE, FIRST_DELTA_LENGTH_SYMBOL,
    FIRST_LENGTH_SYMBOL, LENGTH_BASE, LENGTH_EXTRA_BITS,
};

/// Decode steps a block buys, in units of the 4-bit block-size field.
const BLOCK_STEP_UNIT: u32 = 4096;

/// Trees rebuilt at the head of every block. Three, against nibble 0's two.
const TREES_PER_BLOCK: u32 = 3;

/// How far a delta reference may land from the previous one before it is
/// treated as an excursion rather than as a new anchor, over and above
/// `biasDelta`.
const REANCHOR_WINDOW: i64 = 0x100;

/// The two-predictor cursor over the old source.
///
/// **Every** symbol moves it, not only delta ones, so a
/// literal or a window copy does too — that is what "lockstep with the
/// output" means and it is why the state cannot be confined to the delta path.
///
/// Assumed: the scheme is two predictors — *keep walking with the output* and
/// *continue from the last reference* — with a window of `biasDelta + 0x100`
/// choosing between them.
#[derive(Debug)]
struct SourceCursor {
    /// Where the old source is predicted to be.
    cursor: i64,
    /// Where the previous delta reference landed. Starts at 0, as `cursor`
    /// does.
    last: i64,
    /// `biasDelta`. One 4-bit field with two unrelated roles: the delta
    /// match-length bias, and the base of this cursor's re-anchor threshold.
    bias: u32,
}

impl SourceCursor {
    const fn new(bias: u32) -> Self {
        Self {
            cursor: 0,
            last: 0,
            bias,
        }
    }

    /// A literal or a window copy: the prediction walks with the output.
    fn advance(&mut self, produced: usize) {
        self.cursor = self.cursor.saturating_add(to_i64(produced));
    }

    /// A delta copy: re-anchor onto the reference, or keep the prediction if
    /// the reference was a far excursion.
    ///
    /// The distance test is an `abs`. It is exact,
    /// because every value involved has already
    /// passed [`bound_delta_copy`]: both `src_pos` and `self.last` are in
    /// `0..=old.len()`, so neither compare can wrap.
    fn after_delta_copy(&mut self, src_pos: i64, count: usize) {
        let threshold = i64::from(self.bias).saturating_add(REANCHOR_WINDOW);
        let far = src_pos.saturating_sub(self.last).abs() > threshold;
        let anchor = if far { self.cursor } else { src_pos };
        self.cursor = anchor.saturating_add(to_i64(count));
        self.last = src_pos;
    }
}

/// Per-decode state. A struct rather than a pile of parameters because the
/// three trees are several kilobytes each and are rebuilt in place every block.
struct DeltaDecoder<'a> {
    /// Literals, window lengths and delta lengths — one alphabet, three
    /// regions.
    literals: Tree,
    /// Window distances.
    windows: Tree,
    /// Delta offsets. Bit 0 of a code is the sign.
    deltas: Tree,
    scratch: Scratch,
    /// Match-length bias for window copies.
    bias_window: u32,
    /// Match-length bias for delta copies.
    bias_delta: u32,
    cursor: SourceCursor,
    /// The older copy of this file the stream is a patch against.
    old: &'a [u8],
}

/// Format nibble `1`. Entry point from [`crate::decompress_into`]'s dispatch.
///
/// # Errors
///
/// [`CompressError::DeltaBaseMissing`] when `old_source` is `None`, and
/// otherwise the same failures nibble 0 can raise plus
/// [`CompressError::DeltaSourceOutOfRange`].
pub(crate) fn decode_delta(
    mut bits: BitReader<'_>,
    dst: &mut [u8],
    old_source: Option<&[u8]>,
) -> Result<(), CompressError> {
    // Refused before a single bit is decoded. There is no such thing as a
    // delta against nothing, and decoding one against an empty base would
    // produce a structurally-valid buffer of wrong bytes.
    let old = old_source.ok_or(CompressError::DeltaBaseMissing)?;

    // Two 4-bit fields, in this order. Missing the second does not merely lose
    // a bias: it shifts every subsequent bit, so the failure is total rather
    // than subtle.
    let bias_window = bits.take(4);
    let bias_delta = bits.take(4);

    let mut state = DeltaDecoder {
        literals: Tree::empty(),
        windows: Tree::empty(),
        deltas: Tree::empty(),
        scratch: Scratch::new(),
        bias_window,
        bias_delta,
        cursor: SourceCursor::new(bias_delta),
        old,
    };
    state.run(&mut bits, dst)
}

impl DeltaDecoder<'_> {
    /// The block loop. Terminates only on `produced == dst.len()`: a block
    /// whose step budget runs out simply starts another.
    fn run(&mut self, bits: &mut BitReader<'_>, dst: &mut [u8]) -> Result<(), CompressError> {
        let mut produced: usize = 0;
        let limit = step_budget(dst.len());
        let mut budget = limit;

        while produced != dst.len() {
            // Rebuilds are charged to the budget as well as decode steps, for
            // the reason `cmp::step_budget` documents — three per block here
            // rather than two, and a tree rebuild walks the whole declared
            // alphabet.
            budget = budget
                .checked_sub(TREES_PER_BLOCK)
                .ok_or(CompressError::StepBudgetExceeded { budget: limit })?;
            self.literals.rebuild(bits, &mut self.scratch)?;
            self.windows.rebuild(bits, &mut self.scratch)?;
            self.deltas.rebuild(bits, &mut self.scratch)?;

            let steps = bits.take(4).wrapping_add(1).wrapping_mul(BLOCK_STEP_UNIT);
            for _ in 0..steps {
                if produced == dst.len() {
                    break;
                }
                budget = budget
                    .checked_sub(1)
                    .ok_or(CompressError::StepBudgetExceeded { budget: limit })?;
                let before = produced;
                produced = self.step(bits, dst, produced)?;
                if produced <= before {
                    // The progress invariant, checked rather than argued.
                    return Err(CompressError::NoProgress);
                }
            }
        }
        Ok(())
    }

    /// One decode step: a literal, a window copy, or a delta copy.
    fn step(
        &mut self,
        bits: &mut BitReader<'_>,
        dst: &mut [u8],
        produced: usize,
    ) -> Result<usize, CompressError> {
        let symbol = self.literals.next_symbol(bits)?;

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
            self.cursor.advance(1);
            return Ok(produced.wrapping_add(1));
        }

        if symbol < FIRST_DELTA_LENGTH_SYMBOL {
            // Byte-identical to nibble 0's window branch, so it is nibble 0's
            // code: the same tables, the same two guards, and the same
            // byte-at-a-time overlapping copy.
            let end = copy_match(bits, dst, produced, symbol, self.bias_window, &self.windows)?;
            self.cursor.advance(end.wrapping_sub(produced));
            return Ok(end);
        }

        self.delta_copy(bits, dst, produced, symbol)
    }

    /// Copies out of the old source, addressed by the cursor plus a signed
    /// correction.
    fn delta_copy(
        &mut self,
        bits: &mut BitReader<'_>,
        dst: &mut [u8],
        produced: usize,
        symbol: u32,
    ) -> Result<usize, CompressError> {
        // The delta length region indexes the *same* two tables as the window
        // region, from a different symbol base.
        let index = symbol.wrapping_sub(FIRST_DELTA_LENGTH_SYMBOL) as usize;
        let (base, extra) = LENGTH_BASE
            .get(index)
            .zip(LENGTH_EXTRA_BITS.get(index))
            .ok_or(CompressError::SymbolOutOfAlphabet {
                symbol,
                alphabet: Alphabet::DeltaLength,
            })?;
        let count = self
            .bias_delta
            .wrapping_add(u32::from(*base) | bits.take(u32::from(*extra)))
            .wrapping_add(1) as usize;

        let code = self.deltas.next_symbol(bits)?;
        let offset = signed_offset(bits, code)?;
        let src_pos = self.cursor.cursor.saturating_add(offset);

        let (start, end) = bound_delta_copy(
            DeltaCopy {
                output_len: dst.len(),
                produced,
                src_pos,
                count,
            },
            self.old.len(),
        )?;

        // The cursor is updated before the copy, and from
        // `src_pos` rather than from `start` — they are the same number, but
        // only one of them is what the predictor is about.
        self.cursor.after_delta_copy(src_pos, count);

        // `copy_from_slice`, not the window branch's byte-at-a-time loop: the
        // base and the output are distinct buffers — Rust's borrow rules
        // guarantee it — so no delta copy can ever overlap its own output the
        // way a distance-0 window copy does.
        let source = self
            .old
            .get(start..start.wrapping_add(count))
            .ok_or(CompressError::NoProgress)?;
        let slot = dst
            .get_mut(produced..end)
            .ok_or(CompressError::NoProgress)?;
        slot.copy_from_slice(source);
        Ok(end)
    }
}

/// One delta copy, as proposed by the stream and not yet checked.
#[derive(Clone, Copy, Debug)]
struct DeltaCopy {
    /// `dst.len()`, the caller's output length.
    output_len: usize,
    /// Bytes written so far.
    produced: usize,
    /// Where in the old source to read from. **Signed**, which is the whole
    /// point: it is `cursor + offset` and the offset may be negative.
    src_pos: i64,
    /// Bytes to copy.
    count: usize,
}

/// Both bounds: output first, then the old source.
///
/// Returns `(start, end)` — the base offset to read from and the output offset
/// to stop at — so the caller cannot reconstruct either from unchecked
/// arithmetic.
///
/// **`src_pos >= 0` is part of the check**: a negative position whose sum with
/// the length is still within the base would otherwise pass an upper bound and
/// read before the start of the buffer.
fn bound_delta_copy(copy: DeltaCopy, source_len: usize) -> Result<(usize, usize), CompressError> {
    let end = copy
        .produced
        .checked_add(copy.count)
        .filter(|end| *end <= copy.output_len)
        .ok_or(CompressError::DeltaOutputOverrun {
            count: to_u32(copy.count),
            produced: to_u32(copy.produced),
            remaining: to_u32(copy.output_len.saturating_sub(copy.produced)),
        })?;

    let out_of_range = || CompressError::DeltaSourceOutOfRange {
        src_pos: copy.src_pos,
        count: to_u32(copy.count),
        source_len: to_u32(source_len),
    };
    // `try_from` on a signed value is the lower bound: every negative
    // `src_pos` fails here, including the ones whose sum with `count` lands
    // back inside the buffer.
    let start = usize::try_from(copy.src_pos).map_err(|_| out_of_range())?;
    if start.checked_add(copy.count).is_none_or(|s| s > source_len) {
        return Err(out_of_range());
    }
    Ok((start, end))
}

/// Decodes one delta offset: a magnitude from the ladder, signed by bit 0 of
/// the code.
///
/// A code is not a magnitude — codes `2k` and `2k + 1` share a base and differ
/// only in sign, which is why the table lookup is `code >> 1` and the extra-bit
/// lookup is `code`.
fn signed_offset(bits: &mut BitReader<'_>, code: u32) -> Result<i64, CompressError> {
    // The alphabet bound. It also makes every shift below
    // provably in range: `code <= 123`.
    let extra = DELTA_OFFSET_EXTRA_BITS.get(code as usize).copied().ok_or(
        CompressError::SymbolOutOfAlphabet {
            symbol: code,
            alphabet: Alphabet::DeltaOffset,
        },
    )?;

    let base =
        if code < DELTA_CLOSED_FORM_FIRST_CODE {
            let pair = (code >> 1) as usize;
            DIST_BASE.get(pair).copied().map(u32::from).ok_or(
                CompressError::SymbolOutOfAlphabet {
                    symbol: code,
                    alphabet: Alphabet::DeltaOffset,
                },
            )?
        } else {
            // `code` is `0x3C..=0x7B`, so the shift is `13..=28` and the result
            // tops out at exactly `i32::MAX` once the extra bits are OR-ed in.
            // `wrapping_shl` keeps the arithmetic total anyway, in the style of
            // `bits.rs`: a table edit that broke the bound would be a wrong value
            // rather than a panic.
            ((code & 2).wrapping_add(4)).wrapping_shl(code.wrapping_shr(2).wrapping_sub(2))
        };

    let magnitude = i64::from(base | bits.take(u32::from(extra)));
    // `magnitude` never exceeds `i32::MAX`, so the negation is exact.
    Ok(if code & 1 == 1 {
        magnitude.wrapping_neg()
    } else {
        magnitude
    })
}

/// Saturating cast for the counters carried in [`CompressError`], as
/// `cmp.rs` uses.
fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Saturating cast for the cursor arithmetic. Both callers pass a length
/// bounded by the output buffer, so the saturation is a defensive bound rather
/// than a path.
fn to_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::{DeltaCopy, SourceCursor, bound_delta_copy, signed_offset};
    use crate::bits::BitReader;
    use crate::error::{Alphabet, CompressError};

    /// A copy that is legal in every respect, so a case can vary exactly one
    /// thing away from it.
    const LEGAL: DeltaCopy = DeltaCopy {
        output_len: 4096,
        produced: 100,
        src_pos: 200,
        count: 16,
    };

    /// The base is 1024 bytes in every case below.
    const SOURCE_LEN: usize = 1024;

    /// [`SOURCE_LEN`] as a position, so the cases below need no casts.
    const SOURCE_END: i64 = 1024;

    #[test]
    fn a_legal_delta_copy_yields_the_two_offsets_it_was_checked_for() {
        assert_eq!(
            bound_delta_copy(LEGAL, SOURCE_LEN).expect("this copy is in range"),
            (200, 116)
        );
    }

    /// The position is signed, so a guard on the upper end alone would let a
    /// negative position whose sum with the length is back inside the buffer
    /// pass — and the copy would read before the base.
    ///
    /// Every case here passes that upper bound: `-16 + 16 == 0 <= 1024`, and so
    /// on. That is what makes the test about the lower bound rather than
    /// about arithmetic in general.
    #[test]
    fn a_negative_delta_position_is_refused_at_the_end_retail_does_not_check() {
        for src_pos in [-1i64, -8, -16, -1024, i64::from(i32::MIN)] {
            let copy = DeltaCopy { src_pos, ..LEGAL };
            assert_eq!(
                bound_delta_copy(copy, SOURCE_LEN).unwrap_err(),
                CompressError::DeltaSourceOutOfRange {
                    src_pos,
                    count: 16,
                    source_len: 1024,
                },
                "a negative old-source position must be refused"
            );
        }
    }

    /// The upper end, kept so the lower bound is not the only
    /// one under test.
    #[test]
    fn a_delta_copy_running_past_the_end_of_the_base_is_refused() {
        // Exactly reaching the end is legal; one byte further is not.
        let ok = DeltaCopy {
            src_pos: SOURCE_END - 16,
            ..LEGAL
        };
        assert!(bound_delta_copy(ok, SOURCE_LEN).is_ok());

        let over = DeltaCopy {
            src_pos: SOURCE_END - 15,
            ..LEGAL
        };
        assert_eq!(
            bound_delta_copy(over, SOURCE_LEN).unwrap_err(),
            CompressError::DeltaSourceOutOfRange {
                src_pos: SOURCE_END - 15,
                count: 16,
                source_len: 1024,
            }
        );
    }

    #[test]
    fn a_delta_copy_running_past_the_end_of_the_output_is_refused() {
        let copy = DeltaCopy {
            produced: LEGAL.output_len - 15,
            ..LEGAL
        };
        assert_eq!(
            bound_delta_copy(copy, SOURCE_LEN).unwrap_err(),
            CompressError::DeltaOutputOverrun {
                count: 16,
                produced: 4081,
                remaining: 15,
            }
        );
    }

    /// An empty base admits no delta reference at all, not even a zero-length
    /// one at position zero — because there are no zero-length references: the
    /// bias and the `+ 1` make the shortest possible match one byte.
    #[test]
    fn an_empty_base_admits_no_reference() {
        assert_eq!(
            bound_delta_copy(
                DeltaCopy {
                    src_pos: 0,
                    ..LEGAL
                },
                0
            )
            .unwrap_err(),
            CompressError::DeltaSourceOutOfRange {
                src_pos: 0,
                count: 16,
                source_len: 0,
            }
        );
    }

    /// Every delta offset code decodes, and none reads past the alphabet.
    ///
    /// The upper bound is the point: code 124 is the first that must be
    /// refused.
    #[test]
    fn the_offset_alphabet_is_closed_at_one_hundred_and_twenty_four() {
        let src = [0u8; 64];
        for code in 0u32..124 {
            let (mut bits, _) = BitReader::prime(&src);
            signed_offset(&mut bits, code).expect("every code in the alphabet decodes");
        }
        for code in [124u32, 125, 255, 0xFFFF] {
            let (mut bits, _) = BitReader::prime(&src);
            assert_eq!(
                signed_offset(&mut bits, code).unwrap_err(),
                CompressError::SymbolOutOfAlphabet {
                    symbol: code,
                    alphabet: Alphabet::DeltaOffset,
                }
            );
        }
    }

    /// Bit 0 of a code is the sign, and the pair shares one magnitude.
    ///
    /// Fails if the sign is read from the wrong bit or the base is looked up
    /// with the raw code: `DIST_BASE[4]` is 4 and `DIST_BASE[5]` is 6, so
    /// codes 8 and 9 would give 4 and 6 rather than ±16.
    #[test]
    fn an_odd_offset_code_is_the_negative_of_its_even_partner() {
        let src = [0u8; 64];
        for pair in 0u32..30 {
            let (mut bits, _) = BitReader::prime(&src);
            let positive = signed_offset(&mut bits, pair * 2).expect("even code");
            let (mut bits, _) = BitReader::prime(&src);
            let negative = signed_offset(&mut bits, pair * 2 + 1).expect("odd code");
            assert_eq!(
                positive,
                -negative,
                "codes {} and {}",
                pair * 2,
                pair * 2 + 1
            );
        }
        // Code 8/9 is `DIST_BASE[4]`, which is 16 — not `DIST_BASE[8]`, 16's
        // neighbour at index 8 being 16 as well, so check a pair where the two
        // differ: code 16/17 is `DIST_BASE[8]` = 16, code 8/9 is
        // `DIST_BASE[4]` = 4.
        let (mut bits, _) = BitReader::prime(&src);
        assert_eq!(signed_offset(&mut bits, 8).expect("code 8"), 4);
        let (mut bits, _) = BitReader::prime(&src);
        assert_eq!(signed_offset(&mut bits, 16).expect("code 16"), 16);
    }

    /// Drives one delta copy from a state where the two predictors disagree.
    ///
    /// `cursor` and `last` are set to **different** values on purpose: if they
    /// matched, both arms of the threshold would give the same answer and the
    /// test could not tell a re-anchor from an excursion. The distance is
    /// measured from `last`, the previous reference — not from `cursor`.
    fn after_one_copy(bias: u32, src_pos: i64) -> i64 {
        let mut cursor = SourceCursor {
            cursor: 5000,
            last: 1000,
            bias,
        };
        cursor.after_delta_copy(src_pos, 4);
        cursor.cursor
    }

    /// A near reference re-anchors the predictor onto itself; a far one is an
    /// excursion and leaves it walking with the output.
    ///
    /// The arms differ only in the distance from the previous reference, which
    /// is the whole of what the threshold decides — so a decoder that dropped
    /// either arm, or took the distance from the wrong operand, fails here.
    #[test]
    fn a_near_delta_reference_re_anchors_and_a_far_one_does_not() {
        // biasDelta 0, so the threshold is 0x100 and the comparison is strict.
        assert_eq!(after_one_copy(0, 1256), 1260, "256 away must re-anchor");
        assert_eq!(after_one_copy(0, 1257), 5004, "257 away is an excursion");

        // Backwards, which is what makes the `abs` load-bearing: the test
        // covers both directions, and a single signed compare would call this
        // one near.
        assert_eq!(after_one_copy(0, 744), 748, "256 behind must re-anchor");
        assert_eq!(after_one_copy(0, 743), 5004, "257 behind is an excursion");
    }

    /// `biasDelta` widens the re-anchor window as well as biasing lengths —
    /// one 4-bit field with two unrelated roles.
    ///
    /// The same reference, decided both ways by the bias alone.
    #[test]
    fn the_delta_bias_widens_the_reanchor_window() {
        assert_eq!(after_one_copy(0, 1271), 5004, "271 away is far at bias 0");
        assert_eq!(after_one_copy(15, 1271), 1275, "and near at bias 15");
    }

    /// The cursor is maintained by every symbol, not only delta ones.
    #[test]
    fn literals_and_window_copies_move_the_predictor_too() {
        let mut cursor = SourceCursor::new(0);
        cursor.advance(1);
        cursor.advance(7);
        assert_eq!(cursor.cursor, 8);
    }
}
