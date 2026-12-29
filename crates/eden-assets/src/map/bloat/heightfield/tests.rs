#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_lossless,
    clippy::integer_division,
    clippy::float_cmp,
    clippy::manual_is_multiple_of,
    reason = "hand-built bit streams: every value is a small literal; heights compared exactly"
)]

use super::{
    BLOCK_CELLS, BitReader, CodecError, PackedError, PackedTable, decode_heights, read_packed_table,
};

/// An MSB-first bit writer: the inverse of the client's reader.
#[derive(Default)]
pub(in crate::map::bloat) struct BitWriter {
    bytes: Vec<u8>,
    bits: usize,
}

impl BitWriter {
    /// `value`'s low `n` bits, high bit first.
    pub(in crate::map::bloat) fn put(&mut self, value: u32, n: u32) {
        for i in (0..n).rev() {
            if self.bits % 8 == 0 {
                self.bytes.push(0);
            }
            let bit = u8::from(value.checked_shr(i).unwrap_or(0) & 1 == 1);
            let last = self.bytes.last_mut().expect("pushed above");
            *last |= bit << (7 - self.bits % 8);
            self.bits += 1;
        }
    }

    /// Zero bits to the next byte boundary.
    pub(in crate::map::bloat) fn align(&mut self) {
        self.bits = self.bytes.len() * 8;
    }

