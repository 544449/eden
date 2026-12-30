#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::time::{Duration, Instant};

use eden_client::agent_text::filter::MissionMap;
use eden_client::friends::{FriendEvent, FriendTable};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::attention::Attention;
use eden_client::qol::lines::Line;
use eden_client::session::flow::mock::MOCK_PLAYER_ID;
use eden_client::ui_strings::StringService;
use eden_ui::game::Tree;

use super::QolTap;
use eden_feeds::chat_feed::ChatFeedItem;

use crate::world_ui::WorldUi;
use eden_feeds::chat_feed::link_message;

use eden_base::world_types::NameContext;
use eden_world::agent_view::hud::Identity;

use eden_base::world_types::TagAgent;

use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_base::world_types::TagView;

/// A view of the drawn `agents` from just behind the origin, looking along
/// `+y`: no viewpoint, an empty table.
fn view_of(agents: Vec<TagAgent>) -> TagView {
    TagView {
        camera: eden_client::pick::PickCamera {
            eye: [0.0, 0.0, -100.0],
            target: [0.0, 100.0, -100.0],
            up: [0.0, 0.0, -1.0],
            fov_y_radians: 1.0,
            aspect: 1.0,
            far: 48_000.0,
        },
        viewpoint: None,
        viewpoint_plane: 0,
        own: None,
        agents,
        table: Vec::new(),
    }
}

/// A living agent's record in team 7.
fn identity(model_id: u32, class_flags: u32) -> Identity {
    Identity {
        model_id,
        kind: eden_client::world::AgentKind::Living,
        team_token: 7,
        class_flags,
        primary: 0,
    }
}

/// A living agent's record with no team and no class flags.
fn teamless(model_id: u32) -> Identity {
    Identity {
        team_token: 0,
        ..identity(model_id, 0)
    }
}

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn on(ui: &mut WorldUi, pref: EdenPref, value: bool) {
    ui.set_option_pref(PrefId::Eden(pref), u32::from(value));
}

/// The controlled agent of the mock party.
const ME: u32 = 7;

/// A world UI with the mock party (controlled [`ME`], player
/// `MOCK_PLAYER_ID`) in `map`, loaded long enough ago to be settled.
fn world(tree: &mut Tree, map: MissionMap) -> WorldUi {
    let mut ui = WorldUi::default();
    ui.pump_party(eden_feeds::party_feed::mock_party(ME), None, tree);
    ui.set_name_context(NameContext {
        map: Some(map),
        ..NameContext::default()
    });
    ui.hud.qol.entered = Instant::now().checked_sub(Duration::from_secs(3));
    ui
}

/// `FriendStatusCallback`: the first status says nothing; a friend
/// coming online writes the login line (on by default), going offline
/// writes the logout line only with its switch (off by default).
#[test]
fn a_friend_logging_in_and_out_writes_its_lines() {
    let guid = [1; 16];
    let mut table = FriendTable::new();
    let _ = table.apply(&FriendEvent::Data {
        state: 1,
        guid,
        friend_name: u("Ann's account"),
    });
    let _ = table.take_notices();
    let mut ui = WorldUi::default();
    let mut step = |ui: &mut WorldUi, status: u32| {
        let _ = table.apply(&FriendEvent::Notify {
            status,
            guid,
            friend_name: u("Ann's account"),
            character_name: u("Ann Example"),
        });
        let notices = table.take_notices();
        ui.qol_lines(&table, &notices)
    };
    assert_eq!(step(&mut ui, 0), [], "the first status");
    let lines = step(&mut ui, 1);
    assert!(
        matches!(lines.as_slice(), [Line::FriendLoggedIn(_)]),
        "{lines:?}"
    );
    assert_eq!(step(&mut ui, 0), [], "logout is off by default");
    on(&mut ui, EdenPref::FriendLogout, true);
    let _ = step(&mut ui, 1);
    let lines = step(&mut ui, 0);
    assert!(
        matches!(lines.as_slice(), [Line::FriendLoggedOut(_)]),
        "{lines:?}"
    );
}

/// `OnPlayerJoinInstance` / `OnPlayerLeaveInstance` in an outpost: a join
/// within 2 s of the map load says nothing (the slot is still learned), a
/// leave has no time guard, a later join is written; an explorable area
/// writes neither.
#[test]
fn players_entering_and_leaving_the_outpost_write_their_lines() {
    let mut tree = tree();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    on(&mut ui, EdenPref::PlayerJoinOutpost, true);
    on(&mut ui, EdenPref::PlayerLeaveOutpost, true);
    let table = FriendTable::new();
    let join = || ChatFeedItem::Player {
        slot: 9,
        name: u("Bo Example"),
    };
    ui.hud.qol.map_loaded();
    ui.chat.push([join()]);
    assert_eq!(ui.qol_lines(&table, &[]), [], "inside the 2 s");
    ui.hud.qol.entered = Instant::now().checked_sub(Duration::from_secs(3));
    ui.chat.push([ChatFeedItem::Blank { slot: 9 }]);
    assert_eq!(
        ui.qol_lines(&table, &[]),
        [Line::PlayerLeft(u("Bo Example"))]
    );
    ui.chat.push([join()]);
    assert_eq!(
        ui.qol_lines(&table, &[]),
        [Line::PlayerEntered(u("Bo Example"))]
    );
    let mut ui = world(&mut tree, MissionMap::Explorable);
    on(&mut ui, EdenPref::PlayerJoinOutpost, true);
    ui.chat.push([join()]);
    assert_eq!(ui.qol_lines(&table, &[]), []);
}

/// A group ping of my own name queues the name-ping cause, which the
/// shell reads once as a flash (on by default); the title carries my
/// name. Another's name flashes nothing.
#[test]
fn my_name_pinged_flashes_once_and_names_the_title() {
    let mut tree = tree();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    let me = u16::try_from(MOCK_PLAYER_ID).unwrap();
    let ping = |name: &str| {
        let mut units = vec![0x778, 0x10a, 0xba9, 0x107];
        units.extend(u(name));
        units.extend([0x1, 0x1]);
        let group = eden_client::chat::CommType::Group.wire();
        ChatFeedItem::Message(link_message(group, &units))
    };
    ui.chat.push([
        ChatFeedItem::Player {
            slot: me,
            name: u("Ann Example"),
        },
        ping("Bo Example"),
    ]);
    let _ = ui.qol_lines(&FriendTable::new(), &[]);
    let window = ui.qol_window();
    assert!(!window.flash);
    assert_eq!(window.name, Some(u("Ann Example")));
    assert!(window.title_on);
    ui.chat.push([ping("Ann Example")]);
    let _ = ui.qol_lines(&FriendTable::new(), &[]);
    assert!(ui.qol_window().flash);
    assert!(!ui.qol_window().flash, "taken once");
    on(&mut ui, EdenPref::FlashNamePing, false);
    ui.chat.push([ping("Ann Example")]);
    let _ = ui.qol_lines(&FriendTable::new(), &[]);
    assert!(!ui.qol_window().flash, "switched off");
}

/// The shell's causes flash by their switches (zoning off, cinematic on
/// by default); a trade's opening is a cause once.
#[test]
fn the_causes_flash_by_their_switches() {
    let mut ui = WorldUi::default();
    ui.qol_attention(Attention::Zoning);
    assert!(!ui.qol_window().flash, "zoning is off by default");
    ui.qol_attention(Attention::Cinematic);
    assert!(ui.qol_window().flash);
    ui.hud.qol.trade(true);
    assert!(ui.qol_window().flash, "a trade opened");
    ui.hud.qol.trade(true);
    assert!(!ui.qol_window().flash, "still open: no cause");
}

/// Nothing comes forward by default; with the
/// switches on, a trade's opening does, and a zoning only into an
/// explorable area, waiting out the loading. Catches the zoning focus in an
/// outpost, lost while loading, or a switch ignored.
#[test]
fn the_window_comes_forward_by_the_focus_switches() {
    let mut ui = WorldUi::default();
    ui.qol_attention(Attention::Zoning);
    ui.hud.qol.trade(true);
    assert!(!ui.qol_window().focus, "both off by default");
    ui.hud.qol.trade(false);
    on(&mut ui, EdenPref::FocusZoning, true);
    on(&mut ui, EdenPref::FocusTrade, true);
    ui.hud.qol.trade(true);
    assert!(ui.qol_window().focus, "a trade opened");
    ui.name_context.map = Some(MissionMap::Outpost);
    ui.qol_attention(Attention::Zoning);
    assert!(!ui.qol_window().focus, "an outpost");
    ui.name_context.map = Some(MissionMap::Loading);
    ui.qol_attention(Attention::Zoning);
    assert!(!ui.qol_window().focus, "loading: waits");
    ui.name_context.map = Some(MissionMap::Explorable);
    assert!(ui.qol_window().focus, "explorable after the load");
    assert!(!ui.qol_window().focus, "once");
    on(&mut ui, EdenPref::FocusZoning, false);
    ui.qol_attention(Attention::Zoning);
    assert!(!ui.qol_window().focus, "switched off");
}

/// Line 1 is the join's game server address (a TEST-NET-1 one), the region
/// under it; the region alone without an address, the address alone without an
/// instance, nothing while off. Fails when the address line is left out.
#[test]
fn the_server_info_widget_shows_the_address_over_the_region() {
    use eden_client::qol::party_search::Here;
    use eden_client::qol::server_info::region_key;
    let mut ui = WorldUi::default();
    let mut tree = tree();
    let here = Here {
        region: 2,
        language: 3,
        district: 4,
        max_party_size: 8,
    };
    ui.qol_server_host(Some([192, 0, 2, 10]));
    ui.qol_server_info(&mut tree, Some(here));
    assert!(ui.qol_server_info_texts(&mut tree).is_empty(), "off");
    assert!(
        ui.qol_server_info_keys(&mut tree).is_empty(),
        "off by default"
    );
    on(&mut ui, EdenPref::ServerInfoWidget, true);
    ui.qol_server_host(None);
    ui.qol_server_info(&mut tree, Some(here));
    assert_eq!(
        ui.qol_server_info_keys(&mut tree),
        [region_key(&here).expect("a key")],
        "no address"
    );
    ui.qol_server_info(&mut tree, None);
    assert!(ui.qol_server_info_keys(&mut tree).is_empty(), "no instance");
    ui.qol_server_host(Some([192, 0, 2, 10]));
    ui.qol_server_info(&mut tree, Some(here));
    assert_eq!(ui.qol_server_info_texts(&mut tree), ["192.0.2.10", ""]);
    assert_eq!(
        ui.qol_server_info_keys(&mut tree),
        [region_key(&here).expect("a key")]
    );
    ui.qol_server_info(&mut tree, None);
    assert_eq!(ui.qol_server_info_texts(&mut tree), ["192.0.2.10"]);
    assert!(
        ui.qol_server_info_keys(&mut tree).is_empty(),
        "expected none"
    );
    ui.qol_server_host(None);
    ui.qol_server_info(&mut tree, None);
    assert!(ui.qol_server_info_texts(&mut tree).is_empty(), "neither");
}

