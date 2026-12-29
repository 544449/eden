//! The send walker: one message appended to a caller-owned buffer.
//!
//! As the client sends: the opcode word is the message's first `u16`, with
//! `0x8000` set when the connection's provenance flag is; it is the only thing
//! appended above the field walk, and the walk starts at the second field
//! (field 0 is the opcode).
//!
//! # Nothing here can be sent yet, and that is a scope statement
//!
//! [`super::table`] holds the **receive** (`StoC`) table. The client's *send*
//! tables are separate ([`super::send_table`]). This encoder takes a descriptor
//! list from its caller rather than looking one up.
//!
//! # The send struct is not the receive struct
//!
//! In the client, every variable-length field is a **pointer** on the send side
//! and an inline fixed reserve on the receive side. Eden sidesteps the split
//! entirely by encoding from slices — [`super::decode::Field`] carries the
//! payload, so there is one shape and no pointer.
//!
//! # Where `0x8000` lives
//!
//! On the opcode word, outbound only, **above** the field walk — the only
//! place in the codec it is touched: the decoder must not mask the inbound
//! opcode; the encoder must apply `0x8000` to the outbound one, and only
//! there. The bit is not part of the opcode's identity.
//!
//! The bit is client→server provenance, **constant for retail**. Eden treats
//! *always masked* as the steady state and takes the flag as a parameter rather
//! than hard-coding it, because "steady state" is a behaviour and not a rule.

use crate::game::decode::Field;
use crate::game::descriptor::{Descriptor, FieldKind};
use crate::game::error::GameEncodeError;

/// The client→server provenance bit, OR-ed into the outbound opcode word.
///
/// See this module's docs. It is never applied on receive.
pub const PROVENANCE_MASK: u16 = 0x8000;

/// Appends the opcode word, with the provenance bit applied iff `provenance`.
///
/// This is the one place `0x8000` is touched, and it is above the field walk
/// exactly as the client's send puts it.
pub fn write_opcode(out: &mut Vec<u8>, opcode: u16, provenance: bool) {
    let word = if provenance {
        opcode | PROVENANCE_MASK
    } else {
        opcode
    };
    out.extend_from_slice(&word.to_le_bytes());
}

