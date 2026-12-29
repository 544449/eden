//! A local websocket server: one broadcast topic that programs on this
//! machine subscribe to (GWToolbox's `LiveSplit` server, `uWS::App` on
//! `ObjectiveTimerWindow.cpp` 186–236). It binds **127.0.0.1 only**, so
//! nothing off the machine can reach it. It runs only while its feature's
//! switch is on: off closes the listener and every connection at once.
//!
//! - Server side of RFC 6455:
//!   - the opening handshake is checked (`GET`, `Upgrade: websocket`, a key,
//!     version 13) and answered `101` with the accept key, anything else
//!     `400`;
//!   - frames from clients must be masked;
//!   - pings are answered;
//!   - a close is answered and ends the connection;
//!   - text and binary from clients are read and dropped.
//! - An upgrade must arrive within [`HANDSHAKE_DEADLINE`], and a browser
//!   page's only from a page on this machine ([`origin_allowed`]); a
//!   published message must reach a client within [`WRITE_DEADLINE`].
//! - Bounds: [`MAX_CLIENTS`] connections; a client frame up to
//!   [`MAX_CLIENT_PAYLOAD`] (uWS's `maxPayloadLength = 16 * 1024`); the
//!   request head up to the HTTP codec's bounds. A client that falls more
//!   than [`QUEUE`] messages behind skips the oldest.
//!
//! [`parse_client_frame`] and [`encode_server_frame`] are sans-IO.
//!
//! Eden-original; written from RFC 6455.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::broadcast;
use tokio::task::{JoinHandle, JoinSet};

use crate::http::{MAX_HEADER_BYTES, MAX_HEADERS, MAX_LINE};
use crate::wire::Wire;
use crate::ws::{Frame, op};
use crate::{Error, FeatureSwitch, Result, codec};

/// The most connections served at once (OURS).
pub const MAX_CLIENTS: usize = 16;
/// The largest client frame accepted (uWS `maxPayloadLength`).
pub const MAX_CLIENT_PAYLOAD: usize = 16 * 1024;
/// How many messages a slow client may fall behind (OURS).
pub const QUEUE: usize = 64;
/// How long a client has to send its whole upgrade request before the
/// connection is closed and its slot freed (OURS).
pub const HANDSHAKE_DEADLINE: std::time::Duration = deadline(5_000, 1_000);
/// How long one published message may take to reach a client before the
/// connection is closed and its slot freed: a client that stops reading
/// cannot hold a slot (OURS).
pub const WRITE_DEADLINE: std::time::Duration = deadline(5_000, 500);
/// `ms`; this crate's tests wait `test_ms` instead.
const fn deadline(ms: u64, test_ms: u64) -> std::time::Duration {
    std::time::Duration::from_millis(if cfg!(test) { test_ms } else { ms })
}
/// The largest control frame payload (RFC 6455 §5.5).
const MAX_CONTROL: usize = 125;
/// The answer to a request that is not a websocket upgrade.
const BAD_REQUEST: &[u8] =
    b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// A server frame (unmasked).
