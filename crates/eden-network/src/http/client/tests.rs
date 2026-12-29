//! The request bytes against a loopback stub. **Every socket here is
//! `127.0.0.1`**, or a documentation address (RFC 5737) that nothing answers;
//! no test names a real host, even in a refusal test, because removing the dial
//! gate would dial it.

use core::time::Duration;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use eden_core::Opaque;

use super::{Failure, REQUEST_HEADER_ORDER, RustlsTransport, connect_any, resolve_by, user_agent};
use crate::http::{
    HostOverride, HttpMethod, HttpRequest, HttpTransport, NetworkError, Origin, TimeoutPhase,
};

const BUILD: u32 = 38_881;

/// What a stub connection does after it has read a request.
#[derive(Clone)]
enum Reply {
    Whole {
        status: u16,
        body: Vec<u8>,
    },
    Chunked(Vec<Vec<u8>>),
    Truncated {
        declared: usize,
        delivered: usize,
    },
    /// These exact bytes, in writes of at most 3 bytes, then a close.
    Raw(&'static [u8]),
    Silent,
}

/// A loopback HTTP/1.1 server: `connections[i]` is the list of replies the
/// i-th accepted connection gives, one per request, after which it closes.
struct Stub {
    port: u16,
    seen: mpsc::Receiver<(usize, String)>,
}

impl Stub {
    fn spawn(connections: Vec<Vec<Reply>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("loopback bind");
        let port = listener.local_addr().expect("local addr").port();
        let (tx, seen) = mpsc::channel();
        thread::spawn(move || {
            for (index, replies) in connections.into_iter().enumerate() {
                let Ok((mut sock, _)) = listener.accept() else {
                    return;
                };
                for reply in replies {
                    let request = read_request(&mut sock);
                    if request.is_empty() {
                        break;
                    }
                    let _ = tx.send((index, request));
                    answer(&mut sock, reply);
                }
            }
        });
        Self { port, seen }
    }

    fn one(reply: Reply) -> Self {
        Self::spawn(vec![vec![reply]])
    }

    fn origin(&self) -> Origin {
        let host = HostOverride::from_config("127.0.0.1".to_owned());
        Origin::plain_local_override(&host, self.port)
    }

    /// The next request the stub saw, with the index of its connection.
    fn request(&self) -> (usize, String) {
        self.seen
            .recv_timeout(Duration::from_secs(10))
            .expect("the stub received a request")
    }
}

fn answer(sock: &mut TcpStream, reply: Reply) {
    match reply {
        Reply::Whole { status, body } => {
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(head.as_bytes());
            let _ = sock.write_all(&body);
        }
        Reply::Chunked(chunks) => {
            let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
            for chunk in chunks {
                let _ = sock.write_all(format!("{:x}\r\n", chunk.len()).as_bytes());
                let _ = sock.write_all(&chunk);
                let _ = sock.write_all(b"\r\n");
            }
            let _ = sock.write_all(b"0\r\n\r\n");
        }
        Reply::Truncated {
            declared,
            delivered,
        } => {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\n\r\n");
            let _ = sock.write_all(head.as_bytes());
            let _ = sock.write_all(&vec![b'x'; delivered]);
            let _ = sock.shutdown(std::net::Shutdown::Both);
        }
        Reply::Raw(bytes) => {
            for piece in bytes.chunks(3) {
                let _ = sock.write_all(piece);
                let _ = sock.flush();
            }
            let _ = sock.shutdown(std::net::Shutdown::Write);
        }
        Reply::Silent => thread::sleep(Duration::from_secs(5)),
    }
    let _ = sock.flush();
}

/// Reads headers, then exactly `Content-Length` body bytes. Empty on EOF.
fn read_request(sock: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        match sock.read(&mut byte) {
            Ok(0) | Err(_) => return String::from_utf8_lossy(&raw).into_owned(),
            Ok(_) => raw.push(byte[0]),
        }
    }
    let head = String::from_utf8_lossy(&raw).into_owned();
    let len = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        })
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    if len > 0 && sock.read_exact(&mut body).is_err() {
        return head;
    }
    format!("{head}{}", String::from_utf8_lossy(&body))
}

