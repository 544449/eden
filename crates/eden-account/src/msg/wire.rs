//! The descriptor grammar, reduced to the seven readers and writers this
//! channel actually needs.
//!
//! The grammar is the client's; Headquarter's independently-derived codec
//! agrees on the wire-level claims. The auth channel and the game channel share
//! it.
//!
//! # The message, in one screen
//!
//! ```text
//! u16 opcode_le                 // (0x8000 | id) outbound when the provenance
//!                               // bit is set; bare id inbound, always
//! <fields, descriptor order, byte-aligned, little-endian, no padding>
//! ```
//!
//! **No length prefix, no delimiter, no per-message header, no batching
//! envelope.** Message extent is implied entirely by the descriptor list
//! registered for the opcode just read. That single property is what makes
//! [`crate::msg::atoc`] decode *all 32* registered opcodes — see that module's "Why
//! all 32".
//!
//! # The type → wire table, restricted to this channel
//!
//! | Client notation | Descriptor | Wire | Unpacked | Reader |
//! |---|---|---|---|---|
//! | `u32` | type 4, `param` 4 | 4 B LE | 4 B | `Cursor::u32_le` |
//! | `u16` | type 4, `param` 2 | **2 B** LE | 4 B, zero-extended | `read_u16_slot` |
//! | `u8` | type 4, `param` 1 | **1 B** | 4 B, zero-extended | `read_u8_slot` |
//! | `u64` | type 2 (2 dwords) | 8 B LE | 8 B | `Cursor::u64_le` |
//! | `blob(n)` | type 5, `param` n | n B, **no prefix** | n B inline | `read_guid`, `read_net_address` |
//! | `wstr[p]` | type 7, `param` p | `u16 units`, `units < p`, then `2·units` B, **no NUL** | `2p` B inline | `read_units`, `read_wstr` |
//! | `arr(n)` | type `0xb` + `6` | `u16 count`, `count <= n`, then `count` B | `4 + n` B, **padded** | `read_array` |
//! | `rep(m)` | type `0xc` | `u8 count`, `count <= m`, then the group `count` times | `4 + count·group`, **not** padded | `read_repeat_count` |
//!
//! Two traps:
//!
//! 1. **A narrow int is narrow on the wire and a 4-byte slot in the struct.**
//!    A `u16` field takes two wire bytes and four unpacked ones.
//! 2. **`units < param` for strings, `count <= param` for arrays and
//!    repeats.** Strictly-less for one and less-or-equal for the other, and
//!    the asymmetry is real: the string's destination is `wchar_t[param]` with
//!    the NUL written by the client, so the last slot is spoken for.
//!
//! # `shift` is not modelled, deliberately
//!
//! `shift` is unused for every type this channel carries. Every array on this
//! channel declares `shift = 0`, so `count << shift == count` and the count is
//! a **byte** count. Nothing here reads or writes a shift.

use eden_core::Cursor;

use crate::msg::error::{AtoCError, CtoAError};
use crate::msg::types::{Guid, NetAddress};

/// The client→server provenance bit, OR-ed into the outbound opcode word.
///
/// The client appends the opcode word as a bare 2-byte word **before** the
/// descriptor walk begins. The bit is not part of the opcode's identity.
///
/// The decoder never masks: an inbound id with bit 15 set is `>= 0x8000`, far
/// past any table's count, so the client's lookup fails and the connection is
/// torn down. [`crate::msg::atoc`] reproduces that as
/// [`AtoCError::UnregisteredOpcode`].
pub const PROVENANCE_MASK: u16 = 0x8000;

/// Saturating cast for the offsets carried in [`AtoCError`].
///
/// The largest message this channel admits is 4,108 unpacked bytes,
/// so saturation is a defensive bound rather
/// than a reachable path.
pub(crate) fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------------------
// Readers
// ---------------------------------------------------------------------------

/// Reads a `type 4, param 2` field: two wire bytes into a four-byte slot.
///
/// Returned as `u32` rather than `u16` because that is what the slot holds:
/// a narrow int **zero-extends**. Nothing on this channel sign-extends.
///
/// # Errors
///
/// [`AtoCError::Cursor`] if fewer than two bytes remain.
pub(crate) fn read_u16_slot(cur: &mut Cursor<'_>) -> Result<u32, AtoCError> {
    Ok(u32::from(cur.u16_le()?))
}

/// Reads a `type 4, param 1` field: one wire byte into a four-byte slot.
///
/// # Errors
///
/// [`AtoCError::Cursor`] if no byte remains.
pub(crate) fn read_u8_slot(cur: &mut Cursor<'_>) -> Result<u32, AtoCError> {
    Ok(u32::from(cur.u8()?))
}

