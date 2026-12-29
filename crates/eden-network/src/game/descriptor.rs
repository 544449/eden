//! The descriptor grammar: one `u32` per field, thirteen field types.
//!
//! Headquarter's codec agrees on the wire level.
//!
//! ```text
//! type  = cmd & 0xf                  //  0..0xc
//! shift = (cmd >> 4) & 0xf           //  element-size shift
//! param = cmd >> 8
//! ```
//!
//! `fields[0]` is the message's own opcode and is **not** walked by either
//! side. [`super::table::Format::fields`] therefore stores the list from
//! `fields[1]` on, and `fmt_count == fields().len() + 1`.
//!
//! # Two sizes, not to be conflated
//!
//! Every descriptor has a **wire** footprint and an **unpacked struct**
//! footprint, and for six of the ten kinds they differ:
//!
//! | Kind | Wire | Unpacked |
//! |---|---|---|
//! | [`FieldKind::Dword`] | 4 | 4 |
//! | [`FieldKind::Vec1`] / [`FieldKind::Vec2`] / [`FieldKind::Vec3`] | 4 / 8 / 12 | 4 / 8 / 12 |
//! | [`FieldKind::Int`] | **`param`** (1, 2 or 4) | 4, **zero-extended** |
//! | [`FieldKind::Blob`] | `param`, **no prefix** | `param` inline |
//! | [`FieldKind::ArrayHeader`] | **`u16` count** | 4 (the count, widened) |
//! | [`FieldKind::ArrayData`] | `count << shift` | `param << shift`, **padded** |
//! | [`FieldKind::WStr`] | **`u16` units**, `units < param`, then `2·units`, **no NUL** | `2·param` inline |
//! | [`FieldKind::Repeat`] | **`u8` count**, `count <= param` | 4 + `count` × group, **not** padded |
//!
//! This module names the two quantities separately everywhere ([`WireSpan`]
//! versus [`Descriptor::unpacked_bytes`]) so a third name is never needed.
//!
//! # `shift` is stored and round-tripped, never invented
//!
//! `shift` is **unused** for types 0–4 and 0xc
//! — `0x02` and `0x12` are the same vec2, `0x01` and `0x21` the same vec1 — so
//! an encoder must not invent a value for it. It matters only on
//! [`FieldKind::ArrayHeader`] (element size) and must be 1 on
//! [`FieldKind::WStr`]. So [`Descriptor`] keeps the raw dword and reads `shift`
//! where it matters; nothing here normalises one.
//!
//! # Types 1/2/3 are float vectors, and that reading is Headquarter-only
//!
//! They are opaque 4-byte units: nothing in the format distinguishes a float
//! from a dword. So [`super::decode::Field`] hands them up as raw `u32` slots
//! and leaves `f32::from_bits` to a caller who has a reason. This module
//! encodes the **component counts** (1, 2, 3).

use crate::game::error::GameDecodeError;

/// One field descriptor: its raw `u32`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Descriptor(u32);

/// The ten distinct field kinds the thirteen field type codes reduce to.
///
/// Type codes `4`/`8`, `5`/`9` and `6`/`10` are **aliased**.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum FieldKind {
    /// Type `0`. One 32-bit slot, 4 bytes on the wire and 4 in the struct.
    ///
    /// **Not a variable-footprint field.**
    Dword,
    /// Type `1`. One 32-bit component.
    Vec1,
    /// Type `2`. Two consecutive 32-bit components.
    Vec2,
    /// Type `3`. Three consecutive 32-bit components.
    Vec3,
    /// Types `4` and `8`. An integer packed to `param` ∈ {1, 2, 4} wire bytes,
    /// **zero-extended** into a 4-byte slot.
    ///
    /// Nothing in the protocol sign-extends.
    Int,
    /// Types `5` and `9`. A fixed inline blob of `param` bytes, **with no
    /// length prefix in either representation**. `param = 16` is a `Guid`,
    /// `param = 24` a `NetAddress`.
    Blob,
    /// Type `0xb`. An array's `u16` element count, bounded by `count <= param`
    /// and checked before any payload byte is read.
    ArrayHeader,
    /// Types `6` and `10`. The array's payload, `count << shift` bytes on the
    /// wire against a `param << shift` destination reserve.
    ///
    /// `shift` and `param` are taken from the **preceding**
    /// [`FieldKind::ArrayHeader`]; this descriptor's own nibbles are inert.
    ArrayData,
    /// Type `7`. A `u16` UTF-16 unit count, then `2·units` bytes, **no NUL on
    /// the wire and none counted in the prefix**. The bound is strictly
    /// `units < param`.
    WStr,
    /// Type `0xc`. A `u8` count, then every remaining descriptor repeated
    /// `count` times. At most one per message.
    Repeat,
}

