use std::io::Write;
use std::time::{Duration, Instant};

use eden_web::{Limits, Policy, WebClient};

use super::super::loopback::runtime;
use super::super::tests::{client_frame, server_frame, ws_server};
use super::*;

/// A driver whose invite POST reaches no host (nothing granted).
fn driver(port: u16) -> Ts5Driver {
    driver_within(port, Limits::default())
}

fn driver_within(port: u16, limits: Limits) -> Ts5Driver {
    let client = WebClient::new(
        runtime().handle().clone(),
        Policy::approved(),
        limits,
        super::super::USER_AGENT,
    );
    let mut d = Ts5Driver::with_client(client);
    d.set_port(port);
    d
}

fn until(d: &mut Ts5Driver, done: impl Fn(&[Ts5Event]) -> bool) -> Vec<Ts5Event> {
    let start = Instant::now();
    let mut all = Vec::new();
    while start.elapsed() < Duration::from_secs(10) {
        all.extend(d.frame());
        if done(&all) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    all
}

/// The player's connect: the upgrade to `localhost:<port>`, "Teamspeak 5
/// connected", the handshake with the key, then each message handed back;
/// the server's close ends it. Fails when the handshake is not sent.
#[test]
fn connect_sends_the_handshake_and_hands_back_messages() {
    let (port, server) = ws_server(|stream, r| {
        let (op, hello) = client_frame(r).expect("the handshake");
        let mut s = stream;
        s.write_all(&server_frame(1, b"{\"type\":\"auth\",\"payload\":{}}"))
            .expect("a message");
        s.write_all(&server_frame(8, &[0x03, 0xe8])).expect("close");
        (op, String::from_utf8(hello).expect("text"))
    });
    let mut d = driver(port);
    d.set_enabled(true);
    d.connect(true, "k1");
    assert_eq!(d.status(), TsStatus::Connecting);
    let events = until(&mut d, |e| e.contains(&Ts5Event::Closed));
    assert_eq!(
        events,
        [
            Ts5Event::Ts(TsEvent::Line(EdenText::Ts5Connected)),
            Ts5Event::Open,
            Ts5Event::Message("{\"type\":\"auth\",\"payload\":{}}".to_owned()),
            Ts5Event::Closed,
        ]
    );
    assert_eq!(d.status(), TsStatus::Disconnected);
    let (head, (op, hello)) = server.join().expect("the server");
    assert!(head.contains(&format!("Host: localhost:{port}")), "{head}");
    assert_eq!(op, 1);
    assert_eq!(hello, handshake("k1"));
}

/// Off connects nothing; nothing listening is the failure line.
#[test]
fn off_or_nothing_listening() {
    // Windows takes seconds to report a refused port.
    let limits = Limits {
        connect: Duration::from_millis(300),
        ..Limits::default()
    };
    let mut d = driver_within(1, limits);
    d.connect(true, "");
    assert_eq!(d.status(), TsStatus::Disconnected);
    d.set_enabled(true);
    d.connect(true, "");
    let events = until(&mut d, |e| e.contains(&Ts5Event::Closed));
    assert_eq!(
        events,
        [
            Ts5Event::Ts(TsEvent::Line(EdenText::Ts5ConnectFailed)),
            Ts5Event::Closed
        ]
    );
}
