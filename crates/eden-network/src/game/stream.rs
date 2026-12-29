//! Reassembly: turning a TCP byte stream into whole messages.
//!
//! # Framing
//!
//! **There is no framing.** In the established phase the byte stream *is* the
//! frame:
//!
//! - **Receive.** Nothing in the stream says where a message ends.
//! - **Send.** A packet holds at most 1460 bytes — exactly one Ethernet MSS
//!   payload — and may end **mid-field**. So the sender splits messages at
//!   arbitrary byte offsets and aligns nothing to a message boundary.
//!
//! Message extent is implied entirely by the descriptor list registered for
//! the opcode just read. The one exception is the pre-encryption handshake,
//! which does carry a `{u8 code; u8 length}` frame header — see
//! [`super::connect`], and note that it exists *only* before the crypt
//! handshake completes.
//!
//! # Framing sits inside RC4, so this type sees plaintext or nothing
//!
//! As on the account link, everything after the handshake is RC4-encrypted,
//! both ways.
//!
//! **So a decoder cannot find message boundaries in the clear**, and what that
//! constrains is where the cipher lives relative to this type: RC4 is a
//! stateful stream cipher, so the resumption point of a partial read *is* the
//! keystream position. [`StreamDecoder`] is therefore fed **already-decrypted
//! plaintext** by a driver that owns the two RC4 contexts, and it holds no key
//! and knows no cipher. That is the same seam `eden-account`'s `msg`/`crypto`
//! split draws, for the same reason.
//!
//! # Resumable
//!
//! The decoder must be resumable across arbitrary byte splits.
//! [`StreamDecoder`] resumes by **retrying from the message start** with more
//! bytes in hand: any split of any byte stream yields the same messages in the
//! same order, which `tests::any_split_of_a_stream_yields_the_same_messages`
//! checks exhaustively. What it holds across a partial read is only the
//! undecoded bytes; it re-walks the partial message, and the bound on that is
//! structural (below).
//!
//! The trade is deliberate. In-place resumption means a decoder that can be
//! suspended inside a `wstr`'s payload, which is a second, mutable copy of the
//! walker's state and the place a bug would hide; retrying costs at most one
//! re-walk of a message bounded by its own descriptor list.
//!
//! # Why the bound needs no check
//!
//! Retrying from the message start is only safe if a peer cannot grow the
//! buffer without bound by never completing a message. It cannot, and the
//! reason is structural rather than a guard:
//!
//! > **A truncation implies the buffer holds fewer bytes than the message's
//! > own descriptor list can consume.**
//!
//! Substitute `count = param` in every variable field and every message has an
//! exact static maximum. Each of the three
//! wire-supplied lengths is checked against its descriptor's `param` *before*
//! any payload byte is read, so an over-long count is
//! [`GameDecodeError::CountOverReserve`] and never a truncation; an opcode that
//! is unregistered or unlisted fails on its second byte. So the only way
//! [`StreamDecoder::next_message`] returns `None` is a genuine prefix -- and
//! `a_pending_message_can_never_exceed_its_own_maximum` checks exactly that,
//! over every prefix of every listed format.
//!
//! That is why there is no "message too long" error variant: it would be
//! unconstructible.
//!
//! # Maximum allocation
//!
//! One `Vec<u8>` holding the unconsumed tail, plus the already-decoded bytes
//! of the last push until the next push drops them. Once drained to `None`
//! the tail is strictly fewer than [`MAX_MESSAGE_WIRE_BYTES`] bytes, by the
//! argument above. Nothing here sizes an allocation from a wire count.

use eden_core::Cursor;

use crate::game::build::ProtocolBuild;
use crate::game::decode::{Message, decode_for};
use crate::game::descriptor::wire_span;
use crate::game::error::GameDecodeError;
use crate::game::table::RECV_TABLE;

/// The largest wire message any listed format can produce.
///
/// Computed rather than declared: [`largest_listed_message`] takes the
/// maximum of `wire_span(fields).max` over the table. A test pins it, so a
/// newly listed block that raises it fails loudly instead of silently
/// widening the reassembly bound.
pub const MAX_MESSAGE_WIRE_BYTES: u32 = 1086;

/// Reassembles whole messages from a stream of decrypted plaintext.
///
/// Sans-IO: [`push`](Self::push) takes bytes from wherever the caller got
/// them and [`next_message`](Self::next_message) yields messages. No socket, no clock, no key.
pub struct StreamDecoder {
    buf: Vec<u8>,
    /// Bytes at the front of `buf` already yielded, dropped by the next
    /// [`push`](Self::push) so a borrowed [`Message`] stays valid until then.
    consumed: usize,
    /// Whose wire numbering the stream is in.
    build: ProtocolBuild,
}

