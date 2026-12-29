//! A [`FileTransport`] over plain TCP.
//!
//! There is no TLS here: the file-server path is assumed to be plain TCP. If it is
//! not, this is the file that changes and nothing above it does.
//!
//! **One of two socket openers in Eden**, not "the one": `http::client`'s
//! `RustlsTransport` opens the portal's TLS sockets. Both consult [`dial`]
//! before resolving a name, and `tokio`'s `net` feature is confined to this
//! crate, so "which code can open a socket" is still one crate's answer.
//!
//! # The dial policy
//!
//! A transport dials **loopback only** unless it was built with
//! [`TcpTransport::with_live_dial`], which borrows the user's
//! [`LiveDial`]. The check runs before
//! `lookup_host`, so a refused host is never resolved. This covers every user
//! of the transport at once — the file service (`File1..12:6112`), the auth
//! link and the game link.
//!
//! # Socket options, as retail sets them
//!
//! The client's own settings, applied here because they are the
//! socket's, not a protocol's:
//!
//! | Retail | Here | When |
//! |---|---|---|
//! | `SO_SNDBUF = SO_RCVBUF = 0xffff` | `TcpSocket::set_{send,recv}_buffer_size(0xffff)` | before `connect` |
//! | close is `SO_LINGER {1, 0}` + `closesocket` — an abortive RST, never a FIN | `TcpSocket::set_zero_linger` | before `connect`, so every close is one |
//! | `TCP_NODELAY` set by the client's nagling toggle after the preceding flush | [`FileTransport::set_nagling`] is queued **behind the writes** on the writer task | in stream order |
//! | no `SO_KEEPALIVE`, no `SO_REUSEADDR` | none | — |
//!
//! **Consequence of the RST close, stated rather than discovered:** bytes
//! still in the kernel's send buffer when the last handle drops may be
//! discarded, exactly as retail's `closesocket` discards them. A caller that
//! needs a final message delivered waits for the peer, as retail's logout
//! does not.
//!
//! **Address choice — a stated divergence.** Retail resolves the host to a
//! list and prefers a persisted last-good address, else `rand() % count`.
//! This tries the resolver's addresses in order.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::net::{TcpSocket, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::error::NetworkError;
use crate::transport::dial::{self, LiveDial};
use crate::transport::{
    BoxFuture, ConnectionId, FileTransport, NetAddress, SocketNotify, SocketNotifySink,
};

/// Bytes read per `read()`. Two whole maximum-size messages, so a burst of
/// small messages is delivered in one notify rather than sixteen.
const READ_BUFFER_BYTES: usize = 64 * 1024;

/// `SO_SNDBUF` and `SO_RCVBUF`, as retail's socket setup is called with.
pub const SOCKET_BUFFER_BYTES: u32 = 0xffff;

/// How long one address may take to accept a connect before the next is
/// tried. Longer than Windows' own give-up (about 21 s), so Eden never gives
/// up on an address before the client's platform does; it bounds the minutes
/// other systems wait on an unanswered SYN.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// What the writer task does, in order.
enum Outbound {
    /// Write these bytes.
    Bytes(Vec<u8>),
    /// `TCP_NODELAY = !nagling`, after every write queued before it.
    Nagling(bool),
}

struct Conn {
    stream: Arc<TcpStream>,
    outbound: mpsc::UnboundedSender<Outbound>,
    reader: JoinHandle<()>,
}

/// Opens TCP connections and pumps them.
///
/// The `Mutex<HashMap<..>>` is the connection registry, and it is the shared-lock
/// shape that needs a reason — so, the justification: the map is touched once
/// per connect and once per disconnect, never on the data path (the reader and
/// writer tasks hold their own handles), and a transport with no shared
/// registry cannot offer `send(conn, bytes)` from an `&self` at all.
#[derive(Debug)]
pub struct TcpTransport {
    next_id: AtomicU64,
    conns: Mutex<HashMap<u64, Conn>>,
    /// A **handle** to a runtime somebody else owns, when this transport was
    /// built inside one. Never a `Runtime`: see
    /// [`TcpTransport::on_current_runtime`].
    handle: Option<tokio::runtime::Handle>,
    /// Whether the user lent a [`LiveDial`]. `false` = loopback only.
    live: bool,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn").finish_non_exhaustive()
    }
}

