//! The wiring on a world UI with no session (synthetic names only).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::QolPrefs;
use eden_client::ui_strings::StringService;

use crate::world_ui::WorldUi;
use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_feeds::chat_feed::ChatFeedItem;
use eden_ui::game::test_support::stepped_resources as res;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn on(ui: &mut WorldUi, pref: EdenPref, value: bool) {
    ui.set_option_pref(PrefId::Eden(pref), u32::from(value));
}

fn player(slot: u16, name: &str) -> ChatFeedItem {
    ChatFeedItem::Player {
        slot,
        name: u(name),
    }
}

/// Off by default, nobody is swapped; on with "Rename other
/// players", the other player is swapped and the controlled one is not;
/// a whisper to the swap goes to the real name; `/hideme` flips the
/// switch and is never sent.
#[test]
fn hiding_names_swaps_other_players_and_unswaps_whispers() {
    let mut tree = tree();
    let mut res = res();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    let me = 7;
    ui.pump_party(eden_feeds::party_feed::mock_party(me), None, &mut tree);
    let own_slot = ui
        .party_host
        .player_of(me)
        .and_then(|p| u16::try_from(p).ok())
        .expect("the mock player's slot");
    let other = own_slot.wrapping_add(1);
    let rows = [player(own_slot, "Me Example"), player(other, "Bo Example")];
    ui.qol_hide_names(&rows, &mut res, &mut service);
    assert!(ui.hud.obfuscator.hide.is_none(), "off by default");
    on(&mut ui, EdenPref::HideNames, true);
    on(&mut ui, EdenPref::HideNamesOthers, true);
    let epoch = service.epoch();
    ui.qol_hide_names(&[], &mut res, &mut service);
    assert_ne!(
        service.epoch(),
        epoch,
        "a switch change asks every string again"
    );
    let hide = ui.hud.obfuscator.hide.as_ref().expect("on");
    let rewrite = hide.rewrite();
    let coded = |name: &str| {
        let mut units = vec![0xaa9, 0x107];
        units.extend(u(name));
        units.extend([0x1, 0x0]);
        units
    };
    assert!(rewrite.apply(&coded("Bo Example")).is_some(), "swapped");
    assert_eq!(rewrite.apply(&coded("Me Example")), None, "own name kept");
    // The whisper goes to the real name.
    let swapped = rewrite.apply(&coded("Bo Example")).unwrap();
    let swap: Vec<u16> = swapped[2..swapped.len() - 2].to_vec();
    let mut line = vec![u16::from(b'"')];
    line.extend(&swap);
    line.extend(u(",hi"));
    let mut real = vec![u16::from(b'"')];
    real.extend(u("Bo Example,hi"));
    assert_eq!(ui.qol_whisper(line), real);
    // `/hideme` turns it off, without a send.
    assert!(ui.qol_command(&u("/hideme")));
    assert!(!QolPrefs::from_prefs(ui.options.prefs()).hide_names.enabled);
    ui.qol_hide_names(&[], &mut res, &mut service);
    assert!(ui.hud.obfuscator.hide.is_none());
    assert!(!ui.qol_command(&u("/hidemenot")));
}

/// In the world the account name (`48`)
/// keeps its name unless "Rename self" is on; then the account page's
/// literal is swapped. Fails when the account is not asked.
#[test]
fn the_account_name_is_swapped_only_with_rename_self() {
    let mut tree = tree();
    let mut res = res();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.pump_party(eden_feeds::party_feed::mock_party(7), None, &mut tree);
    ui.skills.set_account(Some(&u("Acct Example")), None);
    let coded = {
        let mut units = vec![0xea2b, 0x107];
        units.extend(u("Acct Example"));
        units.extend([0x1, 0x0]);
        units
    };
    on(&mut ui, EdenPref::HideNames, true);
    ui.qol_hide_names(&[], &mut res, &mut service);
    let rewrite = ui.hud.obfuscator.hide.as_ref().expect("on").rewrite();
    assert_eq!(rewrite.apply(&coded), None, "kept without rename_self");
    on(&mut ui, EdenPref::HideNamesSelf, true);
    ui.qol_hide_names(&[], &mut res, &mut service);
    let rewrite = ui.hud.obfuscator.hide.as_ref().expect("on").rewrite();
    assert!(rewrite.apply(&coded).is_some(), "swapped with rename_self");
}

