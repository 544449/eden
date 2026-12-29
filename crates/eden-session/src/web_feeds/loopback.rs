//! What the feed tests share: a client that may reach `127.0.0.1` only, and
//! one HTTP answer. Test builds only.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test fixtures"
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use eden_web::{Limits, Policy, WebClient};

use super::{MAX_MESSAGE, USER_AGENT};

/// The tests' runtime (the composition root's, in a live run).
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a test runtime")
    })
}

/// A plain-TCP client that may reach `127.0.0.1` only.
pub fn loopback_client() -> WebClient {
    WebClient::new(
        runtime().handle().clone(),
        Policy::approved().grant("127.0.0.1"),
        Limits {
            max_message: MAX_MESSAGE,
            ..Limits::default()
        },
        USER_AGENT,
    )
    .plain_for_tests()
}

/// [`accept_post`], answering 200 with `reply`.
pub fn accept_post_reply(listener: &TcpListener, reply: &[u8]) -> Option<(String, String)> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    };
    stream.set_nonblocking(false).expect("blocking");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("timeout");
    let mut r = BufReader::new(&stream);
    let mut head = String::new();
    loop {
        let mut line = String::new();
        r.read_line(&mut line).expect("head line");
        if line.trim().is_empty() {
            break;
        }
        head.push_str(&line);
    }
    let len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).expect("body");
    let answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    );
    (&stream).write_all(answer.as_bytes()).expect("reply head");
    (&stream).write_all(reply).expect("reply body");
    Some((head, String::from_utf8(body).expect("utf-8")))
}
