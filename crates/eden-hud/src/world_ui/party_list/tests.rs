//! The Party Search window's host, on invented listings.

use eden_client::agent_text::filter::{MissionMap, class_flag};
use eden_client::agent_text::names::naming_two;
use eden_client::game_order::{GameOrder, search_begin_for};
use eden_client::guild_window::seal;
use eden_client::inventory::ItemOrder;
use eden_client::options::{PrefId, flag};
use eden_client::party_listings::{MemberPress, PlayerPress, SEARCH_REFUSED};
use eden_client::qol::party_search::{Here, Listing, SearchUpdate};
use eden_client::session::flow::PartyCommand;
use eden_client::session::flow::mock::{MOCK_HEROES, MOCK_PARTY};
use eden_client::start_menu::{Item, Window};
use eden_client::ui_strings::{StringService, WireText};
use eden_client::world::AgentKind;
use eden_link::game::{ItemMessage, MapMessage, MiscMessage, PartyEvent, PartyMessage};
use eden_network::game::typed::{
    CharacterMisc, EncodedText, HENCHMAN_NAME_UNITS, HenchmanName, HeroData, SearchParty,
};
use eden_ui::game::party_list_window::{
    PAGE_HENCHMEN, PAGE_HEROES, PAGE_PLAYERS, PartyListNotify, SeekText, TOGGLE_ACTION,
};
use eden_ui::game::test_support::{resources, tree};
use eden_ui::game::{Notify, Tree};

use super::{
    HERO_PICK, description_text, hero_text, leader_text, open_page, shot_inputs, shot_listings,
    tag_text,
};
use crate::world_ui::WorldUi;
use eden_feeds::party_feed::PartyFeedItem;
use eden_feeds::party_feed::henchmen::HenchmanFact;
use eden_maps::maps_hud::MapsHud;
use eden_world::agent_view::hud::Identity;

use eden_base::world_types::NameContext;

use eden_feeds::world_request::WorldRequest;

/// A `478` listing of purpose `mode`.
fn add(id: u16, leader: &str, mode: u8) -> ItemMessage {
    let text = |s: &str| EncodedText(s.encode_utf16().collect());
    ItemMessage::PartySearch(MiscMessage::SearchParty(SearchParty {
        id,
        district: 1,
        language: 0,
        party_size: 1,
        hero_count: 0,
        mode,
        hard_mode: 0,
        message: text("text"),
        leader: text(leader),
        professions: [1, 0],
        level: 20,
        timestamp: u32::from(id),
    }))
}

fn outpost() -> WorldUi {
    let mut ui = WorldUi::default();
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Outpost),
        ..NameContext::default()
    });
    ui
}

fn frame(ui: &mut WorldUi, tree: &mut Tree) {
    let mut service = StringService::unavailable();
    ui.party_search_frame(tree, &mut service, Some(Here::default()));
    ui.party_list_frame(tree, &mut resources(), &mut service);
}

/// The key opens and shuts the window in an outpost only, and the first
/// listing of the first purpose shown is selected; a press selects another,
/// and one that goes leaves none. Nothing is sent. **Fails if** the key
/// opens it elsewhere, Hunting is picked before Mission, or a gone listing
/// stays selected.
#[test]
fn the_key_opens_it_with_the_first_listing_selected() {
    let mut tree = tree([1280, 960]);
    let mut elsewhere = WorldUi::default();
    assert!(!elsewhere.party_list_key(&mut tree, false));
    let mut ui = outpost();
    let rows = [add(1, "Leader One", 0), add(2, "Leader Two", 1)];
    ui.hud.pump(&mut tree, &rows);
    assert!(ui.key_action(&mut tree, TOGGLE_ACTION, false, false));
    frame(&mut ui, &mut tree);
    assert_eq!(ui.party_list.selected, Some(2));
    ui.party_list.selected = Some(1);
    ui.party_list.built = None;
    frame(&mut ui, &mut tree);
    assert_eq!(ui.party_list.selected, Some(1));
    let gone = MiscMessage::SearchPartyRemove { id: 1 };
    ui.hud.pump(&mut tree, &[ItemMessage::PartySearch(gone)]);
    frame(&mut ui, &mut tree);
    assert_eq!(ui.party_list.selected, None);
    assert!(ui.key_action(&mut tree, TOGGLE_ACTION, false, false));
    assert!(ui.party_list.window.is_none());
    frame(&mut ui, &mut tree);
    assert!(ui.party_list.texts.is_empty(), "its strings are released");
    assert!(ui.take_requests().is_empty(), "nothing sent");
}