/// The wire footprint of one descriptor, as a closed interval.
///
/// Both ends are computable statically — substitute `count = 0` and
/// `count = param` (`param - 1` for a string) — which
/// is what lets [`super::stream::StreamDecoder`] bound reassembly without
/// trusting anything on the wire.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WireSpan {
    /// Fewest bytes this descriptor can consume.
    pub min: u32,
    /// Most bytes this descriptor can consume.
    pub max: u32,
}

/// `MSG_MAX_BUFFER_SIZE` — the **unpacked** size cap of a registered message.
///
/// **Not a wire bound.** Nothing measures the decoded size at runtime, and
/// safety comes from every field's footprint being bounded by its own
/// descriptor.
pub const MSG_MAX_BUFFER_SIZE: u32 = 0x2000;

/// The per-field byte cap a format is validated against. Assumed: the
/// game channel takes `0x1000`, as opcode 406 needs `arr8(1024)`.
pub const GAME_CHANNEL_MAX_FIELD_BYTES: u32 = 0x1000;

impl Descriptor {
    /// Wraps a raw descriptor dword.
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// The raw dword, for round-tripping a `shift` nobody has decoded.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// `cmd & 0xf` — the field type code, before the `4`/`8`, `5`/`9`,
    /// `6`/`10` aliasing is collapsed.
    #[must_use]
    pub const fn type_code(self) -> u32 {
        self.0 & 0xf
    }

    /// `(cmd >> 4) & 0xf` — the element-size shift.
    #[must_use]
    pub const fn shift(self) -> u32 {
        (self.0 >> 4) & 0xf
    }

    /// `cmd >> 8`.
    ///
    /// A wire width for [`FieldKind::Int`], a byte length for
    /// [`FieldKind::Blob`], and an element count for the rest.
    #[must_use]
    pub const fn param(self) -> u32 {
        self.0 >> 8
    }

    /// The field kind, or `None` for a type code outside `0..=0xc`.
    ///
    /// An unknown code is refused, as a value.
    #[must_use]
    pub const fn kind(self) -> Option<FieldKind> {
        match self.type_code() {
            0 => Some(FieldKind::Dword),
            1 => Some(FieldKind::Vec1),
            2 => Some(FieldKind::Vec2),
            3 => Some(FieldKind::Vec3),
            4 | 8 => Some(FieldKind::Int),
            5 | 9 => Some(FieldKind::Blob),
            6 | 10 => Some(FieldKind::ArrayData),
            7 => Some(FieldKind::WStr),
            0xb => Some(FieldKind::ArrayHeader),
            0xc => Some(FieldKind::Repeat),
            _ => None,
        }
    }

    /// Element size in bytes for an [`FieldKind::ArrayHeader`], `1 << shift`.
    ///
    /// Saturated at 4096 so a hostile `shift` of 15 cannot produce a stride
    /// that overflows the reserve arithmetic. Every array in
    /// [`super::table`] declares `shift` 0 or 2 — byte arrays and dword
    /// arrays.
    #[must_use]
    pub const fn element_bytes(self) -> u32 {
        match self.shift() {
            0 => 1,
            1 => 2,
            2 => 4,
            3 => 8,
            n => 1u32 << if n > 12 { 12 } else { n },
        }
    }

