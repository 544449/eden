//! The one real [`HttpTransport`]: HTTP/1.1 written by Eden, over `rustls`.
//!
//! # Why Eden writes its own request bytes
//!
//! Eden keeps `rustls` for the portal — the TLS fingerprint differs from retail's
//! `WinHTTP` over `SChannel`, but **everything above TLS matches retail.** That is
//! three things `ureq` could not do, which is why it is gone from this file:
//!
//! 1. **A `User-Agent`.** Retail's is `WinHttpOpen`'s session agent,
//!    the product name and the build id, e.g. `<product>/38833.0 (Win32)`. The
//!    build id is a **runtime** value, the same one the auth connect header
//!    carries, which is why [`RustlsTransport::new`] takes it. The portal sets
//!    only `Authorization`, but the wire carries this header too.
//! 2. **Header-name case.** `WinHTTP` writes Title-Case; `ureq` 3 writes every
//!    name lower-case through `http::HeaderName` and cannot be told otherwise.
//! 3. **`WinHTTP`'s header set and order**: `Connection: Keep-Alive`, the
//!    caller's headers, `User-Agent`, `Content-Length` when there is a body,
//!    `Host` — see [`REQUEST_HEADER_ORDER`]. Assumed: it is Windows platform
//!    behaviour; the order is one table.
//!
//! # The properties this file holds
//!
//! 1. **Certificate verification cannot be turned off**. The
//!    verifying `rustls::ClientConfig` is built in [`RustlsTransport::new`]
//!    from `webpki-roots` with the graviola provider; no argument, key,
//!    variable or feature reaches its verifier. **One exception:** a
//!    transport given an
//!    [`UnverifiedPortal`](super::UnverifiedPortal) holds a second
//!    configuration, used only for an origin built from that same value
//!    (`super::unverified`'s module docs). `super::tests::no_certificate_verification_escape_hatch_exists`
//!    keeps the lexical check.
//! 2. **The crypto provider is per-config**, `builder_with_provider`, never
//!    `CryptoProvider::install_default` — a process-global seizure the
//!    dependency policy refuses.
//! 3. **The dial policy runs before resolution**: a non-loopback
//!    origin needs a [`LiveDial`](crate::transport::dial::LiveDial).
//! 4. **Redirects are not followed.** A 3xx is returned
//!    as a response. *Retail's `WinHTTP` would follow one*; following one is
//!    how an `Authorization` header reaches a host Eden never chose.
//! 5. **The response body is capped** at the caller's `max_response_bytes`:
//!    exactly the cap succeeds, one byte over is
//!    [`NetworkError::BodyTooLarge`], never a truncation.
//! 6. **The deadline is on the sockets, per request**: every connect, write
//!    and read takes the time left of `budget`; nothing wraps the call. Only
//!    the name lookup, which takes no timeout, waits on a thread of its own
//!    (`resolve_by`).
//! 7. **No foreign value reaches an error or a log line.** Every failure is
//!    classified by hand into unit-like variants; nothing is kept in a
//!    `source()`.
//! 8. **Header injection is refused, not sanitised.** A value with CR, LF or
//!    NUL is [`NetworkError::Connect`] before any socket opens — the session
//!    id is server-supplied.
//! 9. **The response grammar is one sans-IO reader**,
//!    [`ResponseReader`](super::response::ResponseReader), fuzzed and
//!    split-tested; this file only moves bytes into it.
//!
//! # Connection reuse
//!
//! Retail makes one `WinHttpConnect` and request handle per request on one
//! session, and `WinHTTP` pools the sockets per session with keep-alive. Here:
//! one idle connection per origin, kept after a response that left it
//! reusable, taken by the next request to that origin. A request whose
//! reused connection turns out dead **before any response byte** is retried
//! once on a fresh one, which is what `WinHTTP` does for a stale pooled socket.
//!
//! # What is NOT proven by anything in this file
//!
//! **No test here speaks to the game's servers**. Every test drives a loopback
//! listener speaking plain HTTP/1.1. The TLS path is not exercised by any test
//! in this crate — a loopback TLS server needs a certificate generator Eden has
//! not admitted.
//!
//! # Panics
//!
//! `graviola` asserts on x86-64 CPUs older than Haswell when the first
//! handshake runs; it is not a `Result`. Such a CPU now gets the pure-Rust
//! fallback instead (`super::provider`), so the assert is not reached.

use core::fmt;
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eden_core::Scheme;

