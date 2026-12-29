//! Loopback only: every server is a thread on `127.0.0.1` inside the test
//! (one connect test also tries a documentation address that nothing answers).
//! No test names a real host; the policy tests use `.invalid` names or never
//! resolve (the refusal comes first).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::runtime::Handle;

use crate::codec;
use crate::feed::{self, FeedConfig, FeedEvent};
use crate::{
    Backoff, Error, FeatureSwitch, Gate, Limits, Message, Policy, RateLimiter, Url, WebClient,
};

const OPEN: Gate = Gate::new(true);

fn limits() -> Limits {
    Limits {
        connect: Duration::from_secs(5),
        io: Duration::from_secs(5),
        max_body: 16,
        max_message: 16,
    }
}

/// A plain-TCP client allowed to reach loopback.
fn client() -> WebClient {
    WebClient::new(
        Handle::current(),
        Policy::approved().grant("127.0.0.1"),
        limits(),
        "eden-test",
    )
    .plain_for_tests()
}

/// A one-connection server running `handler`; its port and thread.
fn serve<T: Send + 'static>(
    handler: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> (u16, JoinHandle<T>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let thread = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        handler(stream)
    });
    (port, thread)
}

/// Reads a request head (to the empty line) and returns it.
fn read_head(r: &mut BufReader<&TcpStream>) -> String {
    let mut head = String::new();
    loop {
        let mut line = String::new();
        r.read_line(&mut line).expect("a request line");
        head.push_str(&line);
        if line == "\r\n" || line.is_empty() {
            return head;
        }
    }
}

/// A server answering one request with `reply`; returns the request head.
fn answer(reply: &'static [u8]) -> (u16, JoinHandle<String>) {
    serve(move |stream| {
        let head = read_head(&mut BufReader::new(&stream));
        (&stream).write_all(reply).expect("reply");
        head
    })
}

async fn get(port: u16, path: &str) -> crate::Result<crate::Response> {
    client()
        .get(OPEN, &format!("http://127.0.0.1:{port}{path}"), &[])
        .await
}

