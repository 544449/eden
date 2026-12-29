use std::sync::Arc;

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::reroll::{Origin, Plan};
use eden_client::session::flow::PartyCommand;
use eden_client::ui_strings::StringService;
use eden_client::{CharacterCard, CharacterName, PregameCharacters};
use eden_link::game::PartyEvent;
use eden_ui::game::{Notify, Tree};

use super::RerollMaps;
use crate::world_ui::WorldUi;
use eden_base::world_types::PlayedCard;
use eden_feeds::party_feed::PartyFeedItem;

use crate::world_ui::test_support::stepped_1280x800 as tree;
use crate::world_ui::test_support::tables;
use eden_feeds::world_request::WorldRequest;

const KAMADAN: u32 = 449;
const EMBARK: u32 = 857;

/// Invented characters; the first plays.
fn played() -> PlayedCard {
    played_with([1; 3])
}

/// [`played`] with these primary professions.
fn played_with(primaries: [u8; 3]) -> PlayedCard {
    let mut r = PregameCharacters::from_login(0, 0, Vec::new());
    let names = ["Synthetic Alpha", "Synthetic Bravo", "Synthetic Charlie"];
    for (name, primary_profession) in names.into_iter().zip(primaries) {
        r.push(CharacterCard {
            name: CharacterName::new(name.to_owned()),
            error: 0,
            last_outpost: 857,
            campaign: 1,
            level: 20,
            is_pvp: false,
            helm_shown: true,
            has_guild: false,
            primary_profession,
            secondary_profession: 0,
            appearance_word: 0,
            worn: Vec::new(),
            dye: Vec::new(),
            beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
        });
    }
    PlayedCard {
        roster: Arc::new(r),
        index: 0,
    }
}

/// `mission` (an outpost), Europe German, district `district`.
fn at(
    mission: u32,
    district: u16,
) -> (
    eden_client::qol::travel::Here,
    eden_client::qol::party_search::Here,
) {
    (
        eden_client::qol::travel::Here {
            mission,
            outpost: true,
            district: (2, 3),
        },
        eden_client::qol::party_search::Here {
            region: 2,
            language: 3,
            district,
            max_party_size: 0,
        },
    )
}

/// A world UI whose player is controlled (no party).
fn world(tree: &mut Tree) -> WorldUi {
    let mut ui = WorldUi::default();
    ui.pump_party(
        vec![PartyFeedItem::Event(PartyEvent::Controlled(5))],
        None,
        tree,
    );
    ui
}

/// One frame at `(here, district)`: the orders and the requests.
fn frame(
    ui: &mut WorldUi,
    tree: &mut Tree,
    (here, district): (
        eden_client::qol::travel::Here,
        eden_client::qol::party_search::Here,
    ),
) -> (Vec<ItemOrder>, Vec<WorldRequest>) {
    let service = StringService::unavailable();
    let maps = RerollMaps {
        here: Some(here),
        district: Some(district),
        unlocked: &|_| true,
    };
    let orders = ui.reroll_frame_in(tree, &service, maps, &tables());
    (orders, ui.take_requests())
}

/// `Draw` 546–629: hidden by default, opened by its switch; nothing
/// is asked without a click; the playing character's button asks nothing;
/// another character's asks the shell once, with the map kept (both
/// follow-ups on by default) and no leader (no party); never an order.
///
/// Fails when `reroll_request` has no playing-card refusal.
#[test]
fn a_click_asks_the_shell_once_and_sends_nothing() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.set_reroll_roster(Some(played()));
    let here = at(KAMADAN, 2);
    assert_eq!(frame(&mut ui, &mut tree, here), (vec![], vec![]));
    assert!(ui.hud.reroll.window.is_none(), "hidden by default");
    ui.set_option_pref(PrefId::Eden(EdenPref::RerollWindow), 1);
    for _ in 0..3 {
        assert_eq!(
            frame(&mut ui, &mut tree, here),
            (vec![], vec![]),
            "no click"
        );
    }
    let buttons = ui
        .hud
        .reroll
        .window
        .as_ref()
        .expect("open")
        .buttons()
        .to_vec();
    let button = |slot| {
        buttons
            .iter()
            .find(|&&(_, s)| s == slot)
            .expect("a button")
            .0
    };
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::Activated(button(0)), None)
    );
    assert_eq!(
        frame(&mut ui, &mut tree, here),
        (vec![], vec![]),
        "the playing one"
    );
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::Activated(button(2)), None)
    );
    let (orders, requests) = frame(&mut ui, &mut tree, here);
    assert!(orders.is_empty(), "no order");
    assert_eq!(
        requests,
        [WorldRequest::Reroll {
            slot: 2,
            plan: Plan {
                back: Some(Origin {
                    mission: KAMADAN,
                    region: 2,
                    language: 3,
                    district: 2,
                }),
                leader: None,
                load: None,
                revert: None,
                failed: None,
            },
        }]
    );
    assert_eq!(frame(&mut ui, &mut tree, here), (vec![], vec![]), "once");
}

