//! The mock against a **scripted** client: a fixed list of retail's writes,
//! built from this crate's codec and keying, fed in order.
//!
//! The script is not a client and must not become one — the one auth engine
//! is `eden-client`'s `Session`, which runs
//! against this mock through the `mock-server` feature. What is tested here is
//! the mock itself: that it keys independently and agrees, that it answers
//! with the documented replies, and that it refuses every departure from
//! retail's order.
//!
//! **Every socket here is `127.0.0.1`.** No test names a real host.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use eden_core::Cursor;
use eden_network::transport::NetAddress;
use eden_network::transport::stream::{ByteStream, StreamRead};
use eden_network::transport::tcp::TcpTransport;

use super::{MockAuthServer, MockError, MockScript, SAMPLE_REGISTER_RESPONSE};
use crate::crypto::{DhParams, KeyExchange, PrivateExponent, SessionCiphers};
use crate::msg::ctoa::{
    AccountLoginPortal, CharacterDelete, CharacterSelect, RequestGameInstance, Unnamed1, Unnamed2,
};
use crate::msg::handshake::{
    ServerRawFrame, auth_connect_header, client_public_frame, decode_server_raw,
};
use crate::msg::{
    AtoC, AtoCError, ComputerName, CtoA, GameToken, Guid, MachineId, UserId, UserName,
};

const BUILD: u32 = 38_881;
const MOTD_CRC: u32 = 0x5EED_C0DE;

/// Retail's writes, scripted: the cipher state and the inbound plaintext,
/// nothing else.
struct Script {
    exchange: Option<KeyExchange>,
    ciphers: Option<SessionCiphers>,
    plain: Vec<u8>,
}

impl Script {
    fn new() -> Self {
        let params = DhParams::from_client_key_blob(&MockAuthServer::client_key_blob()).unwrap();
        Self {
            exchange: Some(KeyExchange::start(
                &params,
                &PrivateExponent::new([0x5A; 64]),
            )),
            ciphers: None,
            plain: Vec::new(),
        }
    }

    /// The two cleartext writes: the header, then `{0x00, 66, A}`.
    fn hello(&self) -> [Vec<u8>; 2] {
        let public = self
            .exchange
            .as_ref()
            .unwrap()
            .client_public()
            .as_le_bytes();
        [
            auth_connect_header(BUILD).to_vec(),
            client_public_frame(public).to_vec(),
        ]
    }

    fn key(&mut self, frame: &[u8]) {
        match decode_server_raw(&mut Cursor::new(frame)).unwrap() {
            ServerRawFrame::Key { mask, .. } => {
                let exchange = self.exchange.take().unwrap();
                self.ciphers = Some(exchange.accept_server_mask(&mask));
            }
            other @ ServerRawFrame::Refused { .. } => panic!("{other:?}"),
        }
    }

