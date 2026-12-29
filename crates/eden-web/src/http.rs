//! HTTP/1.1: the request bytes and the bounded response reader.
//! The line and field rules are sans-IO functions over bytes; the
//! reader drives them over a [`Wire`]. Eden-original, written from RFC 9112.
//!
//! **Untrusted input**:
//! - *Minimum valid response:* `HTTP/1.1 200 x\r\n\r\n` and a body the framing
//!   allows (empty for `Content-Length: 0`).
//! - *Maximum allocation:* [`MAX_LINE`] for the status line,
//!   [`MAX_HEADER_BYTES`] for the header block, the caller's body cap for the
//!   body. A declared length over the cap is refused before a byte of it
//!   is read.
//! - *Truncation:* EOF before the declared end is [`Error::Truncated`]; a
//!   close-delimited body ends at EOF (with or without TLS `close_notify`).
//! - *Unknown version:* `HTTP/1.0` reads close-delimited; anything else is
//!   [`Error::Malformed`]. *Invalid lengths:* malformed.

use std::fmt::Write as _;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::error::{Error, Result};
use crate::wire::Wire;

/// The longest status line, chunk-size line or header line.
pub const MAX_LINE: usize = 8 * 1024;
/// The longest header block.
pub const MAX_HEADER_BYTES: usize = 32 * 1024;
/// The most header fields.
pub const MAX_HEADERS: usize = 100;
/// The longest chunk-size line (size + extensions).
pub const MAX_CHUNK_LINE: usize = 1024;

/// A response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// The header fields, names lower-case, in order.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl Response {
    /// A 2xx status.
    #[must_use]
    pub const fn is_success(&self) -> bool {
        self.status >= 200 && self.status < 300
    }

    /// The first value of header `name` (lower-case).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// A request's head.
#[derive(Clone, Copy, Debug)]
pub struct Head<'a> {
    /// `GET`, `POST`.
    pub method: &'a str,
    /// Path and query.
    pub target: &'a str,
    /// The `Host` value.
    pub host: &'a str,
    /// Extra fields, after the fixed ones.
    pub headers: &'a [(&'a str, &'a str)],
}

/// The request's bytes: `Host`, then `headers`, then `Content-Length` when
/// there is a body; `Connection: close` unless `headers` sets `Connection`.
///
/// # Errors
///
/// [`Error::BadHeader`] for a name or value with CR, LF or NUL (or an empty
/// or non-token name).
pub fn request_bytes(head: &Head<'_>, body: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut text = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\n",
        head.method, head.target, head.host
    );
    let mut connection = false;
    for &(name, value) in head.headers {
        let token = !name.is_empty() && name.bytes().all(is_token);
        if !token || value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
            return Err(Error::BadHeader);
        }
        connection |= name.eq_ignore_ascii_case("connection");
        text.push_str(name);
        text.push_str(": ");
        text.push_str(value);
        text.push_str("\r\n");
    }
    if !connection {
        text.push_str("Connection: close\r\n");
    }
    if let Some(body) = body {
        let _ = write!(text, "Content-Length: {}\r\n", body.len());
    }
    text.push_str("\r\n");
    let mut out = text.into_bytes();
    if let Some(body) = body {
        out.extend_from_slice(body);
    }
    Ok(out)
}

/// An RFC 9110 token byte.
const fn is_token(b: u8) -> bool {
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

/// The status line: `(HTTP/1.1?, status)`.
///
/// # Errors
///
/// [`Error::Malformed`].
pub fn parse_status_line(line: &[u8]) -> Result<(bool, u16)> {
    let line = std::str::from_utf8(line).map_err(|_| Error::Malformed("status line"))?;
    let mut parts = line.splitn(3, ' ');
    let http11 = match parts.next() {
        Some("HTTP/1.1") => true,
        Some("HTTP/1.0") => false,
        _ => return Err(Error::Malformed("version")),
    };
    let code = parts.next().unwrap_or_default();
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Malformed("status code"));
    }
    let status: u16 = code.parse().map_err(|_| Error::Malformed("status code"))?;
    if !(100..=599).contains(&status) {
        return Err(Error::Malformed("status code"));
    }
    Ok((http11, status))
}

/// One header line: `(lower-case name, trimmed value)`.
///
/// # Errors
///
/// [`Error::Malformed`] (including obsolete line folding).
pub fn parse_field(line: &[u8]) -> Result<(String, String)> {
    let line = std::str::from_utf8(line).map_err(|_| Error::Malformed("header"))?;
    let (name, value) = line.split_once(':').ok_or(Error::Malformed("header"))?;
    if name.is_empty() || !name.bytes().all(is_token) {
        return Err(Error::Malformed("header name"));
    }
    Ok((name.to_ascii_lowercase(), value.trim().to_owned()))
}

/// A chunk-size line's size (extensions dropped).
///
/// # Errors
///
/// [`Error::Malformed`].
pub fn parse_chunk_size(line: &[u8]) -> Result<u64> {
    let size = line.split(|&b| b == b';').next().unwrap_or_default();
    let size = std::str::from_utf8(size)
        .map_err(|_| Error::Malformed("chunk size"))?
        .trim();
    if size.is_empty() || size.len() > 16 || !size.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Malformed("chunk size"));
    }
    u64::from_str_radix(size, 16).map_err(|_| Error::Malformed("chunk size"))
}