/// With the Obfuscator on and "Rename friends to their alias" at
/// its default (on), a friend's character is swapped for the friend's
/// alias from the last friend table; the switch off, it is not (other
/// players are not renamed by default). Fails when the table is not read (no
/// friends handed to `Seen`).
#[test]
fn a_friends_character_shows_their_alias_while_names_are_hidden() {
    use eden_client::friends::{FriendEvent, FriendTable};
    let mut tree = tree();
    let mut res = res();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    let me = 7;
    ui.pump_party(eden_feeds::party_feed::mock_party(me), None, &mut tree);
    let own_slot = ui
        .party_host
        .player_of(me)
        .and_then(|p| u16::try_from(p).ok())
        .expect("the mock player's slot");
    let mut table = FriendTable::default();
    let guid = [9; 16];
    table.apply(&FriendEvent::Data {
        state: 1,
        guid,
        friend_name: u("Bob"),
    });
    table.apply(&FriendEvent::Notify {
        status: 1,
        guid,
        friend_name: u("Bob"),
        character_name: u("Bo Example"),
    });
    ui.hud.obfuscator.friends = Some(table);
    let rows = [
        player(own_slot, "Me Example"),
        player(own_slot.wrapping_add(1), "Bo Example"),
    ];
    on(&mut ui, EdenPref::HideNames, true);
    ui.qol_hide_names(&rows, &mut res, &mut service);
    let coded = |name: &str| {
        let mut units = vec![0xaa9, 0x107];
        units.extend(u(name));
        units.extend([0x1, 0x0]);
        units
    };
    let rewrite = ui.hud.obfuscator.hide.as_ref().expect("on").rewrite();
    assert_eq!(rewrite.apply(&coded("Bo Example")), Some(coded("Bob")));
    on(&mut ui, EdenPref::HideNamesFriends, false);
    ui.qol_hide_names(&[], &mut res, &mut service);
    let rewrite = ui.hud.obfuscator.hide.as_ref().expect("on").rewrite();
    assert_eq!(rewrite.apply(&coded("Bo Example")), None);
}

/// With "whispers from friends only" on, a stranger's whisper is dropped,
/// while a party member's (found by name in the player table) and an
/// active trade partner's listed as a trade contact still reach the chat.
#[test]
fn friends_only_whispers_pass_party_members_and_the_trade_partner() {
    use eden_client::friends::{FriendTable, category, whisper::IncomingWhisper};
    use eden_client::session::flow::mock::MOCK_PARTY;
    use eden_feeds::party_feed::PartyFeedItem;
    use eden_link::game::{ItemMessage, PartyEvent, PartyMessage, TradeMessage};

    let mut tree = tree();
    let mut res = res();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    let me = 7;
    let mut party = eden_feeds::party_feed::mock_party(me);
    let own_slot = 1_u16;
    let (member, partner, stranger) = (own_slot + 1, own_slot + 2, own_slot + 3);
    let end = party
        .iter()
        .position(|i| {
            matches!(
                i,
                PartyFeedItem::Event(PartyEvent::Message(PartyMessage::MembershipEnd { .. }))
            )
        })
        .expect("the mock party's end");
    party.insert(
        end,
        PartyFeedItem::Event(PartyEvent::Message(PartyMessage::MemberAdd {
            party: MOCK_PARTY,
            player: member,
            flags: 0,
        })),
    );
    ui.pump_party(party, None, &mut tree);
    let rows = [
        player(member, "Mo Example"),
        player(partner, "Tia Example"),
        player(stranger, "Zed Example"),
    ];
    ui.qol_hide_names(&rows, &mut res, &mut service);
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::Trade(TradeMessage::PartnerAccepted {
            player: u32::from(partner),
        })],
    );
    let mut table = FriendTable::new();
    table.add(category::TRADE, 0, [0; 16], &u("Tia Example"), &[]);
    ui.set_option_pref(
        PrefId::Flag(eden_client::options::flag::WHISPERS_FRIENDS_ONLY),
        1,
    );
    let whisper = |name: &str| IncomingWhisper {
        sender: u(name),
        text: u("hi"),
    };
    let queued = ui.chat.queued();
    ui.pump_whispers(vec![whisper("Zed Example")], &table);
    assert_eq!(ui.chat.queued(), queued, "a stranger's is dropped");
    ui.pump_whispers(vec![whisper("Mo Example")], &table);
    assert_eq!(ui.chat.queued(), queued + 1, "a party member's passes");
    ui.pump_whispers(vec![whisper("Tia Example")], &table);
    assert_eq!(ui.chat.queued(), queued + 2, "the trade partner's passes");
}

