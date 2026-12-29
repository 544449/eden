//! The client: gate → URL → policy → connect → TLS → request. Every
//! request is an `async fn` on `tokio::net::TcpStream`;
//! tasks run on the composition root's runtime ([`WebClient::spawn`]), never
//! one this crate builds.

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::error::{Error, Result};
use crate::feature::FeatureSwitch;
use crate::http::{self, Head, Response};
use crate::policy::{Gate, Policy, Url};
use crate::wire::Wire;
use crate::ws::{self, Message, WsConn};

/// Deadlines and caps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Resolve + connect + TLS handshake, together.
    pub connect: Duration,
    /// A whole request after connecting; for a websocket, each read when no
    /// heartbeat is due.
    pub io: Duration,
    /// The largest response body.
    pub max_body: usize,
    /// The largest websocket message.
    pub max_message: usize,
}

/// The one host the plain test transport may reach.
#[cfg(any(test, feature = "loopback-test"))]
const LOOPBACK: &str = "127.0.0.1";

/// The default body cap: 4 MiB (the trader quotes are about 100 KiB).
pub const DEFAULT_MAX_BODY: usize = 4 * 1024 * 1024;
/// The default message cap: 1 MiB.
pub const DEFAULT_MAX_MESSAGE: usize = 1024 * 1024;
/// The highest body cap a caller may set.
pub const MAX_BODY_CAP: usize = 16 * 1024 * 1024;

impl Default for Limits {
    /// GWToolbox's `SetTimeoutSec(10)` (`Resources.cpp`) for both deadlines.
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            io: Duration::from_secs(10),
            max_body: DEFAULT_MAX_BODY,
            max_message: DEFAULT_MAX_MESSAGE,
        }
    }
}

/// An open connection.
#[derive(Debug)]
pub enum Conn {
    /// TLS over TCP: every `https` / `wss` connection.
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
    /// Plain TCP: an `http` request of a client that allows it
    /// ([`WebClient::allow_http`]), and the loopback test transport.
    Plain(TcpStream),
}