fn header_lines(request: &str) -> Vec<String> {
    request
        .split("\r\n")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `eden-portal`'s endpoint #1 shape: a GET, no header, 64 KiB, 10 s.
fn get<'a>(origin: &'a Origin, path: &'a str) -> HttpRequest<'a> {
    HttpRequest {
        method: HttpMethod::Get,
        origin,
        path,
        query: None,
        headers: &[],
        body: Opaque::new(b"", "body"),
        max_response_bytes: 64 * 1024,
        budget: Duration::from_secs(10),
    }
}

fn transport() -> RustlsTransport {
    RustlsTransport::new(BUILD)
}

#[test]
fn the_user_agent_is_retails_with_the_runtime_build() {
    assert_eq!(user_agent(38_833), "Gw/38833.0 (Win32)");
    assert_eq!(user_agent(BUILD), "Gw/38881.0 (Win32)");
}

/// Refused before any lookup. `.invalid` and TEST-NET only.
#[test]
fn a_default_transport_refuses_non_loopback_origins_before_resolving() {
    for host in [
        "webgate.ncplatform.invalid",
        "account.arena.invalid",
        "192.0.2.1",
    ] {
        let origin = Origin::secure(host);
        let started = std::time::Instant::now();
        assert_eq!(
            transport().execute(&get(&origin, "/session/create.xml")),
            Err(NetworkError::DialRefused),
            "{host}"
        );
        assert!(started.elapsed() < Duration::from_millis(100), "{host}");
    }
}

#[test]
fn a_get_round_trips_status_and_body() {
    let stub = Stub::one(Reply::Whole {
        status: 200,
        body: b"<Response/>".to_vec(),
    });
    let origin = stub.origin();
    let response = transport()
        .execute(&get(&origin, "/session/create.xml"))
        .expect("the stub answered");
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"<Response/>");
    let (_, seen) = stub.request();
    assert!(
        seen.starts_with("GET /session/create.xml HTTP/1.1\r\n"),
        "{seen:?}"
    );
}

/// `WinHTTP`'s set, order and Title-Case, around the caller's one
/// header. **The order is assumed**; this test pins [`REQUEST_HEADER_ORDER`].
#[test]
fn a_get_sends_winhttps_headers_in_title_case_and_order() {
    let stub = Stub::one(Reply::Whole {
        status: 200,
        body: Vec::new(),
    });
    let origin = stub.origin();
    let session = [(
        "Authorization",
        Opaque::new(b"Arena 12345", "authorization"),
    )];
    let mut req = get(&origin, "/users/login.xml");
    req.headers = &session;
    transport().execute(&req).expect("the stub answered");

    let (_, seen) = stub.request();
    assert_eq!(
        header_lines(&seen),
        [
            "Connection: Keep-Alive".to_owned(),
            "Authorization: Arena 12345".to_owned(),
            "User-Agent: Gw/38881.0 (Win32)".to_owned(),
            format!("Host: 127.0.0.1:{}", stub.port),
        ],
        "{seen:?}"
    );
    assert_eq!(
        REQUEST_HEADER_ORDER,
        ["Connection", "*", "User-Agent", "Content-Length", "Host"]
    );
}

#[test]
fn a_post_sends_content_length_before_host_and_the_body_verbatim() {
    let stub = Stub::one(Reply::Whole {
        status: 400,
        body: b"<Error/>".to_vec(),
    });
    let origin = stub.origin();
    let mut req = get(&origin, "/users/login.xml");
    req.method = HttpMethod::Post;
    req.body = Opaque::new(b"<Login pass=\"YWJj\"/>", "body");
    let response = transport().execute(&req).expect("the stub answered");
    // A non-2xx is a response to classify, not an error.
    assert_eq!(response.status, 400);
    assert_eq!(response.body, b"<Error/>");

    let (_, seen) = stub.request();
    assert!(
        seen.starts_with("POST /users/login.xml HTTP/1.1\r\n"),
        "{seen:?}"
    );
    assert_eq!(
        header_lines(&seen),
        [
            "Connection: Keep-Alive".to_owned(),
            "User-Agent: Gw/38881.0 (Win32)".to_owned(),
            "Content-Length: 20".to_owned(),
            format!("Host: 127.0.0.1:{}", stub.port),
        ]
    );
    assert!(seen.ends_with("<Login pass=\"YWJj\"/>"), "{seen:?}");
    assert!(
        !seen.to_ascii_lowercase().contains("content-type"),
        "retail sends no Content-Type"
    );
}

