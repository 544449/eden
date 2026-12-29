//! Socket.IO v5 over Engine.IO v4, websocket transport only: sans-IO.
//! Each websocket text message is one Engine.IO packet; a `message` packet
//! carries one Socket.IO packet. Binary attachments, the polling transport
//! and upgrades are not supported (a feature that needs them gets a typed
//! error, never a guess).
//!
//! | Engine.IO v4 | | Socket.IO v5 (inside `4`) | |
//! |---|---|---|---|
//! | `0` open + JSON handshake | [`EnginePacket::Open`] | `0` CONNECT \[nsp\] \[JSON\] | [`SocketPacket::Connect`] |
//! | `1` close | [`EnginePacket::Close`] | `1` DISCONNECT \[nsp\] | [`SocketPacket::Disconnect`] |
//! | `2` ping \[data\] | [`EnginePacket::Ping`] | `2` EVENT \[nsp\] \[id\] JSON array | [`SocketPacket::Event`] |
//! | `3` pong \[data\] | [`EnginePacket::Pong`] | `3` ACK \[nsp\] id JSON array | [`SocketPacket::Ack`] |
//! | `4` message | [`EnginePacket::Message`] | `4` `CONNECT_ERROR` \[nsp\] JSON | [`SocketPacket::ConnectError`] |
//! | `5` upgrade, `6` noop | [`EnginePacket::Upgrade`], [`EnginePacket::Noop`] | `5`, `6` binary | refused |
//!
//! [`Session`] is the client side as GWToolbox's market drives it
//! (`GWMarketWindow.cpp` 702–786): answer `open` with a CONNECT to the main
//! namespace (`40`), answer each ping with a pong carrying its data, report
//! the namespace's acknowledgement, events, errors and the server's close.
//!
//! Eden-original; written from the Engine.IO v4 and Socket.IO v5 protocol
//! documents (`socket.io/docs/v4`, the `engine.io-protocol` and
//! `socket.io-protocol` repositories' READMEs). The JSON payloads stay
//! strings: the caller parses them.

use crate::{Error, Result};

/// The main namespace.
pub const MAIN_NAMESPACE: &str = "/";
/// The query a websocket-only Engine.IO v4 connection appends to its path.
pub const WEBSOCKET_QUERY: &str = "EIO=4&transport=websocket";
/// The longest ack id accepted (digits).
const MAX_ACK_DIGITS: usize = 9;