/// The Start menu's item opens the window, and its close box shuts it.
/// **Fails if** the item does nothing.
#[test]
fn the_start_menu_item_opens_it() {
    let mut tree = tree([1280, 960]);
    let mut ui = outpost();
    let item = Item::all()
        .find(|i| i.window() == Window::PartySearch)
        .expect("the item");
    let mut res = resources();
    let context = ui.start_menu_context();
    ui.start_menu.frame(&mut tree, &mut res, context, false);
    ui.run_start_menu_item(&mut tree, &mut res, item);
    let window = ui.party_list.window.as_ref().expect("open").window;
    ui.on_notify_input(&mut tree, &mut res, Notify::CloseClicked(window));
    assert!(ui.party_list.window.is_none());
}

/// The page picked last is kept while it can be picked, else the next one
/// round. **Fails if** a page that cannot be picked is shown.
#[test]
fn a_page_that_cannot_be_picked_gives_way_to_the_next() {
    assert_eq!(open_page(PAGE_HEROES, [true; 3]), PAGE_HEROES);
    assert_eq!(open_page(PAGE_PLAYERS, [false, false, true]), PAGE_HENCHMEN);
    assert_eq!(open_page(PAGE_HENCHMEN, [false, true, false]), PAGE_HEROES);
    assert_eq!(open_page(PAGE_HEROES, [false; 3]), PAGE_HEROES);
}

/// Every invented listing has a leader text; a listing with neither text nor
/// hard mode has no description, hard mode alone has one. **Fails if** a
/// text does not validate.
#[test]
fn the_rows_texts_validate() {
    let listings = shot_listings();
    let inputs = shot_inputs(PAGE_PLAYERS, false);
    let rows: Vec<&Listing> = (0..5)
        .flat_map(|mode| listings.category(mode, inputs.here, false).shown)
        .collect();
    assert!(rows.len() > 20);
    for row in rows {
        assert!(leader_text(row).is_some());
        let with = |hard_mode| {
            let listing = Listing {
                hard_mode,
                ..row.clone()
            };
            description_text(&listing, false, false)
        };
        assert_eq!(with(false).is_some(), !row.message.is_empty());
        assert!(with(true).is_some() && with(true) != with(false));
    }
}

/// No `Debug` of the search state prints a leader's name or a text. **Fails
/// if** one derives it.
#[test]
fn debug_prints_no_name() {
    let mut tree = tree([1280, 960]);
    let mut ui = outpost();
    ui.hud.pump(&mut tree, &[add(1, "Zq", 1)]);
    ui.party_list_open(&mut tree);
    frame(&mut ui, &mut tree);
    let units = format!("{}, {}", u16::from(b'Z'), u16::from(b'q'));
    let printed = format!("{:?} {:?}", ui.hud.party_search, ui.party_list);
    assert!(!printed.contains("Zq") && !printed.contains(&units));
    let mut search = eden_client::qol::party_search::PartySearch::default();
    let listing = shot_listings().get(1).expect("listed").clone();
    let units = format!("{}, {}", listing.leader[0], listing.leader[1]);
    let _ = search.apply(SearchUpdate::Add(listing));
    assert!(!format!("{search:?}").contains(&units));
}

/// The player's own listing in [`leading`]'s district.
const OWN: u16 = 1;
/// An invented controlled agent.
const AGENT: u32 = 11;
/// A map party the mock party of eight and a listing of one fit in.
const MAP_PARTY: u32 = 12;

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn search(m: MiscMessage) -> ItemMessage {
    ItemMessage::PartySearch(m)
}

/// The open window of a party's leader who does not seek, listings 1 to 5.
fn leading(tree: &mut Tree) -> WorldUi {
    let mut ui = outpost();
    ui.party_host
        .pump(tree, eden_feeds::party_feed::mock_party(AGENT));
    ui.party_host.set_party_size(Some(MAP_PARTY));
    assert!(ui.party_host.is_leader());
    let rows: Vec<ItemMessage> = (1..=5).map(|id| add(id, "Leader", 1)).collect();
    ui.hud.pump(tree, &rows);
    ui.party_list_open(tree);
    frame(&mut ui, tree);
    ui
}

/// Listing 1 becomes the player's own: 2 invited it, 3 was invited.
fn seek(ui: &mut WorldUi, tree: &mut Tree) {
    let invitation = |from, to| {
        search(MiscMessage::SearchInvitation {
            from,
            to,
            added: true,
        })
    };
    let own = search(MiscMessage::SearchPartyClient { id: OWN });
    let messages = [own, invitation(2, OWN), invitation(OWN, 3)];
    ui.hud.pump(tree, &messages);
    frame(ui, tree);
}

