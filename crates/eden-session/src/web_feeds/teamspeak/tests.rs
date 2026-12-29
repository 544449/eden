use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use eden_web::{Limits, Policy, WebClient};

use super::super::loopback::runtime;
use super::*;

/// A `ClientQuery` on 127.0.0.1: the welcome, then each request's answer
/// (its content chunk, a pause, the error line), as `answer` says; the
/// requests read.
fn fake_client_query(
    answer: fn(&str) -> &'static str,
) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("a client");
        s.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        s.write_all(b"TS3 Client").expect("welcome");
        let mut seen = Vec::new();
        let mut buf = [0u8; 512];
        while let Ok(n) = s.read(&mut buf) {
            if n == 0 {
                break;
            }
            let request = String::from_utf8_lossy(&buf[..n]).into_owned();
            let content = answer(request.trim_end());
            seen.push(request);
            if !content.is_empty() {
                s.write_all(content.as_bytes()).expect("content");
                std::thread::sleep(Duration::from_millis(50));
            }
            s.write_all(b"error id=0 msg=ok\n\r").expect("error line");
        }
        seen
    });
    (port, server)
}

fn answer(request: &str) -> &'static str {
    match request {
        // ClientQuery's "\n\r" line ends.
        "serverconnectinfo" => "ip=ts.example port=9987\n\r",
        "whoami" => "clid=5 cid=12\n\r",
        "servervariable virtualserver_name" => "virtualserver_name=Our\\sServer\n\r",
        "clientlist" => "clid=5 cid=12|clid=6 cid=12\n\r",
        _ => "",
    }
}

/// A driver whose invite POST reaches no host (nothing granted).
fn driver(port: u16) -> TeamspeakDriver {
    let client = WebClient::new(
        runtime().handle().clone(),
        Policy::approved(),
        Limits::default(),
        super::super::USER_AGENT,
    );
    let mut d = TeamspeakDriver::with_client(client);
    d.port = port;
    d
}

fn until(d: &mut TeamspeakDriver, done: impl Fn(&[TsEvent]) -> bool) -> Vec<TsEvent> {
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

/// Connect as the player's: the welcome, `auth apikey=…`, "Teamspeak 3
/// connected", the server read; `/ts`: its two party lines, then the
/// invite (refused here: no host granted) as "(1)". Fails when the auth request
/// is dropped.
#[test]
fn connect_reads_the_server_and_ts_sends_its_lines() {
    let (port, server) = fake_client_query(answer);
    let mut d = driver(port);
    d.set_enabled(true);
    d.set_key("K-1");
    d.connect(true);
    let events = until(&mut d, |e| {
        e.iter().any(|e| matches!(e, TsEvent::Server(Some(_))))
    });
    assert!(
        events.contains(&TsEvent::Line(EdenText::Ts3Connected)),
        "{events:?}"
    );
    let server_read = Server {
        client_id: "5".to_owned(),
        channel_id: "12".to_owned(),
        name: "Our Server".to_owned(),
        host: "ts.example".to_owned(),
        port: "9987".to_owned(),
        users: 2,
    };
    assert!(
        events.contains(&TsEvent::Server(Some(server_read))),
        "{events:?}"
    );
    assert_eq!(d.status(), TsStatus::Connected);
    d.command();
    let events = until(&mut d, |e| {
        e.iter().any(|e| matches!(e, TsEvent::InviteFailed(_)))
    });
    let party: Vec<&TsEvent> = events
        .iter()
        .filter(|e| matches!(e, TsEvent::Party(_)))
        .collect();
    assert_eq!(
        party,
        [
            &TsEvent::Party("Our Server (2 users)".to_owned()),
            &TsEvent::Party(
                "TS3: [https://invite.teamspeak.com/ts.example/?port=9987;xx]".to_owned()
            ),
        ]
    );
    assert!(events.contains(&TsEvent::InviteFailed(1)));
    d.set_enabled(false);
    let seen = server.join().expect("the server");
    assert_eq!(
        seen.first().map(String::as_str),
        Some("auth apikey=K-1\r\n")
    );
    assert!(seen.iter().any(|r| r == "serverconnectinfo\r\n"));
}

/// Off: `/ts` answers "isn't connected" and opens nothing; a player's
/// connect with no key says so.
#[test]
fn off_or_keyless_says_why() {
    let mut d = driver(1);
    d.command();
    assert_eq!(d.frame(), [TsEvent::Line(EdenText::Ts3NotConnected)]);
    d.set_enabled(true);
    d.connect(true);
    let events = until(&mut d, |e| {
        e.contains(&TsEvent::Line(EdenText::Ts3NoApiKey))
    });
    assert!(
        events.contains(&TsEvent::Line(EdenText::Ts3NoApiKey)),
        "{events:?}"
    );
    assert_eq!(d.status(), TsStatus::Disconnected);
}
