use std::sync::Mutex as StdMutex;

use eden_account::crypto::{DhParams, KeyExchange, PrivateExponent, SessionCiphers};
use eden_network::game::ctos::{CTOS_PING_REPLY, CTOS_VIEW_RESUMED, CTOS_VIEW_STALLED};
use eden_network::game::session::{
    CTOS_ACK_AGGREGATE, CTOS_READY_TO_PLAY, CTOS_REQUEST_LANGUAGE, STOC_LOAD_MAP, STOC_MAP_DATA,
    STOC_START_LOCATION,
};
use eden_network::game::{Descriptor, FieldKind, PROVENANCE_MASK, RECV_TABLE};
use eden_network::transport::{BoxFuture, NetAddress};

use super::*;

// --- fixtures ----------------------------------------------------------

/// A well-formed key blob: version 1, `g = 4`, an odd modulus and a server
/// public below it.
///
/// **Synthetic, and it exercises the driver rather than the crypto.**
/// `DhParams::new`'s four predicates are oddness, `N >= 3`, `2 <= g < N`
/// and `0 < B < N` — no primality — so these values are legal parameters
/// and `mod_exp` is well defined over them. `eden-account` owns the
/// crypto's own tests against the real constants; nothing here re-tests
/// them, and no real key blob is in this repository.
fn key_blob() -> [u8; CLIENT_KEY_BLOB_LEN] {
    let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
    blob[0..4].copy_from_slice(&1u32.to_le_bytes());
    blob[4..8].copy_from_slice(&4u32.to_le_bytes());
    // N: odd and large.
    blob[8..72].copy_from_slice(&[0xFFu8; 64]);
    // B: non-zero and below N.
    blob[72..136].copy_from_slice(&[0x02u8; 64]);
    blob
}

/// A fixed exponent, so the whole exchange is reproducible.
fn exponent() -> PrivateExponent {
    PrivateExponent::new([0x11; 64])
}

fn header() -> GameConnectHeader {
    GameConnectHeader {
        build_id: eden_network::game::build::BUILD_38833,
        world_id: 3,
        map_id: 449,
        player_hash: 0x1234_5678,
        account_uuid: [0xA1; 16],
        character_uuid: [0xB2; 16],
        unknown0: 0,
        unknown1: 0,
    }
}

fn config() -> LinkConfig {
    LinkConfig {
        header: header(),
        key_blob: key_blob(),
        exponent: exponent(),
        language: 3,
    }
}

/// The 20 masked bytes the server sends in its key frame.
const MASK: [u8; 20] = [0x77; 20];

fn key_frame() -> Vec<u8> {
    let mut frame = vec![0x00, 0x16];
    frame.extend_from_slice(&MASK);
    frame
}

/// The server's side of the cipher, derived exactly as the client derives
/// its own.
///
/// **RC4 is an XOR stream, and the two contexts start from the same keyed
/// state** (`SessionCiphers`: *"both start from the same freshly-keyed
/// state and diverge only as each direction consumes keystream"*). So a
/// mirror built from the same parameters and the same mask tracks the
/// client's contexts exactly, and applying the *same* direction's
/// operation twice is the identity: `recv` here undoes `recv` there.
///
/// This is what lets the test be a real end-to-end exercise of the cipher
/// rather than a mock around it — the bytes on the fake wire are genuinely
/// enciphered, and a driver that decrypted twice or out of order would
/// produce garbage the decoder rejects.
struct Mirror {
    ciphers: SessionCiphers,
}

impl Mirror {
    fn new() -> Self {
        let params = DhParams::from_client_key_blob(&key_blob()).expect("a legal blob");
        let exchange = KeyExchange::start(&params, &exponent());
        Self {
            ciphers: exchange.accept_server_mask(&MASK),
        }
    }

    /// Server → client: enciphers with the context the client will decrypt
    /// with.
    fn encipher_to_client(&mut self, plain: &[u8]) -> Vec<u8> {
        let mut out = plain.to_vec();
        self.ciphers.decrypt_inbound(&mut out);
        out
    }

    /// Client → server: recovers the plaintext of something the client
    /// enciphered.
    fn decipher_from_client(&mut self, cipher: &[u8]) -> Vec<u8> {
        let mut out = cipher.to_vec();
        self.ciphers.encrypt_outbound(&mut out);
        out
    }
}

// --- the transport double ---------------------------------------------

/// A transport that records what the link wrote and lets a test push bytes
/// back.
///
/// `transport/mod.rs` designs the trait for exactly this — *"for a
/// `FileTransport` implemented **outside this crate** — a test double"* —
/// and `eden-store`'s `DeadTransport` is the precedent. **No test in this
/// file opens a socket**, a requirement rather than a preference.
#[derive(Debug, Default)]
struct FakeServer {
    state: StdMutex<FakeState>,
}

#[derive(Default)]
struct FakeState {
    sent: Vec<Vec<u8>>,
    sink: Option<Arc<dyn SocketNotifySink>>,
    disconnects: u32,
    nagling_calls: u32,
    /// Every send fails from now on: the peer's socket is gone.
    refuse: bool,
}

/// Hand-written because `dyn SocketNotifySink` is not `Debug` -- the trait
/// is `Send + Sync` and nothing more, deliberately.
impl core::fmt::Debug for FakeState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FakeState")
            .field("writes", &self.sent.len())
            .field("disconnects", &self.disconnects)
            .field("nagling_calls", &self.nagling_calls)
            .finish_non_exhaustive()
    }
}

impl FakeServer {
    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Announces the connection the way `TcpTransport` does — **through
    /// the sink, from inside `connect`, before returning** — which is how
    /// the link learns its `ConnectionId`.
    fn announce(&self, notify: &Arc<dyn SocketNotifySink>) -> ConnectionId {
        let conn = ConnectionId::new(1);
        self.lock().sink = Some(Arc::clone(notify));
        notify.on_notify(conn, SocketNotify::Connected);
        conn
    }

    /// Delivers a run of bytes, exactly as one socket read would.
    fn deliver(&self, bytes: &[u8]) {
        let sink = self.lock().sink.clone();
        if let Some(sink) = sink {
            sink.on_notify(ConnectionId::new(1), SocketNotify::DataAvailable(bytes));
        }
    }

    /// Everything the link wrote, concatenated.
    fn written(&self) -> Vec<u8> {
        self.lock().sent.concat()
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.lock().sent.clone()
    }
}

impl FileTransport for FakeServer {
    fn connect(
        &self,
        _addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>> {
        let conn = self.announce(&notify);
        Box::pin(async move { Ok(conn) })
    }

    fn send(&self, conn: ConnectionId, bytes: &[u8]) -> Result<(), NetworkError> {
        let mut state = self.lock();
        if state.refuse {
            return Err(NetworkError::NotConnected { id: conn.get() });
        }
        state.sent.push(bytes.to_vec());
        Ok(())
    }

    fn disconnect(&self, _conn: ConnectionId) {
        // ONE lock. `self.lock().x = self.lock().x + 1` self-deadlocks on a
        // non-reentrant `std::sync::Mutex`.
        let mut state = self.lock();
        state.disconnects = state.disconnects.saturating_add(1);
    }

    fn set_nagling(&self, _conn: ConnectionId, _on: bool) {
        let mut state = self.lock();
        state.nagling_calls = state.nagling_calls.saturating_add(1);
    }
}

/// A transport whose `send` always fails.
#[derive(Default)]
struct DeafTransport {
    sink: StdMutex<Option<Arc<dyn SocketNotifySink>>>,
}

impl core::fmt::Debug for DeafTransport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DeafTransport")
    }
}

impl FileTransport for DeafTransport {
    fn connect(
        &self,
        _addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>> {
        let conn = ConnectionId::new(9);
        *self
            .sink
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&notify));
        notify.on_notify(conn, SocketNotify::Connected);
        Box::pin(async move { Ok(conn) })
    }

    fn send(&self, conn: ConnectionId, _bytes: &[u8]) -> Result<(), NetworkError> {
        Err(NetworkError::NotConnected { id: conn.get() })
    }

    fn disconnect(&self, _conn: ConnectionId) {}
    fn set_nagling(&self, _conn: ConnectionId, _on: bool) {}
}

// --- wire fixtures, built from the table the decoder reads -------------

/// The fewest wire bytes a descriptor list can consume, all zero.
///
/// Derived from `RECV_TABLE` rather than hand-written, so a fixture cannot
/// drift from the row the decoder actually uses.
fn zeros_for(fields: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    for &raw in fields {
        let descriptor = Descriptor::new(raw);
        let param = usize::try_from(descriptor.param()).unwrap_or(0);
        let bytes = match descriptor.kind() {
            Some(FieldKind::Dword | FieldKind::Vec1) => 4,
            Some(FieldKind::Vec2) => 8,
            Some(FieldKind::Vec3) => 12,
            Some(FieldKind::Int | FieldKind::Blob) => param,
            Some(FieldKind::ArrayHeader | FieldKind::WStr) => 2,
            Some(FieldKind::Repeat) => 1,
            Some(FieldKind::ArrayData) | None => 0,
            Some(other) => panic!("no wire footprint for {other:?}"),
        };
        out.extend(std::iter::repeat_n(0u8, bytes));
    }
    out
}

fn message(opcode: u16) -> Vec<u8> {
    let mut wire = opcode.to_le_bytes().to_vec();
    if let Some(row) = RECV_TABLE.get(usize::from(opcode)) {
        wire.extend_from_slice(&zeros_for(row.fields()));
    }
    wire
}

/// `380 ChapterMask, 390 ConfigEnd, 381 Character, 409 MapData`.
fn opening_set() -> Vec<u8> {
    [
        message(380),
        message(390),
        message(381),
        message(STOC_MAP_DATA),
    ]
    .concat()
}

fn load_map(map_file_id: u32, x: f32, y: f32, plane: u16) -> Vec<u8> {
    let mut wire = STOC_LOAD_MAP.to_le_bytes().to_vec();
    wire.extend_from_slice(&map_file_id.to_le_bytes());
    wire.extend_from_slice(&x.to_le_bytes());
    wire.extend_from_slice(&y.to_le_bytes());
    wire.extend_from_slice(&plane.to_le_bytes());
    wire.push(0);
    wire.push(0);
    wire.extend_from_slice(&[0u8; 8]);
    wire
}

