//! The real adapters end to end over **loopback TCP** (every
//! listener is `127.0.0.1`, every refused host `.invalid` or TEST-NET): the
//! session flow signs in against `eden-account`'s `MockAuthServer`, plays, joins
//! `eden_network`'s mock game server through `GameLink`, builds the drawn
//! world from the agent feed, and sends the view's stall notices on the game
//! link.
//!
//! The servers are test threads; the client is `step`, the worker's own
//! pass, driven on a synthetic frame clock so the stall is deterministic.
//! The game mock comes through `eden_link::mock`; `eden_account` is a
//! dev-dependency only (eden-cli's manifest says why).

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eden_account::crypto::{
    CLIENT_KEY_BLOB_LEN, DhParams, KeyExchange, PrivateExponent, SessionCiphers,
};
use eden_account::mock::{MockAuthServer, MockCharacter, MockScript, synthetic_summary};
use eden_account::msg::{ComputerName, Guid, MachineId, UserName};
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::session::LinkConfig;
use eden_client::session::flow::mock::{MockPortal, MockPortalScript};
use eden_client::session::flow::{
    AuthTransport, Flow, FlowStage, GAME_LEAVE_WAIT, GameIoError, GameTransport, LinkIoError,
    LoginName, SystemClock,
};
use eden_client::session::play::GameHandoff;
use eden_client::world::{NoGround, StallNotice};
use eden_core::Password;
use eden_link::mock::{MockGameServer, MockScript as GameScript, ServerOut};
use eden_link::net::{FileTransport, NetAddress, NetworkError, tcp_transport};
use eden_network::game::CtosOpcode;
use eden_network::game::ctos::CTOS_DISCONNECT;
use eden_network::game::typed::{
    ChatText, CommChannel, EncodedText, GameMessage, ItemMessage, MissionMessage, Redirect,
    SYSTEM_SENDER_SLOT,
};
use eden_network::transport::{BoxFuture, ConnectionId, SocketNotifySink};

use super::adapters::{GameInputs, LinkGame, StreamAuth};
use super::session_world::SessionWorld;
use super::step;
use super::world_feed::WorldFeed;
use crate::chat_feed::{ChatFeedItem, ChatInbox};

/// One sentinel build id for the portal, auth and game headers alike.
const BUILD_ID: u32 = eden_client::session::flow::mock::MOCK_BUILD_ID;
/// The game mock's key mask (its script default; invented).
const GAME_MASK: [u8; 20] = [0x5A; 20];
/// The chat line's units (invented).
const CHAT_UNIT: u16 = 0x7A7A;
/// The chat line's channel: 10, a system notice.
const CHAT_CHANNEL: u8 = 10;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("runtime")
}

/// A loopback-only transport (`None`: no permit).
fn transport(rt: &tokio::runtime::Runtime) -> Arc<dyn FileTransport> {
    let _entered = rt.enter();
    tcp_transport(None).expect("inside a runtime")
}

// --- the servers ----------------------------------------------------------------

/// Sets the servers' stop flag when the test ends, passed or panicked.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Accepts one client, polling `stop`.
fn accept(listener: &TcpListener, stop: &AtomicBool) -> Option<TcpStream> {
    listener.set_nonblocking(true).expect("nonblocking");
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((sock, _)) => {
                sock.set_nonblocking(false).expect("blocking");
                sock.set_read_timeout(Some(Duration::from_millis(5)))
                    .expect("timeout");
                return Some(sock);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(_) => return None,
        }
    }
    None
}

/// One read: `Some(bytes)` (maybe empty on a timeout), `None` on close.
fn read(sock: &mut TcpStream) -> Option<Vec<u8>> {
    let mut buf = [0u8; 8192];
    match sock.read(&mut buf) {
        Ok(0) => None,
        Ok(n) => Some(buf[..n].to_vec()),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Some(Vec::new())
        }
        Err(_) => None,
    }
}

/// The auth mock behind a listener. `strict_order` is off: TCP may merge
/// writes at the reader (the mock's docs); the reads are checked here.
fn serve_auth(
    listener: TcpListener,
    script: MockScript,
    stop: Arc<AtomicBool>,
) -> JoinHandle<MockAuthServer> {
    std::thread::spawn(move || {
        let mut mock = MockAuthServer::new(script);
        let Some(mut sock) = accept(&listener, &stop) else {
            return mock;
        };
        while !stop.load(Ordering::SeqCst) {
            let Some(bytes) = read(&mut sock) else { break };
            if !bytes.is_empty() && mock.feed(&bytes).is_err() {
                break;
            }
            let out = mock.take_outbound();
            if !out.is_empty() && sock.write_all(&out).is_err() {
                break;
            }
        }
        mock
    })
}

/// The server's RC4 pair, keyed as the client keys its own
/// (`eden_link::game`'s test `Mirror`).
fn game_ciphers() -> SessionCiphers {
    let params = DhParams::from_client_key_blob(&game_key_blob()).expect("a legal blob");
    KeyExchange::start(&params, &game_exponent()).accept_server_mask(&GAME_MASK)
}