    pub(in crate::map::bloat) fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// The DC predictor every encoded block here uses.
pub(in crate::map::bloat) const DC_BASE: i32 = -100;
/// Raw DC bits per sub-block.
const DC_BITS: u32 = 8;

/// One storage block whose 64 sub-blocks are flat: sub-block `i` holds
/// `DC_BASE + dc[i]` everywhere (all AC coefficients 0). The table holds one
/// symbol, `0x200` (coefficient 0), with the 1-bit code `0`.
pub(in crate::map::bloat) fn flat_block(w: &mut BitWriter, dc: &[u8; 64]) {
    w.put(DC_BASE as u16 as u32, 16);
    w.put(DC_BITS - 1, 4);
    w.put(0, 16);
    w.put(0, 4);
    w.align();
    w.put(0, 8); // count width 1
    w.put(1, 1); // one code of length 1
    for _ in 2..=18 {
        w.put(0, 1);
    }
    w.put(0x200, 10);
    for &value in dc {
        w.put(u32::from(value), DC_BITS);
        for _ in 1..16 {
            w.put(0, 1);
        }
    }
    w.align();
}

/// The cell `(x, y)` of a flat block: its sub-block's DC.
fn flat_height(dc: &[u8; 64], x: usize, y: usize) -> f32 {
    (DC_BASE + i32::from(dc[(y / 4) * 8 + x / 4])) as f32
}

/// **The bit reader at the end of the stream, against hand-computed vectors**
/// (the reader's two near-end branches). Five bytes: the
/// fifth arrives through the tail branch. Then a 20-bit read across the tail
/// that wraps `rb`, after which the window never empties and reads are 0, and
/// the consumed-byte count is the client's wrapping `u32` (8, where the
/// input has 5). Fails on a reader that refills a byte at a time, treats the
/// tail as an error, or computes the consumed count in signed 64-bit.
#[test]
fn the_reader_matches_the_client_at_the_end_of_the_stream() {
    let bytes = [0xAB, 0xCD, 0xEF, 0x12, 0x34];
    let mut r = BitReader::new(&bytes);
    for want in bytes {
        assert_eq!(r.read(8), Ok(u32::from(want)));
    }
    assert!(r.exhausted());
    assert_eq!(r.consumed_bytes(), 5);

    let bytes = [0x12, 0x34, 0x56, 0x78, 0x9A];
    let mut r = BitReader::new(&bytes);
    assert_eq!(r.read(20), Ok(0x12345));
    for want in [0x67, 0x89, 0xA0, 0x00, 0x00] {
        assert_eq!(r.read(8), Ok(want));
    }
    assert!(!r.exhausted(), "a wrapped rb keeps the window full");
    // ptr 5, wb 32, rb 0xFFFF_FFF4 - 40: (40 - 32 - rb + 7) >> 3.
    assert_eq!(r.consumed_bytes(), 8);

    let mut r = BitReader::new(&[0xC0]);
    assert_eq!(r.read(2), Ok(3));
    assert_eq!(r.read(6), Ok(0));
    assert!(r.exhausted());
    assert!(BitReader::new(&[]).exhausted());
}

/// **A read of 32 bits or more is refused**, and a Huffman table whose count
/// width is 32 (`read(8) + 1`) reaches it. Fails when the width is masked to 5
/// bits.
#[test]
fn a_32_bit_read_is_refused() {
    assert_eq!(
        BitReader::new(&[0; 8]).read(32),
        Err(CodecError::WideRead { bits: 32 })
    );
    let mut w = BitWriter::default();
    w.put(0, 40);
    w.align();
    w.put(31, 8); // count width 32
    w.put(0, 32);
    let mut heights = vec![0.0; BLOCK_CELLS];
    assert_eq!(
        decode_heights(&w.finish(), &mut heights, 1024),
        Err(CodecError::WideRead { bits: 32 })
    );
}

/// **A flat block decodes to its DC values** — the predictors, the align, the
/// table, the 4x4 sub-block order and the row stride of 32. Fails on a
/// sub-block written column-major, at stride 4, or in the wrong order, and on a
/// DC read after its bits are consumed.
#[test]
fn a_flat_block_decodes_to_its_dc_values() {
    let mut dc = [0_u8; 64];
    for (i, value) in dc.iter_mut().enumerate() {
        *value = (i * 3 + 1) as u8;
    }
    let mut w = BitWriter::default();
    flat_block(&mut w, &dc);
    let stream = w.finish();
    let mut heights = vec![0.0; BLOCK_CELLS];
    let consumed = decode_heights(&stream, &mut heights, 1024).expect("decodes");
    assert_eq!(consumed as usize, stream.len());
    for y in 0..32 {
        for x in 0..32 {
            assert_eq!(
                heights[y * 32 + x].to_bits(),
                flat_height(&dc, x, y).to_bits(),
                "({x},{y})"
            );
        }
    }
}

/// **A code no length resolves is the symbol 0, not an error**: with an
/// empty table every AC coefficient reads 18 bits and becomes `-512`, and the
/// transform of `[0, -512 x 15]` is the hand-computed sub-block below.
/// Fails on treating the fall-through as corrupt, or a transform with the
/// butterfly's outputs in another order.
#[test]
fn an_unresolved_code_is_the_symbol_zero() {
    let mut w = BitWriter::default();
    w.put(0, 16); // dc base 0
    w.put(0, 4); // 1 dc bit
    w.put(0, 16);
    w.put(0, 4);
    w.align();
    w.put(0, 8);
    w.put(0, 18); // no codes at all
    for _ in 0..64 {
        w.put(0, 1);
        for _ in 1..16 {
            w.put(0, 18);
        }
    }
    w.align();
    let mut heights = vec![0.0; BLOCK_CELLS];
    decode_heights(&w.finish(), &mut heights, 1024).expect("decodes");
    let want = [
        [0, 1024, 1024, 2048],
        [1024, 0, 0, -1024],
        [1024, 0, 0, -1024],
        [2048, -1024, -1024, -4096],
    ];
    for (y, row) in want.iter().enumerate() {
        for (x, &value) in row.iter().enumerate() {
            assert_eq!(heights[y * 32 + x], value as f32, "({x},{y})");
            assert_eq!(
                heights[y * 32 + 28 + x],
                value as f32,
                "the last sub-block of the row"
            );
        }
    }
}

/// **The table refusals Eden adds** — more symbols than the cap, a repeated
/// symbol, length-1 codes that over-subscribe the fast table — and the
/// client's own: a table reached on an exhausted stream fails even when empty,
/// and a stream that ends inside a block fails. Fails if any of them decodes.
#[test]
fn malformed_tables_and_short_streams_are_refused() {
    let table = |w: &mut BitWriter, counts: &[u32], symbols: &[u32]| {
        w.put(0, 40);
        w.align();
        w.put(7, 8); // count width 8
        for l in 0..18 {
            w.put(counts.get(l).copied().unwrap_or(0), 8);
        }
        for &s in symbols {
            w.put(s, 10);
        }
        w.put(0, 64);
    };
    let decode = |w: BitWriter, cap| {
        let mut heights = vec![0.0; BLOCK_CELLS];
        decode_heights(&w.finish(), &mut heights, cap)
    };
    let mut w = BitWriter::default();
    table(&mut w, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3], &[1, 2, 3]);
    assert_eq!(
        decode(w, 2),
        Err(CodecError::TooManySymbols { total: 3, cap: 2 })
    );
    let mut w = BitWriter::default();
    table(&mut w, &[0, 2], &[7, 7]);
    assert_eq!(
        decode(w, 1024),
        Err(CodecError::DuplicateSymbol { symbol: 7 })
    );
    let mut w = BitWriter::default();
    table(&mut w, &[3], &[1, 2, 3]);
    assert_eq!(
        decode(w, 1024),
        Err(CodecError::OverSubscribed { length: 1 })
    );

