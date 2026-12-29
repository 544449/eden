//! A plain TCP client to a program on this machine: **127.0.0.1 only**
//! (GWToolbox's Teamspeak 3 `ClientQuery` socket, `TeamspeakModule.cpp`
//! 300-343). Every read and write has the deadline given at connect
//! (`SO_RCVTIMEO` / `SO_SNDTIMEO`).
//!
//! [`LocalTcp::poll`] is GWToolbox's `PollSocket` (140-165): it sends the
//! request, then reads chunks until one the caller's `last` says ends the
//! answer, the peer closes, or a read times out. A connection is refused
//! with the feature's gate closed before any socket is opened.
//!
//! Eden-original glue; the read loop is GWToolbox's.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::TcpStream;

use crate::{Error, Gate, Result};

/// A read's buffer (`response_buffer[2048]`, one byte kept for the NUL).
pub const CHUNK: usize = 2047;
/// The most bytes one [`LocalTcp::poll`] keeps (OURS: a bound).
pub const MAX_ANSWER: usize = 1 << 20;

/// A connection to 127.0.0.1.
#[derive(Debug)]
pub struct LocalTcp {
    stream: TcpStream,
    deadline: Duration,
}

impl LocalTcp {
    /// Connects to `127.0.0.1:port` with `deadline` for each operation.
    ///
    /// # Errors
    ///
    /// [`Error::Off`] with `gate` closed, before anything else;
    /// [`Error::Connect`] when nothing answers; [`Error::Timeout`].
    pub async fn connect(gate: Gate, port: u16, deadline: Duration) -> Result<Self> {
        if !gate.is_open() {
            return Err(Error::Off);
        }
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = tokio::time::timeout(deadline, TcpStream::connect(addr))
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Connect)?;
        Ok(Self { stream, deadline })
    }

    /// Sends `request` (nothing when empty), then reads chunks until `last`
    /// says a chunk ends the answer, the peer closes or a read times out;
    /// the chunks read, in order.
    ///
    /// # Errors
    ///
    /// The send's failure or deadline (GWToolbox's `send` `SOCKET_ERROR`).
    pub async fn poll(
        &mut self,
        request: &[u8],
        last: impl Fn(&[u8]) -> bool,
    ) -> Result<Vec<Vec<u8>>> {
        if !request.is_empty() {
            tokio::time::timeout(self.deadline, write_all(&self.stream, request))
                .await
                .map_err(|_| Error::Timeout)??;
        }
        let mut chunks = Vec::new();
        let mut kept = 0usize;
        let mut buf = [0u8; CHUNK];
        loop {
            let n = match tokio::time::timeout(self.deadline, read(&self.stream, &mut buf)).await {
                Ok(Ok(n)) if n > 0 => n,
                _ => break,
            };
            let chunk = buf.get(..n).unwrap_or_default().to_vec();
            let end = last(&chunk);
            kept = kept.saturating_add(n);
            chunks.push(chunk);
            if end || kept >= MAX_ANSWER {
                break;
            }
        }
        Ok(chunks)
    }
}

/// Writes all of `bytes` (the crate has no `io-util`: `try_write`).
async fn write_all(stream: &TcpStream, mut bytes: &[u8]) -> Result<()> {
    while !bytes.is_empty() {
        stream.writable().await.map_err(|e| Error::Io(e.kind()))?;
        match stream.try_write(bytes) {
            Ok(n) => bytes = bytes.get(n..).unwrap_or_default(),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(Error::Io(e.kind())),
        }
    }
    Ok(())
}

/// One read into `buf`: its length, 0 at the peer's close.
async fn read(stream: &TcpStream, buf: &mut [u8]) -> Result<usize> {
    loop {
        stream.readable().await.map_err(|e| Error::Io(e.kind()))?;
        match stream.try_read(buf) {
            Ok(n) => return Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(Error::Io(e.kind())),
        }
    }
}