/// With the widget and `EdenServerLocation` on, the
/// live session's lookup asks for the widget's address and its "city,
/// country" line follows the address; with the lookup's switch off
/// nothing is asked (loopback only).
#[test]
fn the_server_info_widget_shows_the_located_city_under_the_address() {
    use std::time::{Duration, Instant};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("addr").port();
    let mut ui = WorldUi::default();
    ui.web_feeds
        .install_server_location_loopback(format!("http://127.0.0.1:{port}"));
    let mut tree = tree();
    ui.qol_server_host(Some([192, 0, 2, 9]));
    on(&mut ui, EdenPref::ServerInfoWidget, true);
    ui.qol_server_info(&mut tree, None);
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        listener.accept().is_err(),
        "the lookup's switch off: nothing asked"
    );
    assert_eq!(ui.qol_server_info_texts(&mut tree), ["192.0.2.9"]);
    on(&mut ui, EdenPref::ServerLocation, true);
    ui.qol_server_info(&mut tree, None);
    let head = eden_session::web_feeds::host::loopback_reply(
        &listener,
        br#"{"city":"Town","country_name":"Land"}"#,
    )
    .expect("the lookup");
    assert!(head.contains("&ip=192.0.2.9 HTTP/1.1"), "{head}");
    let deadline = Instant::now() + Duration::from_secs(3);
    while ui.qol_server_info_texts(&mut tree).len() < 2 && Instant::now() < deadline {
        ui.qol_server_info(&mut tree, None);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        ui.qol_server_info_texts(&mut tree),
        ["192.0.2.9", "Town, Land"]
    );
}

/// `/transmo` is answered locally (never a chat
/// line), queues the controlled agent's order; a refused one queues
/// nothing and says so. Catches the line sent, the order lost, or a refusal
/// queued.
#[test]
fn transmo_is_answered_locally() {
    let mut ui = WorldUi::default();
    let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    assert!(!ui.qol_transmo_command(&u("/hello")));
    assert!(ui.qol_transmo_command(&u("/transmoagent 9 charr")));
    let orders = ui.take_transmo_orders();
    assert_eq!(orders.len(), 1);
    assert_eq!((orders[0].agent, orders[0].class), (9, 163));
    assert!(ui.take_transmo_orders().is_empty(), "taken once");
    assert!(ui.qol_transmo_command(&u("/transmo nosuchnpc")));
    assert!(ui.take_transmo_orders().is_empty(), "refused");
    assert!(ui.qol_command(&u("/transmoagent 9 reset")), "via the chain");
    assert_eq!(ui.take_transmo_orders()[0].class, 0);
}

/// `MessageOnPartyChange`: a player joining the client party in an
/// outpost writes the join line once its switch is on.
#[test]
fn a_player_joining_the_party_writes_its_line() {
    use eden_link::game::PartyMessage;
    let mut tree = tree();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    on(&mut ui, EdenPref::PlayerJoinParty, true);
    ui.chat.push([ChatFeedItem::Player {
        slot: 5,
        name: u("Bo Example"),
    }]);
    let table = FriendTable::new();
    assert_eq!(ui.qol_lines(&table, &[]), [], "the first look records");
    let party = eden_client::session::flow::mock::MOCK_PARTY;
    let event =
        |m| eden_feeds::party_feed::PartyFeedItem::Event(eden_link::game::PartyEvent::Message(m));
    ui.pump_party(
        vec![event(PartyMessage::MemberAdd {
            party,
            player: 5,
            flags: 0,
        })],
        None,
        &mut tree,
    );
    assert_eq!(
        ui.qol_lines(&table, &[]),
        [Line::JoinedParty(u("Bo Example"))]
    );
}

fn agent(id: u32, x: f32, y: f32) -> TagAgent {
    TagAgent {
        id,
        position: [x, y, 0.0],
        facing: [1.0, 0.0],
        height: 0.0,
        hovered: false,
        selected: false,
        player: false,
        name: None,
        plate: None,
        kind: None,
        pickable: true,
    }
}

/// `HealthWidget` / `DistanceWidget`: hidden by default; shown, the
/// target's percent and points and its distance from me; hidden in an
/// outpost with "Hide in outposts"; nothing without a target.
#[test]
fn the_widgets_show_the_targets_health_and_distance() {
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Explorable);
    let view = view_of(vec![agent(ME, 0.0, 0.0), agent(9, 300.0, 400.0)]);
    let target = Some((9, 0.5, 480));
    ui.qol_frame(&mut tree, &service, Some(&view), target);
    assert_eq!(
        ui.qol_widget_texts(&mut tree),
        [Vec::<String>::new(), Vec::new()]
    );
    on(&mut ui, EdenPref::HealthWidget, true);
    on(&mut ui, EdenPref::DistanceWidget, true);
    ui.qol_frame(&mut tree, &service, Some(&view), target);
    assert_eq!(
        ui.qol_widget_texts(&mut tree),
        [
            vec![
                "Health".to_owned(),
                "50%".to_owned(),
                "240 / 480".to_owned()
            ],
            vec!["Distance".to_owned(), "10 %".to_owned(), "500".to_owned()],
        ]
    );
    ui.qol_frame(&mut tree, &service, Some(&view), None);
    assert_eq!(
        ui.qol_widget_texts(&mut tree),
        [Vec::<String>::new(), Vec::new()]
    );
    on(&mut ui, EdenPref::HealthHideOutpost, true);
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Outpost),
        ..NameContext::default()
    });
    ui.qol_frame(&mut tree, &service, Some(&view), target);
    let [health, distance] = ui.qol_widget_texts(&mut tree);
    assert_eq!(health, Vec::<String>::new());
    assert_eq!(distance.len(), 3);
}

/// A group ping is tapped with its name; another channel's is not; the
/// player rows are tapped as they are.
#[test]
fn the_feed_taps_pings_and_player_rows() {
    let group = eden_client::chat::CommType::Group.wire();
    let mut units = vec![0x778, 0x10a, 0xba9, 0x107];
    units.extend("Ann Example".encode_utf16());
    units.extend([0x1, 0x1]);
    let ping = ChatFeedItem::Message(link_message(group, &units));
    assert_eq!(
        QolTap::of(&ping),
        Some(QolTap::Ping("Ann Example".encode_utf16().collect()))
    );
    let all = eden_client::chat::CommType::All.wire();
    assert_eq!(
        QolTap::of(&ChatFeedItem::Message(link_message(all, &units))),
        None
    );
    assert_eq!(
        QolTap::of(&ChatFeedItem::Blank { slot: 3 }),
        Some(QolTap::Blank { slot: 3 })
    );
    // The link's `60` record becomes a feed row, then a tap.
    let rows = eden_feeds::chat_feed::player_rows(&[eden_link::kinds::KindEvent::Badges {
        player: 3,
        set: 4,
        clear: 7,
    }]);
    let taps: Vec<_> = rows.iter().filter_map(QolTap::of).collect();
    assert_eq!(
        taps,
        [QolTap::Badges {
            slot: 3,
            set: 4,
            clear: 7
        }]
    );
}

/// `ResignLogModule`: once every other connected party player resigned
/// and I have not, the warning goes to the chat (its switch on; off by
/// default).
#[test]
fn the_last_to_resign_warning_follows_the_resigns() {
    use eden_client::qol::resign::RESIGNED_PREFIX;
    use eden_link::game::PartyMessage;
    let mut tree = tree();
    let mut ui = world(&mut tree, MissionMap::Explorable);
    let party = eden_client::session::flow::mock::MOCK_PARTY;
    let event =
        |m| eden_feeds::party_feed::PartyFeedItem::Event(eden_link::game::PartyEvent::Message(m));
    ui.pump_party(
        vec![event(PartyMessage::MemberAdd {
            party,
            player: 5,
            flags: eden_client::party::FLAG_LOW.try_into().unwrap(),
        })],
        None,
        &mut tree,
    );
    ui.chat.push([ChatFeedItem::Player {
        slot: 5,
        name: u("Bo Example"),
    }]);
    let table = FriendTable::new();
    let _ = ui.qol_lines(&table, &[]);
    let resign = || {
        let mut units = RESIGNED_PREFIX.to_vec();
        units.extend(u("Bo Example"));
        units.push(0x1);
        ChatFeedItem::Message(link_message(
            eden_client::chat::CommType::All.wire(),
            &units,
        ))
    };
    ui.chat.push([resign()]);
    assert_eq!(ui.qol_lines(&table, &[]), [], "off by default");
    on(&mut ui, EdenPref::LastToResign, true);
    ui.chat.push([resign()]);
    assert_eq!(ui.qol_lines(&table, &[]), [Line::LastToResign]);
}

/// `ClockWidget`: hidden by default; shown, one `HH:MM` line (24 h by
/// default), `HH:MM:SS` with seconds. The time is the local one: 13:05 UTC in a
/// zone 2 h east is 15:05 (a fixed clock and offset injected).
#[test]
fn the_clock_widget_shows_the_local_time() {
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    ui.qol_frame(&mut tree, &service, None, None);
    assert_eq!(ui.qol_clock_text(&mut tree), Vec::<String>::new());
    on(&mut ui, EdenPref::ClockWidget, true);
    ui.qol_frame(&mut tree, &service, None, None);
    let [line] = ui.qol_clock_text(&mut tree).try_into().expect("one line");
    assert_eq!(line.len(), 5, "{line}");
    assert_eq!(line.as_bytes()[2], b':', "{line}");
    on(&mut ui, EdenPref::ClockWidgetSeconds, true);
    ui.qol_frame(&mut tree, &service, None, None);
    let [line] = ui.qol_clock_text(&mut tree).try_into().expect("one line");
    assert_eq!(line.len(), 8, "{line}");
    on(&mut ui, EdenPref::ClockWidgetSeconds, false);
    let utc = (13 * 3600 + 5 * 60 + 9) * 10_000_000_u64;
    ui.hud.qol.clock_at = Some((utc, 2 * 3600));
    ui.qol_frame(&mut tree, &service, None, None);
    assert_eq!(ui.qol_clock_text(&mut tree), ["15:05"]);
    ui.hud.qol.clock_at = Some((utc, -3 * 3600));
    ui.qol_frame(&mut tree, &service, None, None);
    assert_eq!(ui.qol_clock_text(&mut tree), ["10:05"]);
}