#[tokio::test]
async fn a_get_reads_a_content_length_body_and_sends_its_head() {
    let (port, server) = answer(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX-A: b\r\n\r\nhello");
    let r = get(port, "/trader_quotes").await.expect("a response");
    assert_eq!((r.status, r.body.as_slice()), (200, &b"hello"[..]));
    assert_eq!(r.header("x-a"), Some("b"));
    let head = server.join().expect("server");
    assert!(
        head.starts_with(&format!(
            "GET /trader_quotes HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n"
        )),
        "{head}"
    );
    assert!(head.contains("User-Agent: eden-test\r\n") && head.contains("Connection: close\r\n"));
}

#[tokio::test]
async fn a_chunked_body_is_joined() {
    let (port, server) = answer(
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;x=y\r\nhello\r\n6\r\n world\r\n0\r\nT: 1\r\n\r\n",
    );
    assert_eq!(
        get(port, "/").await.expect("a response").body,
        b"hello world"
    );
    server.join().expect("server");
}

#[tokio::test]
async fn a_post_sends_its_body() {
    let (port, server) = serve(|stream| {
        let mut r = BufReader::new(&stream);
        let head = read_head(&mut r);
        let mut body = [0u8; 7];
        r.read_exact(&mut body).expect("body");
        (&stream)
            .write_all(b"HTTP/1.1 204 No Content\r\n\r\n")
            .expect("reply");
        (head, body)
    });
    let r = client()
        .post(
            OPEN,
            &format!("http://127.0.0.1:{port}/decode.mp3"),
            "application/json",
            b"{\"a\":1}",
            &[],
        )
        .await
        .expect("a response");
    assert_eq!(r.status, 204);
    let (head, body) = server.join().expect("server");
    assert!(
        head.contains("Content-Type: application/json\r\n")
            && head.contains("Content-Length: 7\r\n")
    );
    assert_eq!(&body, b"{\"a\":1}");
}

/// Fails without the declared-length check: the 17-byte body is read.
#[tokio::test]
async fn an_oversize_body_is_refused_not_truncated() {
    for reply in [
        &b"HTTP/1.1 200 OK\r\nContent-Length: 17\r\n\r\n12345678901234567"[..],
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10\r\n1234567890123456\r\n1\r\nx\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\n\r\n12345678901234567",
    ] {
        let (port, server) = answer(reply);
        assert_eq!(
            get(port, "/").await.map(|r| r.body),
            Err(Error::TooLarge { limit: 16 })
        );
        server.join().expect("server");
    }
}

/// Fails when EOF in a declared body is treated as the end.
#[tokio::test]
async fn a_short_body_is_truncated() {
    for reply in [
        &b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc"[..],
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel",
        b"HTTP/1.1 200 OK\r\nContent-Le",
        b"",
    ] {
        let (port, server) = answer(reply);
        assert_eq!(
            get(port, "/").await.map(|r| r.body),
            Err(Error::Truncated),
            "{reply:?}"
        );
        server.join().expect("server");
    }
}

#[tokio::test]
async fn malformed_responses_are_refused() {
    for (reply, what) in [
        (&b"HTTP/2 200 OK\r\n\r\n"[..], "version"),
        (b"HTTP/1.1 2000 OK\r\n\r\n", "status code"),
        (b"HTTP/1.1 200 OK\r\nno colon here\r\n\r\n", "header"),
        (b"HTTP/1.1 200 OK\r\n folded: x\r\n\r\n", "header name"),
        (
            b"HTTP/1.1 200 OK\r\nContent-Length: 1x\r\n\r\n",
            "content-length",
        ),
        (
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
            "content-length",
        ),
        (
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
            "chunk size",
        ),
    ] {
        let (port, server) = answer(reply);
        assert_eq!(
            get(port, "/").await.map(|r| r.status),
            Err(Error::Malformed(what))
        );
        server.join().expect("server");
    }
}

#[tokio::test]
async fn an_oversize_header_block_is_refused() {
    let mut reply = b"HTTP/1.1 200 OK\r\n".to_vec();
    for i in 0..200 {
        reply.extend_from_slice(format!("X-{i}: v\r\n").as_bytes());
    }
    reply.extend_from_slice(b"\r\n");
    let reply: &'static [u8] = Box::leak(reply.into_boxed_slice());
    let (port, server) = answer(reply);
    assert!(matches!(get(port, "/").await, Err(Error::TooLarge { .. })));
    server.join().expect("server");
}

/// The approved list, on label boundaries.
///
/// Fails when the suffix is matched without the dot: `evilgwtoolbox.com`
/// passes.
#[test]
fn the_policy_admits_the_approved_hosts_only() {
    let p = Policy::approved();
    for host in [
        "kamadan.gwtoolbox.com",
        "lfg.gwtoolbox.com",
        "wiki.guildwars.com",
        "gwmarket.net",
    ] {
        assert!(p.allows(host), "{host}");
    }
    for host in [
        "gwtoolbox.com",
        "evilgwtoolbox.com",
        ".gwtoolbox.com",
        "kamadan.gwtoolbox.com.invalid",
        "guildwars.com",
        "www.gwmarket.net",
        "docs.google.com",
    ] {
        assert!(!p.allows(host), "{host}");
    }
    assert!(
        p.clone()
            .grant("Sheet.Example.Invalid")
            .allows("sheet.example.invalid")
    );
}

/// A production client with [`WebClient::allow_http`] (Kokoro's: GWToolbox's
/// `RestClient` takes an `http` server URL, `TextToSpeechModule.cpp` 1176)
/// posts over plain TCP to a granted host; an ungranted host and a plain
/// websocket stay refused before any socket.
/// Fails on http refused with the switch, or the policy skipped.
#[tokio::test]
async fn allow_http_posts_plain_to_a_granted_host_only() {
    let (port, server) = answer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
    let granted = Policy::approved().grant("127.0.0.1");
    let http = WebClient::new(Handle::current(), granted, limits(), "eden-test").allow_http();
    let url = format!("http://127.0.0.1:{port}/v1/audio/speech");
    let r = http
        .post(OPEN, &url, "application/json", b"{}", &[])
        .await
        .expect("a response");
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    assert!(
        server
            .join()
            .expect("server")
            .starts_with("POST /v1/audio/speech HTTP/1.1\r\n")
    );
    let plain =
        WebClient::new(Handle::current(), Policy::approved(), limits(), "eden-test").allow_http();
    assert_eq!(
        plain.get(OPEN, "http://localhost:8880/", &[]).await,
        Err(Error::HostRefused {
            host: "localhost".to_owned()
        })
    );
    assert!(matches!(
        http.websocket(OPEN, "ws://127.0.0.1:1/", &[]).await,
        Err(Error::InsecureScheme)
    ));
}

/// A refused host and a closed gate open nothing: the listener sees no
/// connection, and a production client refuses before resolving a name.
///
/// Fails when the gate is checked after connecting: the listener gets a
/// connection.
#[tokio::test]
async fn off_and_refused_open_no_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let url = format!("http://127.0.0.1:{port}/");
    assert_eq!(
        client().get(Gate::new(false), &url, &[]).await,
        Err(Error::Off)
    );
    assert!(matches!(
        client()
            .websocket(Gate::new(false), &format!("ws://127.0.0.1:{port}/"), &[])
            .await,
        Err(Error::Off)
    ));
    let ungranted = WebClient::new(Handle::current(), Policy::approved(), limits(), "eden-test")
        .plain_for_tests();
    assert_eq!(
        ungranted.get(OPEN, &url, &[]).await,
        Err(Error::HostRefused {
            host: "127.0.0.1".to_owned()
        })
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "no connection was made"
    );

    // Production: TLS only, and a refused host is refused before DNS.
    let real = WebClient::new(Handle::current(), Policy::approved(), limits(), "eden-test");
    assert_eq!(
        real.get(OPEN, "http://kamadan.gwtoolbox.com/", &[]).await,
        Err(Error::InsecureScheme)
    );
    assert_eq!(
        real.get(OPEN, "https://example.invalid/", &[]).await,
        Err(Error::HostRefused {
            host: "example.invalid".to_owned()
        })
    );
    assert_eq!(
        real.get(Gate::new(false), "https://kamadan.gwtoolbox.com/", &[])
            .await,
        Err(Error::Off)
    );
}

