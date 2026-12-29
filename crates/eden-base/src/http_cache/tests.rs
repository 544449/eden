//! The cache over a loopback server (no live network) and a folder of the
//! test's own under the temp directory.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;

use eden_web::{Limits, Policy};

use super::*;

/// A folder of this test's own, empty.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eden-http-cache-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a test runtime")
}

fn client(rt: &tokio::runtime::Runtime) -> WebClient {
    WebClient::new(
        rt.handle().clone(),
        Policy::approved().grant("127.0.0.1"),
        Limits::default(),
        "eden-test",
    )
    .plain_for_tests()
}

/// A server answering one connection per reply, in order; returns each
/// request's head.
fn serve(replies: Vec<String>) -> (u16, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let thread = std::thread::spawn(move || {
        let mut heads = Vec::new();
        for reply in replies {
            let (stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(&stream);
            let mut head = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("a request line");
                head.push_str(&line);
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            (&stream).write_all(reply.as_bytes()).expect("reply");
            heads.push(head);
        }
        heads
    });
    (port, thread)
}

fn ok(body: &str, validators: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\n{validators}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

const ANY: &(dyn Fn(&[u8]) -> bool + Sync) = &|_| true;

/// `Resources::Download` with a cache: the first GET keeps the body and its
/// validators; a fresh entry answers with no request; a stale one is asked
/// with `If-None-Match` / `If-Modified-Since` and a `304` answers the kept
/// body and renews it. Fails when `get` skips the fresh answer (a third
/// connection is never accepted, the request fails).
#[test]
fn a_fresh_entry_answers_alone_and_a_stale_one_revalidates() {
    let rt = runtime();
    let client = client(&rt);
    let cache = HttpCache::new(folder("revalidate"));
    let (port, server) = serve(vec![
        ok(
            "quotes",
            "ETag: \"v1\"\r\nLast-Modified: Sun, 29 Nov 2026 09:00:00 GMT\r\n",
        ),
        "HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\n\r\n".to_owned(),
    ]);
    let url = format!("http://127.0.0.1:{port}/trader_quotes");
    let open = Gate::new(true);
    let first = rt
        .block_on(get(&client, open, Some(&cache), &url, PRICES, ANY))
        .expect("fetched");
    assert_eq!(first.body, b"quotes");
    let kept = cache.find(&url).expect("kept");
    assert_eq!(kept.etag, "\"v1\"");
    let fresh = rt
        .block_on(get(&client, open, Some(&cache), &url, PRICES, ANY))
        .expect("from the cache");
    assert_eq!((fresh.status, fresh.body.as_slice()), (200, &b"quotes"[..]));
    // A zero lifetime: stale at once, asked again conditionally.
    let stale = rt
        .block_on(get(&client, open, Some(&cache), &url, Duration::ZERO, ANY))
        .expect("revalidated");
    assert_eq!((stale.status, stale.body.as_slice()), (200, &b"quotes"[..]));
    let heads = server.join().expect("server");
    assert_eq!(heads.len(), 2, "the fresh answer made no request");
    let second = heads.get(1).expect("second").to_ascii_lowercase();
    assert!(second.contains("if-none-match: \"v1\"\r\n"), "{second}");
    assert!(
        second.contains("if-modified-since: sun, 29 nov 2026 09:00:00 gmt\r\n"),
        "{second}"
    );
    // A closed gate reads nothing and sends nothing.
    assert_eq!(
        rt.block_on(get(
            &client,
            Gate::new(false),
            Some(&cache),
            &url,
            PRICES,
            ANY
        )),
        Err(eden_web::Error::Off)
    );
    let _ = std::fs::remove_dir_all(&cache.folder);
}

/// Only a 2xx body the caller accepts is kept: a refused body and an error
/// page leave nothing. Fails when `settle` stores without `valid`.
#[test]
fn only_a_valid_success_is_kept() {
    let rt = runtime();
    let client = client(&rt);
    let cache = HttpCache::new(folder("valid"));
    let (port, server) = serve(vec![
        ok("not quotes", ""),
        "HTTP/1.1 500 Oops\r\nContent-Length: 4\r\n\r\nfail".to_owned(),
    ]);
    let url = format!("http://127.0.0.1:{port}/q");
    let refuse: &(dyn Fn(&[u8]) -> bool + Sync) = &|b| b.starts_with(b"{");
    let open = Gate::new(true);
    let a = rt
        .block_on(get(&client, open, Some(&cache), &url, PRICES, refuse))
        .expect("fetched");
    assert_eq!(a.body, b"not quotes", "the caller still gets it");
    assert_eq!(cache.find(&url), None, "not kept");
    let b = rt
        .block_on(get(&client, open, Some(&cache), &url, PRICES, ANY))
        .expect("fetched");
    assert_eq!(b.status, 500);
    assert_eq!(cache.find(&url), None, "an error page is not kept");
    server.join().expect("server");
    let _ = std::fs::remove_dir_all(&cache.folder);
}

/// `DropExpired`: an entry past its lifetime with no validator goes, one
/// with a validator stays until [`MAX_ENTRY_AGE`]; a malformed index line is
/// skipped. Fails when `drop_expired` keeps unvalidated expired rows.
#[test]
fn expired_rows_without_validators_and_old_rows_are_swept() {
    let cache = HttpCache::new(folder("sweep"));
    let response = |etag: Option<&str>| Response {
        status: 200,
        headers: etag.map_or_default(|e| vec![("etag".to_owned(), e.to_owned())]),
        body: b"x".to_vec(),
    };
    let now = 1_000_000;
    cache.store("http://a.invalid/plain", &response(None), PRICES, now);
    cache.store("http://a.invalid/tagged", &response(Some("t")), PRICES, now);
    // An hour later: the plain one expired with nothing to ask again with.
    cache.store("http://a.invalid/next", &response(None), PRICES, now + 3600);
    assert_eq!(cache.find("http://a.invalid/plain"), None);
    assert!(cache.find("http://a.invalid/tagged").is_some());
    // Past the week: the tagged one goes too.
    cache.store(
        "http://a.invalid/later",
        &response(None),
        PRICES,
        now + MAX_ENTRY_AGE + 1,
    );
    assert_eq!(cache.find("http://a.invalid/tagged"), None);
    let index = cache.folder.join(INDEX_FILE);
    let mut text = std::fs::read_to_string(&index).expect("index");
    text.push_str("not a row\n");
    std::fs::write(&index, text).expect("write");
    assert!(cache.find("http://a.invalid/later").is_some());
    let _ = std::fs::remove_dir_all(&cache.folder);
}