/// A link attached to a fake server, keyed and ready for `StoC` traffic.
fn keyed() -> (GameLink, Arc<FakeServer>, Mirror) {
    let server = Arc::new(FakeServer::default());
    let cloned = Arc::clone(&server);
    let transport: Arc<dyn FileTransport> = cloned;
    let link = GameLink::new(transport, config()).expect("a legal blob");
    server.announce(&link.sink());
    server.deliver(&key_frame());
    (link, server, Mirror::new())
}

// --- tests -------------------------------------------------------------

/// Catches the whole driver contract in one pass: the connect header or the DH
/// frame going out enciphered, the ciphers being keyed from the wrong value, an
/// inbound run decrypted twice or out of order, an outbound message not
/// enciphered, and the phase machine not being pumped to the map load.
///
/// **This is the crate's reason for existing, exercised end to end with no
/// server**: real RC4 in both directions, the real decoder, the real
/// session, and a transport double.
///
/// It fails if any of the above changes. The cipher is not mocked — the mirror
/// derives the same key from the same parameters — so a keystream that is off
/// by one byte produces a decode error rather than a silently wrong assertion.
#[test]
fn the_link_reaches_load_map_over_a_fake_server_with_real_rc4() {
    let server = Arc::new(FakeServer::default());
    let cloned = Arc::clone(&server);
    let transport: Arc<dyn FileTransport> = cloned;
    let link = GameLink::new(transport, config()).expect("a legal blob");
    assert_eq!(link.phase(), Phase::Connecting);

    // The connect announces through the sink, and the link answers with
    // two CLEARTEXT writes.
    server.announce(&link.sink());
    assert_eq!(link.phase(), Phase::Keying);
    let writes = server.writes();
    assert_eq!(writes.len(), 2, "the header and the DH frame");
    assert_eq!(
        writes[0],
        header().to_bytes().to_vec(),
        "the connect header goes out verbatim, unenciphered"
    );
    assert_eq!(writes[1].len(), 66, "L + 2, one-byte length");
    assert_eq!(writes[1][0], 0x00);
    assert_eq!(writes[1][1], 66);

    // The server's key frame ends the cleartext.
    let mut mirror = Mirror::new();
    server.deliver(&key_frame());
    assert_eq!(link.phase(), Phase::InstanceHead);

    // From here everything is enciphered, both ways.
    //
    // **THE CIPHER IS ASSERTED TO HAVE RUN, not assumed.** Enciphering is
    // symmetric between the driver and the mirror, so a cipher stubbed out
    // on BOTH sides cancels and every downstream byte assertion still
    // passes. Comparing the ciphertext against the plaintext is what makes the
    // name true.
    let plain = opening_set();
    let cipher = mirror.encipher_to_client(&plain);
    assert_ne!(cipher, plain, "the inbound run was not enciphered at all");
    server.deliver(&cipher);
    assert_eq!(link.phase(), Phase::ItemStream);
    let sent = server.writes();
    assert_eq!(sent.len(), 3, "one CtoS beyond the two clear writes");
    let items = mirror.decipher_from_client(&sent[2]);
    assert_eq!(
        u16::from_le_bytes([items[0], items[1]]),
        CTOS_REQUEST_LANGUAGE | PROVENANCE_MASK,
        "CtoS 145, enciphered, with the provenance bit"
    );
    assert_eq!(items.get(2..), Some(&[3, 0][..]), "the config's language");
    // The other half of the same argument, outbound: the bytes that
    // reached the wire must NOT be the plaintext.
    assert_ne!(sent[2], items, "the outbound message was sent in the clear");

    server.deliver(&mirror.encipher_to_client(&message(STOC_START_LOCATION)));
    assert_eq!(link.phase(), Phase::SpawnRequested);
    let sent = server.writes();
    let spawn = mirror.decipher_from_client(&sent[3]);
    assert_eq!(
        spawn,
        (CTOS_ACK_AGGREGATE | PROVENANCE_MASK)
            .to_le_bytes()
            .to_vec(),
        "CtoS 136 is its opcode word and nothing else"
    );
    assert_ne!(sent[3], spawn, "CtoS 136 was sent in the clear");

    // The map load.
    server.deliver(&mirror.encipher_to_client(&load_map(214_476, -8329.79, 14504.88, 0)));
    assert_eq!(link.phase(), Phase::MapLoaded);
    let load = link
        .wait_for_map(Duration::from_millis(0))
        .expect("the map load is already here");
    assert_eq!(load.map_file_id, 214_476);
    let (x, y) = load.spawn();
    assert!((x - -8329.79).abs() < 0.01, "{x}");
    assert!((y - 14504.88).abs() < 0.01, "{y}");
    assert!(link.take_error().is_none());
}

/// Catches `reset_instance` disturbing anything it must not: re-keying,
/// dropping the connection, or clearing the phase past `InstanceHead`. **The
/// keystream is the sharp half** — the second instance's ciphertext is produced
/// by a mirror that has been advancing continuously since the key frame, so a
/// reset that touched the ciphers would make every byte of leg 2 garbage the
/// decoder rejects.
///
/// `CtoS 10` is sent **once**, and a second instance loads on the same socket.
///
/// It fails if a *second* map load is refused. It cannot be satisfied by
/// restating leg 1 — the two legs carry different file ids and different
/// spawns, and both are asserted.
#[test]
fn a_second_instance_loads_on_the_same_connection_and_the_same_keystream() {
    let server = Arc::new(FakeServer::default());
    let cloned = Arc::clone(&server);
    let transport: Arc<dyn FileTransport> = cloned;
    let link = GameLink::new(transport, config()).expect("a legal blob");
    server.announce(&link.sink());
    server.deliver(&key_frame());
    let mut mirror = Mirror::new();

    let leg = |mirror: &mut Mirror, id: u32, x: f32, y: f32| {
        let plain = [
            opening_set(),
            message(STOC_START_LOCATION),
            load_map(id, x, y, 0),
        ]
        .concat();
        let cipher = mirror.encipher_to_client(&plain);
        assert_ne!(cipher, plain, "the run was not enciphered");
        server.deliver(&cipher);
    };

    leg(&mut mirror, 214_476, -8329.79, 14504.88);
    assert_eq!(link.phase(), Phase::MapLoaded);
    let first = link.map_load().expect("the first load");
    assert_eq!(first.map_file_id, 214_476);

    // The account link asked for another instance. Nothing on THIS link
    // announces that, which is why `reset_instance` is a method.
    link.reset_instance();
    assert_eq!(link.phase(), Phase::InstanceHead);
    assert!(
        link.map_load().is_none(),
        "the previous instance's map must not survive into the next one"
    );

    // No reconnect and no re-key: the mirror has not been rebuilt.
    leg(&mut mirror, 127_484, 3505.00, 7245.00);
    assert_eq!(link.phase(), Phase::MapLoaded);
    let second = link.map_load().expect("the second load");
    assert_eq!(second.map_file_id, 127_484);
    let (x, y) = second.spawn();
    assert!((x - 3505.00).abs() < 0.01, "{x}");
    assert!((y - 7245.00).abs() < 0.01, "{y}");
    assert_ne!(
        first.map_file_id, second.map_file_id,
        "two legs that could share an answer would test nothing"
    );
    assert!(link.take_error().is_none());
    assert!(link.counters().received > 0);
}

/// Catches an inbound run that is split across socket reads being mishandled —
/// a case that is ordinary rather than exceptional, since the sender flushes at
/// 1460 bytes regardless of where a message ends. **And it catches an RC4
/// context advanced per message rather than per byte run**, which is invisible
/// to a single-delivery test because a one-read stream cannot distinguish them.
///
/// It fails if the keystream is reset, double-advanced, or applied to a copy
/// that is then discarded. Every split must give the identical result, which no
/// restatement of the current data satisfies.
#[test]
fn any_split_of_the_ciphertext_reaches_the_same_place() {
    let plain = [
        opening_set(),
        message(STOC_START_LOCATION),
        load_map(7, 1.0, 2.0, 5),
    ]
    .concat();

    for cut in 0..=plain.len() {
        let server = Arc::new(FakeServer::default());
        let cloned = Arc::clone(&server);
        let transport: Arc<dyn FileTransport> = cloned;
        let link = GameLink::new(transport, config()).expect("a legal blob");
        server.announce(&link.sink());
        server.deliver(&key_frame());
        let mut mirror = Mirror::new();
        // Encipher the WHOLE run once, then split the ciphertext -- which
        // is what a socket does. Enciphering the halves separately would
        // reset the keystream and test nothing.
        let cipher = mirror.encipher_to_client(&plain);
        for chunk in [
            cipher.get(..cut).unwrap_or_default(),
            cipher.get(cut..).unwrap_or_default(),
        ] {
            if !chunk.is_empty() {
                server.deliver(chunk);
            }
        }
        assert_eq!(link.phase(), Phase::MapLoaded, "cut at {cut}");
        assert_eq!(
            link.map_load().expect("map load").map_file_id,
            7,
            "cut at {cut}"
        );
    }
}

/// Catches the ordering argument the pump rests on silently ceasing to hold.
/// `Shared::pump` treats `Action::ServerKey` as re-entrant and assumes it is
/// **the only action in its batch**; if a future change made the session emit a
/// send alongside it, that send would be enciphered with ciphers that did not
/// exist when the batch was built.
///
/// It fails if `on_keying_bytes` starts returning more than one action. It
/// asserts a property of `eden-network` that this crate depends on, which is
/// exactly the kind of cross-crate assumption that otherwise rots unnoticed.
#[test]
fn the_key_frame_action_arrives_alone() {
    let mut session =
        GameSession::new(GameSessionConfig::new(header(), vec![0xAB; 64])).expect("a known build");
    session.handle(Event::Connected).expect("connect");
    let actions = session
        .handle(Event::Received(&key_frame()))
        .expect("the key frame");
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert!(
        matches!(actions[0], Action::ServerKey { .. }),
        "{actions:?}"
    );
}

