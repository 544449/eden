#![allow(clippy::expect_used, reason = "test fixtures")]

use std::time::{Duration, Instant};

use eden_client::friends::{FriendTable, category, status};
use eden_client::options::{EdenPref, PrefId};
use eden_client::session::flow::PartyCommand;
use eden_client::session::flow::mock::{MOCK_PARTY, MOCK_PLAYER_ID};
use eden_link::game::{InvitationEvent, PartyEvent, PartyMessage};
use eden_ui::game::Tree;

use eden_feeds::chat_feed::ChatFeedItem;
use eden_feeds::party_feed::PartyFeedItem;

use crate::world_ui::WorldUi;
use eden_feeds::party_feed::mock_party;

use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_feeds::world_request::WorldRequest;

/// The inviting party (invented), its one player and that player's agent.
const THEIR_PARTY: u16 = 9;
const INVITER: u16 = 41;
const INVITER_AGENT: u32 = 410;
/// The mock player's agent.
const MY_AGENT: u32 = 7;

fn inviter_name() -> Vec<u16> {
    "Invited By".encode_utf16().collect()
}

fn event(m: PartyMessage) -> PartyFeedItem {
    PartyFeedItem::Event(PartyEvent::Message(m))
}

/// The mock party (me + 7 heroes, leading, in an outpost), a one-player
/// party, and the inviter's name in the player rows.
fn world(tree: &mut Tree) -> WorldUi {
    let mut ui = WorldUi::default();
    let mut items = mock_party(MY_AGENT);
    items.extend([
        PartyFeedItem::PlayerAgent {
            player: u32::from(INVITER),
            agent: INVITER_AGENT,
        },
        event(PartyMessage::MembershipBegin { party: THEIR_PARTY }),
        event(PartyMessage::MemberAdd {
            party: THEIR_PARTY,
            player: INVITER,
            flags: 0,
        }),
        event(PartyMessage::MembershipEnd { party: THEIR_PARTY }),
    ]);
    ui.pump_party(items, None, tree);
    ui.chat.push([ChatFeedItem::Player {
        slot: INVITER,
        name: inviter_name(),
    }]);
    ui.qol_friends(&FriendTable::new(), &[]);
    ui
}

fn invite(ui: &mut WorldUi, tree: &mut Tree) {
    ui.pump_party(
        vec![event(PartyMessage::Invitation {
            party: THEIR_PARTY,
            event: InvitationEvent::Received,
        })],
        None,
        tree,
    );
}

fn tick(ui: &mut WorldUi, tree: &mut Tree) {
    ui.pump_party(
        vec![event(PartyMessage::MemberSignal {
            party: MOCK_PARTY,
            player: u16::try_from(MOCK_PLAYER_ID).expect("u16"),
            signalled: 1,
        })],
        None,
        tree,
    );
}

fn accepted(ui: &mut WorldUi) -> bool {
    ui.party_host
        .take_commands()
        .contains(&PartyCommand::InviteAccept(THEIR_PARTY))
}

fn on(ui: &mut WorldUi, pref: EdenPref) {
    ui.set_option_pref(PrefId::Eden(pref), 1);
}

const NO_GUILD: &dyn Fn(u32) -> (bool, bool) = &|_| (false, false);

/// Auto-accept off (the defaults): an invitation from a friend, a guildmate and an
/// ally, while ticked, is never answered. Fails when the `any()` gate and
/// `accepts_invitation` are forced true.
#[test]
fn nothing_is_accepted_while_the_switches_are_off() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    tick(&mut ui, &mut tree);
    let mut friends = FriendTable::new();
    friends.add(
        category::FRIEND,
        status::ONLINE,
        [0; 16],
        &[0x46],
        &inviter_name(),
    );
    invite(&mut ui, &mut tree);
    ui.qol_social_with(&friends, &|_| (true, true), Instant::now());
    assert!(ui.party_host.take_commands().is_empty(), "nothing sent");
}

/// GWToolbox's rule end to end: my party (8) is bigger than theirs (1), so
/// with join requests on it accepts once I am ticked; each arrival is looked
/// at once.
#[test]
fn a_join_request_is_accepted_once_ticked() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    on(&mut ui, EdenPref::AutoAcceptJoinRequests);
    invite(&mut ui, &mut tree);
    ui.qol_social_with(&FriendTable::new(), NO_GUILD, Instant::now());
    assert!(!accepted(&mut ui), "not ticked");
    tick(&mut ui, &mut tree);
    ui.qol_social_with(&FriendTable::new(), NO_GUILD, Instant::now());
    assert!(!accepted(&mut ui), "the arrival was looked at already");
    invite(&mut ui, &mut tree);
    ui.qol_social_with(&FriendTable::new(), NO_GUILD, Instant::now());
    assert!(accepted(&mut ui));
    // An invitation (theirs at least as big) is the other switch's.
    let mut ui = world(&mut tree);
    on(&mut ui, EdenPref::AutoAcceptInvites);
    tick(&mut ui, &mut tree);
    invite(&mut ui, &mut tree);
    ui.qol_social_with(&FriendTable::new(), NO_GUILD, Instant::now());
    assert!(!accepted(&mut ui));
}