struct GameServer {
    ticks: Sender<u32>,
    /// Extra server messages, plaintext wire bytes (`GameMessage::to_wire`),
    /// sent after the next read.
    say: Sender<Vec<u8>>,
    received: Arc<Mutex<Vec<u16>>>,
    /// The fields of its `145`s and `148`s (`MockGameServer::languages`).
    languages: Arc<Mutex<Vec<Vec<u8>>>>,
    join: JoinHandle<()>,
}

/// `eden_network`'s mock game server behind a listener: cleartext until the
/// key frame, RC4 after; `ticks` advance its instance clock, `say` sends
/// messages the script does not.
fn serve_game(listener: TcpListener, stop: Arc<AtomicBool>) -> GameServer {
    serve_game_with(listener, stop, GameScript::default().map_file_id)
}

/// [`serve_game`] whose `405` names `map_file_id`.
fn serve_game_with(listener: TcpListener, stop: Arc<AtomicBool>, map_file_id: u32) -> GameServer {
    let stopped = Arc::clone(&stop);
    serve_game_on(move || accept(&listener, &stopped), stop, map_file_id)
}

/// [`serve_game_with`] for the client `accepted` gives.
fn serve_game_on(
    accepted: impl FnOnce() -> Option<TcpStream> + Send + 'static,
    stop: Arc<AtomicBool>,
    map_file_id: u32,
) -> GameServer {
    let (ticks, tick_rx): (Sender<u32>, Receiver<u32>) = channel();
    let (say, say_rx): (Sender<Vec<u8>>, Receiver<Vec<u8>>) = channel();
    let received = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&received);
    let languages = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&languages);
    let join = std::thread::spawn(move || {
        let mut mock = MockGameServer::new(GameScript {
            build_id: BUILD_ID,
            key_mask: GAME_MASK,
            map_file_id,
            ..GameScript::default()
        });
        let mut ciphers = game_ciphers();
        let mut keyed = false;
        let Some(mut sock) = accepted() else {
            return;
        };
        while !stop.load(Ordering::SeqCst) {
            let Some(bytes) = read(&mut sock) else { break };
            let mut outs = Vec::new();
            for (i, byte) in bytes.iter().enumerate() {
                if keyed {
                    let mut rest = bytes[i..].to_vec();
                    ciphers.encrypt_outbound(&mut rest);
                    outs.extend(mock.receive(&rest).expect("the mock accepts"));
                    break;
                }
                let out = mock.receive(&[*byte]).expect("the mock accepts");
                keyed = out.iter().any(|o| matches!(o, ServerOut::Clear(_)));
                outs.extend(out);
            }
            while let Ok(ms) = tick_rx.try_recv() {
                outs.push(ServerOut::Plain(mock.tick(ms).expect("tick")));
            }
            while let Ok(bytes) = say_rx.try_recv() {
                outs.push(ServerOut::Plain(bytes));
            }
            for out in outs {
                let bytes = match out {
                    ServerOut::Clear(bytes) => bytes,
                    ServerOut::Plain(mut bytes) => {
                        ciphers.decrypt_inbound(&mut bytes);
                        bytes
                    }
                };
                if sock.write_all(&bytes).is_err() {
                    return;
                }
            }
            *told.lock().expect("lock") = mock.languages().to_vec();
            *seen.lock().expect("lock") = mock.received().to_vec();
            // A server answers the client's leave by closing.
            if mock.received().last() == Some(&CTOS_DISCONNECT) {
                break;
            }
        }
    });
    GameServer {
        ticks,
        say,
        received,
        languages,
        join,
    }
}

// --- the client's inputs (invented) ------------------------------------------------

fn game_key_blob() -> [u8; CLIENT_KEY_BLOB_LEN] {
    let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
    blob[0..4].copy_from_slice(&1u32.to_le_bytes());
    blob[4..8].copy_from_slice(&4u32.to_le_bytes());
    blob[8..72].copy_from_slice(&[0xFF; 64]);
    blob[72..136].copy_from_slice(&[0x02; 64]);
    blob
}

fn game_exponent() -> PrivateExponent {
    PrivateExponent::new([0x11; 64])
}

fn game_inputs() -> GameInputs {
    GameInputs {
        build_id: BUILD_ID,
        key_blob: game_key_blob(),
        exponent: Box::new(|| Some(game_exponent())),
    }
}

fn link_config() -> LinkConfig {
    LinkConfig {
        build_id: BUILD_ID,
        key_blob: MockAuthServer::client_key_blob(),
        exponent: PrivateExponent::new([0x5B; 64]),
        user_name: UserName::new("Wyatt".to_owned()),
        computer_name: ComputerName::new("Wyatt-PC".to_owned()),
        machine_id: MachineId::new(Guid::new([0xCD; 16])),
        motd_crc: 0,
        language: 0,
        login_character: None,
    }
}

fn auth_script(game_port: u16) -> MockScript {
    MockScript {
        characters: vec![MockCharacter {
            name: "Synthetic Alpha".to_owned(),
            guid: [0x44; 16],
            summary: synthetic_summary(449),
        }],
        redirect: (0x1234_5678, [127, 0, 0, 1], game_port, 0xdead_beef),
        strict_order: false,
        ..MockScript::default()
    }
}

type LoopbackFlow = Flow<MockPortal, StreamAuth, LinkGame, SystemClock>;