/// Catches a protocol failure that is logged and forgotten. The error happens
/// inside the transport's reader callback, where there is no caller to return
/// it to, so a driver that did not latch it would leave `wait_for_map` blocking
/// until timeout on a link that had already died.
///
/// It fails if the error is dropped, if the connection is left open, or if the
/// latched error is the *last* of a cascade rather than the first — the first
/// is the one naming the cause.
#[test]
fn a_protocol_error_is_latched_and_the_connection_dropped() {
    let (link, server, mut mirror) = keyed();
    // 474 is one of the five unregistered numbers: fatal, as in the client.
    server.deliver(&mirror.encipher_to_client(&474u16.to_le_bytes()));

    assert_eq!(link.phase(), Phase::Stopped);
    // Loud: the counters name the opcode.
    assert_eq!(link.counters().fatal_opcode, Some(474));
    assert_eq!(server.lock().disconnects, 1, "the socket is dropped");
    let error = link.take_error().expect("a latched error");
    assert!(
        matches!(error, LinkError::Session(GameSessionError::Decode(_))),
        "{error:?}"
    );
    assert!(link.take_error().is_none(), "taking it leaves None");
}

/// Catches the ciphertext that shares a socket read with the key frame being
/// dropped, or decrypted with the wrong keystream position.
///
/// **This is the re-entrant path and the subtlest code in the pump.** The
/// server does not wait for the client's next send, so bytes behind the
/// 22-byte key frame in the same read are the ordinary case. The session
/// holds no key, so it hands them back through `Action::ServerKey`'s
/// `tail`; the driver must decrypt them **with the freshly-keyed receive
/// context, whose keystream starts at zero** and then re-enter the session
/// with the result.
///
/// Every other test delivers the key frame in a read of its own.
///
/// It fails if the tail is dropped, if it is decrypted before the ciphers are
/// keyed, or if the keystream is advanced by the key frame's own 22 bytes
/// first.
#[test]
fn ciphertext_sharing_the_key_frames_read_is_decrypted_and_replayed() {
    let server = Arc::new(FakeServer::default());
    let cloned = Arc::clone(&server);
    let transport: Arc<dyn FileTransport> = cloned;
    let link = GameLink::new(transport, config()).expect("a legal blob");
    server.announce(&link.sink());

    // One read: the cleartext key frame, then enciphered instance traffic
    // behind it.
    let mut mirror = Mirror::new();
    let mut wire = key_frame();
    wire.extend_from_slice(&mirror.encipher_to_client(&opening_set()));
    server.deliver(&wire);

    // The tail was decrypted with the fresh context and fed back, so the
    // opening set was decoded and answered -- from a single read.
    assert_eq!(link.phase(), Phase::ItemStream);
    let sent = server.writes();
    assert_eq!(sent.len(), 3, "header, DH frame, then CtoS 145");
    let items = mirror.decipher_from_client(&sent[2]);
    assert_eq!(
        u16::from_le_bytes([items[0], items[1]]),
        CTOS_REQUEST_LANGUAGE | PROVENANCE_MASK
    );
    assert!(link.take_error().is_none());
}

/// Catches the latched error being the *last* of a cascade rather than the
/// first.
///
/// A protocol fault desynchronises the stream, so everything after it is
/// garbage: bytes behind the fault reach no session, as the connection is no
/// longer the link's. **The first error is the one that names the cause**; a driver
/// that overwrote it would answer *"the session is not in a state that
/// admits inbound bytes"* to the question *"why did the link fail?"*.
///
/// It fails if later reads are still fed to the stopped session and `fail`
/// keeps the last error.
#[test]
fn the_first_error_of_a_cascade_is_the_one_latched() {
    let (link, server, mut mirror) = keyed();
    // 474 is unregistered: fatal.
    server.deliver(&mirror.encipher_to_client(&474u16.to_le_bytes()));
    // More bytes from the closed connection.
    server.deliver(&[0xDE, 0xAD]);
    server.deliver(&[0xBE, 0xEF]);

    let error = link.take_error().expect("a latched error");
    assert!(
        matches!(error, LinkError::Session(GameSessionError::Decode(_))),
        "the CAUSE, not the cascade: {error:?}"
    );
}

/// Catches a waiter that is never woken — the whole point of the [`Condvar`].
/// Without the notification a caller blocked in [`GameLink::wait_for_map`]
/// sleeps until its timeout even though the map arrived, which turns a working
/// link into a slow one.
///
/// Every other test either finds the map already present or asserts a timeout,
/// and neither blocks and is then woken.
///
/// It fails if the notification is removed: the wait then runs to its full
/// one-minute timeout and the elapsed-time assertion fires.
///
/// **On the race, stated rather than hoped over.** The waiter must be
/// *inside* the condvar before the map is delivered, or it finds the map
/// on its first check and never waits. A `Barrier` puts it one statement away
/// and a 100 ms sleep covers that statement, a margin of roughly four orders of
/// magnitude.
///
/// **And the residual race can only weaken the test, never flake it**:
/// losing it makes the assertion pass, not fail.
#[test]
fn a_blocked_waiter_is_woken_when_the_map_arrives() {
    let (link, server, mut mirror) = keyed();
    let waiter = link.clone();
    // The barrier puts the waiter one statement from `wait_for_map`, and
    // the sleep covers that statement. See the note below on the race.
    let gate = Arc::new(std::sync::Barrier::new(2));
    let waiter_gate = Arc::clone(&gate);
    let started = std::time::Instant::now();
    let handle = std::thread::spawn(move || {
        waiter_gate.wait();
        waiter.wait_for_map(Duration::from_mins(1))
    });
    gate.wait();
    std::thread::sleep(Duration::from_millis(100));

    let sequence = [
        opening_set(),
        message(STOC_START_LOCATION),
        load_map(4242, 0.0, 0.0, 0),
    ]
    .concat();
    server.deliver(&mirror.encipher_to_client(&sequence));

    let load = handle
        .join()
        .expect("the waiter thread")
        .expect("the map arrived");
    assert_eq!(load.map_file_id, 4242);
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "the waiter slept until its timeout instead of being woken: {:?}",
        started.elapsed()
    );
}

/// Catches [`Action::SendClear`] being enciphered.
///
/// **This tests an invariant rather than a reachable path**, and that is
/// deliberate. Through [`GameSession`] as written, `SendClear` is emitted
/// only from `Phase::Connecting`, where no cipher exists — so a mutation
/// that enciphers it *"if the ciphers exist"* is behaviourally equivalent
/// today and survives every end-to-end test. The invariant is still
/// load-bearing: enciphering the connect header or the Diffie-Hellman
/// frame desynchronises the handshake, silently on this side.
///
/// So the pump is driven **directly**, with ciphers present, which is the
/// only way to distinguish the two implementations.
///
/// It fails if `SendClear` ever reaches the cipher, and it will keep failing if
/// a future change makes the ordering reachable — which is the case this exists
/// for.
#[test]
fn send_clear_is_never_enciphered_even_once_the_ciphers_exist() {
    let (link, server, _mirror) = keyed();
    let before = server.writes().len();
    let plain = b"this must reach the wire verbatim".to_vec();
    {
        let shared = Arc::clone(&link.shared);
        let mut state = shared.lock();
        assert!(state.ciphers.is_some(), "the fixture is keyed");
        shared.pump(&mut state, vec![Action::SendClear(plain.clone())]);
    }
    let writes = server.writes();
    assert_eq!(writes.len(), before + 1);
    assert_eq!(
        writes[before], plain,
        "SendClear went through the cipher: {:?}",
        writes[before]
    );
}

/// Catches `wait_for_map` blocking forever, or returning `Ok` on a link that
/// never got a map.
///
/// It fails if the deadline is not honoured, and the phase in the error fails
/// if the driver reports a stale one.
#[test]
fn wait_for_map_times_out_and_reports_where_it_got_to() {
    let (link, _server, _mirror) = keyed();
    let error = link
        .wait_for_map(Duration::from_millis(20))
        .expect_err("no map is coming");
    match error {
        LinkError::TimedOut { phase, .. } => assert_eq!(phase, Phase::InstanceHead),
        other => panic!("{other:?}"),
    }
}

/// Catches a link that keeps waiting after the peer has gone.
///
/// It fails if `Disconnected` does not wake the waiters, which would turn a
/// closed socket into a full timeout.
#[test]
fn a_peer_disconnect_ends_the_wait_without_burning_the_timeout() {
    let (link, server, _mirror) = keyed();
    server.deliver(&[]);
    let sink = link.sink();
    sink.on_notify(ConnectionId::new(1), SocketNotify::Disconnected);
    let error = link
        .wait_for_map(Duration::from_mins(1))
        .expect_err("the peer is gone");
    assert!(matches!(error, LinkError::Stopped { .. }), "{error:?}");
    assert_eq!(link.phase(), Phase::Stopped);
}

/// Catches a transport write failure being swallowed. A refused write means the
/// connect header never reached the wire, and a link that went on waiting would
/// be waiting for a reply to something it never sent.
///
/// It fails if the `Result` from `FileTransport::send` is discarded.
#[test]
fn a_refused_write_stops_the_link() {
    let transport = Arc::new(DeafTransport::default());
    let cloned = Arc::clone(&transport);
    let boxed: Arc<dyn FileTransport> = cloned;
    let link = GameLink::new(boxed, config()).expect("a legal blob");
    // `connect` announces through the sink BEFORE returning its future,
    // exactly as `TcpTransport` does, so the link is already attached and
    // there is nothing left to poll.
    drop(transport.connect(NetAddress::new("ignored".into(), 6112), link.sink()));
    let error = link.take_error().expect("the write was refused");
    assert!(matches!(error, LinkError::Transport(_)), "{error:?}");
    assert_eq!(link.phase(), Phase::Stopped);
}

/// Catches a malformed key blob reaching a socket. `GameLink::new` runs the
/// whole DH setup, so a bad blob must fail there — before anything connects —
/// rather than at the first write.
///
/// It fails if the blob is parsed lazily, and the second assertion fails if
/// construction performs IO.
#[test]
fn a_malformed_key_blob_fails_before_any_io() {
    let server = Arc::new(FakeServer::default());
    let cloned = Arc::clone(&server);
    let transport: Arc<dyn FileTransport> = cloned;
    let mut blob = key_blob();
    // Version 2: the client requires version 1.
    blob[0..4].copy_from_slice(&2u32.to_le_bytes());
    let error = GameLink::new(
        transport,
        LinkConfig {
            header: header(),
            key_blob: blob,
            exponent: exponent(),
            language: 0,
        },
    )
    .expect_err("version 2 is refused");
    assert!(matches!(error, LinkError::Crypto(_)), "{error:?}");
    assert!(server.written().is_empty(), "construction performs no IO");

    // An unknown build is refused the same way: before any IO.
    let cloned = Arc::clone(&server);
    let transport: Arc<dyn FileTransport> = cloned;
    let header = GameConnectHeader {
        build_id: 38_881, // a literal on purpose: an unknown build
        ..header()
    };
    let config = LinkConfig {
        header,
        key_blob: key_blob(),
        exponent: exponent(),
        language: 0,
    };
    let error = GameLink::new(transport, config).expect_err("38881 has no numbering");
    assert!(
        matches!(error, LinkError::Session(GameSessionError::UnknownBuild(_))),
        "{error:?}"
    );
    assert!(server.written().is_empty(), "construction performs no IO");
}

