//! The receive walker: one message out of a buffer of decrypted plaintext.
//!
//! This is the client's receive walker, reimplemented over a bounds-checked
//! cursor.
//!
//! # Sans-IO, and deliberately so
//!
//! [`decode`] is a pure function from bytes to a message. It opens no socket,
//! holds no key, and knows nothing about RC4 — which is not a stylistic
//! choice: the game connection's framing sits **inside** the cipher, so a
//! decoder that could find message boundaries in the clear would be decoding
//! something other than this protocol. See [`super`]'s "Where the framing
//! is".
//!
//! # What a message is
//!
//! ```text
//! u16 opcode_le            // bare id inbound, always; never masked here
//! <fields, descriptor order, byte-aligned, little-endian, no padding>
//! ```
//!
//! No length prefix, no delimiter, no per-message header, no batching
//! envelope. Extent is implied entirely by the descriptor list registered for
//! the opcode just read, which is why [`GameDecodeError::UnknownFormat`] is
//! fatal rather than skippable.
//!
//! # Answers to the three parser questions
//!
//! **Minimum valid input:** two bytes — an opcode whose format has no fields.
//! Thirty-eight of the registered opcodes are exactly that,
//! `EnterWorld` (398) among them.
//!
//! **Maximum allocation:** one `Vec<Field>`, whose length is bounded by the
//! *descriptor list*, never by the wire. A message with no repeat group
//! allocates at most `fmt_count - 1` entries (23 is the longest listed
//! list). A repeat group multiplies the tail by its `u8` count, which is
//! checked against the descriptor's `param` **before the group is walked**;
//! the worst case in [`super::table`] is opcode 26, at `1 + 64` entries.
//! **Nothing here reserves capacity from a wire-supplied count**, and array
//! and blob payloads are borrowed rather than copied, so a 1 KiB
//! `ManifestChunk` allocates one `Vec` of two entries.
//!
//! **Truncation, unknown version, invalid offset:** truncation is
//! [`GameDecodeError::Cursor`], which on a live link means *need more bytes*
//! and not *malformed* — see that variant. There is no version field in the
//! grammar; the build id is asserted in the connect header instead
//! ([`super::connect`]). There are no offsets on the wire to be invalid: every
//! field's extent comes from its descriptor, and the three length prefixes
//! that do exist are bounds-checked before a payload byte is read.

use eden_core::Cursor;

use crate::game::build::ProtocolBuild;
use crate::game::descriptor::{Descriptor, FieldKind};
use crate::game::error::GameDecodeError;
use crate::game::table::{Format, find_recv};

/// One decoded message: its opcode, its table row, and its fields in
/// descriptor order.
#[derive(Clone, Debug)]
pub struct Message<'a> {
    /// The table row, which carries the message name and the wrong
    /// community label where there is one.
    pub format: &'static Format,
    /// Decoded fields, in descriptor order.
    ///
    /// An array contributes **one** [`Field::Array`] for its header/data
    /// descriptor pair, and a repeat group contributes one
    /// [`Field::RepeatCount`] followed by `count` flattened copies of the
    /// group — which is exactly what the client writes into its unpack buffer.
    /// So this is not a one-to-one echo of the descriptor list.
    pub fields: Vec<Field<'a>>,
    /// The bytes the message took on the wire, its opcode included (the live
    /// journal's length; a protocol count, never a payload).
    pub wire_len: usize,
}

impl Message<'_> {
    /// The 16-bit wire opcode.
    #[must_use]
    pub const fn opcode(&self) -> u16 {
        self.format.opcode
    }
}