    /// The **unpacked struct** footprint, in bytes.
    ///
    /// `None` for [`FieldKind::Repeat`], whose footprint is `4 + count ×
    /// group` and is the only construct in the grammar that varies at runtime,
    /// and for an unknown type code. The array
    /// pair contributes `4` at the header and `param << shift` at the data
    /// descriptor.
    #[must_use]
    pub fn unpacked_bytes(self) -> Option<u32> {
        Some(match self.kind()? {
            FieldKind::Dword | FieldKind::Vec1 | FieldKind::Int | FieldKind::ArrayHeader => 4,
            FieldKind::Vec2 => 8,
            FieldKind::Vec3 => 12,
            FieldKind::Blob => self.param(),
            // `wchar_t[param]`, with the NUL written by the receiver.
            FieldKind::WStr => self.param().saturating_mul(2),
            // Neither can be sized from this descriptor alone: an array's
            // payload takes `shift` and `param` from its HEADER and this
            // descriptor's own nibbles are inert, and a repeat group's
            // footprint depends on the descriptors that follow it. Both are
            // computed by [`unpacked_size`] over the whole list.
            FieldKind::ArrayData | FieldKind::Repeat => return None,
        })
    }

    /// The **wire** footprint, as a closed interval.
    ///
    /// `None` for [`FieldKind::Repeat`] and for an unknown type code: a repeat
    /// group's span depends on the descriptors that follow it, so it is
    /// computed by [`wire_span`] over the whole list rather than per
    /// descriptor.
    #[must_use]
    pub fn wire_span(self) -> Option<WireSpan> {
        let exact = |n: u32| WireSpan { min: n, max: n };
        Some(match self.kind()? {
            FieldKind::Dword | FieldKind::Vec1 => exact(4),
            FieldKind::Vec2 => exact(8),
            FieldKind::Vec3 => exact(12),
            FieldKind::Int | FieldKind::Blob => exact(self.param()),
            // The count prefix only; the payload is the following descriptor,
            // which is sized from THIS one.
            FieldKind::ArrayHeader => exact(2),
            // `units < param`, so the longest admissible string is `param - 1`
            // units and there is no NUL on the wire.
            FieldKind::WStr => WireSpan {
                min: 2,
                max: 2u32.saturating_add(self.param().saturating_sub(1).saturating_mul(2)),
            },
            // See [`Self::unpacked_bytes`]: neither is computable alone.
            FieldKind::ArrayData | FieldKind::Repeat => return None,
        })
    }
}

/// The wire footprint of a whole message, opcode word included.
///
/// `wire_size = 2 + Σ wire(d)`. The repeat group is
/// folded in here rather than per descriptor: it is `1` for the count byte
/// plus `0..=param` copies of the span of **every remaining descriptor**.
///
/// # Errors
///
/// [`GameDecodeError::UnknownFieldType`] for a type code outside `0..=0xc`.
pub fn wire_span(fields: &[u32]) -> Result<WireSpan, GameDecodeError> {
    // The opcode word, which no descriptor covers.
    let mut span = WireSpan { min: 2, max: 2 };
    let mut index = 0;
    while index < fields.len() {
        let raw = *fields.get(index).unwrap_or(&0);
        let descriptor = Descriptor::new(raw);
        let kind = descriptor.kind().ok_or(GameDecodeError::UnknownFieldType {
            index: index_as_u32(index),
            descriptor: raw,
        })?;
        match kind {
            FieldKind::Repeat => {
                // The group is the descriptor tail, run `count` times, and at
                // most one repeat may appear per message -- so this recursion
                // is one level deep by construction and terminates.
                let group = wire_span(fields.get(index.saturating_add(1)..).unwrap_or(&[]))?;
                // `group` counted a 2-byte opcode it does not have. `count` may
                // be zero, so the group contributes nothing at the minimum --
                // only the count byte itself is unconditional.
                let group_max = group.max.saturating_sub(2);
                span.min = span.min.saturating_add(1);
                span.max = span
                    .max
                    .saturating_add(1)
                    .saturating_add(descriptor.param().saturating_mul(group_max));
                return Ok(span);
            }
            FieldKind::ArrayHeader => {
                // The pair is accounted together, and BOTH halves are sized
                // from the header: the payload descriptor's own nibbles are
                // inert.
                require_array_data(fields, index)?;
                span.min = span.min.saturating_add(2);
                span.max = span.max.saturating_add(
                    2u32.saturating_add(
                        descriptor
                            .param()
                            .saturating_mul(descriptor.element_bytes()),
                    ),
                );
                index = index.saturating_add(2);
                continue;
            }
            FieldKind::ArrayData => {
                return Err(GameDecodeError::MalformedFormat {
                    index: index_as_u32(index),
                    descriptor: raw,
                });
            }
            _ => {}
        }
        let field = descriptor
            .wire_span()
            .ok_or(GameDecodeError::UnknownFieldType {
                index: index_as_u32(index),
                descriptor: raw,
            })?;
        span.min = span.min.saturating_add(field.min);
        span.max = span.max.saturating_add(field.max);
        index = index.saturating_add(1);
    }
    Ok(span)
}