/// A click on a Completion map while another character is shown asks for
/// that one's reroll, with the map instead of this one to go to, any
/// district, and no rejoining, whatever the Reroll window's switches. In an
/// explorable area the box asks first. A name the account does not have asks
/// nothing. **Fails if** the plan keeps this map, its district or the party.
#[test]
fn a_completion_map_rerolls_to_its_character() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.set_reroll_roster(Some(played()));
    ui.set_option_pref(PrefId::Eden(EdenPref::RerollTravelBack), 0);
    ui.account_inv.set_character("Synthetic Alpha");
    let here = at(KAMADAN, 2);
    let asked = [WorldRequest::Reroll {
        slot: 2,
        plan: Plan {
            back: Some(Origin {
                mission: EMBARK,
                region: 2,
                language: 3,
                district: 0,
            }),
            ..Plan::default()
        },
    }];
    ui.test_click_map(EMBARK, Some("Synthetic Nobody"));
    assert_eq!(frame(&mut ui, &mut tree, here), (vec![], vec![]));
    ui.test_click_map(EMBARK, Some("Synthetic Charlie"));
    let (orders, requests) = frame(&mut ui, &mut tree, here);
    assert_eq!(orders, [], "no order");
    assert_eq!(requests, asked);
    let mut explorable = here;
    explorable.0.outpost = false;
    ui.test_click_map(EMBARK, Some("Synthetic Charlie"));
    assert_eq!(frame(&mut ui, &mut tree, explorable), (vec![], vec![]));
    let (_, held) = ui.hud.reroll.prompt.take().expect("asked first");
    ui.hud.reroll.confirmed = Some(held);
    assert_eq!(frame(&mut ui, &mut tree, explorable).1, asked);
}

/// `Update` 711–828: a world that is not a reroll's sends nothing,
/// even the one whose window asked for it; the reroll's world sends `CtoS
/// 177` back (district 0), the district's travel, then `/invite <leader>`
/// (alone: no leave), each once.
///
/// Fails when the follow-ups are armed at the click, in the old world (the old
/// world leaves its party).
#[test]
fn only_the_rerolls_world_travels_back_and_invites_once() {
    use eden_client::session::flow::mock::{MOCK_PARTY, MOCK_PLAYER_ID};
    use eden_link::game::PartyMessage;
    let mut tree = tree();
    let mut res = eden_ui::game::test_support::stepped_resources();
    let mut service = StringService::unavailable();
    // The old world: the mock party with a second player, named.
    let mut ui = WorldUi::default();
    let other = MOCK_PLAYER_ID + 1;
    let mut party = eden_feeds::party_feed::mock_party(5);
    party.push(PartyFeedItem::Event(PartyEvent::Message(
        PartyMessage::MemberAdd {
            party: MOCK_PARTY,
            player: u16::try_from(other).expect("a slot"),
            flags: 0,
        },
    )));
    ui.pump_party(party, None, &mut tree);
    let leader: Vec<u16> = "Leader Name".encode_utf16().collect();
    ui.qol_hide_names(
        &[eden_feeds::chat_feed::ChatFeedItem::Player {
            slot: u16::try_from(other).expect("a slot"),
            name: leader.clone(),
        }],
        &mut res,
        &mut service,
    );
    ui.set_reroll_roster(Some(played()));
    ui.set_option_pref(PrefId::Eden(EdenPref::RerollWindow), 1);
    assert_eq!(frame(&mut ui, &mut tree, at(KAMADAN, 2)), (vec![], vec![]));
    let charlie = ui.hud.reroll.window.as_ref().expect("open").buttons()[2].0;
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::Activated(charlie), None)
    );
    let (orders, requests) = frame(&mut ui, &mut tree, at(KAMADAN, 2));
    assert!(orders.is_empty(), "no order");
    assert!(
        matches!(requests.as_slice(), [WorldRequest::Reroll { slot: 2, plan }]
            if plan.leader.as_ref() == Some(&leader)),
        "`GetNextPartyLeader`: the other player"
    );
    for _ in 0..5 {
        assert_eq!(frame(&mut ui, &mut tree, at(KAMADAN, 2)), (vec![], vec![]));
    }
    // The reroll's world (no party yet).
    let mut ui = world(&mut tree);
    for _ in 0..3 {
        assert_eq!(frame(&mut ui, &mut tree, at(EMBARK, 1)), (vec![], vec![]));
    }
    ui.reroll_arrived(Plan {
        back: Some(Origin {
            mission: KAMADAN,
            region: 2,
            language: 3,
            district: 2,
        }),
        leader: Some(leader.clone()),
        load: None,
        revert: None,
        failed: None,
    });
    let travel = |district| {
        vec![ItemOrder::Game(GameOrder::TravelMission {
            mission: 449,
            territory: 2,
            district,
            language: 3,
            flag: 1,
        })]
    };
    assert_eq!(
        frame(&mut ui, &mut tree, at(EMBARK, 1)),
        (travel(0), vec![])
    );
    assert_eq!(
        frame(&mut ui, &mut tree, at(EMBARK, 1)),
        (vec![], vec![]),
        "once"
    );
    assert_eq!(
        frame(&mut ui, &mut tree, at(KAMADAN, 1)),
        (travel(2), vec![])
    );
    assert_eq!(frame(&mut ui, &mut tree, at(KAMADAN, 1)), (vec![], vec![]));
    // In the district: alone in the party, nothing to leave.
    assert_eq!(frame(&mut ui, &mut tree, at(KAMADAN, 2)), (vec![], vec![]));
    let (orders, requests) = frame(&mut ui, &mut tree, at(KAMADAN, 2));
    assert!(orders.is_empty(), "no order");
    let mut line: Vec<u16> = "/invite ".encode_utf16().collect();
    line.extend(leader);
    assert!(
        matches!(requests.as_slice(), [WorldRequest::Chat { text, .. }] if *text == line),
        "the invite"
    );
    assert!(!requests.contains(&WorldRequest::Party(PartyCommand::Leave)));
    for _ in 0..3 {
        assert_eq!(frame(&mut ui, &mut tree, at(KAMADAN, 2)), (vec![], vec![]));
    }
}