/// A double click on a sender's name in the chat selects that player's
/// agent, also while names are swapped (the swap names the real player);
/// an unknown name selects nothing. Nothing is sent.
#[test]
fn a_double_clicked_chat_name_selects_that_player() {
    use eden_base::world_types::TagAgent;
    use eden_world::agent_view::hud::Identity;

    use eden_base::world_types::TagView;
    use eden_client::agent_stats::AgentStats;
    const BO: u32 = 9;
    let mut tree = tree();
    let mut res = res();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    // The controlled player (agent 1): names are swapped only once it is
    // known, so its own name never is.
    ui.pump_party(eden_feeds::party_feed::mock_party(1), None, &mut tree);
    let own_slot = ui
        .party_host
        .player_of(1)
        .and_then(|p| u16::try_from(p).ok())
        .expect("the mock player's slot");
    let bo_slot = own_slot.wrapping_add(1);
    ui.qol_hide_names(&[player(bo_slot, "Bo Example")], &mut res, &mut service);
    ui.pump_party(
        vec![eden_feeds::party_feed::PartyFeedItem::PlayerAgent {
            player: u32::from(bo_slot),
            agent: BO,
        }],
        None,
        &mut tree,
    );
    let agent = |id, player| TagAgent {
        id,
        position: [0.0, 500.0, 0.0],
        height: 0.0,
        facing: [1.0, 0.0],
        hovered: false,
        selected: false,
        player,
        name: None,
        plate: None,
        kind: None,
        pickable: true,
    };
    let view = TagView {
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
        own: Some(1),
        agents: vec![agent(1, true), agent(BO, true)],
        table: Vec::new(),
    };
    let identity = |model_id| Identity {
        model_id,
        kind: eden_client::world::AgentKind::Living,
        team_token: 7,
        class_flags: 0,
        primary: 0,
    };
    let identities = [(1, identity(0x3000_0001)), (BO, identity(0x3000_0002))].into();
    ui.targeting
        .snapshot(Some(&view), &identities, &AgentStats::default(), Some(1));
    ui.chat_target_player(&mut tree, &u("Nobody Here"));
    assert!(ui.take_selections().is_empty(), "an unknown name");
    ui.chat_target_player(&mut tree, &u("Bo Example"));
    assert_eq!(ui.take_selections(), [BO]);
    // Swapped: the shown name is the swap.
    on(&mut ui, EdenPref::HideNames, true);
    on(&mut ui, EdenPref::HideNamesOthers, true);
    ui.qol_hide_names(&[player(bo_slot, "Bo Example")], &mut res, &mut service);
    let shown = ui
        .hud
        .obfuscator
        .hide
        .as_ref()
        .expect("on")
        .rewrite()
        .apply(&{
            let mut units = vec![0xaa9, 0x107];
            units.extend(u("Bo Example"));
            units.extend([0x1, 0x0]);
            units
        })
        .expect("swapped");
    let shown: Vec<u16> = shown.get(2..shown.len() - 2).expect("the name").to_vec();
    ui.chat_target_player(&mut tree, &shown);
    assert_eq!(ui.take_selections(), [BO], "the swap names the real player");
    assert!(ui.take_requests().is_empty(), "nothing sent");
}