/// Reads a `blob(16)`: sixteen raw bytes, no prefix.
///
/// # Errors
///
/// [`AtoCError::Cursor`] if fewer than sixteen bytes remain.
pub(crate) fn read_guid(cur: &mut Cursor<'_>) -> Result<Guid, AtoCError> {
    Ok(Guid::new(cur.array::<{ Guid::LEN }>()?))
}

/// Reads a `blob(24)` as a [`NetAddress`].
///
/// The trailing sixteen bytes are consumed and discarded; see
/// [`NetAddress`]'s docs for why the port is big-endian and the address is
/// not byte-swapped.
///
/// # Errors
///
/// [`AtoCError::Cursor`] if fewer than 24 bytes remain.
pub(crate) fn read_net_address(cur: &mut Cursor<'_>) -> Result<NetAddress, AtoCError> {
    let family = cur.u16_le()?;
    // `ntohs`, as the client does.
    let port = u16::from_be_bytes(cur.array::<2>()?);
    // `sin_addr` is network order by definition and `Ipv4Addr::from` reads
    // its argument in that order, so this is the identity on these four
    // bytes. Swapping them would print the quad backwards.
    let addr = std::net::Ipv4Addr::from(cur.array::<4>()?);
    // Padding to the 24-byte field. Skipped, not checked.
    cur.skip(16)?;
    Ok(NetAddress { family, port, addr })
}

/// Reads a `wstr[bound]`: a `u16` unit count, then that many UTF-16LE code
/// units, with no NUL on the wire and none counted in the prefix.
///
/// The units come back as they are, a lone surrogate too: the client copies
/// raw `wchar_t` and never validates, and another player writes some of
/// these strings.
///
/// `bound` is the descriptor's `param`, and the client's test is
/// `units < param` — checked here **before any payload byte is read**, which
/// is where the client checks it and the only reason a hostile count cannot
/// reach the destination.
///
/// # Allocation
///
/// One `Vec` of at most `2 · (bound − 1)` bytes. The largest `wstr` on this
/// channel is `AtoC 4 StringResponse`'s `wstr[2048]`, so the ceiling for the
/// whole channel is 4 KiB and every other message is far under it.
///
/// # Errors
///
/// - [`AtoCError::StringOverBound`] if `units >= bound`.
/// - [`AtoCError::Cursor`] if the prefix or the payload is truncated.
pub(crate) fn read_units(cur: &mut Cursor<'_>, bound: usize) -> Result<Vec<u16>, AtoCError> {
    let at = to_u32(cur.position());
    let units = usize::from(cur.u16_le()?);
    if units >= bound {
        return Err(AtoCError::StringOverBound {
            at,
            units: to_u32(units),
            bound: to_u32(bound),
        });
    }
    // The allocation guard, before the borrow that sizes the copy. Two
    // bytes per unit; `bounded_count` refuses the multiplication overflowing
    // as well as the product exceeding what the buffer holds.
    let units = cur.bounded_count(units, 2)?;
    // Exact, not merely safe: `bounded_count` has just proved `units * 2`
    // fits in the remaining buffer, so the saturation cannot engage. It is
    // written this way because the workspace denies bare integer arithmetic
    // in parsers, and an `unwrap` here would be worse.
    let bytes = cur.take(units.saturating_mul(2))?;
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect())
}

/// [`read_units`] as a `String`, for a character name that has to round-trip
/// back to the server.
///
/// # Errors
///
/// As [`read_units`], and [`AtoCError::BadUtf16`] on an unpaired surrogate —
/// a deliberate divergence from the client, which does not look.
pub(crate) fn read_wstr(cur: &mut Cursor<'_>, bound: usize) -> Result<String, AtoCError> {
    let at = to_u32(cur.position());
    String::from_utf16(&read_units(cur, bound)?).map_err(|_| AtoCError::BadUtf16 { at })
}

