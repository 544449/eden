//! The feed drivers over a loopback websocket server (a thread on
//! `127.0.0.1`); no test names or reaches a real host.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test fixtures"
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eden_client::web_feeds::lfg::LFG_URL;
use eden_client::web_feeds::livesplit::{LiveSplitPrefs, TimerEvent};
use eden_client::web_feeds::market::{
    MarketItem, MarketPrefs, OrderType, PURCHASE_URL, Price, SOCKET_URL,
};
use eden_client::web_feeds::party_broadcast::{Advertisement, District, PARTY_URL, Snapshot};
use eden_client::web_feeds::server_location::GeoPrefs;
use eden_client::web_feeds::trade::{ASCALON_URL, KAMADAN_URL};
use eden_client::web_feeds::tts::{Gender, Race, TTS_URL, VoiceRequest};

use super::livesplit::{LiveSplitDriver, Status};
use super::loopback::{accept_post_reply, loopback_client, runtime};
use super::market::MarketDriver;
use super::party::{PartyBroadcastDriver, api_key};
use super::server_location::ServerLocationDriver;
use super::tts::TtsDriver;
use super::*;

/// A server frame (unmasked).
pub(super) fn server_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![0x80 | opcode];
    if payload.len() < 126 {
        f.push(u8::try_from(payload.len()).expect("small"));
    } else {
        f.push(126);
        f.extend_from_slice(&u16::try_from(payload.len()).expect("fits").to_be_bytes());
    }
    f.extend_from_slice(payload);
    f
}

/// One masked client frame: (opcode, payload).
pub(super) fn client_frame(r: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut h = [0u8; 2];
    r.read_exact(&mut h)?;
    let mut len = usize::from(h[1] & 0x7f);
    if len == 126 {
        let mut l = [0u8; 2];
        r.read_exact(&mut l)?;
        len = usize::from(u16::from_be_bytes(l));
    }
    let mut mask = [0u8; 4];
    r.read_exact(&mut mask)?;
    let mut p = vec![0u8; len];
    r.read_exact(&mut p)?;
    Ok((
        h[0] & 0x0f,
        p.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]).collect(),
    ))
}

/// Accepts one websocket on `127.0.0.1`, answers the upgrade, runs `then`;
/// the request head and `then`'s result.
pub(super) fn ws_server<T: Send + 'static>(
    then: impl FnOnce(&TcpStream, &mut BufReader<&TcpStream>) -> T + Send + 'static,
) -> (u16, JoinHandle<(String, T)>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let thread = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("timeout");
        let mut r = BufReader::new(&stream);
        let mut key = String::new();
        let mut head = String::new();
        loop {
            let mut line = String::new();
            r.read_line(&mut line).expect("head line");
            if line.trim().is_empty() {
                break;
            }
            head.push_str(&line);
            if let Some(k) = line.strip_prefix("Sec-WebSocket-Key: ") {
                key = k.trim().to_owned();
            }
        }
        let reply = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            eden_web::codec::ws_accept(&key)
        );
        (&stream).write_all(reply.as_bytes()).expect("upgrade");
        (head, then(&stream, &mut r))
    });
    (port, thread)
}

/// A trade driver on the loopback client, pointed at `port`.
fn trade_driver(port: u16) -> TradeDriver {
    let mut driver = TradeDriver::with_client(loopback_client());
    driver.url_override = Some(format!("ws://127.0.0.1:{port}/"));
    driver
}

/// The feeds' hosts are the approved ones (`*.gwtoolbox.com`, over TLS); a host
/// off the list is refused.
#[test]
fn the_feed_hosts_are_approved_and_others_are_refused() {
    for url in [
        KAMADAN_URL,
        ASCALON_URL,
        LFG_URL,
        PARTY_URL,
        SOCKET_URL,
        PURCHASE_URL,
        TTS_URL,
    ] {
        let parsed = eden_web::Url::parse(url).expect("parses");
        assert!(parsed.secure, "wss / https");
        assert!(Policy::approved().allows(&parsed.host), "{url}");
    }
    let other = eden_web::Url::parse("wss://feed.example.invalid").expect("parses");
    assert!(!Policy::approved().allows(&other.host));
}

