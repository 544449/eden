//! The constant tables the `Cmp` codec is defined by.
//!
//! Five are built here from closed forms: the length and distance tables are
//! RFC 1951 section 3.2.5's length and distance codes, zero-based, and the
//! delta extra bits continue the same four-codes-a-width ladder. Two pieces
//! stay data: the code-length histogram [`PREFIX_RANGES`] is built from, and
//! the first [`RECORD_HEAD`]`.len()` entries of [`RECORD_CODES`] (the rest is
//! their ascending complement).
//!
//! Source: OpenTyria `code/OpenTyria/FaCompress.c` (Unlicense) for the
//! histogram and the record order.
//!
//! | Table | Indexed by |
//! |---|---|
//! | [`PREFIX_RANGES`] | the bit window, by range |
//! | [`RECORD_CODES`] | `last_index - offset` |
//! | [`DIST_BASE`] | distance symbol |
//! | [`LENGTH_BASE`] | length symbol `- 0x100` |
//! | [`DIST_EXTRA_BITS`] | distance symbol |
//! | [`LENGTH_EXTRA_BITS`] | length symbol `- 0x100` |
//!
//! Eden subtracts and range-checks each symbol, so the alphabet sizes below are
//! load-bearing rather than incidental — see
//! [`crate::CompressError::SymbolOutOfAlphabet`].
//!
//! The distance alphabet is **30 symbols**, RFC 1951's thirty distance codes,
//! not the 32 an extra-bits table run on to the next would suggest.

/// Prefix ranges for the tree-descriptor code.
///
/// Each entry is `(first_encoding, last_index)`. The reader walks the list
/// until `first_encoding <= window`; the index found is `code_len - 3`, and
/// `last_index - ((window - first_encoding) >> (32 - code_len))` indexes
/// [`RECORD_CODES`]. The final entry's `first_encoding` is `0`, so the walk
/// always terminates.
///
/// A canonical code over [`CODE_LENGTH_COUNTS`], shortest codes highest: each
/// entry is the first window of its length and the last record index so far.
pub(crate) const PREFIX_RANGES: [(u32, u32); 14] = prefix_ranges();

/// How many tree-descriptor records have each code length, lengths 3 to 16.
/// Kraft-complete: the code fills the 32-bit window exactly.
const CODE_LENGTH_COUNTS: [u32; 14] = [3, 4, 4, 8, 7, 6, 10, 16, 13, 7, 6, 4, 8, 160];

/// The shortest code length in [`CODE_LENGTH_COUNTS`].
const FIRST_CODE_LENGTH: u32 = 3;

/// Tree-descriptor records.
///
/// A record packs `(run_length << 5) | code_len`: `run_length + 1`
/// consecutive symbols share `code_len`. The ordering is by descending
/// frequency, so common shapes cost the fewest bits: [`RECORD_HEAD`], then
/// every other byte value in ascending order.
pub(crate) const RECORD_CODES: [u8; 256] = record_codes();

/// The records in frequency order, before the ascending tail.
const RECORD_HEAD: [u8; 96] = [
    0x08, 0x09, 0x0A, 0x00, 0x07, 0x0B, 0x0C, 0x06, 0x29, 0x2A, 0xE0, 0x04, 0x05, 0x20, 0x28, 0x2B,
    0x2C, 0x40, 0x4A, 0x03, 0x0D, 0x25, 0x26, 0x27, 0x48, 0x49, 0x24, 0x47, 0x4B, 0x4C, 0x69, 0x6A,
    0x23, 0x46, 0x60, 0x63, 0x67, 0x68, 0x88, 0x89, 0xA0, 0xE8, 0x01, 0x02, 0x2D, 0x43, 0x44, 0x45,
    0x65, 0x66, 0x80, 0x87, 0x8A, 0xA8, 0xA9, 0xC0, 0xC9, 0xE9, 0x0E, 0x4D, 0x64, 0x6B, 0x6C, 0x84,
    0x85, 0x8B, 0xA4, 0xA5, 0xAA, 0xC8, 0xE5, 0x83, 0x86, 0xA6, 0xA7, 0xC7, 0xCA, 0xE7, 0x22, 0x2E,
    0x8C, 0xC4, 0xE4, 0xE6, 0x4E, 0x6D, 0xC6, 0xEC, 0x0F, 0x10, 0x11, 0x8D, 0xAB, 0xAC, 0xCC, 0xEA,
];

/// Match-length bases for symbols `0x100..=0x11C`: RFC 1951 section 3.2.5's
/// length codes 257 to 285, minus 3 (so the last, length 258, is 255).
pub(crate) const LENGTH_BASE: [u8; 29] = length_base();

/// Extra bits read after each length symbol (RFC 1951 section 3.2.5).
pub(crate) const LENGTH_EXTRA_BITS: [u8; 29] = length_extra_bits();

/// Back-reference distance bases: RFC 1951 section 3.2.5's distance codes 0
/// to 29, minus 1. Thirty symbols covering a 32 KiB window:
/// `24576 + (1 << 13) - 1 == 32767`.
pub(crate) const DIST_BASE: [u16; 30] = dist_base();

