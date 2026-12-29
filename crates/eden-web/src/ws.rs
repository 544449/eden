//! Websockets (RFC 6455): the handshake's request and check, the frame
//! codec and the message assembler are sans-IO; [`WsConn`] drives them over
//! a [`Wire`]. Eden-original, written from the RFC.
//!
//! **Untrusted input**:
//! - *Minimum valid frame:* 2 bytes (FIN + opcode, an unmasked zero length).
//! - *Maximum allocation:* the caller's message cap. A frame or message
//!   declaring more is refused before its payload is read; control frames are
//!   at most 125 bytes.
//! - *Truncation:* EOF inside a frame is [`Error::Truncated`]; EOF between
//!   frames is [`Error::Closed`].
//! - *Invalid input:* a server frame with reserved bits, an unknown opcode, a
//!   masked server frame, a fragmented control frame, text that is not UTF-8,
//!   or a continuation without a start is [`Error::Malformed`]. Eden then
//!   sends close 1002.

use tokio::io::{AsyncRead, AsyncWrite};

use crate::codec;
use crate::error::{Error, Result};
use crate::http::{self, Head, ResponseHead};
use crate::wire::Wire;

/// The longest control payload.
pub const MAX_CONTROL: usize = 125;
/// The close code for a protocol error.
pub const CLOSE_PROTOCOL: u16 = 1002;
/// The close code for a normal close.
pub const CLOSE_NORMAL: u16 = 1000;

/// Frame opcodes.
pub mod op {
    /// Continuation.
    pub const CONTINUATION: u8 = 0x0;
    /// Text.
    pub const TEXT: u8 = 0x1;
    /// Binary.
    pub const BINARY: u8 = 0x2;
    /// Close.
    pub const CLOSE: u8 = 0x8;
    /// Ping.
    pub const PING: u8 = 0x9;
    /// Pong.
    pub const PONG: u8 = 0xA;
}

/// A message received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A text message (valid UTF-8).
    Text(String),
    /// A binary message.
    Binary(Vec<u8>),
    /// A pong (the answer to a heartbeat ping): proof of life, no data.
    Pong,
    /// The server closed, with its code if it sent one; the close was
    /// answered.
    Close(Option<u16>),
}

/// The upgrade request for `key`.
///
/// # Errors
///
/// [`Error::BadHeader`].
pub fn upgrade_request(
    target: &str,
    host: &str,
    key: &str,
    extra: &[(&str, &str)],
) -> Result<Vec<u8>> {
    let mut headers: Vec<(&str, &str)> = vec![
        ("Upgrade", "websocket"),
        ("Connection", "Upgrade"),
        ("Sec-WebSocket-Key", key),
        ("Sec-WebSocket-Version", "13"),
    ];
    headers.extend_from_slice(extra);
    http::request_bytes(
        &Head {
            method: "GET",
            target,
            host,
            headers: &headers,
        },
        None,
    )
}

/// The upgrade answer's check: 101, `Upgrade: websocket`,
/// `Connection: upgrade`, the accept for `key`.
///
/// # Errors
///
/// [`Error::HandshakeRejected`], [`Error::Malformed`], [`Error::BadAccept`].
pub fn check_upgrade(head: &ResponseHead, key: &str) -> Result<()> {
    if head.status != 101 {
        return Err(Error::HandshakeRejected {
            status: head.status,
        });
    }
    if !head
        .field("upgrade")
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
    {
        return Err(Error::Malformed("upgrade"));
    }
    if !head.field("connection").is_some_and(|v| {
        v.split(',')
            .any(|t| t.trim().eq_ignore_ascii_case("upgrade"))
    }) {
        return Err(Error::Malformed("connection"));
    }
    if head.field("sec-websocket-accept") != Some(codec::ws_accept(key).as_str()) {
        return Err(Error::BadAccept);
    }
    Ok(())
}

