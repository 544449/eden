//! The stage-1 terrain heightfield codec: the client's height-map decompress.
//!
//! One MSB-first bit stream holds every 32x32 storage block of the map. Each
//! block carries two predictors, a canonical Huffman table and 64 sub-blocks
//! of 4x4 coefficients that an integer inverse Walsh-Hadamard transform turns
//! into heights.
//!
//! # Precision
//!
//! Integer only. Each `i32` converts to `f32`; `|o| < 2^21`, so the conversion is
//! exact.
//!
//! # Where Eden refuses what the client accepts
//!
//! Each is a read past a buffer or an unbounded allocation in the client:
//! more than [`super::BloatLimits::max_huffman_symbols`] symbols, a symbol
//! index past the table, a duplicated symbol (undefined through the client's
//! symbol hash), and code lengths that over-subscribe the 8-bit fast table.
//! A read wider than 31 bits is fatal in the client too.

use thiserror::Error;

/// `log2` of [`BLOCK_DIM`]: the header's `<< 5`.
pub(super) const BLOCK_SHIFT: u32 = 5;
/// Cells along one side of a storage block.
pub(super) const BLOCK_DIM: usize = 1 << BLOCK_SHIFT;
/// Cells in one storage block.
pub(super) const BLOCK_CELLS: usize = BLOCK_DIM * BLOCK_DIM;
/// `log2` of [`SUB_DIM`].
const SUB_SHIFT: u32 = 2;
/// Cells along one side of a coefficient sub-block.
const SUB_DIM: usize = 1 << SUB_SHIFT;
/// Coefficients in one sub-block: one DC, fifteen AC.
const SUB_CELLS: usize = SUB_DIM * SUB_DIM;
/// Sub-blocks along one side of a storage block.
const SUBS_PER_SIDE: usize = 1 << (BLOCK_SHIFT - SUB_SHIFT);
/// Floats from one sub-block row to the next inside a storage block.
const SUB_ROW_STRIDE: usize = SUB_DIM * BLOCK_DIM;
/// `log2` of [`BYTE_BITS`]: bits to bytes.
const BYTE_SHIFT: u32 = 3;

/// The widest read the client allows.
const MAX_READ_BITS: u32 = 31;
/// Bits in the reader's window and reservoir words.
const WORD_BITS: u32 = 32;
/// Bytes in one reservoir refill.
const WORD_BYTES: usize = 4;
/// Bits in a byte.
const BYTE_BITS: u32 = 8;
/// The low bits of a bit position that make it byte-aligned.
const BYTE_ALIGN_MASK: u32 = 7;

/// Width of each predictor's base field.
const PREDICTOR_BASE_BITS: u32 = 16;
/// Width of each predictor's extra-bit count (stored as `count - 1`).
const PREDICTOR_COUNT_BITS: u32 = 4;
/// Width of the field holding a table's per-length count width, minus one.
const COUNT_WIDTH_BITS: u32 = 8;
/// The longest code.
const MAX_CODE_LEN: u32 = 18;
/// Code-length slots, indexed `1..=MAX_CODE_LEN`.
const CODE_LENGTH_SLOTS: usize = 19;
/// The longest code the 8-bit fast table resolves.
const FAST_BITS: u32 = 8;
/// Entries in the fast table.
const FAST_ENTRIES: usize = 1 << FAST_BITS;
/// Width of a symbol value: the high bit position of `0x3FF`, plus 1.
const SYMBOL_BITS: u32 = 10;
/// Symbols in the alphabet.
const ALPHABET: usize = 1 << SYMBOL_BITS;
/// The escape symbol: the coefficient is `ac_base` plus `ac_bits` raw bits.
const ESCAPE_SYMBOL: u16 = 0x3FF;
/// A plain symbol's coefficient is `symbol - COEFFICIENT_BIAS`.
const COEFFICIENT_BIAS: i32 = 0x200;
/// `maxcode` for a length with no codes.
const NO_CODES: u32 = u32::MAX;