impl Default for StreamDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for StreamDecoder {
    /// Hand-written: the buffer is decrypted game plaintext; only its
    /// length is printed.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StreamDecoder")
            .field("buffered", &self.buffered())
            .field("build", &self.build)
            .finish_non_exhaustive()
    }
}

impl StreamDecoder {
    /// A decoder with an empty buffer, in the **canonical**
    /// numbering — the table's own; a session uses [`Self::for_build`].
    #[must_use]
    pub const fn new() -> Self {
        Self::for_build(ProtocolBuild::B38833)
    }

    /// A decoder for `build`'s wire numbering ([`super::build`]).
    #[must_use]
    pub const fn for_build(build: ProtocolBuild) -> Self {
        Self {
            buf: Vec::new(),
            consumed: 0,
            build,
        }
    }

    /// Appends decrypted plaintext, exactly as it came off the socket.
    ///
    /// A caller may push one byte at a time; the sender splits messages at
    /// arbitrary offsets anyway.
    pub fn push(&mut self, bytes: &[u8]) {
        self.compact();
        self.buf.extend_from_slice(bytes);
    }

    /// Bytes buffered and not yet decoded.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.buf.len().saturating_sub(self.consumed)
    }

    /// Decodes the next whole message, or `None` if the buffer holds only a
    /// prefix of one.
    ///
    /// `None` is *need more bytes*, not *end of stream* — there is no end-of-
    /// stream marker in this protocol.
    ///
    /// # Errors
    ///
    /// Every [`GameDecodeError`] except [`GameDecodeError::Cursor`], which is
    /// what `None` represents. **All of them are fatal to the connection**:
    /// with no length prefix there is no way to skip a message that failed, so
    /// a caller that sees an error must tear the connection down rather than
    /// call again.
    pub fn next_message(&mut self) -> Option<Result<Message<'_>, GameDecodeError>> {
        // Decoded from the unconsumed tail, so the bytes of earlier messages
        // are dropped once per push rather than moved once per message.
        let rest = self.buf.get(self.consumed..).unwrap_or_default();
        if rest.is_empty() {
            return None;
        }

        // `Cursor` is `Clone` and reads from a fixed slice, so "retry from the
        // message start" is just: do not advance `consumed` unless the decode
        // succeeded.
        let mut cursor = Cursor::new(rest);
        match decode_for(self.build, &mut cursor) {
            Ok(message) => {
                self.consumed = self.consumed.saturating_add(cursor.position());
                Some(Ok(message))
            }
            // Truncated: a genuine prefix, and never an unbounded one -- see
            // this module's "Why the bound needs no check".
            Err(GameDecodeError::Cursor(_)) => None,
            Err(other) => Some(Err(other)),
        }
    }

    /// Drops the bytes of the messages already yielded.
    ///
    /// Deferred to [`Self::push`] because the [`Message`] that
    /// [`Self::next_message`] returns borrows the buffer.
    fn compact(&mut self) {
        if self.consumed > 0 {
            self.buf.drain(..self.consumed);
            self.consumed = 0;
        }
    }
}

/// The largest wire message the listed part of the table can produce, and
/// the opcode that produces it.
///
/// Exposed so a caller sizing a read buffer, or a future block's author,
/// can ask rather than assume.
#[must_use]
pub fn largest_listed_message() -> (u16, u32) {
    RECV_TABLE
        .iter()
        .filter(|format| format.is_decodable())
        .filter_map(|format| Some((format.opcode, wire_span(format.fields()).ok()?.max)))
        .max_by_key(|&(_, max)| max)
        .unwrap_or((0, 2))
}

#[cfg(test)]
mod tests {
    use super::{MAX_MESSAGE_WIRE_BYTES, StreamDecoder, largest_listed_message};
    use crate::game::decode::Field;
    use crate::game::descriptor::wire_span;
    use crate::game::error::GameDecodeError;
    use crate::game::table::RECV_TABLE;

