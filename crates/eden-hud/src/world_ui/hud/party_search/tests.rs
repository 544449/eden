use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::party_search::Here;
use eden_client::ui_strings::StringService;
use eden_link::game::{ItemMessage, MiscMessage};
use eden_network::game::typed::{EncodedText, SearchParty};
use eden_ui::game::Notify;

use crate::world_ui::WorldUi;
use crate::world_ui::test_support::stepped_1280x800 as tree;

/// A `478` listing: invented leader and text (no player's).
fn add(id: u16, leader: &str, mode: u8) -> ItemMessage {
    let u = |s: &str| EncodedText(s.encode_utf16().collect());
    ItemMessage::PartySearch(MiscMessage::SearchParty(SearchParty {
        id,
        district: 1,
        language: 3,
        party_size: 2,
        hero_count: 0,
        mode,
        hard_mode: 0,
        message: u("text"),
        leader: u(leader),
        professions: [1, 0],
        level: 20,
        timestamp: 0,
    }))
}

const HERE: Here = Here {
    region: 2,
    language: 3,
    district: 1,
    max_party_size: 0,
};

/// Hidden by default; shown by its switch with one row per listing
/// whose type is shown (Trade not); the Trade check box adds it; a leader
/// click opens a whisper and sends nothing; the close box turns the switch
/// off.
///
/// Fails when the leader click's whisper is not kept (`on_notify`).
#[test]
fn rows_follow_the_listings_and_a_click_sends_nothing() {
    let mut tree = tree();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.hud.pump(
        &mut tree,
        &[add(1, "Leader One", 1), add(2, "Leader Two", 3)],
    );
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    assert!(ui.hud.party_search.window.is_none(), "hidden by default");
    ui.set_option_pref(PrefId::Eden(EdenPref::PartySearchWindow), 1);
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    let shown = |ui: &WorldUi| ui.hud.party_search.window.as_ref().expect("open").0.shown();
    assert_eq!(shown(&ui), 1, "Trade hidden");
    let (w, _) = ui.hud.party_search.window.as_ref().unwrap();
    let trade = w.check(3).unwrap();
    let leader = w.leader_button(0).unwrap();
    assert!(ui.hud.party_search.on_notify(Notify::CheckedOn(trade)));
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    assert_eq!(shown(&ui), 2);
    assert!(ui.hud.party_search.on_notify(Notify::Activated(leader)));
    assert_eq!(ui.hud.party_search.whispers.len(), 1, "kept for the frame");
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    assert_eq!(ui.hud.party_search.whispers, Vec::<Vec<u16>>::new());
    let footer = ui.hud.party_search.window.as_ref().unwrap().0.footer;
    assert!(ui.hud.party_search.on_notify(Notify::Activated(footer)));
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    assert_eq!(ui.web.take_link_urls(), ["https://lfg.gwtoolbox.com"]);
    assert!(ui.take_requests().is_empty(), "nothing sent");
    ui.hud.pump(
        &mut tree,
        &[ItemMessage::PartySearch(MiscMessage::SearchPartyRemove {
            id: 1,
        })],
    );
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    assert_eq!(shown(&ui), 1);
}

/// `476`, `477` and `479` reach the store by id and leave the GWToolbox
/// window's rows alone; a new instance empties the store.
#[test]
fn own_search_and_invitations_reach_the_listing_store() {
    use eden_client::party_listings::{Invitation, PartyListings};
    let mut host = super::PartySearchHost::default();
    host.pump(&add(1, "Leader One", 0));
    host.pump(&add(2, "Leader Two", 1));
    host.dirty = false;
    let invite = |added| {
        ItemMessage::PartySearch(MiscMessage::SearchInvitation {
            from: 1,
            to: 2,
            added,
        })
    };
    host.pump(&ItemMessage::PartySearch(MiscMessage::SearchPartyClient {
        id: 1,
    }));
    host.pump(&invite(true));
    assert_eq!(host.listings.own(), Some(1));
    assert_eq!(host.listings.invitation(2), Invitation::Sent);
    assert_eq!(host.listings.get(2).map(|l| l.level), Some(20));
    host.pump(&invite(false));
    assert_eq!(host.listings.invitation(2), Invitation::None);
    assert!(!host.dirty, "the GWToolbox rows are not built again");
    host.reset();
    assert_eq!(host.listings, PartyListings::default());
}

/// The party table's party, led by the mock
/// player named by the player table, is a Local row with its heroes counted;
/// a `176` party size reaches the host; a new instance clears both.
/// Fails when `party_search_local` leaves out the party table's parties, or
/// when the `176` arm is dropped.
#[test]
fn local_parties_and_party_sizes_make_local_rows() {
    use eden_client::session::flow::mock::{MOCK_HEROES, MOCK_PLAYER_ID};
    use eden_link::game::CharacterMisc;
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::stepped_resources();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.pump_party(eden_feeds::party_feed::mock_party(7), None, &mut tree);
    let slot = u16::try_from(MOCK_PLAYER_ID).unwrap();
    let name: Vec<u16> = "Me Example".encode_utf16().collect();
    ui.qol_hide_names(
        &[eden_feeds::chat_feed::ChatFeedItem::Player {
            slot,
            name: name.clone(),
        }],
        &mut res,
        &mut service,
    );
    ui.hud.pump(
        &mut tree,
        &[ItemMessage::Service(CharacterMisc::PartyInfo {
            party: slot,
            value: 4,
        })],
    );
    assert_eq!(ui.hud.party_search.sizes.get(&slot), Some(&4));
    ui.set_option_pref(PrefId::Eden(EdenPref::PartySearchWindow), 1);
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    let rows = &ui.hud.party_search.rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].leader, name);
    assert_eq!(
        rows[0].size,
        format!("{}/0", 1 + MOCK_HEROES.len()),
        "the party table's party wins over its leader's 176"
    );
    ui.hud.party_search.reset();
    assert!(ui.hud.party_search.sizes.is_empty());
}