/// Why the heightfield did not decode.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum CodecError {
    /// A read wider than 31 bits: fatal in the client. Reached by a table whose
    /// count width is 32 or more.
    #[error("a {bits}-bit read, past the client's 31-bit limit")]
    WideRead {
        /// The width asked for.
        bits: u32,
    },
    /// The stream was exhausted where a Huffman table's symbols begin; the
    /// client fails the load even when the table is empty.
    #[error("the stream ended before a Huffman table's symbols")]
    TableAtEnd,
    /// A table declared more symbols than the cap. The client has no cap.
    #[error("a Huffman table declares {total} symbols, over the cap of {cap}")]
    TooManySymbols {
        /// The declared total (the client's wrapping `u32` sum).
        total: u32,
        /// [`super::BloatLimits::max_huffman_symbols`].
        cap: u32,
    },
    /// One symbol value appears twice in a table.
    #[error("symbol {symbol:#x} appears twice in one Huffman table")]
    DuplicateSymbol {
        /// The repeated value.
        symbol: u16,
    },
    /// The codes of one length run past the 8-bit fast table, which the
    /// client would write out of bounds.
    #[error("the length-{length} codes over-subscribe the fast table")]
    OverSubscribed {
        /// The code length that overran.
        length: u32,
    },
    /// A long code resolved to a symbol index past the table.
    #[error("a code resolves to symbol index {index} of a {total}-symbol table")]
    SymbolIndex {
        /// The wrapping index the client would read.
        index: u32,
        /// The table's symbol count.
        total: u32,
    },
    /// The stream was exhausted inside a sub-block.
    #[error("the stream ended inside a coefficient block")]
    EndedInBlock,
}

/// Reads one big-endian `u32` at `at`, if four bytes remain.
fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    let word = bytes.get(at..at.checked_add(WORD_BYTES)?)?;
    Some(u32::from_be_bytes(word.try_into().ok()?))
}

/// The 1–3 bytes of a stream tail, packed big-endian from bit 24 down, and
/// their bit count.
fn pack_tail(tail: &[u8]) -> (u32, u32) {
    let mut acc = 0_u32;
    let mut shift = WORD_BITS - BYTE_BITS;
    for &byte in tail {
        acc |= u32::from(byte).wrapping_shl(shift);
        shift = shift.wrapping_sub(BYTE_BITS);
    }
    let bits = u32::try_from(tail.len())
        .unwrap_or(0)
        .wrapping_mul(BYTE_BITS);
    (acc, bits)
}

/// The client's bit input over one byte range: a 32-bit window whose top bit
/// is the next bit, topped up from a 32-bit reservoir refilled a big-endian
/// word at a time (the client's bit-input init and consume).
///
/// Every field is the client's `u32` and wraps as it does: near the end of the
/// stream `rb` can wrap, after which reads return zeros.
#[derive(Debug)]
pub(super) struct BitReader<'a> {
    bytes: &'a [u8],
    ptr: usize,
    wb: u32,
    rb: u32,
    win: u32,
    res: u32,
}