/// Catches a driver that calls `set_nagling`: Nagle's algorithm is disabled
/// on the **auth** link only, and `GameSession` emits no such action for the game
/// link.
///
/// It fails the moment somebody adds the call.
#[test]
fn the_driver_never_touches_nagling() {
    let (_link, server, _mirror) = keyed();
    assert_eq!(
        server.lock().nagling_calls,
        0,
        "the game link does not disable Nagling; see the module docs"
    );
}

/// Catches a `Debug` that prints key material, a GUID or a payload.
/// `LinkConfig` holds the 136-byte blob and the private exponent, and the
/// header carries both GUIDs **in the clear on this wire**.
///
/// It fails if either `Debug` is derived.
#[test]
fn no_debug_prints_key_material_or_a_guid() {
    let printed = format!("{:?}", config());
    assert!(!printed.contains("161"), "{printed}");
    assert!(!printed.contains("178"), "{printed}");
    // The exponent's own `Debug` prints nothing, and the blob must not be
    // rendered at all: 136 bytes of `2` would show as a `[2, 2, 2, ...]`
    // array, and the exponent's 0x11 bytes as `17`.
    assert!(!printed.contains("[2, 2"), "{printed}");
    assert!(!printed.contains("17, 17"), "{printed}");
    assert!(!printed.contains("key_blob"), "{printed}");
    assert!(!printed.contains("exponent"), "{printed}");
    assert!(printed.contains("[redacted account guid]"), "{printed}");

    // A keyed link whose scratch holds the last read -- the key frame,
    // mask bytes and all. `119` is `0x77`, the mask; `22` is its length
    // byte. A derived `Debug` on `State` prints them.
    let (link, _server, _mirror) = keyed();
    let printed = format!("{link:?}");
    assert!(!printed.contains("161"), "account guid: {printed}");
    assert!(
        !printed.contains("119, 119"),
        "the server key mask is in the Debug output: {printed}"
    );
    assert!(
        printed.contains("buffered: 22"),
        "a byte COUNT is what may be printed: {printed}"
    );
}

/// Catches the counters going stale or double-counting, which is what a reader
/// would use to tell a quiet link from a stuck one.
///
/// It fails if `sent` counts pre-encryption bytes, if `received` counts
/// post-decryption ones, or if the session's own counters stop being read
/// through.
#[test]
fn the_counters_report_wire_bytes_and_the_sessions_own_tallies() {
    let (link, server, mut mirror) = keyed();
    let before = link.counters();
    assert_eq!(before.sent, server.written().len() as u64);
    assert_eq!(before.received, key_frame().len() as u64);

    server.deliver(&mirror.encipher_to_client(&opening_set()));
    let after = link.counters();
    assert_eq!(after.sent, server.written().len() as u64);
    assert_eq!(
        after.received,
        (key_frame().len() + opening_set().len()) as u64
    );
    assert_eq!(after.decoded, 4, "the opening set");
    assert_eq!(after.unhandled, 3, "380, 390 and 381 are not acted on");
}

/// Catches the agent feed losing, reordering or mistyping what the session
/// decoded, over the whole load and a tick: `eden-network`'s mock server driven
/// through this link's real RC4 in both directions.
///
/// It fails if `handle_typed` stops being the path for either `Received` site,
/// or drops a message.
#[test]
fn the_mock_instance_loads_over_rc4_and_feeds_agent_events() {
    let (link, server, mut mirror, mut mock, consumed) = loaded_over_mock();
    assert_eq!(
        mock.received(),
        &[
            CTOS_REQUEST_LANGUAGE,
            CTOS_ACK_AGGREGATE,
            CTOS_READY_TO_PLAY
        ]
    );
    agent_feed_and_view_stall(&link, &server, &mut mirror, &mut mock, consumed);
}

/// Catches a leave that waits, says nothing, or closes before the server does:
/// `CtoS 8` reaches the server enciphered, the link stays up until the server's
/// close, and a second leave on a stopped link sends nothing.
///
/// It fails if `leave` does not pump the session's send, or closes the socket
/// itself.
#[test]
fn leaving_sends_ctos_8_and_waits_for_the_servers_close() {
    use eden_network::game::ctos::CTOS_DISCONNECT;

    let (link, server, mut mirror, mut mock, consumed) = loaded_over_mock();
    link.leave().expect("a keyed link leaves");
    let writes = server.writes();
    assert_eq!(writes.len(), consumed.saturating_add(1), "one write");
    for write in writes.iter().skip(consumed) {
        mock.receive(&mirror.decipher_from_client(write))
            .expect("the mock accepts");
    }
    assert_eq!(mock.received().last(), Some(&CTOS_DISCONNECT));
    assert_eq!(link.phase(), Phase::InWorld, "up until the server closes");
    assert_eq!(server.lock().disconnects, 0);

    link.sink()
        .on_notify(ConnectionId::new(1), SocketNotify::Disconnected);
    assert_eq!(link.phase(), Phase::Stopped);
    link.leave().expect("nothing to do");
    assert_eq!(server.writes().len(), writes.len(), "nothing more sent");
}

/// A link loaded over `eden-network`'s mock through real RC4, and the
/// count of client writes the mock has consumed.
fn loaded_over_mock() -> (
    GameLink,
    Arc<FakeServer>,
    Mirror,
    eden_network::game::mock::MockGameServer,
    usize,
) {
    use eden_network::game::mock::{MockGameServer, MockScript, ServerOut};

    let mut mock = MockGameServer::new(MockScript {
        build_id: header().build_id,
        key_mask: MASK,
        ..MockScript::default()
    });
    let server = Arc::new(FakeServer::default());
    let cloned = Arc::clone(&server);
    let transport: Arc<dyn FileTransport> = cloned;
    let link = GameLink::new(transport, config()).expect("a legal blob");
    let mut mirror = Mirror::new();
    server.announce(&link.sink());

    // Pump: client writes to the mock (cleartext first, then deciphered),
    // mock output back to the link (key frame clear, the rest enciphered).
    let mut consumed = 0;
    for _ in 0..16 {
        let writes = server.writes();
        if consumed == writes.len() {
            break;
        }
        for (index, write) in writes.iter().enumerate().skip(consumed) {
            let plain = if index < 2 {
                write.clone()
            } else {
                mirror.decipher_from_client(write)
            };
            for out in mock.receive(&plain).expect("the mock accepts") {
                match out {
                    ServerOut::Clear(bytes) => server.deliver(&bytes),
                    ServerOut::Plain(bytes) => {
                        server.deliver(&mirror.encipher_to_client(&bytes));
                    }
                }
            }
        }
        consumed = writes.len();
    }
    assert_eq!(link.phase(), Phase::InWorld, "{:?}", link.take_error());
    (link, server, mirror, mock, consumed)
}

fn agent_feed_and_view_stall(
    link: &GameLink,
    server: &FakeServer,
    mirror: &mut Mirror,
    mock: &mut eden_network::game::mock::MockGameServer,
    consumed: usize,
) {
    let events = link.take_agent_events();
    let creates: Vec<u32> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Create(spawn) => Some(spawn.agent),
            _ => None,
        })
        .collect();
    assert_eq!(creates, [11, 101, 102]);
    assert!(matches!(events.first(), Some(AgentEvent::Connect { .. })));
    assert!(link.take_agent_events().is_empty(), "taken once");

    let tick = mock.tick(100).expect("tick");
    server.deliver(&mirror.encipher_to_client(&tick));
    let events = link.take_agent_events();
    assert_eq!(events.first(), Some(&AgentEvent::Advance { delta_ms: 100 }));
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, AgentEvent::UpdateMovePath { .. }))
            .count(),
        2
    );
    let counters = link.counters();
    assert_eq!(counters.typed_errors, 0);
    assert_eq!(counters.agent_events_dropped, 0);
    assert_eq!(counters.fatal_opcode, None);

    // The view tracker's notices reach the server enciphered, in order.
    link.send_fieldless(CTOS_VIEW_STALLED).expect("in world");
    link.send_fieldless(CTOS_VIEW_RESUMED).expect("in world");
    assert!(
        link.send_fieldless(CTOS_PING_REPLY).is_err(),
        "only 12 and 13"
    );
    // A chat line too; one past the wire bound is refused, link up.
    let chat_text: Vec<u16> = "!hi".encode_utf16().collect();
    link.send_chat(0, &chat_text).expect("in world");
    assert!(link.send_chat(0, &[0x41; 0x8a]).is_err(), "past the bound");
    assert_eq!(link.phase(), Phase::InWorld, "a refusal stops nothing");
    for write in server.writes().iter().skip(consumed) {
        mock.receive(&mirror.decipher_from_client(write))
            .expect("the mock accepts");
    }
    assert_eq!(
        mock.received(),
        &[
            CTOS_REQUEST_LANGUAGE,
            CTOS_ACK_AGGREGATE,
            CTOS_READY_TO_PLAY,
            CTOS_VIEW_STALLED,
            CTOS_VIEW_RESUMED,
            eden_network::game::chat::send::CTOS_CHAT_SEND
        ]
    );
}