#[must_use]
pub fn encode_server_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len().saturating_add(10));
    frame.push(0x80 | opcode);
    match payload.len() {
        n @ 0..=125 => frame.push(u8::try_from(n).unwrap_or(0)),
        n @ 126..=0xffff => {
            frame.push(126);
            frame.extend_from_slice(&u16::try_from(n).unwrap_or(0).to_be_bytes());
        }
        n => {
            frame.push(127);
            frame.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    frame.extend_from_slice(payload);
    frame
}

/// One client frame from the front of `buf`: `Ok(None)` when more bytes are
/// needed, else the bytes it took and the unmasked frame.
///
/// # Errors
///
/// [`Error::Malformed`] for reserved bits, an unknown opcode, an unmasked
/// frame, a fragmented or oversize control frame; [`Error::TooLarge`] past
/// `max`.
pub fn parse_client_frame(buf: &[u8], max: usize) -> Result<Option<(usize, Frame)>> {
    let [b0, b1, rest @ ..] = buf else {
        return Ok(None);
    };
    if b0 & 0x70 != 0 {
        return Err(Error::Malformed("reserved bits"));
    }
    let fin = b0 & 0x80 != 0;
    let opcode = b0 & 0x0f;
    if !matches!(
        opcode,
        op::CONTINUATION | op::TEXT | op::BINARY | op::CLOSE | op::PING | op::PONG
    ) {
        return Err(Error::Malformed("opcode"));
    }
    if b1 & 0x80 == 0 {
        return Err(Error::Malformed("unmasked client frame"));
    }
    let (len, at) = match b1 & 0x7f {
        126 => {
            let Some(&n) = rest.first_chunk::<2>() else {
                return Ok(None);
            };
            (u64::from(u16::from_be_bytes(n)), 4_usize)
        }
        127 => {
            let Some(&n) = rest.first_chunk::<8>() else {
                return Ok(None);
            };
            (u64::from_be_bytes(n), 10)
        }
        n => (u64::from(n), 2),
    };
    if opcode >= op::CLOSE && (!fin || len > MAX_CONTROL as u64) {
        return Err(Error::Malformed("control frame"));
    }
    let len = usize::try_from(len)
        .ok()
        .filter(|l| *l <= max)
        .ok_or(Error::TooLarge { limit: max })?;
    let body = at.saturating_add(4);
    let end = body.saturating_add(len);
    let (Some(&mask), Some(data)) = (
        buf.get(at..).and_then(<[u8]>::first_chunk::<4>),
        buf.get(body..end),
    ) else {
        return Ok(None);
    };
    let payload = data
        .iter()
        .zip(mask.iter().cycle())
        .map(|(b, m)| b ^ m)
        .collect();
    Ok(Some((
        end,
        Frame {
            fin,
            opcode,
            payload,
        },
    )))
}

/// The websocket key of an upgrade request head (request line first), or
/// `None` when it is not one.
#[must_use]
pub fn upgrade_key(lines: &[String]) -> Option<String> {
    let mut parts = lines.first()?.split(' ');
    if parts.next()? != "GET" || parts.next().is_none() || parts.next()? != "HTTP/1.1" {
        return None;
    }
    let field = |name: &str| {
        lines.iter().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_owned())
        })
    };
    let upgrade = field("Upgrade")?;
    if !upgrade
        .split(',')
        .any(|p| p.trim().eq_ignore_ascii_case("websocket"))
    {
        return None;
    }
    if field("Sec-WebSocket-Version")? != "13" {
        return None;
    }
    field("Sec-WebSocket-Key").filter(|k| !k.is_empty())
}

/// The running server.
#[derive(Debug)]
pub struct LocalHub {
    tx: broadcast::Sender<String>,
    addr: SocketAddr,
    task: JoinHandle<()>,
}

impl LocalHub {
    /// Binds `127.0.0.1:port` now (port 0: any free port) and serves on
    /// `handle` while `switch` is on.
    ///
    /// # Errors
    ///
    /// [`Error::Off`] with the switch off (nothing is bound); the bind's
    /// I/O error (the port taken, …).
    pub fn start(handle: &Handle, switch: &FeatureSwitch, port: u16) -> Result<Self> {
        if !switch.is_on() {
            return Err(Error::Off);
        }
        let std_listener =
            std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| Error::io(&e))?;
        std_listener
            .set_nonblocking(true)
            .map_err(|e| Error::io(&e))?;
        let addr = std_listener.local_addr().map_err(|e| Error::io(&e))?;
        let listener = {
            let _guard = handle.enter();
            TcpListener::from_std(std_listener).map_err(|e| Error::io(&e))?
        };
        let (tx, _) = broadcast::channel(QUEUE);
        let topic = tx.clone();
        let switch = switch.clone();
        let task = handle.spawn(async move {
            tokio::select! {
                biased;
                () = switch.turned_off() => {}
                () = accept_loop(listener, topic) => {}
            }
        });
        Ok(Self { tx, addr, task })
    }

    /// The bound address (always 127.0.0.1).
    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Sends `text` to every connected client; how many there are.
    pub fn publish(&self, text: &str) -> usize {
        self.tx.send(text.to_owned()).unwrap_or(0)
    }

    /// Whether the server task has ended (its switch turned off).
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }
}

impl Drop for LocalHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Accepts connections; the connections live in a [`JoinSet`] owned here,
/// so ending this task ends them all.
async fn accept_loop(listener: TcpListener, topic: broadcast::Sender<String>) {
    let mut clients = JoinSet::new();
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                if open.load(Ordering::Acquire) >= MAX_CLIENTS {
                    drop(stream);
                    continue;
                }
                open.fetch_add(1, Ordering::AcqRel);
                let rx = topic.subscribe();
                let open = Arc::clone(&open);
                clients.spawn(async move {
                    let _ = serve(stream, rx).await;
                    open.fetch_sub(1, Ordering::AcqRel);
                });
            }
            Some(_) = clients.join_next(), if !clients.is_empty() => {}
        }
    }
}