/// Reads an `arr(reserve)`: a `u16` count of **bytes**, then that many bytes.
///
/// Borrowed, not copied: these are the on-disk — here, on-the-wire — bytes at
/// their on-the-wire stride, and nothing about decoding them transforms
/// anything. That is what keeps `AtoC 22`'s 2 KiB and `AtoC 23`'s 4 KiB
/// payloads allocation-free.
///
/// **The count is a byte count and the reserve is a byte reserve**, because
/// every array on this channel declares `shift = 0`. The unpacked struct pads
/// the destination out to the full `reserve`; the wire carries only `count`.
/// Hence two separately named quantities here.
///
/// # Errors
///
/// - [`AtoCError::CountOverReserve`] if `count > reserve`, checked before any
///   payload byte is read.
/// - [`AtoCError::Cursor`] if the prefix or the payload is truncated.
pub(crate) fn read_array<'a>(cur: &mut Cursor<'a>, reserve: usize) -> Result<&'a [u8], AtoCError> {
    let at = to_u32(cur.position());
    let count = usize::from(cur.u16_le()?);
    if count > reserve {
        return Err(AtoCError::CountOverReserve {
            at,
            count: to_u32(count),
            reserve: to_u32(reserve),
        });
    }
    // Nothing is allocated from `count` here -- the payload is borrowed --
    // but the guard is still the right shape: it refuses a count the buffer
    // cannot back before `take` is asked for it, so the failure is
    // `CountOverReserve`-adjacent rather than an opaque truncation.
    let count = cur.bounded_count(count, 1)?;
    Ok(cur.take(count)?)
}

/// Reads a `rep(max)` group's leading `u8` count.
///
/// The repeat group is the only variable-footprint construct in the grammar:
/// it covers *every remaining descriptor*, runs exactly `count` times, and is
/// **not** padded to its maximum. At most one per message.
///
/// # Errors
///
/// - [`AtoCError::RepeatOverMax`] if `count > max`.
/// - [`AtoCError::Cursor`] if no byte remains.
pub(crate) fn read_repeat_count(cur: &mut Cursor<'_>, max: usize) -> Result<usize, AtoCError> {
    let at = to_u32(cur.position());
    let count = usize::from(cur.u8()?);
    if count > max {
        return Err(AtoCError::RepeatOverMax {
            at,
            count: to_u32(count),
            max: to_u32(max),
        });
    }
    Ok(count)
}

// ---------------------------------------------------------------------------
// Writers
// ---------------------------------------------------------------------------

/// Appends the opcode word, with the provenance bit applied iff `provenance`.
///
/// This is the one place `0x8000` is touched, and it is above the field walk
/// exactly as the client's send puts it.
pub(crate) fn write_opcode(out: &mut Vec<u8>, opcode: u16, provenance: bool) {
    let word = if provenance {
        opcode | PROVENANCE_MASK
    } else {
        opcode
    };
    out.extend_from_slice(&word.to_le_bytes());
}

/// Appends a `type 4, param 4` field.
pub(crate) fn write_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Appends a `blob(16)`: sixteen raw bytes, no prefix.
pub(crate) fn write_guid(out: &mut Vec<u8>, guid: &Guid) {
    out.extend_from_slice(guid.as_bytes());
}

/// Appends a `wstr[bound]`: a `u16` unit count, then the UTF-16LE units.
///
/// No NUL is written and none is counted, as the client does.
///
/// # Errors
///
/// [`CtoAError::StringOverBound`] if the string is not strictly shorter than
/// `bound` in UTF-16 code units — the client's bound.
pub(crate) fn write_wstr(out: &mut Vec<u8>, value: &str, bound: usize) -> Result<(), CtoAError> {
    let units = value.encode_utf16().count();
    if units >= bound {
        return Err(CtoAError::StringOverBound {
            units: to_u32(units),
            bound: to_u32(bound),
        });
    }
    // `units < bound <= u16::MAX` on every descriptor this channel declares,
    // so the cast cannot truncate; it is still written fallibly because the
    // bound is data and the guarantee should not rest on reading the table.
    out.extend_from_slice(&u16::try_from(units).unwrap_or(u16::MAX).to_le_bytes());
    for unit in value.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(())
}

