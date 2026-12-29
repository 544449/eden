use super::{FlowCommand, FlowMode, FlowRefusal, MapEntry, parse_map, requested};
use std::ffi::OsStr;

/// The map select: the guild hall is `CtoS 176` when not observing and
/// `CtoA 37` while observing, a mission `177` / `CtoA 41`; other orders
/// stay on the item path.
#[test]
fn the_guild_hall_while_observing_is_the_account_redirect() {
    use eden_client::game_order::{GameOrder, GuidBytes};
    use eden_client::inventory::ItemOrder;
    let guild = eden_link::guild::Guid::new([0x5a; 16]);
    let travel = ItemOrder::Game(GameOrder::TravelGuildHall {
        guild: GuidBytes(*guild.as_bytes()),
        flag: 1,
    });
    assert!(matches!(
        FlowCommand::map_select(&travel, false),
        FlowCommand::Item(c) if c == travel
    ));
    assert!(matches!(
        FlowCommand::map_select(&travel, true),
        FlowCommand::RedirectGuildHall(g) if g == guild
    ));
    let mission = ItemOrder::Game(GameOrder::TravelMission {
        mission: 248,
        territory: 0xfe,
        district: 3,
        language: 0xff,
        flag: 1,
    });
    assert!(matches!(
        FlowCommand::map_select(&mission, false),
        FlowCommand::Item(c) if c == mission
    ));
    assert!(matches!(
        FlowCommand::map_select(&mission, true),
        FlowCommand::RedirectMission(to) if to.mission == 248
            && to.territory == -2
            && to.district == 3
            && to.language == u32::MAX
    ));
    let login = ItemOrder::Game(GameOrder::TravelMissionLogin { flag: 1 });
    assert!(matches!(
        FlowCommand::map_select(&login, true),
        FlowCommand::Item(c) if c == login
    ));
}

/// A host with no worker (it has already ended: a drop does not wait), and
/// the commands sent to it.
fn stub_host() -> (
    super::FlowHost,
    std::sync::mpsc::Receiver<super::FlowCommand>,
) {
    use std::sync::mpsc::channel;

    let (commands, inbox) = channel();
    let (_outbox, updates) = channel();
    let (ending, ended) = channel::<()>();
    drop(ending);
    let host = super::FlowHost {
        commands,
        updates,
        ended,
        chat: None,
        party: None,
        skills: None,
        buffs: None,
        items: None,
        world: super::SessionWorld::default(),
        offline_player: None,
        mock_hud: false,
        web_feeds: crate::web_feeds::host::WebFeeds::default(),
    };
    (host, inbox)
}

/// The window's close drops the host, and the drop says the goodbye: the
/// flow is told to exit whatever closed the program (retail's close says
/// goodbye; the goodbye itself is
/// `shell::tests::the_exit_from_the_world_says_the_goodbye_first`).
#[test]
fn dropping_the_host_says_the_goodbye() {
    let (host, inbox) = stub_host();
    drop(host);
    let sent: Vec<_> = inbox.try_iter().collect();
    assert!(
        matches!(sent.as_slice(), [super::FlowCommand::Exit]),
        "{sent:?}"
    );
}

/// The offline world's entry queues the world map's `148`: every
/// mission's unlocked bit (the fifth array), the last word cut at the
/// table's end, no medals. A live server sends one per login. Fails when
/// `world_entered` does not queue it.
#[test]
fn the_offline_world_entry_unlocks_every_location() {
    let bits = super::mock_hud::mission_bits(40);
    let eden_link::game::MapMessage::MissionBits { arrays } = &bits else {
        panic!("{bits:?}");
    };
    assert!(arrays[..4].iter().all(Vec::is_empty));
    assert_eq!(arrays[4], [u32::MAX, 0xff]);
    let eden_link::game::MapMessage::MissionBits { arrays } = super::mock_hud::mission_bits(64)
    else {
        panic!("not 148");
    };
    assert_eq!(arrays[4], [u32::MAX; 2]);

    let (mut host, _inbox) = stub_host();
    host.mock_hud = true;
    host.world_entered();
    let queued = host.world().take_map_messages();
    assert!(
        matches!(
            queued.as_slice(),
            [eden_link::game::MapMessage::MissionBits { .. }]
        ),
        "{queued:?}"
    );
}