/// One decoded field.
///
/// Borrowed where the client copies: the client's walker copies array and blob
/// payloads into the unpack buffer byte by byte, and
/// Eden has no reason to. A `ManifestChunk` (406) carries up to
/// 1 KiB per message and there is nothing to transform in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Field<'a> {
    /// Type `0`: one 32-bit slot.
    Dword(u32),
    /// Types `1`/`2`/`3`: one, two or three consecutive 32-bit components.
    ///
    /// **Raw slots, not `f32`.** The *float*
    /// reading is the one Headquarter-only claim about the codec —
    /// "the codec treats them as opaque 4-byte units, so nothing in the format
    /// distinguishes a float from a dword there". A caller with a reason
    /// (opcode 32's base speed reads as 288 units/s) applies `f32::from_bits`;
    /// the codec does not decide it.
    Vector(&'a [u8]),
    /// Types `4`/`8`: `param` wire bytes **zero-extended** into a 32-bit slot.
    Int(u32),
    /// Types `5`/`9`: `param` raw bytes, with no prefix on the wire.
    Blob(&'a [u8]),
    /// Types `0xb` + `6`/`10`: a `u16` element count and that many elements.
    Array {
        /// Elements read from the wire, `count << shift` bytes.
        ///
        /// **The wire carries `count` elements; the client's struct pads the
        /// destination out to `reserve`.** They are two quantities and this
        /// type keeps them apart.
        elements: &'a [u8],
        /// Bytes per element, `1 << shift` from the header descriptor.
        element_bytes: u32,
        /// The destination reserve, in elements.
        reserve: u32,
    },
    /// Type `7`: raw UTF-16LE code units, `2 · units` bytes, **with no NUL**.
    ///
    /// Not a `String`. The game's strings are *encoded strings* — a
    /// separate grammar over UTF-16 code units —
    /// and decoding them is not this layer's business. The client copies raw
    /// `wchar_t` and never validates; so does this. Use [`Field::text`] where
    /// plain text is genuinely what a field holds.
    Text(&'a [u8]),
    /// Type `0xc`: the `u8` count, followed in [`Message::fields`] by `count`
    /// flattened copies of every remaining field.
    RepeatCount(u8),
}

impl<'a> Field<'a> {
    /// The UTF-16LE units of a [`Field::Text`], as `u16`s.
    ///
    /// Returns `None` for every other kind. The units are handed up raw; an
    /// unpaired surrogate is not an error here, because the client does not
    /// look and because an encoded string is not text.
    pub fn text(self) -> Option<impl Iterator<Item = u16> + 'a> {
        match self {
            Self::Text(bytes) => Some(
                bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes),
            ),
            _ => None,
        }
    }
}

/// Decodes one message from the front of `cursor`.
///
/// On success the cursor sits on the first byte of the next message — messages
/// run back to back in one RC4 keystream with nothing between them.
///
/// On [`GameDecodeError::Cursor`] the cursor is left **somewhere inside** the
/// message: `Cursor` is `Clone`, so a stream driver snapshots before calling
/// and restores on that variant. [`super::stream::StreamDecoder`] does exactly
/// that.
///
/// # Errors
///
/// - [`GameDecodeError::Cursor`] — truncated; on a live link, *need more*.
/// - [`GameDecodeError::UnregisteredOpcode`] — the client refuses it too.
/// - [`GameDecodeError::UnknownFormat`] — registered, but not listed.
/// - [`GameDecodeError::CountOverReserve`] / [`GameDecodeError::StringOverBound`]
///   / [`GameDecodeError::RepeatOverMax`] — refused by the client too, each
///   checked before a payload byte is read.
/// - [`GameDecodeError::UnknownFieldType`] / [`GameDecodeError::MalformedFormat`]
///   — only reachable from a caller-supplied descriptor list; every row of
///   [`super::table`] is validated by a test.
pub fn decode<'a>(cursor: &mut Cursor<'a>) -> Result<Message<'a>, GameDecodeError> {
    decode_in(cursor, find_recv)
}

/// [`decode`] under a build's wire numbering ([`super::build`]): the lookup
/// maps the wire opcode to its row, and the [`Message`] carries the
/// **canonical** opcode.
///
/// # Errors
///
/// As [`decode`]; an opcode `build` does not register is `UnregisteredOpcode`
/// with the **wire** number.
pub fn decode_for<'a>(
    build: ProtocolBuild,
    cursor: &mut Cursor<'a>,
) -> Result<Message<'a>, GameDecodeError> {
    decode_in(cursor, |wire| build.recv(wire))
}

/// [`decode`] against a caller's row lookup instead of [`super::table`]'s.
///
/// Every registered row of the generated table is decodable today, so the
/// [`GameDecodeError::UnknownFormat`] arm is reached through a test lookup.
fn decode_in<'a>(
    cursor: &mut Cursor<'a>,
    lookup: impl Fn(u16) -> Option<&'static Format>,
) -> Result<Message<'a>, GameDecodeError> {
    // 16 bits, little-endian, looked up UNMASKED. The
    // `0x8000` provenance bit is applied by the sender above the field walk,
    // and an inbound id carrying it fails this lookup exactly as the client's
    // does. Nothing in this function masks anything.
    let start = cursor.position();
    let opcode = cursor.u16_le()?;
    let format = lookup(opcode).ok_or(GameDecodeError::UnregisteredOpcode { opcode })?;
    if !format.is_decodable() {
        return Err(GameDecodeError::UnknownFormat {
            opcode,
            fmt_count: format.fmt_count(),
        });
    }
    let fields = walk(cursor, format.fields())?;
    Ok(Message {
        format,
        fields,
        wire_len: cursor.position().saturating_sub(start),
    })
}

