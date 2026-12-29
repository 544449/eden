//! The response half of [`RustlsTransport`](super::RustlsTransport): an
//! HTTP/1.1 response reader that does no IO. The transport pushes whatever
//! each socket read returned, and the outcome must not depend on how the
//! bytes were split — the property the fuzz target
//! `crates/eden-network/fuzz/fuzz_targets/http_response.rs` attacks, and
//! `tests::every_split_of_every_seed_gives_the_one_outcome` pins on stable.
//!
//! Public so that the fuzz workspace, a separate crate, can drive it. Nothing
//! in Eden but the transport constructs one. Eden-original.
//!
//! # What it accepts
//!
//! RFC 9112 is the grammar. Retail's reader is `WinHTTP`, so its tolerances are
//! Windows platform behaviour, not known here; where a row goes beyond an RFC
//! requirement it is labelled an **Eden choice**. Any refusal is
//! [`NetworkError::Io`]; a body over the cap is [`NetworkError::BodyTooLarge`].
//!
//! | Input | Eden | Basis |
//! |---|---|---|
//! | line ends | CRLF. A bare CR or bare LF anywhere in a head refuses it | RFC 9112 §2.2 (bare LF is a MAY, bare CR is invalid-or-SP); the portal sends CRLF. Eden choice |
//! | status line | `HTTP/1.0` or `HTTP/1.1`, SP, exactly three digits `100`–`999`, then any bytes | RFC 9112 §4 (the reason phrase may be `obs-text`) |
//! | `1xx` but `101` | skipped; the next head is the response | RFC 9110 §15.2: a client MUST parse and ignore unexpected interim responses |
//! | `101` | refused | Eden never asks to switch protocols |
//! | a field line | `token ":" value`; whitespace before the colon refuses the head | RFC 9112 §5.1 (the smuggling shape). Eden choice for a response |
//! | non-UTF-8 bytes | accepted in the reason phrase and in every field this reader does not act on | RFC 9110 §5.5 `obs-text`. **Eden choice**: this used to refuse the whole head, and a byte Eden never interprets is not Eden's to refuse. The three fields it acts on have ASCII grammars, so a non-ASCII byte there fails them |
//! | `obs-fold` (a line starting SP/HTAB) | joined to the previous field with one SP; before the first field, refused | RFC 9112 §5.2: a user agent MUST replace each `obs-fold` with SP; §2.2 |
//! | `Content-Length` | `1*DIGIT`; repeats must agree; a list is refused; ignored under `Transfer-Encoding` | RFC 9112 §6.3 rules 3 and 5 |
//! | `Transfer-Encoding` | final coding `chunked` → chunked; any other → read to close | RFC 9112 §6.3 rule 4 |
//! | chunk size | `1*HEXDIG`, extensions after `;` ignored, line ≤ [`MAX_CHUNK_LINE_BYTES`] | RFC 9112 §7.1 |
//! | after chunk data | exactly CRLF, else refused | RFC 9112 §7.1 |
//! | trailers | read to the empty line, discarded | RFC 9112 §7.1.2 |
//! | `204`, `304` | no body, whatever the fields say | RFC 9112 §6.3 rule 1 |
//! | reuse | never after `close`, `HTTP/1.0` without `keep-alive`, a close-delimited body, `Content-Length` beside `Transfer-Encoding`, or a byte past the message | RFC 9112 §9.3, §6.1; the last so a desynchronised stream cannot start the next response mid-message |
//! | head size | ≤ [`MAX_HEAD_BYTES`] per head | Eden limit |
//!
//! Retail's portal reads exactly one response field, the status code, then the
//! body; every framing field is left to `WinHTTP`. Eden's `HttpResponse` is the
//! same pair.

use core::fmt;

use super::{HttpResponse, NetworkError, TimeoutPhase};

/// The largest head — status line, fields and the empty line — accepted, per
/// head (an interim response has its own).
pub const MAX_HEAD_BYTES: usize = 16 * 1024;

/// The largest chunk-size line accepted, extensions included.
pub const MAX_CHUNK_LINE_BYTES: usize = 1024;