/// `step` at `now` until `done`, with real time for the sockets (≤ 10 s).
fn later(at: Instant, ms: u64) -> Instant {
    at.checked_add(Duration::from_millis(ms))
        .expect("representable")
}

fn drive(
    flow: &mut LoopbackFlow,
    world: &mut WorldFeed,
    now: Instant,
    done: impl Fn(&LoopbackFlow, &WorldFeed) -> bool,
) -> bool {
    let deadline = later(Instant::now(), 10_000);
    while Instant::now() < deadline {
        let _ = step(flow, world, now);
        if done(flow, world) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

fn wait_for(received: &Mutex<Vec<u16>>, opcode: u16) -> bool {
    let deadline = later(Instant::now(), 10_000);
    while Instant::now() < deadline {
        if received.lock().expect("lock").contains(&opcode) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// Character Select: `CtoS 8` reaches the server, which closes; the flow
/// follows the close (not the wait) back to character select on the same
/// account link.
fn leave_to_char_select(
    flow: &mut LoopbackFlow,
    world: &mut WorldFeed,
    now: Instant,
    game_server: &GameServer,
) {
    let leaving = Instant::now();
    flow.leave_world().expect("the world admits a leave");
    assert!(
        drive(flow, world, now, |f, _| f.stage() == FlowStage::CharSelect),
        "{:?}",
        flow.stage()
    );
    assert!(wait_for(&game_server.received, CTOS_DISCONNECT));
    assert!(
        leaving.elapsed() < GAME_LEAVE_WAIT,
        "the server's close ended the leave, not the wait"
    );
}

/// A `93` chunk and a `94` finalize on the wire reach the UI
/// end of `LinkGame::chat_inbox()` as one message, once.
fn chat_reaches_the_inbox(
    flow: &mut LoopbackFlow,
    world: &mut WorldFeed,
    now: Instant,
    game_server: &GameServer,
    chat: &ChatInbox,
) {
    for message in [
        GameMessage::ChatChunk(ChatText(vec![CHAT_UNIT; 2])),
        GameMessage::ChatFinalize {
            player: SYSTEM_SENDER_SLOT,
            channel: CommChannel(CHAT_CHANNEL),
        },
    ] {
        game_server
            .say
            .send(message.to_wire().expect("encodes"))
            .expect("say");
    }
    // The player rows (`89`) the feed carried with it, in order.
    let rows = std::cell::RefCell::new(Vec::new());
    let heard = std::cell::RefCell::new(Vec::new());
    assert!(
        drive(flow, world, now, |_, _| {
            for item in chat.take_feed() {
                match item {
                    ChatFeedItem::Message(message) => heard.borrow_mut().push(message),
                    row => rows.borrow_mut().push(row),
                }
            }
            !heard.borrow().is_empty()
        }),
        "the chat reached the inbox"
    );
    let heard = heard.into_inner();
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].text, ChatText(vec![CHAT_UNIT; 2]));
    assert_eq!(heard[0].channel, CommChannel(CHAT_CHANNEL));
    assert!(chat.take().is_empty(), "delivered once");
    // The mock's `89` row reached the feed ahead of the message, so
    // a `94`/`97` sender in its slot is named.
    assert!(
        rows.into_inner()
            .iter()
            .any(|row| matches!(row, ChatFeedItem::Player { slot: MOCK_PLAYER_SLOT, name } if !name.is_empty())),
        "the mock's player row reached the chat feed"
    );
}

/// The mock game server's player-table slot (its `89`, `PLAYER_MODEL_ID`).
const MOCK_PLAYER_SLOT: u16 = 1;

/// The link's poll files the class records (`86`/`89`) into
/// its own world's kinds, so every created agent's tag draws as something.
fn kinds_reach_the_links_world(
    flow: &mut LoopbackFlow,
    world: &mut WorldFeed,
    now: Instant,
    session: &SessionWorld,
) {
    let known = |_: &LoopbackFlow, w: &WorldFeed| {
        let kinds = session.snapshot(&NoGround).map(|f| f.kinds);
        let agents = w.snapshot().agents;
        agents.len() == 3
            && kinds.is_some_and(|k| agents.iter().all(|a| k.get(a.model_id).is_some()))
    };
    assert!(
        drive(flow, world, now, known),
        "a created agent's class record never reached the link's kinds"
    );
}

// --- the tests ----------------------------------------------------------------------

/// Login → auth over TCP → the mock's roster → Play → `AtoC 9` naming the
/// loopback game server → `GameLink` loads the map → agents in the drawn
/// world → a silent server draws `CtoS 12`, its next `Advance` `CtoS 13`.
#[test]
fn the_real_adapters_run_the_flow_over_loopback_into_a_moving_world() {
    let rt = runtime();
    let transport = transport(&rt);
    let stop = Arc::new(AtomicBool::new(false));
    // A failed assertion must still stop the server threads.
    let _stop_on_exit = StopOnDrop(Arc::clone(&stop));
    let auth_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let game_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let auth_port = auth_listener.local_addr().expect("addr").port();
    let game_port = game_listener.local_addr().expect("addr").port();
    let auth_server = serve_auth(auth_listener, auth_script(game_port), Arc::clone(&stop));
    let game_server = serve_game(game_listener, Arc::clone(&stop));

    let game = LinkGame::new(Arc::clone(&transport), rt.handle().clone(), game_inputs());
    let chat = game.chat_inbox();
    let session = game.session_world();
    let mut flow: LoopbackFlow = Flow::new(
        MockPortal::new(MockPortalScript::default()),
        StreamAuth::new(
            Arc::clone(&transport),
            NetAddress::new("127.0.0.1".to_owned(), auth_port),
        ),
        game,
        SystemClock,
        Box::new(|| Ok(link_config())),
    );
    let mut world = WorldFeed::default();
    let t0 = Instant::now();

    flow.sign_in(
        LoginName::new("someone@example.invalid".to_owned()),
        Password::new("eden".to_owned()),
    )
    .expect("sign-in");
    assert!(
        drive(&mut flow, &mut world, t0, |f, _| f.stage()
            == FlowStage::CharSelect),
        "{:?}",
        flow.stage()
    );
    flow.play(0).expect("play");
    assert!(
        drive(&mut flow, &mut world, t0, |f, w| {
            matches!(f.stage(), FlowStage::InWorld(_)) && w.snapshot().agents.len() == 3
        }),
        "{:?}",
        flow.stage()
    );
    let FlowStage::InWorld(entry) = flow.stage() else {
        unreachable!("driven into the world")
    };
    assert_eq!(entry.map_file_id, 214_476, "the mock's 405");
    kinds_reach_the_links_world(&mut flow, &mut world, t0, &session);

    // The server says nothing: 1250 ms of frames later the view stalls.
    let stalled = StallNotice::Stalled.opcode();
    let resumed_op = StallNotice::Resumed.opcode();
    let mut now = t0;
    for _ in 0..100 {
        now = later(now, 16);
        let _ = step(&mut flow, &mut world, now);
    }
    assert!(
        wait_for(&game_server.received, stalled),
        "CtoS 12 reached the server"
    );
    assert!(
        !game_server
            .received
            .lock()
            .expect("lock")
            .contains(&resumed_op)
    );

    // An `Advance` comes back: the next frames resume.
    game_server.ticks.send(100).expect("tick");
    let resumed = drive(&mut flow, &mut world, now, |_, _| {
        game_server
            .received
            .lock()
            .expect("lock")
            .contains(&resumed_op)
    });
    // `drive` holds `now`; a resume needs frames, so step on if it has not.
    if !resumed {
        for _ in 0..50 {
            now = later(now, 16);
            let _ = step(&mut flow, &mut world, now);
        }
    }
    assert!(
        wait_for(&game_server.received, resumed_op),
        "CtoS 13 reached the server"
    );
    assert!(matches!(flow.stage(), FlowStage::InWorld(_)));

    chat_reaches_the_inbox(&mut flow, &mut world, now, &game_server, &chat);
    leave_to_char_select(&mut flow, &mut world, now, &game_server);

    flow.sign_out();
    stop.store(true, Ordering::SeqCst);
    let auth = auth_server.join().expect("auth server");
    game_server.join.join().expect("game server");
    // One build id on both wires: the auth header, and the game header the
    // mock game server accepted (it refuses another build).
    assert_eq!(auth.header().map(|h| h[1]), Some(BUILD_ID));
    // Wire pins: the retail order and the load's three requests are the values
    // under test.
    let opcodes: Vec<u16> = auth.received().iter().map(|m| m.opcode).collect();
    assert_eq!(&opcodes[..5], [1, 2, 0, 35, 56], "{opcodes:?}");
    assert!(opcodes.contains(&41), "{opcodes:?}");
    let game = game_server.received.lock().expect("lock").clone();
    assert_eq!(&game[..3], [145, 136, 144], "{game:?}");
}

/// A map whose load, agents and equipment have all arrived before the
/// worker looks at the link once: its player stands there dressed, and its
/// people keep their own names. **Fails if** entering the map forgets what
/// the same link already told of it.
#[test]
fn a_player_whose_equipment_came_with_the_map_is_dressed() {
    use eden_client::agent_model::AgentKind;
    use eden_client::inventory::ItemData;
    use eden_network::game::typed::AgentId;
    /// The mock's player and its first NPC, whose own name (`155`) is not
    /// its class's.
    const PLAYER: u32 = 11;
    const NPC: u32 = 101;
    /// A chest item (invented) in the char slots' fifth place, and its piece.
    const CHEST: u32 = 0xd0;
    const PIECE: u32 = 0x294;
    let rt = runtime();
    let transport = transport(&rt);
    let stop = Arc::new(AtomicBool::new(false));
    let _stop_on_exit = StopOnDrop(Arc::clone(&stop));
    let auth_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let game_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let auth_port = auth_listener.local_addr().expect("addr").port();
    let game_port = game_listener.local_addr().expect("addr").port();
    let auth_server = serve_auth(auth_listener, auth_script(game_port), Arc::clone(&stop));

    let game = LinkGame::new(Arc::clone(&transport), rt.handle().clone(), game_inputs());
    let session = game.session_world();
    let mut flow: LoopbackFlow = Flow::new(
        MockPortal::new(MockPortalScript::default()),
        StreamAuth::new(
            Arc::clone(&transport),
            NetAddress::new("127.0.0.1".to_owned(), auth_port),
        ),
        game,
        SystemClock,
        Box::new(|| Ok(link_config())),
    );
    let mut world = WorldFeed::default().sharing(session.clone());
    let now = Instant::now();
    flow.sign_in(
        LoginName::new("someone@example.invalid".to_owned()),
        Password::new("eden".to_owned()),
    )
    .expect("sign-in");
    assert!(drive(&mut flow, &mut world, now, |f, _| f.stage()
        == FlowStage::CharSelect));
    flow.play(0).expect("play");

    // The worker rests from the moment the link is up until the server has
    // said everything and the link has answered the ping after it.
    game_listener.set_nonblocking(true).expect("nonblocking");
    let client = std::cell::RefCell::new(None);
    assert!(drive(&mut flow, &mut world, now, |_, _| {
        let mut client = client.borrow_mut();
        if client.is_none() {
            *client = game_listener.accept().ok().map(|(sock, _)| sock);
        }
        client.is_some()
    }));
    let client = client.into_inner().expect("a client");
    client.set_nonblocking(false).expect("blocking");
    client
        .set_read_timeout(Some(Duration::from_millis(5)))
        .expect("timeout");
    let server = serve_game_on(
        move || Some(client),
        Arc::clone(&stop),
        GameScript::default().map_file_id,
    );
    assert!(wait_for(&server.received, CtosOpcode::ReadyToPlay.code()));
    for message in [
        GameMessage::EquipInitPlayer {
            agent: AgentId(PLAYER),
            slots: [0, 0, 0, 0, CHEST, 0, 0, 0, 0],
        },
        GameMessage::PingRequest,
    ] {
        let bytes = message.to_wire().expect("encodes");
        server.say.send(bytes).expect("say");
    }
    assert!(wait_for(&server.received, CtosOpcode::PingReply.code()));

    session.insert_items([(
        CHEST,
        ItemData {
            file_id: 0x8000_0000 | PIECE,
            flags: 0x3000_1106,
            ..ItemData::default()
        },
    )]);
    assert!(
        drive(&mut flow, &mut world, now, |_, w| w.snapshot().agents.len()
            == 3),
        "{:?}",
        flow.stage()
    );
    let worn = match session.agent_kind(PLAYER) {
        Some(AgentKind::Player { worn, .. }) => worn.iter().map(|w| u32::from(w.item_id)).collect(),
        _ => Vec::new(),
    };
    let model = session.with_world(|w| w.identity(eden_client::world::AgentId(NPC)));
    let (model, _, _) = model.flatten().expect("the NPC stands there");
    let class_name = session.class_info(model).expect("its class").1;
    assert!(class_name.is_some());
    assert_eq!(
        (worn, session.coded_name(NPC) != class_name),
        (vec![PIECE], true),
        "the player's armour, the NPC's own name"
    );

    flow.sign_out();
    stop.store(true, Ordering::SeqCst);
    let _ = auth_server.join().expect("auth server");
    server.join.join().expect("game server");
}

/// `StoC 421` in the world over loopback: the old
/// server gets `CtoS 8`, the client joins the redirect's address (a second
/// loopback server) with no account-link message, and the world is entered
/// again at the next instance's map; character select still works after.
#[test]
fn a_redirect_moves_the_world_to_the_next_instance_over_loopback() {
    /// The next instance's `405` map file (invented).
    const NEXT_FILE: u32 = 292_251;
    /// Invented tokens for the next connect.
    const TOKENS: (u32, u32) = (0x0BAD_F00D, 0x0C0F_FEE0);
    let rt = runtime();
    let transport = transport(&rt);
    let stop = Arc::new(AtomicBool::new(false));
    let _stop_on_exit = StopOnDrop(Arc::clone(&stop));
    let bind = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let (auth_listener, first_listener, next_listener) = (bind(), bind(), bind());
    let port = |l: &TcpListener| l.local_addr().expect("addr").port();
    let (auth_port, first_port, next_port) = (
        port(&auth_listener),
        port(&first_listener),
        port(&next_listener),
    );
    let auth_server = serve_auth(auth_listener, auth_script(first_port), Arc::clone(&stop));
    let first = serve_game(first_listener, Arc::clone(&stop));
    let next = serve_game_with(next_listener, Arc::clone(&stop), NEXT_FILE);
    // The old link's RST waits for the old server's read of `CtoS 8`.
    let transport: Arc<dyn FileTransport> = Arc::new(HoldClose::new(
        transport,
        vec![(first_port, Arc::clone(&first.received))],
    ));

    let mut flow: LoopbackFlow = Flow::new(
        MockPortal::new(MockPortalScript::default()),
        StreamAuth::new(
            Arc::clone(&transport),
            NetAddress::new("127.0.0.1".to_owned(), auth_port),
        ),
        LinkGame::new(transport, rt.handle().clone(), game_inputs()),
        SystemClock,
        Box::new(|| Ok(link_config())),
    )
    .with_language(3);
    let mut world = WorldFeed::default();
    let now = Instant::now();
    flow.sign_in(
        LoginName::new("someone@example.invalid".to_owned()),
        Password::new("eden".to_owned()),
    )
    .expect("sign-in");
    assert!(drive(&mut flow, &mut world, now, |f, _| f.stage()
        == FlowStage::CharSelect));
    flow.play(0).expect("play");
    assert!(drive(&mut flow, &mut world, now, |f, _| matches!(
        f.stage(),
        FlowStage::InWorld(_)
    )));
    // A change in the game is told; 7 is not, and the next load names 0.
    flow.set_language(5);
    flow.set_language(7);
    assert!(
        wait_for(&first.received, CtosOpcode::SetLanguage.code()),
        "CtoS 148 reached the server"
    );

    let to = Redirect::to_v4(
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, next_port),
        TOKENS.0,
        TOKENS.1,
    );
    first
        .say
        .send(GameMessage::Redirect(to).to_wire().expect("encodes"))
        .expect("say");
    assert!(
        drive(&mut flow, &mut world, now, |f, _| matches!(
            f.stage(),
            FlowStage::InWorld(e) if e.map_file_id == NEXT_FILE
        )),
        "{:?}",
        flow.stage()
    );
    // Retail's `CtoS 8` on the old link after the `421`, said by `eden-network`'s session as the redirect arrives.
    assert!(
        wait_for(&first.received, CTOS_DISCONNECT),
        "CtoS 8 on the old link"
    );
    leave_to_char_select(&mut flow, &mut world, now, &next);

    flow.sign_out();
    stop.store(true, Ordering::SeqCst);
    let auth = auth_server.join().expect("auth server");
    first.join.join().expect("first game server");
    next.join.join().expect("next game server");
    let languages = |server: &Mutex<Vec<Vec<u8>>>| server.lock().expect("lock").clone();
    assert_eq!(languages(&first.languages), [vec![3, 0], vec![5]]);
    assert_eq!(languages(&next.languages), [vec![0, 0]]);
    let forty_ones = auth.received().iter().filter(|m| m.opcode == 41).count();
    assert_eq!(forty_ones, 1, "the redirect asked the account link nothing");
}

/// A transport whose close of a link to one of `held` (a server port and
/// what that mock server has read) waits until that server has read `CtoS
/// 8` — at most [`wait_for`]'s 10 s, then it closes anyway and the test's own
/// wait fails.
///
/// The client closes a left link with zero linger, an RST, as retail's is
/// (`eden_network`'s `TcpTransport::disconnect`), right after its `CtoS 8`.
/// A reset discards what the peer has not read yet (Windows: the next `recv`
/// is `WSAECONNRESET`, 10054), so a mock server thread a loaded machine
/// schedules late never sees the `CtoS 8` the client did send. Holding the
/// close until the server has read it makes "the client said `CtoS 8` before
/// it closed" a deterministic check; the wire order is unchanged.
struct HoldClose {
    inner: Arc<dyn FileTransport>,
    held: Vec<(u16, Received)>,
    /// The open connections to a held port, with that server's record.
    conns: Mutex<Vec<(ConnectionId, Received)>>,
}

/// A mock server's record of the opcodes it read.
type Received = Arc<Mutex<Vec<u16>>>;

impl HoldClose {
    fn new(inner: Arc<dyn FileTransport>, held: Vec<(u16, Received)>) -> Self {
        Self {
            inner,
            held,
            conns: Mutex::new(Vec::new()),
        }
    }
}

impl std::fmt::Debug for HoldClose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HoldClose").finish_non_exhaustive()
    }
}