/// Extra bits read after each distance symbol (RFC 1951 section 3.2.5). Only
/// the first 30 codes have a base, which is what fixes the alphabet size.
pub(crate) const DIST_EXTRA_BITS: [u8; 30] = dist_extra_bits();

/// Extra bits read after each **delta offset** code. Nibble 1
/// only.
///
/// None for the first eight codes, then one more every four. The width is
/// **124**: the ladder ends exactly on `i32::MAX` there — see
/// [`the_delta_ladder_covers_exactly_up_to_i32_max`].
pub(crate) const DELTA_OFFSET_EXTRA_BITS: [u8; 124] = delta_offset_extra_bits();

/// `N` extra-bit widths: none for the first `flat` codes, then one more every
/// `step` codes.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::integer_division,
    reason = "evaluated at build time: an index, overflow or width out of range fails the build"
)]
const fn ladder<const N: usize>(flat: usize, step: usize) -> [u8; N] {
    let mut out = [0u8; N];
    let mut i = flat;
    while i < N {
        out[i] = ((i - flat) / step + 1) as u8;
        i += 1;
    }
    out
}

/// See [`LENGTH_EXTRA_BITS`]: the last code (length 258) takes none.
#[allow(
    clippy::indexing_slicing,
    reason = "a constant index into a 29-entry array"
)]
const fn length_extra_bits() -> [u8; 29] {
    let mut out = ladder::<29>(8, 4);
    out[28] = 0;
    out
}

/// See [`DIST_EXTRA_BITS`].
const fn dist_extra_bits() -> [u8; 30] {
    ladder::<30>(4, 2)
}

/// See [`DELTA_OFFSET_EXTRA_BITS`].
const fn delta_offset_extra_bits() -> [u8; 124] {
    ladder::<124>(8, 4)
}

/// See [`LENGTH_BASE`]: each base is the last plus the last's span.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "evaluated at build time: an index or overflow out of range fails the build"
)]
const fn length_base() -> [u8; 29] {
    let extra = length_extra_bits();
    let mut out = [0u8; 29];
    let mut i = 1;
    while i < 28 {
        out[i] = out[i - 1] + (1u32 << extra[i - 1]) as u8;
        i += 1;
    }
    out[28] = 255;
    out
}

/// See [`DIST_BASE`]: each base is the last plus the last's span.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "evaluated at build time: an index or overflow out of range fails the build"
)]
const fn dist_base() -> [u16; 30] {
    let extra = dist_extra_bits();
    let mut out = [0u16; 30];
    let mut i = 1;
    while i < 30 {
        out[i] = out[i - 1] + (1u32 << extra[i - 1]) as u16;
        i += 1;
    }
    out
}

/// See [`PREFIX_RANGES`]: lengths ascending, each length's codes taking the
/// next `count << (32 - length)` of the window from the top down.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "evaluated at build time: an index or overflow out of range fails the build"
)]
const fn prefix_ranges() -> [(u32, u32); 14] {
    let mut out = [(0u32, 0u32); 14];
    let mut first: u64 = 1 << 32;
    let mut records: u32 = 0;
    let mut k = 0;
    while k < 14 {
        let count = CODE_LENGTH_COUNTS[k];
        let length = FIRST_CODE_LENGTH + k as u32;
        first -= (count as u64) << (32 - length);
        records += count;
        out[k] = (first as u32, records - 1);
        k += 1;
    }
    out
}

/// See [`RECORD_CODES`]: [`RECORD_HEAD`], then the byte values it does not
/// hold, ascending.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "evaluated at build time: an index or overflow out of range fails the build"
)]
const fn record_codes() -> [u8; 256] {
    let mut out = [0u8; 256];
    let mut used = [false; 256];
    let mut i = 0;
    while i < RECORD_HEAD.len() {
        out[i] = RECORD_HEAD[i];
        used[RECORD_HEAD[i] as usize] = true;
        i += 1;
    }
    let mut value = 0;
    while value < 256 {
        if !used[value] {
            out[i] = value as u8;
            i += 1;
        }
        value += 1;
    }
    out
}

/// First delta offset code whose magnitude base is computed rather than read
/// from [`DIST_BASE`]: `((c & 2) + 4) << ((c >> 2) - 2)`.
///
/// That closed form is the same `4<<k` / `6<<k` doubling the table holds below
/// it, continued past the table's end — so the ladder does not step at the
/// seam. The distance-base table runs out here because `c >> 1` would reach 30.
pub(crate) const DELTA_CLOSED_FORM_FIRST_CODE: u32 = 0x3C;

/// First length symbol. Below this a symbol is a literal byte.
pub(crate) const FIRST_LENGTH_SYMBOL: u32 = 0x100;

/// First **delta** length symbol, nibble 1's third region of the tree-1
/// alphabet.
///
/// The two length regions are 29 slots each indexing the *same* two tables:
/// [`LENGTH_BASE`] and [`LENGTH_EXTRA_BITS`], offset by the symbol bias
/// `0x11D`.
pub(crate) const FIRST_DELTA_LENGTH_SYMBOL: u32 = 0x11D;