/// The empty line that ends a head.
const HEAD_END: &[u8] = b"\r\n\r\n";
/// A line end.
const CRLF: &[u8] = b"\r\n";
/// RFC 9110 §15: status codes this reader gives a meaning.
const STATUS_SWITCHING_PROTOCOLS: u16 = 101;
/// See [`STATUS_SWITCHING_PROTOCOLS`].
const STATUS_NO_CONTENT: u16 = 204;
/// See [`STATUS_SWITCHING_PROTOCOLS`].
const STATUS_NOT_MODIFIED: u16 = 304;
/// The interim (`1xx`) class.
const INTERIM: core::ops::RangeInclusive<u16> = 100..=199;
/// A status code is exactly three digits (RFC 9112 §4).
const STATUS_DIGITS: usize = 3;
/// `Content-Length` is decimal; a chunk size is hexadecimal.
const DECIMAL: u32 = 10;
/// See [`DECIMAL`].
const HEX: u32 = 16;

/// One complete response, and whether its connection may carry the next.
pub struct Complete {
    /// The status and the body.
    pub response: HttpResponse,
    /// Whether the connection ended the message cleanly and may be reused.
    pub reusable: bool,
}

/// Status, length and reuse only: a portal body carries the game token.
impl fmt::Debug for Complete {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Complete")
            .field("status", &self.response.status)
            .field("body_len", &self.response.body.len())
            .field("reusable", &self.reusable)
            .finish()
    }
}

/// A sans-IO HTTP/1.1 response reader: [`push`](Self::push) every read,
/// [`finish`](Self::finish) at end of stream.
pub struct ResponseReader {
    cap: usize,
    /// Received and not yet consumed.
    pending: Vec<u8>,
    /// Where the next CRLF search in `pending` starts.
    scan_from: usize,
    state: State,
    status: u16,
    keep: bool,
    body: Vec<u8>,
    trailer_bytes: usize,
    started: bool,
}

/// State only: the pending bytes and the body are the server's.
impl fmt::Debug for ResponseReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResponseReader")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// What one step of [`ResponseReader::advance`] leaves to do.
enum Next {
    /// The state changed and the pending bytes may hold more.
    Again,
    /// Nothing more until the next push.
    Wait,
    /// The message is complete.
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Head,
    Length { left: usize },
    ChunkSize,
    ChunkData { left: usize },
    ChunkEnd,
    Trailers,
    UntilClose,
    Done,
}

impl ResponseReader {
    /// A reader for one response whose body may be at most `cap` bytes.
    #[must_use]
    pub const fn new(cap: usize) -> Self {
        Self {
            cap,
            pending: Vec::new(),
            scan_from: 0,
            state: State::Head,
            status: 0,
            keep: false,
            body: Vec::new(),
            trailer_bytes: 0,
            started: false,
        }
    }

    /// Whether any byte has been pushed. A reused connection that ends
    /// before one is stale, not broken.
    #[must_use]
    pub const fn started(&self) -> bool {
        self.started
    }

    /// Which deadline phase the next read belongs to.
    #[must_use]
    pub const fn phase(&self) -> TimeoutPhase {
        match self.state {
            State::Head => TimeoutPhase::ReceiveHeaders,
            _ => TimeoutPhase::ReceiveBody,
        }
    }

    /// Whether the body runs to end of stream, so a read error there is its
    /// end rather than a failure.
    #[must_use]
    pub const fn reads_to_close(&self) -> bool {
        matches!(self.state, State::UntilClose)
    }