/// Catches the chat feed losing or joining messages wrongly, printing a unit,
/// or growing without bound: two chunks and a finalize arrive as one redacted
/// message, and past [`MAX_QUEUED_CHAT_MESSAGES`] the oldest is dropped and
/// counted.
///
/// It fails if `handle_typed` stops feeding the accumulator, the bound is
/// removed, or the newest is dropped instead.
#[test]
fn finalized_chat_reaches_the_feed_redacted_and_bounded() {
    use eden_network::game::typed::SYSTEM_SENDER_SLOT;
    const MARK: u16 = 0x7A7A; // 31354

    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let mut deliver = |message: GameMessage| {
        let plain = message.to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    };
    deliver(GameMessage::ChatChunk(ChatText(vec![MARK; 3])));
    deliver(GameMessage::ChatChunk(ChatText(vec![MARK; 2])));
    let finalize = GameMessage::ChatFinalize {
        player: 6,
        channel: CommChannel(10),
    };
    deliver(finalize.clone());
    let chat = link.take_chat_messages();
    assert_eq!(chat.len(), 1);
    assert_eq!(chat[0].text, ChatText(vec![MARK; 5]));
    assert_eq!(chat[0].sender, ChatSender::Slot(6));
    let printed = format!("{chat:?} {link:?}");
    for forbidden in ["31354", "7a7a", "7A7A"] {
        assert!(!printed.contains(forbidden), "{forbidden} in {printed}");
    }
    // The first of one too many is the player's, the rest the system's:
    // the player's is the one dropped.
    deliver(finalize);
    for _ in 0..MAX_QUEUED_CHAT_MESSAGES {
        deliver(GameMessage::ChatFinalize {
            player: SYSTEM_SENDER_SLOT,
            channel: CommChannel(10),
        });
    }
    let kept = link.take_chat_messages();
    assert_eq!(kept.len(), MAX_QUEUED_CHAT_MESSAGES);
    assert!(
        kept.iter().all(|m| m.sender == ChatSender::System),
        "the oldest (the player's) is the one dropped"
    );
    assert_eq!(link.counters().chat_messages_dropped, 1);
    assert!(link.take_chat_messages().is_empty(), "taken once");
}

/// Catches the kinds feed losing a record or keying one wrongly: after the
/// mock's load every created agent's tagged model id has its record — the
/// player by its slot (not its agent), each NPC by `MODEL_TAG_NPC | npc_id`
/// with `86`'s model file — and the player's name stays out of `Debug`.
///
/// It fails if `handle_typed` stops feeding [`KindEvent`]s or a record is keyed
/// by anything but its agents' tag.
#[test]
fn every_created_agent_has_its_class_record_keyed_by_its_tag() {
    use eden_network::game::mock::{MOCK_NPC_MODELS, MOCK_PLAYER_APPEARANCE};
    let (link, ..) = loaded_over_mock();
    let kinds = link.take_kind_events();
    let created: Vec<(u32, u32)> = link
        .take_agent_events()
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Create(spawn) => Some((spawn.agent, spawn.model_id)),
            _ => None,
        })
        .collect();
    assert_eq!(created.len(), 3, "the player and two NPCs");
    for (agent, model_id) in &created {
        assert!(
            kinds.iter().any(|k| k.model_id() == Some(*model_id)),
            "agent {agent}'s model id {model_id:#x} has no record"
        );
    }
    // The names a tag reads: each NPC's class name rides its `86`, and
    // its own name comes as `155`, keyed by the agent.
    let named: Vec<bool> = kinds
        .iter()
        .filter_map(|k| match k {
            KindEvent::Npc { name, .. } => Some(!name.0.is_empty()),
            _ => None,
        })
        .collect();
    assert_eq!(named, [true, true]);
    let own: Vec<u32> = kinds
        .iter()
        .filter_map(|k| match k {
            KindEvent::UniqueName { agent, name } if !name.0.is_empty() => Some(*agent),
            _ => None,
        })
        .collect();
    let npcs: Vec<u32> = created.iter().skip(1).map(|&(agent, _)| agent).collect();
    assert_eq!(own, npcs, "one own name per NPC");
    let files: Vec<u32> = kinds
        .iter()
        .filter_map(|k| match k {
            KindEvent::Npc { model_file_id, .. } => Some(*model_file_id),
            _ => None,
        })
        .collect();
    assert_eq!(files, MOCK_NPC_MODELS);
    let Some(KindEvent::Player {
        agent, appearance, ..
    }) = kinds.iter().find(|k| matches!(k, KindEvent::Player { .. }))
    else {
        panic!("the player's record");
    };
    assert_eq!((*agent, *appearance), (11, MOCK_PLAYER_APPEARANCE));
    assert_eq!(link.counters().kind_events_dropped, 0);
    let printed = format!("{kinds:?}");
    assert!(
        !printed.contains("Mock"),
        "the name reached Debug: {printed}"
    );
    assert!(link.take_kind_events().is_empty(), "taken once");
}

/// Catches `421` being dropped (the flow then sees a plain close), the slot
/// being re-armed or never cleared, or the address/tokens reaching a `Debug`:
/// the mock's redirect arrives, the link stops, and `take_redirect` hands the
/// destination over exactly once.
///
/// It fails if `handle_typed` stops keeping the redirect.
#[test]
fn a_redirect_is_kept_for_the_consumer_and_the_link_stops() {
    use std::net::{Ipv4Addr, SocketAddrV4};
    const WORLD_TOKEN: u32 = 0x7A7A_7A7A; // 2054847098
    let (link, server, mut mirror, mut mock, _) = loaded_over_mock();
    assert!(link.take_redirect().is_none(), "nothing before a 421");

    // TEST-NET-3: never connected to.
    let next = SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 99), 4321);
    let to = Redirect::to_v4(next, WORLD_TOKEN, 0x0102_0304);
    let bytes = mock.redirect(&to).expect("421");
    assert!(!mock.in_world(), "the mock's connection is over");
    assert_eq!(mock.redirect(&to).expect("closed"), []);
    server.deliver(&mirror.encipher_to_client(&bytes));

    let printed = format!("{link:?}");
    let taken = link.take_redirect().expect("kept for the consumer");
    assert_eq!(taken, to);
    assert_eq!(taken.socket_v4(), Some(next));
    assert_eq!(
        (taken.world_token(), taken.player_token()),
        (WORLD_TOKEN, 0x0102_0304)
    );
    assert!(link.take_redirect().is_none(), "taken once");
    assert_eq!(link.phase(), Phase::Stopped);
    for forbidden in ["203, 0, 113", "2054847098", "7a7a", "7A7A"] {
        assert!(
            !format!("{printed} {taken:?}").contains(forbidden),
            "{forbidden}"
        );
    }
}

/// Catches a clean redirect or disconnect turning into a link error (the player
/// then lands on the login screen) because the server had more to say: behind
/// the `421` in one read a ping (`12`) and `153`, then another read, then its
/// close. The `153` in the first read still reaches the map feed, the ping is
/// not answered, and the transport's connection is closed once.
///
/// It fails if `notify` feeds a closed connection's bytes to the session, or
/// `drain` answers the ping.
#[test]
fn what_follows_a_redirect_or_a_disconnect_is_no_link_error() {
    for opcode in [421, 397] {
        let (link, server, mut mirror, ..) = loaded_over_mock();
        let _ = link.take_map_events();
        let sent = server.writes().len();
        let read = [message(opcode), message(12), message(153)].concat();
        server.deliver(&mirror.encipher_to_client(&read));
        server.deliver(&mirror.encipher_to_client(&message(153)));
        link.sink()
            .on_notify(ConnectionId::new(1), SocketNotify::Disconnected);

        assert!(link.take_error().is_none(), "{opcode}");
        assert_eq!(link.phase(), Phase::Stopped, "{opcode}");
        assert_eq!(link.take_redirect().is_some(), opcode == 421);
        // `421` is answered with the leave alone, `397` with nothing.
        let leaves = usize::from(opcode == 421);
        assert_eq!(server.writes().len(), sent.saturating_add(leaves));
        let maps = link.take_map_events();
        assert!(
            matches!(maps.as_slice(), [MapMessage::MissionUnlock { .. }]),
            "{opcode}: {maps:?}"
        );
        assert_eq!(server.lock().disconnects, 1, "{opcode}");
    }
}

/// Catches a redirect lost because its leave (`CtoS 8`) could not be written:
/// the server had closed its side already. In the world a refused write is
/// still a failure.
///
/// It fails if `write` latches an error on a stopped session.
#[test]
fn a_leave_the_server_no_longer_takes_keeps_the_redirect() {
    let (link, server, mut mirror, ..) = loaded_over_mock();
    server.lock().refuse = true;
    server.deliver(&mirror.encipher_to_client(&message(421)));
    assert!(link.take_error().is_none());
    assert!(link.take_redirect().is_some());
    assert_eq!(link.phase(), Phase::Stopped);
    assert_eq!(server.lock().disconnects, 1);

    let (link, server, mut mirror, ..) = loaded_over_mock();
    server.lock().refuse = true;
    server.deliver(&mirror.encipher_to_client(&message(12)));
    let error = link.take_error().expect("the ping's answer was refused");
    assert!(matches!(error, LinkError::Transport(_)), "{error:?}");
}

/// Catches a connection the server closes first staying in the transport: its
/// entry holds the socket and the writer task.
///
/// It fails if the close only forgets the connection's id.
#[test]
fn a_close_by_the_server_releases_the_transports_connection() {
    let (link, server, _mirror) = keyed();
    assert_eq!(server.lock().disconnects, 0);
    link.sink()
        .on_notify(ConnectionId::new(1), SocketNotify::Disconnected);
    assert_eq!(server.lock().disconnects, 1);
    link.disconnect();
    assert_eq!(server.lock().disconnects, 1, "released once");
}

/// Catches the skill feed losing, reordering or mislabelling skill messages,
/// leaking them into the agent feed, or growing without bound: `219` then `229`
/// arrive as the character's learned skills then the recharge, in order; past
/// [`MAX_QUEUED_SKILL_EVENTS`] the oldest is dropped and counted.
///
/// It fails if `handle_typed` stops routing `GameMessage::Skill`, the bound is
/// removed, or the newest is dropped instead.
#[test]
fn skill_messages_reach_the_skill_feed_in_order_and_bounded() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_agent_events();
    let mut deliver = |message: SkillMessage| {
        let plain = GameMessage::Skill(message).to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    };
    let learned =
        SkillMessage::CharacterLearned(SkillBits::from_words(vec![0b110]).expect("one word"));
    let key = SkillKey {
        skill: SkillId(2),
        copy: 0,
    };
    let recharge = |seconds| SkillMessage::Recharge {
        agent: eden_network::game::typed::AgentId(5),
        key,
        seconds,
    };
    deliver(learned.clone());
    deliver(recharge(20));
    assert_eq!(link.take_skill_events(), [learned, recharge(20)]);
    assert!(link.take_agent_events().is_empty(), "not agent events");

    // The first of one too many is the 1-second one: it is dropped.
    for seconds in 1..=u32::try_from(MAX_QUEUED_SKILL_EVENTS + 1).expect("small") {
        deliver(recharge(seconds));
    }
    let kept = link.take_skill_events();
    assert_eq!(kept.len(), MAX_QUEUED_SKILL_EVENTS);
    assert_eq!(kept.first(), Some(&recharge(2)), "the oldest is dropped");
    let counters = link.counters();
    assert_eq!(counters.skill_events_dropped, 1);
    assert_eq!(counters.typed_errors, 0);
    assert!(link.take_skill_events().is_empty(), "taken once");
}