/// The host given the link's inbox hands the UI what the
/// link queued, once; a host without one hands nothing.
#[test]
fn the_hosts_chat_is_the_links_inbox() {
    use crate::chat_feed::{ChatInbox, link_message};

    let host = |chat: Option<ChatInbox>| {
        let (host, _inbox) = stub_host();
        match chat {
            Some(chat) => host.with_chat(chat),
            None => host,
        }
    };
    let link = ChatInbox::default();
    let with = host(Some(link.clone()));
    link.extend([link_message(3, &[0x41]), link_message(3, &[0x42])]);
    let taken = with.take_chat();
    assert_eq!(
        taken.iter().map(|m| m.text.0.clone()).collect::<Vec<_>>(),
        [vec![0x41], vec![0x42]]
    );
    assert!(with.take_chat().is_empty(), "taken once");
    link.extend([link_message(3, &[0x43])]);
    assert!(host(None).take_chat().is_empty(), "no link, no chat");
}

/// The offline flow's world (the mock server's player and two NPCs,
/// `mock_world`) is built on the worker into the host's
/// [`super::SessionWorld`], and every agent maps onto a model through the kinds
/// (`mock_world_kinds`) — what the viewer will draw.
#[test]
fn the_hosts_world_holds_the_sessions_agents_and_their_kinds() {
    use eden_client::agent_model::frames_from;
    use eden_pathing::MapPoint;

    /// The mock world: the player, two NPCs and the party's heroes.
    const AGENTS: usize = 3 + eden_client::session::flow::mock::MOCK_HEROES.len();
    let flat = |_: MapPoint| Some(0.0);
    let drawn = |host: &super::FlowHost| {
        let frame = host.world().snapshot(&flat).expect("not poisoned");
        let (frames, skipped) = frames_from(&frame.snapshot, &frame.kinds);
        (frames.len(), skipped)
    };
    let host = play_mock(|host| drawn(host).0 == AGENTS);
    assert_eq!(
        drawn(&host),
        (AGENTS, 0),
        "every agent drawn as a known kind"
    );
    assert_eq!(host.world().map(), Some(super::DEFAULT_MAP));
}

/// **THE OFFLINE PLAYER IS THE ARMORY'S**: the mock link sends no `89`, so
/// `FlowHost::mock` registers its player (`MOCK_PLAYER_MODEL_ID`, the first
/// card's look). In the world the Armory sees it, a Warrior as the demo's first
/// card is, and a previewed piece dresses the drawn player over its empty slots
/// (the mock sends no `110`/`111`). Catches the `set_player` dropped from
/// `FlowHost::mock`.
#[test]
fn the_offline_player_is_the_armorys_character() {
    use eden_client::agent_model::AgentKind;
    use eden_client::armory::{Catalog, DyeColor, piece_data};
    use eden_client::session::flow::mock::{
        MOCK_PLAYER_AGENT, MOCK_PLAYER_MODEL_ID, MOCK_PLAYER_PROFESSIONS,
    };
    use eden_pathing::MapPoint;

    let flat = |_: MapPoint| Some(0.0);
    let worn = |host: &super::FlowHost| {
        let frame = host.world().snapshot(&flat).expect("not poisoned");
        match frame.kinds.get(MOCK_PLAYER_MODEL_ID) {
            Some(AgentKind::Player { worn, .. }) => {
                worn.iter().map(|w| u32::from(w.item_id)).collect()
            }
            other => panic!("a player kind: {other:?}"),
        }
    };
    let host = play_mock(|host| {
        host.world()
            .snapshot(&flat)
            .is_some_and(|frame| frame.snapshot.agent(MOCK_PLAYER_AGENT).is_some())
    });
    let view = host.world().armory_view().expect("the Armory's character");
    assert_eq!(
        (view.profession, view.previewing),
        (MOCK_PLAYER_PROFESSIONS.0, false)
    );
    assert!(view.slots.iter().all(Option::is_none), "no real equipment");
    let worn_before: Vec<u32> = worn(&host);

    let catalog = Catalog::labelled().expect("the labels parse");
    let cuirass = catalog
        .find(view.profession, "Obsidian Cuirass")
        .expect("a Warrior chest");
    assert!(
        host.world()
            .armory_apply(piece_data(cuirass, [DyeColor::Red; 4]))
    );
    let worn_after = worn(&host);
    assert!(worn_after.contains(&cuirass.model), "{worn_after:?}");
    assert_ne!(worn_after, worn_before);
    assert!(host.world().armory_view().is_some_and(|v| v.previewing));
}

/// The offline flow over the demo roster, signed in and its first
/// character played, once `ready` holds (10 s at most: the caller's
/// asserts say what was missing).
fn play_mock(mut ready: impl FnMut(&super::FlowHost) -> bool) -> super::FlowHost {
    use std::time::{Duration, Instant};

    use eden_client::session::flow::{FlowStage, FlowUpdate, LoginName};
    use eden_core::Password;
    use eden_ui::game::screens::PregameModel;

    let host = super::FlowHost::start(
        super::FlowMode::Mock {
            otp: false,
            accounts: 1,
        },
        &PregameModel::demo().roster,
        super::DEFAULT_MAP,
    )
    .expect("the mock flow starts");
    host.send(super::FlowCommand::SignIn(
        LoginName::new("someone@example.invalid".to_owned()),
        Password::new(super::MOCK_PASSWORD.to_owned()),
    ));
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(10))
        .expect("a deadline");
    let mut played = false;
    while Instant::now() < deadline {
        for update in host.drain() {
            if let FlowUpdate::Stage(FlowStage::CharSelect) = update
                && !played
            {
                host.send(super::FlowCommand::Play(0));
                played = true;
            }
        }
        if ready(&host) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    host
}