    /// Feeds the next bytes from the connection. `Ok(None)`: more needed.
    ///
    /// # Errors
    ///
    /// [`NetworkError::Io`] for a malformed response, or for a push after
    /// the response completed; [`NetworkError::BodyTooLarge`] for a body
    /// over the cap, as soon as that is known.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Option<Complete>, NetworkError> {
        if self.state == State::Done {
            return Err(NetworkError::Io);
        }
        if !bytes.is_empty() {
            self.started = true;
        }
        self.pending.extend_from_slice(bytes);
        self.advance()
    }

    /// End of stream. Completes a close-delimited body; anything else ends
    /// mid-message, which is never a short `Ok`.
    ///
    /// # Errors
    ///
    /// [`NetworkError::Io`] unless the body was close-delimited.
    pub fn finish(&mut self) -> Result<Complete, NetworkError> {
        if self.state != State::UntilClose {
            return Err(NetworkError::Io);
        }
        self.keep = false;
        Ok(self.complete())
    }

    fn advance(&mut self) -> Result<Option<Complete>, NetworkError> {
        loop {
            let next = match self.state {
                State::Head => self.on_head()?,
                State::Length { left } => {
                    let left = self.take_body(left);
                    if left > 0 {
                        self.state = State::Length { left };
                        Next::Wait
                    } else {
                        Next::Done
                    }
                }
                State::ChunkSize => self.on_chunk_size()?,
                State::ChunkData { left } => {
                    let left = self.take_body(left);
                    self.state = if left > 0 {
                        State::ChunkData { left }
                    } else {
                        State::ChunkEnd
                    };
                    if left > 0 { Next::Wait } else { Next::Again }
                }
                State::ChunkEnd => self.on_chunk_end()?,
                State::Trailers => self.on_trailer_line()?,
                State::UntilClose => {
                    self.body.append(&mut self.pending);
                    if self.body.len() > self.cap {
                        return Err(NetworkError::BodyTooLarge { limit: self.cap });
                    }
                    Next::Wait
                }
                State::Done => return Err(NetworkError::Io),
            };
            match next {
                Next::Again => {}
                Next::Wait => return Ok(None),
                Next::Done => return Ok(Some(self.complete())),
            }
        }
    }

    /// A head: interim ones are skipped, the final one sets the framing.
    fn on_head(&mut self) -> Result<Next, NetworkError> {
        let Some(end) = find(&self.pending, HEAD_END, self.scan_from) else {
            if self.pending.len() > MAX_HEAD_BYTES {
                return Err(NetworkError::Io);
            }
            // The terminator may straddle this push and the next.
            self.scan_from = self
                .pending
                .len()
                .saturating_sub(HEAD_END.len().saturating_sub(1));
            return Ok(Next::Wait);
        };
        let head_len = end.saturating_add(HEAD_END.len());
        if head_len > MAX_HEAD_BYTES {
            return Err(NetworkError::Io);
        }
        let head =
            parse_head(self.pending.get(..head_len).unwrap_or_default()).ok_or(NetworkError::Io)?;
        self.consume(head_len);
        match head.status {
            STATUS_SWITCHING_PROTOCOLS => return Err(NetworkError::Io),
            status if INTERIM.contains(&status) => return Ok(Next::Again),
            _ => {}
        }
        self.status = head.status;
        self.keep = head.keep_alive;
        match head.framing {
            Framing::Length(len) if len > self.cap => {
                return Err(NetworkError::BodyTooLarge { limit: self.cap });
            }
            Framing::Length(0) => return Ok(Next::Done),
            Framing::Length(left) => self.state = State::Length { left },
            Framing::Chunked => self.state = State::ChunkSize,
            Framing::UntilClose => {
                self.keep = false;
                self.state = State::UntilClose;
            }
        }
        Ok(Next::Again)
    }

    fn on_chunk_size(&mut self) -> Result<Next, NetworkError> {
        let Some(line) = self.line(MAX_CHUNK_LINE_BYTES)? else {
            return Ok(Next::Wait);
        };
        let size = parse_chunk_size(self.pending.get(..line).unwrap_or_default())
            .ok_or(NetworkError::Io)?;
        self.consume(line.saturating_add(CRLF.len()));
        if size == 0 {
            self.state = State::Trailers;
            return Ok(Next::Again);
        }
        if self
            .body
            .len()
            .checked_add(size)
            .is_none_or(|n| n > self.cap)
        {
            return Err(NetworkError::BodyTooLarge { limit: self.cap });
        }
        self.state = State::ChunkData { left: size };
        Ok(Next::Again)
    }

    /// Chunk data ends in exactly CRLF (RFC 9112 §7.1).
    fn on_chunk_end(&mut self) -> Result<Next, NetworkError> {
        match self.pending.get(..CRLF.len()) {
            Some(CRLF) => {}
            Some(_) => return Err(NetworkError::Io),
            None if !CRLF.starts_with(&self.pending) => return Err(NetworkError::Io),
            None => return Ok(Next::Wait),
        }
        self.consume(CRLF.len());
        self.state = State::ChunkSize;
        Ok(Next::Again)
    }

    /// One trailer line, discarded; the empty line ends the message.
    fn on_trailer_line(&mut self) -> Result<Next, NetworkError> {
        let budget = MAX_HEAD_BYTES.saturating_sub(self.trailer_bytes);
        let Some(line) = self.line(budget)? else {
            return Ok(Next::Wait);
        };
        let field = self.pending.get(..line).unwrap_or_default();
        if field.contains(&b'\r') || field.contains(&b'\n') {
            return Err(NetworkError::Io);
        }
        let used = line.saturating_add(CRLF.len());
        self.consume(used);
        if line == 0 {
            return Ok(Next::Done);
        }
        self.trailer_bytes = self.trailer_bytes.saturating_add(used);
        Ok(Next::Again)
    }

    /// The offset of the next CRLF in `pending`, if one arrived within
    /// `limit` bytes.
    fn line(&mut self, limit: usize) -> Result<Option<usize>, NetworkError> {
        // `limit` bytes and the CR of a CRLF still to be completed.
        let straddle = CRLF.len().saturating_sub(1);
        if let Some(at) = find(&self.pending, CRLF, self.scan_from) {
            if at > limit {
                return Err(NetworkError::Io);
            }
            return Ok(Some(at));
        }
        if self.pending.len() > limit.saturating_add(straddle) {
            return Err(NetworkError::Io);
        }
        self.scan_from = self.pending.len().saturating_sub(straddle);
        Ok(None)
    }

    /// Moves up to `left` pending bytes into the body; returns what is left.
    fn take_body(&mut self, left: usize) -> usize {
        let take = left.min(self.pending.len());
        self.body.extend(self.pending.drain(..take));
        self.scan_from = 0;
        left.saturating_sub(take)
    }

    fn consume(&mut self, n: usize) {
        self.pending.drain(..n.min(self.pending.len()));
        self.scan_from = 0;
    }

    fn complete(&mut self) -> Complete {
        self.state = State::Done;
        Complete {
            response: HttpResponse {
                status: self.status,
                body: core::mem::take(&mut self.body),
            },
            reusable: self.keep && self.pending.is_empty(),
        }
    }
}

