//! The message layer: `CtoA` encode and `AtoC` decode, as **pure functions
//! over byte buffers**.
//!
//! No socket, no crypto, no I/O, no framing, no clock. Handed a slice of
//! decrypted plaintext, [`AtoC::decode`] yields one message; handed a message,
//! [`CtoA::encode`] appends its bytes to a buffer the caller owns. Keying,
//! and everything that has a key in it, is [`crate::crypto`]'s.
//!
//! [`summary`] is the one module here that is not part of that codec. The
//! character summary is a **packed C struct nested inside one field** of
//! `AtoC 7` and `CtoA 9`, not a message and not descriptor-encoded, so it
//! has its own layout, its own version gate and its own error type. It lives
//! beside the codec because the same blob crosses in both directions.
//!
//! # Redaction, scoped to this module
//!
//! **Bearer tokens and account identifiers, not credentials; redact for
//! impersonation and correlation, not secrecy.**
//!
//! That is **`msg`'s line, not the crate's**. It is exactly right here and
//! false one module over. The test is not *"derived from what, and is it
//! reversible?"*: both GUIDs are portal-issued, arrive already opaque and are
//! transformed by nothing, so there is nothing to invert. That does not make
//! them safe to log: [`GameToken`] is credential-equivalent for its lifetime,
//! and [`UserId`] is a permanent account identifier, which an *"is it secret?"*
//! test waves straight through.
//!
//! **Which fields are redacted and why is [`crate`]'s canonical table** —
//! four of its five rows are this module's ([`GameToken`], [`UserId`],
//! [`UserName`] and [`ComputerName`], [`MachineId`]) and it is not restated
//! here. Anything added goes there.
//!
//! Two decisions *are* this module's, because they are about what its data
//! is rather than about a category:
//!
//! | | |
//! |---|---|
//! | `Password` / `OtpCode` | **no** — no password here (`CtoA 3`'s digest: below) |
//! | `Opaque<'a>` and the no-`len()` rule | **not load-bearing** — a [`Guid`] is fixed 16 bytes and leaks nothing by length |
//!
//! The send opcodes carrying a `blob(20)` SHA-1 digest are **3, 5 and 25**, and
//! none of them appears on the login route. Credentials terminate at transport
//! A, over HTTPS.
//!
//! ⚠ **The second row's reason is about `Guid`, not about this crate.** It
//! is not load-bearing *because a `Guid` is fixed 16 bytes and leaks
//! nothing by length* — a fact about the value, which does not transfer to a
//! key. [`crate::crypto`] re-derives it rather than inheriting it.
//!
//! ## The condition that reverses all of this
//!
//! > **If this module ever implements change-password or account creation,
//! > opcodes 3, 5 and 25 bring credential material into it and this entire
//! > answer stops applying** — the redaction table above, the *"no
//! > `Password` type"* row, and the credential-confinement half of the
//! > argument for the crate existing all lapse together.
//!
//! It is written here because a condition that invalidates a decision is only
//! useful where the decision is. **It has fired for opcode 3:**
//! [`crate::msg::ctoa::AccountCreateByKey`] encodes the client's password
//! digest raw (offline only); its hand-written `Debug` omits the digest, and
//! the crate's redaction table carries the row. Opcodes 5 and 25 are not
//! encoded. The trigger is **unrelated to** the `msg`/`crypto` split — it
//! would fire whether or not the sibling existed.
//!
//! # Where the transport seam is
//!
//! Everything below the message is left to a driver, and the seam is the
//! [`Cursor`](eden_core::Cursor) / `Vec<u8>` pair rather than a trait:
//!
//! | Not here | Where it goes |
//! |---|---|
//! | The DH key agreement and RC4 keying | [`crate::crypto`], a sibling module |
//! | TCP | the transport, outside this crate |
//! | The 16-byte pre-protocol header and the two raw handshake frames | **here**, in [`handshake`] — cleartext framing is this module's by [`crate::crypto`]'s "Framing" rule |
//! | Resumable framing across partial socket reads | In this crate; which module, see below. Either way `msg` supplies the same thing: `Cursor` is `Clone`, so a driver snapshots before [`AtoC::decode`] and restores on [`AtoCError::Cursor`] |
//! | The ~120 s heartbeat's clock | the driver. [`CtoA::Ping`] encodes a timestamp it is handed |
//! | `AtoC 23` chunk accumulation, decompression, CRC32, file id 10 | the driver — it touches the filesystem |
//! | Transaction bookkeeping, which reply answers which request | one layer up; every message here carries its `trans` verbatim |
//!
//! **The one rule the seam must honour:** the wire has **no length prefix and
//! no delimiter**, so a message that cannot be decoded cannot be skipped
//! either. That is why [`atoc`] decodes all 32 registered opcodes.
//!
//! ## Where framing lands, and the observable that decides it
//!
//! The rule: framing goes in [`crate::crypto`] **if frame
//! boundaries sit inside the encrypted stream**, in `msg` **if they are
//! readable in the clear**, and **never a third module**.
//!
//! The reason it cannot be a third module is structural rather than
//! stylistic: **RC4 is a stateful stream cipher, so the resumption point of a
//! partial read *is* the keystream position.** A resumable decoder and the
//! cipher would then share one piece of mutable state that cannot be split,
//! and a boundary drawn through shared mutable state is not a boundary.
//!
//! So the observable settles it, and nothing here picks a side in advance. What `msg` commits
//! to either way is what the seam table above says: a `Clone` cursor and an
//! error type whose truncation case is distinguishable from every other.
//!
//! # Testability, which is the property this module exists to keep
//!
//! The load-bearing property is that **login is testable as a pure
//! state machine over byte buffers, with no server**. Nothing in this module
//! can open a socket or hold a key: the crate names `eden-core` and
//! `thiserror` and nothing else, and the module boundary is
//! what keeps that true once `crypto` lands beside it. A test here that
//! needed a network connection would be a design failure, not a test.
//!
//! Names are the client's own. Headquarter's `opcodes.h` and GWCA's `Opcodes.h` are one source,
//! and both carry the same two errors — `AtoC 20` is not `FRIEND_STREAM_END` and `AtoC 38` is
//! not `SERVER_RESPONSE`. Both are named as the client names them here, and both carry the
//! correction in their own docs.
//!
//! Source: the `CtoA 41` field names `map_type` and `region` are Headquarter's (MIT, credited in
//! `NOTICE`), carried as identifiers in [`ctoa`]. `district` was Headquarter's name for the
//! territory word. GWCA's `Opcodes.h` is named above only as a source of two errors (nothing
//! taken).