impl FileTransport for HoldClose {
    fn connect(
        &self,
        addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>> {
        let record = self
            .held
            .iter()
            .find(|(port, _)| *port == addr.port)
            .map(|(_, seen)| Arc::clone(seen));
        Box::pin(async move {
            let conn = self.inner.connect(addr, notify).await?;
            if let Some(seen) = record {
                self.conns.lock().expect("lock").push((conn, seen));
            }
            Ok(conn)
        })
    }

    fn send(&self, conn: ConnectionId, bytes: &[u8]) -> Result<(), NetworkError> {
        self.inner.send(conn, bytes)
    }

    fn disconnect(&self, conn: ConnectionId) {
        let seen = {
            let mut conns = self.conns.lock().expect("lock");
            conns
                .iter()
                .position(|(c, _)| *c == conn)
                .map(|at| conns.swap_remove(at).1)
        };
        let Some(seen) = seen else {
            self.inner.disconnect(conn);
            return;
        };
        // Off the caller's thread: the close can come from the runtime's one
        // worker, which also runs the writer that must still send `CtoS 8`.
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            let _read = wait_for(&seen, CTOS_DISCONNECT);
            inner.disconnect(conn);
        });
    }

    fn set_nagling(&self, conn: ConnectionId, on: bool) {
        self.inner.set_nagling(conn, on);
    }
}

