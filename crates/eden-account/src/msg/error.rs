//! The two domain errors: one for decoding `AtoC`, one for encoding `CtoA`.
//!
//! One error type per format, and they are not merged. Their failures are disjoint.
//!
//! # Why [`CtoAError`] has no `Cursor` variant
//!
//! Every other parser error in Eden opens with
//! `#[error(transparent)] Cursor(#[from] CursorError)`, and [`AtoCError`]
//! does. The encoder reads no bytes: it appends to a caller-owned `Vec<u8>`
//! and never constructs a [`Cursor`](eden_core::Cursor). A `Cursor` variant
//! here would be unconstructible, and the reason for putting it first is to
//! keep it *genuinely reachable*, not to put the name on every enum.
//!
//! # The three failures the client keeps distinguishable
//!
//! The client distinguishes an unknown opcode, an over-long count and an
//! unknown descriptor type, and so does Eden:
//!
//! | Client | Here |
//! |---|---|
//! | unknown opcode | [`AtoCError::UnregisteredOpcode`] |
//! | over-long count | [`AtoCError::CountOverReserve`], [`AtoCError::StringOverBound`], [`AtoCError::RepeatOverMax`] |
//! | unknown descriptor type | unrepresentable — the descriptor lists are code here, not data |
//!
//! There is deliberately **no** "registered but not implemented" variant: all
//! 32 registered opcodes decode, so such a variant would be unconstructible.
//! See [`crate::msg::atoc`]'s "Why all 32" for why that had to be true rather than
//! merely tidy.

use eden_core::CursorError;

/// Why decoding an `AtoC` (`AUTH_SMSG`) message failed.
///
/// Allocation-free: every variant is `Copy` and carries numbers, not
/// strings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AtoCError {
    /// A read ran past the end of the buffer.
    ///
    /// **On a live link this means "need more bytes", not "malformed".** The
    /// wire has no length prefix and a message may be split across any number
    /// of socket reads, so a stream
    /// driver distinguishes this variant from every other one and retries
    /// from the message start with more bytes in hand. See [`crate::msg::atoc`].
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The opcode is not one of the 32 the client registers on this channel.
    ///
    /// The client tears the connection down on one.

    #[error("AtoC opcode {opcode} is not registered on the account channel")]
    UnregisteredOpcode {
        /// The 16-bit opcode read from the wire, unmasked.
        opcode: u16,
    },

    /// An array's `u16` count exceeds the reserve its descriptor declares.
    ///
    /// Checked **before a single payload byte is read**, exactly as the
    /// client checks it. This is
    /// the only bound between a hostile server and the destination buffer,
    /// and it must be a `Result` rather
    /// than a debug check — Headquarter's `assert()` compiles out and
    /// overflows in a release build.
    #[error("array count {count} exceeds its declared reserve of {reserve} at offset {at:#x}")]
    CountOverReserve {
        /// Offset of the count field within the message buffer.
        at: u32,
        /// The count read from the wire.
        count: u32,
        /// The descriptor's declared reserve.
        reserve: u32,
    },

    /// A string's `u16` unit count is not **strictly** below the bound its
    /// descriptor declares.
    ///
    /// The client's test is `units < param`, not `<=`:
    /// the destination is
    /// `wchar_t[param]` and the client writes the NUL itself, so the last
    /// slot is spoken for. Off-by-one here would admit a string the client
    /// rejects.
    #[error("string of {units} UTF-16 units is not below its bound of {bound} at offset {at:#x}")]
    StringOverBound {
        /// Offset of the unit-count field within the message buffer.
        at: u32,
        /// The unit count read from the wire.
        units: u32,
        /// The descriptor's declared bound.
        bound: u32,
    },

    /// A character-list name's UTF-16 code units are not well-formed — an
    /// unpaired surrogate. Every other string is kept as its raw units.
    ///
    /// Eden rejects; the client does not look. The client copies raw
    /// `wchar_t` and never validates, so this is a **deliberate divergence**
    /// rather than a copy of client behaviour: a lossy decode would
    /// silently rewrite a character name that has to round-trip back to the
    /// server on `CtoA 10`, and the protocol identifies characters by name
    /// everywhere.
    #[error("string at offset {at:#x} is not well-formed UTF-16")]
    BadUtf16 {
        /// Offset of the unit-count field within the message buffer.
        at: u32,
    },

    /// A `rep()` group's `u8` count exceeds the maximum its descriptor
    /// declares.
    ///
    /// Separate from [`Self::CountOverReserve`] because the prefix is one
    /// byte rather than two and the group is **not** padded to its maximum —
    /// the only variable-footprint construct in the grammar.

    #[error("repeat count {count} exceeds its declared maximum of {max} at offset {at:#x}")]
    RepeatOverMax {
        /// Offset of the count byte within the message buffer.
        at: u32,
        /// The count read from the wire.
        count: u32,
        /// The descriptor's declared maximum.
        max: u32,
    },
}

/// Why encoding a `CtoA` (`AUTH_CMSG`) message failed.
///
/// Both variants are the send-side halves of the two length bounds the
/// decoder enforces, which the client checks too. Eden returns an error where
/// the client refuses.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CtoAError {
    /// A string is not **strictly** shorter than its descriptor's bound, in
    /// UTF-16 code units.
    ///
    /// Units, not `char`s and not bytes: an astral character costs two.
    #[error("string of {units} UTF-16 units is not below its bound of {bound}")]
    StringOverBound {
        /// The string's length in UTF-16 code units.
        units: u32,
        /// The descriptor's declared bound.
        bound: u32,
    },

    /// An array is longer than its descriptor's declared reserve.
    #[error("array of {len} bytes exceeds its declared reserve of {reserve}")]
    ArrayOverReserve {
        /// The array's length in bytes.
        len: u32,
        /// The descriptor's declared reserve.
        reserve: u32,
    },
}