impl AsyncRead for Conn {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
            Self::Plain(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
            Self::Plain(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
            Self::Plain(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
            Self::Plain(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

/// `fut` within `limit`, else [`Error::Timeout`].
async fn within<T>(limit: Duration, fut: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(limit, fut)
        .await
        .map_err(|_| Error::Timeout)?
}

/// Connects to the first of `addrs` that answers within `budget`.
///
/// Each address gets an even share of what is left of `budget`, and the last
/// gets all of it, so one that never answers cannot starve the rest.
pub(crate) async fn connect_any(addrs: &[SocketAddr], budget: Duration) -> Result<TcpStream> {
    let started = tokio::time::Instant::now();
    let mut timed_out = false;
    for (tried, addr) in addrs.iter().enumerate() {
        let left = budget.saturating_sub(started.elapsed());
        let untried = u32::try_from(addrs.len().saturating_sub(tried)).unwrap_or(u32::MAX);
        let share = left.checked_div(untried).unwrap_or(left);
        match tokio::time::timeout(share, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(_)) => {}
            Err(_) => timed_out = true,
        }
    }
    Err(if timed_out {
        Error::Timeout
    } else {
        Error::Connect
    })
}

/// The web client: cheap to clone; holds the runtime handle it spawns on.
#[derive(Clone)]
pub struct WebClient {
    handle: Handle,
    policy: Policy,
    limits: Limits,
    user_agent: Arc<str>,
    tls: tokio_rustls::TlsConnector,
    /// Tests: plain TCP to loopback instead of TLS.
    #[cfg(any(test, feature = "loopback-test"))]
    plain: bool,
    /// `http` URLs too, over plain TCP ([`Self::allow_http`]).
    http: bool,
}

impl std::fmt::Debug for WebClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebClient")
            .field("policy", &self.policy)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl WebClient {
    /// A client for `policy`'s hosts, `limits` (the body cap clamped to
    /// [`MAX_BODY_CAP`]), sending `user_agent`, spawning on `handle` (the
    /// composition root's runtime). Opens nothing.
    ///
    /// # Panics
    ///
    /// Only if `rustls` rejects its safe default protocol versions for the
    /// workspace provider: a property of the pinned crates, not of input.
    #[must_use]
    pub fn new(handle: Handle, policy: Policy, limits: Limits, user_agent: &str) -> Self {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        #[allow(
            clippy::expect_used,
            reason = "both providers support rustls's default versions; a failure is a pinned-crate defect"
        )]
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            eden_network::http::provider::backend().tls(),
        ))
        .with_safe_default_protocol_versions()
        .expect("the provider supports the default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
        Self {
            handle,
            policy,
            limits: Limits {
                max_body: limits.max_body.min(MAX_BODY_CAP),
                ..limits
            },
            user_agent: user_agent.into(),
            tls: tokio_rustls::TlsConnector::from(Arc::new(tls)),
            #[cfg(any(test, feature = "loopback-test"))]
            plain: false,
            http: false,
        }
    }

    /// The same client taking `http` URLs too (plain TCP, no TLS), for
    /// GET / POST only, to the hosts its policy grants: a server the player
    /// names, as GWToolbox's `RestClient` takes any URL (the Kokoro TTS
    /// server, `TextToSpeechModule.cpp` 1176). `https` stays TLS.
    #[must_use]
    pub const fn allow_http(mut self) -> Self {
        self.http = true;
        self
    }

    /// The loopback test transport is on.
    #[cfg_attr(
        not(any(test, feature = "loopback-test")),
        expect(clippy::unused_self, reason = "the field exists only in test builds")
    )]
    const fn plain_test(&self) -> bool {
        #[cfg(any(test, feature = "loopback-test"))]
        return self.plain;
        #[cfg(not(any(test, feature = "loopback-test")))]
        false
    }

    /// Tests: the same client over plain TCP, `http` / `ws` to `127.0.0.1`
    /// only (the policy must still grant it). In this crate's tests, and in
    /// a dependent's tests through the `loopback-test` feature, which only
    /// `[dev-dependencies]` may enable.
    #[cfg(any(test, feature = "loopback-test"))]
    #[must_use]
    pub fn plain_for_tests(mut self) -> Self {
        self.plain = true;
        self
    }

    /// The deadlines and caps.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Runs `task` on the client's runtime under `switch`: when the switch
    /// turns off, the task is dropped at once (its sockets close). A switch
    /// already off runs nothing.
    pub fn spawn<F>(&self, switch: &FeatureSwitch, task: F) -> JoinHandle<Option<F::Output>>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let switch = switch.clone();
        self.handle.spawn(async move {
            if !switch.is_on() {
                return None;
            }
            tokio::select! {
                biased;
                () = switch.turned_off() => None,
                out = task => Some(out),
            }
        })
    }

    /// The checks every call makes, in order, before any name resolution:
    /// the gate, the URL, the scheme, the host.
    fn admit(&self, gate: Gate, url: &str, websocket: bool) -> Result<Url> {
        if !gate.is_open() {
            return Err(Error::Off);
        }
        let url = Url::parse(url)?;
        if url.websocket != websocket {
            return Err(Error::BadUrl("wrong scheme for the call"));
        }
        if self.plain_test() {
            if url.secure {
                return Err(Error::InsecureScheme);
            }
            // The plain test transport reaches loopback only, whatever the
            // policy grants.
            #[cfg(any(test, feature = "loopback-test"))]
            if url.host != LOOPBACK {
                return Err(Error::HostRefused { host: url.host });
            }
        } else if !url.secure && (websocket || !self.http) {
            return Err(Error::InsecureScheme);
        }
        if !self.policy.allows(&url.host) {
            return Err(Error::HostRefused { host: url.host });
        }
        Ok(url)
    }

    /// Opens a connection to `url` (resolve, connect, TLS), within
    /// [`Limits::connect`].
    async fn open(&self, url: &Url) -> Result<Conn> {
        let started = tokio::time::Instant::now();
        within(self.limits.connect, async {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((url.host.as_str(), url.port))
                .await
                .map_err(|_| Error::Connect)?
                .collect();
            let left = self.limits.connect.saturating_sub(started.elapsed());
            let tcp = connect_any(&addrs, left).await?;
            let _ = tcp.set_nodelay(true);
            if self.plain_test() || !url.secure {
                return Ok(Conn::Plain(tcp));
            }
            let name = rustls::pki_types::ServerName::try_from(url.host.clone())
                .map_err(|_| Error::BadUrl("bad host"))?;
            let stream = self.tls.connect(name, tcp).await.map_err(|_| Error::Tls)?;
            Ok(Conn::Tls(Box::new(stream)))
        })
        .await
    }

    /// The fixed request fields: `User-Agent` and `Accept-Encoding: identity`
    /// (no compressed bodies), then the caller's.
    fn fields<'a>(&'a self, extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let mut fields = vec![
            ("User-Agent", &*self.user_agent),
            ("Accept-Encoding", "identity"),
        ];
        fields.extend_from_slice(extra);
        fields
    }

    /// One request. Redirects are not followed: a 3xx is returned as it is.
    async fn request(
        &self,
        gate: Gate,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<Response> {
        let url = self.admit(gate, url, false)?;
        let host = url.host_header();
        let fields = self.fields(headers);
        let bytes = http::request_bytes(
            &Head {
                method,
                target: &url.target,
                host: &host,
                headers: &fields,
            },
            body,
        )?;
        let conn = self.open(&url).await?;
        within(self.limits.io, async {
            let mut wire = Wire::new(conn);
            wire.write_all(&bytes).await?;
            http::read_response(&mut wire, method, self.limits.max_body).await
        })
        .await
    }

    /// `GET url`.
    ///
    /// # Errors
    ///
    /// [`Error::Off`] with `gate` closed, before anything else; the URL,
    /// policy, connection and response errors.
    pub async fn get(&self, gate: Gate, url: &str, headers: &[(&str, &str)]) -> Result<Response> {
        self.request(gate, "GET", url, headers, None).await
    }

    /// `POST url` with `body` of `content_type`.
    ///
    /// # Errors
    ///
    /// As [`Self::get`]; [`Error::BadHeader`] for a bad content type.
    pub async fn post(
        &self,
        gate: Gate,
        url: &str,
        content_type: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Response> {
        let mut fields = vec![("Content-Type", content_type)];
        fields.extend_from_slice(headers);
        self.request(gate, "POST", url, &fields, Some(body)).await
    }

    /// Opens a websocket to `url` (`wss://`), sending `headers` with the
    /// upgrade.
    ///
    /// # Errors
    ///
    /// As [`Self::get`]; the handshake's errors.
    pub async fn websocket(
        &self,
        gate: Gate,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<WebSocket> {
        let url = self.admit(gate, url, true)?;
        let conn = self.open(&url).await?;
        let fields = self.fields(headers);
        let host = url.host_header();
        let conn = within(
            self.limits.io,
            WsConn::handshake(
                Wire::new(conn),
                &url.target,
                &host,
                &fields,
                self.limits.max_message,
            ),
        )
        .await?;
        Ok(WebSocket { conn })
    }

    /// Opens a line stream to `host:port` over TLS (a chat protocol such as
    /// IRC: GWToolbox's Twitch module, `IRC.cpp` 114), to a host the policy
    /// grants. The test transport is plain, to loopback.
    ///
    /// # Errors
    ///
    /// As [`Self::get`].
    pub async fn tls_lines(&self, gate: Gate, host: &str, port: u16) -> Result<LineStream> {
        let scheme = if self.plain_test() { "http" } else { "https" };
        let url = self.admit(gate, &format!("{scheme}://{host}:{port}/"), false)?;
        let conn = self.open(&url).await?;
        Ok(LineStream {
            wire: Wire::new(conn),
        })
    }

    /// Opens a plain websocket to a program on this machine,
    /// `ws://localhost:<port>/` on **127.0.0.1 only** (GWToolbox's
    /// Teamspeak 5 "Remote Apps" server, `Teamspeak5Module.cpp` 187). No
    /// policy host is involved: nothing leaves the machine.
    ///
    /// # Errors
    ///
    /// [`Error::Off`] with `gate` closed, before anything else;
    /// [`Error::Connect`], [`Error::Timeout`]; the handshake's errors.
    pub async fn local_websocket(&self, gate: Gate, port: u16) -> Result<WebSocket> {
        if !gate.is_open() {
            return Err(Error::Off);
        }
        let addr = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port));
        let tcp = within(self.limits.connect, async {
            TcpStream::connect(addr).await.map_err(|_| Error::Connect)
        })
        .await?;
        let _ = tcp.set_nodelay(true);
        let fields = self.fields(&[]);
        let host = format!("localhost:{port}");
        let conn = within(
            self.limits.io,
            WsConn::handshake(
                Wire::new(Conn::Plain(tcp)),
                "/",
                &host,
                &fields,
                self.limits.max_message,
            ),
        )
        .await?;
        Ok(WebSocket { conn })
    }
}