/// The music-cue and undelivered queues count what they drop past their
/// bounds, as the other feeds do. Catches a drop that is not counted: overflow
/// is invisible in the counters.
#[test]
fn the_music_and_undelivered_queues_count_their_drops() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let mut deliver = |message: GameMessage| {
        let plain = message.to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    };
    for cue in 0..=u32::try_from(MAX_QUEUED_MUSIC_CUES).expect("small") {
        deliver(GameMessage::MusicCue { cue });
    }
    for ring_index in 0..=u32::try_from(MAX_QUEUED_UNDELIVERED).expect("small") {
        deliver(GameMessage::Undelivered { ring_index });
    }
    let counters = link.counters();
    assert_eq!(counters.music_cues_dropped, 1);
    assert_eq!(counters.undelivered_dropped, 1);
    assert_eq!(counters.typed_errors, 0);
}

/// **`164` AND `167` REACH THE ITEM FEED IN ORDER** (the agent view's
/// `CastFeed::missile_execute` / `missile_land`): a launch, then its
/// landing with the damage type, as decoded. Catches `167` traced as "no
/// consumer", so an arrow's hit never links to its landing.
#[test]
fn a_launch_and_its_landing_reach_the_item_feed_in_order() {
    use eden_network::game::typed::NotifyMessage;
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let mut deliver = |message: NotifyMessage| {
        let plain = GameMessage::Notify(message).to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    };
    deliver(NotifyMessage::LaunchPoint {
        agent: 5,
        at: eden_network::game::typed::MapPoint {
            point: eden_network::game::typed::Coord { x: 1.0, y: 2.0 },
            plane: 0,
        },
        flight: 0.5,
        effect: 7,
        word: 9,
        flag: 0,
    });
    deliver(NotifyMessage::ProjectileLand {
        agent: 5,
        word: 9,
        damage: 1,
    });
    // `161`: an effect at a world point (catapult impact 151).
    deliver(NotifyMessage::EffectPoint {
        at: eden_network::game::typed::MapPoint {
            point: eden_network::game::typed::Coord { x: 3.0, y: 4.0 },
            plane: 2,
        },
        agent: 6,
        effect: 151,
        byte_18: 3,
        byte_1c: 4,
    });
    let events = link.take_item_events();
    let (x, y) = (3.0_f32.to_bits(), 4.0_f32.to_bits());
    assert!(matches!(
        events.as_slice(),
        [
            ItemMessage::LaunchPoint { agent: 5, .. },
            ItemMessage::ProjectileLand {
                agent: 5,
                word: 9,
                damage: 1
            },
            ItemMessage::EffectPoint {
                bits,
                plane: 2,
                agent: 6,
                effect: 151,
                byte_18: 3,
                byte_1c: 4,
            }
        ] if *bits == [x, y]
    ));
    assert_eq!(link.counters().typed_errors, 0);
}

/// `34 Reporter {agent, flags}` names the controlled character, not `409
/// MapData +0x04`: the opening set's 409 makes no `Controlled`, the 34 makes
/// exactly one, with its agent.
#[test]
fn the_controlled_agent_is_reporters_not_map_datas() {
    /// The player agent.
    const PLAYER: u32 = 0x16;
    let (link, server, mut mirror) = keyed();
    server.deliver(&mirror.encipher_to_client(&opening_set()));
    let mut reporter = 34u16.to_le_bytes().to_vec();
    reporter.extend_from_slice(&PLAYER.to_le_bytes());
    reporter.extend_from_slice(&3u32.to_le_bytes());
    server.deliver(&mirror.encipher_to_client(&reporter));
    let controlled: Vec<u32> = link
        .take_party_events()
        .into_iter()
        .filter_map(|e| match e {
            PartyEvent::Controlled(agent) => Some(agent),
            _ => None,
        })
        .collect();
    assert_eq!(controlled, [PLAYER]);
    assert!(link.take_error().is_none());
}

/// The creation instance over real RC4 (scripted fake server, no
/// socket): `393`/`394` draw the
/// two acks, the preview is `96` then seven `132`, the create is `139`
/// byte for byte (`u16 len` + name,
/// appearance, `0`, flags), a second create while one is out is refused
/// and sends nothing, `395` keeps its code and re-opens the screen, and
/// `392`'s fields come out. Names, map and summary are invented.
#[test]
#[allow(clippy::too_many_lines, reason = "one creation, step by step")]
fn the_creation_instance_acks_previews_creates_and_reads_both_answers() {
    use eden_network::game::Field;
    use eden_network::game::creation::{
        CTOS_ACK_CREATION_DATA_BEGIN, CTOS_ACK_CREATION_DATA_END, CTOS_CREATE_CHARACTER,
        CTOS_ITEM_SET_COLOR, CTOS_SET_PROFESSION, STOC_CREATION_COMPLETE, STOC_CREATION_DATA_BEGIN,
        STOC_CREATION_DATA_END, STOC_CREATION_ERROR,
    };

    /// An invented appearance word: Ranger (2), Prophecies, male.
    const APPEARANCE: u32 = 0x0020_1234;
    /// The `392` map.
    const MAP: u16 = 248;
    let name: Vec<u16> = "Test Gamma".encode_utf16().collect();
    let word = |op: u16| (op | PROVENANCE_MASK).to_le_bytes().to_vec();

    let (link, server, mut mirror) = keyed();
    let plain = [
        message(380),
        message(STOC_CREATION_DATA_BEGIN),
        message(390),
        message(STOC_CREATION_DATA_END),
    ]
    .concat();
    server.deliver(&mirror.encipher_to_client(&plain));
    assert_eq!(link.phase(), Phase::CreationReady);
    let writes = server.writes();
    assert_eq!(writes.len(), 4, "two clear writes, then the two acks");
    assert_eq!(
        mirror.decipher_from_client(&writes[2]),
        word(CTOS_ACK_CREATION_DATA_BEGIN)
    );
    assert_eq!(
        mirror.decipher_from_client(&writes[3]),
        word(CTOS_ACK_CREATION_DATA_END)
    );

    let preview = ProfessionPreview::new(3, 2, [9; EQUIP_SLOTS]).expect("a profession");
    link.preview_profession(&preview)
        .expect("the create screen is open");
    let writes = server.writes();
    assert_eq!(writes.len(), 4 + 8, "96, then seven 132");
    let mut profession = word(CTOS_SET_PROFESSION);
    profession.extend_from_slice(&[3, 2]);
    assert_eq!(mirror.decipher_from_client(&writes[4]), profession);
    for (write, slot) in writes[5..].iter().zip([4u8, 2, 3, 6, 5, 0, 1]) {
        let mut dye = word(CTOS_ITEM_SET_COLOR);
        dye.extend_from_slice(&[slot, 9]);
        assert_eq!(mirror.decipher_from_client(write), dye);
    }

    let request = CreateCharacter {
        name: CreationName::from_units(&name).expect("a wire name"),
        appearance: APPEARANCE,
        flags: CreateFlags::ALL,
    };
    link.create_character(&request).expect("ready");
    let writes = server.writes();
    let sent = mirror.decipher_from_client(&writes[12]);
    let mut want = word(CTOS_CREATE_CHARACTER);
    want.extend_from_slice(&10u16.to_le_bytes());
    want.extend(name.iter().flat_map(|u| u.to_le_bytes()));
    want.extend_from_slice(&APPEARANCE.to_le_bytes());
    want.extend_from_slice(&0u32.to_le_bytes());
    want.extend_from_slice(&7u32.to_le_bytes());
    assert_eq!(sent, want, "CtoS 139, 16 + 2·len bytes");
    assert_eq!(sent.len(), 16 + 2 * name.len());
    assert!(
        matches!(link.create_character(&request), Err(LinkError::Session(_))),
        "one create at a time (the create attempt disables the screen)"
    );
    assert_eq!(server.writes().len(), 13, "the refused create sent nothing");

    let mut error = STOC_CREATION_ERROR.to_le_bytes().to_vec();
    error.extend_from_slice(&29u32.to_le_bytes());
    server.deliver(&mirror.encipher_to_client(&error));
    assert_eq!(link.phase(), Phase::CreationReady);
    assert_eq!(link.creation_rejection().map(|r| r.code), Some(29));
    assert!(link.created_character().is_none());

    link.create_character(&request)
        .expect("395 re-opened the screen");
    let writes = server.writes();
    assert_eq!(mirror.decipher_from_client(&writes[13]), want);
    let summary: Vec<u8> = (0..62).collect();
    let name_bytes: Vec<u8> = name.iter().flat_map(|u| u.to_le_bytes()).collect();
    let mut complete = Vec::new();
    eden_network::game::encode(
        &mut complete,
        STOC_CREATION_COMPLETE,
        RECV_TABLE[usize::from(STOC_CREATION_COMPLETE)].fields(),
        &[
            Field::Blob(&[0x5C; 16]),
            Field::Text(&name_bytes),
            Field::Int(u32::from(MAP)),
            Field::Array {
                elements: &summary,
                element_bytes: 1,
                reserve: 1024,
            },
        ],
        false,
    )
    .expect("a well-formed 392");
    server.deliver(&mirror.encipher_to_client(&complete));
    assert_eq!(link.phase(), Phase::CharacterCreated);
    let created = link.created_character().expect("392 arrived");
    assert_eq!(created.map_id(), MAP);
    assert_eq!(created.name_units_on_wire(), name.as_slice());
    assert_eq!(created.summary_on_wire(), summary.as_slice());
    assert_eq!(format!("{created:?}").matches("Gamma").count(), 0);
    assert!(link.take_error().is_none());
}

/// **`107 DrinkingIntoxication` REACHES THE ITEM FEED** (the
/// Alcohol widget's, `eden_client::alcohol`). Catches `107` traced as "no
/// consumer", so the widget never sees a drink.
#[test]
fn an_intoxication_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let plain = GameMessage::Misc(MiscMessage::Character(CharacterMisc::Intoxication {
        level: 3,
        drink: 6,
    }))
    .to_wire()
    .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&plain));
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [ItemMessage::Service(CharacterMisc::Intoxication {
                level: 3,
                drink: 6
            })]
        ),
        "{events:?}"
    );
}