    // Streams of whole words, so the tail branch never wraps `rb` (a wrapped
    // `rb` keeps the window full of zeros forever, as in the client). Eight
    // bytes end two bits into the counts: the table finds an empty window.
    let mut w = BitWriter::default();
    w.put(0, 40);
    w.align();
    w.put(0, 8);
    w.put(0, 16);
    let mut heights = vec![0.0; BLOCK_CELLS];
    assert_eq!(
        decode_heights(&w.finish(), &mut heights, 1024),
        Err(CodecError::TableAtEnd)
    );
    // Twelve bytes: an empty table, then the first sub-block runs out.
    let mut w = BitWriter::default();
    w.put(0, 40);
    w.align();
    w.put(0, 8);
    w.put(0, 18);
    w.put(0, 30);
    assert_eq!(
        decode_heights(&w.finish(), &mut heights, 1024),
        Err(CodecError::EndedInBlock)
    );
}

/// **A long code past the table is refused**, where the client reads past
/// its symbol array. The total is the client's wrapping `u32` sum, so counts
/// of `2^31 - 1`, `2^31 - 1` and 3 at lengths 9–11 total **1**: one symbol is
/// listed, and the 9-bit code `1` resolves at length 9 to index 1. The
/// length-9 count also costs no per-code loop. Fails on returning whatever
/// follows the list, or summing counts in 64 bits.
#[test]
fn a_symbol_index_past_the_table_is_refused() {
    let mut w = BitWriter::default();
    w.put(0, 40);
    w.align();
    w.put(30, 8); // count width 31
    for l in 1..=18 {
        let count = match l {
            9 | 10 => 0x7FFF_FFFF,
            11 => 3,
            _ => 0,
        };
        w.put(count, 31);
    }
    w.put(5, 10);
    w.put(0, 1); // DC
    w.put(1, 9);
    w.put(0, 64);
    let mut heights = vec![0.0; BLOCK_CELLS];
    assert_eq!(
        decode_heights(&w.finish(), &mut heights, 1024),
        Err(CodecError::SymbolIndex { index: 1, total: 1 })
    );
}

/// **Tags 4 and 5's packed table**: `n` and `bits`, `n` values, and the
/// client's advance `(bits * n + 18) >> 3`; `n == 0` writes nothing;
/// `bits == 0` with `n > 0` is fatal in the client; the size check uses the
/// same expression. Fails on an advance from the reader's own position, or a
/// size check of `n` bytes.
#[test]
fn packed_tables_read_as_the_client_reads_them() {
    let mut w = BitWriter::default();
    w.put(3, 8);
    w.put(5, 3);
    for v in [31, 0, 17] {
        w.put(v, 5);
    }
    w.put(0xFF, 8); // the next record's tag, not the table's
    let stream = w.finish();
    assert_eq!(
        read_packed_table(&stream),
        Ok(PackedTable::Values {
            values: vec![31, 0, 17],
            advance: (5 * 3 + 18) >> 3,
        })
    );
    assert_eq!(read_packed_table(&stream[..3]), Err(PackedError::Truncated));
    assert_eq!(read_packed_table(&[0]), Ok(PackedTable::Empty));
    assert_eq!(read_packed_table(&[]), Err(PackedError::Truncated));
    let mut w = BitWriter::default();
    w.put(2, 8);
    w.put(0, 3);
    w.put(0, 16);
    assert_eq!(read_packed_table(&w.finish()), Err(PackedError::ZeroWidth));
}