/// The sending half of a [`LineStream`]'s outgoing queue.
pub type LineSender = tokio::sync::mpsc::UnboundedSender<Vec<u8>>;
/// The queue [`LineStream::next_line`] drains.
pub type LineQueue = tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>;

/// A new outgoing queue for a [`LineStream`].
#[must_use]
pub fn line_queue() -> (LineSender, LineQueue) {
    tokio::sync::mpsc::unbounded_channel()
}

/// An open line stream ([`WebClient::tls_lines`]). Dropped: the socket
/// closes.
#[derive(Debug)]
pub struct LineStream {
    wire: Wire<Conn>,
}

impl LineStream {
    /// Sends `bytes`.
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.wire.write_all(bytes).await
    }

    /// The next line (CRLF taken off), at most `limit` bytes; `Ok(None)`
    /// at the close. Meanwhile each of `outgoing` is sent as it comes.
    ///
    /// # Errors
    ///
    /// I/O; [`Error::TooLarge`] past `limit`.
    pub async fn next_line(
        &mut self,
        outgoing: &mut LineQueue,
        limit: usize,
    ) -> Result<Option<Vec<u8>>> {
        loop {
            let out = tokio::select! {
                biased;
                Some(out) = outgoing.recv() => out,
                line = self.wire.read_line(limit) => return line,
            };
            self.wire.write_all(&out).await?;
        }
    }
}

