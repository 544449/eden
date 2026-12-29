//! Canonical Huffman tree construction and symbol decoding.
//!
//! Source: transcribed from Headquarter's `docs/compress.c` (`SetupNodesandTree` / `GetNextCode`,
//! corroborated by that project's `tools/inflate.py`; plain MIT). Every semantic disagreement
//! between it and the client's tree builder follows the client.
//!
//! # What the references do not do
//!
//! `compress.c` bounds-checks nothing on this path,
//! and neither does retail: the large-encoding walk runs off the end of its
//! own structure when no entry matches, and the scratch table is an `alloca`
//! of `symbolCount * 4` bytes sized by a 16-bit field a remote peer supplies.
//! Everything here is fixed-size and every lookup is checked.
//!
//! # Shape of the code
//!
//! A stream declares an alphabet size, then a run-length-coded list of code
//! lengths. Codes are assigned from the top: the first code of length `n` is
//! the largest `n`-bit value still unused, and each subsequent one is a
//! decrement. Codes of eight bits or fewer are flattened into a 256-entry
//! table indexed by the next eight bits of the window. Longer codes cannot
//! be, so their eight-bit prefixes are marked and resolved by walking a small
//! per-length range table — the same trick retail uses, with a terminator.
//!
//! # The decode table is wider than retail's
//!
//! Retail's flat table is eight bits, and over the retail archive **16.7% of
//! symbols** miss it and take the range walk. Eden decodes through a
//! [`FLAT_BITS`]-bit table instead (0.5% miss), and that table is **derived
//! from the eight-bit structure** rather than built canonically: codes of up
//! to eight bits are spread over it exactly as retail spreads them, every
//! eight-bit prefix retail marks long stays marked here, and only then is
//! each wide entry under a marked prefix resolved by asking the range walk
//! itself what it would return for the lowest and the highest window under
//! that entry. If both answers agree and fit the table, every window between
//! them gets the same answer — the walk picks the first range at or below the
//! window, which is monotonic, and a range's `first_encoding` has zero low
//! bits — so the entry stores it; otherwise the entry stays marked and the
//! walk runs at decode time as before. The decoder is therefore the eight-bit
//! decoder **for every input, malformed trees included**, not merely for
//! well-formed ones; a canonical wide build would differ on incomplete trees.
//!
//! Measured over all 139,727 compressed
//! extents of the retail archive, output byte-identical: **+27.2%**
//! at ten bits, +25.2% at eleven, +20.2% at twelve.

use crate::bits::BitReader;
use crate::error::CompressError;
use crate::tables::{PREFIX_RANGES, RECORD_CODES};

/// Largest alphabet this decoder accepts.
///
/// The format's field is 16 bits and retail `alloca`s four bytes per symbol
/// from it — up to 256 KiB of stack per tree, twice over, from a value a
/// remote peer chooses. Eden fixes the scratch at compile time instead.
///
/// The number is not arbitrary. The literal/length alphabet is exactly
/// `0x11D` (285) symbols — 256 literals plus 29 length codes — and the
/// distance alphabet is 30. A sweep of 3062 compressed extents drawn evenly
/// from the retail archive observed a maximum declared alphabet of exactly
/// 285. This ceiling is that maximum with headroom, so a stream that exceeds
/// it is rejected before any work rather than after.
pub const MAX_SYMBOL_COUNT: u32 = 512;

/// [`MAX_SYMBOL_COUNT`] as an array length. Two literals with a compile-time
/// assertion rather than one with a cast, so neither can drift.
const SCRATCH_LEN: usize = 512;
const _: () = assert!(SCRATCH_LEN == 512 && MAX_SYMBOL_COUNT == 512);

/// Longest code the format can express. The client allows codes below `0x20` and the bit
/// reader cannot shift by 32 anyway.
const MAX_CODE_LEN: u32 = 31;

/// Code lengths are indexed `0..=31`, so the per-length head table is 32 wide.
const LEN_SLOTS: usize = 32;

/// Width of the decode table: codes of this many bits or fewer resolve in
/// one lookup. Chosen by measurement (see the module docs).
const FLAT_BITS: u32 = 10;

/// Entries in the decode table.
const FLAT_LEN: usize = 1 << FLAT_BITS;

/// Retail's flat-table width. The tree is still built
/// against it, so that which prefixes are "long" is retail's decision.
const RETAIL_FLAT_BITS: u32 = 8;