/// (`TeamBuild.cpp` d67747b9b 983-1012, 463-500): a
/// player build of another profession rerolls to the roster's first card of
/// it; the press asks the shell for the reroll with the map kept whatever
/// the window's switches (`Reroll(name, true, true)`) and the build in the
/// plan; the played character's world keeps the build until its follow-ups
/// are over and drops it 10 s after the press. Fails when the world never looks
/// at the pending load (`hero_reroll_load` not called).
#[test]
fn a_reroll_load_rerolls_to_the_build_s_profession_then_loads_or_drops() {
    use eden_client::qol::builds::Build;
    use std::time::{Duration, Instant};
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.set_reroll_roster(Some(played_with([1, 6, 3])));
    let build = Build {
        code: "OAhjQoGYIP3hhWVVaO5EBzzlBA".to_owned(),
        ..Build::default()
    };
    assert_eq!(ui.hero_reroll_slot(&build, Some(6)), Some(1));
    assert_eq!(ui.hero_reroll_slot(&build, Some(3)), Some(2));
    assert_eq!(ui.hero_reroll_slot(&build, Some(5)), None, "no card");
    assert_eq!(ui.hero_reroll_slot(&build, None), None, "no code");
    let hero = Build {
        hero: 1,
        ..build.clone()
    };
    assert_eq!(ui.hero_reroll_slot(&hero, Some(6)), None, "a hero build");

    ui.set_option_pref(PrefId::Eden(EdenPref::RerollTravelBack), 0);
    ui.set_option_pref(PrefId::Eden(EdenPref::RerollRejoinParty), 0);
    let kamadan = at(KAMADAN, 2);
    let pressed = Instant::now();
    ui.reroll_and_load(1, build.clone());
    let (orders, requests) = frame(&mut ui, &mut tree, kamadan);
    assert_eq!(orders, Vec::new());
    let [WorldRequest::Reroll { slot: 1, plan }] = requests.as_slice() else {
        panic!("one reroll to card 1: {requests:?}");
    };
    let back = Origin {
        mission: KAMADAN,
        region: 2,
        language: 3,
        district: 2,
    };
    assert_eq!(plan.back, Some(back), "the map kept");
    let load = plan.load.clone().expect("the build carried");
    assert_eq!(load.build, build);
    assert!(load.at >= pressed);

    // The played character's world: kept while the follow-ups run (no
    // player profession known here, so it waits), dropped after 10 s.
    let mut ui = world(&mut tree);
    ui.reroll_arrived(plan.clone());
    assert!(ui.hud.reroll.rerolling());
    let _ = frame(&mut ui, &mut tree, at(EMBARK, 1));
    assert!(ui.hud.reroll.load.is_some(), "waits");
    if let Some(l) = ui.hud.reroll.load.as_mut()
        && let Some(past) = l.at.checked_sub(Duration::from_secs(11))
    {
        l.at = past;
    }
    let _ = frame(&mut ui, &mut tree, at(EMBARK, 1));
    assert!(ui.hud.reroll.load.is_none(), "dropped after 10 s");
}