/// The query is the bearer credential on endpoint #6; it must reach the wire
/// exactly and unencoded.
#[test]
fn the_query_reaches_the_request_line() {
    let stub = Stub::one(Reply::Whole {
        status: 200,
        body: Vec::new(),
    });
    let origin = stub.origin();
    let mut req = get(&origin, "/magic-token");
    req.query = Some(Opaque::new(b"sessionId=abc123", "query"));
    transport().execute(&req).expect("the stub answered");
    let (_, seen) = stub.request();
    assert!(
        seen.starts_with("GET /magic-token?sessionId=abc123 HTTP/1.1\r\n"),
        "{seen:?}"
    );
}

#[test]
fn a_body_of_exactly_the_cap_is_accepted_and_one_more_byte_is_an_error() {
    let stub = Stub::one(Reply::Whole {
        status: 200,
        body: vec![b'x'; 512],
    });
    let origin = stub.origin();
    let mut req = get(&origin, "/big");
    req.max_response_bytes = 512;
    assert_eq!(
        transport().execute(&req).expect("512 <= 512").body.len(),
        512
    );

    let stub = Stub::one(Reply::Whole {
        status: 200,
        body: vec![b'x'; 513],
    });
    let origin = stub.origin();
    let mut req = get(&origin, "/big");
    req.max_response_bytes = 512;
    assert_eq!(
        transport().execute(&req),
        Err(NetworkError::BodyTooLarge { limit: 512 })
    );
}

#[test]
fn a_chunked_body_is_assembled_and_capped() {
    let stub = Stub::one(Reply::Chunked(vec![b"<Re".to_vec(), b"ply/>".to_vec()]));
    let origin = stub.origin();
    let response = transport().execute(&get(&origin, "/c")).expect("chunked");
    assert_eq!(response.body, b"<Reply/>");

    let stub = Stub::one(Reply::Chunked(vec![vec![b'x'; 300], vec![b'y'; 300]]));
    let origin = stub.origin();
    let mut req = get(&origin, "/c");
    req.max_response_bytes = 512;
    assert_eq!(
        transport().execute(&req),
        Err(NetworkError::BodyTooLarge { limit: 512 })
    );
}

/// The socket path reaches the reader's grammar, in 3-byte writes: chunk
/// data must end in CRLF (an earlier reader dropped it unread), and a
/// non-UTF-8 byte in a field Eden ignores is not a refusal.
#[test]
fn the_socket_path_enforces_the_readers_grammar() {
    let stub = Stub::one(Reply::Raw(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabcXY0\r\n\r\n",
    ));
    let origin = stub.origin();
    assert_eq!(
        transport().execute(&get(&origin, "/c")),
        Err(NetworkError::Io)
    );

    let stub = Stub::one(Reply::Raw(
        b"HTTP/1.1 200 OK\r\nX-Server: caf\xE9\r\n folded\r\nContent-Length: 2\r\n\r\nok",
    ));
    let origin = stub.origin();
    let response = transport().execute(&get(&origin, "/r")).expect("accepted");
    assert_eq!(
        (response.status, response.body.as_slice()),
        (200, &b"ok"[..])
    );
}

#[test]
fn a_body_that_stops_halfway_is_io_and_never_a_short_ok() {
    let stub = Stub::one(Reply::Truncated {
        declared: 4096,
        delivered: 16,
    });
    let origin = stub.origin();
    assert_eq!(
        transport().execute(&get(&origin, "/truncated")),
        Err(NetworkError::Io)
    );
}

#[test]
fn a_host_that_never_answers_times_out() {
    let stub = Stub::one(Reply::Silent);
    let origin = stub.origin();
    let mut req = get(&origin, "/silent");
    req.budget = Duration::from_millis(250);
    let err = transport().execute(&req).expect_err("no answer");
    assert!(matches!(err, NetworkError::Timeout { .. }), "{err:?}");
}