#[test]
fn urls_outside_the_grammar_are_refused() {
    for bad in [
        "kamadan.gwtoolbox.com/x",
        "ftp://kamadan.gwtoolbox.com/",
        "https://user@kamadan.gwtoolbox.com/",
        "https://[::1]/",
        "https://kamadan.gwtoolbox.com:0/",
        "https://kamadan.gwtoolbox.com/a#b",
        "https://kama_dan.gwtoolbox.com/",
        "https://kamadan.gwtoolbox.com/a b",
    ] {
        assert!(matches!(Url::parse(bad), Err(Error::BadUrl(_))), "{bad}");
    }
    let u = Url::parse("wss://LFG.gwtoolbox.com?x=1").expect("parses");
    assert_eq!(
        (u.host.as_str(), u.port, u.target.as_str(), u.websocket),
        ("lfg.gwtoolbox.com", 443, "/?x=1", true)
    );
}

#[tokio::test]
async fn a_header_with_a_line_break_is_refused_before_connecting() {
    let r = client()
        .get(OPEN, "http://127.0.0.1:9/", &[("X-A", "a\r\nX-B: b")])
        .await;
    assert_eq!(r, Err(Error::BadHeader));
}

#[test]
fn the_codecs_match_the_standards() {
    let hex = |b: &[u8]| {
        b.iter().fold(String::new(), |mut s, x| {
            use std::fmt::Write as _;
            let _ = write!(s, "{x:02x}");
            s
        })
    };
    assert_eq!(
        hex(&codec::sha1(b"")),
        "da39a3ee5e6b4b0d3255bfef95601890afd80709"
    );
    assert_eq!(
        hex(&codec::sha1(b"abc")),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(
        hex(&codec::sha1(&[b'a'; 1000])),
        "291e9a6c66994949b57ba5e650361e98fc36b1ba"
    );
    for (input, out) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(codec::base64(input.as_bytes()), out);
    }
    // RFC 6455 §1.3's example.
    assert_eq!(
        codec::ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

/// GWToolbox's `RateLimiter` and the bounded backoff.
///
/// Fails when the backoff doubles past its bound.
#[test]
fn reconnects_are_rate_limited_and_the_backoff_is_bounded() {
    let mut b = Backoff::new(Duration::from_secs(1), Duration::from_secs(8));
    let delays: Vec<u64> = (0..6).map(|_| b.delay().as_secs()).collect();
    assert_eq!(delays, [1, 2, 4, 8, 8, 8]);
    b.reset();
    assert_eq!(b.delay(), Duration::from_secs(1));

    let t0 = Instant::now();
    let mut r = RateLimiter::new(t0, Duration::from_secs(30), Duration::from_secs(60));
    assert!(r.try_take(t0), "the first connection");
    assert!(
        !r.try_take(t0),
        "a second at once: 60 s of debt reaches the bound"
    );
    let wait = r.wait(t0);
    assert!(
        wait > Duration::ZERO && wait <= Duration::from_secs(31),
        "{wait:?}"
    );
    assert!(r.try_take(t0 + wait), "after the wait");
}

// ---- websocket ----

/// A server frame (unmasked).
fn frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![if fin { 0x80 } else { 0 } | opcode];
    if payload.len() < 126 {
        f.push(u8::try_from(payload.len()).expect("small"));
    } else {
        f.push(126);
        f.extend_from_slice(&u16::try_from(payload.len()).expect("fits").to_be_bytes());
    }
    f.extend_from_slice(payload);
    f
}

/// Reads one masked client frame: (opcode, payload).
fn client_frame(r: &mut impl Read) -> (u8, Vec<u8>) {
    let mut h = [0u8; 2];
    r.read_exact(&mut h).expect("frame head");
    assert_eq!(h[1] & 0x80, 0x80, "client frames are masked");
    let len = usize::from(h[1] & 0x7f);
    let mut mask = [0u8; 4];
    r.read_exact(&mut mask).expect("mask");
    let mut p = vec![0u8; len];
    r.read_exact(&mut p).expect("payload");
    (
        h[0] & 0x0f,
        p.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect(),
    )
}

/// Answers the upgrade (101, with the accept computed or forged), then runs
/// `then`.
fn ws_server<T: Send + 'static>(
    status: &'static str,
    good_accept: bool,
    then: impl FnOnce(&TcpStream, &mut BufReader<&TcpStream>) -> T + Send + 'static,
) -> (u16, JoinHandle<(String, T)>) {
    serve(move |stream| {
        let mut r = BufReader::new(&stream);
        let head = read_head(&mut r);
        let key = head
            .lines()
            .find_map(|l| l.strip_prefix("Sec-WebSocket-Key: "))
            .expect("a key")
            .trim()
            .to_owned();
        let accept = if good_accept {
            codec::ws_accept(&key)
        } else {
            "AAAA".to_owned()
        };
        let reply = format!(
            "HTTP/1.1 {status}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        (&stream).write_all(reply.as_bytes()).expect("reply");
        let out = then(&stream, &mut r);
        (head, out)
    })
}

#[tokio::test]
async fn a_websocket_exchanges_messages_answers_pings_and_closes() {
    let (port, server) = ws_server("101 Switching Protocols", true, |stream, r| {
        let mut s = stream;
        s.write_all(&frame(true, 0x1, b"hi")).expect("text");
        s.write_all(&frame(false, 0x1, b"he"))
            .expect("first fragment");
        s.write_all(&frame(true, 0x9, b"p"))
            .expect("ping between fragments");
        s.write_all(&frame(true, 0x0, b"llo"))
            .expect("last fragment");
        let a = client_frame(r);
        let b = client_frame(r);
        s.write_all(&frame(true, 0x8, &1000u16.to_be_bytes()))
            .expect("close");
        let c = client_frame(r);
        vec![a, b, c]
    });
    let mut ws = client()
        .websocket(
            OPEN,
            &format!("ws://127.0.0.1:{port}/socket"),
            &[("X-Bot-Version", "101")],
        )
        .await
        .expect("upgraded");
    assert_eq!(ws.recv().await, Ok(Message::Text("hi".to_owned())));
    ws.send_text("query").await.expect("sent");
    assert_eq!(ws.recv().await, Ok(Message::Text("hello".to_owned())));
    assert_eq!(ws.recv().await, Ok(Message::Close(Some(1000))));
    assert_eq!(ws.recv().await, Err(Error::Closed));
    let (head, frames) = server.join().expect("server");
    assert!(
        head.starts_with("GET /socket HTTP/1.1\r\n") && head.contains("X-Bot-Version: 101\r\n")
    );
    assert!(head.contains("Sec-WebSocket-Version: 13\r\n"));
    assert_eq!(frames[0], (0x1, b"query".to_vec()));
    assert_eq!(frames[1], (0xA, b"p".to_vec()), "the ping's pong");
    assert_eq!(
        frames[2],
        (0x8, 1000u16.to_be_bytes().to_vec()),
        "the close answered"
    );
}

/// Fails without the accept check: the forged accept passes.
#[tokio::test]
async fn a_bad_upgrade_is_refused() {
    let (port, server) = ws_server("101 Switching Protocols", false, |_, _| ());
    let r = client()
        .websocket(OPEN, &format!("ws://127.0.0.1:{port}/"), &[])
        .await;
    assert!(matches!(r, Err(Error::BadAccept)));
    server.join().expect("server");
    let (port, server) = ws_server("200 OK", true, |_, _| ());
    let r = client()
        .websocket(OPEN, &format!("ws://127.0.0.1:{port}/"), &[])
        .await;
    assert!(matches!(r, Err(Error::HandshakeRejected { status: 200 })));
    server.join().expect("server");
}

/// Fails without the message cap: the 17-byte message is returned.
#[tokio::test]
async fn bad_frames_are_refused_and_close_1002() {
    let cases: [(Vec<u8>, Error); 4] = [
        (frame(true, 0x1, &[b'x'; 17]), Error::TooLarge { limit: 16 }),
        (
            vec![0x81, 0x82, 0, 0, 0, 0, b'h', b'i'],
            Error::Malformed("masked server frame"),
        ),
        (frame(true, 0x3, b""), Error::Malformed("opcode")),
        (
            frame(true, 0x1, &[0xff, 0xfe]),
            Error::Malformed("text is not UTF-8"),
        ),
    ];
    for (bytes, want) in cases {
        let (port, server) = ws_server("101 Switching Protocols", true, move |stream, r| {
            let mut s = stream;
            s.write_all(&bytes).expect("frame");
            client_frame(r)
        });
        let mut ws = client()
            .websocket(OPEN, &format!("ws://127.0.0.1:{port}/"), &[])
            .await
            .expect("upgraded");
        assert_eq!(ws.recv().await, Err(want));
        assert_eq!(ws.recv().await, Err(Error::Closed));
        let (_, close) = server.join().expect("server");
        assert_eq!(close, (0x8, 1002u16.to_be_bytes().to_vec()));
    }
}

#[tokio::test]
async fn a_cut_frame_is_truncated() {
    let (port, server) = ws_server("101 Switching Protocols", true, |stream, _| {
        let mut s = stream;
        s.write_all(&[0x81, 0x05, b'h']).expect("a cut frame");
    });
    let mut ws = client()
        .websocket(OPEN, &format!("ws://127.0.0.1:{port}/"), &[])
        .await
        .expect("upgraded");
    server.join().expect("server");
    assert_eq!(ws.recv().await, Err(Error::Truncated));
}

// ---- feeds ----

fn feed_config(port: u16, heartbeat: Duration) -> FeedConfig {
    FeedConfig {
        url: format!("ws://127.0.0.1:{port}/"),
        headers: vec![],
        heartbeat,
        backoff: Backoff::new(Duration::from_millis(50), Duration::from_millis(200)),
        connection_cost: (Duration::from_millis(1), Duration::from_secs(1)),
    }
}

/// A feed hands messages out, sends what is queued, and pings when silent.
#[tokio::test]
async fn a_feed_relays_messages_queued_sends_and_heartbeats() {
    let (port, server) = ws_server("101 Switching Protocols", true, |stream, r| {
        let mut s = stream;
        s.write_all(&frame(true, 0x1, b"{\"s\":1}"))
            .expect("a message");
        let sent = client_frame(r);
        // Silence: the client's heartbeat ping comes; answer with a pong.
        let ping = client_frame(r);
        s.write_all(&frame(true, 0xA, &ping.1)).expect("pong");
        (sent, ping.0)
    });
    let switch = FeatureSwitch::new(true);
    let mut f = feed::start(
        &client(),
        &switch,
        feed_config(port, Duration::from_millis(150)),
    );
    assert_eq!(f.events.recv().await, Some(FeedEvent::Connected));
    assert_eq!(
        f.events.recv().await,
        Some(FeedEvent::Message(Message::Text("{\"s\":1}".to_owned())))
    );
    assert!(f.send("{\"query\":\"x\"}".to_owned()));
    let (_, (sent, ping)) = tokio::task::spawn_blocking(move || server.join().expect("server"))
        .await
        .expect("joined");
    assert_eq!(sent, (0x1, b"{\"query\":\"x\"}".to_vec()));
    assert_eq!(ping, 0x9, "a heartbeat ping");
    switch.set(false);
}

/// Turning the feature off drops the socket at once.
///
/// Fails when `WebClient::spawn` ignores the switch: the socket stays open.
#[tokio::test]
async fn switching_off_closes_the_socket_promptly() {
    let (port, server) = ws_server("101 Switching Protocols", true, |stream, _| {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let mut s = stream;
        let mut buf = [0u8; 16];
        let start = Instant::now();
        let read = s.read(&mut buf);
        (read.map_err(|e| e.kind()), start.elapsed())
    });
    let switch = FeatureSwitch::new(true);
    let mut f = feed::start(
        &client(),
        &switch,
        feed_config(port, Duration::from_secs(60)),
    );
    assert_eq!(f.events.recv().await, Some(FeedEvent::Connected));
    switch.set(false);
    let (_, (read, took)) = tokio::task::spawn_blocking(move || server.join().expect("server"))
        .await
        .expect("joined");
    assert_eq!(read, Ok(0), "EOF: the socket was dropped");
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert!(f.events.recv().await.is_none(), "the task ended");
}

/// A dropped connection is reconnected after the backoff.
#[tokio::test]
async fn a_dropped_feed_reconnects() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (stream, _) = listener.accept().expect("accept");
            let mut r = BufReader::new(&stream);
            let head = read_head(&mut r);
            let key = head
                .lines()
                .find_map(|l| l.strip_prefix("Sec-WebSocket-Key: "))
                .expect("a key")
                .trim()
                .to_owned();
            let reply = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                codec::ws_accept(&key)
            );
            (&stream).write_all(reply.as_bytes()).expect("reply");
        }
    });
    let switch = FeatureSwitch::new(true);
    let mut f = feed::start(
        &client(),
        &switch,
        feed_config(port, Duration::from_secs(60)),
    );
    assert_eq!(f.events.recv().await, Some(FeedEvent::Connected));
    assert!(matches!(
        f.events.recv().await,
        Some(FeedEvent::Disconnected(_))
    ));
    assert_eq!(f.events.recv().await, Some(FeedEvent::Connected), "again");
    switch.set(false);
    tokio::task::spawn_blocking(move || server.join().expect("server"))
        .await
        .expect("joined");
}