/// How long [`LateConnect`] holds the hall server's connect: far past any
/// frame (a SYN the peer drops is ~21 s of retries on Windows).
const HALL_CONNECT_HELD: Duration = Duration::from_millis(600);
/// The longest one worker pass may take while that connect is held.
const STEP_BOUND: Duration = Duration::from_millis(250);

/// The loopback transport, its connects to `held_port` landing only after
/// [`HALL_CONNECT_HELD`]: a redirect target that answers late.
#[derive(Debug)]
struct LateConnect {
    inner: Arc<dyn FileTransport>,
    held_port: u16,
}

impl FileTransport for LateConnect {
    fn connect(
        &self,
        addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>> {
        let late = addr.port == self.held_port;
        Box::pin(async move {
            if late {
                tokio::time::sleep(HALL_CONNECT_HELD).await;
            }
            self.inner.connect(addr, notify).await
        })
    }

    fn send(&self, conn: ConnectionId, bytes: &[u8]) -> Result<(), NetworkError> {
        self.inner.send(conn, bytes)
    }

    fn disconnect(&self, conn: ConnectionId) {
        self.inner.disconnect(conn);
    }

    fn set_nagling(&self, conn: ConnectionId, on: bool) {
        self.inner.set_nagling(conn, on);
    }
}

/// Observing, the
/// guild window's hall travel. The observer instance (a `421` from the
/// outpost, as `CtoS 142`'s answer) gets `CtoS
/// 176`; its server answers `473 RedirectState` then `421` to the hall,
/// and the hall's connect lands late. Every worker pass stays under
/// [`STEP_BOUND`] while it is held (the pass that takes the `421` does not
/// `block_on` the whole dial), and the hall loads after it lands; the observer
/// server got `CtoS 8`.
#[test]
#[allow(clippy::too_many_lines, reason = "one scenario, in the order it runs")]
fn a_hall_travel_while_observing_never_holds_the_pump_on_the_connect() {
    /// The observed match's and the hall's `405` map files (invented).
    const OBSERVED_FILE: u32 = 292_251;
    const HALL_FILE: u32 = 287_493;
    /// Invented tokens for both redirects.
    const TOKENS: (u32, u32) = (0x0BAD_F00D, 0x0C0F_FEE0);
    /// `473`'s fields as Enter Mission has them (`{2, 1, ""}`); assumed the
    /// same for the hall travel.
    const REDIRECT_STATE: (u8, u8) = (2, 1);
    /// `176`'s `int`: the guild window's (`TRAVEL_FLAG`).
    const HALL_FLAG: u8 = 1;
    let rt = runtime();
    let stop = Arc::new(AtomicBool::new(false));
    let _stop_on_exit = StopOnDrop(Arc::clone(&stop));
    let bind = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let (auth_listener, first_listener, observed_listener, hall_listener) =
        (bind(), bind(), bind(), bind());
    let port = |l: &TcpListener| l.local_addr().expect("addr").port();
    let (auth_port, first_port, observed_port, hall_port) = (
        port(&auth_listener),
        port(&first_listener),
        port(&observed_listener),
        port(&hall_listener),
    );
    let auth_server = serve_auth(auth_listener, auth_script(first_port), Arc::clone(&stop));
    let first = serve_game(first_listener, Arc::clone(&stop));
    let observed = serve_game_with(observed_listener, Arc::clone(&stop), OBSERVED_FILE);
    let hall = serve_game_with(hall_listener, Arc::clone(&stop), HALL_FILE);
    // The observer link's RST waits for its server's read of `CtoS 8`.
    let transport: Arc<dyn FileTransport> = Arc::new(HoldClose::new(
        Arc::new(LateConnect {
            inner: transport(&rt),
            held_port: hall_port,
        }),
        vec![(observed_port, Arc::clone(&observed.received))],
    ));

    let mut flow: LoopbackFlow = Flow::new(
        MockPortal::new(MockPortalScript::default()),
        StreamAuth::new(
            Arc::clone(&transport),
            NetAddress::new("127.0.0.1".to_owned(), auth_port),
        ),
        LinkGame::new(transport, rt.handle().clone(), game_inputs()),
        SystemClock,
        Box::new(|| Ok(link_config())),
    );
    let mut world = WorldFeed::default();
    let now = Instant::now();
    flow.sign_in(
        LoginName::new("someone@example.invalid".to_owned()),
        Password::new("eden".to_owned()),
    )
    .expect("sign-in");
    assert!(drive(&mut flow, &mut world, now, |f, _| f.stage()
        == FlowStage::CharSelect));
    flow.play(0).expect("play");
    assert!(drive(&mut flow, &mut world, now, |f, _| matches!(
        f.stage(),
        FlowStage::InWorld(_)
    )));
    let to = |port: u16| {
        let redirect = Redirect::to_v4(
            SocketAddrV4::new(Ipv4Addr::LOCALHOST, port),
            TOKENS.0,
            TOKENS.1,
        );
        GameMessage::Redirect(redirect).to_wire().expect("encodes")
    };
    first.say.send(to(observed_port)).expect("say");
    // In the observed world: its agents are drawn (the session takes item
    // orders from `398` on).
    assert!(
        drive(&mut flow, &mut world, now, |f, w| matches!(
            f.stage(),
            FlowStage::InWorld(e) if e.map_file_id == OBSERVED_FILE
        ) && w
            .snapshot()
            .agents
            .len()
            == 3),
        "{:?}",
        flow.stage()
    );

    flow.send_item(ItemOrder::Game(GameOrder::TravelGuildHall {
        guild: eden_client::game_order::GuidBytes(*Guid::new([0x47; 16]).as_bytes()),
        flag: HALL_FLAG,
    }))
    .expect("the world admits the travel");
    let _ = step(&mut flow, &mut world, now);
    let travel = CtosOpcode::TravelGuildHall.code();
    assert!(
        wait_for(&observed.received, travel),
        "CtoS 176 reached the server"
    );
    let state = MissionMessage::RedirectState {
        state: REDIRECT_STATE.0,
        b: REDIRECT_STATE.1,
        text: EncodedText(Vec::new()),
    };
    let state = GameMessage::Item(ItemMessage::Mission(state));
    observed
        .say
        .send(state.to_wire().expect("encodes"))
        .expect("say");
    observed.say.send(to(hall_port)).expect("say");
    // The mock speaks after its next read: the client's next ping reply.
    observed.ticks.send(1).expect("tick");

    let mut worst = Duration::ZERO;
    let mut joining_passes = 0u32;
    let deadline = later(Instant::now(), 10_000);
    let entered = loop {
        let began = Instant::now();
        let _ = step(&mut flow, &mut world, now);
        worst = worst.max(began.elapsed());
        match flow.stage() {
            FlowStage::InWorld(e) if e.map_file_id == HALL_FILE => break true,
            FlowStage::Joining => joining_passes = joining_passes.saturating_add(1),
            _ => {}
        }
        if Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    assert!(
        entered,
        "the hall loads once its connect lands: {:?}",
        flow.stage()
    );
    assert!(
        worst < STEP_BOUND,
        "a worker pass took {worst:?} while the hall's connect was held"
    );
    // The pump kept running through the held connect: passes every few ms.
    assert!(joining_passes > 10, "{joining_passes} passes while joining");
    assert!(
        wait_for(&observed.received, CTOS_DISCONNECT),
        "CtoS 8 on the observer's link"
    );

    flow.sign_out();
    stop.store(true, Ordering::SeqCst);
    let _ = auth_server.join().expect("auth server");
    first.join.join().expect("first game server");
    observed.join.join().expect("observer game server");
    hall.join.join().expect("hall game server");
}

/// The dial policy reaches both adapters: a host that is not loopback is
/// refused before resolution (`.invalid` and TEST-NET only), and nothing is
/// opened.
#[test]
fn a_non_loopback_host_is_refused_by_both_adapters() {
    let rt = runtime();
    let transport = transport(&rt);
    let mut auth = StreamAuth::new(
        Arc::clone(&transport),
        NetAddress::new("Auth1.ArenaNetworks.invalid".to_owned(), 6112),
    );
    assert_eq!(auth.connect(), Err(LinkIoError::Connect));

    let mut game = LinkGame::new(transport, rt.handle().clone(), game_inputs());
    let handoff = GameHandoff {
        redirect: eden_account::msg::atoc::RedirectClientResponse {
            trans: 1,
            map_token: 2,
            map_id: 449,
            address: eden_account::msg::NetAddress {
                family: eden_account::msg::NetAddress::AF_INET,
                port: 6112,
                addr: Ipv4Addr::new(192, 0, 2, 7),
            },
            player_token: 3,
        },
        account_guid: Guid::new([0xA1; 16]),
        character_guid: Guid::new([0xB2; 16]),
    };
    // The connect is a task (`LinkGame::open`): its refusal is the next
    // polls' `Connect`, then nothing.
    assert_eq!(game.connect(&handoff), Ok(()));
    let deadline = later(Instant::now(), 10_000);
    let mut refused = game.poll(Duration::ZERO);
    while refused == Ok(None) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
        refused = game.poll(Duration::ZERO);
    }
    assert_eq!(refused, Err(GameIoError::Connect));
    assert_eq!(
        game.poll(Duration::ZERO),
        Ok(None),
        "no link after a refusal"
    );
}

/// The header takes every routing field from the handoff, `unknown0` from
/// the guild table's guild sequence (`0` on a fresh login, then
/// `307`'s value) and `unknown1` a Play's `0`.
#[test]
fn the_game_header_is_the_handoffs_and_the_flow_states() {
    let rt = runtime();
    let game = LinkGame::new(transport(&rt), rt.handle().clone(), game_inputs());
    let handoff = GameHandoff {
        redirect: eden_account::msg::atoc::RedirectClientResponse {
            trans: 1,
            map_token: 0x55,
            map_id: 449,
            address: eden_account::msg::NetAddress {
                family: eden_account::msg::NetAddress::AF_INET,
                port: 1,
                addr: Ipv4Addr::LOCALHOST,
            },
            player_token: 0x66,
        },
        account_guid: Guid::new([0xA1; 16]),
        character_guid: Guid::new([0xB2; 16]),
    };
    let header = game.header(&handoff);
    assert_eq!(
        (
            header.build_id,
            header.world_id,
            header.map_id,
            header.player_hash
        ),
        (BUILD_ID, 0x55, 449, 0x66)
    );
    assert_eq!(header.account_uuid, [0xA1; 16]);
    assert_eq!(header.character_uuid, [0xB2; 16]);
    assert_eq!((header.unknown0, header.unknown1), (0, 0));
    game.session_world()
        .apply_guild(&[eden_link::game::GuildMisc::Sequence { sequence: 0x0102 }]);
    let header = game.header(&handoff);
    assert_eq!((header.unknown0, header.unknown1), (0x0102, 0));
}