/// The unpacked struct footprint of a whole message, opcode dword included.
///
/// `struct_size = 4 + Σ unpacked(d)`. A repeat group
/// is counted at its maximum.
///
/// `struct_size == 4 * fmt_count` holds **iff every descriptor is a `Dword`, `Vec1` or `Int`**. It
/// is not a "usually true" rule; it is exactly true for that set and exactly false outside it,
/// which is why this function exists.
///
/// # Errors
///
/// [`GameDecodeError::UnknownFieldType`] for a type code outside `0..=0xc`.
pub fn unpacked_size(fields: &[u32]) -> Result<u32, GameDecodeError> {
    // The opcode dword, which leads every unpacked struct.
    let mut total: u32 = 4;
    let mut index = 0;
    while index < fields.len() {
        let raw = *fields.get(index).unwrap_or(&0);
        let descriptor = Descriptor::new(raw);
        let kind = descriptor.kind().ok_or(GameDecodeError::UnknownFieldType {
            index: index_as_u32(index),
            descriptor: raw,
        })?;
        match kind {
            FieldKind::Repeat => {
                let group = unpacked_size(fields.get(index.saturating_add(1)..).unwrap_or(&[]))?;
                let group = group.saturating_sub(4);
                return Ok(total
                    .saturating_add(4)
                    .saturating_add(descriptor.param().saturating_mul(group)));
            }
            FieldKind::ArrayHeader => {
                // 4 for the widened count, then the destination reserve --
                // which the walker pads out to in full even though the wire
                // carried only `count << shift` bytes.
                require_array_data(fields, index)?;
                total = total.saturating_add(4).saturating_add(
                    descriptor
                        .param()
                        .saturating_mul(descriptor.element_bytes()),
                );
                index = index.saturating_add(2);
                continue;
            }
            FieldKind::ArrayData => {
                return Err(GameDecodeError::MalformedFormat {
                    index: index_as_u32(index),
                    descriptor: raw,
                });
            }
            _ => {}
        }
        total = total.saturating_add(descriptor.unpacked_bytes().unwrap_or(0));
        index = index.saturating_add(1);
    }
    Ok(total)
}

/// Checks that an array header at `index` is followed by its payload
/// descriptor.
///
/// The two are one field: a header without its payload descriptor is malformed.
fn require_array_data(fields: &[u32], index: usize) -> Result<(), GameDecodeError> {
    let follows = fields
        .get(index.saturating_add(1))
        .copied()
        .map(Descriptor::new)
        .and_then(Descriptor::kind)
        .is_some_and(|kind| kind == FieldKind::ArrayData);
    if follows {
        Ok(())
    } else {
        Err(GameDecodeError::MalformedFormat {
            index: index_as_u32(index),
            descriptor: *fields.get(index).unwrap_or(&0),
        })
    }
}