/// A client frame's bytes, masked with `mask`.
#[must_use]
pub fn encode_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len().saturating_add(14));
    frame.push(0x80 | opcode);
    match payload.len() {
        n @ 0..=125 => frame.push(0x80 | u8::try_from(n).unwrap_or(0)),
        n @ 126..=0xffff => {
            frame.push(0x80 | 0x7e);
            frame.extend_from_slice(&u16::try_from(n).unwrap_or(0).to_be_bytes());
        }
        n => {
            frame.push(0x80 | 0x7f);
            frame.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
    frame
}

/// A frame's first two bytes, checked: `(fin, opcode, 7-bit length)`.
///
/// # Errors
///
/// [`Error::Malformed`].
pub fn parse_frame_start(b: [u8; 2]) -> Result<(bool, u8, u8)> {
    if b[0] & 0x70 != 0 {
        return Err(Error::Malformed("reserved bits"));
    }
    let opcode = b[0] & 0x0f;
    if !matches!(
        opcode,
        op::CONTINUATION | op::TEXT | op::BINARY | op::CLOSE | op::PING | op::PONG
    ) {
        return Err(Error::Malformed("opcode"));
    }
    if b[1] & 0x80 != 0 {
        return Err(Error::Malformed("masked server frame"));
    }
    Ok((b[0] & 0x80 != 0, opcode, b[1] & 0x7f))
}

/// One frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// FIN.
    pub fin: bool,
    /// The opcode.
    pub opcode: u8,
    /// The payload.
    pub payload: Vec<u8>,
}

/// What the assembler wants done with a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing yet (a fragment).
    More,
    /// Send this pong, then read on.
    Pong(Vec<u8>),
    /// A complete message (for a close: answer it with this code first).
    Message(Message),
}

/// The message assembler (sans-IO).
#[derive(Clone, Debug, Default)]
pub struct Assembler {
    partial: Option<(u8, Vec<u8>)>,
}

impl Assembler {
    /// The bytes of a fragmented message so far.
    #[must_use]
    pub fn held(&self) -> usize {
        self.partial.as_ref().map_or(0, |(_, b)| b.len())
    }

    /// Takes one frame, at most `max` bytes per message.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`], [`Error::TooLarge`].
    pub fn push(&mut self, frame: Frame, max: usize) -> Result<Step> {
        match frame.opcode {
            op::PING => Ok(Step::Pong(frame.payload)),
            op::PONG => Ok(Step::Message(Message::Pong)),
            op::CLOSE => {
                let code = frame
                    .payload
                    .first_chunk::<2>()
                    .map(|&b| u16::from_be_bytes(b));
                Ok(Step::Message(Message::Close(code)))
            }
            op::CONTINUATION => {
                let Some((_, bytes)) = self.partial.as_mut() else {
                    return Err(Error::Malformed("continuation without a start"));
                };
                if bytes.len().saturating_add(frame.payload.len()) > max {
                    return Err(Error::TooLarge { limit: max });
                }
                bytes.extend_from_slice(&frame.payload);
                if !frame.fin {
                    return Ok(Step::More);
                }
                let (opcode, bytes) = self.partial.take().unwrap_or_default();
                finish(opcode, bytes).map(Step::Message)
            }
            opcode => {
                if self.partial.is_some() {
                    return Err(Error::Malformed("a new message inside a fragmented one"));
                }
                if frame.payload.len() > max {
                    return Err(Error::TooLarge { limit: max });
                }
                if frame.fin {
                    return finish(opcode, frame.payload).map(Step::Message);
                }
                self.partial = Some((opcode, frame.payload));
                Ok(Step::More)
            }
        }
    }
}

/// A complete data message.
fn finish(opcode: u8, bytes: Vec<u8>) -> Result<Message> {
    if opcode == op::TEXT {
        String::from_utf8(bytes)
            .map(Message::Text)
            .map_err(|_| Error::Malformed("text is not UTF-8"))
    } else {
        Ok(Message::Binary(bytes))
    }
}

/// An open websocket over `S` (async).
#[derive(Debug)]
pub struct WsConn<S> {
    wire: Wire<S>,
    assembler: Assembler,
    closed: bool,
    max: usize,
}

impl<S: AsyncRead + AsyncWrite + Unpin> WsConn<S> {
    /// The client handshake over `wire`; bytes after the head stay buffered.
    ///
    /// # Errors
    ///
    /// The I/O, [`http::read_head`] and [`check_upgrade`] errors.
    pub async fn handshake(
        mut wire: Wire<S>,
        target: &str,
        host: &str,
        extra: &[(&str, &str)],
        max: usize,
    ) -> Result<Self> {
        let key = codec::base64(&codec::nonce::<16>());
        wire.write_all(&upgrade_request(target, host, &key, extra)?)
            .await?;
        let head = http::read_head(&mut wire).await?;
        check_upgrade(&head, &key)?;
        Ok(Self {
            wire,
            assembler: Assembler::default(),
            closed: false,
            max,
        })
    }