/// The Clock widget opens at GWToolbox's first place and size; once moved its
/// place is saved in its four prefs, and shown again it opens there. Catches a
/// place not saved or not reopened.
#[test]
fn the_clock_widget_keeps_where_it_was_left() {
    use eden_client::options::{CLOCK_PLACE_PREFS, PrefId};
    use eden_ui::game::GameInput;
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    // The main window opens at the same first place
    // (`ImGui`'s 60,60), over the clock.
    on(&mut ui, EdenPref::MainWindow, false);
    on(&mut ui, EdenPref::ClockWidget, true);
    ui.qol_frame(&mut tree, &service, None, None);
    let frame = ui.hud.qol.clock.frame_id().expect("shown");
    let unit = tree.scale().px_per_unit;
    let r = tree.rect(frame).expect("placed");
    assert_eq!(
        [r.x, r.y, r.w, r.h].map(|v| (v * unit).round()),
        [60.0, 60.0, 250.0, 90.0]
    );
    let place = |ui: &WorldUi| CLOCK_PLACE_PREFS.map(|p| ui.options.pref(PrefId::Eden(p)));
    assert_eq!(place(&ui), [0; 4], "nothing saved before a move");
    let press = |tree: &mut Tree, at: [f32; 2], pressed| {
        tree.input(GameInput::PointerMoved(at));
        tree.input(GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        });
    };
    // Locked (GWToolbox's widgets start locked) a drag
    // moves nothing; "Unlock Move All" lets it move.
    press(&mut tree, [100.0, 100.0], true);
    press(&mut tree, [300.0, 200.0], false);
    ui.qol_frame(&mut tree, &service, None, None);
    assert_eq!(place(&ui), [0; 4], "locked: not moved");
    on(&mut ui, EdenPref::WidgetsUnlocked, true);
    ui.qol_frame(&mut tree, &service, None, None);
    press(&mut tree, [100.0, 100.0], true);
    press(&mut tree, [300.0, 200.0], false);
    ui.qol_frame(&mut tree, &service, None, None);
    assert_eq!(place(&ui), [260, 160, 250, 90], "saved in device px");
    on(&mut ui, EdenPref::ClockWidget, false);
    ui.qol_frame(&mut tree, &service, None, None);
    on(&mut ui, EdenPref::ClockWidget, true);
    ui.qol_frame(&mut tree, &service, None, None);
    let frame = ui.hud.qol.clock.frame_id().expect("shown again");
    let r = tree.rect(frame).expect("placed");
    assert_eq!(
        [r.x, r.y].map(|v| (v * unit).round()),
        [260.0, 160.0],
        "reopened there"
    );
}

/// The client's title line: a player's displayed tier (a `243`
/// row and its `244`) names its tag's title while hovered in an outpost;
/// not hovered, or in an explorable area, no title.
#[test]
fn a_hovered_players_title_rides_its_tag_in_an_outpost() {
    use eden_link::game::TitleMessage;
    use eden_link::kinds::EncodedText;
    // Another player in the outpost: player 5 is agent `BO`.
    const BO: u32 = 9;
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::stepped_resources();
    let mut service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    ui.titles.pump(&TitleMessage::Tier {
        tier: 0x55,
        flags: 0,
        rank: 3,
        name: EncodedText(vec![0x108, 0x107, 0x41, 0x1]),
    });
    ui.pump_party(
        vec![eden_feeds::party_feed::PartyFeedItem::PlayerAgent {
            player: 5,
            agent: BO,
        }],
        None,
        &mut tree,
    );
    ui.titles.pump(&TitleMessage::TierSelected {
        player: 5,
        tier: 0x55,
    });
    // The records a player's tag needs (as the world UI's mask tests).
    let context = |map| NameContext {
        map: Some(map),
        identities: std::rc::Rc::new([(BO, identity(0x3000_0005, 0))].into()),
        own: Some(identity(0x3000_0001, 0)),
        names: std::sync::Arc::default(),
    };
    ui.set_name_context(context(MissionMap::Outpost));
    let me = |hovered| TagAgent {
        hovered,
        player: true,
        kind: None,
        // In front of the camera, as the world UI's tag tests place it.
        position: [0.0, 500.0, -102.0],
        name: eden_client::agent_text::names::player_name(&u("Bo Example")),
        ..agent(BO, 0.0, 0.0)
    };
    let view = |hovered| view_of(vec![me(hovered)]);
    let titled = |ui: &mut WorldUi, tree: &mut Tree| {
        let frame = ui.names.frame(BO).expect("the tag");
        tree.control_mut::<eden_ui::game::agent_text::NameTag>(frame)
            .expect("a tag")
            .title_set()
    };
    ui.frame(&mut tree, &mut res, &mut service, Some(&view(true)));
    assert!(titled(&mut ui, &mut tree), "hovered, in an outpost");
    ui.frame(&mut tree, &mut res, &mut service, Some(&view(false)));
    // An unhovered ally may have no tag at all: then no title either.
    if ui.names.frame(BO).is_some() {
        assert!(!titled(&mut ui, &mut tree), "not hovered");
    }
    ui.set_name_context(context(MissionMap::Explorable));
    ui.frame(&mut tree, &mut res, &mut service, Some(&view(true)));
    assert!(!titled(&mut ui, &mut tree), "explorable");
    // One's own character, hovered in an
    // outpost, keeps its name but shows no title. Fails when the
    // controlled-agent filter is dropped.
    ui.pump_party(
        vec![eden_feeds::party_feed::PartyFeedItem::Event(
            eden_link::game::PartyEvent::Controlled(BO),
        )],
        None,
        &mut tree,
    );
    ui.set_name_context(context(MissionMap::Outpost));
    ui.frame(&mut tree, &mut res, &mut service, Some(&view(true)));
    assert!(ui.names.frame(BO).is_some(), "the name stays");
    assert!(!titled(&mut ui, &mut tree), "own character");
}

/// `60` for a player's slot reaches its agent's tag as the
/// row's word (`(old & !clear) | set`), `90` zeroes it, and the played
/// character's bit `0x2` is GWToolbox's `IsMelandrusAccord()`. Catches the tap
/// dropped, the badges keyed by agent instead of slot, the blank leaving them,
/// or the Accord read from another bit.
#[test]
fn a_players_badges_ride_its_tag_and_the_accord_is_ours() {
    use eden_client::qol::beta_modes::BetaModes;
    const BO: u32 = 9;
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::stepped_resources();
    let mut service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    ui.pump_party(
        vec![eden_feeds::party_feed::PartyFeedItem::PlayerAgent {
            player: 5,
            agent: BO,
        }],
        None,
        &mut tree,
    );
    // The played character is drawn too: its player id comes off its own
    // tagged model id (`agent_player_id`).
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Outpost),
        identities: std::rc::Rc::new(
            [
                (BO, identity(0x3000_0005, 0)),
                (ME, identity(0x3000_0001, 0)),
            ]
            .into(),
        ),
        own: Some(identity(0x3000_0001, 0)),
        names: std::sync::Arc::default(),
    });
    let view = view_of(vec![TagAgent {
        hovered: true,
        player: true,
        kind: None,
        position: [0.0, 500.0, -102.0],
        name: eden_client::agent_text::names::player_name(&u("Bo Example")),
        ..agent(BO, 0.0, 0.0)
    }]);
    let shown = |ui: &mut WorldUi, tree: &mut Tree| {
        let frame = ui.names.frame(BO).expect("the tag");
        tree.control_mut::<eden_ui::game::agent_text::NameTag>(frame)
            .expect("a tag")
            .badges()
    };
    let me = u16::try_from(MOCK_PLAYER_ID).unwrap();
    ui.chat.push([
        ChatFeedItem::Badges {
            slot: 5,
            set: 0x1,
            clear: 0x7,
        },
        ChatFeedItem::Badges {
            slot: 5,
            set: 0x4,
            clear: 0,
        },
        ChatFeedItem::Badges {
            slot: me,
            set: 0x5,
            clear: 0x7,
        },
    ]);
    let _ = ui.qol_lines(&FriendTable::new(), &[]);
    ui.frame(&mut tree, &mut res, &mut service, Some(&view));
    assert_eq!(shown(&mut ui, &mut tree), BetaModes(0x5));
    assert!(!ui.qol_melandrus_accord(), "Dhuum and Reforged only");
    ui.chat.push([ChatFeedItem::Badges {
        slot: me,
        set: 0x2,
        clear: 0x7,
    }]);
    let _ = ui.qol_lines(&FriendTable::new(), &[]);
    assert!(ui.qol_melandrus_accord());
    ui.chat.push([ChatFeedItem::Blank { slot: 5 }]);
    let _ = ui.qol_lines(&FriendTable::new(), &[]);
    ui.frame(&mut tree, &mut res, &mut service, Some(&view));
    assert_eq!(shown(&mut ui, &mut tree), BetaModes::NONE, "blanked");
}

/// A monster spawned on an agent id a player
/// held earlier (`89`'s player → agent map keeps the old pair) shows no
/// badge: the player id is the agent's own (an NPC has none), read off its
/// current `32` model id. Catches the badge player taken from the `89` map
/// again.
#[test]
fn a_monster_on_a_reused_player_agent_id_shows_no_badge() {
    use eden_client::qol::beta_modes::BetaModes;
    const REUSED: u32 = 9;
    const PLAYER: u16 = 5;
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::stepped_resources();
    let mut service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    ui.pump_party(
        vec![eden_feeds::party_feed::PartyFeedItem::PlayerAgent {
            player: u32::from(PLAYER),
            agent: REUSED,
        }],
        None,
        &mut tree,
    );
    ui.chat.push([ChatFeedItem::Badges {
        slot: PLAYER,
        set: 0x1,
        clear: 0,
    }]);
    let _ = ui.qol_lines(&FriendTable::new(), &[]);
    let view = view_of(vec![TagAgent {
        hovered: true,
        player: true,
        kind: None,
        position: [0.0, 500.0, -102.0],
        name: eden_client::agent_text::names::player_name(&u("Mantid Example")),
        ..agent(REUSED, 0.0, 0.0)
    }]);
    let mut shown = |ui: &mut WorldUi, tree: &mut Tree, model_id| {
        ui.set_name_context(NameContext {
            map: Some(MissionMap::Outpost),
            identities: std::rc::Rc::new([(REUSED, identity(model_id, 0))].into()),
            own: Some(identity(0x3000_0001, 0)),
            names: std::sync::Arc::default(),
        });
        ui.frame(tree, &mut res, &mut service, Some(&view));
        let frame = ui.names.frame(REUSED).expect("the tag");
        tree.control_mut::<eden_ui::game::agent_text::NameTag>(frame)
            .expect("a tag")
            .badges()
    };
    assert_eq!(
        shown(&mut ui, &mut tree, 0x3000_0000 | u32::from(PLAYER)),
        BetaModes(0x1),
        "the player on its own agent"
    );
    assert_eq!(
        shown(&mut ui, &mut tree, 0x2000_0123),
        BetaModes::NONE,
        "a monster on the reused id"
    );
}