/// How a body is framed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// No body.
    None,
    /// `Content-Length`.
    Length(u64),
    /// `Transfer-Encoding: chunked` (HTTP/1.1).
    Chunked,
    /// To EOF.
    Close,
}

/// The status line and header fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResponseHead {
    /// `HTTP/1.0` (`false`) or `HTTP/1.1`.
    pub http11: bool,
    /// The status code.
    pub status: u16,
    /// The fields, names lower-case.
    pub headers: Vec<(String, String)>,
}

impl ResponseHead {
    /// The first value of `name`.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The body's framing for a request with `method`.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for a bad or conflicting `Content-Length`.
    pub fn framing(&self, method: &str) -> Result<Framing> {
        if method == "HEAD" || self.status < 200 || self.status == 204 || self.status == 304 {
            return Ok(Framing::None);
        }
        let chunked = self
            .headers
            .iter()
            .rfind(|(n, _)| n == "transfer-encoding")
            .is_some_and(|(_, v)| {
                v.rsplit(',')
                    .next()
                    .is_some_and(|last| last.trim().eq_ignore_ascii_case("chunked"))
            });
        if chunked && self.http11 {
            return Ok(Framing::Chunked);
        }
        let mut length: Option<u64> = None;
        for (_, value) in self.headers.iter().filter(|(n, _)| n == "content-length") {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Error::Malformed("content-length"));
            }
            let n: u64 = value
                .parse()
                .map_err(|_| Error::Malformed("content-length"))?;
            if length.is_some_and(|l| l != n) {
                return Err(Error::Malformed("content-length"));
            }
            length = Some(n);
        }
        Ok(length.map_or(Framing::Close, Framing::Length))
    }
}

/// Reads a status line and its header block.
///
/// # Errors
///
/// [`Error::Malformed`], [`Error::TooLarge`], [`Error::Truncated`], I/O.
pub async fn read_head<S: AsyncRead + AsyncWrite + Unpin>(
    wire: &mut Wire<S>,
) -> Result<ResponseHead> {
    let line = wire.read_line(MAX_LINE).await?.ok_or(Error::Truncated)?;
    let (http11, status) = parse_status_line(&line)?;
    let headers = read_fields(wire).await?;
    Ok(ResponseHead {
        http11,
        status,
        headers,
    })
}

/// Header fields up to the empty line (also chunked trailers).
async fn read_fields<S: AsyncRead + AsyncWrite + Unpin>(
    wire: &mut Wire<S>,
) -> Result<Vec<(String, String)>> {
    let mut headers = Vec::new();
    let mut total = 0usize;
    loop {
        let line = wire.read_line(MAX_LINE).await?.ok_or(Error::Truncated)?;
        if line.is_empty() {
            return Ok(headers);
        }
        total = total.saturating_add(line.len().saturating_add(2));
        if total > MAX_HEADER_BYTES {
            return Err(Error::TooLarge {
                limit: MAX_HEADER_BYTES,
            });
        }
        if headers.len() == MAX_HEADERS {
            return Err(Error::TooLarge { limit: MAX_HEADERS });
        }
        headers.push(parse_field(&line)?);
    }
}

/// Reads a full response to a request with `method`, the body at most
/// `max_body` bytes.
///
/// # Errors
///
/// As [`read_head`], plus [`Error::TooLarge`] for a body over `max_body`.
pub async fn read_response<S: AsyncRead + AsyncWrite + Unpin>(
    wire: &mut Wire<S>,
    method: &str,
    max_body: usize,
) -> Result<Response> {
    let head = read_head(wire).await?;
    let body = match head.framing(method)? {
        Framing::None => Vec::new(),
        Framing::Length(n) => {
            let n = usize::try_from(n).map_err(|_| Error::TooLarge { limit: max_body })?;
            if n > max_body {
                return Err(Error::TooLarge { limit: max_body });
            }
            wire.read_exact(n).await?
        }
        Framing::Chunked => read_chunked(wire, max_body).await?,
        Framing::Close => wire.read_to_close(max_body).await?,
    };
    Ok(Response {
        status: head.status,
        headers: head.headers,
        body,
    })
}

/// A chunked body (RFC 9112 §7.1), trailers read and dropped.
async fn read_chunked<S: AsyncRead + AsyncWrite + Unpin>(
    wire: &mut Wire<S>,
    max: usize,
) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let line = wire
            .read_line(MAX_CHUNK_LINE)
            .await?
            .ok_or(Error::Truncated)?;
        let size = parse_chunk_size(&line)?;
        if size == 0 {
            read_fields(wire).await?;
            return Ok(body);
        }
        let size = usize::try_from(size).map_err(|_| Error::TooLarge { limit: max })?;
        if body.len().saturating_add(size) > max {
            return Err(Error::TooLarge { limit: max });
        }
        body.extend_from_slice(&wire.read_exact(size).await?);
        let end = wire
            .read_line(0)
            .await
            .map_err(|e| match e {
                Error::TooLarge { .. } => Error::Malformed("chunk end"),
                e => e,
            })?
            .ok_or(Error::Truncated)?;
        if !end.is_empty() {
            return Err(Error::Malformed("chunk end"));
        }
    }
}
