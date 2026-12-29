//! [`ByteStream`]: one connection as a blocking, pull-based byte pipe.
//!
//! For a caller that drives its own protocol machine and wants bytes, not
//! events — `eden-client`'s session machine, through the composition root's
//! adapter to its `AuthTransport` trait. It is a thin shape over
//! [`FileTransport`]: connect, write, toggle Nagle, pull what has arrived,
//! close. The dial policy applies unchanged, because it is the transport's
//! (`TcpTransport` refuses a non-loopback host unless built with a
//! [`LiveDial`](crate::transport::dial::LiveDial)).
//!
//! Reads are accumulated in arrival order and handed out whole; nothing here
//! looks inside them. The inbox is bounded only by how often the caller
//! pulls — a caller that stops pulling holds one server's worth of bytes.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::io::ErrorKind;
use std::pin::pin;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

use crate::error::NetworkError;
use crate::transport::{ConnectionId, FileTransport, NetAddress, SocketNotify, SocketNotifySink};

/// What one pull found.
#[derive(Clone, PartialEq, Eq)]
pub enum StreamRead {
    /// Everything that arrived since the last pull, in order.
    Bytes(Vec<u8>),
    /// Nothing within the wait.
    Nothing,
    /// The connection is over: `None` a clean close (or this side's own),
    /// `Some` the kind of the read error that ended it.
    Closed(Option<ErrorKind>),
}

impl fmt::Debug for StreamRead {
    /// A length, never the bytes: past the key they are ciphertext of a
    /// bearer token, before it a key frame.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(b) => write!(f, "Bytes({} bytes)", b.len()),
            Self::Nothing => f.write_str("Nothing"),
            Self::Closed(error) => write!(f, "Closed({error:?})"),
        }
    }
}

/// A blocking byte pipe over a [`FileTransport`].
#[derive(Debug)]
pub struct ByteStream {
    transport: Arc<dyn FileTransport>,
    inbox: Arc<Inbox>,
    conn: Option<ConnectionId>,
}

impl ByteStream {
    /// A stream that has not connected.
    #[must_use]
    pub fn new(transport: Arc<dyn FileTransport>) -> Self {
        Self {
            transport,
            inbox: Arc::new(Inbox::default()),
            conn: None,
        }
    }

    /// Connects, blocking until the transport answers.
    ///
    /// `TcpTransport` built with `on_current_runtime` drives its own connect
    /// on that runtime, so this may be called from any non-runtime thread.
    ///
    /// # Errors
    ///
    /// The transport's: [`NetworkError::DialRefused`] for a host the dial
    /// policy refuses, [`NetworkError::ConnectFailed`] otherwise.
    pub fn connect(&mut self, addr: NetAddress) -> Result<(), NetworkError> {
        self.disconnect();
        self.inbox.reset();
        let sink: Arc<dyn SocketNotifySink> = self.inbox.clone();
        let conn = block_on(self.transport.connect(addr, sink))?;
        self.conn = Some(conn);
        Ok(())
    }

    /// Writes `bytes`, in order behind every earlier write.
    ///
    /// # Errors
    ///
    /// [`NetworkError::NotConnected`].
    pub fn send(&self, bytes: &[u8]) -> Result<(), NetworkError> {
        let conn = self.conn.ok_or(NetworkError::NotConnected { id: 0 })?;
        self.transport.send(conn, bytes)
    }

    /// Turns Nagle's algorithm on or off, ordered behind earlier writes.
    pub fn set_nagling(&self, on: bool) {
        if let Some(conn) = self.conn {
            self.transport.set_nagling(conn, on);
        }
    }

    /// Everything that has arrived, waiting up to `wait` for something.
    pub fn receive(&self, wait: Duration) -> StreamRead {
        self.inbox.take(wait)
    }

    /// Closes the connection. Idempotent.
    pub fn disconnect(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.transport.disconnect(conn);
        }
        self.inbox.close();
    }
}

impl Drop for ByteStream {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[derive(Debug, Default)]
struct Inbox {
    state: Mutex<InboxState>,
    changed: Condvar,
}

#[derive(Default)]
struct InboxState {
    bytes: VecDeque<u8>,
    closed: bool,
    /// The read error that ended the connection, told before its close.
    error: Option<ErrorKind>,
    /// The connection this inbox serves, from its `Connected`. Events from any
    /// other id are a previous socket's, delivered after a reconnect's reset.
    conn: Option<ConnectionId>,
}

impl fmt::Debug for InboxState {
    /// Hand-written: the queued bytes are received data; only how many is
    /// printed.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InboxState")
            .field("bytes", &self.bytes.len())
            .field("closed", &self.closed)
            .field("error", &self.error)
            .field("conn", &self.conn)
            .finish()
    }
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, InboxState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn reset(&self) {
        *self.lock() = InboxState::default();
    }

    fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }

    fn take(&self, wait: Duration) -> StreamRead {
        let start = Instant::now();
        let mut state = self.lock();
        loop {
            if !state.bytes.is_empty() {
                return StreamRead::Bytes(state.bytes.drain(..).collect());
            }
            if state.closed {
                return StreamRead::Closed(state.error);
            }
            let Some(remaining) = wait.checked_sub(start.elapsed()) else {
                return StreamRead::Nothing;
            };
            let (next, _) = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
        }
    }
}

impl SocketNotifySink for Inbox {
    fn on_notify(&self, conn: ConnectionId, ev: SocketNotify<'_>) {
        let mut state = self.lock();
        match ev {
            SocketNotify::Connected => state.conn = Some(conn),
            _ if state.conn != Some(conn) => return,
            SocketNotify::DataAvailable(bytes) => state.bytes.extend(bytes),
            SocketNotify::Disconnected | SocketNotify::ConnectFailed => state.closed = true,
        }
        self.changed.notify_all();
    }