    /// A plausible slice of an instance handover, built from the descriptor
    /// lists. Synthetic throughout.
    fn instance_load() -> Vec<u8> {
        let mut wire = Vec::new();
        // 408 `ManifestPhase` -- `{u8}`.
        wire.extend_from_slice(&408u16.to_le_bytes());
        wire.push(1);
        // 406 `ManifestChunk` -- `{arr8(1024)}`, twice.
        for chunk in 0..2u8 {
            wire.extend_from_slice(&406u16.to_le_bytes());
            wire.extend_from_slice(&64u16.to_le_bytes());
            wire.extend(std::iter::repeat_n(chunk, 64));
        }
        // 407 `ManifestComplete` -- `{u8, u16, u32}`.
        wire.extend_from_slice(&407u16.to_le_bytes());
        wire.push(1);
        wire.extend_from_slice(&2u16.to_le_bytes());
        wire.extend_from_slice(&128u32.to_le_bytes());
        // 405 `LoadMap` -- the message that places the player.
        // The community label is INSTANCE_LOAD_SPAWN_POINT.
        wire.extend_from_slice(&405u16.to_le_bytes());
        wire.extend_from_slice(&449u32.to_le_bytes());
        wire.extend_from_slice(&1500f32.to_le_bytes());
        wire.extend_from_slice(&(-3000f32).to_le_bytes());
        wire.extend_from_slice(&5u16.to_le_bytes());
        wire.push(0);
        wire.push(1);
        wire.extend_from_slice(&[0u8; 8]);
        // 427 `StartLocation` -- one u32, an inbound datum and
        // not the readiness signal the community name implies.
        wire.extend_from_slice(&427u16.to_le_bytes());
        wire.extend_from_slice(&3u32.to_le_bytes());
        // 398 `EnterWorld` -- no fields at all. This is the real
        // instance-load edge.
        wire.extend_from_slice(&398u16.to_le_bytes());
        wire
    }

    fn drain(decoder: &mut StreamDecoder) -> Vec<u16> {
        let mut seen = Vec::new();
        while let Some(result) = decoder.next_message() {
            seen.push(result.expect("every message must decode").opcode());
        }
        seen
    }

    /// The property that matters: **any** split of the stream yields the same
    /// messages in the same order. This is the observable half of
    /// that rule, checked at every one of the 200-odd
    /// byte boundaries rather than at a couple of plausible ones.
    #[test]
    fn any_split_of_a_stream_yields_the_same_messages() {
        let wire = instance_load();
        let expected = vec![408u16, 406, 406, 407, 405, 427, 398];

        let mut whole = StreamDecoder::new();
        whole.push(&wire);
        assert_eq!(drain(&mut whole), expected, "one push");

        for split in 0..=wire.len() {
            let mut decoder = StreamDecoder::new();
            decoder.push(&wire[..split]);
            let mut seen = drain(&mut decoder);
            decoder.push(&wire[split..]);
            seen.extend(drain(&mut decoder));
            assert_eq!(seen, expected, "split at {split}");
        }

        // And the worst case: one byte at a time, which is what a sender that
        // flushes mid-field looks like in the limit.
        let mut decoder = StreamDecoder::new();
        let mut seen = Vec::new();
        for byte in &wire {
            decoder.push(std::slice::from_ref(byte));
            seen.extend(drain(&mut decoder));
        }
        assert_eq!(seen, expected, "one byte at a time");
        assert_eq!(decoder.buffered(), 0);
    }

    /// Decoding the messages of one push moves no bytes: the buffer is
    /// compacted once, by the next push, not once per message.
    #[test]
    fn decoding_one_push_moves_no_bytes_until_the_next_push() {
        let wire = instance_load();
        let mut decoder = StreamDecoder::new();
        decoder.push(&wire);
        let mut messages = 0usize;
        while let Some(result) = decoder.next_message() {
            result.expect("every message must decode");
            messages += 1;
            assert_eq!(decoder.buf.len(), wire.len(), "after message {messages}");
        }
        assert_eq!(messages, 7);
        assert_eq!(decoder.buffered(), 0);

        decoder.push(&398u16.to_le_bytes());
        assert_eq!(decoder.buf.len(), 2, "the push dropped the decoded bytes");
        assert_eq!(drain(&mut decoder), vec![398]);
    }