/// Engine.IO v4 packets split and join; packets outside the protocol are
/// refused.
#[test]
fn engine_io_packets_round_trip() {
    use crate::socketio::EnginePacket as E;
    let cases = [
        ("0{\"sid\":\"a\"}", E::Open("{\"sid\":\"a\"}")),
        ("1", E::Close),
        ("2", E::Ping("")),
        ("2probe", E::Ping("probe")),
        ("3", E::Pong("")),
        ("42[\"x\"]", E::Message("2[\"x\"]")),
        ("5", E::Upgrade),
        ("6", E::Noop),
    ];
    for (text, packet) in cases {
        assert_eq!(E::parse(text), Ok(packet.clone()), "{text}");
        assert_eq!(packet.encode(), text);
    }
    for bad in ["", "7", "x", "1junk", "6junk"] {
        assert!(matches!(E::parse(bad), Err(Error::Malformed(_))), "{bad:?}");
    }
}

/// Socket.IO v5 packets: namespace, ack id and payload; binary packets and
/// payloads of the wrong shape are refused.
#[test]
fn socket_io_packets_round_trip() {
    use crate::socketio::SocketPacket as S;
    let cases = [
        (
            "0",
            S::Connect {
                nsp: "/",
                data: None,
            },
        ),
        (
            "0{\"sid\":\"s\"}",
            S::Connect {
                nsp: "/",
                data: Some("{\"sid\":\"s\"}"),
            },
        ),
        (
            "0/admin,{\"t\":1}",
            S::Connect {
                nsp: "/admin",
                data: Some("{\"t\":1}"),
            },
        ),
        ("1", S::Disconnect { nsp: "/" }),
        ("1/admin", S::Disconnect { nsp: "/admin" }),
        (
            "2[\"a\",1]",
            S::Event {
                nsp: "/",
                id: None,
                data: "[\"a\",1]",
            },
        ),
        (
            "2/admin,12[\"a\"]",
            S::Event {
                nsp: "/admin",
                id: Some(12),
                data: "[\"a\"]",
            },
        ),
        (
            "312[]",
            S::Ack {
                nsp: "/",
                id: 12,
                data: "[]",
            },
        ),
        (
            "4{\"message\":\"no\"}",
            S::ConnectError {
                nsp: "/",
                data: "{\"message\":\"no\"}",
            },
        ),
    ];
    for (text, packet) in cases {
        assert_eq!(S::parse(text), Ok(packet.clone()), "{text}");
        assert_eq!(packet.encode(), text);
    }
    for bad in [
        "",
        "2{}",
        "2",
        "3[]",
        "51-[\"a\",{}]",
        "6",
        "7[]",
        "4",
        "21234567890[]",
        "1x",
    ] {
        assert!(matches!(S::parse(bad), Err(Error::Malformed(_))), "{bad:?}");
    }
    assert_eq!(
        crate::socketio::emit("[\"getItemOrders\",\"x\"]"),
        "42[\"getItemOrders\",\"x\"]"
    );
}