    /// One write: every message encoded with `0x8000`, enciphered together.
    fn write(&mut self, msgs: &[CtoA<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        for msg in msgs {
            msg.encode(true, &mut out).unwrap();
        }
        self.ciphers.as_mut().unwrap().encrypt_outbound(&mut out);
        out
    }

    /// Deciphers a read and returns each complete message's opcode and bytes.
    fn read(&mut self, bytes: &[u8]) -> Vec<(u16, Vec<u8>)> {
        let at = self.plain.len();
        self.plain.extend_from_slice(bytes);
        self.ciphers
            .as_mut()
            .unwrap()
            .decrypt_inbound(&mut self.plain[at..]);
        let mut out = Vec::new();
        loop {
            let mut cur = Cursor::new(&self.plain);
            match AtoC::decode(&mut cur) {
                Ok(msg) => {
                    let len = cur.position();
                    out.push((msg.opcode(), self.plain[..len].to_vec()));
                    self.plain.drain(..len);
                }
                Err(AtoCError::Cursor(_)) => return out,
                Err(e) => panic!("{e:?}"),
            }
        }
    }
}

fn names() -> (UserName, ComputerName, MachineId) {
    (
        UserName::new("synthetic-user".to_owned()),
        ComputerName::new("SYNTHETIC-PC".to_owned()),
        MachineId::new(Guid::new([0xCD; 16])),
    )
}

/// Connects, keys, and returns the script with the mock ready for the
/// preamble.
fn keyed(mock: &mut MockAuthServer) -> Script {
    let mut script = Script::new();
    for write in script.hello() {
        mock.feed(&write).unwrap();
    }
    let frame = mock.take_outbound();
    assert_eq!(frame.len(), 22, "{{code, 0x16, E[20]}}");
    script.key(&frame);
    script
}

fn preamble(script: &mut Script, language: Option<u32>) -> Vec<u8> {
    let (user, pc, machine) = names();
    let mut msgs = vec![
        CtoA::Unnamed1(Unnamed1 {
            user_name: &user,
            computer_name: &pc,
        }),
        CtoA::Unnamed2(Unnamed2 {
            build_id: BUILD,
            machine_id: &machine,
        }),
    ];
    if let Some(language) = language {
        msgs.push(CtoA::SetLanguage { language });
    }
    script.write(&msgs)
}

fn login_batch(script: &mut Script) -> Vec<u8> {
    let user = UserId::new(Guid::new([0x11; 16]));
    let token = GameToken::new(Guid::new([0x22; 16]));
    script.write(&[
        CtoA::Ping {
            timestamp: 0x0001_0001,
        },
        CtoA::MotdCrc { crc32: MOTD_CRC },
        CtoA::AccountLoginPortal(AccountLoginPortal {
            trans: 1,
            user_id: &user,
            game_token: &token,
            character_name: "",
        }),
    ])
}

/// The mock re-states the handshake framing from the protocol on purpose (so it
/// checks the client against it, not against itself); this pins the two copies
/// together. The literals here are the protocol's values, spelled out because
/// pinning them is the point.
#[test]
fn the_restated_framing_agrees_with_the_codec() {
    use super::{
        PEER_AUTH_MAGIC, PEER_CLIENT_PUBLIC_FRAME_LEN, PEER_HEADER_LEN, PEER_HEADER_TRAILER,
        PEER_PROGRAM_ID, PEER_RAW_CLIENT_PUBLIC, PEER_RAW_ERROR_CODE, PEER_RAW_ERROR_LEN,
        PEER_RAW_SERVER_KEY_LEN,
    };
    use crate::msg::handshake::{
        AUTH_CONNECT_HEADER_LEN, AUTH_CONNECT_MAGIC, AUTH_CONNECT_TRAILER, CLIENT_PUBLIC_FRAME_LEN,
        PROGRAM_ID, RAW_CLIENT_PUBLIC_CODE, RAW_ERROR_CODE, RAW_SERVER_KEY_LEN,
    };
    assert_eq!(
        (PEER_AUTH_MAGIC, AUTH_CONNECT_MAGIC),
        (0x000C_0400, 0x000C_0400)
    );
    assert_eq!((PEER_HEADER_LEN, AUTH_CONNECT_HEADER_LEN), (16, 16));
    assert_eq!((PEER_PROGRAM_ID, PROGRAM_ID), (1, 1));
    assert_eq!((PEER_HEADER_TRAILER, AUTH_CONNECT_TRAILER), (4, 4));
    assert_eq!((PEER_RAW_CLIENT_PUBLIC, RAW_CLIENT_PUBLIC_CODE), (0, 0));
    assert_eq!(
        (PEER_CLIENT_PUBLIC_FRAME_LEN, CLIENT_PUBLIC_FRAME_LEN),
        (66, 66)
    );
    assert_eq!((PEER_RAW_SERVER_KEY_LEN, RAW_SERVER_KEY_LEN), (0x16, 0x16));
    assert_eq!((PEER_RAW_ERROR_CODE, RAW_ERROR_CODE), (2, 2));
    assert_eq!(PEER_RAW_ERROR_LEN, 6);
}

#[test]
fn retails_order_is_accepted_and_answered() {
    let mut mock = MockAuthServer::new(MockScript::default());
    let mut script = keyed(&mut mock);

    // {1, 2} in one write -> the AtoC 1, byte for byte. That it decrypts at all
    // is the independent keying agreeing with crypto's.
    mock.feed(&preamble(&mut script, None)).unwrap();
    let replies = script.read(&mock.take_outbound());
    assert_eq!(replies, [(1, SAMPLE_REGISTER_RESPONSE.to_vec())]);

    // {0, 35, 56} in one write -> echo, then the roster.
    mock.feed(&login_batch(&mut script)).unwrap();
    let ops: Vec<u16> = script
        .read(&mock.take_outbound())
        .iter()
        .map(|(op, _)| *op)
        .collect();
    assert_eq!(ops, [0, 7, 7, 17, 20, 3]);
    let received: Vec<u16> = mock.received().iter().map(|m| m.opcode).collect();
    assert_eq!(received, [1, 2, 0, 35, 56]);
    assert_eq!(mock.received()[3].int(0), Some(MOTD_CRC));
    assert_eq!(mock.received()[4].text(4), Some("Portal"));

    // Past the login, any grouping: 14 alone, 53, select, play, delete.
    mock.feed(&script.write(&[CtoA::SetPlayerStatus { status: 1 }]))
        .unwrap();
    assert!(mock.take_outbound().is_empty(), "14 has no reply");
    mock.feed(&script.write(&[CtoA::ShopGetPromotionBits { trans: 2 }]))
        .unwrap();
    let ops: Vec<u16> = script
        .read(&mock.take_outbound())
        .iter()
        .map(|(op, _)| *op)
        .collect();
    assert_eq!(ops, [38, 3]);
    mock.feed(&script.write(&[CtoA::CharacterSelect(CharacterSelect {
        trans: 3,
        name: "Synthetic Alpha",
    })]))
    .unwrap();
    let ops: Vec<u16> = script
        .read(&mock.take_outbound())
        .iter()
        .map(|(op, _)| *op)
        .collect();
    assert_eq!(ops, [20, 17, 3], "the expected select order");
    mock.feed(&script.write(&[
        CtoA::SetPlayerStatus { status: 1 },
        CtoA::RequestGameInstance(RequestGameInstance {
            trans: 4,
            map_type: 0,
            map_id: 449,
            region: 0,
            territory: 0,
            language: 0,
        }),
    ]))
    .unwrap();
    let replies = script.read(&mock.take_outbound());
    assert_eq!(replies.len(), 1);
    match AtoC::decode(&mut Cursor::new(&replies[0].1)).unwrap() {
        AtoC::RedirectClientResponse(r) => {
            assert_eq!(r.trans, 4);
            assert_eq!(r.map_id, 449);
            assert_eq!(
                r.address.socket_addr().unwrap().to_string(),
                "203.0.113.7:6112"
            );
        }
        other => panic!("{other:?}"),
    }
    mock.feed(&script.write(&[CtoA::CharacterDelete(CharacterDelete {
        trans: 5,
        name: "Synthetic Beta",
    })]))
    .unwrap();
    let ops: Vec<u16> = script
        .read(&mock.take_outbound())
        .iter()
        .map(|(op, _)| *op)
        .collect();
    assert_eq!(ops, [3]);
}

#[test]
fn opcode_22_is_accepted_in_the_preamble() {
    let mut mock = MockAuthServer::new(MockScript::default());
    let mut script = keyed(&mut mock);
    mock.feed(&preamble(&mut script, Some(3))).unwrap();
    assert_eq!(mock.received()[2].opcode, 22);
    assert_eq!(mock.received()[2].int(0), Some(3));
}

/// Each departure from retail's send order is refused and names the batch retail sends.
/// These are the checks `Session`'s bytes are held to.
#[test]
fn departures_from_retails_order_are_refused() {
    let (user, pc, machine) = names();

    // Opcodes 1 and 2 as two writes.
    let mut mock = MockAuthServer::new(MockScript::default());
    let mut script = keyed(&mut mock);
    let one = script.write(&[CtoA::Unnamed1(Unnamed1 {
        user_name: &user,
        computer_name: &pc,
    })]);
    assert!(matches!(
        mock.feed(&one),
        Err(MockError::OutOfOrder { len: 1, .. })
    ));

    // The login in the preamble's write, before AtoC 1 (retail cannot).
    let mut mock = MockAuthServer::new(MockScript::default());
    let mut script = keyed(&mut mock);
    let token = GameToken::new(Guid::new([0x22; 16]));
    let id = UserId::new(Guid::new([0x11; 16]));
    let early = script.write(&[
        CtoA::Unnamed1(Unnamed1 {
            user_name: &user,
            computer_name: &pc,
        }),
        CtoA::Unnamed2(Unnamed2 {
            build_id: BUILD,
            machine_id: &machine,
        }),
        CtoA::AccountLoginPortal(AccountLoginPortal {
            trans: 1,
            user_id: &id,
            game_token: &token,
            character_name: "",
        }),
    ]);
    assert!(matches!(
        mock.feed(&early),
        Err(MockError::OutOfOrder {
            got: [1, 2, 56, 0],
            ..
        })
    ));

    // The login batch without its immediate ping.
    let mut mock = MockAuthServer::new(MockScript::default());
    let mut script = keyed(&mut mock);
    mock.feed(&preamble(&mut script, None)).unwrap();
    script.read(&mock.take_outbound());
    let no_ping = script.write(&[
        CtoA::MotdCrc { crc32: MOTD_CRC },
        CtoA::AccountLoginPortal(AccountLoginPortal {
            trans: 1,
            user_id: &id,
            game_token: &token,
            character_name: "",
        }),
    ]);
    assert!(matches!(
        mock.feed(&no_ping),
        Err(MockError::OutOfOrder { len: 2, .. })
    ));

    // 35 as its own write, then 56.
    let mut mock = MockAuthServer::new(MockScript::default());
    let mut script = keyed(&mut mock);
    mock.feed(&preamble(&mut script, None)).unwrap();
    script.read(&mock.take_outbound());
    let split = script.write(&[
        CtoA::Ping { timestamp: 1 },
        CtoA::MotdCrc { crc32: MOTD_CRC },
    ]);
    assert!(matches!(
        mock.feed(&split),
        Err(MockError::OutOfOrder { len: 2, .. })
    ));

    // Half a write is a split write too.
    let mut mock = MockAuthServer::new(MockScript::default());
    let mut script = keyed(&mut mock);
    let whole = preamble(&mut script, None);
    assert!(matches!(
        mock.feed(&whole[..whole.len() - 3]),
        Err(MockError::OutOfOrder { .. })
    ));
}

#[test]
fn with_strict_order_off_the_same_messages_are_accepted_split() {
    let mut mock = MockAuthServer::new(MockScript {
        strict_order: false,
        ..MockScript::default()
    });
    let mut script = keyed(&mut mock);
    let whole = preamble(&mut script, None);
    for byte in &whole {
        mock.feed(std::slice::from_ref(byte)).unwrap();
    }
    let ops: Vec<u16> = mock.received().iter().map(|m| m.opcode).collect();
    assert_eq!(ops, [1, 2]);
}

#[test]
fn an_opcode_without_the_provenance_bit_is_refused() {
    let mut mock = MockAuthServer::new(MockScript::default());
    let mut script = keyed(&mut mock);
    let mut bare = Vec::new();
    CtoA::SetPlayerStatus { status: 1 }
        .encode(false, &mut bare)
        .unwrap();
    script.ciphers.as_mut().unwrap().encrypt_outbound(&mut bare);
    assert_eq!(
        mock.feed(&bare),
        Err(MockError::MissingProvenance { opcode: 14 })
    );
}

#[test]
fn the_mock_can_refuse_the_handshake_and_rejects_a_bad_header() {
    let mut mock = MockAuthServer::new(MockScript {
        refuse_handshake: Some(0x3A),
        ..MockScript::default()
    });
    let script = Script::new();
    for write in script.hello() {
        mock.feed(&write).unwrap();
    }
    assert_eq!(
        decode_server_raw(&mut Cursor::new(&mock.take_outbound())),
        Ok(ServerRawFrame::Refused { reason: 0x3A })
    );

    let mut mock = MockAuthServer::new(MockScript::default());
    let mut header = auth_connect_header(BUILD);
    header[0] ^= 0xFF;
    assert_eq!(mock.feed(&header), Err(MockError::BadHeader));
}

/// No test region in this crate that drives a transport names a real
/// host of the game's servers. This crate links the non-test build of `eden-network`, so
/// that crate's test fence does not reach here; this scan is the guard. The
/// needles are split so this source does not match them.
#[test]
fn no_connecting_test_names_a_real_host() {
    let drivers = [
        concat!("Tcp", "Transport"),
        concat!("Byte", "Stream"),
        concat!(".con", "nect("),
    ];
    let hosts = [
        concat!("arenanetworks", ".com"),
        concat!("ncplatform", ".net"),
        concat!("arena", ".net"),
        concat!("guildwars", ".com"),
    ];
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    let mut offenders = Vec::new();
    let mut scanned = 0usize;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("src is readable") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("utf-8 source");
            let module_start = text.match_indices("#[cfg(test)]").find_map(|(at, m)| {
                text[at + m.len()..]
                    .trim_start()
                    .starts_with("mod ")
                    .then_some(at)
            });
            let tests = if path.file_name().is_some_and(|n| n == "tests.rs") {
                text.as_str()
            } else {
                match module_start {
                    Some(at) => &text[at..],
                    None => continue,
                }
            };
            scanned += 1;
            if !drivers.iter().any(|d| tests.contains(d)) {
                continue;
            }
            for (n, line) in tests.lines().enumerate() {
                let lower = line.to_ascii_lowercase();
                if hosts.iter().any(|h| lower.contains(h)) {
                    offenders.push(format!("{}: test line {n}: {line}", path.display()));
                }
            }
        }
    }
    assert!(scanned > 5, "the scan found only {scanned} test regions");
    assert!(offenders.is_empty(), "{offenders:#?}");
}