/// Walks a descriptor list, which is the whole of the receive codec.
///
/// Public so a caller holding a *send*-table format can drive the same walker.
///
/// # Errors
///
/// As [`decode`], minus the two opcode-lookup variants.
pub fn walk<'a>(
    cursor: &mut Cursor<'a>,
    fields: &[u32],
) -> Result<Vec<Field<'a>>, GameDecodeError> {
    // Capacity from the DESCRIPTOR list, never from the wire. A repeat group
    // grows this beyond the reservation, which is the intended trade: the
    // growth is bounded by `count <= param` and `param` is a build constant.
    let mut out: Vec<Field<'a>> = Vec::with_capacity(fields.len());

    // The saved group start and the runs left. The client permits at most one
    // repeat group per message, so one slot is the whole of the state.
    let mut repeat: Option<(usize, u32)> = None;

    let mut index = 0usize;
    loop {
        while index < fields.len() {
            let raw = *fields.get(index).unwrap_or(&0);
            let descriptor = Descriptor::new(raw);
            let at = position(cursor);
            let kind = descriptor.kind().ok_or(GameDecodeError::UnknownFieldType {
                index: as_u32(index),
                descriptor: raw,
            })?;

            match kind {
                FieldKind::Dword => out.push(Field::Dword(cursor.u32_le()?)),
                FieldKind::Vec1 => out.push(Field::Vector(cursor.take(4)?)),
                FieldKind::Vec2 => out.push(Field::Vector(cursor.take(8)?)),
                FieldKind::Vec3 => out.push(Field::Vector(cursor.take(12)?)),
                FieldKind::Int => out.push(Field::Int(read_int(cursor, descriptor, index)?)),
                FieldKind::Blob => {
                    // No prefix on the wire and none in the struct: a
                    // `blob(16)` Guid is sixteen raw bytes.
                    let len = usize_of(descriptor.param());
                    out.push(Field::Blob(cursor.take(len)?));
                }
                FieldKind::WStr => out.push(Field::Text(read_wstr(cursor, descriptor, at)?)),
                FieldKind::ArrayHeader => {
                    let (elements, element_bytes, reserve) = read_array(
                        cursor,
                        descriptor,
                        fields.get(index.saturating_add(1)).copied(),
                        index,
                        at,
                    )?;
                    out.push(Field::Array {
                        elements,
                        element_bytes,
                        reserve,
                    });
                    // The payload descriptor is consumed with its header.
                    index = index.saturating_add(1);
                }
                FieldKind::ArrayData => {
                    // Reached without a header: the client does not accept
                    // this.
                    return Err(GameDecodeError::MalformedFormat {
                        index: as_u32(index),
                        descriptor: raw,
                    });
                }
                FieldKind::Repeat => {
                    // The client's rule: at most one repeat group per
                    // message. Checked by scanning the tail rather than by
                    // remembering one was seen, because a `count` of zero
                    // means the tail is never walked and a second repeat
                    // descriptor in it would never be reached -- so the flag
                    // version would accept or reject the same format
                    // depending on a wire byte.
                    let tail = fields.get(index.saturating_add(1)..).unwrap_or(&[]);
                    if repeat.is_some()
                        || tail
                            .iter()
                            .any(|&d| Descriptor::new(d).kind() == Some(FieldKind::Repeat))
                    {
                        return Err(GameDecodeError::MalformedFormat {
                            index: as_u32(index),
                            descriptor: raw,
                        });
                    }
                    let count = cursor.u8()?;
                    if u32::from(count) > descriptor.param() {
                        return Err(GameDecodeError::RepeatOverMax {
                            at,
                            count: u32::from(count),
                            max: descriptor.param(),
                        });
                    }
                    out.push(Field::RepeatCount(count));
                    // The group is the descriptor TAIL and runs exactly
                    // `count` times -- so the walk does NOT fall through into
                    // it here. Falling through would give `count + 1`
                    // iterations and, at `count == param`, an unpacked
                    // footprint one group larger than the maximum
                    // the client's receive registration sized the buffer from. Jumping
                    // to the end of the list hands the tail to the restart
                    // path below, which runs it exactly `count` times and, at
                    // `count == 0`, not at all.
                    repeat = Some((index.saturating_add(1), u32::from(count)));
                    index = fields.len();
                    continue;
                }
            }
            index = index.saturating_add(1);
        }

        // End of the descriptor list. The repeat group covers every remaining
        // descriptor and runs exactly `count` times.
        match repeat {
            Some((start, remaining)) if remaining > 0 => {
                repeat = Some((start, remaining.saturating_sub(1)));
                index = start;
            }
            _ => return Ok(out),
        }
    }
}