/// The first `needle` in `hay` at or after `from`.
fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .and_then(|at| at.checked_add(from))
}

enum Framing {
    Length(usize),
    Chunked,
    UntilClose,
}

struct Head {
    status: u16,
    framing: Framing,
    keep_alive: bool,
}

/// One head, `\r\n\r\n` included. `None` = refused.
fn parse_head(head: &[u8]) -> Option<Head> {
    let text = head.strip_suffix(HEAD_END)?;
    let lines = crlf_lines(text);
    if lines
        .iter()
        .any(|l| l.contains(&b'\r') || l.contains(&b'\n'))
    {
        return None;
    }
    let (status_line, field_lines) = lines.split_first()?;
    let (http11, status) = parse_status_line(status_line)?;

    let mut content_length: Option<usize> = None;
    let mut transfer_encoding = false;
    let mut chunked = false;
    let mut close = false;
    let mut keep_alive = false;
    for (name, value) in fields(field_lines)? {
        if name.eq_ignore_ascii_case(b"content-length") {
            let len = parse_decimal(&value)?;
            if content_length.is_some_and(|prev| prev != len) {
                return None;
            }
            content_length = Some(len);
        } else if name.eq_ignore_ascii_case(b"transfer-encoding") {
            transfer_encoding = true;
            if let Some(last) = value
                .rsplit(|&b| b == b',')
                .map(trim_ows)
                .find(|t| !t.is_empty())
            {
                chunked = last.eq_ignore_ascii_case(b"chunked");
            }
        } else if name.eq_ignore_ascii_case(b"connection") {
            for token in value.split(|&b| b == b',').map(trim_ows) {
                close |= token.eq_ignore_ascii_case(b"close");
                keep_alive |= token.eq_ignore_ascii_case(b"keep-alive");
            }
        }
    }

    let framing = if status == STATUS_NO_CONTENT
        || status == STATUS_NOT_MODIFIED
        || INTERIM.contains(&status)
    {
        Framing::Length(0)
    } else if transfer_encoding {
        if chunked {
            Framing::Chunked
        } else {
            Framing::UntilClose
        }
    } else if let Some(len) = content_length {
        Framing::Length(len)
    } else {
        Framing::UntilClose
    };
    let keep_alive =
        !close && (http11 || keep_alive) && !(transfer_encoding && content_length.is_some());
    Some(Head {
        status,
        framing,
        keep_alive,
    })
}