/// The game orders asked since the last call; nothing else may be.
fn sent(ui: &mut WorldUi) -> Vec<GameOrder> {
    ui.take_requests().into_iter().map(order).collect()
}

/// The game order of `request`, which is nothing else.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the requests are taken from the host"
)]
fn order(request: WorldRequest) -> GameOrder {
    match request {
        WorldRequest::Item(ItemOrder::Game(order)) => order,
        _ => panic!("another request"),
    }
}

/// `asked` with the seek row holding `mode` and `text`: what it sends.
/// Only a shut group and the languages' box save an option, once each.
fn act(
    ui: &mut WorldUi,
    tree: &mut Tree,
    (mode, text): (u8, &str),
    asked: PartyListNotify,
) -> Vec<GameOrder> {
    let window = ui.party_list.window.as_ref().expect("open");
    let text = units(text);
    window.set_seek_text(tree, &SeekText { mode, text });
    ui.party_list_act(tree, asked);
    let keeps = matches!(
        asked,
        PartyListNotify::Toggle(_) | PartyListNotify::Languages(_)
    );
    let (saves, orders): (Vec<_>, Vec<_>) = ui
        .take_requests()
        .into_iter()
        .partition(|r| matches!(r, WorldRequest::SavePrefs(_)));
    assert_eq!(saves.len(), usize::from(keeps), "{asked:?}");
    orders.into_iter().map(order).collect()
}

/// Opening, every page, a group, selecting every listing, the whisper, the
/// list of purposes, selecting heroes and henchmen and closing send nothing,
/// with a description typed, with and without a search of one's own. **Fails
/// if** any of them sends: the other players would see it.
#[test]
fn looking_around_sends_nothing() {
    use PartyListNotify as N;
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    roster(&mut ui, &mut tree);
    let free = u32::from(FREE_HERO);
    let joined = u32::from(MOCK_HEROES[0].1);
    assert_eq!(sent(&mut ui), [], "opening");
    for seeking in [false, true] {
        if seeking {
            seek(&mut ui, &mut tree);
        }
        let asks = [
            N::Page(PAGE_HEROES),
            N::SelectMember(free),
            N::SelectMember(joined),
            N::Page(PAGE_HENCHMEN),
            N::SelectMember(HENCHMEN[0]),
            N::SelectMember(HENCHMEN[1]),
            N::Page(PAGE_PLAYERS),
        ];
        let asks = asks
            .into_iter()
            .chain([N::Toggle(1), N::Toggle(1), N::Taken])
            .chain((1..=5).map(N::Select))
            .chain([N::Whisper, N::Closed]);
        for asked in asks {
            let got = act(&mut ui, &mut tree, (3, "typed"), asked);
            assert_eq!(got, [], "{asked:?}, seeking {seeking}");
            frame(&mut ui, &mut tree);
            assert_eq!(sent(&mut ui), [], "the frame after {asked:?}");
        }
        assert!(ui.party_list.window.is_none());
        ui.party_list_open(&mut tree);
        frame(&mut ui, &mut tree);
        assert_eq!(sent(&mut ui), [], "opening again");
    }
}

/// The seek row: the box and Enter begin with the purpose and the
/// description, a purpose alone only while seeking or with a description;
/// with the same description up only the purpose goes; the box cleared ends
/// the search. **Fails if** a control sends another order or a second one.
#[test]
fn the_seek_row_sends_one_order_each() {
    use PartyListNotify as N;
    let mut frames = tree([1280, 960]);
    let mut ui = leading(&mut frames);
    let begin = |mode, text| [search_begin_for(mode, &units(text), 0)];
    let mut on = |ui: &mut WorldUi, row, asked| act(ui, &mut frames, row, asked);
    assert_eq!(on(&mut ui, (3, "LF"), N::Seek(true)), begin(3, "LF"));
    assert_eq!(on(&mut ui, (0, "LF"), N::Describe), begin(0, "LF"));
    assert_eq!(on(&mut ui, (4, ""), N::Seek(true)), begin(4, ""));
    assert_eq!(on(&mut ui, (4, ""), N::Purpose), []);
    assert_eq!(on(&mut ui, (4, "LF"), N::Purpose), begin(4, "LF"));
    let own = search(MiscMessage::SearchPartyClient { id: OWN });
    ui.hud.pump(&mut tree([64, 64]), &[own]);
    let mode = [GameOrder::SearchUpdateMode { mode: 4 }];
    assert_eq!(on(&mut ui, (4, "text"), N::Purpose), mode);
    assert_eq!(on(&mut ui, (1, "text"), N::Describe), [], "as it is");
    assert_eq!(on(&mut ui, (1, "LF"), N::Describe), begin(1, "LF"));
    assert_eq!(on(&mut ui, (4, ""), N::Purpose), begin(4, ""));
    let end = on(&mut ui, (1, "text"), N::Seek(false));
    assert_eq!(end, [GameOrder::SearchEnd]);
}