impl<'a> BitReader<'a> {
    /// A reader over `bytes`, with its window filled.
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        let (win, wb, ptr) = if let Some(word) = be32(bytes, 0) {
            (word, WORD_BITS, WORD_BYTES)
        } else {
            let (acc, bits) = pack_tail(bytes);
            (acc, bits, bytes.len())
        };
        Self {
            bytes,
            ptr,
            wb,
            rb: 0,
            win,
            res: 0,
        }
    }

    /// Whether the window holds no valid bit (`wb == 0`), the client's
    /// end-of-stream test.
    pub(super) const fn exhausted(&self) -> bool {
        self.wb == 0
    }

    /// The top `n` bits of the window, `1 <= n <= 31`.
    pub(super) const fn peek(&self, n: u32) -> u32 {
        self.win.wrapping_shr(WORD_BITS.wrapping_sub(n))
    }

    /// Drops `k` bits, both near-end branches included.
    pub(super) fn consume(&mut self, k: u32) -> Result<(), CodecError> {
        if k > MAX_READ_BITS {
            return Err(CodecError::WideRead { bits: k });
        }
        if k != 0 {
            self.win = self.res.wrapping_shr(WORD_BITS.wrapping_sub(k)) | self.win.wrapping_shl(k);
            self.wb = self.wb.wrapping_sub(self.wb.min(k));
        }
        let avail = self.rb;
        if k <= avail {
            self.wb = self.wb.wrapping_add(k);
            self.res = self.res.wrapping_shl(k);
            self.rb = avail.wrapping_sub(k);
            return Ok(());
        }
        // `avail < k` here, so `avail - k + 32` is in `1..=31` and both
        // shifts below are the client's own `& 31` amounts.
        let refill = avail.wrapping_sub(k).wrapping_add(WORD_BITS);
        if let Some(word) = be32(self.bytes, self.ptr) {
            self.win |= word.wrapping_shr(refill);
            self.ptr = self.ptr.saturating_add(WORD_BYTES);
            self.wb = self.wb.wrapping_add(k);
            self.res = word.wrapping_shl(k.wrapping_sub(avail));
            self.rb = refill;
            return Ok(());
        }
        self.res = 0;
        let tail = self.bytes.get(self.ptr..).unwrap_or_default();
        if tail.is_empty() {
            self.wb = self.wb.wrapping_add(avail);
            self.rb = 0;
            return Ok(());
        }
        let (acc, bits) = pack_tail(tail);
        self.ptr = self.bytes.len();
        self.wb = self.wb.wrapping_add(k);
        self.win |= acc.wrapping_shr(refill);
        self.res = acc.wrapping_shl(k.wrapping_sub(avail));
        self.rb = bits.wrapping_sub(k).wrapping_add(avail);
        Ok(())
    }

    /// `peek(n)` then `consume(n)`.
    pub(super) fn read(&mut self, n: u32) -> Result<u32, CodecError> {
        if n > MAX_READ_BITS {
            return Err(CodecError::WideRead { bits: n });
        }
        let value = self.peek(n);
        self.consume(n)?;
        Ok(value)
    }

    /// Skips to the next byte boundary: `consume((rb + wb) & 7)`, skipped on
    /// an exhausted window.
    pub(super) fn align(&mut self) -> Result<(), CodecError> {
        if self.wb != 0 {
            self.consume(self.rb.wrapping_add(self.wb) & BYTE_ALIGN_MASK)?;
        }
        Ok(())
    }

    /// Bytes consumed so far, rounded up, in the client's wrapping `u32`:
    /// `((ptr - start) * 8 - wb - rb + 7) >> 3`.
    pub(super) fn consumed_bytes(&self) -> u32 {
        u32::try_from(self.ptr)
            .unwrap_or(u32::MAX)
            .wrapping_mul(BYTE_BITS)
            .wrapping_sub(self.wb)
            .wrapping_sub(self.rb)
            .wrapping_add(BYTE_ALIGN_MASK)
            >> BYTE_SHIFT
    }
}

/// One block's canonical Huffman decoder (the client's Huffman tree load and
/// decoder).
struct Huffman {
    symbols: Vec<u16>,
    fast_len: [u8; FAST_ENTRIES],
    fast_symbol: [u16; FAST_ENTRIES],
    min_code: [u32; CODE_LENGTH_SLOTS],
    max_code: [u32; CODE_LENGTH_SLOTS],
    first_index: [u32; CODE_LENGTH_SLOTS],
}

impl Huffman {
    /// Reads a table: a count width, eighteen per-length counts, then the
    /// symbols in canonical order.
    fn load(r: &mut BitReader<'_>, cap: u32) -> Result<Self, CodecError> {
        let width = r.read(COUNT_WIDTH_BITS)?.wrapping_add(1);
        if width > MAX_READ_BITS {
            return Err(CodecError::WideRead { bits: width });
        }
        let mut counts = [0_u32; CODE_LENGTH_SLOTS];
        let mut total = 0_u32;
        for count in counts.iter_mut().skip(1) {
            *count = r.read(width)?;
            total = total.wrapping_add(*count);
        }
        if r.exhausted() {
            return Err(CodecError::TableAtEnd);
        }
        if total > cap {
            return Err(CodecError::TooManySymbols { total, cap });
        }
        let mut seen = [false; ALPHABET];
        let mut symbols = Vec::with_capacity(usize::try_from(total).unwrap_or(0));
        for _ in 0..total {
            let symbol = u16::try_from(r.read(SYMBOL_BITS)?).unwrap_or(u16::MAX);
            if let Some(slot) = seen.get_mut(usize::from(symbol)) {
                if *slot {
                    return Err(CodecError::DuplicateSymbol { symbol });
                }
                *slot = true;
            }
            symbols.push(symbol);
        }
        Self::build(symbols, &counts)
    }