/// Decode-table entries under one retail eight-bit prefix.
const FAN: usize = 1 << (FLAT_BITS - RETAIL_FLAT_BITS);

/// Retail eight-bit prefixes.
const RETAIL_PREFIXES: usize = 1 << RETAIL_FLAT_BITS;

/// The window bits below one decode-table index.
const BELOW_INDEX: u32 = u32::MAX >> FLAT_BITS;

/// Number of per-length ranges for codes wider than [`RETAIL_FLAT_BITS`]:
/// lengths 9 through 31.
const LONG_RANGES: usize = 23;

/// Sentinel for "no symbol" in the per-length chains. `u32::MAX` cannot be a
/// symbol index because [`MAX_SYMBOL_COUNT`] is far below it.
const NONE: u32 = u32::MAX;

/// One entry of the flat lookup table. Sixteen-bit fields keep the table at
/// four bytes an entry: it is reset on every tree build.
#[derive(Clone, Copy, Debug)]
struct Flat {
    /// Bits the code occupies, or [`LONG`] if it does not fit here.
    len: u16,
    /// Below [`MAX_SYMBOL_COUNT`], so it fits.
    symbol: u16,
}

impl Flat {
    /// What an entry no code reaches decodes to — as in retail's zeroed table.
    const EMPTY: Self = Self { len: 0, symbol: 0 };
}

/// `Flat::len` value marking an entry the range walk must resolve.
const LONG: u16 = u16::MAX;

/// A range of codes that share one length, for codes wider than eight bits.
#[derive(Clone, Copy, Debug)]
struct LongRange {
    /// Smallest window value any code in this range produces, left-aligned.
    first_encoding: u32,
    /// Index in `long_symbols` of the range's *first* code.
    last_index: u32,
    /// Bits every code in this range occupies.
    code_len: u32,
}

/// A decoded Huffman tree.
///
/// Fixed size and stack-resident: this crate allocates nothing,
/// so the scratch is sized by [`MAX_SYMBOL_COUNT`] rather than by the stream.
pub(crate) struct Tree {
    flat: [Flat; FLAT_LEN],
    ranges: [LongRange; LONG_RANGES],
    range_count: usize,
    long_symbols: [u32; SCRATCH_LEN],
    long_count: u32,
}

impl core::fmt::Debug for Tree {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Tree")
            .field("range_count", &self.range_count)
            .field("long_count", &self.long_count)
            .finish_non_exhaustive()
    }
}

impl Tree {
    pub(crate) const fn empty() -> Self {
        Self {
            flat: [Flat::EMPTY; FLAT_LEN],
            ranges: [LongRange {
                first_encoding: 0,
                last_index: 0,
                code_len: 0,
            }; LONG_RANGES],
            range_count: 0,
            long_symbols: [0; SCRATCH_LEN],
            long_count: 0,
        }
    }

    /// Reads a tree descriptor from `bits` and rebuilds `self` from it.
    ///
    /// Takes `&mut self` rather than returning a `Tree`: the structure is
    /// several kilobytes and the decode loop rebuilds two of them per block,
    /// so returning by value would memcpy them down the stack every time.
    pub(crate) fn rebuild(
        &mut self,
        bits: &mut BitReader<'_>,
        scratch: &mut Scratch,
    ) -> Result<(), CompressError> {
        let symbol_count = bits.take(16);
        if symbol_count > MAX_SYMBOL_COUNT {
            return Err(CompressError::SymbolCountTooLarge {
                count: symbol_count,
                max: MAX_SYMBOL_COUNT,
            });
        }
        scratch.reset(symbol_count);
        read_code_lengths(bits, scratch)?;
        self.build(scratch)
    }

    /// The symbol the next bits encode, consuming exactly its code.
    pub(crate) fn next_symbol(&self, bits: &mut BitReader<'_>) -> Result<u32, CompressError> {
        let index = bits.peek(FLAT_BITS) as usize;
        // `peek(FLAT_BITS)` is below `FLAT_LEN`, so this cannot miss; `get`
        // rather than `[]` keeps the lint honest and the failure structural
        // if `FLAT_BITS` ever changes.
        let entry = *self.flat.get(index).ok_or(CompressError::MalformedTree)?;

        let (code_len, symbol) = if entry.len == LONG {
            self.resolve_long(bits.window())?
        } else {
            (u32::from(entry.len), u32::from(entry.symbol))
        };

        if code_len > MAX_CODE_LEN {
            return Err(CompressError::CodeLengthTooLarge { len: code_len });
        }
        bits.consume(code_len);
        Ok(symbol)
    }

