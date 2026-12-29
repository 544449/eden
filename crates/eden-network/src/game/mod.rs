//! The game-server wire codec: framing, the message format tables, and the
//! `StoC` opcode dispatch.
//!
//! The second socket of a session, opened to the address
//! `AtoC 9 GameServerInfo` hands back, carrying the gameplay. Everything here
//! is a pure function over byte buffers: no socket, no clock, no key.
//! # The codec in one screen
//!
//! ```text
//! u16 opcode_le                 // (0x8000 | id) outbound when the provenance
//!                               // bit is set; bare id inbound, always
//! <fields, descriptor order, byte-aligned, little-endian, no padding>
//! ```
//!
//! No length prefix, no delimiter, no per-message header, no batching
//! envelope: a message's extent follows from the descriptor list registered for
//! the opcode just read.
//!
//! The game and account connections use the same codec grammar with a different
//! protocol number, encryption setup and message table.
//! `crates/eden-account/src/msg/` reads its 32 opcodes by hand; 482 opcodes
//! here are table-driven.
//!
//! # Layout
//!
//! | Module | What it owns |
//! |---|---|
//! | [`connect`] | the 64-byte connect header, the two pre-encryption raw frames, the mode switch |
//! | [`descriptor`] | the descriptor grammar, both size models, the registration-time invariants |
//! | [`table`] | the 482-opcode receive table — generated, see below; build 38833's numbering |
//! | [`build`] | per-build wire numbering, selected by the connect header's `build_id`; unknown builds refused |
//! | [`opcode`] | the named opcodes, both directions — the one place the numbers are written |
//! | [`chat`] | `93` chunks + `94`–`97` finalizes → one chat message; Eden's cap on the accumulator |
//! | [`mod@decode`] | the receive walker |
//! | [`mod@encode`] | the send walker |
//! | [`stream`] | reassembly across arbitrary byte splits |
//! | [`error`] | the two domain errors |
//! | [`session`] | the instance-load state machine: `Event` in, `Action` out, no socket |
//! | [`instance`] | `405`'s decoded payload |
//! | [`map_join`] | the asset manifest (`408`/`406`/`407`) and the map id ↔ map file join |
//! | [`typed`] | ~40 `StoC` opcodes as plain data: load, clock, agents, movement, appearance, ping |
//! | [`ctos`] | the `CtoS` ping, disconnect and move order |
//! | [`creation`] | the character-creation `CtoS` encoders and `StoC` decoders |
//! | [`mock`] | a scripted game server, sans-IO, for offline runs |
//! | [`replay`] | the loopback and byte-transcript harnesses |
//!
//! # Framing and encryption
//!
//! The messages are inside RC4; see [`stream`]'s docs. This module tree is
//! handed decrypted plaintext, holds no key and names no cipher. A driver above
//! it owns the two RC4 contexts, receive and send, keyed from the same 20 bytes.
//!
//! # What is implemented
//!
//! - The whole codec: all ten field kinds, both walkers, both size models,
//!   resumable reassembly and the error types.
//! - The whole opcode registry: 482 rows indexed by opcode, each with its
//!   message name and field count, and the five unregistered holes.
//! - Descriptor lists for all 482 registered opcodes. Every row states where its
//!   list comes from ([`table::FieldSource`]); 140, 146 and 260 come from
//!   Headquarter's `packets.c`. Many rows describe an older build than the
//!   current game, and 140 and 146 are known to have grown.
//! - The load order of an instance, in [`session`]; a codec says nothing about
//!   ordering.
//!
//! # What is not implemented
//!
//! - The `CtoS` send formats beyond the ones Eden sends
//!   ([`ctos::send_format`]); [`fn@encode`] takes its descriptor list from its
//!   caller.
//! - Timing: no clock and no timer anywhere in this tree. `CtoS 147`
//!   (`MISSION_REQUEST_PREFETCH_MANIFEST`) answers `415 PrefetchBatch` and is
//!   not a heartbeat. The game ping is server-driven: [`session`] answers
//!   `StoC 12` with `CtoS 9`.
//! - Field meanings beyond [`typed`]; those of 406, 26, 353, 318, 243 and 415
//!   are not known.
//! - [`error::GameDecodeError::UnknownFormat`] is what a row without a list
//!   reads, and it is fatal; see its docs.
//!
//! # Tests of the lists
//!
//! `every_field_list_matches_the_clients_fmt_count` catches a dropped or
//! duplicated descriptor. [`send_table`] (`CtoS`) holds the send side; its
//! `tests.rs` checks the table against itself.
//!
//! # Sources
//!
//! | Source | What was taken |
//! |---|---|
//! | **Headquarter** `code/client/packets.c` (5f21236, MIT) | the three [`table::FieldSource::Headquarter`] descriptor lists (140, 146, 260) |
//!
//! **Descriptor lists, not names.** [`table`] lists the opcodes where a name
//! differs from the one Headquarter's `opcodes.h` and GWCA's `Opcodes.h` give;
//! those are carried beside the used name, see
//! [`table::Format::contradicted_name`].
//!
//! # Redaction
//!
//! Player names, account GUIDs and character GUIDs are personal data;
//! `crates/eden-account/src/lib.rs` holds the canonical table of what is
//! redacted and why, and it is cited rather than restated.
//!
//! Two things follow for this module tree, both of them structural rather than
//! a matter of discipline:
//!
//! - **No error variant can carry payload bytes.** Every [`error`] variant is
//!   `Copy` and holds numbers — offsets, counts, bounds, descriptors — so a
//!   diagnostic cannot leak a name or a GUID even by accident.
//! - **No message field is ever formatted.** [`decode::Field`] borrows the
//!   wire bytes and derives `Debug`, so a caller that prints a whole
//!   [`decode::Message`] prints byte arrays. That is loud rather than
//!   deceptive: a `Display` that rendered a `wstr` as text would be the shape
//!   that leaks quietly. Callers that need a player name take it out of the
//!   field deliberately, at which point the crate's redaction table applies to
//!   them.
//!
//! [`connect::GameConnectHeader`] holds personal data directly — both GUIDs,
//! in the clear, before any cipher exists — and its `Debug` redacts them.
//! [`typed::PlayerName`] (`89`'s character name) is the other, and its
//! `Debug` prints a length only.