/// The trade feed over loopback: on connect the driver asks for the latest; the answer
/// fills the log; a live message prints; switching the socket off drops it
/// at once and clears the log.
///
/// Fails when `Connected` is ignored (no query goes out), or when the feed is
/// kept once no longer wanted (the server sees no EOF).
#[test]
fn the_trade_driver_searches_relays_and_closes_over_loopback() {
    let (port, server) = ws_server(|stream, r| {
        let query = client_frame(r);
        let mut s = stream;
        let answer = br#"{"query":" ","num_results":1,"results":[{"s":"A","m":"WTS old","t":1700000000000}]}"#;
        s.write_all(&server_frame(0x1, answer)).expect("answer");
        let live = br#"{"s":"B","m":"WTS ecto","t":"1700000001000"}"#;
        s.write_all(&server_frame(0x1, live)).expect("live");
        let mut buf = [0u8; 64];
        let read = loop {
            match s.read(&mut buf) {
                // A close frame may come first; EOF is what counts.
                Ok(n) if n > 0 => {}
                other => break other.map_err(|e| e.kind()),
            }
        };
        (query.map_err(|e| e.kind()), read, Instant::now())
    });
    let mut driver = trade_driver(port);
    let prefs = TradePrefs {
        print_game_chat: true,
        ..TradePrefs::default()
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut out = Vec::new();
    while driver.state.messages.len() < 2 && Instant::now() < deadline {
        out.extend(driver.frame(prefs, true, Place::default()));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        driver.state.messages.len(),
        2,
        "the answer and the live message"
    );
    assert!(
        out.iter()
            .any(|o| matches!(o, TradeOutput::PrintLive(m) if m.sender == "B")),
        "{out:?}"
    );
    let off = Instant::now();
    assert!(
        driver.frame(prefs, false, Place::default()).is_empty(),
        "off: nothing"
    );
    assert!(
        driver.state.messages.is_empty(),
        "a deliberate close clears the log"
    );
    let (_, (query, read, at)) = server.join().expect("server");
    assert_eq!(
        query,
        Ok((0x1, br#"{"query":" "}"#.to_vec())),
        "the latest, on connect"
    );
    assert_eq!(read, Ok(0), "EOF: the socket was dropped");
    assert!(at.duration_since(off) < Duration::from_secs(1), "promptly");
}

/// Unwanted (GWToolbox's defaults), the trade feed opens no socket.
///
/// Fails when it connects whether wanted or not.
#[test]
fn unwanted_feeds_open_no_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let mut trade = trade_driver(port);
    for _ in 0..5 {
        assert!(
            trade
                .frame(TradePrefs::default(), false, Place::default())
                .is_empty(),
            "the trade feed is off"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(trade.socket.feed.is_none());
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "nothing dialled"
    );
}

/// An outpost with one listing.
fn outpost() -> Snapshot {
    Snapshot {
        district: District {
            map_id: 194,
            region: 2,
            language: 0,
            district: 1,
        },
        listings: vec![Advertisement {
            party_id: 7,
            party_size: 2,
            hero_count: 0,
            search_type: 0,
            hardmode: 0,
            district_number: 1,
            language: 0,
            primary: 1,
            secondary: 0,
            level: 20,
            message: String::new(),
            sender: "Lead".to_owned(),
        }],
        players: Vec::new(),
    }
}

/// Party Broadcast over loopback: active with a listing, the driver connects with its
/// headers (GWToolbox's key form, never the account id) and sends the whole
/// list; inactive, the socket drops at once.
///
/// Fails when `active` is ignored.
#[test]
fn the_party_broadcast_uploads_the_outpost_and_drops_when_inactive() {
    let (port, server) = ws_server(|stream, r| {
        let sent = client_frame(r).map_err(|e| e.kind());
        let mut s = stream;
        let mut buf = [0u8; 64];
        let read = loop {
            match s.read(&mut buf) {
                Ok(n) if n > 0 => {}
                other => break other.map_err(|e| e.kind()),
            }
        };
        (sent, read, Instant::now())
    });
    let t0 = Instant::now();
    let mut driver = PartyBroadcastDriver::with_client(loopback_client(), t0);
    driver.url_override = Some(format!("ws://127.0.0.1:{port}/"));
    let snap = outpost();
    driver.frame(t0 + Duration::from_millis(100), true, Some(&snap));
    assert!(!driver.connected(), "within the debounce nothing is sent");
    driver.frame(t0 + Duration::from_millis(300), true, Some(&snap));
    assert!(driver.connected());
    // Let the server read the list before switching off.
    std::thread::sleep(Duration::from_millis(300));
    let off = Instant::now();
    driver.frame(off, false, Some(&snap));
    assert!(!driver.connected());
    let (head, (sent, read, at)) = server.join().expect("server");
    assert!(
        head.contains(&format!("X-Api-Key: {}\r\n", api_key())),
        "{head}"
    );
    assert!(api_key().starts_with("gwtoolbox-"), "GWToolbox's key form");
    assert!(head.contains("X-Bot-Version: 101\r\n"));
    assert!(!head.contains("X-Account-Uuid"), "never the account id");
    assert_eq!(
        sent,
        Ok((
            0x1,
            br#"{"type":"client_parties","map_id":194,"district_region":2,"parties":[{"i":7,"t":0,"p":1,"s":"Lead","ps":2,"dn":1}]}"#
                .to_vec()
        ))
    );
    assert_eq!(read, Ok(0), "EOF: the socket was dropped");
    assert!(at.duration_since(off) < Duration::from_secs(1), "promptly");
}

/// Inactive (the switch off or out of an outpost), or with nothing to
/// broadcast, the driver dials nothing.
///
/// Fails when it polls while inactive.
#[test]
fn an_inactive_or_empty_broadcast_opens_no_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let t0 = Instant::now();
    let mut idle = PartyBroadcastDriver::with_client(loopback_client(), t0);
    idle.url_override = Some(format!("ws://127.0.0.1:{port}/"));
    let mut empty = PartyBroadcastDriver::with_client(loopback_client(), t0);
    empty.url_override = Some(format!("ws://127.0.0.1:{port}/"));
    let snap = outpost();
    let none = Snapshot::default();
    for i in 1..=20 {
        let now = t0 + Duration::from_millis(100 * i);
        idle.changed(now);
        idle.frame(now + Duration::from_secs(1), false, Some(&snap));
        empty.changed(now);
        empty.frame(now + Duration::from_secs(1), true, Some(&none));
    }
    std::thread::sleep(Duration::from_millis(50));
    assert!(!idle.connected() && !empty.connected());
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "nothing dialled"
    );
}

/// A market driver on loopback clients, pointed at `socket_port` /
/// `purchase_port`.
fn market_driver(socket_port: u16, purchase_port: u16) -> MarketDriver {
    let mut driver = MarketDriver::with_clients(loopback_client(), loopback_client());
    driver.urls_override = Some((
        format!("ws://127.0.0.1:{socket_port}/socket.io/?EIO=4&transport=websocket"),
        format!("http://127.0.0.1:{purchase_port}/api/shop/purchase/"),
    ));
    driver
}

/// One text frame from the client, as a string.
fn client_text(r: &mut impl Read) -> String {
    let (op, payload) = client_frame(r).expect("a client frame");
    assert_eq!(op, 0x1, "text");
    String::from_utf8(payload).expect("utf-8")
}

/// The Market feed over loopback: the Engine.IO handshake is answered with a CONNECT,
/// the namespace's acknowledgement brings `SocketStarted`, the listings and
/// the search made while offline, a server ping is answered, and the
/// listings event fills the state; unwanted, the socket drops at once.
///
/// Fails when the session's replies are not sent.
#[test]
fn the_market_driver_runs_a_socket_io_session_over_loopback() {
    let (port, server) = ws_server(|stream, r| {
        let mut s = stream;
        s.write_all(&server_frame(
            0x1,
            br#"0{"sid":"x","upgrades":[],"pingInterval":25000,"pingTimeout":20000}"#,
        ))
        .expect("open");
        let mut got = vec![client_text(r)];
        s.write_all(&server_frame(0x1, br#"40{"sid":"y"}"#))
            .expect("connect ack");
        for _ in 0..3 {
            got.push(client_text(r));
        }
        s.write_all(&server_frame(0x1, b"2")).expect("ping");
        got.push(client_text(r));
        s.write_all(&server_frame(
            0x1,
            br#"42["GetAvailableOrders",{"Ecto":{"sellWeek":3,"buyWeek":1}}]"#,
        ))
        .expect("event");
        let mut buf = [0u8; 64];
        let read = loop {
            match s.read(&mut buf) {
                Ok(n) if n > 0 => {}
                other => break other.map_err(|e| e.kind()),
            }
        };
        (got, read, Instant::now())
    });
    let mut driver = market_driver(port, 9);
    driver.state.search("Ecto");
    let prefs = MarketPrefs::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while driver.state.available.is_empty() && Instant::now() < deadline {
        driver.frame(Instant::now(), true, &prefs);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(driver.state.available.len(), 1, "the listings arrived");
    assert!(driver.state.is_ready());
    let off = Instant::now();
    driver.frame(off, false, &prefs);
    assert!(!driver.connected() && !driver.state.is_ready());
    let (head, (got, read, at)) = server.join().expect("server");
    assert!(
        head.starts_with("GET /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\n"),
        "{head}"
    );
    assert_eq!(
        got,
        [
            "40",
            r#"42["SocketStarted"]"#,
            r#"42["getAvailableOrders"]"#,
            r#"42["getItemOrders","Ecto"]"#,
            "3",
        ]
    );
    assert_eq!(read, Ok(0), "EOF: the socket was dropped");
    assert!(at.duration_since(off) < Duration::from_secs(1), "promptly");
}

/// My Shop opened: a `RefreshShop` is kept, and dropping the socket sends
/// `closeShop` with its uuid first (`Disconnect`), the socket kept for
/// the grace. Synthetic shop only.
///
/// Fails without the close before the socket drop.
#[test]
fn the_market_driver_closes_the_shop_before_it_drops() {
    let (port, server) = ws_server(|stream, r| {
        let mut s = stream;
        s.write_all(&server_frame(
            0x1,
            br#"0{"sid":"x","upgrades":[],"pingInterval":25000,"pingTimeout":20000}"#,
        ))
        .expect("open");
        let _ = client_text(r);
        s.write_all(&server_frame(0x1, br#"40{"sid":"y"}"#))
            .expect("connect ack");
        let _ = (client_text(r), client_text(r));
        s.write_all(&server_frame(
            0x1,
            br#"42["RefreshShop",{"uuid":"u-1","player":"P"}]"#,
        ))
        .expect("event");
        client_text(r)
    });
    let mut driver = market_driver(port, 9);
    driver.state.open_shop();
    let prefs = MarketPrefs::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !driver.state.shop().is_valid() && Instant::now() < deadline {
        driver.frame(Instant::now(), true, &prefs);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(driver.state.shop().is_valid(), "the shop arrived");
    let off = Instant::now();
    driver.frame(off, false, &prefs);
    assert!(driver.connected(), "kept for the queued close");
    std::thread::sleep(Duration::from_millis(100));
    driver.frame(off + Duration::from_millis(600), false, &prefs);
    assert!(!driver.connected(), "then dropped");
    let (_, last) = server.join().expect("server");
    assert_eq!(last, r#"42["closeShop","u-1"]"#);
}

/// An order of `Seller`'s.
fn seller_order() -> MarketItem {
    MarketItem {
        name: "Ecto".to_owned(),
        player: "Seller".to_owned(),
        description: String::new(),
        order_type: OrderType::Sell,
        quantity: 1,
        prices: vec![Price {
            currency: eden_client::web_feeds::market::Currency::Platinum,
            quantity: 1.0,
            price: 8.5,
        }],
        last_refresh: 1,
        weapon: None,
    }
}

/// Accepts one HTTP request on `listener` within 3 s: (head, body), after
/// answering 200 with an empty body.
fn accept_post(listener: &TcpListener) -> Option<(String, String)> {
    accept_post_reply(listener, b"")
}

/// The purchase report: after the click and the whisper, one `POST` of the
/// JSON body; with the gameplay switch off, no socket.
///
/// Fails when the report is never spawned.
#[test]
fn the_purchase_report_posts_after_the_click_and_the_whisper() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let mut driver = market_driver(9, port);
    let now = Instant::now();

    driver.state.contact(&seller_order(), now);
    let _ = driver.whisper_sent("Seller", now, false);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "the switch off: nothing dialled"
    );

    driver.state.contact(&seller_order(), now);
    let _ = driver.whisper_sent("Seller", now, true);
    let (head, body) = accept_post(&listener).expect("the report");
    assert!(
        head.starts_with("POST /api/shop/purchase/ HTTP/1.1\r\n"),
        "{head}"
    );
    assert!(
        head.contains("Content-Type: application/json\r\n"),
        "{head}"
    );
    assert_eq!(
        body,
        r#"{"name":"Ecto","orderType":0,"price":{"price":8.5,"quantity":1,"type":0}}"#
    );
}

/// A Norn's line.
fn voice_request() -> VoiceRequest {
    VoiceRequest {
        encoded: vec![0x8101, 0x1234],
        decoded: "Hi.".encode_utf16().collect(),
        npc_name: Vec::new(),
        language: 0,
        race: Race::Norn,
        gender: Gender::Male,
        player_gender: Gender::Female,
    }
}

/// [`voice_request`] for `provider` with `keys`, a female human's profile.
fn voice_job_for(
    provider: eden_client::web_feeds::tts::Provider,
    keys: &eden_client::web_feeds::tts::ProviderKeys,
) -> super::tts::VoiceJob {
    let request = voice_request();
    let profile =
        eden_client::web_feeds::tts::voice_profile(None, Race::Human, Gender::Female, Some(2));
    let post = request.provider_request(provider, keys, profile.as_ref());
    super::tts::VoiceJob { request, post }
}

/// [`voice_request`] to `tts.gwtoolbox.com` (the default provider).
fn voice_job() -> super::tts::VoiceJob {
    voice_job_for(
        eden_client::web_feeds::tts::Provider::GwDevHub,
        &eden_client::web_feeds::tts::ProviderKeys::default(),
    )
}

/// Waits up to 3 s for a voiced line.
fn wait_voiced(driver: &TtsDriver) -> Option<super::tts::Voiced> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(v) = driver.poll() {
            return Some(v);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// The TTS voice source over loopback: on, a line is posted as GWToolbox posts it, and the
/// MP3 comes back and is cached; the same line again comes from the cache
/// with no request; off, nothing is posted.
///
/// Fails when it speaks while the source is off.
#[test]
fn the_gwtoolbox_voice_posts_caches_and_stays_off_when_off() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let cache = std::env::temp_dir().join(format!("eden-tts-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let mut driver = TtsDriver::with_client(loopback_client(), Some(cache.clone()));
    driver.url_override = Some(format!("http://127.0.0.1:{port}/decode.mp3"));
    let job = voice_job();
    let request = &job.request;

    assert!(!driver.speak(&job), "off until the wiring turns it on");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "off: nothing dialled"
    );

    driver.set_enabled(true);
    assert!(driver.speak(&job));
    let server = std::thread::spawn(move || {
        let got = accept_post_reply(&listener, b"ID3-mp3");
        (got, listener)
    });
    let voiced = wait_voiced(&driver).expect("voiced");
    let (got, listener) = server.join().expect("server");
    let (head, body) = got.expect("the request");
    assert!(head.starts_with("POST /decode.mp3 HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("Accept: audio/mpeg\r\n"), "{head}");
    assert_eq!(body, request.body());
    assert_eq!(voiced.mp3, b"ID3-mp3");
    let cached = cache.join("en").join(request.cache_key());
    assert_eq!(
        std::fs::read(&cached).ok().as_deref(),
        Some(&b"ID3-mp3"[..]),
        "cached"
    );

    assert!(driver.speak(&job));
    assert_eq!(
        wait_voiced(&driver).map(|v| v.mp3),
        Some(b"ID3-mp3".to_vec()),
        "from the cache"
    );
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "a cache hit dials nothing"
    );
    let _ = std::fs::remove_dir_all(&cache);
}

/// Another provider's request goes out as GWToolbox's (its body and key
/// header) and its success line is its own; without a key nothing is
/// dialled and the voice log says why, then "Failed to generate voice data"
/// (loopback only).
///
/// Fails when the `GWDevHub` body is posted whatever the provider.
#[test]
fn a_keyed_provider_posts_its_own_request() {
    use eden_client::web_feeds::tts::{Provider, ProviderKeys};
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let mut driver = TtsDriver::with_client(loopback_client(), None);
    driver.url_override = Some(format!("http://127.0.0.1:{port}/v1/audio/speech"));
    driver.set_enabled(true);
    let keys = ProviderKeys {
        api_key: "K".to_owned(),
        user_id: String::new(),
    };
    let job = voice_job_for(Provider::OpenAi, &keys);
    assert!(driver.speak(&job));
    let (head, body) = accept_post_reply(&listener, b"ID3 open").expect("the post");
    assert!(
        head.starts_with("POST /v1/audio/speech HTTP/1.1\r\n"),
        "{head}"
    );
    assert!(head.contains("Authorization: Bearer K\r\n"), "{head}");
    assert_eq!(Ok(body), job.post.as_ref().map(|p| p.body.clone()));
    assert_eq!(
        wait_voiced(&driver).map(|v| v.mp3),
        Some(b"ID3 open".to_vec())
    );
    assert_eq!(
        driver.take_logs(),
        [(
            String::new(),
            "OpenAI voice generation successful, received 8 bytes".to_owned()
        )]
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while driver.busy() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let keyless = voice_job_for(Provider::OpenAi, &ProviderKeys::default());
    assert!(driver.speak(&keyless));
    let deadline = Instant::now() + Duration::from_secs(3);
    while driver.busy() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        driver.take_logs(),
        [
            (String::new(), "No API Key".to_owned()),
            (
                keyless.request.cache_key(),
                "Failed to generate voice data".to_owned()
            ),
        ]
    );
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "no key: nothing dialled"
    );
}

// A port free on 127.0.0.1 a moment ago.
fn free_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    l.local_addr().expect("addr").port()
}

/// Upgrades a std socket to a websocket on `127.0.0.1:port`.
fn upgrade_local(port: u16) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("timeout");
    (&stream)
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n")
        .expect("upgrade");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        (&stream).read_exact(&mut byte).expect("head");
        head.push(byte[0]);
    }
    assert!(
        head.starts_with(b"HTTP/1.1 101 "),
        "{}",
        String::from_utf8_lossy(&head)
    );
    stream
}

/// Off by default (nothing listens); on, a client on 127.0.0.1 gets the
/// run events in `LiveSplit` One's JSON; off again closes it at once.
///
/// Fails when it serves whatever the prefs.
#[test]
fn the_livesplit_server_runs_only_while_on() {
    let port = free_port();
    let mut driver = LiveSplitDriver::new(runtime().handle().clone());
    let off = LiveSplitPrefs {
        port,
        ..LiveSplitPrefs::default()
    };
    driver.frame(off);
    assert_eq!(driver.status(), Status::Stopped);
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "nothing listens while off"
    );

    let on = LiveSplitPrefs {
        enabled: true,
        ..off
    };
    driver.frame(on);
    assert_eq!(driver.status(), Status::Running(port));
    let mut client = upgrade_local(port);
    let deadline = Instant::now() + Duration::from_secs(3);
    while driver.send(TimerEvent::Split, on) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut h = [0u8; 2];
    client.read_exact(&mut h).expect("frame head");
    let mut text = vec![0u8; usize::from(h[1] & 0x7f)];
    client.read_exact(&mut text).expect("frame");
    assert_eq!(
        (h[0] & 0x0f, text.as_slice()),
        (0x1, &br#"{"command": "split"}"#[..])
    );

    let stopped = Instant::now();
    driver.frame(off);
    assert_eq!(driver.status(), Status::Stopped);
    let mut buf = [0u8; 8];
    assert_eq!(
        client.read(&mut buf).map_err(|e| e.kind()),
        Ok(0),
        "closed when off"
    );
    assert!(stopped.elapsed() < Duration::from_secs(1));
}

/// Off (the default, or a malformed key), nothing is asked; on, the
/// address is looked up once and the line filled; without a key of the
/// player's, GWToolbox's is sent.
///
/// Fails when it asks whatever the prefs.
#[test]
fn the_server_location_is_asked_only_while_on() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let mut driver = ServerLocationDriver::with_client(loopback_client());
    driver.base_override = Some(format!("http://127.0.0.1:{port}"));
    let ip = "192.0.2.7";
    let t0 = Instant::now();
    for prefs in [
        GeoPrefs::default(),
        GeoPrefs {
            enabled: false,
            api_key: "k1".to_owned(),
        },
        GeoPrefs {
            enabled: true,
            api_key: "bad&key".to_owned(),
        },
    ] {
        driver.frame(t0, &prefs, Some(ip));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "off: nothing dialled"
    );

    let on = GeoPrefs {
        enabled: true,
        api_key: "k1".to_owned(),
    };
    driver.frame(t0, &on, Some(ip));
    let (head, _) = accept_post_reply(&listener, br#"{"city":"Town","country_name":"Land"}"#)
        .expect("the lookup");
    assert!(
        head.starts_with("GET /ipgeo?apiKey=k1&ip=192.0.2.7 HTTP/1.1\r\n"),
        "{head}"
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while driver.line(ip).is_none() && Instant::now() < deadline {
        driver.frame(t0, &on, Some(ip));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(driver.line(ip).as_deref(), Some("Town, Land"));

    let gwtoolbox = GeoPrefs {
        enabled: true,
        api_key: String::new(),
    };
    driver.frame(t0, &gwtoolbox, Some("192.0.2.8"));
    let (head, _) = accept_post_reply(&listener, br#"{"city":"","country_name":"Elsewhere"}"#)
        .expect("the lookup");
    assert!(
        head.starts_with(
            "GET /ipgeo?apiKey=161f3834252a4ec6988e49bb75ccd902&ip=192.0.2.8 HTTP/1.1\r\n"
        ),
        "GWToolbox's key: {head}"
    );
}

/// The voice off, a line is not said (GWToolbox has no other voice); on,
/// it is posted, no other speaker's line stops, and the reply comes back as
/// the speaker's MP3 to play; while a line is in flight another is
/// dropped; a stop drops the line in flight (loopback only).
/// Fails when a `Say` while busy is posted or spoken.
#[test]
fn the_tts_voice_speaks_and_has_no_other_voice() {
    use super::host::{Voice, WebFeeds};
    use eden_client::npc_speech::SpeechOrder;
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let mut feeds = WebFeeds::default();
    feeds.install_tts_loopback(format!("http://127.0.0.1:{port}/decode.mp3"));
    let say = SpeechOrder::Say {
        agent: 9,
        text: "Hi.".to_owned(),
        volume: 80,
        positional: true,
    };
    assert_eq!(
        feeds.tts_frame(false, vec![(say.clone(), Some(voice_job()))]),
        [],
        "off: nothing said"
    );
    assert_eq!(
        feeds.tts_frame(true, vec![(say.clone(), Some(voice_job()))]),
        [],
        "on: posted, nothing stopped"
    );
    let (head, body) = accept_post_reply(&listener, b"ID3 voice").expect("the post");
    assert!(head.starts_with("POST /decode.mp3 HTTP/1.1\r\n"), "{head}");
    assert!(body.contains("\"speaker_race\":\"Norn\""), "{body}");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut played = Vec::new();
    while !played.iter().any(|v| matches!(v, Voice::Mp3 { .. })) && Instant::now() < deadline {
        played.extend(feeds.tts_frame(true, Vec::new()));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        played,
        [
            Voice::Log("GWDevHub voice generation successful, received 9 bytes".to_owned()),
            Voice::Mp3 {
                agent: 9,
                key: voice_request().cache_key(),
                mp3: b"ID3 voice".to_vec(),
                positional: true,
            }
        ]
    );
    // A line dropped by `GenerateVoice`'s checks is a log line, unless a
    // line is in flight (`generating_voice` first).
    let blocked = SpeechOrder::Blocked {
        agent: 9,
        bail: eden_client::npc_speech::Bail::Focus,
    };
    assert_eq!(
        feeds.tts_frame(false, vec![(blocked, None)]),
        [Voice::Log("Game not in focus".to_owned())]
    );
    // The task ends just after its reply.
    std::thread::sleep(Duration::from_millis(50));
    let _ = feeds.tts_frame(true, vec![(say, Some(voice_job()))]);
    let other = SpeechOrder::Say {
        agent: 10,
        text: "Ho.".to_owned(),
        volume: 80,
        positional: false,
    };
    assert_eq!(
        feeds.tts_frame(true, vec![(other, Some(voice_job()))]),
        [],
        "one line in flight: the next is dropped"
    );
    assert_eq!(
        feeds.tts_frame(true, vec![(SpeechOrder::Stop { agent: Some(9) }, None)]),
        [Voice::StopMp3(Some(9))],
        "a stop: no other voice speaks"
    );
}

/// Off, nothing is dialled; on, a shown hero's portrait is
/// fetched once from GWToolbox's path, handed back and cached; a later
/// session reads the cache without dialling (loopback only).
#[test]
fn hero_portraits_fetch_once_on_their_switch_and_cache() {
    use super::host::WebFeeds;
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let cache = std::env::temp_dir().join(format!("eden-portraits-{}-{port}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let mut feeds = WebFeeds::default();
    feeds.install_portraits_loopback(format!("http://127.0.0.1:{port}"), Some(cache.clone()));
    assert!(
        feeds.portraits_frame(false, &[25]).is_empty(),
        "off: no portraits"
    );
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "off: nothing dialled"
    );
    let _ = feeds.portraits_frame(true, &[25]);
    let (head, _) = accept_post_reply(&listener, b"\xFF\xD8\xFFJPEG25").expect("the fetch");
    assert!(
        head.starts_with(
            "GET /gwdevhub/GWToolboxpp/raw/master/resources/heros/hero_25.jpg HTTP/1.1\r\n"
        ),
        "{head}"
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got = Vec::new();
    while got.is_empty() && Instant::now() < deadline {
        got = feeds.portraits_frame(true, &[25]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(got, [(25, b"\xFF\xD8\xFFJPEG25".to_vec())]);
    let cached = eden_client::web_feeds::hero_portraits::cache_path(&cache, 25);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !cached.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read(&cached).ok().as_deref(),
        Some(&b"\xFF\xD8\xFFJPEG25"[..]),
        "cached"
    );
    // A later session: its own drivers.
    let mut later = WebFeeds::default();
    later.install_portraits_loopback(format!("http://127.0.0.1:{port}"), Some(cache.clone()));
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut again = Vec::new();
    while again.is_empty() && Instant::now() < deadline {
        again = later.portraits_frame(true, &[25]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        again,
        [(25, b"\xFF\xD8\xFFJPEG25".to_vec())],
        "from the cache"
    );
    assert_eq!(
        listener.accept().map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::WouldBlock),
        "the cache: nothing dialled"
    );
    let _ = std::fs::remove_dir_all(&cache);
}

/// Two sessions' drivers live side by side (the globals allowed
/// one): a voice installed in one is not the other's, whose `Say` is not
/// said (loopback only; nothing needs to answer).
#[test]
fn two_sessions_hold_their_own_web_feeds() {
    use super::host::{Voice, WebFeeds};
    use eden_client::npc_speech::SpeechOrder;
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let mut voiced = WebFeeds::default();
    voiced.install_tts_loopback(format!("http://127.0.0.1:{port}/decode.mp3"));
    let mut offline = WebFeeds::default();
    let say = SpeechOrder::Say {
        agent: 9,
        text: "Hi.".to_owned(),
        volume: 80,
        positional: false,
    };
    assert_eq!(
        voiced.tts_frame(true, vec![(say.clone(), Some(voice_job()))]),
        [],
        "the voiced session posts it"
    );
    let stop = SpeechOrder::Stop { agent: Some(9) };
    assert_eq!(
        offline.tts_frame(true, vec![(say, Some(voice_job())), (stop, None)]),
        [Voice::StopMp3(Some(9))],
        "the other session has no voice: nothing said"
    );
}
