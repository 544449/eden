//! The persistent account link (`CtoA`/`AtoC`): its message codec, and the
//! seam for its key agreement.
//!
//! Two modules, and the boundary between them is a rule rather than a filing
//! convention:
//!
//! | Module | Holds | State |
//! |---|---|---|
//! | [`msg`] | `CtoA` encode and `AtoC` decode, as pure functions over byte buffers; the cleartext handshake frames | **implemented** |
//! | [`crypto`] | the link's Diffie–Hellman key agreement and RC4 keying | **implemented** — no socket; one OS entropy call, for the private exponent |
//! | `mock` | `MockAuthServer`, a loopback auth-server peer — bytes in, bytes out — built from the protocol independently of [`msg`]'s encoder and [`crypto`]'s keying | `cfg(test)` or feature `mock-server`; a test utility, never a client |
//!
//! **There is no login state machine here:
//! one auth engine, and it is `eden-client`'s `Session`** (it reproduces
//! retail's send order byte-exactly). What lives here is what the engine and
//! the transport need — the handshake codec, `CtoA 22`, [`msg::AtoC::trans`]
//! and the mock that checks the engine's bytes.
//!
//! The split exists to keep [`msg`] independently testable: the
//! load-bearing property is that login is a **pure state machine over byte
//! buffers with no server**, and a module holding a private exponent is not
//! that. It also keeps *"which code can see key material"* a one-module
//! lookup, which is the same shape of argument that put this link in its own
//! crate rather than in `eden-portal`.
//!
//! # What this link is, and what it is not
//!
//! *"Auth"* is a **misnomer for what the link carries**. The link stays open
//! for the whole session and is consulted at every character and map
//! transition. It is **not a phase Eden passes through and closes.**
//!
//! The link has an explicit teardown (`CtoA 13`). The message names say what it
//! is for: friends status and location, account settings, character list, shop
//! promotion bits, player status, guild hall. **Those are account and social
//! services, not authentication** — which is why the crate is `eden-account`
//! and not `eden-auth`.
//!
//! # What must be redacted, and why — the canonical table
//!
//! **This is the crate's one statement of it**; [`msg`] and [`crypto`] cite it rather than
//! restating it, and anything added goes in this table.
//!
//! It is organised by **why**, not by which types exist, and that is the
//! point: a `redacted_newtype!` list can be extended by anyone, but only the
//! reason tells the next person whether a new field belongs.
//!
//! | Category | Field | Harm | Where |
//! |---|---|---|---|
//! | bearer | `gameToken` | impersonation for its lifetime | [`msg`] |
//! | correlating, publisher-scope | `userId` | correlation within the publisher's namespace | [`msg`] |
//! | correlating PII, **OS-scope** | `userName`, `computerName` | correlation **outside** the publisher's namespace | [`msg`] |
//! | **durable device fingerprint** | `machineId` | correlation that survives a rename | [`msg`] |
//! | key material | the DH exponent, the RC4 key | decryption of the entire session | [`crypto`] |
//! | credential | `CtoA 3`'s password digest (a bare `[u8; 20]`, omitted by its `Debug`) | account takeover | [`msg`] |
//! | personal data | a character name, sent in `CtoA 7`, `8`, `9`, `10` and `56` (and `CtoA 9`'s summary, which carries client heap) | names a player; rendered, never logged (`Debug` shows the length) | [`msg`] |
//! | chat | `AtoC 12 PlayerWhisper`'s sender name and text; `AtoC 13 SendText`'s two strings (untyped by the client, so treated as chat); `AtoC 4`'s string and `AtoC 16`/`18` mail names and body | another player's name and words, published by one `{:?}` (`Debug` shows lengths) | [`msg`] |
//! | personal data, received | the names in `AtoC 7` (own characters), `10`/`11` (friends' account and character names), `32`/`33` (location updates) | names a player, as the row above | [`msg`] |
//! | opaque payloads | `AtoC 14`'s timed keys, `22`'s auth data, `39`'s receipt, `7`'s summary (client heap in its padding) | undecoded, so possibly key or credential material; `Debug` shows the length | [`msg`] |
//! | handoff | `AtoC 9`'s `map_token`, `player_token` and game-server `address`; `AtoC 8`'s `address` | presented to the game server as this player; the address locates the instance | [`msg`] |
//!
//! **The heading deliberately carries no count**: a count goes stale when a
//! row is added.
//!
//! ## Two of these are worse than `userId`, not more of the same
//!
//! **The OS-scope pair correlates outside the publisher's namespace.** A Windows
//! user name and computer name are the same values other software on that
//! machine logs. Leaking them does not merely link Eden sessions to each
//! other; it **joins Eden's logs to the logs of unrelated programs.** That is
//! a different harm from `userId`, not a larger amount of it.
//!
//! **`machineId` is durable by construction** — persisted to a 24-byte file
//! and reused across runs, regenerated only on a computer-name-hash
//! mismatch. It therefore **survives a rename that would change
//! `computerName`**, which makes it the strongest correlator in the crate.
//!
//! ## Why the rule is stated here and not per module
//!
//! Because **no single sentence covers all the rows**, and the sentence that
//! covers the first four is easy to quote as though it did. The redaction
//! rule gives [`msg`] its line verbatim — *bearer tokens and account
//! identifiers, not credentials; redact for impersonation and correlation,
//! not secrecy* — and it is exactly right **there**. It is not this crate's
//! line: **key material is a category the line's own test waves straight
//! through**, being neither a bearer token nor an identifier and secret in
//! the plain sense the line declines.
//!
//! The table also outgrows the rule's *wording* in the other direction.
//! Rows 3 and 4 are neither bearer tokens nor account
//! identifiers and none of them is secret — so the noun clause misses them
//! and an *"is it secret?"* test clears them — while the **reason** clause
//! covers them exactly. **The deciding property is bearer-or-correlation,
//! never derivability or secrecy.**
//!
//! Two further judgements stop at [`msg`]'s edge and must be **re-derived,
//! not inherited** — the `Opaque<'a>` / no-`len()` rule and the absence of a
//! `Password` type. Both rest on facts about `msg`'s data rather than on
//! anything about the crate, and both are stated in [`crypto`]'s docs, where
//! the work that must re-derive them will be.
//!
//! # Open seams
//!
//! - **[`crypto`] draws a live private exponent.**
//!   DH over the client's embedded 512-bit group, then RC4 in both directions.
//!   **Nothing in this crate opens a socket**, and the manifest — `eden-core`,
//!   `thiserror`, `crypto-bigint` and `getrandom`, nothing else — is what
//!   makes that checkable rather than asserted: the absence of a transport
//!   edge, not a count of crates.
//!
//!   `getrandom` is the second admission and it is confined the same way:
//!   admitted to this crate and no other, for
//!   [`crypto::PrivateExponent::random`] and nothing else — `rand` and
//!   `rand_core` remain refused everywhere. It draws OS entropy through a local
//!   syscall and dials nothing out, so the no-socket property above is
//!   unchanged.
//!
//!   The 512-bit arithmetic **is** pulled in: `crypto-bigint`: the modexp is a
//!   *primitive* and comes from a crate; the group, the key derivation order
//!   and the whitening are *wiring* and stay here. RC4 stays in-tree. What
//!   remains a seam is the connection reader over [`crypto::SessionCiphers`] —
//!   it is `eden-client`'s `Session`, the one auth engine, which holds the
//!   ciphers and its resumable reader together.
//! - **`eden-network` is a dev-dependency only**, for `mock`'s loopback test
//!   through the real `TcpTransport` and `ByteStream`. The normal manifest
//!   still names no transport, so *"nothing in this crate opens a socket"*
//!   holds and `eden-client`'s normal graph gains nothing.
//! - **`UserId` and `GameToken` are declared in [`msg::types`] and should not
//!   stay there.** The session-token types belong in `eden-core`, since
//!   this crate is a consumer outside `eden-portal`'s dependents. The rule
//!   is **promote the type to `eden-core`, not add
//!   `eden-account -> eden-portal`**; until then the declarations are
//!   duplicated.
//! - **`AUTH_CMSG 1` is not encoded.** See [`msg::ctoa`]'s "Which fifteen, and
//!   why not all 46".

#![forbid(unsafe_code)]

pub mod crypto;
#[cfg(any(test, feature = "mock-server"))]
pub mod mock;
pub mod msg;