#[cfg(test)]
mod tests {
    use super::{
        DELTA_OFFSET_EXTRA_BITS, DIST_BASE, DIST_EXTRA_BITS, LENGTH_BASE, LENGTH_EXTRA_BITS,
        PREFIX_RANGES, RECORD_CODES,
    };

    /// FNV-1a, 64-bit, over `bytes`.
    fn fnv1a(bytes: impl IntoIterator<Item = u8>) -> u64 {
        bytes.into_iter().fold(0xCBF2_9CE4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
        })
    }

    /// Each table's bytes (little-endian words) hash to the digest the
    /// decoder was checked against, whether the table is written out or built.
    #[test]
    fn every_table_hashes_to_its_pinned_digest() {
        let digests = [
            (
                "PREFIX_RANGES",
                fnv1a(
                    PREFIX_RANGES
                        .iter()
                        .flat_map(|&(a, b)| a.to_le_bytes().into_iter().chain(b.to_le_bytes())),
                ),
            ),
            ("RECORD_CODES", fnv1a(RECORD_CODES)),
            ("LENGTH_BASE", fnv1a(LENGTH_BASE)),
            ("LENGTH_EXTRA_BITS", fnv1a(LENGTH_EXTRA_BITS)),
            (
                "DIST_BASE",
                fnv1a(DIST_BASE.iter().flat_map(|d| d.to_le_bytes())),
            ),
            ("DIST_EXTRA_BITS", fnv1a(DIST_EXTRA_BITS)),
            ("DELTA_OFFSET_EXTRA_BITS", fnv1a(DELTA_OFFSET_EXTRA_BITS)),
        ];
        let pinned: [u64; 7] = [
            0x56A7_2F9C_827A_A5FD,
            0x31D1_7822_D4FB_C071,
            0x8DBD_4DDF_F1C6_480E,
            0xC2B6_1290_0541_15BB,
            0x6671_89D3_642D_CCCA,
            0x0C3C_BE53_DA13_A727,
            0xE820_17B8_CB3E_2579,
        ];
        for ((name, got), want) in digests.iter().zip(pinned) {
            assert_eq!(*got, want, "{name}: {got:#018x}; all: {digests:#x?}");
        }
    }

    /// The delta ladder tiles `0..=i32::MAX` with no gap, no overlap, and
    /// **nothing left over** — which is what fixes the alphabet at 124 codes.
    ///
    /// This is the "largest valid value" form rather than the "it works" form:
    /// a table one entry short still tiles, and a check that only
    /// asserted contiguity would pass at 120 codes, at 100, and at 60. What it
    /// cannot pass at is any width but 124, because the final code's range must
    /// end exactly on `i32::MAX` — the largest offset a signed cursor
    /// correction can express.
    #[test]
    fn the_delta_ladder_covers_exactly_up_to_i32_max() {
        // Bit 0 of a code is the sign, so magnitudes come in pairs: codes
        // `2k` and `2k + 1` share one base and one width.
        let mut expected_next: u64 = 0;
        for code in 0..u32::try_from(DELTA_OFFSET_EXTRA_BITS.len()).expect("table fits u32") {
            let base = u64::from(delta_base_for_test(code));
            let span = 1u64 << DELTA_OFFSET_EXTRA_BITS[code as usize];
            assert_eq!(
                base & (span - 1),
                0,
                "delta base {base} for code {code} is not aligned to its {span}-wide field"
            );
            if code % 2 == 0 {
                assert_eq!(
                    base, expected_next,
                    "gap or overlap in the delta ladder at code {code}"
                );
                expected_next = base + span;
            }
        }
        assert_eq!(
            expected_next - 1,
            u64::from(i32::MAX.unsigned_abs()),
            "the delta ladder must end exactly on i32::MAX; a different width \
             means the table was read at the wrong length"
        );
    }

    /// The magnitude base, as the client computes it. Duplicated from `delta.rs` on
    /// purpose: a test that called the decoder's own helper would check the table
    /// against itself.
    fn delta_base_for_test(code: u32) -> u32 {
        if code < super::DELTA_CLOSED_FORM_FIRST_CODE {
            u32::from(DIST_BASE[(code >> 1) as usize])
        } else {
            ((code & 2).wrapping_add(4)).wrapping_shl(code.wrapping_shr(2).wrapping_sub(2))
        }
    }

    /// The two length regions of nibble 1's tree-1 alphabet are the same 29
    /// slots, reached through two different symbol bases.
    #[test]
    fn both_length_regions_are_twenty_nine_slots_wide() {
        assert_eq!(
            super::FIRST_DELTA_LENGTH_SYMBOL - super::FIRST_LENGTH_SYMBOL,
            u32::try_from(LENGTH_BASE.len()).expect("table fits u32")
        );
        assert_eq!(LENGTH_BASE.len(), 29);
    }
}
