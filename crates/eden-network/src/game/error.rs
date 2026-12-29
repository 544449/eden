//! The two domain errors: one for decoding a received message, one for
//! encoding one.
//!
//! One error type per format, never merged; `crates/eden-account/src/msg/error.rs`
//! is the worked precedent. Decode and encode are two formats here in the sense that
//! matters: the send struct and the receive struct are genuinely different
//! shapes (every variable-length field is a
//! pointer outbound and an inline fixed reserve inbound) and the failures are
//! disjoint.
//!
//! # The failures the client keeps distinguishable
//!
//! Unknown opcode, over-long count and unknown descriptor type are three
//! distinguishable failures in the client, and Eden keeps them distinguishable.
//!
//! | Client | Here |
//! |---|---|
//! | unknown opcode | [`GameDecodeError::UnregisteredOpcode`] |
//! | over-long count | [`GameDecodeError::CountOverReserve`], [`GameDecodeError::StringOverBound`], [`GameDecodeError::RepeatOverMax`] |
//! | refused by the client, unknown field type | [`GameDecodeError::UnknownFieldType`] — a `Result`, never a panic |
//!
//! Two variants have no counterpart in the client, and both exist because
//! Eden knows less than the client does rather than because it does something
//! different:
//!
//! - [`GameDecodeError::UnknownFormat`] — the opcode **is** registered and the
//!   client would decode it, but its descriptor list has not been listed
//!   yet. There is no length prefix, so this is not a
//!   skippable message: see the variant's own docs.
//! - [`GameDecodeError::MalformedFormat`] — a registration-time invariant
//!   violated by a descriptor list that reached the walker from a caller
//!   rather than from [`super::table`]. The client validates these once, at
//!   startup, and then assumes them.
//!
//! There is deliberately **no** "message too long for reassembly" variant.
//! [`super::stream`] needs a bound and gets an exact one, but it is structural
//! rather than checked: a truncation implies the buffer holds fewer bytes than
//! the message's own descriptor list can consume, so the variant would be
//! unconstructible. `crates/eden-account/src/msg/error.rs` sets the precedent
//! for refusing one of those.

use eden_core::CursorError;

/// Why decoding a game (`StoC`) message failed.
///
/// Allocation-free: every variant is `Copy` and carries numbers, not strings,
/// so nothing here can carry a player
/// name, an account GUID or a character GUID — the offsets and counts below
/// are structural.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GameDecodeError {
    /// A read ran past the end of the buffer.
    ///
    /// **On a live link this means "need more bytes", not "malformed".** The
    /// wire has no length prefix and a message may be split across any number
    /// of socket reads (the sender
    /// flushes a full 1460-byte buffer mid-field), so a stream driver
    /// distinguishes this variant from every other one and retries from the
    /// message start with more bytes in hand. [`super::stream::StreamDecoder`]
    /// is that driver.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The opcode is not one of the 482 the client registers.
    ///
    /// The client tears the connection down, both past the end and for one of
    /// the five unregistered slots — 79, 85, 127, 330 and 474.
    ///
    /// **An opcode with bit 15 set lands here**, which is correct rather than
    /// incidental: `0x8000` is the client→server provenance bit, applied by
    /// the *sender* above the field walk, and the receiver looks the id up
    /// unmasked. The client never expects to receive
    /// a masked opcode.
    #[error("game opcode {opcode} is not registered on the game channel")]
    UnregisteredOpcode {
        /// The 16-bit opcode read from the wire, **unmasked**.
        opcode: u16,
    },

    /// The opcode is registered, but Eden has not listed its descriptor
    /// list.
    ///
    /// **This is fatal to the stream, not a skip.** There is no length
    /// prefix, no delimiter and no per-message header:
    /// message extent is implied entirely by the
    /// descriptor list, so a message Eden cannot decode is also a message it
    /// cannot measure, and the byte after it cannot be found. A driver that
    /// swallowed this variant would resume decoding mid-message and produce
    /// well-formed nonsense.
    #[error(
        "game opcode {opcode} is registered but its {fmt_count}-descriptor format is not listed"
    )]
    UnknownFormat {
        /// The 16-bit opcode read from the wire.
        opcode: u16,
        /// `fmtCount` from the client's recv table, including the opcode
        /// dword. The size of the gap, in descriptors.
        fmt_count: u8,
    },

    /// An array's `u16` count exceeds the reserve its descriptor declares.
    ///
    /// Checked **before a single payload byte is read**, exactly where the
    /// client checks it. This is the only
    /// bound between a hostile server and the destination buffer, so it is a
    /// `Result` rather than a debug check:
    /// Headquarter enforces it with `assert()`, which compiles out, and its
    /// `unpack` then overflows on `count > param` in a release build.
    #[error("array count {count} exceeds its declared reserve of {reserve} at offset {at:#x}")]
    CountOverReserve {
        /// Offset of the count field within the message.
        at: u32,
        /// The element count read from the wire.
        count: u32,
        /// The descriptor's declared reserve, in elements.
        reserve: u32,
    },

    /// A string's `u16` unit count is not **strictly** below the bound its
    /// descriptor declares.
    ///
    /// The client's test is `units < param`, not `<=`:
    /// the destination is `wchar_t[param]` and
    /// the client writes the NUL itself, so the last slot is spoken for.
    /// Headquarter uses `<=` and clamps, which would accept a message the
    /// client disconnects on; the client wins.
    #[error("string of {units} UTF-16 units is not below its bound of {bound} at offset {at:#x}")]
    StringOverBound {
        /// Offset of the unit-count field within the message.
        at: u32,
        /// The unit count read from the wire.
        units: u32,
        /// The descriptor's declared bound.
        bound: u32,
    },

    /// A repeat group's `u8` count exceeds the maximum its descriptor
    /// declares.
    ///
    /// Separate from [`Self::CountOverReserve`] because the prefix is one byte
    /// rather than two and the group is **not** padded to its maximum — the
    /// only variable-footprint construct in the grammar.

    #[error("repeat count {count} exceeds its declared maximum of {max} at offset {at:#x}")]
    RepeatOverMax {
        /// Offset of the count byte within the message.
        at: u32,
        /// The count read from the wire.
        count: u32,
        /// The descriptor's declared maximum.
        max: u32,
    },

    /// A descriptor's low nibble is not one of the thirteen field
    /// type codes.
    ///
    /// The client stops on such a descriptor.
    /// Eden keeps this distinguishable;
    /// making it a `Result` rather than a panic is the ordinary
    /// parser rule: malformed input is an error, never a panic.
    ///
    /// Unreachable from any table in [`super::table`], all of which are
    /// validated at build time by [`super::descriptor::validate`]'s test. It
    /// is reachable only from a descriptor list supplied by a caller.
    #[error("descriptor {descriptor:#x} at index {index} has no valid field type")]
    UnknownFieldType {
        /// Index of the descriptor within the format's field list.
        index: u32,
        /// The raw descriptor dword.
        descriptor: u32,
    },

    /// The format's descriptor list is malformed in a way the client's
    /// registration-time checks would have caught at startup.
    ///
    /// The client's format size and receive registration validate every
    /// registered format once, at startup, and the runtime walker then assumes
    /// the result. Eden validates the same
    /// invariants, but at decode time as well, because a descriptor list can
    /// reach the walker from a caller rather than from [`super::table`].
    #[error("descriptor {descriptor:#x} at index {index} violates a registration-time invariant")]
    MalformedFormat {
        /// Index of the descriptor within the format's field list.
        index: u32,
        /// The raw descriptor dword.
        descriptor: u32,
    },
}