    /// Canonical assignment: `code` starts at 0, `+1` per symbol in list
    /// order, `<<= 1` after each length.
    fn build(symbols: Vec<u16>, counts: &[u32; CODE_LENGTH_SLOTS]) -> Result<Self, CodecError> {
        let mut table = Self {
            symbols,
            fast_len: [0; FAST_ENTRIES],
            fast_symbol: [0; FAST_ENTRIES],
            min_code: [0; CODE_LENGTH_SLOTS],
            max_code: [NO_CODES; CODE_LENGTH_SLOTS],
            first_index: [0; CODE_LENGTH_SLOTS],
        };
        let mut code = 0_u32;
        let mut index = 0_u32;
        for length in 1..=MAX_CODE_LEN {
            let slot = usize::try_from(length).unwrap_or(0);
            let count = counts.get(slot).copied().unwrap_or(0);
            if let Some(min) = table.min_code.get_mut(slot) {
                *min = code;
            }
            if let Some(first) = table.first_index.get_mut(slot) {
                *first = index;
            }
            if length <= FAST_BITS {
                // At most 256 codes fit before `fill_fast` refuses, so this
                // loop is bounded whatever `count` says.
                for _ in 0..count {
                    let symbol = table
                        .symbols
                        .get(usize::try_from(index).unwrap_or(usize::MAX))
                        .copied()
                        .unwrap_or(0);
                    table.fill_fast(code, length, symbol)?;
                    code = code.wrapping_add(1);
                    index = index.wrapping_add(1);
                }
            } else {
                // The client's per-code `+1`, summed: a count near `2^31`
                // (whose wrapping total passed the cap) costs nothing here.
                code = code.wrapping_add(count);
                index = index.wrapping_add(count);
            }
            if count != 0
                && let Some(max) = table.max_code.get_mut(slot)
            {
                *max = code.wrapping_sub(1);
            }
            code = code.wrapping_shl(1);
        }
        Ok(table)
    }

    /// Fills the fast-table entries a code of `length <= 8` covers.
    fn fill_fast(&mut self, code: u32, length: u32, symbol: u16) -> Result<(), CodecError> {
        let spare = FAST_BITS.wrapping_sub(length);
        let base =
            usize::try_from(code.checked_shl(spare).unwrap_or(u32::MAX)).unwrap_or(usize::MAX);
        let fill = 1_usize.wrapping_shl(spare);
        let end = base
            .checked_add(fill)
            .filter(|&end| end <= FAST_ENTRIES)
            .ok_or(CodecError::OverSubscribed { length })?;
        let len = u8::try_from(length).unwrap_or(0);
        for entry in base..end {
            if let Some(slot) = self.fast_len.get_mut(entry) {
                *slot = len;
            }
            if let Some(slot) = self.fast_symbol.get_mut(entry) {
                *slot = symbol;
            }
        }
        Ok(())
    }

    /// The symbol read. A code no length resolves is the **value** 0, not an
    /// error: the client returns 0 and the coefficient becomes `-512`.
    fn read_symbol(&self, r: &mut BitReader<'_>) -> Result<u16, CodecError> {
        let prefix = usize::try_from(r.peek(FAST_BITS)).unwrap_or(0);
        let fast = self.fast_len.get(prefix).copied().unwrap_or(0);
        if fast != 0 {
            r.consume(u32::from(fast))?;
            return Ok(self.fast_symbol.get(prefix).copied().unwrap_or(0));
        }
        r.consume(FAST_BITS)?;
        let mut code = u32::try_from(prefix).unwrap_or(0);
        for length in (FAST_BITS + 1)..=MAX_CODE_LEN {
            let bit = r.peek(1);
            r.consume(1)?;
            code = code.wrapping_shl(1) | bit;
            let slot = usize::try_from(length).unwrap_or(0);
            let max = self.max_code.get(slot).copied().unwrap_or(NO_CODES);
            if max != NO_CODES && code <= max {
                let min = self.min_code.get(slot).copied().unwrap_or(0);
                let first = self.first_index.get(slot).copied().unwrap_or(0);
                let index = first.wrapping_sub(min).wrapping_add(code);
                let total = u32::try_from(self.symbols.len()).unwrap_or(u32::MAX);
                return self
                    .symbols
                    .get(usize::try_from(index).unwrap_or(usize::MAX))
                    .copied()
                    .ok_or(CodecError::SymbolIndex { index, total });
            }
        }
        Ok(0)
    }
}