/// Another party of the outpost, streamed by the
/// party protocol (`466`/`459`/`450`/`467` for a party id that is not the
/// player's: the party table's membership end adopts a party it
/// did not hold, as `PartyTable::apply`), is a Local row of its leader (the
/// first player) with its players and heroes; a later `459` grows it.
/// Fails when `local_parties` is limited to the player's own party.
#[test]
fn another_partys_roster_is_a_local_row() {
    use eden_link::game::{PartyEvent, PartyMessage};

    use eden_feeds::party_feed::PartyFeedItem;
    const OTHER: u16 = 9;
    const LEADER: u16 = 5;
    const MEMBER: u16 = 6;
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::stepped_resources();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.pump_party(eden_feeds::party_feed::mock_party(7), None, &mut tree);
    let name: Vec<u16> = "Other Leader".encode_utf16().collect();
    ui.qol_hide_names(
        &[eden_feeds::chat_feed::ChatFeedItem::Player {
            slot: LEADER,
            name: name.clone(),
        }],
        &mut res,
        &mut service,
    );
    let event = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    let hero = |agent| {
        event(PartyMessage::HeroAdd {
            party: OTHER,
            owner: LEADER,
            agent,
            hero: 1,
            level: 20,
        })
    };
    let add = |player| {
        event(PartyMessage::MemberAdd {
            party: OTHER,
            player,
            flags: 0,
        })
    };
    ui.pump_party(
        vec![
            event(PartyMessage::MembershipBegin { party: OTHER }),
            add(LEADER),
            hero(40),
            hero(41),
            event(PartyMessage::MembershipEnd { party: OTHER }),
        ],
        None,
        &mut tree,
    );
    ui.set_option_pref(PrefId::Eden(EdenPref::PartySearchWindow), 1);
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    let rows = &ui.hud.party_search.rows;
    assert_eq!(rows.len(), 1, "the unnamed own party has no row");
    assert_eq!(rows[0].leader, name);
    assert_eq!(rows[0].size, "3/0", "one player and two heroes");
    ui.pump_party(vec![add(MEMBER)], None, &mut tree);
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    assert_eq!(ui.hud.party_search.rows[0].size, "4/0");
}

/// Every shown listing is a row, past the view's
/// twelve too (the window's view scrolls them).
/// Fails when the rows are truncated to `ROWS`.
#[test]
fn every_listing_is_a_row_past_twelve() {
    let mut tree = tree();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    let names: Vec<String> = (0..20).map(|i| format!("Leader {i:02}")).collect();
    let listings: Vec<ItemMessage> = names
        .iter()
        .zip(1u16..)
        .map(|(n, id)| add(id, n, 1))
        .collect();
    ui.hud.pump(&mut tree, &listings);
    ui.set_option_pref(PrefId::Eden(EdenPref::PartySearchWindow), 1);
    ui.party_search_frame(&mut tree, &mut service, Some(HERE));
    assert_eq!(ui.hud.party_search.rows.len(), 20);
    let (w, _) = ui.hud.party_search.window.as_ref().expect("open");
    assert_eq!(w.shown(), 20);
}

/// An invitation to the player's party is one chat line with the leader's
/// name, window open or not; one's own, one taken back and one for another
/// party write none. **Fails if** the line is missing, twice there, or names
/// another leader.
#[test]
fn a_received_invitation_writes_one_chat_line() {
    use eden_client::guild_window::{Arg, coded, strip_final};
    let mut tree = tree();
    let mut ui = WorldUi::default();
    let invitation = |from, to, added| {
        ItemMessage::PartySearch(MiscMessage::SearchInvitation { from, to, added })
    };
    let own = ItemMessage::PartySearch(MiscMessage::SearchPartyClient { id: 1 });
    let rows = [add(1, "Own", 1), add(2, "Leader Two", 1), add(3, "C", 1)];
    ui.hud.pump(&mut tree, &rows);
    ui.hud.pump(&mut tree, &[own, invitation(1, 3, true)]);
    ui.hud.pump(&mut tree, &[invitation(2, 3, true)]);
    assert_eq!(ui.hud.notes.len(), 0);
    ui.hud.pump(&mut tree, &[invitation(2, 1, true)]);
    ui.hud.pump(&mut tree, &[invitation(2, 1, false)]);
    let name: Vec<u16> = "Leader Two".encode_utf16().collect();
    let line = coded(0xe1c1, &[(7, Arg::Literal(&name))]).expect("a line");
    assert_eq!(ui.hud.notes, [strip_final(&line).to_vec()]);
    assert!(ui.take_requests().is_empty(), "nothing sent");
}