impl Default for TcpTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl TcpTransport {
    /// A transport holding no connections. **Loopback only.**
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            conns: Mutex::new(HashMap::new()),
            handle: None,
            live: false,
        }
    }

    /// A transport bound to the runtime the caller is **already inside**.
    /// **Loopback only**, like [`Self::new`].
    ///
    /// # Why this is not `with_owned_runtime`
    ///
    /// Process-global resources belong to the composition root, and the async runtime is one: only `eden-cli` can
    /// sequence *stop accepting data → flush the checkpoint → drop the
    /// runtime*, and a transport that **owned** a runtime would kill it at the
    /// bottom of a call stack when the transport dropped — forfeiting exactly
    /// the ordering an interrupted, resumable download depends on. So this
    /// clones a [`Handle`](tokio::runtime::Handle). The runtime's **lifetime
    /// stays with whoever built it**; this only remembers where to drive work.
    ///
    /// # Why a handle is needed at all, rather than the ambient context
    ///
    /// `Runtime::enter` is **thread-local**. `eden-cli` entering the runtime
    /// puts the context on `eden-cli`'s thread, and `eden-store`'s file-service
    /// driver runs on its own — where `TcpStream::connect` would find no
    /// reactor and panic. A cloned handle crosses that thread boundary; an
    /// ambient context does not. Without this the composed path panics on the
    /// first connect.
    ///
    /// # Errors
    ///
    /// [`NetworkError::NotConnected`] with id `0` when there is no runtime to
    /// bind to — which means the composition root did not build one, and is a
    /// wiring fault rather than a network failure.
    pub fn on_current_runtime() -> Result<Self, NetworkError> {
        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| NetworkError::NotConnected { id: 0 })?;
        Ok(Self {
            handle: Some(handle),
            ..Self::new()
        })
    }

    /// Admits non-loopback hosts, for the user's live run.
    ///
    /// The permit is borrowed, not kept: what is recorded is that it was
    /// shown. Only `eden-cli`'s live path can produce one
    /// ([`LiveDial::from_selection`]).
    #[must_use]
    pub const fn with_live_dial(mut self, _permit: &LiveDial) -> Self {
        self.live = true;
        self
    }

    /// Locks the registry, recovering from a poisoned mutex.
    ///
    /// A panic in another thread while the map was locked says nothing about
    /// the map's contents — it is a `HashMap` of handles, with no invariant to
    /// have been left broken — so refusing to serve further connections would
    /// be strictly worse than continuing.
    fn registry(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Conn>> {
        self.conns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The policy, then resolution, then one socket per resolved address
    /// with retail's options set before `connect`.
    async fn dial(&self, addr: &NetAddress) -> Result<TcpStream, NetworkError> {
        // Before anything that could touch a resolver.
        if !self.live {
            dial::check(&addr.host, None)?;
        }
        // Below the policy and independent of it — in this crate's
        // test build, only loopback, TEST-NET and `.invalid` get past here,
        // whatever happens to the check above.
        dial::test_fence(&addr.host)?;
        let failed = |source| NetworkError::ConnectFailed {
            host: addr.host.clone(),
            port: addr.port,
            source,
        };
        let resolved: Vec<SocketAddr> = tokio::net::lookup_host((addr.host.as_str(), addr.port))
            .await
            .map_err(failed)?
            .collect();
        let mut last = std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
        for target in resolved {
            match Self::connect_one(target).await {
                Ok(stream) => return Ok(stream),
                Err(error) => last = error,
            }
        }
        Err(failed(last))
    }

    async fn connect_one(target: SocketAddr) -> std::io::Result<TcpStream> {
        Self::connect_within(target, CONNECT_TIMEOUT).await
    }

    /// [`Self::connect_one`] with the deadline as a parameter.
    async fn connect_within(target: SocketAddr, limit: Duration) -> std::io::Result<TcpStream> {
        let socket = if target.is_ipv4() {
            TcpSocket::new_v4()?
        } else {
            TcpSocket::new_v6()?
        };
        socket.set_send_buffer_size(SOCKET_BUFFER_BYTES)?;
        socket.set_recv_buffer_size(SOCKET_BUFFER_BYTES)?;
        socket.set_zero_linger()?;
        tokio::time::timeout(limit, socket.connect(target))
            .await
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))?
    }

    /// Opens one connection and starts its reader and writer tasks.
    ///
    /// Split out of [`FileTransport::connect`] so the owned-runtime case can
    /// drive it with `Runtime::block_on` rather than by holding an
    /// `EnterGuard` across an await — the guard is `!Send`, and this crate's
    /// [`BoxFuture`] is a `Send` future.
    async fn open(
        &self,
        addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> Result<ConnectionId, NetworkError> {
        let stream = Arc::new(self.dial(&addr).await?);
        let conn = ConnectionId(self.next_id.fetch_add(1, Ordering::Relaxed));

        let (outbound, mut rx) = mpsc::unbounded_channel::<Outbound>();
        let writer_stream = Arc::clone(&stream);
        tokio::spawn(async move {
            'outbound: while let Some(item) = rx.recv().await {
                let buf = match item {
                    Outbound::Bytes(buf) => buf,
                    Outbound::Nagling(on) => {
                        // Every byte queued before this is already in the
                        // kernel, so the option lands where retail's does.
                        if let Err(error) = writer_stream.set_nodelay(!on) {
                            tracing::debug!(%conn, %error, "could not change Nagle's algorithm");
                        }
                        continue;
                    }
                };
                let mut written = 0usize;
                while let Some(rest) = buf.get(written..).filter(|r| !r.is_empty()) {
                    if let Err(error) = writer_stream.writable().await {
                        tracing::warn!(%conn, %error, "socket not writable");
                        break 'outbound;
                    }
                    match writer_stream.try_write(rest) {
                        Ok(n) => written = written.saturating_add(n),
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(error) => {
                            // The read side sees the same failure and
                            // reports it as a disconnect, which is the
                            // event the protocol layer acts on. Reporting
                            // it twice, in two vocabularies, would be
                            // worse than logging it once.
                            tracing::warn!(%conn, %error, "socket write failed");
                            break 'outbound;
                        }
                    }
                }
            }
        });

        let reader_stream = Arc::clone(&stream);
        let sink = Arc::clone(&notify);
        // The reader waits on this gate until the connection is
        // registered and `Connected` has been delivered. Without it, a
        // server that speaks first could have its bytes announced for a
        // connection the caller has not been told about yet -- and the
        // session would reject them, because it is still `Disconnected`.
        let (open_gate, gated) = tokio::sync::oneshot::channel::<()>();
        let reader = tokio::spawn(async move {
            if gated.await.is_err() {
                return;
            }
            let mut buf = vec![0u8; READ_BUFFER_BYTES];
            loop {
                if let Err(error) = reader_stream.readable().await {
                    tracing::debug!(%conn, %error, "socket not readable");
                    sink.on_read_error(conn, error.kind());
                    sink.on_notify(conn, SocketNotify::Disconnected);
                    break;
                }
                match reader_stream.try_read(&mut buf) {
                    Ok(0) => {
                        sink.on_notify(conn, SocketNotify::Disconnected);
                        break;
                    }
                    Ok(n) => {
                        let (chunk, _) = buf.split_at(n.min(buf.len()));
                        sink.on_notify(conn, SocketNotify::DataAvailable(chunk));
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(error) => {
                        tracing::debug!(%conn, %error, "socket read failed");
                        sink.on_read_error(conn, error.kind());
                        sink.on_notify(conn, SocketNotify::Disconnected);
                        break;
                    }
                }
            }
        });

        self.registry().insert(
            conn.get(),
            Conn {
                stream,
                outbound,
                reader,
            },
        );
        notify.on_notify(conn, SocketNotify::Connected);
        // Only now may bytes be delivered.
        let _: Result<(), ()> = open_gate.send(());
        Ok(conn)
    }
}