/// Records what the world UI keeps in the string service.
#[derive(Default)]
struct Kept {
    next: u64,
    live: Vec<eden_client::ui_strings::WireHandle>,
}

impl eden_client::chat::WireSink for Kept {
    fn submit(
        &mut self,
        _: eden_client::ui_strings::WireText,
    ) -> eden_client::ui_strings::WireHandle {
        self.next = self.next.wrapping_add(1);
        let h = eden_client::ui_strings::WireHandle(self.next);
        self.live.push(h);
        h
    }

    fn release(&mut self, handle: eden_client::ui_strings::WireHandle) {
        self.live.retain(|&h| h != handle);
    }
}

/// `EnemyWindow::Draw`: hidden by default; shown, the
/// living enemies in range of the controlled agent, nearest first, each
/// "Lvl N" and its name (the level drops with its switch); the names
/// stay kept while shown and go with the window.
#[test]
fn the_enemy_window_lists_the_enemies_in_range() {
    use eden_client::agent_text::filter::{CharType, Relation};
    use eden_ui::game::list_window::Piece;
    let mut tree = tree();
    let mut ui = world(&mut tree, MissionMap::Explorable);
    let mut kept = Kept::default();
    let typed = |relation| eden_base::world_types::AgentType {
        ty: CharType {
            relation: Some(relation),
            ..CharType::default()
        },
        party_size: 0,
        consider: 0,
        team: None,
        word: 0,
        health: 1.0,
        living: true,
        object: None,
        identifier: 0,
        profession: 0,
        boss: false,
        weapon: false,
        combat: false,
        enc_name: 0,
    };
    let named = |id, x, y, name: &str| TagAgent {
        name: eden_client::agent_text::names::player_name(&u(name)),
        ..agent(id, x, y)
    };
    let view = view_of(vec![
        agent(ME, 0.0, 0.0),
        named(9, 300.0, 400.0, "Foe Far"),
        named(10, 100.0, 0.0, "Foe Near"),
        named(11, 50.0, 0.0, "Friend"),
        named(12, 3000.0, 0.0, "Foe Out"),
    ]);
    for (id, relation) in [
        (9, Relation::Enemy),
        (10, Relation::Enemy),
        (11, Relation::Ally),
        (12, Relation::Enemy),
    ] {
        ui.agent_types.insert(id, typed(relation));
    }
    ui.qol_lists(&mut tree, &mut kept, Some(&view));
    assert!(ui.hud.qol.enemies.window.is_none(), "hidden by default");
    on(&mut ui, EdenPref::EnemyWindow, true);
    ui.hud.qol.enemies.now_at = Some(0);
    ui.qol_lists(&mut tree, &mut kept, Some(&view));
    let rows = |ui: &WorldUi, tree: &mut Tree| {
        ui.hud.qol.enemies.window.as_ref().expect("open").rows(tree)
    };
    let shown = rows(&ui, &mut tree);
    let agents: Vec<_> = shown.iter().map(|r| r.agent).collect();
    assert_eq!(agents, [Some(10), Some(9)]);
    assert_eq!(shown[0].text[0], Piece::Plain("Lvl 0 ".to_owned()));
    assert!(matches!(shown[0].text[1], Piece::Key(_)));
    assert_eq!(shown[0].columns[1], "-");
    assert_eq!(kept.live.len(), 2, "the two names kept");
    on(&mut ui, EdenPref::EnemyLevel, false);
    ui.qol_lists(&mut tree, &mut kept, Some(&view));
    assert!(matches!(rows(&ui, &mut tree)[0].text[0], Piece::Key(_)));
    on(&mut ui, EdenPref::EnemyWindow, false);
    ui.qol_lists(&mut tree, &mut kept, Some(&view));
    assert!(ui.hud.qol.enemies.window.is_none());
    assert!(kept.live.is_empty(), "the names released");
}

/// `ExploitableCorpseWidget`: hidden by default; shown
/// (the skill switch off: the test has no bar), the dead, unused players
/// and fleshy NPCs in range of the controlled agent; none in an outpost.
#[test]
fn the_corpse_widget_counts_the_exploitable_corpses() {
    use eden_client::agent_stats::STATUS_DEAD;
    use eden_client::qol::corpses::{FLESHY, USED_CORPSE};
    use eden_link::game::ItemMessage;
    let mut tree = tree();
    let mut ui = world(&mut tree, MissionMap::Explorable);
    let mut kept = Kept::default();
    let body = |id, x: f32, player| TagAgent {
        player,
        ..agent(id, x, 0.0)
    };
    let view = view_of(vec![
        agent(ME, 0.0, 0.0),
        body(9, 100.0, true),
        body(10, 200.0, false),
        body(11, 300.0, false),
        body(12, 100.0, true),
        body(13, 3000.0, true),
    ]);
    let status = |agent, status| ItemMessage::AgentStatus {
        agent,
        status,
        init: true,
    };
    ui.party_host.pump_stats(
        &mut tree,
        &[
            status(9, STATUS_DEAD),
            status(10, STATUS_DEAD),
            status(11, STATUS_DEAD),
            status(12, STATUS_DEAD | USED_CORPSE),
            status(13, STATUS_DEAD),
        ],
    );
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Explorable),
        identities: std::rc::Rc::new([(10, identity(0, FLESHY)), (11, identity(0, 0))].into()),
        ..NameContext::default()
    });
    let line = |ui: &WorldUi, tree: &mut Tree| {
        ui.hud
            .qol
            .corpses
            .as_ref()
            .map_or_default(|w| w.texts(tree))
    };
    ui.qol_lists(&mut tree, &mut kept, Some(&view));
    assert_eq!(
        line(&ui, &mut tree),
        Vec::<String>::new(),
        "hidden by default"
    );
    on(&mut ui, EdenPref::CorpseWidget, true);
    on(&mut ui, EdenPref::CorpseOnlyWithSkill, false);
    ui.qol_lists(&mut tree, &mut kept, Some(&view));
    assert_eq!(line(&ui, &mut tree), ["2 exploitable corpses"]);
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Outpost),
        ..NameContext::default()
    });
    ui.qol_lists(&mut tree, &mut kept, Some(&view));
    assert_eq!(line(&ui, &mut tree), Vec::<String>::new(), "an outpost");
}

/// `BondsWidget`: the grid left of the party bars, a
/// band per bar, the player's Life Bond on the second member in its
/// column; only a press on it drops it (`CtoS 41`'s buff), and nothing
/// with `click_to_drop` off.
#[test]
#[allow(clippy::similar_names, reason = "test fixtures")]
fn the_bonds_grid_drops_only_the_pressed_bond() {
    use eden_client::qol::bonds;
    use eden_ui::game::Rect;
    const LIFE_BOND: u32 = 241;
    const PROTECTIVE_BOND: u32 = 263;
    let bars = [
        (7, Rect::new(500.0, 100.0, 200.0, 20.0)),
        (8, Rect::new(500.0, 124.0, 200.0, 20.0)),
    ];
    let columns = [PROTECTIVE_BOND, LIFE_BOND];
    let buffs = [bonds::Buff {
        buff_id: 77,
        skill: LIFE_BOND,
        target: 8,
    }];
    let prefs = bonds::BondPrefs {
        shown: true,
        ..bonds::BondPrefs::default()
    };
    let (view, cells) = super::bonds_view(prefs, &bars, &columns, &buffs, |_| (Some(5), 0));
    // The background row's colour, RGBA.
    assert_eq!(view.background, Some([0, 0, 0, 76]));
    let tinted = bonds::BondPrefs {
        background: 0x8040_2010,
        ..prefs
    };
    let (blue, _) = super::bonds_view(tinted, &bars, &columns, &buffs, |_| (Some(5), 0));
    assert_eq!(blue.background, Some([0x40, 0x20, 0x10, 0x80]));
    assert_eq!(view.rect, Rect::new(396.0, 100.0, 40.0, 44.0));
    assert_eq!(view.rows, [Some([0.0, 20.0]), Some([24.0, 20.0])]);
    assert_eq!(view.icons.len(), 1);
    assert_eq!((view.icons[0].row, view.icons[0].column), (1, 1));
    let members = [7, 8].map(|agent| bonds::Member { agent, ally: false });
    let press = |p, at| super::bond_press(p, (&columns, &members), (&cells, &buffs), at);
    assert_eq!(press(prefs, None), bonds::Press::None);
    assert_eq!(
        press(prefs, Some((0, 1))),
        bonds::Press::Cast {
            skill: LIFE_BOND,
            target: 7
        },
        "an empty cell casts (`click_to_cast`)"
    );
    assert_eq!(press(prefs, Some((1, 1))), bonds::Press::Drop(vec![77]));
    let no_drop = bonds::BondPrefs {
        click_drop: false,
        ..prefs
    };
    assert_eq!(press(no_drop, Some((1, 1))), bonds::Press::None);
}

/// `NotePadWindow`: opened and closed by its switch, its text kept.
#[test]
fn the_notepad_opens_and_closes_by_its_switch() {
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    ui.qol_frame(&mut tree, &service, None, None);
    assert!(ui.hud.qol.notepad.window.is_none());
    on(&mut ui, EdenPref::Notepad, true);
    ui.qol_frame(&mut tree, &service, None, None);
    let edit = ui.hud.qol.notepad.window.as_ref().expect("open").edit;
    assert!(tree.rect(edit).is_some(), "the edit is in the tree");
    on(&mut ui, EdenPref::Notepad, false);
    ui.qol_frame(&mut tree, &service, None, None);
    assert!(ui.hud.qol.notepad.window.is_none());
    assert!(tree.rect(edit).is_none(), "its frames are gone");
}