/// One Engine.IO v4 packet (a websocket text message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnginePacket<'a> {
    /// `0`: the handshake JSON (`sid`, `upgrades`, `pingInterval`,
    /// `pingTimeout`, `maxPayload`).
    Open(&'a str),
    /// `1`.
    Close,
    /// `2` with optional data (the server's heartbeat in v4).
    Ping(&'a str),
    /// `3` with optional data.
    Pong(&'a str),
    /// `4`: a Socket.IO packet.
    Message(&'a str),
    /// `5`.
    Upgrade,
    /// `6`.
    Noop,
}

impl<'a> EnginePacket<'a> {
    /// Splits a text message.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for an empty message, an unknown type or data on
    /// a packet that takes none.
    pub fn parse(text: &'a str) -> Result<Self> {
        let mut chars = text.chars();
        let kind = chars
            .next()
            .ok_or(Error::Malformed("empty engine.io packet"))?;
        let rest = chars.as_str();
        let no_data = |p: Self| {
            if rest.is_empty() {
                Ok(p)
            } else {
                Err(Error::Malformed("engine.io packet with unexpected data"))
            }
        };
        match kind {
            '0' => Ok(Self::Open(rest)),
            '1' => no_data(Self::Close),
            '2' => Ok(Self::Ping(rest)),
            '3' => Ok(Self::Pong(rest)),
            '4' => Ok(Self::Message(rest)),
            '5' => no_data(Self::Upgrade),
            '6' => no_data(Self::Noop),
            _ => Err(Error::Malformed("unknown engine.io packet type")),
        }
    }

    /// The text message.
    #[must_use]
    pub fn encode(&self) -> String {
        match self {
            Self::Open(d) => format!("0{d}"),
            Self::Close => "1".to_owned(),
            Self::Ping(d) => format!("2{d}"),
            Self::Pong(d) => format!("3{d}"),
            Self::Message(d) => format!("4{d}"),
            Self::Upgrade => "5".to_owned(),
            Self::Noop => "6".to_owned(),
        }
    }
}

/// One Socket.IO v5 packet (the data of an Engine.IO `message`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SocketPacket<'a> {
    /// `0`: connect to `nsp`, with optional auth / handshake JSON.
    Connect {
        /// The namespace.
        nsp: &'a str,
        /// The JSON payload, if any.
        data: Option<&'a str>,
    },
    /// `1`.
    Disconnect {
        /// The namespace.
        nsp: &'a str,
    },
    /// `2`: an event, a JSON array `[name, args...]`.
    Event {
        /// The namespace.
        nsp: &'a str,
        /// The ack id the sender waits on, if any.
        id: Option<u32>,
        /// The JSON array.
        data: &'a str,
    },
    /// `3`: an acknowledgement, a JSON array of the reply's arguments.
    Ack {
        /// The namespace.
        nsp: &'a str,
        /// The ack id answered.
        id: u32,
        /// The JSON array.
        data: &'a str,
    },
    /// `4`: the namespace refused the connection, with a JSON reason.
    ConnectError {
        /// The namespace.
        nsp: &'a str,
        /// The JSON payload.
        data: &'a str,
    },
}

impl<'a> SocketPacket<'a> {
    /// Splits an Engine.IO message's data.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for an unknown or binary type, a namespace
    /// without its comma, an oversize ack id, a missing payload where one is
    /// required, or a payload that is not of the required JSON shape.
    pub fn parse(text: &'a str) -> Result<Self> {
        let mut chars = text.chars();
        let kind = chars
            .next()
            .ok_or(Error::Malformed("empty socket.io packet"))?;
        let mut rest = chars.as_str();
        let nsp = if rest.starts_with('/') {
            let comma = rest.find(',');
            match comma {
                Some(at) => {
                    let (n, tail) = rest.split_at(at);
                    rest = tail.strip_prefix(',').unwrap_or(tail);
                    n
                }
                // A namespace with nothing after it ends the packet.
                None => core::mem::take(&mut rest),
            }
        } else {
            MAIN_NAMESPACE
        };
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let id = if digits == 0 {
            None
        } else if digits > MAX_ACK_DIGITS {
            return Err(Error::Malformed("socket.io ack id too long"));
        } else {
            let (d, r) = rest.split_at(digits);
            rest = r;
            Some(
                d.parse::<u32>()
                    .map_err(|_| Error::Malformed("socket.io ack id"))?,
            )
        };
        let array = |data: &'a str| {
            if data.starts_with('[') && data.ends_with(']') {
                Ok(data)
            } else {
                Err(Error::Malformed("socket.io payload is not an array"))
            }
        };
        match kind {
            '0' if id.is_none() => Ok(Self::Connect {
                nsp,
                data: (!rest.is_empty()).then_some(rest),
            }),
            '1' if id.is_none() && rest.is_empty() => Ok(Self::Disconnect { nsp }),
            '2' => Ok(Self::Event {
                nsp,
                id,
                data: array(rest)?,
            }),
            '3' => Ok(Self::Ack {
                nsp,
                id: id.ok_or(Error::Malformed("socket.io ack without an id"))?,
                data: array(rest)?,
            }),
            '4' if id.is_none() && !rest.is_empty() => Ok(Self::ConnectError { nsp, data: rest }),
            '5' | '6' => Err(Error::Malformed(
                "socket.io binary packets are not supported",
            )),
            _ => Err(Error::Malformed("bad socket.io packet")),
        }
    }

    /// The Engine.IO message's data (without the `4`).
    #[must_use]
    pub fn encode(&self) -> String {
        let nsp = |n: &str, has_more: bool| {
            if n == MAIN_NAMESPACE {
                String::new()
            } else if has_more {
                format!("{n},")
            } else {
                n.to_owned()
            }
        };
        match self {
            Self::Connect { nsp: n, data } => {
                format!("0{}{}", nsp(n, data.is_some()), data.unwrap_or(""))
            }
            Self::Disconnect { nsp: n } => format!("1{}", nsp(n, false)),
            Self::Event { nsp: n, id, data } => format!(
                "2{}{}{data}",
                nsp(n, true),
                id.map_or_default(|i| i.to_string())
            ),
            Self::Ack { nsp: n, id, data } => format!("3{}{id}{data}", nsp(n, true)),
            Self::ConnectError { nsp: n, data } => format!("4{}{data}", nsp(n, true)),
        }
    }
}

/// An event on the main namespace as a websocket text message: `42` + the
/// JSON array `args` (`[name, ...]`, already encoded by the caller).
#[must_use]
pub fn emit(args: &str) -> String {
    EnginePacket::Message(
        &SocketPacket::Event {
            nsp: MAIN_NAMESPACE,
            id: None,
            data: args,
        }
        .encode(),
    )
    .encode()
}

/// What a received text message means for the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// The Engine.IO handshake arrived (its JSON); the CONNECT has been
    /// queued.
    Opened(String),
    /// The main namespace accepted the connection: events may be sent.
    Ready,
    /// An event on the main namespace: its JSON array.
    Event(String),
    /// The namespace refused the connection (its JSON reason).
    Refused(String),
    /// The server closed the session (Engine.IO `close` or a namespace
    /// DISCONNECT): the caller drops the websocket.
    Closed,
}