impl FileTransport for TcpTransport {
    fn connect(
        &self,
        addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>> {
        Box::pin(async move {
            // Four cases, and only one needs the handle: a bound transport
            // being polled by an executor that is *not* tokio's, on a thread
            // with no runtime context. Driving the open on the remembered
            // runtime is what puts `TcpStream::connect` next to a reactor.
            //
            // `Handle::block_on` would panic if this thread were already a
            // runtime worker, so `try_current().is_err()` is not a
            // convenience — it is the guard that makes the call legal. When a
            // context is present, awaiting is both correct and cheaper.
            match (self.handle.as_ref(), tokio::runtime::Handle::try_current()) {
                (Some(handle), Err(_)) => handle.block_on(self.open(addr, notify)),
                _ => self.open(addr, notify).await,
            }
        })
    }

    fn send(&self, conn: ConnectionId, bytes: &[u8]) -> Result<(), NetworkError> {
        let registry = self.registry();
        let Some(entry) = registry.get(&conn.get()) else {
            return Err(NetworkError::NotConnected { id: conn.get() });
        };
        entry
            .outbound
            .send(Outbound::Bytes(bytes.to_vec()))
            .map_err(|_| NetworkError::NotConnected { id: conn.get() })
    }

    fn disconnect(&self, conn: ConnectionId) {
        let Some(entry) = self.registry().remove(&conn.get()) else {
            return;
        };
        // Stop the reader first: it holds the last `Arc` that would otherwise
        // keep the socket open after the registry entry is gone. The writer
        // drains what is queued and drops the stream; with zero linger that
        // close is an RST, as retail's is.
        entry.reader.abort();
        drop(entry.outbound);
        drop(entry.stream);
    }

    fn set_nagling(&self, conn: ConnectionId, on: bool) {
        let registry = self.registry();
        let Some(entry) = registry.get(&conn.get()) else {
            return;
        };
        // Queued, not applied here: applied from this thread it could land
        // before writes still waiting in the channel.
        let _: Result<(), _> = entry.outbound.send(Outbound::Nagling(on));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::net::TcpListener;

    use super::TcpTransport;
    use crate::error::NetworkError;
    use crate::transport::dial::DialRefusal;
    use crate::transport::{
        ConnectionId, FileTransport, NetAddress, SocketNotify, SocketNotifySink,
    };

    /// Records what a transport reported, in order.
    #[derive(Debug, Default)]
    struct Recorder(Mutex<Vec<String>>);

    impl SocketNotifySink for Recorder {
        fn on_notify(&self, _conn: ConnectionId, ev: SocketNotify<'_>) {
            let entry = match ev {
                SocketNotify::ConnectFailed => "connect-failed".to_owned(),
                SocketNotify::Connected => "connected".to_owned(),
                SocketNotify::Disconnected => "disconnected".to_owned(),
                SocketNotify::DataAvailable(b) => format!("data:{b:02x?}"),
            };
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(entry);
        }
    }

    impl Recorder {
        fn events(&self) -> Vec<String> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        }
    }

    /// Loopback only — this test opens no connection to anything but a
    /// listener it started itself.
    #[tokio::test]
    async fn a_round_trip_over_loopback_reports_connect_data_and_close() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.expect("accept");
            let mut got = [0u8; 4];
            let mut read = 0usize;
            while read < got.len() {
                sock.readable().await.expect("readable");
                match sock.try_read(&mut got[read..]) {
                    Ok(0) => break,
                    Ok(n) => read += n,
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => panic!("read the request: {e}"),
                }
            }
            sock.writable().await.expect("writable");
            sock.try_write(&[0xF1, 0x09, 0x04, 0x00])
                .expect("write the response");
            got
        });

        let transport = TcpTransport::new();
        let sink = std::sync::Arc::new(Recorder::default());
        let conn = transport
            .connect(
                NetAddress::new(addr.ip().to_string(), addr.port()),
                sink.clone(),
            )
            .await
            .expect("connect to our own listener");

        transport.send(conn, &[1, 2, 3, 4]).expect("queue a write");
        assert_eq!(server.await.expect("server task"), [1, 2, 3, 4]);

        // The response, then the close the server's drop produces.
        for _ in 0..50 {
            if sink.events().len() >= 3 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            sink.events(),
            vec![
                "connected".to_owned(),
                "data:[f1, 09, 04, 00]".to_owned(),
                "disconnected".to_owned(),
            ]
        );

        transport.disconnect(conn);
        // Sending on a closed connection is an Eden defect, not a network
        // failure, and must be reported as one.
        assert!(transport.send(conn, &[0]).is_err());
    }

    fn refused(result: &Result<ConnectionId, NetworkError>) -> bool {
        matches!(
            *result,
            Err(NetworkError::DialRefused {
                reason: DialRefusal::NotLoopback
            })
        )
    }

    /// A default transport refuses a non-loopback host **before any
    /// lookup**. `.invalid` can never resolve (RFC 6761) and `192.0.2.1` is
    /// unroutable documentation space (RFC 5737), so a lookup or a connect
    /// would come back as `ConnectFailed` or hang — only the policy answers
    /// `DialRefused`, and it answers at once.
    ///
    /// **No test that reaches `connect` may name a real host.** Removing the
    /// gate to see these tests fail removes the only thing between them and the
    /// network: a test naming a real host would then reach it. Real names
    /// appear only in `dial`'s pure string tests.
    #[tokio::test]
    async fn a_default_transport_refuses_non_loopback_hosts_before_resolving() {
        let transport = TcpTransport::new();
        for host in [
            "192.0.2.1",
            "auth.invalid",
            "Auth1.ArenaNetworks.invalid",
            "localhost.invalid",
        ] {
            let sink = Arc::new(Recorder::default());
            let result = tokio::time::timeout(
                std::time::Duration::from_millis(200),
                transport.connect(NetAddress::new(host.to_owned(), 6112), sink.clone()),
            )
            .await
            .expect("a policy refusal is immediate; a lookup or connect is not");
            assert!(refused(&result), "{host}");
            assert!(sink.events().is_empty(), "{host}: nothing was announced");
        }
    }

    /// The file service goes through the same gate: its twelve host *shapes*
    /// on its port are refused by a default transport, whatever `eden-store`
    /// asks for. The domain is `.invalid` — see the test above for why a
    /// connecting test never names the real one.
    #[tokio::test]
    async fn the_file_service_hosts_are_refused_without_a_permit() {
        let transport = TcpTransport::new();
        for n in 1..=12 {
            let host = format!("File{n}.ArenaNetworks.invalid");
            let result = transport
                .connect(
                    NetAddress::new(host, crate::file::FILE_SERVER_PORT),
                    Arc::new(Recorder::default()),
                )
                .await;
            assert!(refused(&result), "File{n}");
        }
    }

    /// A connect to an address that never answers gives up on its own
    /// deadline instead of the OS's SYN retries. `192.0.2.1` is unroutable
    /// documentation space (RFC 5737); nothing outside this host is reached.
    #[tokio::test]
    async fn a_connect_that_is_never_answered_times_out() {
        let target = std::net::SocketAddr::from(([192, 0, 2, 1], 6112));
        let limit = std::time::Duration::from_millis(300);
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            TcpTransport::connect_within(target, limit),
        )
        .await
        .expect("the connect deadline fires before the OS gives up");
        let error = result.expect_err("nothing answers there");
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut, "{error}");
    }

    /// `set_nagling` goes through the writer's queue, so it cannot overtake
    /// a write queued before it; and the stream still round-trips after it.
    #[tokio::test]
    async fn nagling_is_applied_in_stream_order_and_the_link_keeps_working() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.expect("accept");
            let mut got = Vec::new();
            let mut buf = [0u8; 16];
            while got.len() < 6 {
                sock.readable().await.expect("readable");
                match sock.try_read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => panic!("{e}"),
                }
            }
            got
        });
        let transport = TcpTransport::new();
        let conn = transport
            .connect(
                NetAddress::new("localhost".to_owned(), addr.port()),
                Arc::new(Recorder::default()),
            )
            .await
            .expect("localhost is loopback");
        transport.send(conn, &[1, 2, 3]).expect("write");
        transport.set_nagling(conn, false);
        transport.send(conn, &[4, 5, 6]).expect("write");
        assert_eq!(server.await.expect("server"), [1, 2, 3, 4, 5, 6]);
        transport.disconnect(conn);
    }
}