/// Encodes one message: the opcode word, then the fields in descriptor order.
///
/// # Errors
///
/// - [`GameEncodeError::StringOverBound`] — the client refuses it too.
/// - [`GameEncodeError::ArrayOverReserve`] — the client refuses it too.
/// - [`GameEncodeError::RepeatOverMax`] — the client refuses it too.
/// - [`GameEncodeError::FieldMismatch`] — the field list does not match the
///   descriptor list, which is the client's definition error.
pub fn encode(
    out: &mut Vec<u8>,
    opcode: u16,
    fields: &[u32],
    values: &[Field<'_>],
    provenance: bool,
) -> Result<(), GameEncodeError> {
    write_opcode(out, opcode, provenance);
    let consumed = write_fields(out, fields, values)?;
    if consumed != values.len() {
        // The client refuses this too, as a message-definition error.
        return Err(GameEncodeError::FieldMismatch {
            index: as_u32(consumed),
            descriptor: 0,
        });
    }
    Ok(())
}

/// Walks a descriptor list against a field list, returning how many fields it
/// consumed.
fn write_fields(
    out: &mut Vec<u8>,
    fields: &[u32],
    values: &[Field<'_>],
) -> Result<usize, GameEncodeError> {
    let mut taken = 0usize;
    let mut index = 0usize;
    while index < fields.len() {
        let raw = *fields.get(index).unwrap_or(&0);
        let descriptor = Descriptor::new(raw);
        let mismatch = GameEncodeError::FieldMismatch {
            index: as_u32(index),
            descriptor: raw,
        };
        let value = *values.get(taken).ok_or(mismatch)?;
        taken = taken.saturating_add(1);

        match (descriptor.kind().ok_or(mismatch)?, value) {
            (FieldKind::Dword, Field::Dword(v)) => out.extend_from_slice(&v.to_le_bytes()),
            (FieldKind::Vec1, Field::Vector(v)) if v.len() == 4 => out.extend_from_slice(v),
            (FieldKind::Vec2, Field::Vector(v)) if v.len() == 8 => out.extend_from_slice(v),
            (FieldKind::Vec3, Field::Vector(v)) if v.len() == 12 => out.extend_from_slice(v),
            (FieldKind::Int, Field::Int(v)) => write_int(out, descriptor, v).ok_or(mismatch)?,
            (FieldKind::Blob, Field::Blob(v))
                if v.len() == usize::try_from(descriptor.param()).unwrap_or(usize::MAX) =>
            {
                // No prefix, in either direction.
                out.extend_from_slice(v);
            }
            (FieldKind::WStr, Field::Text(bytes)) => write_wstr(out, descriptor, bytes)?,
            (FieldKind::ArrayHeader, Field::Array { elements, .. }) => {
                let follows_with_data = fields
                    .get(index.saturating_add(1))
                    .copied()
                    .map(Descriptor::new)
                    .and_then(Descriptor::kind)
                    .is_some_and(|kind| kind == FieldKind::ArrayData);
                if !follows_with_data {
                    return Err(mismatch);
                }
                write_array(out, descriptor, elements)?;
                // The payload descriptor is consumed with its header.
                index = index.saturating_add(1);
            }
            (FieldKind::Repeat, Field::RepeatCount(count)) => {
                if u32::from(count) > descriptor.param() {
                    return Err(GameEncodeError::RepeatOverMax {
                        count: u32::from(count),
                        max: descriptor.param(),
                    });
                }
                out.push(count);
                // The group is the descriptor tail, run exactly `count` times.
                let tail = fields.get(index.saturating_add(1)..).unwrap_or(&[]);
                // The client's rule: at most one repeat group per message.
                // Refusing a nested one is also what keeps this recursion one
                // level deep, so a caller-supplied list cannot make the
                // encoder run `param` to the power of anything.
                if tail
                    .iter()
                    .any(|&raw| Descriptor::new(raw).kind() == Some(FieldKind::Repeat))
                {
                    return Err(mismatch);
                }
                for _ in 0..count {
                    let rest = values.get(taken..).unwrap_or(&[]);
                    taken = taken.saturating_add(write_fields(out, tail, rest)?);
                }
                return Ok(taken);
            }
            _ => return Err(mismatch),
        }
        index = index.saturating_add(1);
    }
    Ok(taken)
}

/// Types `4`/`8`: the slot as `param` little-endian bytes; `None` when the
/// width is not 1, 2 or 4 or the value does not fit it (the decoder refuses
/// the same mismatch, and a cut value would be a different, valid order).
fn write_int(out: &mut Vec<u8>, descriptor: Descriptor, value: u32) -> Option<()> {
    let bytes = value.to_le_bytes();
    let width = usize::try_from(descriptor.param()).ok()?;
    let fits = match width {
        1 => u8::try_from(value).is_ok(),
        2 => u16::try_from(value).is_ok(),
        4 => true,
        _ => false,
    };
    if !fits {
        return None;
    }
    out.extend_from_slice(bytes.get(..width)?);
    Some(())
}

/// Type `7`: the slot string's length in units as a `u16`, then `2 · len` bytes. No NUL is
/// written and none is counted.
fn write_wstr(
    out: &mut Vec<u8>,
    descriptor: Descriptor,
    utf16le: &[u8],
) -> Result<(), GameEncodeError> {
    if !utf16le.len().is_multiple_of(2) {
        // A `wchar_t` payload is whole units by construction; a caller that
        // hands over an odd byte count has a field the client could not have
        // produced.
        return Err(GameEncodeError::StringOverBound {
            units: as_u32(utf16le.len()),
            bound: descriptor.param(),
        });
    }
    let units = u32::try_from(utf16le.len().checked_div(2).unwrap_or(0)).unwrap_or(u32::MAX);
    // The client requires the string shorter than the field's count. Strictly
    // less: the destination reserves its last slot for the NUL.
    if units >= descriptor.param() {
        return Err(GameEncodeError::StringOverBound {
            units,
            bound: descriptor.param(),
        });
    }
    out.extend_from_slice(&u16::try_from(units).unwrap_or(u16::MAX).to_le_bytes());
    out.extend_from_slice(utf16le);
    Ok(())
}

/// Types `0xb` + `6`/`10`: a `u16` element count, then `count << shift` bytes.
fn write_array(
    out: &mut Vec<u8>,
    header: Descriptor,
    elements: &[u8],
) -> Result<(), GameEncodeError> {
    let stride = usize::try_from(header.element_bytes()).unwrap_or(1);
    if stride == 0 || !elements.len().is_multiple_of(stride) {
        return Err(GameEncodeError::ArrayOverReserve {
            count: as_u32(elements.len()),
            reserve: header.param(),
        });
    }
    let count = u32::try_from(elements.len().checked_div(stride).unwrap_or(0)).unwrap_or(u32::MAX);
    // The client requires the struct count within the field's count.
    // Less-or-equal here against strictly-less for a string, and the asymmetry
    // is real rather than a typing slip.
    if count > header.param() {
        return Err(GameEncodeError::ArrayOverReserve {
            count,
            reserve: header.param(),
        });
    }
    out.extend_from_slice(&u16::try_from(count).unwrap_or(u16::MAX).to_le_bytes());
    out.extend_from_slice(elements);
    Ok(())
}

fn as_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::{PROVENANCE_MASK, encode};
    use crate::game::decode::{Field, decode};
    use crate::game::error::GameEncodeError;
    use crate::game::table::RECV_TABLE;
    use eden_core::Cursor;

    /// The strongest single check on a codec: every listed format,
    /// decoded from synthesised bytes and re-encoded, reproduces the bytes.
    ///
    /// The bytes are built by [`synthesise`] straight from the descriptor
    /// list, so the two walkers are checked against the *table*, not against
    /// each other's assumptions. All 482 registered formats round-trip here.
    #[test]
    fn every_listed_format_round_trips_byte_for_byte() {
        let mut checked = 0;
        for format in &RECV_TABLE {
            if !format.is_decodable() {
                continue;
            }
            let wire = synthesise(format.opcode, format.fields());
            let mut cursor = Cursor::new(&wire);
            let message = decode(&mut cursor)
                .unwrap_or_else(|e| panic!("opcode {} failed to decode: {e}", format.opcode));
            assert!(
                cursor.is_empty(),
                "opcode {} left {} bytes",
                format.opcode,
                cursor.remaining()
            );

            let mut again = Vec::new();
            encode(
                &mut again,
                format.opcode,
                format.fields(),
                &message.fields,
                false,
            )
            .unwrap_or_else(|e| panic!("opcode {} failed to encode: {e}", format.opcode));
            assert_eq!(again, wire, "opcode {} did not round-trip", format.opcode);
            checked += 1;
        }
        assert_eq!(checked, 482, "the decodable-format count changed");
    }

    /// `0x8000` is applied to the opcode word and nowhere else, and the
    /// decoder never removes it -- so a masked message does not decode, which
    /// is exactly the client's behaviour.
    #[test]
    fn the_provenance_bit_is_on_the_opcode_word_outbound_only() {
        let mut plain = Vec::new();
        encode(
            &mut plain,
            427,
            RECV_TABLE[427].fields(),
            &[Field::Int(1)],
            false,
        )
        .expect("encodes");
        let mut masked = Vec::new();
        encode(
            &mut masked,
            427,
            RECV_TABLE[427].fields(),
            &[Field::Int(1)],
            true,
        )
        .expect("encodes");

        assert_eq!(&plain[2..], &masked[2..], "only the opcode word differs");
        assert_eq!(u16::from_le_bytes([plain[0], plain[1]]), 427);
        assert_eq!(
            u16::from_le_bytes([masked[0], masked[1]]),
            0x01ABu16 | PROVENANCE_MASK
        );
        assert!(
            decode(&mut Cursor::new(&masked)).is_err(),
            "the receiver looks the id up unmasked"
        );
    }

    /// A value too wide for its 1- or 2-byte `Int` slot is refused, as the
    /// decoder refuses it, never cut to its low bytes (256 sent as 0).
    /// **Fails if** the encoder truncates again.
    #[test]
    fn an_int_too_wide_for_its_slot_is_refused() {
        /// `Int` descriptors of width 1, 2 and 4.
        const INT1: u32 = 0x104;
        const INT2: u32 = 0x204;
        const INT4: u32 = 0x404;
        let one = |field: u32, value: u32| {
            encode(&mut Vec::new(), 1, &[field], &[Field::Int(value)], false)
        };
        let refused = |r| matches!(r, Err(GameEncodeError::FieldMismatch { .. }));
        assert!(refused(one(INT1, 256)), "256 in one byte");
        assert!(refused(one(INT2, 0x1_0002)), "0x10002 in two bytes");
        assert!(one(INT1, 255).is_ok() && one(INT2, 0xFFFF).is_ok());
        assert!(one(INT4, u32::MAX).is_ok());
    }

    #[test]
    fn the_encoder_returns_an_error_where_the_client_refuses() {
        // An array longer than its reserve. 406 is
        // `arr8(1024)`.
        let big = vec![0u8; 1025];
        let mut out = Vec::new();
        let err = encode(
            &mut out,
            406,
            RECV_TABLE[406].fields(),
            &[Field::Array {
                elements: &big,
                element_bytes: 1,
                reserve: 1024,
            }],
            false,
        )
        .expect_err("1025 > 1024");
        assert!(matches!(
            err,
            GameEncodeError::ArrayOverReserve {
                count: 1025,
                reserve: 1024
            }
        ));

        // A string of exactly its bound. 412 is
        // `wstr[122]`.
        let text = vec![0u8; 122 * 2];
        let mut out = Vec::new();
        let err = encode(
            &mut out,
            412,
            RECV_TABLE[412].fields(),
            &[Field::Text(&text)],
            false,
        )
        .expect_err("122 is not < 122");
        assert!(matches!(
            err,
            GameEncodeError::StringOverBound {
                units: 122,
                bound: 122
            }
        ));

        // The client's definition error: the walk ended with fields left
        // over.
        let mut out = Vec::new();
        let err = encode(
            &mut out,
            427,
            RECV_TABLE[427].fields(),
            &[Field::Int(1), Field::Int(2)],
            false,
        )
        .expect_err("one descriptor, two fields");
        assert!(matches!(err, GameEncodeError::FieldMismatch { .. }));
    }

    /// Builds a valid wire message for a descriptor list, choosing a
    /// mid-range value for every variable-length field so the round-trip
    /// exercises a real count rather than zero.
    fn synthesise(opcode: u16, fields: &[u32]) -> Vec<u8> {
        use crate::game::descriptor::{Descriptor, FieldKind};

        let mut out = opcode.to_le_bytes().to_vec();
        let mut index = 0usize;
        let mut group: Option<(usize, u32)> = None;
        loop {
            while index < fields.len() {
                let d = Descriptor::new(fields[index]);
                match d.kind().expect("the table validates") {
                    FieldKind::Dword => out.extend_from_slice(&0xdead_beefu32.to_le_bytes()),
                    FieldKind::Vec1 => out.extend_from_slice(&1f32.to_le_bytes()),
                    FieldKind::Vec2 => {
                        out.extend_from_slice(&1f32.to_le_bytes());
                        out.extend_from_slice(&2f32.to_le_bytes());
                    }
                    FieldKind::Vec3 => {
                        for c in [1f32, 2f32, 3f32] {
                            out.extend_from_slice(&c.to_le_bytes());
                        }
                    }
                    FieldKind::Int => {
                        let width = usize::try_from(d.param()).expect("1, 2 or 4");
                        let value = 0x0102_0304u32.to_le_bytes();
                        out.extend_from_slice(&value[..width]);
                    }
                    FieldKind::Blob => {
                        let n = usize::try_from(d.param()).expect("small");
                        out.extend(std::iter::repeat_n(0x5au8, n));
                    }
                    FieldKind::WStr => {
                        // `units < param`, and one unit exercises the prefix.
                        let units =
                            1u16.min(u16::try_from(d.param().saturating_sub(1)).unwrap_or(0));
                        out.extend_from_slice(&units.to_le_bytes());
                        for _ in 0..units {
                            out.extend_from_slice(&0x0041u16.to_le_bytes());
                        }
                    }
                    FieldKind::ArrayHeader => {
                        let count = d.param().min(3);
                        let stride = d.element_bytes();
                        out.extend_from_slice(
                            &u16::try_from(count).expect("bounded").to_le_bytes(),
                        );
                        let n = usize::try_from(count.saturating_mul(stride)).expect("small");
                        out.extend(std::iter::repeat_n(0x7eu8, n));
                        index = index.saturating_add(1); // the payload
                    }
                    FieldKind::ArrayData => unreachable!("consumed with its header"),
                    FieldKind::Repeat => {
                        let count = d.param().min(2);
                        out.push(u8::try_from(count).expect("bounded"));
                        group = Some((index.saturating_add(1), count));
                        index = fields.len();
                        continue;
                    }
                }
                index = index.saturating_add(1);
            }
            match group {
                Some((start, remaining)) if remaining > 0 => {
                    group = Some((start, remaining.saturating_sub(1)));
                    index = start;
                }
                _ => return out,
            }
        }
    }
}