/// Checks the invariants of a registered format.
///
/// This is a function rather than a comment because a descriptor list can
/// reach [`mod@super::decode`] from a caller instead of from [`super::table`].
///
/// The invariants:
///
/// - `param ∈ {1, 2, 4}` for [`FieldKind::Int`].
/// - `shift == 1` and `param != 0` for [`FieldKind::WStr`].
/// - `param != 0` and `param <= maxBytes` for [`FieldKind::Blob`].
/// - an [`FieldKind::ArrayHeader`] is immediately followed by
///   [`FieldKind::ArrayData`], and never appears without one.
/// - `param << shift <= maxBytes` for an array.
/// - **at most one** [`FieldKind::Repeat`] per message.
/// - the unpacked size is at most [`MSG_MAX_BUFFER_SIZE`].
///
/// # Errors
///
/// [`GameDecodeError::UnknownFieldType`] for a type code outside `0..=0xc`;
/// [`GameDecodeError::MalformedFormat`] for every other violation, naming the
/// descriptor that failed.
pub fn validate(fields: &[u32]) -> Result<(), GameDecodeError> {
    let mut expect_array_data = false;
    let mut seen_repeat = false;

    for (index, &raw) in fields.iter().enumerate() {
        let at = index_as_u32(index);
        let descriptor = Descriptor::new(raw);
        let malformed = GameDecodeError::MalformedFormat {
            index: at,
            descriptor: raw,
        };
        let kind = descriptor.kind().ok_or(GameDecodeError::UnknownFieldType {
            index: at,
            descriptor: raw,
        })?;

        if expect_array_data && kind != FieldKind::ArrayData {
            return Err(malformed);
        }
        if !expect_array_data && kind == FieldKind::ArrayData {
            return Err(malformed);
        }
        expect_array_data = false;

        match kind {
            FieldKind::Int => {
                if !matches!(descriptor.param(), 1 | 2 | 4) {
                    return Err(malformed);
                }
            }
            FieldKind::WStr => {
                if descriptor.shift() != 1
                    || descriptor.param() == 0
                    || descriptor.param().saturating_mul(2) > GAME_CHANNEL_MAX_FIELD_BYTES
                {
                    return Err(malformed);
                }
            }
            FieldKind::Blob => {
                if descriptor.param() == 0 || descriptor.param() > GAME_CHANNEL_MAX_FIELD_BYTES {
                    return Err(malformed);
                }
            }
            FieldKind::ArrayHeader => {
                let reserve_bytes = descriptor
                    .param()
                    .saturating_mul(descriptor.element_bytes());
                if descriptor.param() == 0
                    || descriptor.param() > u32::from(u16::MAX)
                    || reserve_bytes > GAME_CHANNEL_MAX_FIELD_BYTES
                {
                    return Err(malformed);
                }
                expect_array_data = true;
            }
            FieldKind::Repeat => {
                if seen_repeat || descriptor.param() == 0 || descriptor.param() > 0xff {
                    return Err(malformed);
                }
                seen_repeat = true;
            }
            // Nothing to check: a fixed-width slot has no parameter, and
            // an array payload is validated at its header.
            FieldKind::Dword
            | FieldKind::Vec1
            | FieldKind::Vec2
            | FieldKind::Vec3
            | FieldKind::ArrayData => {}
        }
    }

    if expect_array_data {
        // An array header with no payload descriptor after it.
        return Err(GameDecodeError::MalformedFormat {
            index: index_as_u32(fields.len().saturating_sub(1)),
            descriptor: *fields.last().unwrap_or(&0),
        });
    }

    if unpacked_size(fields)? > MSG_MAX_BUFFER_SIZE {
        return Err(GameDecodeError::MalformedFormat {
            index: index_as_u32(fields.len()),
            descriptor: 0,
        });
    }
    Ok(())
}

