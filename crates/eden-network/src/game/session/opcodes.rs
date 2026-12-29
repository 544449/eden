//! The opcodes [`super::GameSession`] sequences on, re-exported by
//! `session`.
//!
//! Named constants rather than literals, defined from [`crate::game::opcode`]
//! (the one home of the numbers, whose variant names are checked against
//! `RECV_TABLE`'s names) and checked again by
//! `session::tests::every_sequencing_opcode_matches_its_rows_name`.
//! **Canonical numbers**: a session decodes in its build's wire
//! numbering and hands these out ([`crate::game::build`]).

use crate::game::opcode::{CtosOpcode, StocOpcode};

/// `ChapterMask` — first of the opening set.
///
/// The community labels and OpenTyria call it `INSTANCE_LOAD_HEAD`.
pub const STOC_CHAPTER_MASK: u16 = StocOpcode::ChapterMask.code();

/// `ConfigEnd` — second of the opening set.
///
/// OpenTyria calls it `INSTANCE_PLAYER_DATA_START` and uses it to *open* a
/// block that `394 CreationDataEnd` closes. Here it is a position in the
/// opening set, not a bracket.
pub const STOC_CONFIG_END: u16 = StocOpcode::ConfigEnd.code();

/// `Character` — third of the opening set, `{u32; wchar_t[20]}`.
pub const STOC_CHARACTER: u16 = StocOpcode::Character.code();

/// `MapData` — last of the opening set, and the trigger for
/// `CtoS 145`.
pub const STOC_MAP_DATA: u16 = StocOpcode::MapData.code();

/// `StartLocation` — the trigger for `CtoS 136`.
///
/// The last message of the `CtoS 145` reply set that precedes `CtoS 136`;
/// OpenTyria emits it from `HandleInstanceLoadRequestItems` immediately before
/// the manifest. **The manifest is not a precondition** —
/// `HandleInstanceLoadRequestSpawn` tests nothing at all — so the session does
/// not wait for `407`.
pub const STOC_START_LOCATION: u16 = StocOpcode::StartLocation.code();

/// `LoadMap` — the map and the spawn point.
pub const STOC_LOAD_MAP: u16 = StocOpcode::LoadMap.code();

/// `Reconnect` — a reconnect's opening, `409` + `381` + `405` in
/// one: the load needs no `145` / `136` / `144`.
pub const STOC_RECONNECT: u16 = StocOpcode::Reconnect.code();

/// `EnterWorld` — the simulation may start.
///
/// No `Advance` is sent before it; after it the tick runs continuously. **`242`
/// is not this edge** — it is `TeamToken`, and the community `INSTANCE_LOADED`
/// label is wrong. The session therefore does not act on 242 at all.
pub const STOC_ENTER_WORLD: u16 = StocOpcode::EnterWorld.code();

/// `Disconnect` — the server ending the session.
pub const STOC_DISCONNECT: u16 = StocOpcode::Disconnect.code();

/// The ping request — answered with `CtoS 9`
/// ([`crate::game::ctos::encode_ping_reply`]).
pub const STOC_PING_REQUEST: u16 = StocOpcode::PingRequest.code();

/// `Redirect` — the server handing the connection to another
/// instance.
pub const STOC_REDIRECT: u16 = StocOpcode::Redirect.code();

/// `CtoS 145` `CtosOpcode::RequestLanguage`:
/// the first load send, after `409`. The server answers it with the
/// inventory, `153`, `427` and the manifest — **its two bytes are languages**;
/// Headquarter's `REQUEST_ITEMS` names what follows, not what it asks.
pub const CTOS_REQUEST_LANGUAGE: u16 = CtosOpcode::RequestLanguage.code();

/// `CtoS 136` `CtosOpcode::AckAggregate`: answered with `405
/// LoadMap` (Headquarter: `REQUEST_SPAWN`).
///
/// **The whole message is its opcode word.** See `session`'s table.
pub const CTOS_ACK_AGGREGATE: u16 = CtosOpcode::AckAggregate.code();

/// `CtoS 144` `CtosOpcode::ReadyToPlay`: answered with `242`, the
/// agent set and `398` (Headquarter: `REQUEST_PLAYERS`).
pub const CTOS_READY_TO_PLAY: u16 = CtosOpcode::ReadyToPlay.code();