    fn on_read_error(&self, conn: ConnectionId, kind: ErrorKind) {
        let mut state = self.lock();
        if state.conn == Some(conn) {
            state.error = Some(kind);
        }
    }
}

/// Polls a future to completion on this thread.
///
/// Enough for [`FileTransport::connect`]: `TcpTransport` with a remembered
/// handle completes its first poll by driving the open on its own runtime,
/// and a test double resolves at once. No runtime is named here.
fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::sync::Arc;
    use std::time::Duration;

    use super::{ByteStream, StreamRead};
    use crate::error::NetworkError;
    use crate::transport::NetAddress;
    use crate::transport::tcp::TcpTransport;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime")
    }

    /// Loopback only: an echo peer on 127.0.0.1.
    #[test]
    fn a_stream_round_trips_bytes_and_reports_the_close() {
        let rt = runtime();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let peer = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 5];
            sock.read_exact(&mut buf).expect("read");
            sock.write_all(&buf).expect("echo");
        });
        let transport = Arc::new(
            rt.block_on(async { TcpTransport::on_current_runtime() })
                .expect("inside a runtime"),
        );
        let mut stream = ByteStream::new(transport);
        stream
            .connect(NetAddress::new("127.0.0.1".to_owned(), port))
            .expect("loopback");
        stream.send(&[1, 2]).expect("send");
        stream.set_nagling(false);
        stream.send(&[3, 4, 5]).expect("send");
        let mut got = Vec::new();
        while got.len() < 5 {
            match stream.receive(Duration::from_secs(5)) {
                StreamRead::Bytes(b) => got.extend(b),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(got, [1, 2, 3, 4, 5]);
        peer.join().expect("peer");
        assert_eq!(
            stream.receive(Duration::from_secs(5)),
            StreamRead::Closed(None)
        );
        stream.disconnect();
        assert!(stream.send(&[0]).is_err());
    }

    /// A reset is told apart from a clean close: a peer that closes with
    /// bytes unread resets the connection. Loopback only. Fails when the reader
    /// reports no error (`None`).
    #[test]
    fn a_reset_is_not_a_clean_close() {
        let rt = runtime();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let peer = std::thread::spawn(move || {
            let (sock, _) = listener.accept().expect("accept");
            let mut one = [0u8; 1];
            sock.peek(&mut one).expect("the bytes are here, unread");
        });
        let transport = Arc::new(
            rt.block_on(async { TcpTransport::on_current_runtime() })
                .expect("inside a runtime"),
        );
        let mut stream = ByteStream::new(transport);
        stream
            .connect(NetAddress::new("127.0.0.1".to_owned(), port))
            .expect("loopback");
        stream.send(&[1, 2]).expect("send");
        peer.join().expect("peer");
        assert_eq!(
            stream.receive(Duration::from_secs(5)),
            StreamRead::Closed(Some(std::io::ErrorKind::ConnectionReset))
        );
    }

    #[test]
    fn a_stream_inherits_the_dial_policy() {
        let rt = runtime();
        let transport = Arc::new(
            rt.block_on(async { TcpTransport::on_current_runtime() })
                .expect("inside a runtime"),
        );
        let mut stream = ByteStream::new(transport);
        // `.invalid`, never the real auth host: this test must stay offline
        // even with the gate removed (see `tcp`'s tests).
        assert!(matches!(
            stream.connect(NetAddress::new(
                "Auth1.ArenaNetworks.invalid".to_owned(),
                6112
            )),
            Err(NetworkError::DialRefused {
                reason: crate::transport::dial::DialRefusal::NotLoopback
            })
        ));
    }

    /// A reconnect reuses the inbox: a previous socket's bytes or close that
    /// land after the reset are dropped, and the new connection's arrive.
    /// **Fails if** the inbox takes events from any connection again.
    #[test]
    fn a_previous_connection_s_late_events_do_not_reach_the_new_one() {
        use super::Inbox;
        use crate::transport::{ConnectionId, SocketNotify, SocketNotifySink};
        let (old, new) = (ConnectionId::new(1), ConnectionId::new(2));
        let inbox = Inbox::default();
        inbox.on_notify(old, SocketNotify::Connected);
        inbox.reset();
        inbox.on_notify(old, SocketNotify::DataAvailable(b"stale"));
        inbox.on_notify(new, SocketNotify::Connected);
        inbox.on_notify(old, SocketNotify::DataAvailable(b"late"));
        inbox.on_notify(old, SocketNotify::Disconnected);
        inbox.on_notify(new, SocketNotify::DataAvailable(b"fresh"));
        match inbox.take(Duration::ZERO) {
            StreamRead::Bytes(bytes) => assert_eq!(bytes, b"fresh"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(inbox.take(Duration::ZERO), StreamRead::Nothing));
    }

    /// The inbox's `Debug` (and so a stream's) prints how many bytes wait,
    /// never the bytes. **Fails if** its state derives `Debug` again.
    #[test]
    fn an_inbox_debug_prints_no_bytes() {
        use super::Inbox;
        use crate::transport::{ConnectionId, SocketNotify, SocketNotifySink};
        let conn = ConnectionId::new(1);
        let inbox = Inbox::default();
        inbox.on_notify(conn, SocketNotify::Connected);
        // 0xCB = 203.
        inbox.on_notify(conn, SocketNotify::DataAvailable(&[0xCB; 4]));
        let text = format!("{inbox:?}");
        assert!(!text.contains("203"), "{text}");
    }
}