/// A block's DC or AC predictor: `base + (bits raw bits)`.
#[derive(Clone, Copy)]
struct Predictor {
    base: i32,
    bits: u32,
}

impl Predictor {
    /// `sext16(read(16))`, then `read(4) + 1`.
    fn read(r: &mut BitReader<'_>) -> Result<Self, CodecError> {
        let raw = u16::try_from(r.read(PREDICTOR_BASE_BITS)?).unwrap_or(0);
        let base = i32::from(raw.cast_signed());
        let bits = r.read(PREDICTOR_COUNT_BITS)?.wrapping_add(1);
        Ok(Self { base, bits })
    }

    /// The value read **before** the bits are consumed, as the client does.
    fn value(self, r: &mut BitReader<'_>) -> Result<i32, CodecError> {
        let raw = r.peek(self.bits);
        r.consume(self.bits)?;
        Ok(self.base.wrapping_add_unsigned(raw))
    }
}

/// One 4x4 sub-block written into the
/// storage block `out` at `origin`, row stride 32.
fn decode_sub_block(
    r: &mut BitReader<'_>,
    table: &Huffman,
    dc: Predictor,
    ac: Predictor,
    out: &mut [f32],
    origin: usize,
) -> Result<(), CodecError> {
    if r.exhausted() {
        return Err(CodecError::EndedInBlock);
    }
    let mut c = [0_i32; SUB_CELLS];
    let mut coefficients = c.iter_mut();
    if let Some(first) = coefficients.next() {
        *first = dc.value(r)?;
    }
    for coefficient in coefficients {
        if r.exhausted() {
            return Err(CodecError::EndedInBlock);
        }
        let symbol = table.read_symbol(r)?;
        *coefficient = if symbol == ESCAPE_SYMBOL {
            ac.value(r)?
        } else {
            i32::from(symbol).wrapping_sub(COEFFICIENT_BIAS)
        };
    }
    let rows = inverse_walsh_hadamard(&c);
    for (row, values) in rows.iter().enumerate() {
        let at = origin.saturating_add(row.saturating_mul(BLOCK_DIM));
        if let Some(dst) = out.get_mut(at..at.saturating_add(SUB_DIM)) {
            for (cell, &value) in dst.iter_mut().zip(values) {
                // `|value| < 2^21`: exact in `f32`.
                #[allow(clippy::cast_precision_loss, reason = "|value| < 2^21, exact in f32")]
                {
                    *cell = value as f32;
                }
            }
        }
    }
    Ok(())
}

/// The client's four-point butterfly: `s1 = a - b`, `s0 = a + b`, then
/// `(s1 - c, c + s1, s0 - d, d + s0)`, wrapping as `i32` does.
fn butterfly([a, b, c, d]: [i32; SUB_DIM]) -> [i32; SUB_DIM] {
    let s1 = a.wrapping_sub(b);
    let s0 = a.wrapping_add(b);
    [
        s1.wrapping_sub(c),
        c.wrapping_add(s1),
        s0.wrapping_sub(d),
        d.wrapping_add(s0),
    ]
}

/// The client's integer inverse transform: a column pass then a row pass,
/// unnormalised. `coefficients[k + 4j]` is row `j`, column `k`; the result is
/// indexed `[row][column]`.
fn inverse_walsh_hadamard(coefficients: &[i32; SUB_CELLS]) -> [[i32; SUB_DIM]; SUB_DIM] {
    let rows: [[i32; SUB_DIM]; SUB_DIM] = std::array::from_fn(|j| {
        std::array::from_fn(|k| {
            coefficients
                .get(j.wrapping_mul(SUB_DIM).wrapping_add(k))
                .copied()
                .unwrap_or(0)
        })
    });
    // Column `k` is `rows[0..4][k]`; its butterfly's element `j` lands in row `j`.
    let columns: [[i32; SUB_DIM]; SUB_DIM] = std::array::from_fn(|k| {
        butterfly(std::array::from_fn(|j| {
            rows.get(j).and_then(|row| row.get(k)).copied().unwrap_or(0)
        }))
    });
    std::array::from_fn(|j| {
        butterfly(std::array::from_fn(|k| {
            columns
                .get(k)
                .and_then(|column| column.get(j))
                .copied()
                .unwrap_or(0)
        }))
    })
}