/// The buttons act on the selected listing, a double click on its own;
/// "Join" without a search begins one for the listing. **Fails if** an order
/// names another listing, or a double click rejects or takes back.
#[test]
fn the_buttons_and_the_double_click_send_for_their_listing() {
    use PartyListNotify as N;
    use PlayerPress::{Accept, Join, Reject, Uninvite};
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    let join = [search_begin_for(3, &units("LF"), 5)];
    assert_eq!(act(&mut ui, &mut tree, (3, "LF"), N::Select(5)), []);
    assert_eq!(act(&mut ui, &mut tree, (3, "LF"), N::Press(Join)), join);
    assert_eq!(act(&mut ui, &mut tree, (3, "LF"), N::Act(5)), join);
    seek(&mut ui, &mut tree);
    let add = |party| vec![GameOrder::SearchInviteAdd { party }];
    let remove = |party| vec![GameOrder::SearchInviteRemove { party }];
    for (id, twice, presses) in [
        (OWN, vec![], [vec![], vec![], vec![], vec![]]),
        (2, add(2), [add(2), remove(2), vec![], vec![]]),
        (3, vec![], [vec![], vec![], remove(3), vec![]]),
        (5, add(5), [vec![], vec![], vec![], add(5)]),
    ] {
        assert_eq!(act(&mut ui, &mut tree, (1, "LF"), N::Select(id)), []);
        for (press, order) in [Accept, Reject, Uninvite, Join].into_iter().zip(presses) {
            let got = act(&mut ui, &mut tree, (1, "LF"), N::Press(press));
            assert_eq!(got, order, "{press:?} on {id}");
        }
        assert_eq!(act(&mut ui, &mut tree, (1, "LF"), N::Act(id)), twice);
    }
}

/// A member of the party sends none of them, and has no seek row. **Fails
/// if** only the hidden controls keep a member from sending.
#[test]
fn a_member_sends_nothing() {
    use PartyListNotify as N;
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    seek(&mut ui, &mut tree);
    assert!(ui.party_list_inputs().can_seek());
    let lost = PartyEvent::Message(PartyMessage::Leadership { leader: 0 });
    ui.party_host
        .pump(&mut tree, vec![PartyFeedItem::Event(lost)]);
    assert!(!ui.party_host.is_leader());
    assert!(!ui.party_list_inputs().can_seek());
    let presses = [
        PlayerPress::Accept,
        PlayerPress::Reject,
        PlayerPress::Uninvite,
        PlayerPress::Join,
    ];
    for id in 1..=5 {
        let asks = [N::Select(id), N::Act(id)]
            .into_iter()
            .chain(presses.map(N::Press))
            .chain([N::Seek(true), N::Seek(false), N::Describe, N::Purpose]);
        for asked in asks {
            let got = act(&mut ui, &mut tree, (3, "LF"), asked);
            assert_eq!(got, [], "{asked:?} on {id}");
        }
    }
}

/// The row shows the player's own search at open and when it changes, and
/// again when the server's error refuses another; what is typed stays while other
/// listings change and when the search ends. **Fails if** another's listing
/// clears the row, or a refusal leaves what was not taken.
#[test]
fn the_seek_row_follows_the_players_own_search() {
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    let row = |ui: &WorldUi, tree: &mut Tree| {
        let window = ui.party_list.window.as_ref().expect("open");
        let row = window.seek_text(tree);
        (row.mode, String::from_utf16_lossy(&row.text))
    };
    let typed = |ui: &WorldUi, tree: &mut Tree| {
        let window = ui.party_list.window.as_ref().expect("open");
        let text = units("typed");
        window.set_seek_text(tree, &SeekText { mode: 3, text });
    };
    typed(&ui, &mut tree);
    ui.hud.pump(&mut tree, &[add(9, "Leader", 2)]);
    frame(&mut ui, &mut tree);
    assert_eq!(row(&ui, &mut tree), (3, "typed".to_owned()));
    seek(&mut ui, &mut tree);
    assert_eq!(row(&ui, &mut tree), (1, "text".to_owned()));
    typed(&ui, &mut tree);
    ui.hud.pump(&mut tree, &[add(10, "Leader", 2)]);
    frame(&mut ui, &mut tree);
    assert_eq!(row(&ui, &mut tree), (3, "typed".to_owned()));
    let mut maps = MapsHud::default();
    let mut answer = |ui: &mut WorldUi, tree: &mut Tree, code| {
        maps.pump(vec![MapMessage::PartyError { code }]);
        ui.party_search_answer(&mut maps);
        frame(ui, tree);
    };
    let other = eden_client::qol::travel::DISTRICT_FULL;
    answer(&mut ui, &mut tree, other);
    assert_eq!(
        row(&ui, &mut tree),
        (3, "typed".to_owned()),
        "another error"
    );
    for code in SEARCH_REFUSED {
        typed(&ui, &mut tree);
        answer(&mut ui, &mut tree, code);
        assert_eq!(row(&ui, &mut tree), (1, "text".to_owned()), "{code:#x}");
    }
    let ended = search(MiscMessage::SearchPartyClient { id: 0 });
    ui.hud.pump(&mut tree, &[ended]);
    frame(&mut ui, &mut tree);
    assert_eq!(row(&ui, &mut tree), (1, "text".to_owned()));
    seek(&mut ui, &mut tree);
    ui.party_list_toggle(&mut tree);
    ui.party_list_toggle(&mut tree);
    frame(&mut ui, &mut tree);
    assert_eq!(row(&ui, &mut tree), (1, "text".to_owned()), "at open");
    assert_eq!(sent(&mut ui), []);
}