use super::response::ResponseReader;
use super::{
    HTTP_PORT, HTTPS_PORT, HttpMethod, HttpRequest, HttpResponse, HttpTransport, NetworkError,
    TimeoutPhase, UnverifiedPortal,
};
use crate::transport::dial::{self, LiveDial};

/// The client's product name, the `%s` of retail's user agent.
pub const PRODUCT_NAME: &str = "Gw";

/// The headers Eden writes, in the order `WinHTTP` writes them. Assumed. `"*"`
/// is where the caller's headers go, in the caller's order and case.
/// `Content-Length` is written only for `POST`.
pub const REQUEST_HEADER_ORDER: [&str; 5] =
    ["Connection", "*", "User-Agent", "Content-Length", "Host"];

/// Capacity hint for a request head; the portal's heads are ~200 bytes.
const REQUEST_HEAD_CAPACITY: usize = 256;

/// Bytes asked of the socket per read.
const READ_CHUNK_BYTES: usize = 4096;

/// Retail's user agent for `build_id`: `<product>/<build>.0 (Win32)`.
#[must_use]
pub fn user_agent(build_id: u32) -> String {
    format!("{PRODUCT_NAME}/{build_id}.0 (Win32)")
}

/// The blocking portal transport.
pub struct RustlsTransport {
    tls: Arc<rustls::ClientConfig>,
    /// The custom portal reached without certificate verification, and the
    /// configuration for it ([`RustlsTransport::with_unverified_portal`]).
    unverified: Option<(UnverifiedPortal, Arc<rustls::ClientConfig>)>,
    user_agent: String,
    /// One idle connection per origin and security ([`Security`]).
    idle: Mutex<HashMap<(Security, String, u16), Stream>>,
    /// Whether the user lent a `LiveDial`. `false` = loopback origins only.
    live: bool,
}

/// How a connection is secured: part of the idle pool's key, so a verified
/// request never rides a connection made without verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Security {
    Plain,
    Verified,
    Unverified,
}

/// Opaque: `PortalClient` derives `Debug` over its transport.
impl fmt::Debug for RustlsTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RustlsTransport { .. }")
    }
}

impl RustlsTransport {
    /// Builds the transport for `build_id` — the build id of the client Eden is
    /// behaving as, the same one the auth connect header sends. No IO happens
    /// here.
    ///
    /// # Panics
    ///
    /// Only if `rustls` rejects its own safe default protocol versions for
    /// the graviola provider, which is a build-time property of the pinned
    /// crates rather than of any input.
    #[must_use]
    pub fn new(build_id: u32) -> Self {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        #[allow(
            clippy::expect_used,
            reason = "both providers support rustls's default versions; a failure is a pinned-crate defect"
        )]
        // Graviola, or the fallback on a CPU without its
        // features (`super::provider`).
        let tls =
            rustls::ClientConfig::builder_with_provider(Arc::new(super::provider::backend().tls()))
                .with_safe_default_protocol_versions()
                .expect("the provider supports the default TLS versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
        Self {
            tls: Arc::new(tls),
            unverified: None,
            user_agent: user_agent(build_id),
            idle: Mutex::new(HashMap::new()),
            live: false,
        }
    }

    /// Admits non-loopback origins, for the user's run against real hosts
    /// ([`LiveDial::from_selection`]). A permission, not configuration:
    /// nothing here reaches TLS, headers or redirects.
    #[must_use]
    pub const fn with_live_dial(mut self, _permit: &LiveDial) -> Self {
        self.live = true;
        self
    }

    /// Lets this transport reach `portal` — the operator's custom portal —
    /// over TLS without verifying its certificate. Only
    /// an [`Origin::unverified_portal`](super::Origin::unverified_portal) of
    /// the same host and port uses it; every other origin is verified.
    #[must_use]
    pub fn with_unverified_portal(mut self, portal: &UnverifiedPortal) -> Self {
        self.unverified = Some((portal.clone(), Arc::new(super::unverified::client_config())));
        self
    }

    fn take_idle(&self, key: &(Security, String, u16)) -> Option<Stream> {
        self.idle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(key)
    }

    fn put_idle(&self, key: (Security, String, u16), stream: Stream) {
        self.idle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, stream);
    }

    fn open(
        host: &str,
        port: u16,
        tls: Option<&Arc<rustls::ClientConfig>>,
        deadline: Instant,
    ) -> Result<Stream, Failure> {
        let name = host.to_owned();
        let addrs = resolve_by(deadline, move || {
            Ok((name.as_str(), port).to_socket_addrs()?.collect())
        })?;
        let tcp = connect_any(&addrs, deadline)?;
        let Some(tls) = tls else {
            return Ok(Stream::Plain(tcp));
        };
        let name = rustls::pki_types::ServerName::try_from(host.to_owned())
            .map_err(|_| Failure::Final(NetworkError::Connect))?;
        let conn = rustls::ClientConnection::new(Arc::clone(tls), name)
            .map_err(|_| Failure::Final(NetworkError::Tls))?;
        let mut stream = rustls::StreamOwned::new(conn, tcp);
        while stream.conn.is_handshaking() {
            let Some(left) = remaining(deadline) else {
                return Err(timeout(TimeoutPhase::TlsHandshake));
            };
            set_timeouts(&stream.sock, left);
            match stream.conn.complete_io(&mut stream.sock) {
                Ok(_) => {}
                Err(e) if is_timeout(&e) => return Err(timeout(TimeoutPhase::TlsHandshake)),
                Err(e) if e.kind() == ErrorKind::InvalidData => {
                    return Err(Failure::Final(NetworkError::Tls));
                }
                Err(_) => return Err(Failure::Final(NetworkError::Tls)),
            }
        }
        Ok(Stream::Tls(Box::new(stream)))
    }
}

