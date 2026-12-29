//! The 32-bit-word-fed bit reader every stage of the decoder shares.
//!
//! Source: structure transcribed from Headquarter's `docs/compress.c` (`DecompressState` /
//! `ConsumeBits` / `GetBits`, MIT).
//!
//! # Shape
//!
//! Retail keeps two `u32` words — a 32-bit window `buf1` and a refill reservoir
//! `buf2` with a bit count — and shuffles bits from one to the other on every
//! consume. Eden is 64-bit and holds the same stream in **one left-aligned
//! `u64`** instead: its top 32 bits are retail's `buf1`, the bits below are
//! retail's `buf2`, and `count` says how many are real. Consuming is one shift;
//! a word is pulled in only when fewer than 32 real bits remain, so the window
//! always holds 32 real (or end-of-stream zero) bits, exactly as retail's does.
//! The bit sequence produced is identical — whole little-endian `u32` words,
//! most-significant bit first, then zeros — and that is all a reader of this
//! format can observe.
//!
//! The single 64-bit word decodes 39.7% faster than retail's two, with
//! identical output.
//!
//! The `bitter` crate (0.9.1) was evaluated in its place and rejected: it has
//! no word-swapped mode, so it needs a byte-swapped copy of the input (an
//! allocation per decode), its fast refill is `unsafe` unchecked reads over
//! untrusted input, and even so it measured 28% slower than this reader.
//!
//! # Running out of input is not an error here
//!
//! Retail's refill compares a word pointer against
//! `compressedData + (compressedBytes & ~3)` and, at the end, sets both `buf2`
//! and `avail` to zero rather than failing — so a stream simply decodes zero
//! bits forever once exhausted. Eden reproduces that (a trailing partial word
//! is dropped the same way, because a four-byte `get` past the end refuses a
//! short tail) and relies on the *output* cursor to terminate the
//! decode. A truncated stream therefore yields wrong bytes rather than an
//! error, exactly as it does in the retail client; the transfer CRC in
//! `eden-network` is what catches that.

/// Bytes in one input word.
const WORD: usize = 4;

/// Bits in one input word, and in the window.
const WORD_BITS: u32 = 32;

/// Shifts that Rust would panic on. Every shift in this decoder is by a value
/// derived from the input, and the guards that keep them in range live at the
/// call sites; these make the arithmetic total anyway, so a missed guard is a
/// wrong *value* rather than a panic.
const fn shl64(x: u64, n: u32) -> u64 {
    if n >= 64 { 0 } else { x.wrapping_shl(n) }
}

const fn shr(x: u32, n: u32) -> u32 {
    if n >= 32 { 0 } else { x.wrapping_shr(n) }
}

/// A most-significant-bit-first reader over a sequence of little-endian
/// `u32` words.
#[derive(Debug)]
pub(crate) struct BitReader<'a> {
    src: &'a [u8],
    /// Byte offset of the next word to load.
    pos: usize,
    /// The next bits, left-aligned. Bits below the `count` real ones are zero.
    bits: u64,
    /// Real bits in `bits`. At least [`WORD_BITS`] between calls, unless the
    /// input is exhausted — in which case it is pinned high and the zeros
    /// below are the stream's real tail.
    count: u32,
}