/// Reads one client frame, cancel-safe (consumed only when whole).
async fn client_frame(wire: &mut Wire<TcpStream>) -> Result<Frame> {
    loop {
        if let Some((n, frame)) = parse_client_frame(wire.buffered(), MAX_CLIENT_PAYLOAD)? {
            wire.consume(n);
            return Ok(frame);
        }
        if !wire.fill().await? {
            return Err(Error::Closed);
        }
    }
}

/// The request head's lines, request line first, to the empty line.
async fn read_request(wire: &mut Wire<TcpStream>) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    let mut total = 0;
    loop {
        let line = wire.read_line(MAX_LINE).await?.ok_or(Error::Closed)?;
        if line.is_empty() {
            return Ok(lines);
        }
        total = line.len().saturating_add(total);
        if total > MAX_HEADER_BYTES || lines.len() > MAX_HEADERS {
            wire.write_all(BAD_REQUEST).await?;
            return Err(Error::TooLarge {
                limit: MAX_HEADER_BYTES,
            });
        }
        lines.push(String::from_utf8_lossy(&line).into_owned());
    }
}

/// Web pages off this machine allowed to subscribe, as exact `Origin`
/// values: the `LiveSplit` One web app, a client of the "`LiveSplit` One
/// JSON Format" setting.
pub const ALLOWED_REMOTE_ORIGINS: [&str; 1] = ["https://one.livesplit.org"];

/// Whether an upgrade request head may be served by its `Origin`: none (a
/// program on this machine, not a browser), a page served from this
/// machine (`localhost`, `127.0.0.1`, `[::1]`, any scheme and port), or one
/// of [`ALLOWED_REMOTE_ORIGINS`] exactly. Any other web page, and the
/// opaque `null` origin, is refused.
#[must_use]
pub fn origin_allowed(lines: &[String]) -> bool {
    let Some(origin) = lines.iter().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("Origin").then(|| v.trim())
    }) else {
        return true;
    };
    if ALLOWED_REMOTE_ORIGINS
        .iter()
        .any(|allowed| origin.eq_ignore_ascii_case(allowed))
    {
        return true;
    }
    let Some((_, rest)) = origin.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let host = if authority.starts_with('[') {
        authority.split(']').next().map(|h| format!("{h}]"))
    } else {
        authority.split(':').next().map(str::to_owned)
    }
    .unwrap_or_default();
    ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .any(|local| host.eq_ignore_ascii_case(local))
}

/// One connection: the handshake, then the topic out and control frames in.
async fn serve(stream: TcpStream, mut rx: broadcast::Receiver<String>) -> Result<()> {
    let mut wire = Wire::new(stream);
    let lines = tokio::time::timeout(HANDSHAKE_DEADLINE, read_request(&mut wire))
        .await
        .map_err(|_| Error::Timeout)??;
    if !origin_allowed(&lines) {
        wire.write_all(BAD_REQUEST).await?;
        return Err(Error::Malformed("an origin off this machine"));
    }
    let Some(key) = upgrade_key(&lines) else {
        wire.write_all(BAD_REQUEST).await?;
        return Err(Error::Malformed("not a websocket upgrade"));
    };
    let reply = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        codec::ws_accept(&key)
    );
    wire.write_all(reply.as_bytes()).await?;
    loop {
        tokio::select! {
            message = rx.recv() => match message {
                Ok(text) => tokio::time::timeout(
                    WRITE_DEADLINE,
                    wire.write_all(&encode_server_frame(op::TEXT, text.as_bytes())),
                )
                .await
                .map_err(|_| Error::Timeout)??,
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            },
            frame = client_frame(&mut wire) => {
                let frame = match frame {
                    Ok(f) => f,
                    Err(e @ (Error::Malformed(_) | Error::TooLarge { .. })) => {
                        let _ = wire.write_all(&encode_server_frame(op::CLOSE, &1002u16.to_be_bytes())).await;
                        return Err(e);
                    }
                    Err(e) => return Err(e),
                };
                match frame.opcode {
                    op::PING => wire.write_all(&encode_server_frame(op::PONG, &frame.payload)).await?,
                    op::CLOSE => {
                        let _ = wire.write_all(&encode_server_frame(op::CLOSE, &frame.payload)).await;
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
    }
}