/// One storage block: two predictors,
/// align, a Huffman table, 8x8 sub-blocks, align.
fn decode_block(r: &mut BitReader<'_>, out: &mut [f32], cap: u32) -> Result<(), CodecError> {
    let dc = Predictor::read(r)?;
    let ac = Predictor::read(r)?;
    r.align()?;
    let table = Huffman::load(r, cap)?;
    for row in 0..SUBS_PER_SIDE {
        for column in 0..SUBS_PER_SIDE {
            let origin = row
                .wrapping_mul(SUB_ROW_STRIDE)
                .wrapping_add(column.wrapping_mul(SUB_DIM));
            decode_sub_block(r, &table, dc, ac, out, origin)?;
        }
    }
    r.align()
}

/// Decodes `blocks` storage blocks from `stream` into `heights` (block after
/// block, 1,024 cells each, row-major inside a block) and returns the bytes
/// consumed — the client's wrapping `u32`, which can exceed `stream.len()`
/// only on a stream whose reservoir count wrapped.
///
/// `heights` must hold `blocks * 1024` cells; a short slice decodes the
/// blocks that fit.
pub(super) fn decode_heights(
    stream: &[u8],
    heights: &mut [f32],
    cap: u32,
) -> Result<u32, CodecError> {
    let mut r = BitReader::new(stream);
    for block in heights.as_chunks_mut::<BLOCK_CELLS>().0 {
        decode_block(&mut r, block, cap)?;
    }
    r.align()?;
    Ok(r.consumed_bytes())
}

/// Reads a small packed table (the tile types / tile flags): `n` in
/// 8 bits, a width in 3, then `n` values of that width.
///
/// `Empty` for `n == 0`, which emits no record. Otherwise the values and the
/// bytes the client advances past the tag, `(11 + bits * n + 7) >> 3` — the
/// same expression as its size check, `(bits * n + 18) >> 3`.
pub(super) fn read_packed_table(stream: &[u8]) -> Result<PackedTable, PackedError> {
    if stream.is_empty() {
        return Err(PackedError::Truncated);
    }
    let mut r = BitReader::new(stream);
    let n = r.read(PACKED_COUNT_BITS)?;
    if n == 0 {
        return Ok(PackedTable::Empty);
    }
    let bits = r.read(PACKED_WIDTH_BITS)?;
    let advance = bits
        .wrapping_mul(n)
        .wrapping_add(PACKED_HEADER_BITS + BYTE_ALIGN_MASK)
        >> 3;
    if u32::try_from(stream.len()).unwrap_or(u32::MAX) < advance {
        return Err(PackedError::Truncated);
    }
    if bits == 0 {
        return Err(PackedError::ZeroWidth);
    }
    let mut values = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
    for _ in 0..n {
        values.push(u8::try_from(r.read(bits)?).unwrap_or(0));
    }
    r.align()?;
    Ok(PackedTable::Values { values, advance })
}

/// Width of a packed table's count.
const PACKED_COUNT_BITS: u32 = 8;
/// Width of a packed table's value width.
const PACKED_WIDTH_BITS: u32 = 3;
/// A packed table's header: the count and the width.
const PACKED_HEADER_BITS: u32 = PACKED_COUNT_BITS + PACKED_WIDTH_BITS;

/// A packed table as read.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PackedTable {
    /// `n == 0`: the client advances one byte and writes nothing.
    Empty,
    /// The values, and the bytes the client advances past the tag.
    Values {
        /// `n` values, each `bits` wide.
        values: Vec<u8>,
        /// `(11 + bits * n + 7) >> 3`.
        advance: u32,
    },
}

/// Why a packed table did not read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Error)]
#[non_exhaustive]
pub enum PackedError {
    /// Fewer bytes than `(bits * n + 18) >> 3` remain (the client's own
    /// check).
    #[error("the packed table runs past the chunk")]
    Truncated,
    /// `bits == 0` with `n > 0`: fatal in the client.
    #[error("a packed table of zero-width values")]
    ZeroWidth,
    /// The bit reader refused a read.
    #[error(transparent)]
    Codec(#[from] CodecError),
}

#[cfg(test)]
pub(super) mod tests;