fn crlf_lines(mut text: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    while let Some(at) = find(text, CRLF, 0) {
        let (line, rest) = text.split_at(at);
        lines.push(line);
        text = rest.get(CRLF.len()..).unwrap_or_default();
    }
    lines.push(text);
    lines
}

/// `(is HTTP/1.1, status)`.
fn parse_status_line(line: &[u8]) -> Option<(bool, u16)> {
    let (version, rest) = split_once(line, b' ')?;
    let http11 = match version {
        b"HTTP/1.1" => true,
        b"HTTP/1.0" => false,
        _ => return None,
    };
    let code = split_once(rest, b' ').map_or(rest, |(code, _reason)| code);
    if code.len() != STATUS_DIGITS {
        return None;
    }
    let status = u16::try_from(digits(code, DECIMAL)?).ok()?;
    (status >= *INTERIM.start()).then_some((http11, status))
}

/// Field lines as `(name, value)`, `obs-fold` joined with one SP.
fn fields<'a>(lines: &[&'a [u8]]) -> Option<Vec<(&'a [u8], Vec<u8>)>> {
    let mut out: Vec<(&[u8], Vec<u8>)> = Vec::new();
    for line in lines {
        if line.first().is_some_and(|&b| b == b' ' || b == b'\t') {
            let (_, value) = out.last_mut()?;
            value.push(b' ');
            value.extend_from_slice(trim_ows(line));
            continue;
        }
        let (name, value) = split_once(line, b':')?;
        if name.is_empty() || !name.iter().all(|&b| is_tchar(b)) {
            return None;
        }
        out.push((name, trim_ows(value).to_vec()));
    }
    Some(out)
}

/// RFC 9110 §5.6.2 `tchar`.
const fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn trim_ows(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|&b| b != b' ' && b != b'\t')
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|&b| b != b' ' && b != b'\t')
        .map_or(start, |at| at.saturating_add(1));
    bytes.get(start..end).unwrap_or_default()
}

fn split_once(bytes: &[u8], at: u8) -> Option<(&[u8], &[u8])> {
    let pos = bytes.iter().position(|&b| b == at)?;
    let (head, tail) = bytes.split_at(pos);
    Some((head, tail.get(1..).unwrap_or_default()))
}

/// One or more digits in `radix` and nothing else — no sign, no space, no
/// list — that fit a `usize`.
fn digits(bytes: &[u8], radix: u32) -> Option<usize> {
    if bytes.is_empty() {
        return None;
    }
    bytes.iter().try_fold(0usize, |acc, &b| {
        let digit = usize::try_from(char::from(b).to_digit(radix)?).ok()?;
        acc.checked_mul(usize::try_from(radix).ok()?)?
            .checked_add(digit)
    })
}

/// `Content-Length`: `1*DIGIT`.
fn parse_decimal(bytes: &[u8]) -> Option<usize> {
    digits(bytes, DECIMAL)
}

/// `1*HEXDIG [ BWS ";" chunk-ext ]`.
fn parse_chunk_size(line: &[u8]) -> Option<usize> {
    let size = split_once(line, b';').map_or(line, |(size, _ext)| size);
    // BWS may follow the size, never precede it.
    if size.first().is_some_and(|&b| b == b' ' || b == b'\t') {
        return None;
    }
    digits(trim_ows(size), HEX)
}

#[cfg(test)]
mod tests;
