//! The byte pipe, and nothing above it.
//!
//! This seam sits where the client's own is, at its socket API.
//!
//! Swapping an implementation here changes nothing observable about the
//! protocol. That is what distinguishes this seam from `AssetSource`, where
//! swapping an implementation changes *policy* — and it is why a test double
//! here can replay a byte stream, or split a message inside its 4-byte header,
//! which no double one layer up can do.
//!
//! # Two deliberate choices
//!
//! - **`connect` reports failure through its `Result`, not through the sink.**
//!   The sink alphabet keeps [`SocketNotify::ConnectFailed`] because
//!   the client's socket notify enum has it and a transport that connects asynchronously
//!   needs it, but [`tcp::TcpTransport`] never emits it: there is no
//!   [`ConnectionId`] to notify *about* until the connection exists.
//! - **The 21-byte connect blob is not a parameter here.** Retail hands it to
//!   its socket connect; in Eden it is protocol, so
//!   [`FileSession`](crate::file::FileSession) emits it as its first
//!   [`Action::Send`](crate::file::Action::Send) once connected.

pub mod dial;
pub mod stream;
pub mod tcp;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::error::NetworkError;

/// A boxed, `Send` future — the shape a `dyn`-compatible async trait method
/// needs.
///
/// The dependency policy assigns this alias to `eden-core`, defined in
/// terms of `std::future::Future` so that no crate takes a runtime dependency
/// just to name a future. It lives here until `eden-core` has a second
/// consumer for it (`AssetSource`, when `eden-store` exists); moving it is a
/// one-line change and this comment is the marker for it.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A host and port to connect to.
///
/// A `String` host, not a resolved address: the client's name lookup takes a
/// name too, and resolution belongs to whatever opens the socket.
///
/// **`Debug` prints the host only when it is loopback.** A game
/// server's address arrives in `AtoC 9` and is redacted everywhere else;
/// `Display` still renders it, for the one caller that means to.
#[derive(Clone, PartialEq, Eq)]
pub struct NetAddress {
    /// e.g. a file server's hostname.
    pub host: String,
    /// e.g. [`FILE_SERVER_PORT`](crate::file::FILE_SERVER_PORT).
    pub port: u16,
}

impl NetAddress {
    /// A host/port pair.
    #[must_use]
    pub const fn new(host: String, port: u16) -> Self {
        Self { host, port }
    }
}

impl fmt::Debug for NetAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("NetAddress");
        if dial::is_loopback_host(&self.host) {
            s.field("host", &self.host);
        } else {
            s.field("host", &format_args!("[redacted]"));
        }
        s.field("port", &self.port).finish()
    }
}

impl fmt::Display for NetAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.host, self.port)
    }
}

/// An open connection, as far as a caller is concerned.
///
/// Opaque and `Copy`: nothing above the transport may learn what a socket is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ConnectionId(u64);

impl ConnectionId {
    /// Mints an id.
    ///
    /// For a [`FileTransport`] implemented **outside this crate** — a test
    /// double in `eden-store`, say — which has to return one and has no other
    /// way to make one. It does not weaken the opacity above: the value still
    /// means nothing to anyone but the transport that minted it, and
    /// uniqueness within a transport is that transport's own business.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// The raw value, for diagnostics only.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ConnectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "conn{}", self.0)
    }
}

/// The upward alphabet: the socket notify enum, narrowed to what the file client acts on.
///
/// Closed at four variants: the client's file service ignores every other
/// socket notification. Modelling values the protocol layer provably discards
/// would be copying the client rather than reimplementing it.
///
/// **Not `#[non_exhaustive]`**, and that is the claim being made: this is the
/// whole alphabet, so a caller that handles four variants has handled
/// everything the seam can ever report. A wildcard arm here would be a place
/// for a future event to be silently dropped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SocketNotify<'a> {
    /// Socket notify 0.
    ConnectFailed,
    /// Socket notify 1.
    Connected,
    /// Socket notify 2.
    Disconnected,
    /// Socket notify 4. Borrowed: the transport hands over a view of its own buffer and
    /// never allocates per message.
    DataAvailable(&'a [u8]),
}

/// Where a transport delivers what happens on a connection.
///
/// `on_notify` is **synchronous and borrows the bytes**. The protocol layer
/// copies into its own fixed `0x8004` arena immediately, which is what makes
/// "do not allocate `hdr.length` per message" enforceable: no allocation is
/// reachable from the receive path, so a lying `hdr.length` cannot induce one.
pub trait SocketNotifySink: Send + Sync {
    /// One event on one connection.
    fn on_notify(&self, conn: ConnectionId, ev: SocketNotify<'_>);

    /// Told right before [`SocketNotify::Disconnected`] when a failed read
    /// ended the connection: the error's kind. A clean close tells nothing
    /// here. For the log only, so a sink may ignore it.
    fn on_read_error(&self, conn: ConnectionId, kind: std::io::ErrorKind) {
        let _ = (conn, kind);
    }
}

/// Moving bytes over a connection. The `Io*` seam.
///
/// Not public beyond this crate's protocol layer in spirit — the design keeps
/// `NetAddress`, `ConnectionId`, `SocketNotify` and the framing
/// types inside `eden-network`, so nothing below `AssetSource` ever appears in
/// `eden-store`'s or `eden-client`'s graph.
pub trait FileTransport: Send + Sync + fmt::Debug {
    /// Opens a connection and starts delivering events to `notify`.
    ///
    /// # Errors
    ///
    /// [`NetworkError::DialRefused`] when the dial policy refuses the host
    /// ([`dial`]) — checked before any lookup — and
    /// [`NetworkError::ConnectFailed`] for a name that will not resolve, a
    /// refused connection, or a connect timeout.
    fn connect(
        &self,
        addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>>;

    /// Queues `bytes` for writing, in order.
    ///
    /// # Errors
    ///
    /// [`NetworkError::NotConnected`] if `conn` is not open.
    fn send(&self, conn: ConnectionId, bytes: &[u8]) -> Result<(), NetworkError>;

    /// Closes `conn`. Idempotent, and silent about an unknown id: a caller
    /// disconnecting something already gone is not an error worth handling.
    fn disconnect(&self, conn: ConnectionId);

    /// Turns Nagle's algorithm on or off.
    ///
    /// On the trait because the client's nagling toggle is on theirs,
    /// and because the transfer-window behaviour above it
    /// assumes it can be controlled.
    fn set_nagling(&self, conn: ConnectionId, on: bool);
}