/// Refusal is `Connect`, not `Io`. Windows takes ~2 s to refuse a loopback
/// connect to a closed port, hence the 10 s budget.
#[test]
fn a_closed_port_is_connect_and_not_io() {
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("loopback bind");
        listener.local_addr().expect("local addr").port()
    };
    let host = HostOverride::from_config("127.0.0.1".to_owned());
    let origin = Origin::plain_local_override(&host, port);
    let mut req = get(&origin, "/nobody-home");
    req.budget = Duration::from_secs(10);
    assert_eq!(transport().execute(&req), Err(NetworkError::Connect));
}

/// The header-injection boundary: refused before any socket opens.
#[test]
fn a_header_value_with_a_newline_is_refused_before_any_socket_opens() {
    let host = HostOverride::from_config("127.0.0.1".to_owned());
    let origin = Origin::plain_local_override(&host, 1);
    let smuggled = [(
        "Authorization",
        Opaque::new(b"Arena a\r\nX-Injected: 1", "authorization"),
    )];
    let mut req = get(&origin, "/users/login.xml");
    req.headers = &smuggled;
    req.budget = Duration::from_secs(30);
    let started = std::time::Instant::now();
    assert_eq!(transport().execute(&req), Err(NetworkError::Connect));
    assert!(started.elapsed() < Duration::from_secs(1));
}

/// Keep-alive, as `WinHTTP`'s per-session pool: two requests, one connection.
#[test]
fn a_second_request_reuses_the_kept_alive_connection() {
    let ok = || Reply::Whole {
        status: 200,
        body: b"ok".to_vec(),
    };
    let stub = Stub::spawn(vec![vec![ok(), ok()]]);
    let origin = stub.origin();
    let t = transport();
    t.execute(&get(&origin, "/one")).expect("first");
    t.execute(&get(&origin, "/two")).expect("second");
    assert_eq!(stub.request().0, 0);
    assert_eq!(stub.request().0, 0, "the same connection served both");
}

/// A pooled connection the server has since closed is retried once on a
/// fresh one, before any response byte — `WinHTTP`'s stale-socket retry.
#[test]
fn a_stale_pooled_connection_is_retried_on_a_fresh_one() {
    let ok = || Reply::Whole {
        status: 200,
        body: b"ok".to_vec(),
    };
    let stub = Stub::spawn(vec![vec![ok()], vec![ok()]]);
    let origin = stub.origin();
    let t = transport();
    t.execute(&get(&origin, "/one")).expect("first");
    // The stub closed connection 0 after one reply.
    thread::sleep(Duration::from_millis(50));
    t.execute(&get(&origin, "/two"))
        .expect("second, on a fresh socket");
    assert_eq!(stub.request().0, 0);
    assert_eq!(stub.request().0, 1);
}

#[test]
fn debug_reveals_nothing() {
    assert_eq!(format!("{:?}", transport()), "RustlsTransport { .. }");
}

/// A loopback TLS server with the provider tests' leaf (a certificate for
/// `handshake.invalid` under a CA nothing trusts): each accepted connection
/// that completes its handshake gets one `200` with body `ok`.
fn tls_stub(connections: usize) -> u16 {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    const LEAF: &[u8] = include_bytes!("../provider/test-leaf.der");
    const LEAF_KEY: &[u8] = include_bytes!("../provider/test-leaf-key.der");
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(LEAF_KEY.to_vec()));
    let provider = std::sync::Arc::new(crate::http::provider::backend().tls());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the versions")
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(LEAF.to_vec())], key)
        .expect("the test leaf");
    let config = std::sync::Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").expect("loopback bind");
    let port = listener.local_addr().expect("local addr").port();
    thread::spawn(move || {
        for _ in 0..connections {
            let Ok((sock, _)) = listener.accept() else {
                return;
            };
            let _ = sock.set_read_timeout(Some(Duration::from_secs(10)));
            let Ok(conn) = rustls::ServerConnection::new(std::sync::Arc::clone(&config)) else {
                return;
            };
            let mut stream = rustls::StreamOwned::new(conn, sock);
            let mut raw = Vec::new();
            let mut byte = [0u8; 1];
            while !raw.ends_with(b"\r\n\r\n") {
                match stream.read(&mut byte) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => raw.push(byte[0]),
                }
            }
            if raw.ends_with(b"\r\n\r\n") {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                let _ = stream.flush();
            }
        }
    });
    port
}

