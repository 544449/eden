//! The client's network protocols: the file service, the game and auth links'
//! codecs and session machines, HTTP, and the transport they share (framing,
//! request/response, retry, connection lifecycle).
//!
//! Knows nothing about storage. All bytes arriving here are untrusted.
//!
//! # The file service
//!
//! The separate TCP connection to one of the twelve file servers (port 6112)
//! that delivers asset payloads. It carries no credential of any kind — its 21-byte
//! handshake has no token field — so it is reachable without signing in, which is what
//! makes it the bootstrap path for an archive built from nothing.
//!
//! Two things happen here, and one is deliberately absent:
//!
//! - **Decompression happens on receipt.** The wire carries the archive's own
//!   Huffman+LZ representation, so the codec lives in `eden-compress`, a crate
//!   both callers can name, and this one calls it the moment a transfer
//!   completes. [`file::CompletedTransfer`] carries the decoded bytes as
//!   `plain`, and keeps the wire bytes as `compressed` for the bootstrap
//!   write-through path.
//! - **The CRC is checked here too**, for this reason: it is
//!   computed over the *decompressed* bytes chained with the file id,
//!   so it needs the decode, and its remedy —
//!   drop the buffer and re-request — only exists inside the session that made
//!   the request. A transfer that fails either check leaves as
//!   [`file::Action::TransferFailed`] and **does not** close the connection;
//!   only protocol violations do that. It authenticates nothing in any case:
//!   the same peer supplies the bytes and the checksum, which
//!   is why `eden-store` labels what it receives `SelfAttested`.
//! - **Anything archive-shaped is not here.** The rule that
//!   the network never sees storage internals is why a finished transfer is
//!   `(file_id, bytes, declared_len, crc)` and not a container record.
//!
//! # Layering
//!
//! ```text
//!   file::FileSession        protocol: framing, reassembly, batch/window
//!         │                  control, transfer state. Pure -- no IO, no clock.
//!         │  bytes in, actions out
//!         ▼
//!   transport::FileTransport HOW bytes move. TcpTransport | a test double.
//! ```
//!
//! The seam is where the client puts its own, at its socket API.

pub mod auth;
pub mod digest;
pub mod error;
pub mod file;
pub mod game;
pub mod http;
pub mod transport;

pub use error::{IntegrityError, NetworkError, ProtocolError};
