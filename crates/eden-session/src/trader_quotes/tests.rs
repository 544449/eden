//! The service over a counting fetch closure: nothing dials.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::*;

/// Bone (slot 0) at 12 gold.
const BODY: &[u8] = br#"{"sell":{"0b0399":{"p":12}}}"#;

const ON: PriceSwitches = PriceSwitches {
    trader_value_for_mats: true,
    merchant_price_in_accord: true,
    trader_prices: true,
    melandrus_accord: false,
    loot_values: false,
};

/// The tests' runtime (the composition root's, in a live run).
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a test runtime")
    })
}

/// A fetcher on the test runtime that runs `fetch`.
fn fetcher(fetch: impl Fn(Gate) -> Option<Vec<u8>> + Send + Sync + 'static) -> Fetcher {
    let fetch = Arc::new(fetch);
    Fetcher {
        handle: runtime().handle().clone(),
        fetch: Arc::new(move |gate| {
            let fetch = Arc::clone(&fetch);
            Box::pin(async move { fetch(gate) })
        }),
    }
}

/// A service whose fetch answers `body` and counts its calls.
fn counting(body: Option<&'static [u8]>) -> (Arc<AtomicUsize>, QuoteService) {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let fetch = fetcher(move |_gate| {
        seen.fetch_add(1, Ordering::SeqCst);
        body.map(<[u8]>::to_vec)
    });
    (calls, QuoteService::new(Some(fetch)))
}

/// Polls `done` for up to two seconds (the fetch runs as a task).
fn settles(done: impl Fn() -> bool) -> bool {
    (0..2000).any(|_| {
        std::thread::sleep(Duration::from_millis(1));
        done()
    })
}

#[test]
fn with_the_switch_off_the_fetch_is_never_called() {
    let (calls, service) = counting(Some(BODY));
    let off = PriceSwitches {
        trader_value_for_mats: false,
        trader_prices: false,
        ..ON
    };
    for _ in 0..3 {
        assert_eq!(service.trader_sell_price(0, off), None);
    }
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn one_fetch_fills_the_cache_and_the_next_lookups_are_cached() {
    let (calls, service) = counting(Some(BODY));
    assert_eq!(service.trader_sell_price(0, ON), None, "nothing cached yet");
    assert!(settles(|| service.generation() == 1), "the body is applied");
    for _ in 0..3 {
        assert_eq!(service.trader_sell_price(0, ON), Some(12));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1, "cached for the interval");
}

#[test]
fn a_failed_fetch_is_asked_again_by_the_next_lookup() {
    let (calls, service) = counting(None);
    assert_eq!(service.trader_sell_price(0, ON), None);
    assert!(settles(|| {
        service.trader_sell_price(0, ON);
        calls.load(Ordering::SeqCst) >= 2
    }));
    assert_eq!(service.generation(), 0);
}

#[test]
fn without_a_fetcher_a_lookup_answers_nothing_and_asks_nothing() {
    let service = QuoteService::new(None);
    assert_eq!(service.trader_sell_price(0, ON), None);
    let accord = PriceSwitches {
        melandrus_accord: true,
        ..ON
    };
    assert_eq!(
        service.trader_sell_price(0, accord),
        Some(3),
        "merchant's Bone"
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    service.lend(fetcher(move |_gate| {
        seen.fetch_add(1, Ordering::SeqCst);
        None
    }));
    service.trader_sell_price(0, ON);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the dropped request's interval still runs"
    );
}

// ---- the fetch through eden-web, loopback only ----

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

/// A plain-TCP client to `127.0.0.1` (eden-web's `loopback-test`).
fn loopback_client() -> WebClient {
    WebClient::new(
        runtime().handle().clone(),
        Policy::approved().grant("127.0.0.1"),
        limits(),
        USER_AGENT,
    )
    .plain_for_tests()
}

/// `web_fetch` on the test runtime.
fn web_fetcher(client: WebClient, url: &'static str) -> Fetcher {
    Fetcher {
        handle: runtime().handle().clone(),
        fetch: web_fetch(client, url, None),
    }
}

/// Fails with `QUOTES_URL` on a host off the approved list.
#[test]
fn the_quotes_host_is_approved_and_others_are_refused() {
    let quotes = eden_web::Url::parse(QUOTES_URL).expect("parses");
    assert!(quotes.secure, "https");
    assert!(Policy::approved().allows(&quotes.host), "{}", quotes.host);
    let real = WebClient::new(
        runtime().handle().clone(),
        Policy::approved(),
        limits(),
        USER_AGENT,
    );
    let refused =
        runtime().block_on(real.get(Gate::new(true), "https://quotes.invalid/trader_quotes", &[]));
    assert_eq!(
        refused,
        Err(eden_web::Error::HostRefused {
            host: "quotes.invalid".to_owned()
        }),
        "refused before any name is resolved"
    );
    let fetch = web_fetch(real, "https://quotes.invalid/trader_quotes", None);
    assert_eq!(runtime().block_on(fetch(Gate::new(true))), None);
}

/// The live fetch over loopback: one GET of the path, the body into the
/// cache, the price out.
#[test]
fn the_web_fetch_fills_the_cache_over_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(&stream);
        let mut first = String::new();
        reader.read_line(&mut first).expect("request line");
        let mut line = String::new();
        while reader.read_line(&mut line).expect("header") > 2 {
            line.clear();
        }
        let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", BODY.len());
        (&stream).write_all(reply.as_bytes()).expect("head");
        (&stream).write_all(BODY).expect("body");
        first
    });
    let url: &'static str =
        Box::leak(format!("http://127.0.0.1:{port}/trader_quotes").into_boxed_str());
    let service = QuoteService::new(Some(web_fetcher(loopback_client(), url)));
    assert_eq!(service.trader_sell_price(0, ON), None, "nothing cached yet");
    assert!(settles(|| service.generation() == 1), "the body is applied");
    assert_eq!(service.trader_sell_price(0, ON), Some(12));
    assert_eq!(
        server.join().expect("server"),
        "GET /trader_quotes HTTP/1.1\r\n"
    );
}