pub mod atoc;
pub mod ctoa;
pub mod error;
pub mod handshake;
pub mod summary;
pub mod types;
pub mod wire;

pub use atoc::{AtoC, NET_SUCCESS};
pub use ctoa::{CtoA, PORTAL_CLIENT_KIND};
pub use error::{AtoCError, CtoAError};
pub use summary::{CharacterSummary, CharacterSummaryError, PieceDye};
pub use types::{ComputerName, GameToken, Guid, MachineId, NetAddress, UserId, UserName};
pub use wire::PROVENANCE_MASK;

#[cfg(test)]
mod tests {
    use super::atoc::{AtoC, opcode as recv};
    use super::ctoa::{
        AccountLoginPortal, CharacterSelect, CtoA, RequestGameInstance, Unnamed1, Unnamed2,
        opcode as send,
    };
    use super::types::{ComputerName, GameToken, Guid, MachineId, UserId, UserName};
    use eden_core::Cursor;

    /// The login route, driven end to end over
    /// byte buffers with no server, no socket and no key.
    ///
    /// This test *is* the load-bearing property, and it is the
    /// reason `msg` is a module of its own rather than a region of one. If it
    /// ever needs a connection, the boundary has failed.
    #[test]
    fn the_login_route_runs_as_a_state_machine_over_byte_buffers() {
        let user = UserId::new(Guid::new([0x11; 16]));
        let token = GameToken::new(Guid::new([0x22; 16]));
        let user_name = UserName::new("username".to_owned());
        let computer_name = ComputerName::new("COMPANY-07".to_owned());
        let machine = MachineId::new(Guid::new([0xCD; 16]));

        // 0. The two "first real messages": the environment names, then the
        //    build id and the persisted install fingerprint. Neither carries
        //    a transaction id and neither carries a credential.
        let sent = CtoA::Unnamed1(Unnamed1 {
            user_name: &user_name,
            computer_name: &computer_name,
        })
        .to_vec(false)
        .expect("the environment message must encode");
        assert_eq!(u16::from_le_bytes([sent[0], sent[1]]), send::UNNAMED_1);

        let sent = CtoA::Unnamed2(Unnamed2 {
            build_id: 38881,
            machine_id: &machine,
        })
        .to_vec(false)
        .expect("the fingerprint message must encode");
        assert_eq!(u16::from_le_bytes([sent[0], sent[1]]), send::UNNAMED_2);
        assert_eq!(
            &sent[2..6],
            &38881u32.to_le_bytes(),
            "the leading int32 is the build id, not a transaction id"
        );

        // 1. The client presents the portal's (userId, gameToken) pair.
        let sent = CtoA::AccountLoginPortal(AccountLoginPortal {
            trans: 1,
            user_id: &user,
            game_token: &token,
            character_name: "",
        })
        .to_vec(false)
        .expect("the login message must encode");
        assert_eq!(u16::from_le_bytes([sent[0], sent[1]]), 56);

        // 2. The server answers with account info, then one message per
        //    character, then a status -- back to back in one buffer, because
        //    there is no framing between them.
        let mut inbound = Vec::new();
        inbound.extend_from_slice(&account_info(1));
        inbound.extend_from_slice(&character(1, "Synthetic Alpha", 449));
        inbound.extend_from_slice(&character(1, "Synthetic Beta", 4));
        inbound.extend_from_slice(&email_status(1));

        let mut cur = Cursor::new(&inbound);
        let mut characters = Vec::new();
        while !cur.is_empty() {
            match AtoC::decode(&mut cur).expect("every message must decode") {
                AtoC::AccountInfo(a) => assert_eq!(a.territory, 2),
                AtoC::CharacterListData(c) => characters.push(c.name),
                AtoC::AccountEMailStatus(s) => assert_eq!(s.status, 1),
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(characters, vec!["Synthetic Alpha", "Synthetic Beta"]);

        // 3. Selection is by NAME, never by the Guid the list also carried.
        let sent = CtoA::CharacterSelect(CharacterSelect {
            trans: 6,
            name: "Synthetic Alpha",
        })
        .to_vec(false)
        .expect("selection must encode");
        assert_eq!(
            u16::from_le_bytes([sent[0], sent[1]]),
            send::CHARACTER_SELECT
        );

        // 4. Request an instance, and read the handoff out of the reply.
        let sent = CtoA::RequestGameInstance(RequestGameInstance {
            trans: 7,
            map_type: 0,
            map_id: 449,
            region: 2,
            territory: 0,
            language: 0,
        })
        .to_vec(false)
        .expect("the instance request must encode");
        assert_eq!(sent.len(), 26);

        let reply = redirect(7, 449, 6112, [203, 0, 113, 7]);
        let mut cur = Cursor::new(&reply);
        match AtoC::decode(&mut cur).expect("the redirect must decode") {
            AtoC::RedirectClientResponse(r) => {
                assert_eq!(r.trans, 7, "pairs with the request");
                assert_eq!(r.map_id, 449, "the same map id as the request");
                assert_eq!(
                    r.address.socket_addr().expect("AF_INET").to_string(),
                    "203.0.113.7:6112"
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(cur.is_empty());
    }

    // --- Synthetic server bytes. Every one is built from the field table.

    fn wstr(s: &str) -> Vec<u8> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut out = u16::try_from(units.len()).unwrap().to_le_bytes().to_vec();
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out
    }

    fn arr(bytes: &[u8]) -> Vec<u8> {
        let mut out = u16::try_from(bytes.len()).unwrap().to_le_bytes().to_vec();
        out.extend_from_slice(bytes);
        out
    }

    fn account_info(trans: u32) -> Vec<u8> {
        let mut out = recv::ACCOUNT_INFO.to_le_bytes().to_vec();
        out.extend_from_slice(&trans.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes()); // ETerritory
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&[0x11; 16]); // account Guid
        out.extend_from_slice(&[0x33; 16]); // character Guid
        out.extend_from_slice(&8u32.to_le_bytes()); // net billing info
        out.extend_from_slice(&arr(&[1, 0, 0, 0])); // one access-feature
        out.push(0);
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    fn character(trans: u32, name: &str, last_outpost: u32) -> Vec<u8> {
        let mut out = recv::CHARACTER_LIST_DATA.to_le_bytes().to_vec();
        out.extend_from_slice(&trans.to_le_bytes());
        out.extend_from_slice(&[0x44; 16]);
        out.extend_from_slice(&super::NET_SUCCESS.to_le_bytes());
        out.extend_from_slice(&wstr(name));
        // The summary is opaque here; only its length is this layer's
        // business. `last_outpost` lives inside it and is decoded elsewhere.
        let mut summary = vec![0u8; 62];
        summary[..4].copy_from_slice(&last_outpost.to_le_bytes());
        out.extend_from_slice(&arr(&summary));
        out
    }

    fn email_status(trans: u32) -> Vec<u8> {
        let mut out = recv::ACCOUNT_EMAIL_STATUS.to_le_bytes().to_vec();
        out.extend_from_slice(&trans.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out
    }

    fn redirect(trans: u32, map_id: u32, port: u16, quad: [u8; 4]) -> Vec<u8> {
        let mut out = recv::REDIRECT_CLIENT_RESPONSE.to_le_bytes().to_vec();
        out.extend_from_slice(&trans.to_le_bytes());
        out.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // mapToken
        out.extend_from_slice(&map_id.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes()); // AF_INET
        out.extend_from_slice(&port.to_be_bytes()); // network order
        out.extend_from_slice(&quad);
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(&0xdead_beefu32.to_le_bytes()); // playerToken
        out
    }
}