/// An open websocket. Dropped: the socket closes (send [`WebSocket::close`]
/// first for a clean close).
#[derive(Debug)]
pub struct WebSocket {
    conn: WsConn<Conn>,
}

impl WebSocket {
    /// The next message (pings answered on the way).
    ///
    /// # Errors
    ///
    /// [`Error::Closed`] once closed; the frame errors.
    pub async fn recv(&mut self) -> Result<Message> {
        self.conn.recv().await
    }

    /// Sends a text message.
    ///
    /// # Errors
    ///
    /// [`Error::Closed`]; [`Error::TooLarge`] over the message cap; I/O.
    pub async fn send_text(&mut self, text: &str) -> Result<()> {
        self.conn.send_message(ws::op::TEXT, text.as_bytes()).await
    }

    /// Sends a binary message.
    ///
    /// # Errors
    ///
    /// As [`Self::send_text`].
    pub async fn send_binary(&mut self, bytes: &[u8]) -> Result<()> {
        self.conn.send_message(ws::op::BINARY, bytes).await
    }

    /// Sends a ping (a heartbeat).
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn ping(&mut self) -> Result<()> {
        self.conn.send(ws::op::PING, b"").await
    }

    /// Sends a normal close (1000).
    ///
    /// # Errors
    ///
    /// I/O.
    pub async fn close(&mut self) -> Result<()> {
        self.conn.close().await
    }
}