/// A hero of the account outside the party.
const FREE_HERO: u16 = 31;
/// A hero another player of the party brought.
const THEIR_HERO: u16 = 30;
/// The outpost's henchmen; the second one is in the party.
const HENCHMEN: [u32; 2] = [501, 502];

/// [`FREE_HERO`], [`THEIR_HERO`] and the party's first own hero on the
/// account, and [`HENCHMEN`].
fn roster(ui: &mut WorldUi, tree: &mut Tree) {
    let hero = |hero: u16, primary: u8| {
        ItemMessage::HeroData(HeroData {
            hero,
            level: 20,
            primary,
            secondary: 0,
            word_14: 0,
            word_18: 0,
            skills: Vec::new(),
            byte_1c: 0,
            flag: 0,
            mercenary: None,
        })
    };
    let joined = u16::from(MOCK_HEROES[0].1);
    let heroes = [hero(joined, 9), hero(THEIR_HERO, 3), hero(FREE_HERO, 1)];
    ui.party_host.pump_stats(tree, &heroes);
    let added = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    let party = MOCK_PARTY;
    ui.party_host.pump(
        tree,
        vec![
            added(PartyMessage::HeroAdd {
                party,
                owner: 2,
                agent: 77,
                hero: THEIR_HERO.try_into().expect("a byte"),
                level: 20,
            }),
            added(PartyMessage::HenchmanAdd {
                party,
                agent: 502,
                name: HenchmanName {
                    units: [0; HENCHMAN_NAME_UNITS],
                    len: 0,
                },
                profession: 1,
                level: 10,
            }),
        ],
    );
    ui.party_add.set_henchmen(HENCHMEN);
}

/// The requests asked since the last call, printed.
fn asked(ui: &mut WorldUi) -> Vec<String> {
    let requests = ui.take_requests().into_iter();
    requests
        .map(|r| match r {
            WorldRequest::Item(order) => format!("{order:?}"),
            WorldRequest::Party(command) => format!("{command:?}"),
            _ => panic!("another request"),
        })
        .collect()
}

/// `page` shown, then each of `asks`: what they send together.
fn on_page(
    ui: &mut WorldUi,
    tree: &mut Tree,
    page: usize,
    asks: &[PartyListNotify],
) -> Vec<String> {
    ui.party_list_act(tree, PartyListNotify::Page(page));
    frame(ui, tree);
    for &ask in asks {
        ui.party_list_act(tree, ask);
        frame(ui, tree);
    }
    asked(ui)
}