/// A manifest off the wire reaches the map join as one event, and the journal
/// says a consumer took each of its messages. **Fails if** the join stops
/// seeing what the session only counts, or its messages are logged as typed
/// with no consumer.
#[test]
fn a_manifest_reaches_the_map_join_and_the_journal_calls_it_handled() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_map_join_events();
    let lines = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    link.set_journal(Arc::new(move |entry: JournalEntry| {
        sink.lock()
            .expect("no panic")
            .push((entry.opcode, entry.handling));
    }));

    // `408` phase 1; `406` with a list of one file id (count, first value);
    // `407` type 3, mission 220, version 9.
    let mut wire = 408u16.to_le_bytes().to_vec();
    wire.push(1);
    wire.extend_from_slice(&406u16.to_le_bytes());
    wire.extend_from_slice(&6u16.to_le_bytes());
    wire.extend_from_slice(&[1, 0, 72, 0, 0, 0]);
    wire.extend_from_slice(&407u16.to_le_bytes());
    wire.push(3);
    wire.extend_from_slice(&220u16.to_le_bytes());
    wire.extend_from_slice(&9u32.to_le_bytes());
    server.deliver(&mirror.encipher_to_client(&wire));

    assert_eq!(
        link.take_map_join_events(),
        [MapJoinEvent::Manifest {
            kind: 3,
            mission: 220,
            version: 9,
            files: vec![72],
        }]
    );
    assert_eq!(
        *lines.lock().expect("no panic"),
        [
            (408, JournalHandling::Handled),
            (406, JournalHandling::Handled),
            (407, JournalHandling::Handled),
        ]
    );
}

/// **`173 ObserverViewpointMarker` REACHES THE ITEM FEED**, as `172` does, so
/// the observer host puts the camera on the marker (`world_ui::hud::observer`,
/// `agent_view::input::set_observer_marker`). Catches `173` typed with no
/// consumer.
#[test]
fn an_observer_viewpoint_marker_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let plain = GameMessage::Misc(MiscMessage::Character(CharacterMisc::ViewpointMarker {
        marker: 7,
        flag: 0,
    }))
    .to_wire()
    .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&plain));
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [ItemMessage::Service(CharacterMisc::ViewpointMarker {
                marker: 7,
                flag: 0
            })]
        ),
        "{events:?}"
    );
}

/// **`60 BadgeUpdate` REACHES THE KIND FEED** as the
/// player slot and its set / clear words. Catches `60` traced as "no consumer",
/// or `set` and `clear` swapped: the name tags never show a beta mode.
#[test]
fn a_badge_update_reaches_the_kind_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_kind_events();
    let plain = GameMessage::Misc(MiscMessage::Character(CharacterMisc::BadgeUpdate {
        a: 2,
        values: [5, 7],
    }))
    .to_wire()
    .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&plain));
    let events = link.take_kind_events();
    assert_eq!(
        events,
        [KindEvent::Badges {
            player: 2,
            set: 5,
            clear: 7
        }]
    );
}

/// **`274` / `276` REACH THE KIND FEED** as the gadget's
/// colour and team, and **`271` /
/// `272` THE MAP FEED** as the prop's. Catches all four traced as "no
/// consumer": neither the flag stand nor the obelisk's banners are recoloured.
#[test]
fn gadget_and_prop_colours_reach_their_feeds() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_kind_events();
    let _ = link.take_map_events();
    for misc in [
        MiscMessage::GadgetColor {
            agent: 19,
            color: 7,
        },
        MiscMessage::GadgetTeam { agent: 19, team: 2 },
        MiscMessage::PropColor {
            tag: 6059,
            color: 7,
        },
        MiscMessage::PropTeam { tag: 6059, team: 3 },
    ] {
        let plain = GameMessage::Misc(misc).to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    }
    let kinds = link.take_kind_events();
    assert_eq!(
        kinds,
        vec![
            KindEvent::GadgetColor {
                agent: 19,
                color: 7
            },
            KindEvent::GadgetTeam { agent: 19, team: 2 },
        ]
    );
    let maps = link.take_map_events();
    assert!(
        matches!(
            maps.as_slice(),
            [
                MapMessage::PropColor {
                    tag: 6059,
                    color: 7
                },
                MapMessage::PropTeam { tag: 6059, team: 3 }
            ]
        ),
        "{maps:?}"
    );
}

/// **`59 AttribUpdate` REACHES THE ITEM FEED** for the
/// Skills and Attributes window. Catches the attribute messages left untyped,
/// so the window keeps the mock's attributes.
#[test]
fn an_attribute_update_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let update = CharacterMisc::AttribUpdate {
        agent: 9,
        attribute: 3,
        values: [4, 5],
    };
    let plain = GameMessage::Misc(MiscMessage::Character(update.clone()))
        .to_wire()
        .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&plain));
    let events = link.take_item_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ItemMessage::Attrib(a) if *a == update)),
        "{events:?}"
    );
}

/// **`264 ClassInvisible` REACHES THE KIND FEED** as its
/// class. Catches `264` falling to the `Misc` catch-all, so an invisible class
/// stays pickable. Fails without the `264` arm (no kind event).
#[test]
fn a_class_invisible_reaches_the_kind_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_kind_events();
    let plain = GameMessage::Misc(MiscMessage::GadgetClassInvisible { class: 0x15 })
        .to_wire()
        .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&plain));
    assert_eq!(
        link.take_kind_events(),
        [KindEvent::GadgetClassInvisible { class: 0x15 }]
    );
}

/// **`345 Pickup` REACHES THE KIND FEED** as its item
/// (the pickup removes the item agent), and still the
/// item feed (the drop reservation's end, `inventory_feed`). Fixture:
/// the item id and the picker differ. Fails when the `ItemPickup` push is
/// deleted (no kind event) or replaces the item-feed push (no item event).
#[test]
fn a_pickup_reaches_the_kind_feed_and_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_kind_events();
    let _ = link.take_item_events();
    let m = GameMessage::Item(ItemMessage::Pickup {
        item: 0x4411,
        agent: 9,
    });
    server.deliver(&mirror.encipher_to_client(&m.to_wire().expect("encodes")));
    assert_eq!(
        link.take_kind_events(),
        [KindEvent::ItemPickup { item: 0x4411 }]
    );
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [ItemMessage::Pickup {
                item: 0x4411,
                agent: 9
            }]
        ),
        "{events:?}"
    );
}

/// **`340 LearnSkill` REACHES THE ITEM FEED**
/// (→ the skill tome window). Catches it traced as "no consumer", so a tome's
/// use opens nothing.
#[test]
fn a_tome_use_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let m = GameMessage::Misc(MiscMessage::LearnSkill {
        value: 77,
        bytes: [3, 1],
    });
    server.deliver(&mirror.encipher_to_client(&m.to_wire().expect("encodes")));
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [ItemMessage::Account(MiscMessage::LearnSkill {
                value: 77,
                bytes: [3, 1]
            })]
        ),
        "{events:?}"
    );
}

/// **`122 Hint` AND `123 HintCancel` REACH THE ITEM
/// FEED** (→ the Hint window).
/// Catches them traced as "no consumer", so no hint ever shows.
#[test]
fn a_hint_and_its_cancel_reach_the_item_feed() {
    use eden_network::game::typed::EncodedText;
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let hint = GameMessage::Misc(MiscMessage::Character(CharacterMisc::Hint {
        id: 9,
        texts: [
            EncodedText(vec![0x108, 0x107, 0x41, 0x1]),
            EncodedText(Vec::new()),
            EncodedText(Vec::new()),
        ],
        values: [1, 0, 0, 5000],
        point: 0,
    }));
    let cancel = GameMessage::Misc(MiscMessage::Character(CharacterMisc::HintCancel { id: 9 }));
    for m in [hint, cancel] {
        server.deliver(&mirror.encipher_to_client(&m.to_wire().expect("encodes")));
    }
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [
                ItemMessage::Service(CharacterMisc::Hint { id: 9, .. }),
                ItemMessage::Service(CharacterMisc::HintCancel { id: 9 })
            ]
        ),
        "{events:?}"
    );
}

/// **`212`–`216` REACH THE ITEM FEED** (the Signet of Capture dialog). Catches
/// them traced as "no consumer", so a capture opens nothing.
#[test]
fn the_capture_messages_reach_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let ms = [
        CharacterMisc::Words {
            list: WordList::SkillCaptureBossList,
            words: vec![7],
        },
        CharacterMisc::Words {
            list: WordList::SkillCaptureSkillList,
            words: vec![30, 31],
        },
        CharacterMisc::Signal(CharacterSignal::SkillCaptureBegin),
        CharacterMisc::Signal(CharacterSignal::SkillCaptureCancel),
        CharacterMisc::SkillCaptureComplete {
            values: [31, 5],
            flag: 0,
        },
    ];
    for m in &ms {
        let m = GameMessage::Misc(MiscMessage::Character(m.clone()));
        server.deliver(&mirror.encipher_to_client(&m.to_wire().expect("encodes")));
    }
    let events = link.take_item_events();
    let want: Vec<ItemMessage> = ms.into_iter().map(ItemMessage::Service).collect();
    assert_eq!(events, want);
}

/// **`108 DungeonReward` REACHES THE ITEM FEED** (the Pcons window's dungeon
/// completion). Catches `108` traced as "no consumer", so a finished dungeon
/// never turns the pcons off.
#[test]
fn a_dungeon_reward_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let values = [1, 2, 3];
    let plain = GameMessage::Misc(MiscMessage::Character(CharacterMisc::DungeonReward {
        values,
    }))
    .to_wire()
    .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&plain));
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [ItemMessage::Service(CharacterMisc::DungeonReward {
                values: [1, 2, 3]
            })]
        ),
        "{events:?}"
    );
}

/// **`78 ChallengeMissionReward` REACHES THE ITEM FEED** (the reward
/// screen).
#[test]
fn a_challenge_reward_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let reward = MiscMessage::ChallengeMissionReward { values: [1, 2, 3] };
    let plain = GameMessage::Misc(reward.clone())
        .to_wire()
        .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&plain));
    let events = link.take_item_events();
    assert_eq!(events, [ItemMessage::MissionText(reward)]);
}

