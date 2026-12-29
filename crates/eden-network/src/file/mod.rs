//! The client side of the game's file service.
//!
//! Three pieces, in dependency order:
//!
//! - [`hosts`] — the twelve host names and the port.
//! - [`wire`] — the 4-byte header and the eight assigned message slots. Pure
//!   parsing and encoding, no state.
//! - [`session`] — the protocol state machine: reassembly, batch and window
//!   flow control, and the transfer in flight.
//!
//! Everything here is transport-independent.

pub mod hosts;
pub mod session;
pub mod wire;

pub use hosts::{FILE_SERVER_COUNT, FILE_SERVER_PORT, file_server_host, file_server_hosts};
pub use session::{
    Action, CompletedTransfer, DeltaBase, FileSession, MAX_INTEGRITY_ATTEMPTS, State,
    TransferProgress,
};
pub use wire::{
    CONNECT_PAYLOAD, ClientMessage, FileRequestBatch, FileRequestId, MAX_DECLARED_BYTES,
    MAX_MESSAGE_BYTES, MessageHeader, ServerKind, ServerMessage,
};