/// The client session: open → CONNECT to `/`; ping → pong with its data;
/// the namespace's acknowledgement makes it ready; events count only once
/// ready; close, DISCONNECT and `CONNECT_ERROR` end it.
///
/// Fails with no pong, or with events before the acknowledgement.
#[test]
fn a_socket_io_session_connects_answers_pings_and_relays_events() {
    use crate::socketio::{Session, SessionEvent as Ev};
    let mut s = Session::new();
    let none: Vec<String> = Vec::new();
    assert_eq!(
        s.receive("0{\"sid\":\"x\",\"pingInterval\":25000}"),
        Ok((
            vec!["40".to_owned()],
            Some(Ev::Opened(
                "{\"sid\":\"x\",\"pingInterval\":25000}".to_owned()
            ))
        ))
    );
    assert_eq!(
        s.receive("42[\"early\"]"),
        Ok((none.clone(), None)),
        "not ready yet"
    );
    assert_eq!(s.receive("2"), Ok((vec!["3".to_owned()], None)));
    assert_eq!(s.receive("2probe"), Ok((vec!["3probe".to_owned()], None)));
    assert_eq!(
        s.receive("40{\"sid\":\"y\"}"),
        Ok((none.clone(), Some(Ev::Ready)))
    );
    assert!(s.is_ready());
    assert_eq!(
        s.receive("42[\"GetItemOrders\",[]]"),
        Ok((
            none.clone(),
            Some(Ev::Event("[\"GetItemOrders\",[]]".to_owned()))
        ))
    );
    assert_eq!(
        s.receive("42/other,[\"x\"]"),
        Ok((none.clone(), None)),
        "another namespace"
    );
    assert_eq!(s.receive("41"), Ok((none.clone(), Some(Ev::Closed))));
    assert!(!s.is_ready());
    assert_eq!(
        s.receive("44{\"message\":\"no\"}"),
        Ok((
            none.clone(),
            Some(Ev::Refused("{\"message\":\"no\"}".to_owned()))
        ))
    );
    assert_eq!(s.receive("1"), Ok((none, Some(Ev::Closed))));
    assert!(s.receive("9").is_err());
}