    /// Resolves a code too wide for the flat table.
    ///
    /// Retail walks its range table with no terminator and reads past the end
    /// of the structure when nothing matches. This walk is bounded by
    /// `range_count` and returns an error instead.
    fn resolve_long(&self, window: u32) -> Result<(u32, u32), CompressError> {
        let ranges = self
            .ranges
            .get(..self.range_count)
            .ok_or(CompressError::MalformedTree)?;
        let range = ranges
            .iter()
            .find(|r| r.first_encoding <= window)
            .ok_or(CompressError::NoLargeEncoding)?;

        // Every code in the range shares `code_len`; they differ by a
        // decrement, so the offset from `first_encoding` is the offset back
        // from `last_index`.
        let group = window
            .wrapping_sub(range.first_encoding)
            .wrapping_shr(32u32.wrapping_sub(range.code_len));
        let index = range
            .last_index
            .checked_sub(group)
            .ok_or(CompressError::NoLargeEncoding)?;
        let symbol = self
            .long_symbols
            .get(..self.long_count as usize)
            .and_then(|s| s.get(index as usize))
            .copied()
            .ok_or(CompressError::NoLargeEncoding)?;
        Ok((range.code_len, symbol))
    }

    /// Assigns codes to the symbols `scratch` chained by length, then
    /// resolves what it can of the long prefixes into the wide table.
    fn build(&mut self, scratch: &Scratch) -> Result<(), CompressError> {
        self.build_retail(scratch)?;
        self.widen();
        Ok(())
    }

    /// Replaces each [`LONG`] entry with the range walk's own answer wherever
    /// that answer is the same for every window under the entry and fits the
    /// table. See the module docs for why this is exact.
    fn widen(&mut self) {
        if self.range_count == 0 {
            return;
        }
        for prefix in 0..RETAIL_PREFIXES {
            let first = prefix.wrapping_mul(FAN);
            let marked = self.flat.get(first).is_some_and(|e| e.len == LONG);
            if !marked {
                continue;
            }
            for index in first..first.wrapping_add(FAN) {
                let low = u32::try_from(index)
                    .unwrap_or(0)
                    .wrapping_shl(32u32.wrapping_sub(FLAT_BITS));
                let resolved = match (self.resolve_long(low), self.resolve_long(low | BELOW_INDEX))
                {
                    (Ok(a), Ok(b)) if a == b && a.0 <= FLAT_BITS => {
                        u16::try_from(a.0).ok().zip(u16::try_from(a.1).ok())
                    }
                    _ => None,
                };
                if let (Some((len, symbol)), Some(slot)) = (resolved, self.flat.get_mut(index)) {
                    *slot = Flat { len, symbol };
                }
            }
        }
    }