/// The client's side of one Socket.IO session over one websocket.
#[derive(Clone, Debug, Default)]
pub struct Session {
    ready: bool,
}

impl Session {
    /// A session for a new websocket.
    #[must_use]
    pub const fn new() -> Self {
        Self { ready: false }
    }

    /// Whether the main namespace has accepted the connection.
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        self.ready
    }

    /// One received text message: the replies to send now (in order) and
    /// what it meant. Packets for other namespaces, acks, pongs, noops and
    /// upgrades mean nothing here.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for a packet outside the protocol (the caller
    /// drops the connection).
    pub fn receive(&mut self, text: &str) -> Result<(Vec<String>, Option<SessionEvent>)> {
        let mut replies = Vec::new();
        let event = match EnginePacket::parse(text)? {
            EnginePacket::Open(handshake) => {
                self.ready = false;
                replies.push(
                    EnginePacket::Message(
                        &SocketPacket::Connect {
                            nsp: MAIN_NAMESPACE,
                            data: None,
                        }
                        .encode(),
                    )
                    .encode(),
                );
                Some(SessionEvent::Opened(handshake.to_owned()))
            }
            EnginePacket::Ping(data) => {
                replies.push(EnginePacket::Pong(data).encode());
                None
            }
            EnginePacket::Close => {
                self.ready = false;
                Some(SessionEvent::Closed)
            }
            EnginePacket::Pong(_) | EnginePacket::Upgrade | EnginePacket::Noop => None,
            EnginePacket::Message(data) => match SocketPacket::parse(data)? {
                SocketPacket::Connect { nsp, .. } if nsp == MAIN_NAMESPACE => {
                    self.ready = true;
                    Some(SessionEvent::Ready)
                }
                SocketPacket::Event { nsp, data, .. } if nsp == MAIN_NAMESPACE && self.ready => {
                    Some(SessionEvent::Event(data.to_owned()))
                }
                SocketPacket::ConnectError { nsp, data } if nsp == MAIN_NAMESPACE => {
                    self.ready = false;
                    Some(SessionEvent::Refused(data.to_owned()))
                }
                SocketPacket::Disconnect { nsp } if nsp == MAIN_NAMESPACE => {
                    self.ready = false;
                    Some(SessionEvent::Closed)
                }
                _ => None,
            },
        };
        Ok((replies, event))
    }
}