/// The Heroes page lists the account's heroes by profession with the first
/// selected, and those of the player's own posse as added; the buttons and a
/// double click add or kick the selected one, each by one order, for a
/// member too. **Fails if** another player's hero counts as added, a button
/// that is not enabled sends, or the order names another hero.
#[test]
fn the_heroes_page_adds_and_kicks() {
    use PartyListNotify::{ActMember, PressMember, SelectMember};
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    roster(&mut ui, &mut tree);
    let joined = u16::from(MOCK_HEROES[0].1);
    let [free, theirs, own] = [FREE_HERO, THEIR_HERO, joined].map(u32::from);
    let add = |hero| format!("{:?}", ItemOrder::Game(GameOrder::HeroActivate { hero }));
    let kick = |hero| format!("{:?}", PartyCommand::HeroDeactivate(hero));
    let [press_add, press_kick] = [MemberPress::Add, MemberPress::Kick].map(PressMember);
    for leads in [true, false] {
        if !leads {
            let lost = PartyEvent::Message(PartyMessage::Leadership { leader: 0 });
            let lost = vec![PartyFeedItem::Event(lost)];
            ui.party_host.pump(&mut tree, lost);
        }
        let mut on = |asks: &[PartyListNotify]| on_page(&mut ui, &mut tree, PAGE_HEROES, asks);
        assert_eq!(on(&[SelectMember(free), press_kick]), [""; 0]);
        assert_eq!(on(&[press_add]), [add(FREE_HERO)]);
        assert_eq!(on(&[ActMember(theirs)]), [add(THEIR_HERO)]);
        assert_eq!(on(&[SelectMember(own), press_add]), [""; 0]);
        assert_eq!(on(&[press_kick]), [kick(joined)]);
        assert_eq!(on(&[ActMember(own)]), [kick(joined)]);
        assert_eq!(on(&[ActMember(999)]), [""; 0], "no such hero");
    }
    let rows = ui.party_list_inputs().members;
    let rows: Vec<_> = rows.iter().map(|m| (m.id, m.added)).collect();
    assert_eq!(rows, [(free, false), (theirs, false), (own, true)]);
    ui.party_list_toggle(&mut tree);
    ui.party_list_toggle(&mut tree);
    let first = on_page(&mut ui, &mut tree, PAGE_HEROES, &[press_add]);
    assert_eq!(first, [add(FREE_HERO)], "the first one at open");
}

/// The Henchmen page adds and kicks for the leader only. **Fails if** a
/// member sends, the order names another henchman, or an agent's name does not
/// reach its row.
#[test]
fn the_henchmen_page_adds_and_kicks_for_the_leader() {
    use PartyListNotify::{ActMember, PressMember, SelectMember};
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    roster(&mut ui, &mut tree);
    let [out, inside] = HENCHMEN;
    let add = format!("{:?}", PartyCommand::InviteHenchman(501));
    let kick = format!("{:?}", PartyCommand::RemoveHenchman(502));
    let [press_add, press_kick] = [MemberPress::Add, MemberPress::Kick].map(PressMember);
    let all = [
        press_add,
        press_kick,
        ActMember(out),
        SelectMember(inside),
        press_add,
        press_kick,
        ActMember(inside),
    ];
    let got = on_page(&mut ui, &mut tree, PAGE_HENCHMEN, &all);
    assert_eq!(got, [add.clone(), add, kick.clone(), kick]);
    let name = eden_client::agent_text::names::hero_name(0x1234).expect("a name");
    let mut service = StringService::unavailable();
    ui.party_host.name_agent(out, &name, &mut service);
    let rows = ui.party_list_inputs().members;
    let named: Vec<_> = rows.iter().map(|m| (m.id, m.text.is_some())).collect();
    assert_eq!(named, [(out, true), (inside, false)], "by its own name");
    let lost = PartyEvent::Message(PartyMessage::Leadership { leader: 0 });
    let lost = vec![PartyFeedItem::Event(lost)];
    ui.party_host.pump(&mut tree, lost);
    let got = on_page(&mut ui, &mut tree, PAGE_HENCHMEN, &all);
    assert_eq!(got, [""; 0], "a member");
}

/// One frame with `seen` in view, henchmen of class profession 5: the rows of
/// the Henchmen page. Nothing may be sent.
fn henchmen_page(
    ui: &mut WorldUi,
    tree: &mut Tree,
    seen: &[u32],
) -> Vec<(u32, Option<WireText>, bool)> {
    let mut service = StringService::unavailable();
    let identity = Identity {
        model_id: 1,
        kind: AgentKind::Living,
        team_token: 0,
        class_flags: class_flag::MASK_20,
        primary: 5,
    };
    let seen = seen.iter().map(|&id| (id, identity)).collect();
    ui.hud_frame(tree, &mut service, None, &seen);
    assert_eq!(on_page(ui, tree, PAGE_HENCHMEN, &[]), [""; 0]);
    let rows = ui.party_list_inputs().members.into_iter();
    rows.map(|m| (m.id, m.text, m.added)).collect()
}