/// `live` selects the live flow, which `live::live_host` refuses
/// (`live::tests`); anything else is refused here.
#[test]
fn the_variable_selects_a_mock_or_the_live_flow() {
    assert_eq!(requested(None), None);
    assert_eq!(
        requested(Some(OsStr::new("mock"))),
        Some(Ok(FlowMode::Mock {
            otp: false,
            accounts: 1
        }))
    );
    assert_eq!(
        requested(Some(OsStr::new("mock-otp"))),
        Some(Ok(FlowMode::Mock {
            otp: true,
            accounts: 1
        }))
    );
    // The chooser's mock. Fails with one account.
    assert_eq!(
        requested(Some(OsStr::new("mock-accounts"))),
        Some(Ok(FlowMode::Mock {
            otp: false,
            accounts: 2
        }))
    );
    assert_eq!(
        requested(Some(OsStr::new("live"))),
        Some(Ok(FlowMode::Live))
    );
    assert_eq!(
        requested(Some(OsStr::new("x"))),
        Some(Err(FlowRefusal::Unknown))
    );
}

#[test]
fn a_map_argument_parses_and_garbage_is_refused() {
    let entry = MapEntry {
        map_file_id: 292_251,
        spawn: [0.5, -6157.0],
        plane: 2,
    };
    assert_eq!(parse_map("292251,0.5,-6157,2"), Some(entry));
    assert_eq!(parse_map("214476,1,2").map(|e| e.plane), Some(0));
    for bad in ["", "1", "1,2", "x,1,2", "1,NaN,2", "1,2,3,4,5", "1,inf,2"] {
        assert_eq!(parse_map(bad), None, "{bad:?}");
    }
}

/// A worker over the mock portal (as `portal` changes it), auth and game
/// server, on `clock`.
fn mock_host<C>(
    portal: impl FnOnce(
        eden_client::session::flow::mock::MockPortal,
    ) -> eden_client::session::flow::mock::MockPortal,
    clock: C,
) -> super::FlowHost
where
    C: eden_client::session::flow::Clock + Send + 'static,
{
    use eden_client::session::flow::mock::{
        MockAuthScript, MockAuthServer, MockGame, MockGameScript, MockPortal, MockPortalScript,
        mock_flow,
    };
    let portal = portal(MockPortal::new(MockPortalScript {
        password: super::MOCK_PASSWORD.to_owned(),
        otp: None,
        game_accounts: 1,
    }));
    let game = MockGame::new(MockGameScript {
        map: MapEntry {
            map_file_id: 214_476,
            spawn: [1.0, 2.0],
            plane: 0,
        },
        world: Vec::new(),
        close_after_world: false,
        refuse_connect: false,
        ignore_leave: false,
        redirect: None,
        error_redirect: None,
    });
    let auth = MockAuthServer::new(MockAuthScript::default());
    super::FlowHost::spawn(
        mock_flow(portal, auth, game, clock),
        None,
        super::SessionWorld::default(),
    )
    .expect("the worker starts")
}

/// A panic in the worker (graviola's CPU assert on the
/// first handshake was one) ends the flow on the login screen with
/// `WorkerPanicked`, instead of a worker that stalls in silence, and the
/// next Log In works without a restart.
/// Fails with no `catch_unwind` (no update comes).
#[test]
fn a_worker_panic_ends_the_flow_on_the_login_screen() {
    use eden_client::session::flow::mock::MockPortal;
    use eden_client::session::flow::{FlowFailure, FlowStage, FlowUpdate, SystemClock};
    let host = mock_host(MockPortal::panicking, SystemClock);
    host.send(FlowCommand::SignIn(
        eden_client::session::flow::LoginName::new("someone@example.invalid".to_owned()),
        eden_core::Password::new(super::MOCK_PASSWORD.to_owned()),
    ));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    let mut stage = None;
    while stage.is_none() && std::time::Instant::now() < deadline {
        stage = host.drain().into_iter().find_map(|u| match u {
            FlowUpdate::Stage(s @ FlowStage::Login { failure: Some(_) }) => Some(s),
            _ => None,
        });
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        stage,
        Some(FlowStage::Login {
            failure: Some(FlowFailure::WorkerPanicked)
        })
    );
    // The same worker takes the next Log In: the mock portal answers
    // and the flow moves on, no restart. Fails when the worker ends after the
    // panic.
    host.send(FlowCommand::SignIn(
        eden_client::session::flow::LoginName::new("someone@example.invalid".to_owned()),
        eden_core::Password::new(super::MOCK_PASSWORD.to_owned()),
    ));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    let mut signed_in = false;
    while !signed_in && std::time::Instant::now() < deadline {
        signed_in = host.drain().into_iter().any(|u| {
            matches!(
                u,
                FlowUpdate::Stage(FlowStage::Connecting | FlowStage::CharSelect)
            )
        });
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        signed_in,
        "the second Log In reaches the portal and signs in"
    );
}

