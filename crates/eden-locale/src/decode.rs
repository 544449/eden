//! Turning one record's payload into UTF-16 code units.
//!
//! Two codecs share one record shape, selected by a three-clause test:
//!
//! ```text
//! baseChar == 0 && bitsPerChar == 0x10 && !(payloadLen & 1)   -> raw UTF-16
//! otherwise                                                   -> bit-unpack
//! ```
//!
//! Three retail language-0 records have `bitsPerChar == 16` with
//! `baseChar != 0` and take the bit-unpack path; dropping either of the other
//! two clauses mis-decodes them.
//!
//! The 32-entry character table and the LSB-first reservoir loop below are
//! cross-checked against `Py4GW Reforged` `string_table.py` `_CHAR_TUPLE`.
//! Source: that file (nothing taken).
//!
//! # What this module does not do
//!
//! **It does not decrypt.** A record whose *coded string* carried a non-zero
//! 64-bit security field is RC4 ciphertext, and
//! the key travels in the coded string rather than in the archive, so it is
//! not available to a `&[u8]`-in parser. Feeding ciphertext to the bit
//! unpacker produces plausible-looking garbage. See
//! [`crate::TextTable::template`] for what a caller can and cannot conclude.

/// The 32 code units a bit-packed symbol below `0x20` decodes to.
///
/// Index 0 is the terminator and is never emitted — a symbol of `0` ends the
/// string. The remaining 31 are the characters a template needs that fall
/// outside a language's contiguous `baseChar` alphabet: the digits `0`–`6`,
/// the letters `s t r n u m` (so `%str1%` and `%num1%` cost six symbols, not
/// six alphabet entries), the bracket and quote pairs, and the common
/// punctuation.
pub const CHAR_TABLE: [u16; 32] = code_units([
    '\0', '0', '1', '2', '3', '4', '5', '6', //
    's', 't', 'r', 'n', 'u', 'm', //
    '(', ')', '[', ']', '<', '>', //
    '%', '#', '/', ':', '-', '\'', '"', ' ', ',', '.', '!', '\n',
]);

/// `chars` as UTF-16 code units (each is ASCII, one unit).
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "a const loop over 32 ASCII chars"
)]
const fn code_units(chars: [char; 32]) -> [u16; 32] {
    let mut out = [0u16; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = chars[i] as u16;
        i += 1;
    }
    out
}

/// Lowest symbol value that indexes the `baseChar` alphabet rather than
/// [`CHAR_TABLE`].
const ALPHABET_FIRST: u16 = 0x20;

/// Upper bound on the code units a payload of `payload_len` bytes can decode
/// to at `bits_per_char` bits per symbol.
///
/// This is the **decoded** bound, not the on-disk one, and the two differ. The
/// retail worst case is a 3,456-byte record decoding to 1,725 code units; the
/// bound below is 16x the input and is reachable, not theoretical — see
/// [`crate::Template::decode`].
///
/// `bits_per_char` must be non-zero, which the record walk guarantees
/// ([`crate::TextTableError::BitsPerCharZero`]); zero yields `0` here rather
/// than dividing.
pub(crate) fn max_decoded_units(payload_len: usize, bits_per_char: u8) -> usize {
    // Truncating division is the intended semantics: a partial trailing group
    // holds fewer than `bits_per_char` bits and decodes to nothing.
    // `checked_div` rather than `/` so `bits_per_char == 0` is answered here
    // instead of trapping, without an `unwrap` on a production path.
    payload_len
        .saturating_mul(8)
        .checked_div(usize::from(bits_per_char))
        .unwrap_or(0)
}

/// The raw-UTF-16 path: the payload **is** the text, little-endian.
///
/// An embedded NUL ends the text. That is unobservable in retail: **none of
/// the 26,912 non-absent raw-UTF-16 records in language 0 contains a NUL unit
/// at all**.
///
/// The caller has already established `payload.len()` is even.
pub(crate) fn decode_raw_utf16(payload: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(payload.len().saturating_div(2));
    for pair in payload.as_chunks::<2>().0 {
        // `chunks_exact(2)` yields exactly 2 bytes, so this array is total.
        let unit = pair
            .first_chunk::<2>()
            .map_or(0, |bytes| u16::from_le_bytes(*bytes));
        if unit == 0 {
            break;
        }
        out.push(unit);
    }
    out
}

/// The bit-unpack path: an LSB-first reservoir emitting `bits_per_char` bits
/// per symbol.
///
/// `acc |= byte << have`, take the low `bits_per_char` bits, shift down
/// (`Py4GW`'s shape too). At most [`max_decoded_units`] symbols are
/// read; a symbol of `0` ends the string early and the rest of the payload is
/// not examined, which is why retail ciphertext (uniform over `1 <<
/// bits_per_char` values) decodes to a short run of noise rather than to a
/// full-length one.
///
/// The caller has already established `1 <= bits_per_char <= 16`.
pub(crate) fn unpack(payload: &[u8], base_char: u16, bits_per_char: u8) -> Vec<u16> {
    let bits = u32::from(bits_per_char);
    // `bits <= 16`, so neither shift is a wrap in practice; `wrapping_shl`
    // states that without an `unwrap` on a production path.
    let mask = 1u32.wrapping_shl(bits).wrapping_sub(1);

    // Deliberately not pre-sized. `max_decoded_units` is 16x the payload at
    // `bits_per_char == 1`, so reserving it up front would allocate 1 MiB for
    // a three-character string; the geometric growth below is bounded by the
    // same figure and pays it only when the string is actually that long.
    let mut out = Vec::new();
    let mut bytes = payload.iter().copied();
    let mut acc = 0u32;
    let mut have = 0u32;

    for _ in 0..max_decoded_units(payload.len(), bits_per_char) {
        while have < bits {
            let Some(byte) = bytes.next() else {
                break;
            };
            // `have < bits <= 16` here, so the shift is at most 15.
            acc |= u32::from(byte).wrapping_shl(have);
            have = have.saturating_add(8);
        }
        let symbol = low_bits(acc, mask);
        acc = acc.wrapping_shr(bits);
        have = have.saturating_sub(bits);

        if symbol == 0 {
            break;
        }
        out.push(map_symbol(symbol, base_char));
    }
    out
}

/// `acc & mask` narrowed to the symbol width.
#[expect(
    clippy::cast_possible_truncation,
    reason = "mask is (1 << bits_per_char) - 1 with bits_per_char <= 16, so the \
              masked value is at most 0xFFFF"
)]
fn low_bits(acc: u32, mask: u32) -> u16 {
    (acc & mask) as u16
}

/// One symbol to one code unit.
///
/// Below `0x20` the symbol indexes [`CHAR_TABLE`]; at or above it the symbol
/// indexes the language's contiguous alphabet, which starts at `base_char`
/// for symbol `0x20`. The result is truncated to 16 bits, so an out-of-range
/// `base_char`/symbol pair wraps rather than trapping: `wrapping_*` does that
/// instead of panicking on a hostile record.
fn map_symbol(symbol: u16, base_char: u16) -> u16 {
    if symbol < ALPHABET_FIRST {
        // In bounds by the test above; `get` keeps it total without indexing.
        CHAR_TABLE.get(usize::from(symbol)).copied().unwrap_or(0)
    } else {
        base_char.wrapping_sub(ALPHABET_FIRST).wrapping_add(symbol)
    }
}
