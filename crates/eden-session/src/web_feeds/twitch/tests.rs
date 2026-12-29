use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use eden_web::{Limits, Policy, WebClient};

use super::super::loopback::runtime;
use super::*;

const SHOW: Show = Show {
    messages: true,
    join: true,
    leave: true,
};

/// A driver on the plain loopback transport, its chat server at `port`.
fn driver(port: u16) -> TwitchDriver {
    let client = WebClient::new(
        runtime().handle().clone(),
        Policy::approved().grant("127.0.0.1"),
        Limits::default(),
        super::super::USER_AGENT,
    )
    .plain_for_tests();
    let mut d = TwitchDriver::with_client(client);
    d.set_server("127.0.0.1", port);
    d
}

fn until(d: &mut TwitchDriver, done: impl Fn(&[TwEvent]) -> bool) -> Vec<TwEvent> {
    let start = Instant::now();
    let mut all = Vec::new();
    while start.elapsed() < Duration::from_secs(10) {
        all.extend(d.frame(Instant::now()));
        if done(&all) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    all
}

/// The login, the end of the MOTD answered with the join, the channel's
/// lines in chat, a whisper to "Twitch" sent to the channel and echoed.
/// Fails when the login is not sent first.
#[test]
fn connects_joins_and_relays() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut r = BufReader::new(&stream);
        let mut got = Vec::new();
        // The pings are `IRC::ping`'s, at their own time: skipped.
        let mut read = |got: &mut Vec<String>| loop {
            let mut line = String::new();
            r.read_line(&mut line).expect("a line");
            if line.trim_end() != "PING" {
                got.push(line.trim_end().to_owned());
                break;
            }
        };
        for _ in 0..3 {
            read(&mut got);
        }
        (&stream)
            .write_all(b":tmi.twitch.tv 376 me :>\r\n")
            .expect("motd");
        read(&mut got);
        read(&mut got);
        (&stream)
            .write_all(b":me!me@me.tmi.twitch.tv JOIN #chan\r\n:a!a@a PRIVMSG #chan :hello\r\n")
            .expect("lines");
        loop {
            read(&mut got);
            if got.last().is_some_and(|l| l.starts_with("PRIVMSG")) {
                break;
            }
        }
        got
    });
    let mut d = driver(port);
    d.set_enabled(true);
    d.set_settings(SHOW, "tok", "", "Chan");
    d.request_connect();
    let events = until(&mut d, |e| e.len() >= 2);
    assert_eq!(
        events,
        [
            TwEvent::Notice(
                EdenText::TwitchConnectedTo,
                ["chan".to_owned(), "me".to_owned()]
            ),
            TwEvent::Chat("a @ Twitch".to_owned(), "hello".to_owned()),
        ]
    );
    assert_eq!(d.whisper("Someone", "x"), (false, Vec::new()));
    let (ours, echo) = d.whisper("Twitch", "hi all");
    assert!(ours);
    assert_eq!(
        echo,
        [TwEvent::Chat("me @ Twitch".to_owned(), "hi all".to_owned())]
    );
    let got = server.join().expect("the server");
    assert_eq!(
        got.get(..5).expect("five lines"),
        [
            "PASS oauth:tok",
            "USER unused",
            "NICK unused",
            "JOIN #chan",
            "CAP REQ :twitch.tv/membership twitch.tv/commands"
        ]
    );
    assert_eq!(
        got.last().map(String::as_str),
        Some("PRIVMSG #chan :hi all")
    );
}

/// The page to open carries the sign-in's code. **Fails if** `Debug` prints
/// its address.
#[test]
fn debug_never_prints_the_sign_in_page() {
    let page = "https://www.twitch.tv/activate?public=true&device-code=ABCD";
    let shown = format!("{:?}", TwEvent::Open(page.to_owned()));
    assert_eq!(shown, "Open(..)");
}

/// Off, or the placeholder token: nothing connects.
#[test]
fn off_or_no_token_connects_nothing() {
    let mut d = driver(1);
    d.set_settings(SHOW, "tok", "", "");
    d.request_connect();
    d.frame(Instant::now());
    assert!(!d.connected());
    d.set_enabled(true);
    d.set_settings(
        SHOW,
        eden_client::web_feeds::twitch::TOKEN_PLACEHOLDER,
        "",
        "",
    );
    d.request_connect();
    d.frame(Instant::now());
    assert!(!d.connected());
}