/// Cancel on "Connecting..." cancels: pressed while the sign-in is stuck (the worker busy
/// in it), it is carried out before any answer of the account link is taken, and the
/// login screen stays; character select never comes. Fails when the worker pumps the
/// link before the queued Cancel (character select comes).
#[test]
fn a_cancel_during_a_stuck_sign_in_keeps_the_login_screen() {
    use eden_client::session::flow::{FlowStage, FlowUpdate, SystemClock};
    let (open, portal_wait) = std::sync::mpsc::channel();
    let host = mock_host(|portal| portal.waiting_for(portal_wait), SystemClock);
    host.send(FlowCommand::SignIn(
        eden_client::session::flow::LoginName::new("someone@example.invalid".to_owned()),
        eden_core::Password::new(super::MOCK_PASSWORD.to_owned()),
    ));
    std::thread::sleep(std::time::Duration::from_millis(50));
    host.send(FlowCommand::CancelCode);
    open.send(()).expect("the portal waits");
    let mut deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    let mut stages = Vec::new();
    let mut back = false;
    while std::time::Instant::now() < deadline {
        stages.extend(host.drain().into_iter().filter_map(|u| match u {
            FlowUpdate::Stage(stage) => Some(stage),
            _ => None,
        }));
        // Back on the login screen: a little longer, for a late character
        // select.
        if !back && stages.last() == Some(&FlowStage::Login { failure: None }) {
            back = true;
            deadline =
                deadline.min(std::time::Instant::now() + std::time::Duration::from_millis(50));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!stages.contains(&FlowStage::CharSelect), "{stages:?}");
    assert_eq!(
        stages.last(),
        Some(&FlowStage::Login { failure: None }),
        "{stages:?}"
    );
}

/// A hand-driven clock the worker reads (time moves only when told), counting
/// its reads: each worker pass's pump reads it.
#[derive(Debug, Clone)]
struct HandClock {
    now: std::sync::Arc<std::sync::Mutex<std::time::Instant>>,
    reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl eden_client::session::flow::Clock for HandClock {
    fn now(&self) -> std::time::Instant {
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn sleep(&self, duration: std::time::Duration) {
        let mut now = self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *now = now.checked_add(duration).unwrap_or(*now);
    }
}

/// **The links do not wait for frames**: signed in, the screens stop reading
/// (no frame runs: a minimised window, an app in the background) and no
/// command comes, yet the session worker keeps pumping the links on its own
/// (each pass reads the flow's clock; the pump sends the login heartbeat when
/// that clock says it is due, `eden_client`'s
/// `the_heartbeat_goes_out_when_the_drivers_clock_says_so`). Fails when the
/// worker pumps only on a command (a frame's): no read.
#[test]
fn the_worker_pumps_the_links_with_no_frame_running() {
    use eden_client::session::flow::{FlowStage, FlowUpdate};
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let clock = HandClock {
        now: std::sync::Arc::new(std::sync::Mutex::new(std::time::Instant::now())),
        reads: std::sync::Arc::clone(&reads),
    };
    let host = mock_host(std::convert::identity, clock);
    host.send(FlowCommand::SignIn(
        eden_client::session::flow::LoginName::new("someone@example.invalid".to_owned()),
        eden_core::Password::new(super::MOCK_PASSWORD.to_owned()),
    ));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    let mut at_char_select = false;
    while !at_char_select && std::time::Instant::now() < deadline {
        at_char_select = host
            .drain()
            .into_iter()
            .any(|u| matches!(u, FlowUpdate::Stage(FlowStage::CharSelect)));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(at_char_select, "signed in");
    // From here no frame runs: nothing reads the screens' updates and no
    // command is sent; at a 15 ms pass the worker pumps several times.
    let before = reads.load(std::sync::atomic::Ordering::Relaxed);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
    let mut after = before;
    while after.saturating_sub(before) < 3 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        after = reads.load(std::sync::atomic::Ordering::Relaxed);
    }
    assert!(
        after.saturating_sub(before) >= 3,
        "the worker pumped on its own ({before} -> {after} clock reads)"
    );
}
