use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::options::{EdenPref, PrefId, value};
use eden_client::session::flow::PartyCommand;
use eden_client::session::flow::transport::ALL_HEROES;

use super::super::{WorldRequest, WorldUi};
use crate::world_ui::test_support::plain_1280x800 as tree;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The offline party (the controlled player, its heroes).
fn world() -> (WorldUi, u32) {
    let mut tree = tree();
    let mut ui = WorldUi::default();
    let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
    ui.party_host
        .pump(&mut tree, eden_feeds::party_feed::mock_party(player));
    (ui, player)
}

/// The requests a command left, as text.
fn sent(ui: &mut WorldUi) -> Vec<String> {
    ui.requests.drain(..).map(|r| format!("{r:?}")).collect()
}

/// A chat line or another command is not ours (the line goes on); the
/// local commands change their prefs and send nothing: `/volume` the
/// client's volume, `/show` `/hide` `/toggle` Eden's GWToolbox windows.
/// Catches a command swallowing a chat line, or a local command that sends.
#[test]
fn the_local_commands_change_prefs_and_send_nothing() {
    let (mut ui, _) = world();
    for line in ["hello", "/age", "/ticks"] {
        assert!(!ui.chat_command(&u(line)), "{line}");
    }
    assert!(ui.chat_command(&u("/volume music 40")));
    assert_eq!(ui.options.prefs().get(PrefId::Value(value::VOL_MUSIC)), 40);
    let pcons = PrefId::Eden(EdenPref::PconsWindow);
    assert!(ui.chat_command(&u("/show pcons")));
    assert_eq!(ui.options.prefs().get(pcons), 1);
    assert!(ui.chat_command(&u("/toggle Pcons")));
    assert_eq!(ui.options.prefs().get(pcons), 0, "flipped");
    assert!(ui.chat_command(&u("/hide all")));
    assert!(ui.chat_command(&u("/volume 999")), "the syntax line");
    assert!(
        ui.chat_command(&u("/dropbuff 1")),
        "unknown: the syntax line"
    );
    assert_eq!(sent(&mut ui), Vec::<String>::new());
}

/// The sending commands send the client's own `CtoS`, only when GWToolbox
/// would: `/tick` flips my signal, `/leave` in a party of more than one,
/// `/morale` at 100 the team line, `/call` only with a target (`35 {10}`),
/// `/afk` the status; `/hm` while locked and `/nm` in normal mode send
/// nothing. Catches a lost guard or a wrong order.
#[test]
fn the_sending_commands_send_their_own_ctos_under_gwtoolboxs_guards() {
    let (mut ui, player) = world();
    for line in ["/hm", "/nm", "/call"] {
        assert!(ui.chat_command(&u(line)));
    }
    assert_eq!(
        sent(&mut ui),
        Vec::<String>::new(),
        "locked, normal, no target"
    );
    ui.chat_command(&u("/tick"));
    assert_eq!(
        sent(&mut ui),
        [format!(
            "{:?}",
            WorldRequest::Party(PartyCommand::Signal(true))
        )]
    );
    ui.chat_command(&u("/leave"));
    assert_eq!(
        sent(&mut ui),
        [
            PartyCommand::Leave,
            PartyCommand::HeroDeactivate(ALL_HEROES)
        ]
        .map(|c| format!("{:?}", WorldRequest::Party(c))),
        "the party left, then every hero kicked, as the Leave button"
    );
    ui.chat_command(&u("/morale"));
    let morale = sent(&mut ui);
    assert!(
        matches!(morale.as_slice(), [m] if m.starts_with("Chat")),
        "{morale:?}"
    );
    ui.selected = Some(player + 7);
    ui.chat_command(&u("/call"));
    assert_eq!(
        sent(&mut ui),
        [format!(
            "{:?}",
            WorldRequest::Item(ItemOrder::Game(GameOrder::AlertSimple {
                alert: 0xA,
                agent: player + 7,
            }))
        )]
    );
    ui.chat_command(&u("/afk"));
    assert_eq!(
        sent(&mut ui),
        [format!(
            "{:?}",
            WorldRequest::PlayerStatus(eden_client::friends::status::AWAY)
        )]
    );
}

/// `/useskill` is answered here, never sent as a line;
/// `IsMapReady` gates it (no map yet, loading, observing: ignored), and in
/// an explorable area it sets the loop. Frames without the command send
/// nothing; a set loop with no bar in the scene stops at once and sends
/// nothing (`SkillToUse::Update`'s invalid skillbar). Fails on the command
/// taken while loading, or a frame casting without it.
#[test]
fn useskill_is_gated_by_the_map_and_sends_only_from_the_loop() {
    use eden_client::agent_text::filter::MissionMap;
    let (mut ui, _) = world();
    let mut tree = tree();
    for frame in 0..60 {
        ui.use_skill_frame(&mut tree);
        assert!(sent(&mut ui).is_empty(), "frame {frame}");
    }
    for map in [None, Some(MissionMap::Loading)] {
        ui.name_context.map = map;
        assert!(ui.chat_command(&u("/useskill 1")), "{map:?}: answered");
        assert_eq!(ui.use_skill.slot(), 0, "{map:?}: not ready");
    }
    ui.name_context.map = Some(MissionMap::Explorable);
    assert!(ui.chat_command(&u("/useskill 2")));
    assert_eq!(ui.use_skill.slot(), 2);
    assert!(sent(&mut ui).is_empty(), "the line is not sent");
    ui.use_skill_frame(&mut tree);
    assert_eq!(ui.use_skill.slot(), 0, "no bar: stopped");
    assert!(sent(&mut ui).is_empty(), "expected none");
}

