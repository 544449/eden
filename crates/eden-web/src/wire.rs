//! The async byte layer under the sans-IO codecs: a buffered
//! reader and a writer over any `AsyncRead + AsyncWrite`, with every read
//! bounded. It names only tokio's core I/O traits (no `io-util`).
//!
//! **Cancel-safe** where a feed needs it: [`Wire::ensure`] only adds to the
//! buffer, and [`Wire::flush_out`] drains the outgoing buffer as it is
//! written, so a future dropped mid-way loses no byte and writes no half
//! frame twice.

use std::future::poll_fn;
use std::pin::Pin;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::error::{Error, Result};

/// The read chunk.
const CHUNK: usize = 8 * 1024;

/// A stream with a read buffer.
#[derive(Debug)]
pub struct Wire<S> {
    io: S,
    buf: Vec<u8>,
    pos: usize,
    out: Vec<u8>,
    /// The read chunk, on the heap so the futures stay small.
    scratch: Vec<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Wire<S> {
    /// Wraps `io`.
    pub fn new(io: S) -> Self {
        Self {
            io,
            buf: Vec::new(),
            pos: 0,
            out: Vec::new(),
            scratch: Vec::new(),
        }
    }

    /// Fills until at least `n` bytes are buffered: `Ok(false)` at EOF
    /// first. Cancel-safe.
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn ensure(&mut self, n: usize) -> Result<bool> {
        while self.buffered().len() < n {
            if !self.fill().await? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Drops `n` buffered bytes (at most what is buffered).
    pub fn consume(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n).min(self.buf.len());
    }

    /// Queues `bytes` for [`Self::flush_out`].
    pub fn queue(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    /// Writes the queued bytes, dropping each as it is written, then
    /// flushes. Cancel-safe: what was not written stays queued.
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn flush_out(&mut self) -> Result<()> {
        while !self.out.is_empty() {
            let n = poll_fn(|cx| Pin::new(&mut self.io).poll_write(cx, &self.out))
                .await
                .map_err(|e| Error::io(&e))?;
            if n == 0 {
                return Err(Error::Io(std::io::ErrorKind::WriteZero));
            }
            self.out.drain(..n);
        }
        poll_fn(|cx| Pin::new(&mut self.io).poll_flush(cx))
            .await
            .map_err(|e| Error::io(&e))
    }

    /// How many bytes the read buffer holds, consumed ones included (tests).
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.buf.len()
    }

    /// The bytes read and not yet consumed.
    #[must_use]
    pub fn buffered(&self) -> &[u8] {
        self.buf.get(self.pos..).unwrap_or_default()
    }

    /// Reads more into the buffer: `Ok(false)` at EOF. A missing TLS
    /// `close_notify` (`UnexpectedEof`) is EOF too.
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn fill(&mut self) -> Result<bool> {
        // Drop the consumed bytes once they are more than half the buffer,
        // so a stream whose reads never end on a frame boundary stays
        // bounded on a long-lived connection.
        if self.pos > 0 && self.pos.saturating_mul(2) > self.buf.len() {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        self.scratch.resize(CHUNK, 0);
        let chunk = &mut self.scratch;
        let io = &mut self.io;
        let n = poll_fn(|cx| {
            let mut rb = ReadBuf::new(chunk);
            Pin::new(&mut *io)
                .poll_read(cx, &mut rb)
                .map_ok(|()| rb.filled().len())
        })
        .await;
        match n {
            Ok(0) => Ok(false),
            Ok(n) => {
                let read = self.scratch.get(..n).unwrap_or_default();
                self.buf.extend_from_slice(read);
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
            Err(e) => Err(Error::io(&e)),
        }
    }

    /// One line without CRLF (a bare LF accepted), at most `limit` bytes;
    /// `Ok(None)` at EOF before any byte.
    ///
    /// # Errors
    ///
    /// [`Error::TooLarge`] past `limit`; EOF inside the line is
    /// [`Error::Truncated`].
    pub async fn read_line(&mut self, limit: usize) -> Result<Option<Vec<u8>>> {
        loop {
            if let Some(i) = self.buffered().iter().position(|&b| b == b'\n') {
                let mut line = self.buffered().get(..i).unwrap_or_default().to_vec();
                self.consume(i.saturating_add(1));
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if line.len() > limit {
                    return Err(Error::TooLarge { limit });
                }
                return Ok(Some(line));
            }
            if self.buffered().len() > limit.saturating_add(1) {
                return Err(Error::TooLarge { limit });
            }
            if !self.fill().await? {
                return if self.buffered().is_empty() {
                    Ok(None)
                } else {
                    Err(Error::Truncated)
                };
            }
        }
    }

    /// Exactly `n` bytes (`n` is the caller's, already checked against its
    /// cap).
    ///
    /// # Errors
    ///
    /// EOF first is [`Error::Truncated`].
    pub async fn read_exact(&mut self, n: usize) -> Result<Vec<u8>> {
        while self.buffered().len() < n {
            if !self.fill().await? {
                return Err(Error::Truncated);
            }
        }
        let out = self.buffered().get(..n).unwrap_or_default().to_vec();
        self.consume(n);
        Ok(out)
    }

    /// Everything to EOF, at most `max` bytes.
    ///
    /// # Errors
    ///
    /// [`Error::TooLarge`] past `max`.
    pub async fn read_to_close(&mut self, max: usize) -> Result<Vec<u8>> {
        loop {
            if self.buffered().len() > max {
                return Err(Error::TooLarge { limit: max });
            }
            if !self.fill().await? {
                let out = self.buffered().to_vec();
                self.pos = self.buf.len();
                return Ok(out);
            }
        }
    }

    /// Writes `bytes` and flushes.
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        self.queue(bytes);
        self.flush_out().await
    }
}