    /// The tree as retail's eight-bit table describes it, spread over the
    /// wide table: each eight-bit slot becomes [`FAN`] identical entries.
    fn build_retail(&mut self, scratch: &Scratch) -> Result<(), CompressError> {
        self.flat = [Flat::EMPTY; FLAT_LEN];
        self.range_count = 0;
        self.long_count = 0;

        let mut next_encoding: u32 = 0;
        let mut flat_symbols: u32 = 0;

        for code_len in 0..=RETAIL_FLAT_BITS {
            let mut symbol = scratch.head_of(code_len)?;
            while symbol != NONE {
                if (1u32 << code_len) <= next_encoding || symbol >= scratch.symbol_count {
                    return Err(CompressError::MalformedTree);
                }
                // Retail's slot is `(next_encoding << (8 - len)) & 0xFF`; the
                // same slot here covers `FAN` times as many entries.
                let width = RETAIL_FLAT_BITS.wrapping_sub(code_len);
                let start = ((next_encoding.wrapping_shl(width) & 0xFF) as usize).wrapping_mul(FAN);
                let span = 1usize.wrapping_shl(width).wrapping_mul(FAN);
                let slots = self
                    .flat
                    .get_mut(start..start.wrapping_add(span))
                    .ok_or(CompressError::MalformedTree)?;
                // Both fit: `code_len <= 8` and `symbol < symbol_count <= 512`.
                let entry = Flat {
                    len: u16::try_from(code_len).map_err(|_| CompressError::MalformedTree)?,
                    symbol: u16::try_from(symbol).map_err(|_| CompressError::MalformedTree)?,
                };
                slots.fill(entry);
                next_encoding = next_encoding.wrapping_sub(1);
                symbol = scratch.follow(symbol)?;
                flat_symbols = flat_symbols.wrapping_add(1);
            }
            next_encoding = next_encoding.wrapping_mul(2).wrapping_add(1);
        }

        if flat_symbols > scratch.total_symbols {
            return Err(CompressError::MalformedTree);
        }
        if flat_symbols == scratch.total_symbols {
            return Ok(());
        }

        let remaining = scratch.total_symbols.wrapping_sub(flat_symbols);
        for code_len in (RETAIL_FLAT_BITS + 1)..=MAX_CODE_LEN {
            let mut symbol = scratch.head_of(code_len)?;
            if symbol != NONE {
                loop {
                    if (1u32 << code_len) <= next_encoding || symbol >= scratch.symbol_count {
                        return Err(CompressError::MalformedTree);
                    }
                    // Mark the shared eight-bit prefix — all `FAN` entries of
                    // it — so `next_symbol` knows to take the slow path.
                    let prefix =
                        next_encoding.wrapping_shr(code_len.wrapping_sub(RETAIL_FLAT_BITS));
                    let first = (prefix as usize).wrapping_mul(FAN);
                    let slots = self
                        .flat
                        .get_mut(first..first.wrapping_add(FAN))
                        .ok_or(CompressError::MalformedTree)?;
                    for slot in slots {
                        slot.len = LONG;
                    }

                    if self.long_count >= remaining {
                        return Err(CompressError::MalformedTree);
                    }
                    let dst = self
                        .long_symbols
                        .get_mut(self.long_count as usize)
                        .ok_or(CompressError::MalformedTree)?;
                    *dst = symbol;
                    self.long_count = self.long_count.wrapping_add(1);

                    next_encoding = next_encoding.wrapping_sub(1);
                    symbol = scratch.follow(symbol)?;
                    if symbol == NONE {
                        break;
                    }
                }
                let range = self
                    .ranges
                    .get_mut(self.range_count)
                    .ok_or(CompressError::MalformedTree)?;
                *range = LongRange {
                    first_encoding: next_encoding
                        .wrapping_add(1)
                        .wrapping_shl(32u32.wrapping_sub(code_len)),
                    last_index: self.long_count.wrapping_sub(1),
                    code_len,
                };
                self.range_count = self.range_count.wrapping_add(1);
            }
            next_encoding = next_encoding.wrapping_mul(2).wrapping_add(1);
        }
        Ok(())
    }
}

/// Per-tree scratch: the length chains a descriptor builds before codes are
/// assigned. Fixed size, so the crate allocates nothing.
pub(crate) struct Scratch {
    /// `follow[s]` is the next symbol sharing `s`'s code length, or [`NONE`].
    follow: [u32; SCRATCH_LEN],
    /// `heads[n]` is the first symbol whose code is `n` bits, or [`NONE`].
    heads: [u32; LEN_SLOTS],
    symbol_count: u32,
    total_symbols: u32,
}

impl core::fmt::Debug for Scratch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Scratch")
            .field("symbol_count", &self.symbol_count)
            .field("total_symbols", &self.total_symbols)
            .finish_non_exhaustive()
    }
}

impl Scratch {
    pub(crate) const fn new() -> Self {
        Self {
            follow: [0; SCRATCH_LEN],
            heads: [NONE; LEN_SLOTS],
            symbol_count: 0,
            total_symbols: 0,
        }
    }

    fn reset(&mut self, symbol_count: u32) {
        self.follow = [0; SCRATCH_LEN];
        self.heads = [NONE; LEN_SLOTS];
        self.symbol_count = symbol_count;
        self.total_symbols = 0;
    }

    fn head_of(&self, code_len: u32) -> Result<u32, CompressError> {
        self.heads
            .get(code_len as usize)
            .copied()
            .ok_or(CompressError::MalformedTree)
    }

    fn follow(&self, symbol: u32) -> Result<u32, CompressError> {
        self.follow
            .get(symbol as usize)
            .copied()
            .ok_or(CompressError::MalformedTree)
    }