/// Appends an `arr(reserve)`: a `u16` byte count, then the bytes.
///
/// # Errors
///
/// [`CtoAError::ArrayOverReserve`] if the slice is longer than `reserve` —
/// the client's bound.
pub(crate) fn write_array(
    out: &mut Vec<u8>,
    value: &[u8],
    reserve: usize,
) -> Result<(), CtoAError> {
    let len = value.len();
    if len > reserve {
        return Err(CtoAError::ArrayOverReserve {
            len: to_u32(len),
            reserve: to_u32(reserve),
        });
    }
    out.extend_from_slice(&u16::try_from(len).unwrap_or(u16::MAX).to_le_bytes());
    out.extend_from_slice(value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{read_array, read_units, read_wstr, write_array, write_wstr};
    use crate::msg::error::{AtoCError, CtoAError};
    use eden_core::{Cursor, CursorErrorKind};

    fn wstr_bytes(s: &str) -> Vec<u8> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut out = u16::try_from(units.len()).unwrap().to_le_bytes().to_vec();
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out
    }

    #[test]
    fn a_string_of_exactly_the_bound_is_rejected() {
        // `units < param`, not `<=`. A 20-unit name in a wstr[20] is the
        // off-by-one this test exists to pin.
        let bytes = wstr_bytes("aaaaaaaaaaaaaaaaaaaa");
        assert_eq!(
            read_wstr(&mut Cursor::new(&bytes), 20).unwrap_err(),
            AtoCError::StringOverBound {
                at: 0,
                units: 20,
                bound: 20
            }
        );
        // 19 is fine.
        let bytes = wstr_bytes("aaaaaaaaaaaaaaaaaaa");
        assert_eq!(read_wstr(&mut Cursor::new(&bytes), 20).unwrap().len(), 19);
    }

    #[test]
    fn an_over_long_count_is_refused_before_a_payload_byte_is_read() {
        // 5000 bytes claimed against a 64-byte reserve, in a 4-byte buffer.
        // The failure must be the reserve bound, not truncation: the client
        // checks the same way, and a truncation error would tell a caller to
        // wait for more bytes that will never help.
        let bytes = [0x88, 0x13, 0x00, 0x00];
        assert_eq!(
            read_array(&mut Cursor::new(&bytes), 64).unwrap_err(),
            AtoCError::CountOverReserve {
                at: 0,
                count: 5000,
                reserve: 64
            }
        );
    }

    #[test]
    fn a_count_within_the_reserve_but_past_the_buffer_is_truncation() {
        // The other side of the same coin: a legal count that the buffer
        // cannot back is "need more bytes", which is what a stream driver
        // must be able to tell apart from the case above.
        let bytes = [0x20, 0x00, 0xaa];
        let err = read_array(&mut Cursor::new(&bytes), 64).unwrap_err();
        assert!(matches!(err, AtoCError::Cursor(_)), "{err:?}");
    }

    #[test]
    fn a_string_prefix_that_outruns_the_buffer_is_truncation_not_a_bound_error() {
        let bytes = [0x05, 0x00, 0x41, 0x00];
        let err = read_wstr(&mut Cursor::new(&bytes), 20).unwrap_err();
        assert!(
            matches!(
                err,
                AtoCError::Cursor(e) if matches!(e.kind, CursorErrorKind::ImplausibleCount { .. })
            ),
            "{err:?}"
        );
    }

    #[test]
    fn an_unpaired_surrogate_is_kept_as_a_unit_and_refused_in_a_name() {
        // 0xD800 with no low surrogate after it. The client copies raw
        // wchar_t and never looks; Eden refuses it only in a character name
        // that has to round-trip back on CtoA 10.
        let bytes = [0x01, 0x00, 0x00, 0xd8];
        assert_eq!(read_units(&mut Cursor::new(&bytes), 20).unwrap(), [0xd800]);
        assert_eq!(
            read_wstr(&mut Cursor::new(&bytes), 20).unwrap_err(),
            AtoCError::BadUtf16 { at: 0 }
        );
    }

    #[test]
    fn an_astral_character_costs_two_units_in_both_directions() {
        let mut out = Vec::new();
        write_wstr(&mut out, "\u{1F600}", 20).unwrap();
        assert_eq!(out, vec![0x02, 0x00, 0x3d, 0xd8, 0x00, 0xde]);
        assert_eq!(read_wstr(&mut Cursor::new(&out), 20).unwrap(), "\u{1F600}");

        // ...and the bound is in units, so ten astral characters do not fit
        // a wstr[20] even though they are ten `char`s.
        let ten: String = core::iter::repeat_n('\u{1F600}', 10).collect();
        assert_eq!(
            write_wstr(&mut Vec::new(), &ten, 20).unwrap_err(),
            CtoAError::StringOverBound {
                units: 20,
                bound: 20
            }
        );
    }

    #[test]
    fn an_empty_string_is_a_bare_zero_prefix_with_no_nul() {
        let mut out = Vec::new();
        write_wstr(&mut out, "", 20).unwrap();
        assert_eq!(out, vec![0x00, 0x00], "no NUL on the wire");
        assert_eq!(read_wstr(&mut Cursor::new(&out), 20).unwrap(), "");
    }

    #[test]
    fn an_array_over_its_reserve_is_refused_on_the_send_side_too() {
        assert_eq!(
            write_array(&mut Vec::new(), &[0u8; 65], 64).unwrap_err(),
            CtoAError::ArrayOverReserve {
                len: 65,
                reserve: 64
            }
        );
    }
}