/// A note typed in the world's last frame is saved when the world goes, not
/// two seconds later. **Fails if** leaving does not save the open Notepad.
#[test]
fn leaving_the_world_saves_the_note() {
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    on(&mut ui, EdenPref::Notepad, true);
    ui.qol_frame(&mut tree, &service, None, None);
    let edit = ui.hud.qol.notepad.window.as_ref().expect("open").edit;
    tree.set_key_focus(Some(edit));
    let _ = tree.text('a');
    ui.qol_frame(&mut tree, &service, None, None);
    let note = vec![u16::from(b'a')];
    let saved = |ui: &WorldUi| ui.hud.qol.notepad.saved.values().any(|n| *n == note);
    assert!(!saved(&ui), "waiting for the typing to stop");
    ui.leaving(&mut tree);
    assert!(saved(&ui));
}

/// Catches the tabs' files losing a tab, its name, order or note, the legacy
/// single note not opening as "Note 1", or a closed tab's file staying.
#[test]
fn the_notepad_tabs_round_trip_through_their_files() {
    use super::Notepad;
    use eden_client::qol::notepad;
    let dir = std::env::temp_dir().join(format!("eden-notepad-tabs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let store = dir.join("notepad.txt");
    std::fs::write(&store, "the old note").expect("legacy");
    let mut pad = Notepad::default();
    let mut notes = pad.load(Some(&store));
    assert_eq!(
        (pad.saved_index.clone(), notes.tabs[0].name.as_str()),
        (None, "Note 1")
    );
    assert_eq!(notes.tabs[0].text, u("the old note"));
    notes.add("Runs", None);
    notes.tabs[1].text = u("second");
    notes.add("", None);
    notes.move_tab(2, 0);
    assert_eq!(
        pad.unsaved(&notes),
        (vec![0, 1], true),
        "an empty note needs no file"
    );
    pad.save(Some(&store), &notes);
    assert_eq!(pad.unsaved(&notes), (vec![], false));
    let mut again = Notepad::default();
    assert_eq!(again.load(Some(&store)), notes);
    assert!(again.saved_index.is_some());
    pad.forget(Some(&store), &[1]);
    assert!(!dir.join(notepad::file_name(1)).exists());
    assert!(dir.join(notepad::file_name(0)).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A long note in a script of three UTF-8 bytes a character, inside the
/// edit box's limit, loads back whole after a save. Catches a read cap in bytes
/// that cuts what the box let the player type.
#[test]
fn a_long_cjk_note_survives_a_save_and_a_load() {
    use super::Notepad;
    let dir = std::env::temp_dir().join(format!("eden-notepad-cjk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let store = dir.join("notepad.txt");
    let mut pad = Notepad::default();
    let mut notes = pad.load(Some(&store));
    let text: String = "田中太郎".chars().cycle().take(15_000).collect();
    notes.tabs[0].text = u(&text);
    pad.save(Some(&store), &notes);
    let back = Notepad::default().load(Some(&store));
    assert_eq!(back.tabs[0].text.len(), 15_000);
    assert_eq!(back, notes);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Catches the player's notes lost to a tab index that did not read: a new
/// "Note 1" takes note 0's file, and the index forgets the others; or a note
/// that did not read saved over by an edit.
///
/// Fails if a save or a tab's close does not ask `Held`.
#[test]
fn unreadable_notepad_files_are_not_saved_over() {
    use super::Notepad;
    let dir = std::env::temp_dir().join(format!("eden-notepad-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let store = dir.join("notepad.txt");
    let (index, note) = (dir.join("notepad_tabs.txt"), dir.join("notepad_0.txt"));
    let read = |p: &std::path::Path| std::fs::read(p).expect("read");
    std::fs::write(&note, "kept").expect("write");
    std::fs::write(&index, b"\xff\xfe0\0").expect("write");
    let mut pad = Notepad::default();
    let mut notes = pad.load(Some(&store));
    notes.tabs[0].text = u("new");
    pad.save(Some(&store), &notes);
    pad.forget(Some(&store), &[0]);
    assert_eq!(
        (read(&note), read(&index)),
        (b"kept".to_vec(), b"\xff\xfe0\0".to_vec())
    );
    assert_eq!(pad.unsaved(&notes), (vec![0], true), "shown as unsaved");

    std::fs::write(&index, "0\tOne\n1\tTwo\n").expect("write");
    std::fs::write(&note, b"caf\xe9").expect("write");
    let mut pad = Notepad::default();
    let mut notes = pad.load(Some(&store));
    assert!(!notes.tabs[0].text.is_empty(), "what reads is shown");
    notes.tabs[0].text = u("new");
    notes.tabs[1].text = u("two");
    pad.save(Some(&store), &notes);
    assert_eq!(read(&note), b"caf\xe9");
    assert_eq!(read(&dir.join("notepad_1.txt")), b"two");
    assert_eq!(pad.unsaved(&notes).0, vec![0]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other widgets (here the Timer widget and
/// the Title Tracker) keep their default place and start locked: clicks
/// pass through and a drag moves nothing; "Unlock Move All" lets the user
/// move one, the place is saved (the Timer's lines go with its body),
/// and the widget opened again opens there. Fails when `place_widgets` lacks
/// the by-name widgets.
#[test]
fn the_other_widgets_are_placed_by_the_user() {
    use eden_ui::game::timer_widget::{TIMER_RECT, TimerWidget};
    use eden_ui::game::title_track::TitleTrackWidget;
    use eden_ui::game::{GameInput, Rect};
    let mut tree = tree();
    let k = tree.scale().px_per_unit;
    let mut host = super::QolHost::default();
    let lines = [
        ("1:00".to_owned(), [0xff; 4]),
        ("2:00".to_owned(), [0xff; 4]),
    ];
    let mut timer = TimerWidget::new(TIMER_RECT, "TimerWidget");
    timer.set(&mut tree, &lines);
    let body = timer.body_frame().expect("a body");
    let title = TitleTrackWidget::open(&mut tree, &[], 100.0);
    let title_at = tree.rect(title.frame).expect("placed");
    host.place_widgets(&mut tree, false);
    let at = Rect::new(TIMER_RECT.x, TIMER_RECT.y, TIMER_RECT.w, 36.0);
    assert_eq!(tree.rect(body), Some(at), "the default place");
    assert_eq!(tree.rect(title.frame), Some(title_at));
    for f in [body, title.frame] {
        assert!(!tree.mouse_enabled(f), "locked: clicks pass through");
    }
    let drag = |tree: &mut Tree, from: [f32; 2], to: [f32; 2]| {
        for (p, pressed) in [(from, true), (to, false)] {
            let p = [p[0] * k, p[1] * k];
            tree.input(GameInput::PointerMoved(p));
            tree.input(GameInput::PointerButton {
                pos: p,
                primary: true,
                pressed,
            });
        }
    };
    drag(&mut tree, [30.0, 275.0], [130.0, 375.0]);
    host.place_widgets(&mut tree, false);
    assert_eq!(tree.rect(body), Some(at), "locked: not moved");
    host.place_widgets(&mut tree, true);
    drag(&mut tree, [30.0, 275.0], [130.0, 375.0]);
    host.place_widgets(&mut tree, true);
    let moved = Rect::new(at.x + 100.0, at.y + 100.0, at.w, at.h);
    assert_eq!(tree.rect(body), Some(moved), "unlocked: moved");
    let unit = |v: f32| (v * k).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "px"
    )]
    let px = [moved.x, moved.y, moved.w, moved.h].map(|v| unit(v) as u32);
    assert_eq!(host.layout.get("TimerWidget"), Some(px), "saved");
    let line = tree.children(body).first().copied().expect("a line");
    let line_at = tree.abs_rect(line).expect("placed");
    assert!((line_at.x - moved.x).abs() < 0.01, "the lines go with it");
    timer.close(&mut tree);
    let mut timer = TimerWidget::new(TIMER_RECT, "TimerWidget");
    timer.set(&mut tree, &lines);
    host.place_widgets(&mut tree, true);
    let body = timer.body_frame().expect("a body");
    assert_eq!(tree.rect(body), Some(moved), "reopened where it was left");
}

/// At first-run defaults (no saved place or lock) a primary click inside
/// Active Quest, Alcohol, Clock, Party Damage, Title Tracker and Bonds
/// (click to cast/drop off) reaches the world: they start locked, as
/// GWToolbox's widgets (`lock_move = lock_size = true` → `NoInputs`).
/// Party Damage passes clicks while print by click is off (GWToolbox's column
/// always catches them). Fails when the damage host lacks `set_clickable`.
#[test]
fn locked_widgets_pass_a_click_to_the_world() {
    use eden_ui::game::FrameId;
    use eden_ui::game::active_quest::{ActiveQuestView, ActiveQuestWidget};
    use eden_ui::game::alcohol::{AlcoholView, AlcoholWidget};
    use eden_ui::game::bonds::{BondsGrid, BondsView};
    use eden_ui::game::clock_widget::DEFAULT_PLACE;
    use eden_ui::game::title_track::{TitleTrackWidget, TrackRowView};
    let mut tree = tree();
    let k = tree.scale().px_per_unit;
    let mut host = super::QolHost::default();
    let quest = ActiveQuestWidget::open(&mut tree);
    quest.update(&mut tree, &ActiveQuestView::default());
    let alcohol = AlcoholWidget::open(
        &mut tree,
        &AlcoholView {
            timer: "1:00".to_owned(),
        },
    );
    let title = TitleTrackWidget::open(
        &mut tree,
        &[TrackRowView {
            title: None,
            tier: None,
            overlay: None,
            percent: 0.5,
            secondary: 0.0,
        }],
        100.0,
    );
    let bonds = BondsGrid::open(&mut tree);
    let grid = BondsView {
        rect: eden_ui::game::Rect::new(500.0, 300.0, 66.0, 44.0),
        rows: vec![Some([0.0, 22.0]), Some([22.0, 22.0])],
        cell: 22.0,
        ..BondsView::default()
    };
    bonds.set(&mut tree, grid, false);
    let _ = host
        .clock
        .frame(&mut tree, Some("12:00"), 16, DEFAULT_PLACE);
    host.place_widgets(&mut tree, false);
    let clock = host.clock.frame_id().expect("the clock");
    let passes = |tree: &Tree, name: &str, frame: FrameId| {
        let r = tree.abs_rect(frame).expect("placed");
        assert!(r.w > 0.0 && r.h > 0.0, "{name}: shown with a size");
        // The widget (or a frame of its own) never takes the click; another
        // frame under it may (Party Damage's column lies over the party
        // window it snaps to).
        let owns = |mut f: FrameId| loop {
            if f == frame {
                break true;
            }
            match tree.parent(f) {
                Some(p) => f = p,
                None => break false,
            }
        };
        for p in [
            [r.x + 1.0, r.y + 1.0],
            [r.x + r.w * 0.5, r.y + r.h * 0.5],
            [r.x + r.w - 1.0, r.y + r.h - 1.0],
        ] {
            let px = [p[0] * k, p[1] * k];
            let hit = tree.hit_name(px).map(|(f, _)| f);
            // Taken over the root: a window skin's (its own, never drawn).
            let taken = tree.wants_pointer(px) && hit.is_none_or(|f| f == tree.root() || owns(f));
            assert!(
                !taken,
                "{name}: a click at {p:?} in {r:?} is caught by {hit:?}"
            );
        }
    };
    for (name, frame) in [
        ("Active Quest", quest.frame),
        ("Alcohol", alcohol.frame),
        ("Title Tracker", title.frame),
        ("Bonds", bonds.frame),
        ("Clock", clock),
    ] {
        passes(&tree, name, frame);
    }
    // Party Damage through its host, at its prefs' defaults (print by click
    // off), on a tree of its own (its shot opens a party window).
    let mut tree = self::tree();
    let mut ui = world(&mut tree, MissionMap::Explorable);
    ui.damage_shot(&mut tree);
    let damage = ui.damage_window_frame().expect("the column");
    passes(&tree, "Party Damage", damage);
    // Ctrl+click printing on: the column takes clicks again.
    on(&mut ui, EdenPref::DamageClickPrint, true);
    ui.damage_frame(&mut tree);
    let r = tree.abs_rect(damage).expect("placed");
    let corner = [(r.x + 1.0) * k, (r.y + 1.0) * k];
    assert!(tree.wants_pointer(corner), "print by click: the column's");
}

/// The Health widget's lines take their size
/// rows (GWToolbox's defaults 20 / 40 / 24 px), a changed row shows at
/// the next frame, not only at a reopen; the Notepad takes its own.
/// Fails when `qol_frame` does not call `qol_text_sizes`.
#[test]
fn the_widgets_take_their_text_sizes_at_once() {
    use eden_client::qol::text_size::{NOT_DRAWN, font_size};
    use eden_ui::game::text_size::line_height;
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Explorable);
    let view = view_of(vec![agent(ME, 0.0, 0.0), agent(9, 300.0, 400.0)]);
    on(&mut ui, EdenPref::HealthWidget, true);
    let target = Some((9, 0.5, 480));
    ui.qol_frame(&mut tree, &service, Some(&view), target);
    let heights = |ui: &WorldUi, tree: &Tree| -> Vec<f32> {
        let w = ui.hud.qol.health.as_ref().expect("open");
        w.lines
            .iter()
            .map(|&f| tree.rect(f).expect("a line").h)
            .collect()
    };
    let scale = *tree.scale();
    let h = |px| line_height(px, &scale);
    let want = [
        font_size::HEADER1,
        font_size::WIDGET_SMALL,
        font_size::WIDGET_LABEL,
    ];
    assert_eq!(heights(&ui, &tree), want.map(h));
    ui.set_option_pref(PrefId::Eden(EdenPref::HealthTextPercent), font_size::TEXT);
    ui.set_option_pref(PrefId::Eden(EdenPref::HealthTextHeader), NOT_DRAWN);
    ui.qol_frame(&mut tree, &service, Some(&view), target);
    assert_eq!(
        heights(&ui, &tree),
        [h(NOT_DRAWN), h(font_size::TEXT), h(font_size::WIDGET_LABEL)]
    );
    on(&mut ui, EdenPref::Notepad, true);
    ui.set_option_pref(
        PrefId::Eden(EdenPref::NotepadTextSize),
        font_size::WIDGET_LARGE,
    );
    ui.qol_frame(&mut tree, &service, Some(&view), target);
    assert!(ui.hud.qol.notepad.window.is_some());
}

/// The Distance widget's percent line takes its
/// range's colour row (500 units: Earshot), the header and the units
/// stay white; a changed row shows at the next frame. Fails when the band's
/// colour is never handed to the line.
#[test]
fn the_distance_percent_takes_its_range_colour() {
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Explorable);
    let view = view_of(vec![agent(ME, 0.0, 0.0), agent(9, 300.0, 400.0)]);
    on(&mut ui, EdenPref::DistanceWidget, true);
    ui.set_option_pref(PrefId::Eden(EdenPref::DistanceColourEarshot), 0xff00_ff00);
    ui.set_option_pref(PrefId::Eden(EdenPref::DistanceColourArea), 0xffff_0000);
    let target = Some((9, 0.5, 480));
    ui.qol_frame(&mut tree, &service, Some(&view), target);
    let colours = |ui: &WorldUi, tree: &mut Tree| -> Vec<Option<[u8; 4]>> {
        let w = ui.hud.qol.distance.as_ref().expect("open");
        (0..3).map(|i| w.colour(tree, i)).collect()
    };
    let white = Some([0xff; 4]);
    assert_eq!(
        colours(&ui, &mut tree),
        [white, Some([0, 0xff, 0, 0xff]), white]
    );
    ui.set_option_pref(PrefId::Eden(EdenPref::DistanceColourEarshot), 0x8000_00ff);
    ui.qol_frame(&mut tree, &service, Some(&view), target);
    assert_eq!(colours(&ui, &mut tree)[1], Some([0, 0, 0xff, 0x80]));
}

/// The main window opens by default with
/// GWToolbox's default buttons; a click on "Travel" shows the Travel
/// window (the button lit at the next frame), a second hides it; with
/// "Close other windows", showing Builds hides Travel; its switch off
/// closes it. Fails when the presses are dropped (never applied).
#[test]
fn the_main_window_toggles_its_windows() {
    use eden_client::eden_text::EdenText;
    use eden_ui::game::Notify;
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    // Closed by default: opened as a saved prefs file would.
    on(&mut ui, EdenPref::MainWindow, true);
    ui.qol_frame(&mut tree, &service, None, None);
    let labels = |ui: &WorldUi| -> Vec<(EdenText, bool)> {
        ui.hud
            .qol
            .main_window
            .window()
            .expect("open")
            .view()
            .buttons
            .iter()
            .map(|b| (b.label, b.lit))
            .collect()
    };
    assert_eq!(
        labels(&ui),
        [
            (EdenText::BuildsTitle, false),
            (EdenText::HeroBuildsTitle, false),
            (EdenText::TravelTitle, false),
            (EdenText::TradeWindowTitle, false),
            (EdenText::DailyTitle, false),
            (EdenText::MainSettings, false),
            (EdenText::AccountInvTitle, false),
            (EdenText::ArmoryTitle, false),
            (EdenText::CompletionTitle, false),
        ]
    );
    let press = |ui: &mut WorldUi, tree: &mut Tree, i: usize| {
        let b = ui.hud.qol.main_window.window().expect("open").buttons()[i];
        assert!(ui.hud.qol.main_window.on_notify(Notify::Activated(b)));
        ui.qol_frame(tree, &service, None, None);
    };
    let shown = |ui: &WorldUi, p: EdenPref| ui.options.pref(PrefId::Eden(p)) != 0;
    press(&mut ui, &mut tree, 2);
    assert!(shown(&ui, EdenPref::TravelWindow));
    ui.qol_frame(&mut tree, &service, None, None);
    assert!(labels(&ui)[2].1, "lit");
    press(&mut ui, &mut tree, 2);
    assert!(!shown(&ui, EdenPref::TravelWindow));
    on(&mut ui, EdenPref::MainWindowOnePanel, true);
    press(&mut ui, &mut tree, 2);
    press(&mut ui, &mut tree, 0);
    assert!(shown(&ui, EdenPref::BuildsWindow));
    assert!(!shown(&ui, EdenPref::TravelWindow), "one panel at a time");
    on(&mut ui, EdenPref::MainShowPcons, true);
    ui.qol_frame(&mut tree, &service, None, None);
    assert_eq!(labels(&ui)[0].0, EdenText::PconsTitle, "by weight");
    // Settings opens Eden's Options and closes it again (one
    // panel: it hides Builds, a listed window).
    let settings = labels(&ui)
        .iter()
        .position(|&(l, _)| l == EdenText::MainSettings)
        .expect("Settings listed");
    press(&mut ui, &mut tree, settings);
    assert!(ui.options.is_open(), "Settings opens the Options");
    assert!(!shown(&ui, EdenPref::BuildsWindow), "one panel at a time");
    ui.qol_frame(&mut tree, &service, None, None);
    assert!(labels(&ui)[settings].1, "lit while open");
    press(&mut ui, &mut tree, settings);
    assert!(!ui.options.is_open(), "a second press closes them");
    on(&mut ui, EdenPref::MainWindow, false);
    ui.qol_frame(&mut tree, &service, None, None);
    assert!(ui.hud.qol.main_window.window().is_none(), "its switch off");
}

/// Every window and widget the main window can list has its
/// button when its "Show in main window" box is on, and none when it is
/// off; a click on a widget's button shows the widget. Fails when a window or
/// widget is dropped from `buttons`' filter.
#[test]
fn every_ported_window_has_its_button_and_its_switch_hides_it() {
    use eden_client::qol::main_window::{Target, WIDGETS, elements};
    use eden_ui::game::Notify;
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Outpost);
    on(&mut ui, EdenPref::MainWindow, true);
    let labels = |ui: &WorldUi| -> Vec<eden_client::eden_text::EdenText> {
        ui.hud
            .qol
            .main_window
            .window()
            .expect("open")
            .view()
            .buttons
            .iter()
            .map(|b| b.label)
            .collect()
    };
    for w in elements() {
        on(&mut ui, w.in_main, false);
    }
    for w in elements() {
        on(&mut ui, w.in_main, true);
        ui.qol_frame(&mut tree, &service, None, None);
        assert_eq!(labels(&ui), [w.label], "{}", w.name);
        on(&mut ui, w.in_main, false);
        ui.qol_frame(&mut tree, &service, None, None);
        assert!(labels(&ui).is_empty(), "{} hidden by its box", w.name);
    }
    for w in &WIDGETS {
        let Target::Window(shown) = w.target else {
            panic!("{} has no switch", w.name);
        };
        on(&mut ui, shown, false);
        on(&mut ui, w.in_main, true);
        ui.qol_frame(&mut tree, &service, None, None);
        let b = ui.hud.qol.main_window.window().expect("open").buttons()[0];
        assert!(ui.hud.qol.main_window.on_notify(Notify::Activated(b)));
        ui.qol_frame(&mut tree, &service, None, None);
        assert!(
            ui.options.pref(PrefId::Eden(shown)) != 0,
            "{} shown",
            w.name
        );
        on(&mut ui, shown, false);
        on(&mut ui, w.in_main, false);
    }
}

fn list_rows(rows: &[&[&str]]) -> Vec<eden_client::qol::lists::Row> {
    rows.iter()
        .map(|r| r.iter().map(|&c| c.to_owned()).collect())
        .collect()
}

/// A player's message `text` from player slot `slot` on `channel`.
fn said(channel: u8, slot: u16, text: &str) -> eden_link::game::ChatMessage {
    use eden_network::game::chat::ChatAccumulator;
    use eden_network::game::typed::{ChatText, CommChannel, GameMessage};
    let mut units = vec![0x108, 0x107];
    units.extend(text.encode_utf16());
    units.push(0x1);
    let mut acc = ChatAccumulator::default();
    let _ = acc.push(&GameMessage::ChatChunk(ChatText(units)));
    acc.push(&GameMessage::ChatFinalize {
        player: slot,
        channel: CommChannel(channel),
    })
    .expect("a message")
}

/// The chat filter reads the Options words and
/// players lists live — a word hides a player's message in a ticked
/// channel (Local), not in an unticked one (Guild); a listed player's
/// slot hides its messages anywhere; an emptied list hides nothing.
/// Fails when the lists are not handed to the filter.
#[test]
fn cf_the_chat_filter_reads_its_lists() {
    use eden_client::chat::CommType;
    use eden_client::qol::lists::ListId;
    let mut ui = WorldUi::default();
    ui.hud.qol.names.insert(5, u("Mo Bro"));
    on(&mut ui, EdenPref::ChatFilterByContent, true);
    on(&mut ui, EdenPref::ChatFilterByAuthor, true);
    ui.options
        .set_list(ListId::ChatWords, list_rows(&[&["wts"]]));
    ui.options
        .set_list(ListId::ChatAuthors, list_rows(&[&["mo bro"]]));
    let local = CommType::All as u8;
    let guild = CommType::Guild as u8;
    let f = ui.qol_chat_filter_now();
    assert!(f.blocks(&said(local, 9, "WTS ecto")));
    assert!(
        !f.blocks(&said(guild, 9, "wts ecto")),
        "Guild is not ticked"
    );
    assert!(f.blocks(&said(guild, 5, "hello")), "a hidden player");
    assert!(!f.blocks(&said(local, 9, "hello")));
    ui.options.set_list(ListId::ChatWords, Vec::new());
    assert!(!ui.qol_chat_filter_now().blocks(&said(local, 9, "WTS ecto")));
}

/// The Trade window's "Only show messages containing" and
/// "Apply trade filters to local trade messages" with its alerts list
/// reach the chat filter: both on, a trade line matching no alert is
/// hidden, one matching shows, other channels are untouched; either
/// switch off hides nothing. Fails without `with_trade`.
#[test]
fn the_trade_alert_filter_reaches_local_trade() {
    use eden_client::chat::CommType;
    use eden_client::qol::lists::ListId;
    let mut ui = WorldUi::default();
    ui.options
        .set_list(ListId::TradeAlerts, list_rows(&[&["ecto"]]));
    let trade = CommType::Trade.wire();
    let local = CommType::All as u8;
    assert!(
        !ui.qol_chat_filter_now()
            .blocks(&said(trade, 9, "WTS armor"))
    );
    on(&mut ui, EdenPref::TradeFilterAlerts, true);
    assert!(
        !ui.qol_chat_filter_now()
            .blocks(&said(trade, 9, "WTS armor")),
        "local trade needs its own switch"
    );
    on(&mut ui, EdenPref::TradeFilterLocal, true);
    let f = ui.qol_chat_filter_now();
    assert!(f.blocks(&said(trade, 9, "WTS armor")));
    assert!(!f.blocks(&said(trade, 9, "WTS ectos")));
    assert!(
        !f.blocks(&said(local, 9, "WTS armor")),
        "not the trade channel"
    );
}

/// A typed `/alias` becomes its command lines, each
/// read as typed (`/ff` → `/resign`); an alias that names itself fires
/// its other rows, never itself again (`processing`); a line that is no
/// alias goes on unchanged. Fails when the expansion is skipped.
#[test]
fn an_alias_becomes_its_lines() {
    use eden_client::chat::ChatTab;
    use eden_client::qol::lists::ListId;
    use eden_ui::game::chat::SentLine;
    let mut ui = WorldUi::default();
    let line = |t: &str| SentLine {
        tab: ChatTab::All,
        typed: u(t),
        name: Vec::new(),
    };
    let typed = |lines: Vec<SentLine>| -> Vec<String> {
        lines
            .iter()
            .map(|l| String::from_utf16_lossy(&l.typed))
            .collect()
    };
    assert_eq!(typed(ui.qol_alias_lines(vec![line("/ff")])), ["/resign"]);
    assert_eq!(typed(ui.qol_alias_lines(vec![line("hi")])), ["hi"]);
    ui.options.set_list(
        ListId::CommandAliases,
        list_rows(&[&["loop", "/loop"], &["loop", "#hi"]]),
    );
    assert_eq!(
        typed(ui.qol_alias_lines(vec![line("/loop")])),
        ["#hi", "#hi"]
    );
    assert_eq!(
        typed(ui.qol_alias_lines(vec![line("/ff")])),
        ["/ff"],
        "gone"
    );
}

/// `/transmo add` with no target and with a player
/// target adds nothing and says why; with an NPC target its row (the
/// session's class record, `npc_<id>` without a name) goes to the
/// Options list and one line says so, decoded "Transmo entry '`npc_504`'
/// added". Fails when the record is not read (zeros).
#[test]
fn transmo_add_puts_the_target_in_the_list() {
    use eden_client::qol::lists::ListId;
    use eden_client::qol::transmo::ClassRecord;
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::stepped_resources();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.options.set_list(ListId::Transmo, Vec::new());
    let before = ui.options.lists().get(ListId::Transmo).len();
    let record = ClassRecord {
        model_file_id: 16689,
        model_file_data: 0,
        flags: 98820,
    };
    let npc = eden_client::agent_model::class_override::NPC_CLASS_TAG | 0x1f8;
    let known = |m: u32| (m == npc).then_some(record);
    let queued = ui.chat.queued();
    assert!(ui.qol_transmo_command(&u("/transmo add")));
    assert_eq!(ui.chat.queued(), queued + 1, "No target selected");
    std::rc::Rc::make_mut(&mut ui.name_context.identities).insert(8, teamless(0x3000_0005));
    ui.selected = Some(8);
    assert!(ui.qol_transmo_command(&u("/transmo add")));
    assert_eq!(ui.chat.queued(), queued + 2, "Target must be an NPC");
    ui.qol_transmo_add_frame(&mut tree, &mut res, &mut service, &known);
    assert_eq!(ui.options.lists().get(ListId::Transmo).len(), before);
    std::rc::Rc::make_mut(&mut ui.name_context.identities).insert(9, teamless(npc));
    ui.selected = Some(9);
    assert!(ui.qol_transmo_command(&u("/transmo add")));
    ui.qol_transmo_add_frame(&mut tree, &mut res, &mut service, &known);
    let rows = ui.options.lists().get(ListId::Transmo).to_vec();
    assert_eq!(rows.len(), before + 1);
    assert_eq!(
        rows[before],
        ["npc_504", "504", "100", "16689", "0", "98820"]
    );
    assert_eq!(ui.chat.queued(), queued + 3, "added");
    assert_eq!(
        super::transmo::transmo_added_line(eden_client::ui_strings::Language::ENGLISH, "npc_504"),
        "Transmo entry 'npc_504' added"
    );
}

/// A target whose name fails to decode is still added (with no name), and
/// a second add before the first's name lands hands the first's handle
/// back. Fails if a failed name counts as pending: the add waits for ever.
#[test]
fn a_transmo_add_whose_name_fails_still_adds() {
    use eden_client::qol::lists::ListId;
    use eden_client::qol::transmo::ClassRecord;
    use eden_client::ui_strings::{Landed, StringError, StringKey};
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::stepped_resources();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.options.set_list(ListId::Transmo, Vec::new());
    let record = ClassRecord {
        model_file_id: 16689,
        model_file_data: 0,
        flags: 98820,
    };
    let npc = eden_client::agent_model::class_override::NPC_CLASS_TAG | 0x1f8;
    let known = |m: u32| (m == npc).then_some(record);
    std::rc::Rc::make_mut(&mut ui.name_context.identities).insert(9, teamless(npc));
    let name = eden_client::agent_text::names::literal_name("Npc").expect("a name");
    std::sync::Arc::make_mut(&mut ui.name_context.names).insert(9, name);
    ui.selected = Some(9);
    assert!(ui.qol_transmo_command(&u("/transmo add")));
    ui.qol_transmo_add_frame(&mut tree, &mut res, &mut service, &known);
    let handle = ui
        .hud
        .qol
        .transmo_add
        .as_ref()
        .and_then(|a| a.name.flatten())
        .expect("its name asked for");
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: StringKey::Wire(handle),
        epoch,
        result: Err(StringError::Malformed),
    });
    ui.qol_transmo_add_frame(&mut tree, &mut res, &mut service, &known);
    assert!(ui.hud.qol.transmo_add.is_none(), "not waiting for ever");
    assert_eq!(ui.options.lists().get(ListId::Transmo).len(), 1);
}

/// `/transmo <name>` reads the Options transmo list.
/// Fails when the built-in list is read.
#[test]
fn transmo_reads_the_list() {
    use eden_client::qol::lists::ListId;
    let mut ui = WorldUi::default();
    ui.options.set_list(
        ListId::Transmo,
        list_rows(&[&["mymoa", "504", "100", "16689", "0", "98820"]]),
    );
    assert!(ui.qol_transmo_command(&u("/transmoagent 9 ymo")));
    let orders = ui.take_transmo_orders();
    assert_eq!(orders.len(), 1);
    assert_eq!((orders[0].agent, orders[0].class), (9, 504));
    assert!(ui.qol_transmo_command(&u("/transmoagent 9 charr")));
    assert!(ui.take_transmo_orders().is_empty(), "not in the list");
}

/// The Health widget's percent takes the first
/// matching threshold's colour (model 4242, under 60 %), the header and
/// points keep theirs; above the percent, or another model, the text
/// colour. Fails when the colour is never handed to the line.
#[test]
fn the_health_percent_takes_the_thresholds_colour() {
    use eden_client::qol::lists::ListId;
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = world(&mut tree, MissionMap::Explorable);
    std::rc::Rc::make_mut(&mut ui.name_context.identities).insert(
        9,
        teamless(eden_client::qol::special_npcs::NPC_TAG | 0x1092),
    );
    on(&mut ui, EdenPref::HealthWidget, true);
    ui.options.set_list(
        ListId::HealthThresholds,
        list_rows(&[&["1", "x", "4242", "0", "0", "60", "#FF0000FF"]]),
    );
    let colours = |ui: &WorldUi, tree: &mut Tree| -> Vec<Option<[u8; 4]>> {
        let w = ui.hud.qol.health.as_ref().expect("open");
        (0..3).map(|i| w.colour(tree, i)).collect()
    };
    let white = Some([0xff; 4]);
    ui.qol_frame(&mut tree, &service, None, Some((9, 0.5, 480)));
    assert_eq!(
        colours(&ui, &mut tree),
        [white, Some([0xff, 0, 0, 0xff]), white]
    );
    ui.qol_frame(&mut tree, &service, None, Some((9, 0.7, 480)));
    assert_eq!(colours(&ui, &mut tree)[1], white);
}

/// A breakout button's "Breakout position"
/// prefs follow where it stands; an Options edit of them moves the button
/// there; with "Lock breakout button position" on (per element) an edit is
/// undone and the button stays. Fails without `sync_breakout_places`.
#[test]
fn a_breakout_button_follows_its_position_and_lock() {
    use eden_client::options::breakout;
    let mut tree = tree();
    let service = StringService::unavailable();
    let mut ui = WorldUi::default();
    on(&mut ui, EdenPref::BreakoutClock, true);
    ui.qol_frame(&mut tree, &service, None, None);
    let slot = breakout::slot_of(EdenPref::BreakoutClock).expect("a slot");
    let pos = |ui: &WorldUi| {
        [breakout::X, breakout::Y].map(|f| ui.options.pref(PrefId::Breakout(slot, f)))
    };
    let frame = ui
        .hud
        .qol
        .main_window
        .placed_frame(EdenPref::BreakoutClock)
        .expect("placed");
    let at = |tree: &Tree| tree.rect(frame).expect("the button");
    let start = at(&tree);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "screen px"
    )]
    let px = |v: f32| v.round() as u32;
    assert_eq!(pos(&ui), [px(start.x), px(start.y)], "the prefs follow it");
    // An Options edit moves it.
    ui.set_option_pref(PrefId::Breakout(slot, breakout::X), 100);
    ui.set_option_pref(PrefId::Breakout(slot, breakout::Y), 60);
    ui.qol_frame(&mut tree, &service, None, None);
    assert_eq!([at(&tree).x, at(&tree).y], [100.0, 60.0]);
    // Locked: an edit is undone, the button stays.
    ui.set_option_pref(PrefId::Breakout(slot, breakout::LOCK), 1);
    ui.set_option_pref(PrefId::Breakout(slot, breakout::X), 300);
    ui.qol_frame(&mut tree, &service, None, None);
    assert_eq!([at(&tree).x, at(&tree).y], [100.0, 60.0]);
    assert_eq!(pos(&ui), [100, 60]);
}

/// A widget's "Snap to Frame" row chosen in
/// Options writes its snap record with the offset from where it stands (it
/// does not jump), the widget then follows the frame, an edited "Snap
/// Offset" row moves it, "None" clears the record; the rows show the
/// record. Fails when `sync_snap_rows` does not write the record.
#[test]
fn a_widgets_snap_rows_drive_its_snap_record() {
    use eden_client::options::{PrefId, widget_snap as ws};
    use eden_ui::game::timer_widget::{TIMER_RECT, TimerWidget};
    use eden_ui::game::widget_place::WidgetBox;
    use eden_ui::game::{FrameSpec, Rect};
    let mut tree = tree();
    let mut host = super::QolHost::default();
    let mut timer = TimerWidget::new(TIMER_RECT, "TimerWidget");
    timer.set(&mut tree, &[("1:00".to_owned(), [0xff; 4])]);
    let body = timer.body_frame().expect("a body");
    let root = tree.root();
    let compass = tree.add(
        root,
        FrameSpec::new(Rect::new(900.0, 20.0, 200.0, 200.0), Box::new(WidgetBox)),
    );
    tree.set_identity(compass, None, Some("Compass"));
    let w = ws::widget_of(eden_client::options::EdenPref::BreakoutTimer).expect("listed");
    let mut prefs = std::collections::BTreeMap::<PrefId, u32>::new();
    let frame = |tree: &mut Tree,
                 host: &mut super::QolHost,
                 prefs: &mut std::collections::BTreeMap<PrefId, u32>| {
        host.place_widgets(tree, true);
        let snapshot = prefs.clone();
        host.layout.sync_snap_rows(
            tree,
            |p| snapshot.get(&p).copied().unwrap_or(ws::default(0)),
            |p, v| {
                prefs.insert(p, v);
            },
        );
    };
    frame(&mut tree, &mut host, &mut prefs);
    let k = tree.scale().px_per_unit;
    let at = |tree: &Tree| tree.rect(body).map(|r| [r.x, r.y]).expect("open");
    let start = at(&tree);
    prefs.insert(ws::pref(w, ws::FRAME), 1);
    frame(&mut tree, &mut host, &mut prefs);
    frame(&mut tree, &mut host, &mut prefs);
    assert_eq!(at(&tree), start, "chosen: stays where it was");
    let off = |prefs: &std::collections::BTreeMap<PrefId, u32>, f| {
        ws::offset_of(prefs.get(&ws::pref(w, f)).copied().unwrap_or(ws::BIAS))
    };
    #[allow(clippy::cast_possible_truncation, reason = "px")]
    let want = [
        ((start[0] - 900.0) * k).round() as i32,
        ((start[1] - 20.0) * k).round() as i32,
    ];
    assert_eq!(
        [off(&prefs, ws::X), off(&prefs, ws::Y)],
        want,
        "the rows show the record"
    );
    // Moved right: the widget stays on the screen, which cuts every window.
    tree.set_rect(compass, Rect::new(950.0, 40.0, 200.0, 200.0));
    frame(&mut tree, &mut host, &mut prefs);
    assert_eq!(
        at(&tree),
        [start[0] + 50.0, start[1] + 20.0],
        "follows the frame"
    );
    prefs.insert(ws::pref(w, ws::X), ws::stored_of(want[0] + 30));
    frame(&mut tree, &mut host, &mut prefs);
    frame(&mut tree, &mut host, &mut prefs);
    let moved = at(&tree)[0] - (start[0] + 50.0);
    assert!(
        (moved - 30.0 / k).abs() < 0.01,
        "an edited offset moves it: {moved}"
    );
    prefs.insert(ws::pref(w, ws::FRAME), 0);
    frame(&mut tree, &mut host, &mut prefs);
    assert_eq!(host.layout.get("TimerWidgetSnap"), Some([0; 4]), "cleared");
    tree.set_rect(compass, Rect::new(800.0, 40.0, 200.0, 200.0));
    let here = at(&tree);
    frame(&mut tree, &mut host, &mut prefs);
    assert_eq!(at(&tree), here, "no longer follows");
}

/// A widget's own "Lock Position" / "Lock Size" (`ToolboxWidget.h` 7: both
/// on) and its "Position" / "Size" rows: the rows show where it stands;
/// "Lock Position" off frees its move handle (no size grip) with "Unlock
/// Move All" off; a Position edit moves it and the move is saved as a
/// drag's; the lock is kept in the layout file's lock record.
///
/// **Fails if** the rows do not move the widget, or the per-widget lock
/// is ignored (only "Unlock Move All" frees it).
#[test]
fn a_widgets_place_rows_and_locks_drive_it() {
    use eden_client::options::{PrefId, widget_snap as ws};
    use eden_ui::game::timer_widget::{TIMER_RECT, TimerWidget};
    let mut tree = tree();
    let mut host = super::QolHost::default();
    let mut timer = TimerWidget::new(TIMER_RECT, "TimerWidget");
    timer.set(&mut tree, &[("1:00".to_owned(), [0xff; 4])]);
    let body = timer.body_frame().expect("a body");
    let w = ws::widget_of(eden_client::options::EdenPref::BreakoutTimer).expect("listed");
    let mut prefs = std::collections::BTreeMap::<PrefId, u32>::new();
    let frame = |tree: &mut Tree,
                 host: &mut super::QolHost,
                 prefs: &mut std::collections::BTreeMap<PrefId, u32>| {
        host.place_widgets(tree, false);
        let snapshot = prefs.clone();
        host.layout.sync_layout_rows(
            tree,
            |p| {
                let PrefId::WidgetSnap(_, f) = p else {
                    return 0;
                };
                snapshot.get(&p).copied().unwrap_or(ws::default(f))
            },
            |p, v| {
                prefs.insert(p, v);
            },
        );
    };
    frame(&mut tree, &mut host, &mut prefs);
    let k = tree.scale().px_per_unit;
    let r = tree.rect(body).expect("open");
    let row =
        |prefs: &std::collections::BTreeMap<PrefId, u32>, f| prefs.get(&ws::pref(w, f)).copied();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "px"
    )]
    let px = |v: f32| (v * k).round() as u32;
    assert_eq!(
        row(&prefs, ws::POS_X),
        Some(px(r.x)),
        "the rows show its place"
    );
    assert_eq!(row(&prefs, ws::LOCK_MOVE), None, "locked: the default kept");
    assert!(tree.nonclient(body).is_none(), "no handles while locked");
    // Its own lock off: a move handle, no size grip.
    prefs.insert(ws::pref(w, ws::LOCK_MOVE), 0);
    frame(&mut tree, &mut host, &mut prefs);
    frame(&mut tree, &mut host, &mut prefs);
    let nc = tree.nonclient(body).expect("a move handle");
    assert_eq!(nc.resizable(), [false; 2], "Lock Size still on");
    assert_eq!(host.layout.get("TimerWidgetLock"), Some([0, 1, 0, 0]));
    // A Position edit moves it, and it is saved.
    prefs.insert(ws::pref(w, ws::POS_X), 200);
    prefs.insert(ws::pref(w, ws::POS_Y), 150);
    frame(&mut tree, &mut host, &mut prefs);
    frame(&mut tree, &mut host, &mut prefs);
    let r = tree.rect(body).expect("open");
    assert_eq!([px(r.x), px(r.y)], [200, 150]);
    let saved = host.layout.get("TimerWidget").expect("saved");
    assert_eq!([saved[0], saved[1]], [200, 150]);
}