/// **THE BATTLE LIST AND THE REGISTRATION REACH THE ITEM FEED** in the
/// order of an answer to `152`, then the refusals.
///
/// Fails without the route's arm.
#[test]
fn the_battle_messages_reach_the_item_feed() {
    use eden_network::game::typed::{BattleEntry, EncodedText};
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let entry = |id, kind| MiscMessage::BattleListEntry {
        entry: BattleEntry {
            id,
            kind,
            name: EncodedText(vec![0x41]),
            values: (0, 8, 0),
        },
        add: false,
    };
    let sent = [
        entry(1, 0),
        entry(2, 5),
        entry(3, 3),
        MiscMessage::BattleListFinalize,
        MiscMessage::BattleRegistered,
        MiscMessage::BattleListRemove { id: 2 },
        MiscMessage::BattleListClear,
        MiscMessage::SelectError { code: 4 },
        MiscMessage::SelectMessage {
            text: EncodedText(vec![0x42]),
        },
        MiscMessage::BattleUnregistered,
        MiscMessage::BattleRegisterError { code: 0x4f },
    ];
    for m in &sent {
        let plain = GameMessage::Misc(m.clone()).to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    }
    assert_eq!(
        link.take_item_events(),
        sent.map(ItemMessage::PartyBattle),
        "whole and in order"
    );
}

/// A tournament's registration and withdrawal (`373`-`375`) reach the item
/// feed: the battle guide shows a tournament by them.
#[test]
fn a_tournament_participation_reaches_the_item_feed() {
    use eden_network::game::typed::EncodedText;
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let takes = |update| MiscMessage::AutoTournParticipate {
        id: 3,
        sub: 1,
        state: 8,
        name: EncodedText(vec![0x41]),
        update,
    };
    let sent = [
        takes(false),
        takes(true),
        MiscMessage::AutoTournParticipateStop { id: 3, sub: 1 },
    ];
    for m in &sent {
        let plain = GameMessage::Misc(m.clone()).to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    }
    assert_eq!(link.take_item_events(), sent.map(ItemMessage::AutoTourn));
}

/// `434 Assign` says who leads after every map load, so it reaches the party
/// feed behind the party it names. Without it a player alone in a guild hall
/// does not count as the leader, and "Guild Battle" sends nothing.
///
/// Fails without the route's arm.
#[test]
fn the_party_assignment_says_who_leads() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_party_events();
    let end = PartyMessage::MembershipEnd { party: 1 };
    for flag in [1, 0] {
        for m in [
            GameMessage::Party(end),
            GameMessage::Misc(MiscMessage::PartyAssign { party: 1, flag }),
        ] {
            let plain = m.to_wire().expect("encodes");
            server.deliver(&mirror.encipher_to_client(&plain));
        }
        assert_eq!(
            link.take_party_events(),
            [end, PartyMessage::Leadership { leader: flag }].map(PartyEvent::Message),
        );
    }
}

/// **`158` AND `431` REACH THE ITEM FEED** (the
/// Objective Timer's `DisplayDialogue` and `DoACompleteZone`). Catches them
/// traced as "no consumer", so no NPC line or zone message reaches a run.
#[test]
fn a_dialogue_and_a_mission_text_reach_the_item_feed() {
    use eden_network::game::typed::{EncodedText, NotifyMessage};
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let words = vec![0x5339, 0xA7BA, 0xC67B, 0x5D81];
    let dialogue = GameMessage::Notify(NotifyMessage::Dialogue {
        agent: 7,
        name: EncodedText(vec![0x41]),
        flag: 1,
        line: EncodedText(words.clone()),
    })
    .to_wire()
    .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&dialogue));
    let zone = GameMessage::Misc(MiscMessage::MissionTextData {
        text: EncodedText(vec![0x8101, 0x2740]),
    })
    .to_wire()
    .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&zone));
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [
                ItemMessage::Dialogue { agent: 7, line: l, .. },
                ItemMessage::MissionText(MiscMessage::MissionTextData { text }),
            ] if l.0 == words && text.0 == [0x8101, 0x2740]
        ),
        "{events:?}"
    );
}

/// **`472` REACHES THE ITEM FEED** (GWToolbox's
/// `kPartyDefeated`, the return on defeat). Catches it traced as "no consumer",
/// so a defeat is never seen.
///
/// Fails without the route's arm.
#[test]
fn a_redirect_offer_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let offer = GameMessage::Misc(MiscMessage::RedirectOffer)
        .to_wire()
        .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&offer));
    let events = link.take_item_events();
    assert_eq!(events, [ItemMessage::RedirectOffer]);
}

/// **`471` REACHES THE ITEM FEED** (the Select Mission dialog's list),
/// missions and options whole.
///
/// Fails without the route's arm.
#[test]
fn a_redirect_list_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let list = GameMessage::Misc(MiscMessage::RedirectList {
        missions: vec![7, 9],
        options: vec![[1, 0x100, 0x200]],
    })
    .to_wire()
    .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&list));
    let events = link.take_item_events();
    assert_eq!(
        events,
        [ItemMessage::RedirectList {
            missions: vec![7, 9],
            options: vec![[1, 0x100, 0x200]],
        }]
    );
}

/// **`476`, `477`, `479`–`482` REACH THE ITEM FEED** (the Party Search
/// window's listings). Catches them traced as "no consumer", so the window
/// never sees a listing change.
///
/// Fails without the route's arm.
#[test]
fn the_party_search_table_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    for m in [
        MiscMessage::SearchPartyCount {
            id: 4,
            party_size: 6,
            hero_count: 2,
        },
        MiscMessage::SearchPartyMode {
            id: 4,
            mode: 1,
            hard_mode: 1,
        },
        MiscMessage::SearchPartyRemove { id: 4 },
        MiscMessage::SearchPartyClient { id: 5 },
        MiscMessage::SearchInvitation {
            from: 5,
            to: 6,
            added: true,
        },
        MiscMessage::SearchInvitation {
            from: 5,
            to: 6,
            added: false,
        },
    ] {
        let plain = GameMessage::Misc(m).to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    }
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [
                ItemMessage::PartySearch(MiscMessage::SearchPartyCount { id: 4, .. }),
                ItemMessage::PartySearch(MiscMessage::SearchPartyMode { id: 4, .. }),
                ItemMessage::PartySearch(MiscMessage::SearchPartyRemove { id: 4 }),
                ItemMessage::PartySearch(MiscMessage::SearchPartyClient { id: 5 }),
                ItemMessage::PartySearch(MiscMessage::SearchInvitation {
                    from: 5,
                    to: 6,
                    added: true,
                }),
                ItemMessage::PartySearch(MiscMessage::SearchInvitation {
                    from: 5,
                    to: 6,
                    added: false,
                }),
            ]
        ),
        "{events:?}"
    );
}

/// `314 Customize` (the merchant's customised items)
/// and `176 PartyInfo` (the Party Search window's local rows) reach the
/// item feed. Fails without the `314` arm, or with `176` out of the service
/// list.
#[test]
fn customize_and_party_info_reach_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    for m in [
        MiscMessage::ItemCustomize {
            item: 9,
            name: eden_network::game::typed::EncodedText(vec![0x41]),
        },
        MiscMessage::Character(CharacterMisc::PartyInfo { party: 3, value: 4 }),
    ] {
        let plain = GameMessage::Misc(m).to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    }
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [
                ItemMessage::ItemCustomize { item: 9, .. },
                ItemMessage::Service(CharacterMisc::PartyInfo { party: 3, value: 4 }),
            ]
        ),
        "{events:?}"
    );
}

/// `170`, `62` and `90` reach the item feed in wire
/// order (the party's team agents apply them as the client does), and
/// `62` still reaches the agent feed. Fails when the `62` / `90` push is
/// dropped.
#[test]
fn team_display_and_blanks_reach_the_item_feed_in_wire_order() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let _ = link.take_agent_events();
    for m in [
        GameMessage::Misc(MiscMessage::Character(CharacterMisc::TeamDisplay {
            agent: 7,
            values: [0x10, 0],
        })),
        GameMessage::AgentBlank {
            agent: eden_network::game::typed::AgentId(7),
        },
        GameMessage::PlayerBlank { player_number: 3 },
        GameMessage::AgentDestroy {
            agent: eden_network::game::typed::AgentId(7),
        },
    ] {
        let plain = m.to_wire().expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    }
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [
                ItemMessage::Service(CharacterMisc::TeamDisplay { agent: 7, .. }),
                ItemMessage::BlankAgent { agent: 7 },
                ItemMessage::ClassPlayerBlank { player: 3 },
                ItemMessage::AgentDestroyed { agent: 7 },
            ]
        ),
        "{events:?}"
    );
    assert!(
        link.take_agent_events()
            .iter()
            .any(|e| matches!(e, AgentEvent::Blank { agent: 7 })),
        "the agent feed keeps 62"
    );
}

/// `14 SendText` (the game server's system text)
/// reaches the item feed with its four fields. Catches the arm dropped.
#[test]
fn a_game_system_text_reaches_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    let text = eden_network::game::typed::SystemText::new(
        0x1c,
        3,
        ChatText(vec![0x41, 0x42]),
        ChatText(vec![0x43]),
    );
    let plain = GameMessage::SystemText(text.clone())
        .to_wire()
        .expect("encodes");
    server.deliver(&mirror.encipher_to_client(&plain));
    let events = link.take_item_events();
    assert_eq!(events, [ItemMessage::SystemText(text)]);
}

/// `178 PetAdd` / `179 PetRemove` (the party window's
/// pets) reach the item feed. Fails with both out of the service list.
#[test]
fn pet_add_and_remove_reach_the_item_feed() {
    let (link, server, mut mirror, _mock, _) = loaded_over_mock();
    let _ = link.take_item_events();
    for m in [
        CharacterMisc::PetAdd {
            owner: 5,
            pet: 6,
            name: eden_network::game::typed::EncodedText(vec![0x41]),
            values: [1, 2],
            mode: 0,
        },
        CharacterMisc::PetRemove { agent: 6 },
    ] {
        let plain = GameMessage::Misc(MiscMessage::Character(m))
            .to_wire()
            .expect("encodes");
        server.deliver(&mirror.encipher_to_client(&plain));
    }
    let events = link.take_item_events();
    assert!(
        matches!(
            events.as_slice(),
            [
                ItemMessage::Service(CharacterMisc::PetAdd {
                    owner: 5,
                    pet: 6,
                    ..
                }),
                ItemMessage::Service(CharacterMisc::PetRemove { agent: 6 }),
            ]
        ),
        "{events:?}"
    );
}
