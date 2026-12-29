//! GWToolbox's "Blocked Packets" (`PacketLoggerWindow.cpp`
//! `blocked_packets`, `PacketHandler`: `status->blocked = true`) on the game
//! link: a per-opcode switch the Packet Logger window sets and the link
//! reads ([`crate::game::GameLink::set_block_list`]). Empty by default.
//!
//! Opcodes are **canonical** (`eden_network::game::build`): a `StoC` as the
//! link hands it out ([`Message::opcode`](eden_network::game::Message)), a
//! `CtoS` as it heads the plaintext. The window turns its wire numbers into
//! these (`crate::opcode_names::stoc_canonical`).
//!
//! What a block does, in the link: a blocked `StoC` is journaled
//! (`JournalHandling::Blocked`) and reaches none of Eden's feeds (the
//! `handle_observed` observer in `GameLink::handle_typed`); the session's own
//! sequencing (`GameSession`'s phase machine, inside `eden-network`) still
//! reads it, as the wire codec must to stay in step. A blocked `CtoS` is
//! journaled and never enciphered nor written (`GameLink::pump`'s
//! `Action::Send`), so the RC4 stream stays in step with the server.
//!
//! Eden-original.

use std::sync::atomic::{AtomicBool, Ordering};

/// The opcodes a list holds, per direction (both tables are below it).
pub const BLOCK_MAX: usize = 0x1000 + 512;

/// Which messages are dropped.
#[derive(Debug)]
pub struct BlockList {
    stoc: Box<[AtomicBool]>,
    ctos: Box<[AtomicBool]>,
}

impl Default for BlockList {
    fn default() -> Self {
        let empty = || (0..BLOCK_MAX).map(|_| AtomicBool::new(false)).collect();
        Self {
            stoc: empty(),
            ctos: empty(),
        }
    }
}

impl BlockList {
    /// Whether the `StoC` `opcode` (canonical) is dropped.
    #[must_use]
    pub fn stoc(&self, opcode: u16) -> bool {
        self.stoc
            .get(usize::from(opcode))
            .is_some_and(|b| b.load(Ordering::Relaxed))
    }

    /// Whether the `CtoS` `opcode` is dropped.
    #[must_use]
    pub fn ctos(&self, opcode: u16) -> bool {
        self.ctos
            .get(usize::from(opcode))
            .is_some_and(|b| b.load(Ordering::Relaxed))
    }

    /// Blocks or lets through the `StoC` `opcode` (canonical).
    pub fn set_stoc(&self, opcode: u16, on: bool) {
        if let Some(b) = self.stoc.get(usize::from(opcode)) {
            b.store(on, Ordering::Relaxed);
        }
    }

    /// Blocks or lets through the `CtoS` `opcode`.
    pub fn set_ctos(&self, opcode: u16, on: bool) {
        if let Some(b) = self.ctos.get(usize::from(opcode)) {
            b.store(on, Ordering::Relaxed);
        }
    }
}