/// Saturating cast for the indices carried in [`GameDecodeError`].
///
/// The longest descriptor list in [`super::table`] is 23 entries, so
/// saturation is a defensive bound rather than a reachable path.
fn index_as_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::{Descriptor, FieldKind, MSG_MAX_BUFFER_SIZE, unpacked_size, validate, wire_span};
    use crate::game::error::GameDecodeError;
    use crate::game::table::{MAX_OPCODE, RECV_TABLE, UNREGISTERED};

    /// Every listed format satisfies the registration invariants.
    ///
    /// Its field list is as long as the client's `fmt_count` says: the two are
    /// recorded separately, and a dropped or duplicated descriptor moves one
    /// and not the other. It passes registration validation: a list shifted by
    /// one dword produces a descriptor whose type code is nonsense far more
    /// often than a valid one. And its **unpacked** size is within
    /// `MSG_MAX_BUFFER_SIZE`, a registration-time cap nothing measures at
    /// runtime.
    #[test]
    fn every_listed_format_passes_registration() {
        let listed = RECV_TABLE.iter().filter(|f| f.is_decodable());
        assert!(listed.clone().next().is_some(), "the table is not empty");
        for format in listed {
            assert_eq!(
                format.fields().len() + 1,
                usize::from(format.fmt_count()),
                "opcode {} ({:?} {})",
                format.opcode,
                format.block(),
                format.name()
            );
            validate(format.fields()).unwrap_or_else(|e| {
                panic!(
                    "opcode {} failed registration validation: {e}",
                    format.opcode
                )
            });
            let unpacked = unpacked_size(format.fields()).expect("well-formed");
            assert!(
                unpacked <= MSG_MAX_BUFFER_SIZE,
                "opcode {}: unpacked size {unpacked}",
                format.opcode
            );
        }
    }

    /// The table is a flat array indexed by opcode, with its five holes.
    #[test]
    fn the_table_is_opcode_indexed_with_five_holes() {
        assert_eq!(RECV_TABLE.len(), usize::from(MAX_OPCODE) + 1);
        for (index, format) in RECV_TABLE.iter().enumerate() {
            assert_eq!(usize::from(format.opcode), index);
            assert_eq!(
                format.is_registered(),
                !UNREGISTERED.contains(&format.opcode),
                "opcode {} liveness",
                format.opcode
            );
        }
        let registered = RECV_TABLE.iter().filter(|f| f.is_registered()).count();
        assert_eq!(registered, 482);
    }

    /// `AGENT_SPAWNED`: 99 bytes on the wire and 116 unpacked.
    ///
    /// It has no variable-length field, so `min == max` and the arithmetic is
    /// unambiguous. This is the single strongest end-to-end check on the size
    /// model in this module.
    #[test]
    fn agent_create_is_99_on_the_wire_and_116_unpacked() {
        let create = &RECV_TABLE[32];
        assert_eq!(create.name(), "Create");
        let span = wire_span(create.fields()).expect("opcode 32 is well-formed");
        assert_eq!(span.min, 99);
        assert_eq!(span.max, 99);
        assert_eq!(unpacked_size(create.fields()).expect("well-formed"), 116);
    }

    /// An array message's wire and unpacked sizes: the count prefix is two
    /// bytes on the wire and four in the struct.
    #[test]
    fn array_messages_reproduce_the_expected_wire_sizes() {
        // Opcode 406 `ManifestChunk`, `{arr8(1024)}`: 2 + 2 + 1024.
        let chunk = &RECV_TABLE[406];
        let span = wire_span(chunk.fields()).expect("well-formed");
        assert_eq!(span.min, 4, "an empty chunk is opcode + count");
        // The payload descriptor's own nibbles are inert: `0x006` declares no
        // param and no shift, and both come from the `0x4000b` header. Reading
        // them off the payload descriptor makes every array look empty.
        assert_eq!(chunk.fields(), &[0x4000b, 0x006]);
        assert_eq!(span.max, 1028);
        assert_eq!(span.max + 2, 1030, "the logger's declared pack for 406");
        // And the 1032-byte struct: 4 opcode + 4 count + 1024.
        assert_eq!(unpacked_size(chunk.fields()).expect("well-formed"), 1032);
    }

    /// `UnlockedItemInit` (26) is `{u16, 0x400c, u32}`. Type `0xc` is a **repeat
    /// group**: a `u8` count, then every remaining descriptor run `count` times, giving
    /// `2 + 2 + 1 + 4*64 = 261` wire bytes, not a fixed inline `u32[64]` with no count.
    /// Headquarter's codec models the repeat too (`TYPE_NESTED_STRUCT`, a **1-byte**
    /// prefix that recurses over `fields + i + 1`).
    #[test]
    fn repeat_groups_are_a_count_and_a_group_not_a_fixed_inline_array() {
        let init = &RECV_TABLE[26];
        assert_eq!(init.name(), "UnlockedItemInit");
        assert_eq!(init.fields(), &[0x204, 0x400c, 0x404]);
        let repeat = Descriptor::new(0x400c);
        assert_eq!(repeat.kind(), Some(FieldKind::Repeat));
        assert_eq!(repeat.param(), 64);

        let span = wire_span(init.fields()).expect("well-formed");
        assert_eq!(span.min, 5, "opcode + u16 + a zero count");
        assert_eq!(span.max, 261, "the walker's reading");
        assert_ne!(span.max, 264, "not the logger's fmt_pack_size");
    }

    /// The type aliasing, and the `shift` that carries no size.
    #[test]
    fn aliased_type_codes_and_inert_shifts_decode_the_same_way() {
        for (a, b) in [(4u32, 8u32), (5, 9), (6, 10)] {
            assert_eq!(Descriptor::new(a).kind(), Descriptor::new(b).kind());
        }
        // 0x02 and 0x12 are the same
        // vec2, 0x01 and 0x21 the same vec1. The raw dword is kept so an
        // encoder round-trips whatever the table declares rather than
        // inventing a shift.
        assert_eq!(
            Descriptor::new(0x02).wire_span(),
            Descriptor::new(0x12).wire_span()
        );
        assert_eq!(
            Descriptor::new(0x01).wire_span(),
            Descriptor::new(0x21).wire_span()
        );
        assert_ne!(Descriptor::new(0x02).raw(), Descriptor::new(0x12).raw());
    }

    /// A narrow int is narrow on the wire and a 4-byte slot in the struct.
    #[test]
    fn narrow_ints_are_narrow_on_the_wire_and_wide_in_the_struct() {
        for (param, wire) in [(1u32, 1u32), (2, 2), (4, 4)] {
            let d = Descriptor::new(0x4 | (param << 8));
            assert_eq!(d.wire_span().expect("known").max, wire);
            assert_eq!(d.unpacked_bytes().expect("known"), 4);
        }
    }

    /// A string's bound is strictly `units < param`, so the longest admissible
    /// string is one unit shorter than its reserve, and no NUL is on the wire.
    #[test]
    fn a_string_reserves_one_slot_for_the_nul_the_receiver_writes() {
        let wstr = Descriptor::new(0x7a17); // wstr[122]
        assert_eq!(wstr.kind(), Some(FieldKind::WStr));
        assert_eq!(wstr.param(), 122);
        let span = wstr.wire_span().expect("known");
        assert_eq!(span.min, 2, "an empty string is its count alone");
        assert_eq!(span.max, 2 + 121 * 2);
        assert_eq!(wstr.unpacked_bytes().expect("known"), 244);
    }

    #[test]
    fn registration_validation_rejects_what_the_client_refuses() {
        let cases: [(&[u32], &str); 6] = [
            (&[0x304], "an int of three wire bytes"),
            (&[0x2007], "a wstr with shift 0"),
            (&[0x82b], "an array header with no data descriptor"),
            (&[0x006], "array data with no header"),
            (&[0x400c, 0x400c, 0x404], "two repeat groups"),
            (&[0x1005, 0x0d], "an unknown type code"),
        ];
        for (fields, why) in cases {
            assert!(validate(fields).is_err(), "{why} must be rejected");
        }
        assert!(validate(&[0x82b, 0x006]).is_ok());
    }

    #[test]
    fn an_unknown_type_code_is_a_result_not_an_assertion() {
        let err = wire_span(&[0x0f]).expect_err("type 0xf is not a field type");
        assert!(matches!(
            err,
            GameDecodeError::UnknownFieldType {
                index: 0,
                descriptor: 0x0f
            }
        ));
    }
}