/// The local server's sans-IO parts: client frames must be masked and are
/// unmasked; a partial frame asks for more; server frames are unmasked; an
/// upgrade request is recognised only whole.
#[test]
fn the_local_server_codecs() {
    use crate::local_ws::{encode_server_frame, parse_client_frame, upgrade_key};
    let masked = crate::ws::encode_frame(0x1, b"hi", [1, 2, 3, 4]);
    let (n, f) = parse_client_frame(&masked, 64)
        .expect("valid")
        .expect("whole");
    assert_eq!(
        (n, f.opcode, f.payload.as_slice()),
        (masked.len(), 0x1, &b"hi"[..])
    );
    assert_eq!(
        parse_client_frame(&masked[..masked.len() - 1], 64),
        Ok(None)
    );
    assert!(
        matches!(
            parse_client_frame(&frame(true, 0x1, b"hi"), 64),
            Err(Error::Malformed(_))
        ),
        "unmasked"
    );
    assert!(matches!(
        parse_client_frame(&crate::ws::encode_frame(0x1, &[0; 65], [0; 4]), 64),
        Err(Error::TooLarge { .. })
    ));
    assert_eq!(encode_server_frame(0x1, b"ok"), frame(true, 0x1, b"ok"));
    let head = |lines: &[&str]| lines.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    let good = head(&[
        "GET / HTTP/1.1",
        "Host: x",
        "Upgrade: websocket",
        "Connection: Upgrade",
        "Sec-WebSocket-Key: k==",
        "Sec-WebSocket-Version: 13",
    ]);
    assert_eq!(upgrade_key(&good).as_deref(), Some("k=="));
    for bad in [
        head(&[
            "POST / HTTP/1.1",
            "Upgrade: websocket",
            "Sec-WebSocket-Key: k",
            "Sec-WebSocket-Version: 13",
        ]),
        head(&[
            "GET / HTTP/1.1",
            "Sec-WebSocket-Key: k",
            "Sec-WebSocket-Version: 13",
        ]),
        head(&[
            "GET / HTTP/1.1",
            "Upgrade: websocket",
            "Sec-WebSocket-Version: 13",
        ]),
        head(&[
            "GET / HTTP/1.1",
            "Upgrade: websocket",
            "Sec-WebSocket-Key: k",
            "Sec-WebSocket-Version: 8",
        ]),
    ] {
        assert_eq!(upgrade_key(&bad), None, "{bad:?}");
    }
}

/// Opens a websocket to `127.0.0.1:port` from a plain std socket; the
/// server's reply head.
fn local_client(port: u16) -> (TcpStream, String) {
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("timeout");
    (&stream)
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n")
        .expect("upgrade");
    let mut r = BufReader::new(&stream);
    let head = read_head(&mut r);
    drop(r);
    (stream, head)
}