/// `/pc` is ours and sends nothing to the game; without an item it prints the
/// syntax line; offline (no live driver) it asks nothing.
#[test]
fn pc_is_local_and_needs_the_live_session() {
    let (mut ui, _) = world();
    assert!(ui.chat_command(&u("/pc")), "the syntax line");
    assert!(ui.chat_command(&u("/pc ecto")));
    assert!(
        !ui.web_feeds.price_check("ecto"),
        "offline: no driver, nothing asked"
    );
    assert_eq!(sent(&mut ui), Vec::<String>::new());
}

/// `/cam` and `/camera` are local: `speed` and `distance` write their
/// Options rows (a bad number changes nothing), `unlock` / `lock` / `fog`
/// leave one order each for the map view, taken once; nothing is sent.
/// Catches `/camera` not routed, a row not written, or an order taken twice.
#[test]
fn cam_writes_its_rows_and_orders_the_map_view() {
    let (mut ui, _) = world();
    let speed = PrefId::Eden(EdenPref::FreeCamSpeed);
    let distance = PrefId::Eden(EdenPref::CameraMaxDistance);
    assert!(ui.chat_command(&u("/cam speed 2500")));
    assert_eq!(ui.options.prefs().get(speed), 2500);
    assert!(ui.chat_command(&u("/cam speed fast")), "the syntax lines");
    assert_eq!(ui.options.prefs().get(speed), 2500, "unchanged");
    assert!(ui.chat_command(&u("/camera distance 1500")));
    assert_eq!(ui.options.prefs().get(distance), 1500);
    assert!(ui.chat_command(&u("/cam distance default")));
    assert_eq!(ui.options.prefs().get(distance), 900);
    assert!(ui.chat_command(&u("/cam unlock")));
    assert!(ui.chat_command(&u("/cam fog off")));
    let orders = ui.take_cam_orders();
    assert_eq!(orders.free_camera, Some(true));
    assert_eq!(orders.fog, Some(false));
    assert_eq!(
        ui.take_cam_orders(),
        super::cam::CamOrders::default(),
        "taken once"
    );
    assert!(ui.chat_command(&u("/CAM lock")));
    assert_eq!(ui.take_cam_orders().free_camera, Some(false));
    assert_eq!(sent(&mut ui), Vec::<String>::new());
}

/// A saved file that did not read is one local line, once, and waits for
/// the language. Catches a line at every frame, or a name taken before it could
/// be said.
#[test]
fn a_held_file_is_one_local_line_once_the_language_is_known() {
    let mut ui = WorldUi::default();
    let files = std::sync::Mutex::new(eden_base::saved_file::HeldFiles::NONE);
    files
        .lock()
        .expect("lock")
        .add(std::path::Path::new("x/eden-hotkeys.txt"));
    let before = ui.chat.queued();
    ui.say_held_files(&files);
    assert_eq!(ui.chat.queued(), before, "no language yet");
    ui.dialog_shortcuts(eden_client::ui_strings::Language::ENGLISH);
    ui.say_held_files(&files);
    ui.say_held_files(&files);
    assert_eq!(ui.chat.queued(), before + 1);
    assert!(ui.take_requests().is_empty(), "nothing sent");
}

/// A real press on Leave, through the whole world interface: every hero is
/// asked to go, also after they were kicked and added again. Catches a window
/// or handler that takes the press before the party window.
#[test]
fn a_press_on_leave_goes_through_the_whole_interface() {
    use eden_feeds::party_feed::PartyFeedItem;

    use eden_client::agent_text::filter::MissionMap;
    use eden_client::session::flow::mock::{MOCK_PARTY, MOCK_PLAYER_AGENT, MOCK_PLAYER_ID};
    use eden_feeds::party_feed::mock_party;
    use eden_feeds::ui_content::Content;
    use eden_link::game::{PartyEvent, PartyMessage};
    use eden_ui::game::GameInput;
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::resources();
    let mut ui = WorldUi::default();
    ui.party_host
        .pump(&mut tree, mock_party(MOCK_PLAYER_AGENT.0));
    ui.party_host
        .set_instance_map(&mut tree, Some(MissionMap::Outpost));
    for round in ["fresh", "added again"] {
        let _ = ui.take_requests();
        let leave = ui.party_host.leave_button().expect("open");
        let rect = tree
            .scale()
            .to_device(tree.abs_rect(leave).expect("placed"));
        let pos = [rect.x + rect.w * 0.5, rect.y + rect.h * 0.5];
        for pressed in [true, false] {
            let notifies = tree.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            });
            for n in notifies {
                ui.on_notify(&mut tree, &mut res, n);
            }
        }
        assert_eq!(
            ui.take_requests(),
            [
                WorldRequest::Party(PartyCommand::Leave),
                WorldRequest::Party(PartyCommand::HeroDeactivate(ALL_HEROES)),
            ],
            "{round}"
        );
        let heroes: Vec<_> = ui.party_host.my_hero_records();
        assert!(!heroes.is_empty(), "{round}");
        let party = MOCK_PARTY;
        let owner = u16::try_from(MOCK_PLAYER_ID).unwrap();
        let event = |m| PartyFeedItem::Event(PartyEvent::Message(m));
        let gone = heroes.iter().map(|&(agent, _)| {
            event(PartyMessage::HeroRemove {
                party,
                owner,
                agent: u16::try_from(agent).unwrap(),
            })
        });
        ui.party_host.pump(&mut tree, gone.collect());
        assert!(ui.party_host.my_heroes().is_empty(), "{round}: kicked");
        let back = heroes.iter().map(|&(agent, hero)| {
            event(PartyMessage::HeroAdd {
                party,
                owner,
                agent: u16::try_from(agent).unwrap() + 100,
                hero: u8::try_from(hero).unwrap(),
                level: 20,
            })
        });
        ui.party_host.pump(&mut tree, back.collect());
    }
}