    /// Pushes `symbol` onto the chain for `code_len`.
    fn push(&mut self, symbol: u32, code_len: u32) -> Result<(), CompressError> {
        if symbol >= self.symbol_count {
            return Err(CompressError::MalformedTree);
        }
        let head = self.head_of(code_len)?;
        let slot = self
            .follow
            .get_mut(symbol as usize)
            .ok_or(CompressError::MalformedTree)?;
        *slot = head;
        let head_slot = self
            .heads
            .get_mut(code_len as usize)
            .ok_or(CompressError::MalformedTree)?;
        *head_slot = symbol;
        self.total_symbols = self.total_symbols.wrapping_add(1);
        Ok(())
    }
}

/// Reads the run-length-coded list of code lengths that makes up a tree
/// descriptor, filling `scratch`'s chains.
///
/// Symbols are assigned from the top of the alphabet downwards, so the chain
/// for each length ends up in ascending symbol order — which is the order the
/// canonical code assignment needs.
fn read_code_lengths(bits: &mut BitReader<'_>, scratch: &mut Scratch) -> Result<(), CompressError> {
    let symbol_count = scratch.symbol_count;
    if symbol_count == 0 {
        return Ok(());
    }
    let mut cursor = symbol_count.wrapping_sub(1);

    loop {
        let (run, code_len) = read_record(bits)?;
        if cursor < run {
            // Retail clears the tree and carries on decoding with it, which
            // turns a malformed descriptor into plausible garbage. No extent
            // in the retail archive reaches this; Eden refuses.
            return Err(CompressError::MalformedTree);
        }
        if code_len != 0 || symbol_count < 2 {
            let mut done = false;
            for _ in 0..=run {
                scratch.push(cursor, code_len)?;
                if cursor == 0 {
                    done = true;
                    break;
                }
                cursor = cursor.wrapping_sub(1);
            }
            if done {
                break;
            }
        } else {
            // A run of zero-length codes: those symbols are simply absent
            // from the tree.
            if cursor == run {
                break;
            }
            cursor = cursor.wrapping_sub(run).wrapping_sub(1);
        }
    }

    if scratch.total_symbols == 0 {
        // A descriptor that named no codes at all. Retail plants the top
        // symbol as a single zero-bit code so the tree is still usable.
        scratch.push(symbol_count.wrapping_sub(1), 0)?;
    }
    Ok(())
}

/// Reads one `(run_length, code_len)` record.
fn read_record(bits: &mut BitReader<'_>) -> Result<(u32, u32), CompressError> {
    let window = bits.window();
    let (index, first_encoding, last_index) = PREFIX_RANGES
        .iter()
        .zip(0u32..)
        .find(|&(&(first, _), _)| first <= window)
        .map(|(&(first, last), i)| (i, first, last))
        // Unreachable: the final range starts at 0. Structural rather than
        // asserted, so a future table edit fails loudly instead of silently.
        .ok_or(CompressError::MalformedTree)?;

    let code_bits = index.wrapping_add(3);
    let offset = window
        .wrapping_sub(first_encoding)
        .wrapping_shr(32u32.wrapping_sub(code_bits));
    let record_index = last_index
        .checked_sub(offset)
        .ok_or(CompressError::MalformedTree)?;
    let packed = RECORD_CODES
        .get(record_index as usize)
        .copied()
        .ok_or(CompressError::MalformedTree)?;

    if code_bits > MAX_CODE_LEN {
        return Err(CompressError::CodeLengthTooLarge { len: code_bits });
    }
    bits.consume(code_bits);

    Ok((u32::from(packed >> 5), u32::from(packed & 0x1F)))
}

#[cfg(test)]
mod tests {
    use super::{MAX_SYMBOL_COUNT, Scratch, Tree};
    use crate::bits::BitReader;
    use crate::error::CompressError;

    #[test]
    fn an_alphabet_larger_than_the_ceiling_is_rejected_before_any_work() {
        // 16-bit alphabet field of 0xFFFF. Retail would alloca 256 KiB from
        // it. The word must sit after the 4-bit format nibble the priming
        // consumes, so the 16 bits start at bit 4 of the first word.
        let src = [0x00u8, 0xFF, 0xFF, 0x0F, 0, 0, 0, 0];
        let (mut bits, nibble) = BitReader::prime(&src);
        assert_eq!(nibble, 0);
        let mut tree = Tree::empty();
        let mut scratch = Scratch::new();
        let err = tree.rebuild(&mut bits, &mut scratch).unwrap_err();
        assert_eq!(
            err,
            CompressError::SymbolCountTooLarge {
                count: 0xFFFF,
                max: MAX_SYMBOL_COUNT,
            }
        );
    }
}