// --- the same order through the real transport, loopback only --------------

/// The mock behind a real socket on 127.0.0.1: each read is fed as it comes.
fn serve_once(listener: TcpListener, script: MockScript) -> JoinHandle<MockAuthServer> {
    std::thread::spawn(move || {
        let mut mock = MockAuthServer::new(script);
        let (mut sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut buf = [0u8; 4096];
        loop {
            match sock.read(&mut buf) {
                Ok(0) => return mock,
                Ok(n) => {
                    if mock.feed(&buf[..n]).is_err() {
                        return mock;
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return mock,
            }
            let reply = mock.take_outbound();
            if !reply.is_empty() && sock.write_all(&reply).is_err() {
                return mock;
            }
        }
    })
}

fn receive_until(stream: &ByteStream, want: usize) -> Vec<u8> {
    let mut got = Vec::new();
    while got.len() < want {
        match stream.receive(Duration::from_secs(10)) {
            StreamRead::Bytes(b) => got.extend(b),
            other => panic!("{other:?} after {} bytes", got.len()),
        }
    }
    got
}

/// Retail's first three batches through `TcpTransport` + `ByteStream` to the
/// mock over 127.0.0.1. `strict_order` is off because TCP may merge or split
/// a write at the reader; the order is checked from `received()` instead.
#[test]
fn retails_order_over_loopback_tcp_through_bytestream() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = serve_once(
        listener,
        MockScript {
            strict_order: false,
            ..MockScript::default()
        },
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let transport = Arc::new(
        runtime
            .block_on(async { TcpTransport::on_current_runtime() })
            .unwrap(),
    );
    let mut stream = ByteStream::new(transport);
    stream
        .connect(NetAddress::new("127.0.0.1".to_owned(), port))
        .unwrap();

    let mut script = Script::new();
    for write in script.hello() {
        stream.send(&write).unwrap();
    }
    let frame = receive_until(&stream, 22);
    script.key(&frame[..22]);
    stream.send(&preamble(&mut script, None)).unwrap();
    stream.set_nagling(false);
    let register = script.read(&receive_until(&stream, 10));
    assert_eq!(register, [(1, SAMPLE_REGISTER_RESPONSE.to_vec())]);
    stream.send(&login_batch(&mut script)).unwrap();
    let mut ops = Vec::new();
    while !ops.contains(&3) {
        match stream.receive(Duration::from_secs(10)) {
            StreamRead::Bytes(b) => ops.extend(script.read(&b).into_iter().map(|(op, _)| op)),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(ops, [0, 7, 7, 17, 20, 3]);
    stream.disconnect();
    let mock = server.join().unwrap();
    let received: Vec<u16> = mock.received().iter().map(|m| m.opcode).collect();
    assert_eq!(received, [1, 2, 0, 35, 56]);
    drop(runtime);
}