/// The row of a henchman who is listed before he is in view, learns his
/// name, level and professions one by one, goes out of view and is
/// blanked; another is listed late, and the next map forgets
/// them all and their names. **Fails if** a row waits for its agent, goes
/// with it, shows a level no one said or the name of the last map's agent, or
/// a step sends an order.
#[test]
fn a_henchmans_row_follows_what_the_server_says() {
    const HENCHMAN: u32 = 601;
    const LATE: u32 = 600;
    const SEEN: u32 = 5;
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    let fact = |ui: &mut WorldUi, tree: &mut Tree, message| {
        let fact = HenchmanFact::of(&message).expect("a fact");
        ui.party_host
            .pump(tree, vec![PartyFeedItem::Henchman(fact)]);
    };
    let listed = |agent| ItemMessage::Service(CharacterMisc::HenchmanAgent { agent });
    let named = |ui: &mut WorldUi, name: &WireText| {
        let mut service = StringService::unavailable();
        ui.party_host.name_agent(HENCHMAN, name, &mut service);
    };
    let own = eden_client::agent_text::names::hero_name(0x1234).expect("a name");
    let old = eden_client::agent_text::names::hero_name(0x1235).expect("a name");
    let tag = |p, level| tag_text(p, level).and_then(seal).expect("a tag");
    let row = |p, level| naming_two(HERO_PICK, &tag(p, level), &own);

    // The last map's agent of the same id.
    named(&mut ui, &old);
    assert_eq!(henchmen_page(&mut ui, &mut tree, &[]), []);
    fact(&mut ui, &mut tree, listed(HENCHMAN));
    let page = henchmen_page(&mut ui, &mut tree, &[]);
    assert_eq!(page, [(HENCHMAN, None, false)], "not in view");
    named(&mut ui, &own);
    let page = henchmen_page(&mut ui, &mut tree, &[]);
    assert_eq!(page, [(HENCHMAN, Some(own.clone()), false)], "no level");
    let level = ItemMessage::AgentNotify {
        id: eden_client::agent_stats::notify::LEVEL,
        agent: HENCHMAN,
        src: 0,
        value: 3,
        float: false,
    };
    fact(&mut ui, &mut tree, level);
    let page = henchmen_page(&mut ui, &mut tree, &[]);
    assert_eq!(page, [(HENCHMAN, row([0, 0], 3), false)]);
    let in_view = henchmen_page(&mut ui, &mut tree, &[SEEN, HENCHMAN]);
    let of_class = (HENCHMAN, row([5, 0], 3), false);
    assert_eq!(in_view, [of_class.clone(), (SEEN, None, false)]);
    let page = henchmen_page(&mut ui, &mut tree, &[]);
    assert_eq!(page, [of_class], "out of view");
    let professions = PartyFeedItem::Professions {
        agent: HENCHMAN,
        primary: 2,
        secondary: 0,
    };
    ui.party_host.pump(&mut tree, vec![professions]);
    fact(&mut ui, &mut tree, listed(LATE));
    let late = (LATE, None, false);
    let free = [late.clone(), (HENCHMAN, row([2, 0], 3), false)];
    assert_eq!(henchmen_page(&mut ui, &mut tree, &[]), free);

    fact(
        &mut ui,
        &mut tree,
        ItemMessage::BlankAgent { agent: HENCHMAN },
    );
    assert_eq!(henchmen_page(&mut ui, &mut tree, &[]), [late]);
    let load = PartyFeedItem::ServerTime { filetime: 0 };
    ui.party_host.pump(&mut tree, vec![load]);
    assert_eq!(henchmen_page(&mut ui, &mut tree, &[]), []);
    fact(&mut ui, &mut tree, listed(HENCHMAN));
    let page = henchmen_page(&mut ui, &mut tree, &[]);
    assert_eq!(page, [(HENCHMAN, None, false)], "the next map's");
}

/// Every invented hero and henchman has a text, and a mercenary's own name
/// takes the place of the game's. **Fails if** a text does not validate.
#[test]
fn the_members_texts_validate() {
    for page in [PAGE_HEROES, PAGE_HENCHMEN] {
        let members = shot_inputs(page, false).members;
        assert!(members.len() > 5);
        assert!(members.iter().skip(1).all(|m| m.text.is_some()));
    }
    let row = (3, 1, 20);
    assert_ne!(hero_text(2, row, Some("Own")), hero_text(2, row, None));
}

/// Types `name` in the invite row and presses "+": the invitations sent.
fn invite(ui: &mut WorldUi, tree: &mut Tree, name: &str) -> Vec<Vec<u16>> {
    let window = ui.party_list.window.as_ref().expect("open");
    window.set_invite_name(tree, &units(name));
    ui.party_list_act(tree, PartyListNotify::Invite);
    let requests = ui.take_requests().into_iter();
    requests
        .map(|r| match r {
            WorldRequest::Party(PartyCommand::InviteByName(name)) => name.units().to_vec(),
            _ => panic!("another request"),
        })
        .collect()
}