/// Runs `lookup` until `deadline`.
///
/// The system's name lookup takes no timeout, so it has a thread of its own;
/// one still running at the deadline is left to end there, holding no socket
/// and no slot of the caller's thread pool.
fn resolve_by(
    deadline: Instant,
    lookup: impl FnOnce() -> std::io::Result<Vec<SocketAddr>> + Send + 'static,
) -> Result<Vec<SocketAddr>, Failure> {
    let Some(left) = remaining(deadline) else {
        return Err(timeout(TimeoutPhase::Resolve));
    };
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("portal-lookup".to_owned())
        .spawn(move || {
            // Nobody listens after the deadline.
            let _ = tx.send(lookup());
        })
        .map_err(|_| Failure::Final(NetworkError::Connect))?;
    match rx.recv_timeout(left) {
        Ok(Ok(addrs)) => Ok(addrs),
        Err(RecvTimeoutError::Timeout) => Err(timeout(TimeoutPhase::Resolve)),
        Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
            Err(Failure::Final(NetworkError::Connect))
        }
    }
}

/// Connects to the first of `addrs` that answers before `deadline`.
///
/// Each address gets an even share of the time left, and the last gets all
/// of it, so one that never answers cannot starve the rest.
fn connect_any(addrs: &[SocketAddr], deadline: Instant) -> Result<TcpStream, Failure> {
    let mut timed_out = false;
    for (tried, addr) in addrs.iter().enumerate() {
        let Some(left) = remaining(deadline) else {
            // Resolution had finished: the budget went on connects.
            return Err(timeout(TimeoutPhase::Connect));
        };
        let untried = u32::try_from(addrs.len().saturating_sub(tried)).unwrap_or(u32::MAX);
        let share = left
            .checked_div(untried)
            .filter(|d| !d.is_zero())
            .unwrap_or(left);
        match TcpStream::connect_timeout(addr, share) {
            Ok(stream) => return Ok(stream),
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                timed_out = true;
            }
            Err(_) => {}
        }
    }
    Err(if timed_out {
        timeout(TimeoutPhase::Connect)
    } else {
        Failure::Final(NetworkError::Connect)
    })
}

/// One attempt on one stream. `Failure::Stale` means the stream died before a
/// single response byte, which is retryable on a fresh one.
fn exchange(
    stream: &mut Stream,
    head: &[u8],
    body: &[u8],
    cap: usize,
    deadline: Instant,
) -> Result<(HttpResponse, bool), Failure> {
    write_all(stream, head, deadline)?;
    write_all(stream, body, deadline)?;
    read_response(stream, cap, deadline)
}