/// Reads one unmasked server frame: (opcode, payload).
fn server_frame_from(r: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut h = [0u8; 2];
    r.read_exact(&mut h)?;
    assert_eq!(h[1] & 0x80, 0, "server frames are unmasked");
    let mut p = vec![0u8; usize::from(h[1] & 0x7f)];
    r.read_exact(&mut p)?;
    Ok((h[0] & 0x0f, p))
}

/// The hub: bound to 127.0.0.1, it upgrades a client, publishes to it,
/// answers its ping, refuses a plain request; switching off closes the
/// client at once; off, nothing is bound.
///
/// Fails when the server task ignores the switch: no EOF.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_local_hub_serves_this_machine_only_while_on() {
    use crate::local_ws::LocalHub;
    let handle = Handle::current();
    assert!(matches!(
        LocalHub::start(&handle, &FeatureSwitch::new(false), 0),
        Err(Error::Off)
    ));
    let switch = FeatureSwitch::new(true);
    let hub = LocalHub::start(&handle, &switch, 0).expect("bound");
    assert!(hub.addr().ip().is_loopback(), "127.0.0.1 only");
    let port = hub.addr().port();
    let result = tokio::task::spawn_blocking(move || {
        let (mut s, head) = local_client(port);
        assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
        assert!(
            head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"),
            "{head}"
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while hub.publish("{\"command\": \"split\"}") == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let got = server_frame_from(&mut s).expect("published");
        s.write_all(&crate::ws::encode_frame(0x9, b"p", [9, 8, 7, 6]))
            .expect("ping");
        let pong = server_frame_from(&mut s).expect("pong");

        let mut plain = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        plain
            .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .expect("request");
        let mut refused = String::new();
        let _ = plain.read_to_string(&mut refused);

        let off = Instant::now();
        switch.set(false);
        let mut buf = [0u8; 16];
        let eof = s.read(&mut buf).map_err(|e| e.kind());
        (got, pong, refused, eof, off.elapsed(), hub)
    })
    .await
    .expect("joined");
    let (got, pong, refused, eof, took, _hub) = result;
    assert_eq!(got, (0x1, b"{\"command\": \"split\"}".to_vec()));
    assert_eq!(pong, (0xA, b"p".to_vec()));
    assert!(refused.starts_with("HTTP/1.1 400 "), "{refused}");
    assert_eq!(eof, Ok(0), "EOF: closed when switched off");
    assert!(took < Duration::from_secs(1), "{took:?}");
}

/// A client that connects to the hub and sends nothing is closed once the
/// handshake time is up, so idle sockets cannot hold the slots. **Fails
/// if** the handshake has no deadline.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_local_hub_closes_a_client_that_never_sends_its_upgrade() {
    use crate::local_ws::LocalHub;
    let switch = FeatureSwitch::new(true);
    let hub = LocalHub::start(&Handle::current(), &switch, 0).expect("bound");
    let port = hub.addr().port();
    let read = tokio::task::spawn_blocking(move || {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        let mut buf = [0u8; 16];
        s.read(&mut buf).map_err(|e| e.kind())
    })
    .await
    .expect("joined");
    assert_eq!(read, Ok(0), "closed by the server, not left open");
    drop(hub);
}

/// A browser page's upgrade (an `Origin` that is not this machine and not
/// an allowed site) is refused; a local page's, the `LiveSplit` One web
/// app's and a desktop program's (no `Origin`) are served. **Fails if** the
/// hub upgrades any origin, or refuses `LiveSplit` One.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_local_hub_refuses_an_upgrade_from_another_origin() {
    use crate::local_ws::LocalHub;
    let switch = FeatureSwitch::new(true);
    let hub = LocalHub::start(&Handle::current(), &switch, 0).expect("bound");
    let port = hub.addr().port();
    let heads = tokio::task::spawn_blocking(move || {
        [
            "https://site.invalid",
            "http://localhost:3000",
            "null",
            "https://one.livesplit.org",
            "https://one.livesplit.org.evil.invalid",
            "http://one.livesplit.org",
        ]
        .map(|origin| {
            let s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
            s.set_read_timeout(Some(Duration::from_secs(3)))
                .expect("timeout");
            let request = format!(
                "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: {origin}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
            );
            (&s).write_all(request.as_bytes()).expect("upgrade");
            read_head(&mut BufReader::new(&s))
        })
    })
    .await
    .expect("joined");
    assert!(heads[0].starts_with("HTTP/1.1 400 "), "{}", heads[0]);
    assert!(heads[1].starts_with("HTTP/1.1 101 "), "{}", heads[1]);
    assert!(heads[2].starts_with("HTTP/1.1 400 "), "{}", heads[2]);
    assert!(heads[3].starts_with("HTTP/1.1 101 "), "{}", heads[3]);
    assert!(heads[4].starts_with("HTTP/1.1 400 "), "{}", heads[4]);
    assert!(heads[5].starts_with("HTTP/1.1 400 "), "{}", heads[5]);
    drop(hub);
}