/// The configured groups: a friend's (by the inviter's character name), a
/// guildmate's and an ally's (by the inviter's agent) party is accepted
/// unticked. Fails when the friend fact is forced false or the agent is not
/// passed to `guild_of`.
#[test]
fn friends_guildmates_and_allies_are_accepted_unticked() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    on(&mut ui, EdenPref::AutoAcceptFriends);
    let mut friends = FriendTable::new();
    friends.add(
        category::FRIEND,
        status::ONLINE,
        [0; 16],
        &[0x46],
        &inviter_name(),
    );
    invite(&mut ui, &mut tree);
    ui.qol_social_with(&friends, NO_GUILD, Instant::now());
    assert!(accepted(&mut ui), "a friend");
    let mut ignored = FriendTable::new();
    ignored.add(
        category::IGNORE,
        status::ONLINE,
        [0; 16],
        &[0x46],
        &inviter_name(),
    );
    invite(&mut ui, &mut tree);
    ui.qol_social_with(&ignored, NO_GUILD, Instant::now());
    assert!(!accepted(&mut ui), "an ignored player is no friend");
    for (pref, relation) in [
        (EdenPref::AutoAcceptGuild, (true, false)),
        (EdenPref::AutoAcceptAlliance, (false, true)),
    ] {
        let mut ui = world(&mut tree);
        on(&mut ui, pref);
        invite(&mut ui, &mut tree);
        let of = move |agent: u32| {
            if agent == INVITER_AGENT {
                relation
            } else {
                (false, false)
            }
        };
        ui.qol_social_with(&FriendTable::new(), &of, Instant::now());
        assert!(accepted(&mut ui), "{pref:?}");
    }
}

fn statuses(ui: &mut WorldUi) -> Vec<u8> {
    ui.take_requests()
        .into_iter()
        .filter_map(|r| match r {
            WorldRequest::PlayerStatus(s) => Some(s),
            _ => None,
        })
        .collect()
}

/// Away / Online off (the defaults): a day idle and an input while Away set nothing.
/// Fails when the switch tests are dropped from `AwayClock`.
#[test]
fn no_status_is_sent_while_the_switches_are_off() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    let t0 = Instant::now();
    let mut online = FriendTable::new();
    online.set_player_status(status::ONLINE);
    ui.qol_social_with(&online, NO_GUILD, t0);
    ui.qol_social_with(&online, NO_GUILD, t0 + Duration::from_hours(24));
    let mut away = FriendTable::new();
    away.set_player_status(status::AWAY);
    ui.hud.social.input = Some(t0 + Duration::from_secs(86_401));
    ui.qol_social_with(&away, NO_GUILD, t0 + Duration::from_secs(86_401));
    assert!(statuses(&mut ui).is_empty(), "expected none");
}

/// Away / Online on: Away after the delay idle; an input while Away sets Online.
/// Fails when the request is not pushed.
#[test]
fn away_after_the_delay_and_online_on_input() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    on(&mut ui, EdenPref::AutoSetAway);
    on(&mut ui, EdenPref::AutoSetOnline);
    ui.set_option_pref(PrefId::Eden(EdenPref::AutoSetAwayDelay), 2);
    let t0 = Instant::now();
    let mut online = FriendTable::new();
    online.set_player_status(status::ONLINE);
    ui.qol_social_with(&online, NO_GUILD, t0);
    ui.qol_social_with(&online, NO_GUILD, t0 + Duration::from_secs(119));
    assert!(statuses(&mut ui).is_empty(), "not yet");
    ui.qol_social_with(&online, NO_GUILD, t0 + Duration::from_secs(121));
    assert_eq!(statuses(&mut ui), [status::AWAY]);
    let mut away = FriendTable::new();
    away.set_player_status(status::AWAY);
    let t1 = t0 + Duration::from_secs(130);
    let key = |pressed| egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    ui.qol_input_events(&[key(false)], t1);
    ui.qol_social_with(&away, NO_GUILD, t1);
    assert!(statuses(&mut ui).is_empty(), "a key release is no input");
    ui.qol_input_events(&[key(true)], t1);
    ui.qol_social_with(&away, NO_GUILD, t1);
    assert_eq!(statuses(&mut ui), [status::ONLINE]);
}

/// The switch reaches the party window (its click is the window's
/// test). Fails when `set_tick_toggle` is not called.
#[test]
fn the_tick_toggle_follows_its_switch() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.qol_social_with(&FriendTable::new(), NO_GUILD, Instant::now());
    assert!(!ui.party_host.tick_toggle());
    on(&mut ui, EdenPref::TickIsToggle);
    ui.qol_social_with(&FriendTable::new(), NO_GUILD, Instant::now());
    assert!(ui.party_host.tick_toggle());
}