impl HttpTransport for RustlsTransport {
    fn execute(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, NetworkError> {
        // The only rendering of the target this function produces. The query
        // is the bearer credential on endpoint #6, so no URI is ever built
        // for anything but the socket.
        tracing::debug!(
            http.method = %req.method,
            endpoint = %req.endpoint(),
            "portal request",
        );
        let host = req.origin.host();
        // Before any lookup.
        if !self.live && !dial::is_loopback_host(host) {
            return Err(NetworkError::DialRefused);
        }
        // The test-build fence, below the policy and independent of
        // it, so removing the check above cannot make a test dial out.
        #[cfg(test)]
        dial::test_fence(host).map_err(|_| NetworkError::TestFenced)?;
        let deadline = Instant::now()
            .checked_add(req.budget)
            .unwrap_or_else(Instant::now);
        let head = request_head(req, &self.user_agent)?;
        let body = match req.method {
            HttpMethod::Get => &[][..],
            HttpMethod::Post => req.body.as_bytes_on_wire(),
        };
        // An unverified origin is honoured only for the
        // portal this transport was given, checked before any socket opens;
        // a transport given none refuses it.
        let (security, tls) = match (req.origin.scheme(), req.origin.is_unverified()) {
            (Scheme::Http, _) => (Security::Plain, None),
            (Scheme::Https, false) => (Security::Verified, Some(&self.tls)),
            (Scheme::Https, true) => match &self.unverified {
                Some((portal, config))
                    if portal.host() == host && portal.port() == req.origin.port() =>
                {
                    (Security::Unverified, Some(config))
                }
                _ => return Err(NetworkError::DialRefused),
            },
        };
        let key = (security, host.to_owned(), req.origin.port());

        if let Some(mut pooled) = self.take_idle(&key) {
            match exchange(&mut pooled, &head, body, req.max_response_bytes, deadline) {
                Ok((response, reusable)) => {
                    if reusable {
                        self.put_idle(key, pooled);
                    }
                    return Ok(response);
                }
                Err(Failure::Final(error)) => return Err(error),
                Err(Failure::Reset) => return Err(NetworkError::Io),
                // Dead before any response byte: `WinHTTP`'s stale-socket retry.
                Err(Failure::Stale) => {}
            }
        }
        let mut fresh =
            Self::open(host, req.origin.port(), tls, deadline).map_err(Failure::into_error)?;
        let (response, reusable) =
            exchange(&mut fresh, &head, body, req.max_response_bytes, deadline)
                .map_err(Failure::into_error)?;
        if reusable {
            self.put_idle(key, fresh);
        }
        Ok(response)
    }
}

/// The request line and header block, in [`REQUEST_HEADER_ORDER`].
///
/// # Errors
///
/// [`NetworkError::Connect`] for a header name or value HTTP cannot carry —
/// CR, LF or NUL anywhere, or a name with a `:` — before any socket opens.
fn request_head(req: &HttpRequest<'_>, user_agent: &str) -> Result<Vec<u8>, NetworkError> {
    let mut out = Vec::with_capacity(REQUEST_HEAD_CAPACITY);
    out.extend_from_slice(req.method.as_str().as_bytes());
    out.push(b' ');
    out.extend_from_slice(req.path.as_bytes());
    if let Some(query) = req.query {
        out.push(b'?');
        out.extend_from_slice(query.as_bytes_on_wire());
    }
    out.extend_from_slice(b" HTTP/1.1\r\n");
    for slot in REQUEST_HEADER_ORDER {
        match slot {
            "Connection" => out.extend_from_slice(b"Connection: Keep-Alive\r\n"),
            "*" => {
                for (name, value) in req.headers {
                    let value = value.as_bytes_on_wire();
                    if !is_header_safe(name.as_bytes())
                        || name.contains(':')
                        || !is_header_safe(value)
                    {
                        return Err(NetworkError::Connect);
                    }
                    out.extend_from_slice(name.as_bytes());
                    out.extend_from_slice(b": ");
                    out.extend_from_slice(value);
                    out.extend_from_slice(b"\r\n");
                }
            }
            "User-Agent" => {
                out.extend_from_slice(b"User-Agent: ");
                out.extend_from_slice(user_agent.as_bytes());
                out.extend_from_slice(b"\r\n");
            }
            "Content-Length" => {
                if req.method == HttpMethod::Post {
                    let len = req.body.as_bytes_on_wire().len();
                    out.extend_from_slice(format!("Content-Length: {len}\r\n").as_bytes());
                }
            }
            "Host" => {
                let origin = req.origin;
                let default_port = match origin.scheme() {
                    Scheme::Https => HTTPS_PORT,
                    Scheme::Http => HTTP_PORT,
                };
                out.extend_from_slice(b"Host: ");
                out.extend_from_slice(origin.host().as_bytes());
                if origin.port() != default_port {
                    out.extend_from_slice(format!(":{}", origin.port()).as_bytes());
                }
                out.extend_from_slice(b"\r\n");
            }
            _ => {}
        }
    }
    out.extend_from_slice(b"\r\n");
    Ok(out)
}

fn is_header_safe(bytes: &[u8]) -> bool {
    !bytes.iter().any(|b| matches!(b, b'\r' | b'\n' | 0))
}

// --- the socket -------------------------------------------------------------

enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            Self::Tls(s) => &s.sock,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

/// A failed attempt: final, or a reused socket that was already dead.
enum Failure {
    Final(NetworkError),
    Stale,
    /// The peer reset the connection. Stale if no response byte had arrived,
    /// `Io` otherwise — Windows reports a peer's earlier close this way on
    /// the first read after a write, not as EOF.
    Reset,
}

impl Failure {
    /// On a fresh connection there is nothing to retry: a stale-looking
    /// failure is an ordinary broken connection.
    const fn into_error(self) -> NetworkError {
        match self {
            Self::Final(e) => e,
            Self::Stale | Self::Reset => NetworkError::Io,
        }
    }
}

const fn timeout(phase: TimeoutPhase) -> Failure {
    Failure::Final(NetworkError::Timeout { phase })
}

fn remaining(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
}

fn set_timeouts(tcp: &TcpStream, left: Duration) {
    // A zero timeout means "block forever" to the OS, which `remaining`
    // never hands out.
    let _: std::io::Result<()> = tcp.set_read_timeout(Some(left));
    let _: std::io::Result<()> = tcp.set_write_timeout(Some(left));
}

fn is_timeout(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
}

fn write_all(stream: &mut Stream, mut bytes: &[u8], deadline: Instant) -> Result<(), Failure> {
    while !bytes.is_empty() {
        let Some(left) = remaining(deadline) else {
            return Err(timeout(TimeoutPhase::SendRequest));
        };
        set_timeouts(stream.tcp(), left);
        match stream.write(bytes) {
            Ok(0) => return Err(Failure::Stale),
            Ok(n) => bytes = bytes.get(n..).unwrap_or_default(),
            Err(e) if is_timeout(&e) => return Err(timeout(TimeoutPhase::SendRequest)),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(Failure::Stale),
        }
    }
    if stream.flush().is_err() {
        return Err(Failure::Stale);
    }
    Ok(())
}

// --- the response -----------------------------------------------------------

/// Reads one response through [`ResponseReader`], which owns the grammar.
/// `bool` = the connection may be reused.
fn read_response(
    stream: &mut Stream,
    cap: usize,
    deadline: Instant,
) -> Result<(HttpResponse, bool), Failure> {
    let mut reader = ResponseReader::new(cap);
    let mut chunk = [0u8; READ_CHUNK_BYTES];
    loop {
        let n = match read_some(stream, &mut chunk, deadline, reader.phase()) {
            Ok(n) => n,
            // A peer's reset reads as the end of the stream: stale before a
            // byte, the end of a close-delimited body, else a truncation.
            Err(Failure::Reset) => 0,
            // Close-delimited: a missing `close_notify` is common and is not
            // an error here.
            Err(Failure::Final(NetworkError::Io)) if reader.reads_to_close() => 0,
            Err(other) => return Err(other),
        };
        if n == 0 {
            if !reader.started() {
                return Err(Failure::Stale);
            }
            let done = reader.finish().map_err(Failure::Final)?;
            return Ok((done.response, done.reusable));
        }
        if let Some(done) = reader
            .push(chunk.get(..n).unwrap_or_default())
            .map_err(Failure::Final)?
        {
            return Ok((done.response, done.reusable));
        }
    }
}

/// One read into `chunk`. `Ok(0)` is EOF.
fn read_some(
    stream: &mut Stream,
    chunk: &mut [u8],
    deadline: Instant,
    phase: TimeoutPhase,
) -> Result<usize, Failure> {
    loop {
        let Some(left) = remaining(deadline) else {
            return Err(timeout(phase));
        };
        set_timeouts(stream.tcp(), left);
        match stream.read(chunk) {
            Ok(n) => return Ok(n),
            Err(e) if is_timeout(&e) => return Err(timeout(phase)),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            // A peer that closes without `close_notify` reads as EOF.
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(0),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                ) =>
            {
                return Err(Failure::Reset);
            }
            Err(_) => return Err(Failure::Final(NetworkError::Io)),
        }
    }
}

#[cfg(test)]
mod tests;