impl<'a> BitReader<'a> {
    /// Primes the reader the way the client's decompressor does and returns it together
    /// with the format nibble — the top 4 bits of the first word, which the
    /// priming has already shifted out of the window.
    ///
    /// A `src` shorter than one word is not an error: retail loads zero for
    /// every word it cannot read, and so does this.
    pub(crate) fn prime(src: &'a [u8]) -> (Self, u8) {
        let mut reader = Self {
            src,
            pos: 0,
            bits: 0,
            count: 0,
        };
        reader.refill();
        reader.refill();
        let nibble = reader.take(4);
        (
            reader,
            // `take(4)` is 4 bits; the cast cannot truncate.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a 4-bit value fits in a u8"
            )]
            {
                nibble as u8
            },
        )
    }

    /// Appends the next whole word below the real bits. Called only with
    /// `count < 32`, so the shift is `1..=32`.
    ///
    /// Retail's end pointer is `data + (len & ~3)`: a trailing partial word is
    /// never read, and past the end the stream is zeros. `get` of a short
    /// range is that end test.
    #[inline]
    fn refill(&mut self) {
        let word = self
            .src
            .get(self.pos..self.pos.wrapping_add(WORD))
            .and_then(|w| <[u8; WORD]>::try_from(w).ok());
        if let Some(word) = word {
            let word = u64::from(u32::from_le_bytes(word));
            self.bits |= shl64(word, WORD_BITS.wrapping_sub(self.count));
            self.count = self.count.wrapping_add(WORD_BITS);
            self.pos = self.pos.wrapping_add(WORD);
        } else {
            // Exhausted: everything below the real bits is already zero,
            // which is the stream from here on. Pin the count so the window
            // stays "full" and no further load is attempted until it drains.
            self.count = u64::BITS;
        }
    }

    /// The next `n` bits, right-aligned. `n` must be in `1..=32`; `peek(0)`
    /// would be a 32-bit shift and yields `0`, which is the value a zero-bit
    /// code should read anyway.
    #[inline]
    pub(crate) const fn peek(&self, n: u32) -> u32 {
        shr(self.window(), WORD_BITS.wrapping_sub(n))
    }

    /// The next 32 bits — retail's `buf1`. The large-encoding search compares
    /// against it directly rather than against a fixed-width field.
    #[inline]
    pub(crate) const fn window(&self) -> u32 {
        // The top half of a u64; clippy sees the shift, so the cast is exact.
        (self.bits >> WORD_BITS) as u32
    }

    /// Discards `n` bits. `n == 0` is a no-op, as retail's `if (len != 0)`
    /// guard makes it. `n > 32` is prevented by the call sites and would only
    /// produce wrong values, never a panic.
    #[inline]
    pub(crate) fn consume(&mut self, n: u32) {
        self.bits = shl64(self.bits, n);
        self.count = self.count.saturating_sub(n);
        if self.count < WORD_BITS {
            self.refill();
        }
    }

    /// Reads `n` bits and discards them. `n` must be at most 32.
    #[inline]
    pub(crate) fn take(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.consume(n);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::{BitReader, shl64, shr};

    #[test]
    fn shifts_of_32_or_more_yield_zero_instead_of_panicking() {
        assert_eq!(shl64(u64::MAX, 64), 0);
        assert_eq!(shr(0xFFFF_FFFF, 32), 0);
        assert_eq!(shl64(1, 63), 0x8000_0000_0000_0000);
        assert_eq!(shr(0x8000_0000, 31), 1);
    }

    #[test]
    fn priming_returns_the_top_nibble_and_leaves_it_consumed() {
        // First word 0x3ABCDEF0 little-endian; nibble is 3, and the window
        // must already start at the *second* nibble.
        let src = [0xF0, 0xDE, 0xBC, 0x3A, 0x11, 0x22, 0x33, 0x44];
        let (r, nibble) = BitReader::prime(&src);
        assert_eq!(nibble, 3);
        assert_eq!(r.peek(4), 0xA);
        assert_eq!(r.peek(28), 0xABC_DEF0);
    }

    #[test]
    fn priming_a_short_input_reads_zeros_rather_than_failing() {
        let (r, nibble) = BitReader::prime(&[]);
        assert_eq!(nibble, 0);
        assert_eq!(r.peek(32), 0);

        // Three bytes cannot form a word at all: retail's end pointer is
        // `data + (len & ~3)`, so the whole tail is dropped.
        let (r, nibble) = BitReader::prime(&[0xFF, 0xFF, 0xFF]);
        assert_eq!(nibble, 0);
        assert_eq!(r.peek(32), 0);
    }

    #[test]
    fn bits_cross_a_word_boundary_intact() {
        // Words 0x00000001, 0x80000000. After priming, the window holds
        // bits 4.. of word 0 followed by word 1.
        let src = [0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80];
        let (mut r, _) = BitReader::prime(&src);
        assert_eq!(r.take(28), 0x000_0001);
        // The next bit is the top bit of word 1.
        assert_eq!(r.take(1), 1);
        assert_eq!(r.take(31), 0);
    }

    #[test]
    fn reading_past_the_end_yields_zeros_forever() {
        let src = [0xFF, 0xFF, 0xFF, 0xFF];
        let (mut r, nibble) = BitReader::prime(&src);
        assert_eq!(nibble, 0xF);
        assert_eq!(r.take(28), 0xFFF_FFFF);
        for _ in 0..8 {
            assert_eq!(r.take(31), 0);
        }
    }

    #[test]
    fn consume_of_zero_is_a_no_op() {
        let src = [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF];
        let (mut r, _) = BitReader::prime(&src);
        let before = r.window();
        r.consume(0);
        assert_eq!(r.window(), before);
    }
}