/// A stream whose reads never end on a frame boundary keeps a bounded
/// buffer: the consumed bytes are dropped. **Fails if** the read buffer
/// only ever empties when every byte was consumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_wire_that_never_drains_whole_keeps_a_bounded_buffer() {
    /// Bytes per round, and rounds: far more in total than any bound.
    const ROUND: usize = 1000;
    const ROUNDS: usize = 200;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let writer = std::thread::spawn(move || {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        for _ in 0..ROUNDS {
            s.write_all(&[7u8; ROUND]).expect("write");
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let (stream, _) = listener.accept().await.expect("accept");
    let mut wire = crate::wire::Wire::new(stream);
    let mut most = 0;
    let mut total = 0;
    while total < ROUND * ROUNDS {
        if !wire.fill().await.expect("read") {
            break;
        }
        // Everything but the last byte: a frame never ends the read.
        let n = wire.buffered().len().saturating_sub(1);
        total += n;
        wire.consume(n);
        most = most.max(wire.held());
        if total + 1 >= ROUND * ROUNDS {
            break;
        }
    }
    writer.join().expect("writer");
    assert!(most < 4 * 8 * 1024, "the buffer held {most} bytes");
}

/// A client that upgrades and then stops reading is closed once a broadcast
/// write has stalled past its deadline, so it cannot hold a slot for good.
/// **Fails if** the broadcast write has no deadline.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_local_hub_closes_a_client_that_stops_reading() {
    use crate::local_ws::{LocalHub, QUEUE, WRITE_DEADLINE};
    /// One published message; the queue's worth is far more than loopback
    /// socket buffers hold.
    const MESSAGE: usize = 1024 * 1024;
    let switch = FeatureSwitch::new(true);
    let hub = LocalHub::start(&Handle::current(), &switch, 0).expect("bound");
    let port = hub.addr().port();
    let end = tokio::task::spawn_blocking(move || {
        let (mut s, head) = local_client(port);
        assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
        let deadline = Instant::now() + Duration::from_secs(3);
        while hub.publish("subscribed") == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let big = "x".repeat(MESSAGE);
        for _ in 0..QUEUE {
            hub.publish(&big);
        }
        // Not reading while the hub's write stalls past its deadline.
        std::thread::sleep(WRITE_DEADLINE + Duration::from_secs(1));
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match s.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(_) => {}
                Err(e) => break Err(e.kind()),
            }
        }
    })
    .await
    .expect("joined");
    assert!(
        matches!(
            end,
            Ok(())
                | Err(std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted)
        ),
        "closed by the hub, not left open: {end:?}"
    );
}

/// A peer that answers the websocket upgrade, then has `after` to read and
/// never takes another written byte: a send to it stays pending.
struct StalledPeer {
    incoming: Vec<u8>,
    after: Vec<u8>,
    upgraded: bool,
}

impl tokio::io::AsyncRead for StalledPeer {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if self.incoming.is_empty() {
            return std::task::Poll::Pending;
        }
        let n = self.incoming.len().min(buf.remaining());
        buf.put_slice(&self.incoming[..n]);
        self.incoming.drain(..n);
        std::task::Poll::Ready(Ok(()))
    }
}

impl tokio::io::AsyncWrite for StalledPeer {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        data: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        if self.upgraded {
            return std::task::Poll::Pending;
        }
        let request = String::from_utf8_lossy(data).into_owned();
        let key = request
            .lines()
            .find_map(|l| l.strip_prefix("Sec-WebSocket-Key: "))
            .unwrap_or_default();
        let head = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            codec::ws_accept(key)
        );
        let after = std::mem::take(&mut self.after);
        self.incoming.extend_from_slice(head.as_bytes());
        self.incoming.extend_from_slice(&after);
        self.upgraded = true;
        std::task::Poll::Ready(Ok(data.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

/// A `recv` cancelled while its close answer is still being sent leaves the
/// socket closed: after a protocol error, and after the server's close.
/// **Fails if** `closed` is set only once the close send has finished.
#[tokio::test]
async fn a_recv_cancelled_during_its_close_send_still_closes() {
    for after in [vec![0xF1u8, 0x00], vec![0x88, 0x02, 0x03, 0xE8]] {
        let peer = StalledPeer {
            incoming: Vec::new(),
            after: after.clone(),
            upgraded: false,
        };
        let mut ws =
            crate::ws::WsConn::handshake(crate::wire::Wire::new(peer), "/", "127.0.0.1", &[], 1024)
                .await
                .expect("upgraded");
        let cancelled = tokio::time::timeout(Duration::from_millis(100), ws.recv()).await;
        assert!(cancelled.is_err(), "{after:02x?}: the close send pends");
        assert!(ws.is_closed(), "{after:02x?}");
    }
}

/// An address that never answers does not use up the whole connect budget:
/// the loopback listener behind it is still reached. `192.0.2.1` is
/// unroutable documentation space (RFC 5737).
#[tokio::test]
async fn a_dead_first_address_leaves_connect_budget_for_the_next() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let live = listener.local_addr().expect("addr");
    let dead = std::net::SocketAddr::from(([192, 0, 2, 1], 9));
    let budget = Duration::from_millis(400);
    let connected =
        tokio::time::timeout(budget, crate::client::connect_any(&[dead, live], budget)).await;
    assert!(
        matches!(connected, Ok(Ok(_))),
        "the second address was reached"
    );
}