/// The configured custom portal is reached over TLS although nothing trusts its
/// certificate and its name is another's; a transport given no portal refuses
/// the unverified origin; a **verified** origin to the same server still fails
/// its handshake on the transport that holds the exception; an unverified
/// origin for another port is refused before any socket. Loopback only.
#[test]
fn only_the_configured_portal_is_reached_without_certificate_verification() {
    use crate::http::UnverifiedPortal;
    let port = tls_stub(2);
    let host = HostOverride::from_config("127.0.0.1".to_owned());
    let portal = UnverifiedPortal::for_override(&host, port);
    let unverified = Origin::unverified_portal(&portal);
    assert!(unverified.is_unverified() && !Origin::secure("portal.invalid").is_unverified());
    assert_eq!(
        transport().execute(&get(&unverified, "/session/create.xml")),
        Err(NetworkError::DialRefused),
        "no portal given: no way to skip verification"
    );
    let excepted = transport().with_unverified_portal(&portal);
    let verified = Origin::secure_on_port("127.0.0.1", port);
    assert_eq!(
        excepted.execute(&get(&verified, "/magic-token")).err(),
        Some(NetworkError::Tls),
        "a verified origin is still verified"
    );
    let response = excepted
        .execute(&get(&unverified, "/session/create.xml"))
        .expect("the configured portal, any certificate");
    assert_eq!(
        (response.status, response.body.as_slice()),
        (200, &b"ok"[..])
    );
    let other = UnverifiedPortal::for_override(&host, port.wrapping_add(1));
    assert_eq!(
        excepted.execute(&get(&Origin::unverified_portal(&other), "/x")),
        Err(NetworkError::DialRefused),
        "another port is not the configured portal"
    );
}

/// A name lookup that does not answer ends at the request's deadline, named
/// `Resolve`; one that answers hands its addresses on and one that fails is
/// `Connect`. No name is looked up here. Catches a lookup outside the budget,
/// or its timeout reported as a connect's.
#[test]
fn a_lookup_that_does_not_answer_ends_at_the_deadline() {
    let (release, held) = mpsc::channel::<()>();
    let started = Instant::now();
    let stuck = resolve_by(started + Duration::from_millis(200), move || {
        let _ = held.recv();
        Ok(Vec::new())
    });
    assert_eq!(
        stuck.map_err(Failure::into_error),
        Err(NetworkError::Timeout {
            phase: TimeoutPhase::Resolve
        })
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(release);

    let deadline = Instant::now() + Duration::from_secs(10);
    let addr = never_answers(1);
    assert_eq!(
        resolve_by(deadline, move || Ok(vec![addr])).map_err(Failure::into_error),
        Ok(vec![addr])
    );
    assert_eq!(
        resolve_by(deadline, || Err(std::io::ErrorKind::NotFound.into()))
            .map_err(Failure::into_error),
        Err(NetworkError::Connect)
    );
}

/// Documentation addresses (RFC 5737): unroutable, so a connect to one is
/// never answered and nothing outside this host is reached.
fn never_answers(last_octet: u8) -> SocketAddr {
    SocketAddr::from(([192, 0, 2, last_octet], 9))
}

/// Resolution had finished, so a budget spent on connects is a connect
/// timeout, whichever address spent it.
#[test]
fn a_budget_spent_connecting_to_several_addresses_is_a_connect_timeout() {
    let deadline = Instant::now() + Duration::from_millis(200);
    let result =
        connect_any(&[never_answers(1), never_answers(2)], deadline).map_err(Failure::into_error);
    assert_eq!(
        result.map(|_| ()),
        Err(NetworkError::Timeout {
            phase: TimeoutPhase::Connect
        })
    );
}

/// An address that never answers does not starve the next one of the
/// budget: the loopback listener behind it is still reached.
#[test]
fn a_dead_first_address_leaves_budget_for_the_next() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("loopback bind");
    let live = listener.local_addr().expect("local addr");
    let deadline = Instant::now() + Duration::from_millis(600);
    let result = connect_any(&[never_answers(1), live], deadline).map_err(Failure::into_error);
    assert!(result.is_ok(), "{:?}", result.map(|_| ()));
}