pub mod build;
pub mod chat;
pub mod config;
pub mod connect;
pub mod creation;
pub mod ctos;
pub mod decode;
pub mod descriptor;
pub mod encode;
pub mod error;
pub mod instance;
pub mod map_join;
pub mod mock;
pub mod opcode;
pub mod replay;
pub mod send_table;
pub mod session;
pub mod stream;
pub mod table;
pub mod typed;

pub use build::{ProtocolBuild, SendBuild, UnknownBuild};
pub use connect::{GameConnectHeader, RawFrame};
pub use decode::{Field, Message, decode, decode_for};
pub use descriptor::{Descriptor, FieldKind};
pub use encode::{PROVENANCE_MASK, encode};
pub use error::{GameDecodeError, GameEncodeError};
pub use opcode::{CtosOpcode, StocOpcode};
pub use session::{
    Action, Event, GameSession, GameSessionConfig, GameSessionError, MapLoad, Phase,
};
pub use stream::StreamDecoder;
pub use table::{Block, FieldSource, Format, RECV_TABLE, UNREGISTERED, find_recv};
pub use typed::{AgentCreate, AgentId, Coord, EncodedText, GameMessage, PlayerName, TypedError};

#[cfg(test)]
mod tests {

    use super::descriptor::{unpacked_size, wire_span};

    use super::table::RECV_TABLE;

    /// The character-block rows an agent is drawn from, checked by width.
    ///
    /// The field count pins each list's length
    /// (`descriptor::tests::every_field_list_matches_the_clients_fmt_count`)
    /// but not a descriptor listed at the wrong width (`0x404` for `0x104`), so
    /// this one checks widths against the record length of a packet logger's
    /// table (the Headquarter lineage). That lineage declares an array's count
    /// prefix as four bytes where the wire has two, so the relation is
    /// `align4(wire.max + 2 * arrays) == record length`.
    ///
    /// The unpacked size is not given by that number and is not asserted
    /// against it; see `descriptor` on the two sizes.
    #[test]
    fn the_appearance_opcodes_carry_both_size_models() {
        // (opcode, wire min, wire max, arrays, the logger's record length, unpacked)
        let expected: [(usize, u32, u32, u32, Option<u32>, u32); 11] = [
            // AcctNameData: wstr[32] then six dwords.
            (48, 28, 90, 0, Some(92), 92),
            // ClassMonster: six dwords, two 1-byte slots, then the name.
            (86, 30, 44, 0, Some(44), 52),
            // ClassMonsterComposite: class id + arr32[8] of `.dat` file ids.
            (87, 8, 40, 1, Some(44), 44),
            // ClassPlayer: the appearance word, then wstr[32].
            (89, 25, 87, 0, Some(88), 92),
            (109, 14, 14, 0, Some(16), 16), // EquipInitMonster: two slots
            (110, 42, 42, 0, Some(44), 44), // EquipInitPlayer: nine slots
            (111, 14, 14, 0, None, 16),     // EquipUpdate
            (154, 10, 10, 0, Some(12), 12), // MonsterUniqueAdj: the scale word
            (155, 8, 70, 0, Some(72), 72),  // MonsterUniqueName
            (166, 8, 8, 0, Some(8), 16),    // NotifyProfessions
            (190, 6, 6, 0, None, 8),        // ReloadPlayerComposite
        ];
        for (opcode, min, max, arrays, record_len, unpacked) in expected {
            let format = &RECV_TABLE[opcode];
            assert!(format.is_decodable(), "opcode {opcode} is decodable");
            let span = wire_span(format.fields()).expect("well-formed");
            assert_eq!(span.min, min, "opcode {opcode} wire min");
            assert_eq!(span.max, max, "opcode {opcode} wire max");
            assert_eq!(
                unpacked_size(format.fields()).expect("well-formed"),
                unpacked,
                "opcode {opcode} unpacked"
            );
            if let Some(len) = record_len {
                let pack = max + 2 * arrays;
                assert_eq!(
                    pack.div_ceil(4) * 4,
                    len,
                    "opcode {opcode}: align4(pack) must reproduce the logger's record length"
                );
            }
        }

        // 87's payload carries the geometry, so its list is asserted literally:
        // an array header of eight dwords and its data descriptor.
        assert_eq!(RECV_TABLE[87].fields(), &[0x404, 0x82b, 0x006]);
        assert_eq!(RECV_TABLE[87].name(), "ClassMonsterComposite");
    }
}