/// (`RerollFailed` 310-331, `RerollSuccess`
/// 302-308): with "Return to original character on fail" a click's plan
/// keeps the playing card; the played character's world, its map locked,
/// asks the shell for the reroll back to it (no travel, no leader, the
/// reason kept); the reroll back's world logs the reason once. Fails when
/// `reroll_steps` drops `Step::RerollBack`.
#[test]
fn return_on_fail_rerolls_back_and_logs_why() {
    use eden_client::qol::reroll::Failure;
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.set_reroll_roster(Some(played()));
    ui.set_option_pref(PrefId::Eden(EdenPref::RerollWindow), 1);
    ui.set_option_pref(PrefId::Eden(EdenPref::RerollReturnOnFail), 1);
    let _ = frame(&mut ui, &mut tree, at(KAMADAN, 2));
    ui.hud.reroll.clicks.push(2);
    let (_, requests) = frame(&mut ui, &mut tree, at(KAMADAN, 2));
    assert!(
        matches!(requests.as_slice(), [WorldRequest::Reroll { slot: 2, plan }]
            if plan.revert == Some(0)),
        "the playing card kept"
    );
    let mut ui = world(&mut tree);
    ui.reroll_arrived(Plan {
        back: Some(Origin {
            mission: KAMADAN,
            region: 2,
            language: 3,
            district: 2,
        }),
        revert: Some(0),
        ..Plan::default()
    });
    let service = StringService::unavailable();
    let (here, district) = at(EMBARK, 1);
    let maps = RerollMaps {
        here: Some(here),
        district: Some(district),
        unlocked: &|_| false,
    };
    let orders = ui.reroll_frame_in(&mut tree, &service, maps, &tables());
    assert!(orders.is_empty(), "no travel");
    let requests = ui.take_requests();
    assert!(
        matches!(requests.as_slice(), [WorldRequest::Reroll { slot: 0, plan }]
            if plan.failed == Some(Failure::MapLocked)
                && plan.back.is_none()
                && plan.revert.is_none()),
        "{requests:?}"
    );
    let mut ui = world(&mut tree);
    let before = ui.chat.queued();
    ui.reroll_arrived(Plan::reverting(Failure::MapLocked));
    let _ = frame(&mut ui, &mut tree, at(KAMADAN, 2));
    assert_eq!(ui.chat.queued(), before + 1, "the reason, once");
    let _ = frame(&mut ui, &mut tree, at(KAMADAN, 2));
    assert_eq!(ui.chat.queued(), before + 1);
}

/// `CmdReroll`: a name asks the reroll as a click; an excluded name is not
/// found; a profession takes its preferred character even when excluded,
/// else its first character not excluded; the playing character by
/// profession is an error line. Catches `/reroll` ignoring the lists or
/// rerolling to the playing character.
#[test]
fn reroll_command_follows_the_excluded_and_preferred_lists() {
    use eden_client::qol::lists::ListId;
    let mut tree = tree();
    let mut ui = world(&mut tree);
    // Alpha (playing, Warrior), Bravo (Elementalist), Charlie (Monk).
    ui.set_reroll_roster(Some(played_with([1, 6, 3])));
    let ask = |ui: &mut WorldUi, tree: &mut Tree, arg: &str| {
        let before = ui.chat.queued();
        ui.cmd_reroll(Some(arg));
        let (_, requests) = frame(ui, tree, at(KAMADAN, 2));
        let slots: Vec<usize> = requests
            .iter()
            .filter_map(|r| match r {
                WorldRequest::Reroll { slot, .. } => Some(*slot),
                _ => None,
            })
            .collect();
        (slots, ui.chat.queued() - before)
    };
    assert_eq!(ask(&mut ui, &mut tree, "charlie"), (vec![2], 0));
    ui.options.set_list(
        ListId::RerollExcluded,
        vec![vec!["SYNTHETIC BRAVO!".to_owned()]],
    );
    let _ = frame(&mut ui, &mut tree, at(KAMADAN, 2));
    assert_eq!(ask(&mut ui, &mut tree, "bravo"), (vec![], 1), "excluded");
    assert_eq!(ask(&mut ui, &mut tree, "elementalist"), (vec![], 1));
    ui.options.set_list(
        ListId::RerollPreferred,
        vec![vec!["5".to_owned(), "Synthetic Bravo".to_owned()]],
    );
    let _ = frame(&mut ui, &mut tree, at(KAMADAN, 2));
    assert_eq!(ask(&mut ui, &mut tree, "ele"), (vec![1], 0), "preferred");
    assert_eq!(ask(&mut ui, &mut tree, "warrior"), (vec![], 1), "playing");
    // The name path skips the playing character silently.
    assert_eq!(ask(&mut ui, &mut tree, "alpha"), (vec![], 0));
}