/// "+" invites the typed name once a second; no name, one too long, a full
/// party, as many players as the map takes, and a member's "+" invite no one.
/// **Fails if** one of those sends, or a second press sends again.
#[test]
fn the_invite_row_invites_the_typed_name() {
    let none: [Vec<u16>; 0] = [];
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    assert_eq!(invite(&mut ui, &mut tree, ""), none);
    assert_eq!(invite(&mut ui, &mut tree, &"x".repeat(20)), none);
    let players = u32::try_from(ui.party_host.client_players().len()).expect("few");
    let roster = u32::try_from(ui.party_host.client_party_size()).expect("few");
    let limits = [
        (roster, None),
        (MAP_PARTY, Some(players)),
        (MAP_PARTY, Some(players + 1)),
    ];
    for (party, most) in limits {
        ui.party_host.set_party_size(Some(party));
        ui.party_host.set_player_limit(most);
        let free = most == Some(players + 1);
        assert_eq!(ui.party_list_inputs().invite, free);
        let sent = invite(&mut ui, &mut tree, "Invented");
        assert_eq!(sent, vec![units("Invented"); usize::from(free)]);
    }
    assert_eq!(invite(&mut ui, &mut tree, "Invented"), none, "twice");
    ui.party_list.invited = eden_feeds::party_feed::InviteDebounce::default();
    let lost = PartyEvent::Message(PartyMessage::Leadership { leader: 0 });
    let lost = vec![PartyFeedItem::Event(lost)];
    ui.party_host.pump(&mut tree, lost);
    assert_eq!(invite(&mut ui, &mut tree, "Invented"), none, "a member");
}

/// A shut group and the languages' box are kept in the account's options and
/// shown again by a new window; in Europe the box decides whether another
/// language's listing shows. Neither sends an order. **Fails if** a group
/// shuts another's flag, or the filter ignores the box.
#[test]
fn the_shut_groups_and_the_languages_are_kept() {
    use PartyListNotify as N;
    let mut tree = tree([1280, 960]);
    let mut ui = leading(&mut tree);
    for (mode, flag) in (0u8..).zip(flag::PARTY_SEARCH_SHUT) {
        for shut in [true, false] {
            assert_eq!(act(&mut ui, &mut tree, (1, ""), N::Toggle(mode)), []);
            assert_eq!(ui.option_prefs().flag(flag), shut, "{mode}");
            let inputs = ui.party_list_inputs();
            assert_eq!(inputs.shut.get(usize::from(mode)), Some(&shut));
            let all = inputs.shut.iter().filter(|&&s| s).count();
            assert_eq!(all, usize::from(shut));
        }
    }
    let europe = Here {
        region: 2,
        language: 4,
        ..Here::default()
    };
    let mut service = StringService::unavailable();
    let all = PrefId::Flag(flag::PARTY_SEARCH_ALL_LANGUAGES);
    for on in [true, false] {
        assert_eq!(act(&mut ui, &mut tree, (1, ""), N::Languages(on)), []);
        ui.party_list.close(&mut tree);
        ui.party_list_open(&mut tree);
        ui.party_search_frame(&mut tree, &mut service, Some(europe));
        ui.party_list_frame(&mut tree, &mut resources(), &mut service);
        assert!(ui.option_prefs().is_set(all));
        assert_eq!(ui.party_list.selected, on.then_some(1));
    }
}

/// Party Search as the mobile menu's page: opening it, the menu's frame
/// around it, every page, a listing, a hero and closing send nothing, and
/// it has no "Close" button there. **Fails if** any of them sends: the
/// other players would see it.
#[test]
fn the_mobile_page_sends_nothing() {
    use PartyListNotify as N;
    let mut tree = tree([1280, 800]);
    tree.set_mobile_places(&[]);
    let mut ui = leading(&mut tree);
    roster(&mut ui, &mut tree);
    let mut res = resources();
    ui.menu_frame(&mut tree, &mut res);
    frame(&mut ui, &mut tree);
    assert_eq!(sent(&mut ui), [], "opening on the menu");
    let close = ui
        .party_list
        .window
        .as_ref()
        .map(|w| w.close)
        .expect("open");
    assert!(!tree.visible(close), "no Close on the mobile menu");
    let asks = [
        N::Page(PAGE_HEROES),
        N::SelectMember(u32::from(FREE_HERO)),
        N::Page(PAGE_HENCHMEN),
        N::Page(PAGE_PLAYERS),
        N::Select(1),
        N::Closed,
    ];
    for asked in asks {
        assert_eq!(act(&mut ui, &mut tree, (3, ""), asked), [], "{asked:?}");
        ui.menu_frame(&mut tree, &mut res);
        frame(&mut ui, &mut tree);
        assert_eq!(sent(&mut ui), [], "the frame after {asked:?}");
    }
    assert!(ui.party_list.window.is_none());
}