/// The switch off: the fetch's gate is closed and no socket is opened.
///
/// Fails when the fetch ignores its gate: the listener gets a connection.
#[test]
fn a_closed_gate_opens_no_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let url: &'static str =
        Box::leak(format!("http://127.0.0.1:{port}/trader_quotes").into_boxed_str());
    let fetcher = web_fetcher(loopback_client(), url);
    assert_eq!(runtime().block_on((fetcher.fetch)(Gate::new(false))), None);
    let service = QuoteService::new(Some(fetcher));
    let off = PriceSwitches {
        trader_value_for_mats: false,
        trader_prices: false,
        ..ON
    };
    for _ in 0..3 {
        assert_eq!(service.trader_sell_price(0, off), None);
    }
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "no connection was made"
    );
}

/// `show_trader_prices` alone (GWToolbox's default) opens the fetch's gate for
/// the tooltip's prices.
///
/// Fails when the gate comes from `trader_value_for_mats` alone: nothing is
/// fetched.
#[test]
fn the_tooltip_prices_alone_open_the_fetch() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let service = QuoteService::new(Some(fetcher(move |gate| {
        if gate.is_open() {
            seen.fetch_add(1, Ordering::SeqCst);
        }
        Some(BODY.to_vec())
    })));
    let prices_only = PriceSwitches {
        trader_value_for_mats: false,
        ..ON
    };
    let rune = eden_client::inventory::Item {
        data: eden_client::inventory::ItemData::default(),
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high: Some(eden_client::inventory::HighDetail {
            codes: vec![0x27ea_02c2],
            ..eden_client::inventory::HighDetail::default()
        }),
        at: None,
        profession: eden_client::inventory::NO_PROFESSION,
        customized: false,
    };
    assert_eq!(
        service.price_by_item(&rune, 0, prices_only),
        None,
        "no quote yet"
    );
    assert!(
        settles(|| calls.load(Ordering::SeqCst) == 1),
        "the fetch ran with its gate open"
    );
}