impl GameDecodeError {
    /// The opcode the failure names, where the variant carries one.
    ///
    /// A number, safe to log. Used by a driver to fail
    /// **loudly** — the opcode and the one before it
    /// ([`super::session::GameSession::last_opcode`]) — rather than as a bare
    /// "decode error".
    #[must_use]
    pub const fn opcode(&self) -> Option<u16> {
        match self {
            Self::UnregisteredOpcode { opcode } | Self::UnknownFormat { opcode, .. } => {
                Some(*opcode)
            }
            _ => None,
        }
    }
}

/// Why encoding a game message failed.
///
/// The three variants are the send-side halves of the three length bounds the
/// decoder enforces, which the client checks too. Eden returns an error where
/// the client refuses. The fourth is the shape mismatch a table-driven encoder can hit
/// that the client's struct-typed one cannot.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GameEncodeError {
    /// A string is not **strictly** shorter than its descriptor's bound, in
    /// UTF-16 code units.
    #[error("string of {units} UTF-16 units is not below its bound of {bound}")]
    StringOverBound {
        /// The string's length in UTF-16 code units.
        units: u32,
        /// The descriptor's declared bound.
        bound: u32,
    },

    /// An array is longer than its descriptor's declared reserve.
    #[error("array of {count} elements exceeds its declared reserve of {reserve}")]
    ArrayOverReserve {
        /// The array's length, in elements.
        count: u32,
        /// The descriptor's declared reserve.
        reserve: u32,
    },

    /// A repeat group runs more times than its descriptor's declared maximum.
    #[error("repeat count {count} exceeds its declared maximum of {max}")]
    RepeatOverMax {
        /// The number of iterations asked for.
        count: u32,
        /// The descriptor's declared maximum.
        max: u32,
    },

    /// The supplied field list does not match the format's descriptor list.
    ///
    /// Either a field of the wrong kind sits where a descriptor expects one,
    /// or the list is too short or too long. The client's own equivalent is
    /// a message-definition error.
    #[error("field {index} does not match descriptor {descriptor:#x}")]
    FieldMismatch {
        /// Index of the descriptor within the format's field list.
        index: u32,
        /// The raw descriptor dword the field failed to match, or `0` where
        /// the field list simply ran out.
        descriptor: u32,
    },
}
