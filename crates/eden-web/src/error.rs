//! What can go wrong, classified. No variant carries a body,
//! a header value or a query: a failure is safe to log as it is.

/// A web request's or a websocket's failure.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The calling feature's switch is off: nothing was resolved or opened.
    #[error("the feature is off")]
    Off,
    /// The URL does not parse, or names something this crate does not speak.
    #[error("bad URL: {0}")]
    BadUrl(&'static str),
    /// `http` / `ws`: only `https` / `wss` reach the network.
    #[error("only https and wss are allowed")]
    InsecureScheme,
    /// The host is neither approved nor granted.
    #[error("host not allowed: {host}")]
    HostRefused {
        /// The refused host.
        host: String,
    },
    /// A request header carries CR, LF or NUL, or an empty name.
    #[error("bad request header")]
    BadHeader,
    /// No address of the host answered.
    #[error("could not connect")]
    Connect,
    /// A deadline passed.
    #[error("timed out")]
    Timeout,
    /// TLS failed (handshake or certificate).
    #[error("TLS failed")]
    Tls,
    /// Another I/O failure.
    #[error("I/O failed: {0:?}")]
    Io(std::io::ErrorKind),
    /// The peer's bytes break the protocol.
    #[error("malformed response: {0}")]
    Malformed(&'static str),
    /// The peer stopped before the declared end.
    #[error("the response was cut short")]
    Truncated,
    /// More than the cap: refused, never truncated.
    #[error("larger than the {limit}-byte limit")]
    TooLarge {
        /// The cap that was hit.
        limit: usize,
    },
    /// The websocket upgrade got this status instead of 101.
    #[error("websocket upgrade refused with status {status}")]
    HandshakeRejected {
        /// The status.
        status: u16,
    },
    /// The server's `Sec-WebSocket-Accept` does not match the key.
    #[error("bad Sec-WebSocket-Accept")]
    BadAccept,
    /// The websocket is closed.
    #[error("the websocket is closed")]
    Closed,
}

impl Error {
    /// An I/O error, with timeouts told apart.
    #[must_use]
    pub fn io(e: &std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => Self::Timeout,
            std::io::ErrorKind::UnexpectedEof => Self::Truncated,
            kind => Self::Io(kind),
        }
    }
}

/// This crate's result.
pub type Result<T> = core::result::Result<T, Error>;