/// Types `4`/`8`: `param` wire bytes into a 32-bit slot, zero-extended.
fn read_int(
    cursor: &mut Cursor<'_>,
    descriptor: Descriptor,
    index: usize,
) -> Result<u32, GameDecodeError> {
    // The client enforces this at registration; a caller-supplied
    // list has not been through that, so it is a `Result` here.
    match descriptor.param() {
        1 => Ok(u32::from(cursor.u8()?)),
        2 => Ok(u32::from(cursor.u16_le()?)),
        4 => Ok(cursor.u32_le()?),
        _ => Err(GameDecodeError::MalformedFormat {
            index: as_u32(index),
            descriptor: descriptor.raw(),
        }),
    }
}

/// Type `7`: a `u16` unit count, then `2 · units` bytes.
///
/// The bound is checked **before any payload byte is read**, which is where
/// the client checks it and the only reason a hostile count cannot reach a
/// destination. It is strictly `units < param`: the destination is
/// `wchar_t[param]` and the client writes the NUL itself.
fn read_wstr<'a>(
    cursor: &mut Cursor<'a>,
    descriptor: Descriptor,
    at: u32,
) -> Result<&'a [u8], GameDecodeError> {
    let units = u32::from(cursor.u16_le()?);
    if units >= descriptor.param() {
        return Err(GameDecodeError::StringOverBound {
            at,
            units,
            bound: descriptor.param(),
        });
    }
    // The allocation guard, even though nothing is allocated: `bounded_count`
    // refuses `units * 2` overflowing as well as the product exceeding what
    // the buffer holds, so the failure is shaped like the bound rather than
    // like an opaque truncation.
    let units = cursor.bounded_count(usize_of(units), 2)?;
    Ok(cursor.take(units.saturating_mul(2))?)
}

/// Types `0xb` + `6`/`10`: a `u16` element count, then `count << shift` bytes.
///
/// Returns the payload, the element size and the declared reserve — three
/// separate quantities on purpose.
fn read_array<'a>(
    cursor: &mut Cursor<'a>,
    header: Descriptor,
    data: Option<u32>,
    index: usize,
    at: u32,
) -> Result<(&'a [u8], u32, u32), GameDecodeError> {
    let malformed = GameDecodeError::MalformedFormat {
        index: as_u32(index),
        descriptor: header.raw(),
    };
    // The payload descriptor must follow. Its own nibbles are inert: the
    // walker takes `shift` and `param` from the header.
    let follows_with_data = data
        .map(Descriptor::new)
        .and_then(Descriptor::kind)
        .is_some_and(|kind| kind == FieldKind::ArrayData);
    if !follows_with_data {
        return Err(malformed);
    }

    let count = u32::from(cursor.u16_le()?);
    if count > header.param() {
        return Err(GameDecodeError::CountOverReserve {
            at,
            count,
            reserve: header.param(),
        });
    }
    let element_bytes = header.element_bytes();
    let count = cursor.bounded_count(usize_of(count), usize_of(element_bytes))?;
    let bytes = cursor.take(count.saturating_mul(usize_of(element_bytes)))?;
    Ok((bytes, element_bytes, header.param()))
}

fn position(cursor: &Cursor<'_>) -> u32 {
    as_u32(cursor.position())
}

/// Saturating cast for the offsets and indices carried in
/// [`GameDecodeError`]. The largest message the grammar admits is well under
/// 4 GiB, so saturation is a defensive bound rather than a real path.
fn as_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Widening cast, exact on every platform Eden targets.
fn usize_of(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