    /// Whether a close was sent or received.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// Reads one frame (payload at most `max`). Cancel-safe: the frame is
    /// consumed from the buffer only once it is whole.
    async fn frame(&mut self, max: usize) -> Result<Frame> {
        if !self.wire.ensure(2).await? {
            return Err(if self.wire.buffered().is_empty() {
                Error::Closed
            } else {
                Error::Truncated
            });
        }
        let start = self.wire.buffered().first_chunk::<2>().copied();
        let (fin, opcode, len7) = parse_frame_start(start.ok_or(Error::Truncated)?)?;
        let head = match len7 {
            126 => 4,
            127 => 10,
            _ => 2,
        };
        if !self.wire.ensure(head).await? {
            return Err(Error::Truncated);
        }
        let ext = self.wire.buffered().get(2..).unwrap_or_default();
        let len = match len7 {
            126 => u64::from(u16::from_be_bytes(
                ext.first_chunk::<2>().copied().ok_or(Error::Truncated)?,
            )),
            127 => {
                let n =
                    u64::from_be_bytes(ext.first_chunk::<8>().copied().ok_or(Error::Truncated)?);
                if n >> 63 != 0 {
                    return Err(Error::Malformed("length"));
                }
                n
            }
            n => u64::from(n),
        };
        if opcode >= op::CLOSE && (!fin || len > MAX_CONTROL as u64) {
            return Err(Error::Malformed("control frame"));
        }
        let len = usize::try_from(len).map_err(|_| Error::TooLarge { limit: max })?;
        if len > max {
            return Err(Error::TooLarge { limit: max });
        }
        let end = head.saturating_add(len);
        if !self.wire.ensure(end).await? {
            return Err(Error::Truncated);
        }
        let payload = self
            .wire
            .buffered()
            .get(head..end)
            .ok_or(Error::Truncated)?
            .to_vec();
        self.wire.consume(end);
        Ok(Frame {
            fin,
            opcode,
            payload,
        })
    }

    /// The next message: pings answered, a close answered and returned, a
    /// protocol error answered with close 1002.
    ///
    /// # Errors
    ///
    /// [`Error::Closed`] once closed; the frame errors.
    pub async fn recv(&mut self) -> Result<Message> {
        if self.closed {
            return Err(Error::Closed);
        }
        let result = self.recv_inner().await;
        match &result {
            Err(Error::Malformed(_) | Error::TooLarge { .. }) => {
                // Closed before the await: a cancelled close send must not
                // leave the broken stream readable.
                self.closed = true;
                let _ = self.send(op::CLOSE, &CLOSE_PROTOCOL.to_be_bytes()).await;
            }
            Err(Error::Closed | Error::Truncated) => self.closed = true,
            _ => {}
        }
        result
    }

    async fn recv_inner(&mut self) -> Result<Message> {
        // Whatever a cancelled send left queued goes first.
        self.wire.flush_out().await?;
        loop {
            let room = self
                .max
                .saturating_sub(self.assembler.held())
                .max(MAX_CONTROL);
            let frame = self.frame(room).await?;
            match self.assembler.push(frame, self.max)? {
                Step::More => {}
                Step::Pong(payload) => self.send(op::PONG, &payload).await?,
                Step::Message(Message::Close(code)) => {
                    self.closed = true;
                    let _ = self
                        .send(op::CLOSE, &code.unwrap_or(CLOSE_NORMAL).to_be_bytes())
                        .await;
                    return Ok(Message::Close(code));
                }
                Step::Message(message) => return Ok(message),
            }
        }
    }

    /// Sends one masked frame.
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn send(&mut self, opcode: u8, payload: &[u8]) -> Result<()> {
        self.wire
            .queue(&encode_frame(opcode, payload, codec::nonce::<4>()));
        self.wire.flush_out().await
    }

    /// Sends a data message, refusing one over the cap.
    ///
    /// # Errors
    ///
    /// [`Error::Closed`], [`Error::TooLarge`], I/O.
    pub async fn send_message(&mut self, opcode: u8, payload: &[u8]) -> Result<()> {
        if self.closed {
            return Err(Error::Closed);
        }
        if payload.len() > self.max {
            return Err(Error::TooLarge { limit: self.max });
        }
        self.send(opcode, payload).await
    }

    /// Sends a normal close and marks the socket closed.
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn close(&mut self) -> Result<()> {
        self.closed = true;
        self.send(op::CLOSE, &CLOSE_NORMAL.to_be_bytes()).await
    }
}