    /// The fields survive reassembly, not just the opcodes.
    #[test]
    fn a_message_split_mid_field_reassembles_its_payload() {
        let mut wire = 406u16.to_le_bytes().to_vec();
        wire.extend_from_slice(&300u16.to_le_bytes());
        wire.extend(std::iter::repeat_n(0xABu8, 300));

        let mut decoder = StreamDecoder::new();
        decoder.push(&wire[..7]);
        assert!(
            decoder.next_message().is_none(),
            "four payload bytes is not enough"
        );
        decoder.push(&wire[7..]);
        let message = decoder
            .next_message()
            .expect("now complete")
            .expect("decodes");
        match message.fields.as_slice() {
            [Field::Array { elements, .. }] => {
                assert_eq!(elements.len(), 300);
                assert!(elements.iter().all(|&b| b == 0xAB));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// The bound that makes retry-from-the-start safe, checked rather than
    /// argued: over **every prefix of every listed format**, a decoder
    /// that yields nothing is holding strictly fewer bytes than that message's
    /// own static maximum. A peer therefore cannot grow the buffer without
    /// bound by never completing a message.
    #[test]
    fn a_pending_message_can_never_exceed_its_own_maximum() {
        for format in RECV_TABLE.iter().filter(|f| f.is_decodable()) {
            let max = wire_span(format.fields()).expect("well-formed").max;
            let wire = longest_message(format.opcode, format.fields());
            assert_eq!(
                u32::try_from(wire.len()).expect("small"),
                max,
                "opcode {} synthesised to the wrong length",
                format.opcode
            );
            for split in 0..wire.len() {
                let mut decoder = StreamDecoder::new();
                decoder.push(&wire[..split]);
                assert!(
                    decoder.next_message().is_none(),
                    "opcode {} decoded from a {split}-byte prefix",
                    format.opcode
                );
                assert!(
                    u32::try_from(decoder.buffered()).expect("small") < max,
                    "opcode {} buffered {} against a maximum of {max}",
                    format.opcode,
                    decoder.buffered()
                );
            }
            let mut decoder = StreamDecoder::new();
            decoder.push(&wire);
            assert_eq!(
                decoder
                    .next_message()
                    .expect("complete")
                    .expect("decodes")
                    .opcode(),
                format.opcode
            );
            assert_eq!(decoder.buffered(), 0);
        }
    }

    /// Builds the **longest** admissible message for a descriptor list:
    /// `count = param` everywhere, `param - 1` units for a string.
    fn longest_message(opcode: u16, fields: &[u32]) -> Vec<u8> {
        use crate::game::descriptor::{Descriptor, FieldKind};

        let mut out = opcode.to_le_bytes().to_vec();
        let mut index = 0usize;
        let mut group: Option<(usize, u32)> = None;
        loop {
            while index < fields.len() {
                let d = Descriptor::new(fields[index]);
                match d.kind().expect("the table validates") {
                    FieldKind::Dword | FieldKind::Vec1 => out.extend_from_slice(&[0; 4]),
                    FieldKind::Vec2 => out.extend_from_slice(&[0; 8]),
                    FieldKind::Vec3 => out.extend_from_slice(&[0; 12]),
                    FieldKind::Int | FieldKind::Blob => {
                        let n = usize::try_from(d.param()).expect("small");
                        out.extend(std::iter::repeat_n(0u8, n));
                    }
                    FieldKind::WStr => {
                        let units = u16::try_from(d.param().saturating_sub(1)).expect("bounded");
                        out.extend_from_slice(&units.to_le_bytes());
                        out.extend(std::iter::repeat_n(
                            0u8,
                            usize::from(units).saturating_mul(2),
                        ));
                    }
                    FieldKind::ArrayHeader => {
                        let count = d.param();
                        out.extend_from_slice(
                            &u16::try_from(count).expect("bounded").to_le_bytes(),
                        );
                        let n = usize::try_from(count.saturating_mul(d.element_bytes()))
                            .expect("small");
                        out.extend(std::iter::repeat_n(0u8, n));
                        index = index.saturating_add(1);
                    }
                    FieldKind::ArrayData => unreachable!("consumed with its header"),
                    FieldKind::Repeat => {
                        out.push(u8::try_from(d.param()).expect("bounded"));
                        group = Some((index.saturating_add(1), d.param()));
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

    /// Pins the reassembly bound so a newly listed block that raises it
    /// has to say so.
    #[test]
    fn the_reassembly_bound_is_the_tables_own_worst_case() {
        let (opcode, max) = largest_listed_message();
        assert_eq!(max, MAX_MESSAGE_WIRE_BYTES);
        // the creation-complete message, not the 1 KiB manifest chunk: 392 is
        // `{blob(16), wstr[20], u16, arr8(1024)}`, so its array's 1026 bytes
        // sit on top of 58 bytes of fixed fields.
        assert_eq!(opcode, 392, "the character-create complete message");
        assert!(max > 1028, "wider than 406's arr8(1024) alone");
    }

    /// An error is fatal, and the buffer is deliberately not advanced past the
    /// message that produced it: there is no length prefix, so there is no
    /// byte to resume at.
    #[test]
    fn an_undecodable_message_does_not_advance_the_stream() {
        let mut decoder = StreamDecoder::new();
        // 79 is one of the five numbers no block registers. Every registered
        // opcode now has a descriptor list, so this is the undecodable input a
        // server can still send.
        decoder.push(&79u16.to_le_bytes());
        decoder.push(&[0u8; 8]);
        let before = decoder.buffered();
        assert!(matches!(
            decoder.next_message(),
            Some(Err(GameDecodeError::UnregisteredOpcode { opcode: 79 }))
        ));
        assert_eq!(decoder.buffered(), before, "nothing was skipped");
    }
}
