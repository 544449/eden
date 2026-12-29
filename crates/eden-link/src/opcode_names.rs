//! The game link's message names and wire numbers for a log
//! line, from Eden's opcode tables: `StoC` from
//! `eden_network::game::table::RECV_TABLE` (the message names, in
//! canonical numbering) under the build's numbering
//! (`eden_network::game::build::ProtocolBuild`), `CtoS` from
//! `eden_network::game::send_table::SEND_TABLE`. `eden-cli` may not name
//! `eden-network`, so its packet logger asks here.
//!
//! Eden-original.

use eden_network::game::build::MISSION_FLAGS;
use eden_network::game::send_table::find_send;
use eden_network::game::{ProtocolBuild, RECV_TABLE};

/// A `StoC` message as the game numbers it under `build_id`:
/// its **wire** number (what GWToolbox's packet logger prints and indexes
/// its ignore list by) and its message name. `canonical` is the opcode the
/// link hands out (`eden_core::journal::JournalEntry::opcode` on the game
/// link's `In` side). `None` for an unknown build or a row the build does not
/// register.
#[must_use]
pub fn stoc(build_id: u32, canonical: u16) -> Option<(u16, &'static str)> {
    let build = ProtocolBuild::from_build_id(build_id).ok()?;
    let wire = build.wire(canonical)?;
    let name = build.format(canonical)?.name();
    Some((wire, name))
}

/// The canonical opcode of `StoC` wire number `wire` under
/// `build_id` (the block list's index); `None` for an unknown build or an
/// unregistered row.
#[must_use]
pub fn stoc_canonical(build_id: u32, wire: u16) -> Option<u16> {
    let build = ProtocolBuild::from_build_id(build_id).ok()?;
    build.recv(wire).map(|row| row.opcode)
}

/// How many `StoC` wire numbers `build_id` has (GWToolbox's
/// `game_server_handler.size()`): one past the last wire number. `None` for
/// an unknown build.
#[must_use]
pub fn stoc_count(build_id: u32) -> Option<u16> {
    let build = ProtocolBuild::from_build_id(build_id).ok()?;
    let last = u16::try_from(RECV_TABLE.len().saturating_sub(1)).ok()?;
    // A numbering with `MISSION_FLAGS` adds one message before the tail.
    let extra = u16::from(build.wire(MISSION_FLAGS).is_some());
    last.checked_add(extra)?.checked_add(1)
}

/// How many `CtoS` opcodes the send table has (one past the
/// last).
#[must_use]
pub fn ctos_count() -> u16 {
    u16::try_from(eden_network::game::send_table::SEND_TABLE.len()).unwrap_or(u16::MAX)
}

/// A `CtoS` message's sender name; `None` for a hole or past the table.
#[must_use]
pub fn ctos(opcode: u16) -> Option<&'static str> {
    find_send(opcode).map(eden_network::game::send_table::SendFormat::name)
}
