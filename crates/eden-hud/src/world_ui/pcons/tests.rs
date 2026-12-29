#![allow(clippy::unwrap_used, reason = "test fixtures")]

use eden_client::agent_text::filter::MissionMap;
use eden_client::inventory::ItemOrder;
use eden_client::options::{EdenPref, PrefId};
use eden_client::pcons::{Pcon, PconItem, PconSlot, item};
use eden_ui::game::Tree;

use super::super::{WorldRequest, WorldUi};
use crate::world_ui::test_support::plain_1280x800 as tree;

/// Past the default delay from the state made at 0.
const LATER: u64 = 6000;
/// The carried Essence of Celerity's item id.
const ESSENCE_ITEM: u32 = 77;
/// No `CtoS 126`.
const NO_SENDS: [u32; 0] = [];

/// The offline party (a controlled player), Essence enabled, the
/// state made at 0.
fn armed(tree: &mut Tree) -> WorldUi {
    let mut ui = WorldUi::default();
    let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
    ui.party_host
        .pump(tree, eden_feeds::party_feed::mock_party(player));
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsEnabled), Pcon::Essence.bit());
    ui.pcons_step(tree, 0, &[]);
    ui
}

fn sends(ui: &mut WorldUi) -> Vec<u32> {
    ui.take_requests()
        .into_iter()
        .filter_map(|r| match r {
            WorldRequest::Item(ItemOrder::Use { item }) => Some(item),
            _ => None,
        })
        .collect()
}

/// "Toggle Pcons per character" (on by default): a
/// character's enabled set comes back on its next map; a new character
/// starts from the default slot; off, the default slot. Fails when the slots
/// are not picked on a map change.
#[test]
fn each_character_gets_its_own_enabled_pcons() {
    let mut tree = tree();
    let mut ui = WorldUi::default();
    let mask = |ui: &WorldUi| ui.options.prefs().get(PrefId::Eden(EdenPref::PconsEnabled));
    let at = |ui: &mut WorldUi, map| {
        ui.name_context = super::super::NameContext {
            map: Some(map),
            ..super::super::NameContext::default()
        };
    };
    ui.account_inv.set_character("Qz A");
    at(&mut ui, MissionMap::Outpost);
    ui.pcons_step(&mut tree, 0, &[]);
    let default = mask(&ui);
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsEnabled), Pcon::Essence.bit());
    ui.pcons_step(&mut tree, 1, &[]);
    ui.account_inv.set_character("Qz B");
    at(&mut ui, MissionMap::Explorable);
    ui.pcons_step(&mut tree, 2, &[]);
    assert_eq!(mask(&ui), default, "B starts from the default");
    ui.account_inv.set_character("Qz A");
    at(&mut ui, MissionMap::Outpost);
    ui.pcons_step(&mut tree, 3, &[]);
    assert_eq!(mask(&ui), Pcon::Essence.bit(), "A's own");
}

const ESSENCE: [PconItem; 1] = [PconItem {
    item: ESSENCE_ITEM,
    model: item::ESSENCE,
    file: 0,
    quantity: 3,
    uses: 3,
}];

#[test]
fn nothing_is_sent_until_the_master_switch_is_on() {
    let mut tree = tree();
    let mut ui = armed(&mut tree);
    ui.pcons_step(&mut tree, LATER, &ESSENCE);
    assert_eq!(
        sends(&mut ui),
        NO_SENDS,
        "the master switch is off at start"
    );
    ui.pcons.state.as_mut().unwrap().set_master(true);
    ui.pcons_step(&mut tree, LATER, &ESSENCE);
    assert_eq!(sends(&mut ui), [ESSENCE_ITEM]);
    // The delay: not again at once.
    ui.pcons_step(&mut tree, LATER + 1, &ESSENCE);
    assert_eq!(sends(&mut ui), NO_SENDS);
}

/// In an outpost, with the master switch on and
/// Essence enabled, one Essence (under its threshold 5) writes "Low on
/// Essence of Celerity" once; none left writes "No more … items found".
/// Fails when the warnings are not written.
#[test]
fn an_outpost_says_when_a_pcon_runs_low() {
    use eden_client::eden_text::EdenText;
    use eden_client::ui_strings::Language;
    let mut tree = tree();
    let mut ui = armed(&mut tree);
    ui.pcons.state.as_mut().unwrap().set_master(true);
    ui.name_context.map = Some(MissionMap::Outpost);
    let one = [PconItem {
        quantity: 1,
        uses: 1,
        ..ESSENCE[0]
    }];
    let queued = ui.chat.queued();
    ui.pcons_step(&mut tree, LATER, &one);
    assert_eq!(ui.chat.queued(), queued + 1, "low");
    ui.pcons_step(&mut tree, LATER + 1, &one);
    assert_eq!(ui.chat.queued(), queued + 1, "once");
    ui.pcons_step(&mut tree, LATER + 2, &[]);
    assert_eq!(ui.chat.queued(), queued + 2, "none left");
    assert_eq!(sends(&mut ui), NO_SENDS);
    let line = |t| super::super::hud::qol::arg_line(Language::ENGLISH, t, "Essence of Celerity");
    assert_eq!(line(EdenText::PconsLow), "Low on Essence of Celerity");
    assert_eq!(
        line(EdenText::PconsNoMore),
        "No more Essence of Celerity items found"
    );
    assert_eq!(Pcon::Essence.chat_name(), "Essence of Celerity");
}

/// `108` and `151` through the item feed, `251`'s entry point: each
/// turns the master switch off; with its setting off it does not.
#[test]
fn a_completion_turns_the_pcons_off() {
    use eden_client::pcons::Completion;
    use eden_link::game::{CharacterMisc, ItemMessage, MissionMessage};
    let dungeon = || ItemMessage::Service(CharacterMisc::DungeonReward { values: [1, 2, 3] });
    let mission = || {
        ItemMessage::Mission(MissionMessage::MedalFinalize {
            medal: 1,
            notes: eden_link::guild::EncodedText(Vec::new()),
        })
    };
    let mut tree = tree();
    for (pref, feed) in [
        (EdenPref::PconsOffDungeon, Some(dungeon())),
        (EdenPref::PconsOffMission, Some(mission())),
        (EdenPref::PconsOffVanquish, None),
    ] {
        for setting in [1, 0] {
            let mut ui = armed(&mut tree);
            ui.options.set_pref(PrefId::Eden(pref), setting);
            ui.pcons.state.as_mut().unwrap().set_master(true);
            match &feed {
                Some(m) => ui.pump_items(vec![m.clone()], &mut tree),
                None => ui.pcons_completion(Completion::Vanquish),
            }
            let master = ui.pcons.state.as_ref().unwrap().master();
            assert_eq!(master, setting == 0, "{pref:?} = {setting}");
        }
    }
}

/// A cinematic's start (`256` with chain 1) turns the master switch
/// off only with `EdenPconsOffCinematic` (default off); a chain 0 does not;
/// while one plays nothing is sent. Fails when the start is not taken, or when
/// the world's cinematic is read as false.
#[test]
fn a_cinematic_turns_the_pcons_off_and_holds_their_sends() {
    use eden_link::game::CinematicMessage;
    let start = |chain| {
        vec![
            CinematicMessage::Script {
                bytes: super::super::cinematic::shot_invented(),
            },
            CinematicMessage::Script { bytes: Vec::new() },
            CinematicMessage::Play,
            CinematicMessage::ActivateChain { chain },
        ]
    };
    let cam = ([0.0; 3], [1.0, 0.0, 0.0], 1.0);
    let mut tree = tree();
    for (setting, chain, master_after) in [(0, 1, true), (1, 0, true), (1, 1, false)] {
        let mut ui = armed(&mut tree);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PconsOffCinematic), setting);
        ui.pcons.state.as_mut().unwrap().set_master(true);
        ui.pump_cinematic(&mut tree, start(chain), cam);
        ui.pcons_frame(&mut tree);
        let master = ui.pcons.state.as_ref().unwrap().master();
        assert_eq!(master, master_after, "setting {setting}, chain {chain}");
    }
    // The default is GWToolbox's: off.
    let spec = eden_client::options::spec(PrefId::Eden(EdenPref::PconsOffCinematic));
    assert_eq!(spec.map(|s| s.default), Some(0));
    let mut ui = armed(&mut tree);
    ui.pcons.state.as_mut().unwrap().set_master(true);
    ui.pump_cinematic(&mut tree, start(1), cam);
    assert!(ui.cinematic_playing());
    ui.pcons_step(&mut tree, LATER, &ESSENCE);
    assert_eq!(sends(&mut ui), NO_SENDS);
}

/// The window's order and each cell's threshold are
/// the Options pcons list's, read live (a new order opens the window
/// again). Fails when the cells are in `Pcon::ALL`'s order, or the threshold is
/// the built-in one.
#[test]
fn the_window_follows_the_pcons_list() {
    use eden_client::qol::lists::ListId;
    let mut tree = tree();
    let mut ui = armed(&mut tree);
    ui.options.set_pref(PrefId::Eden(EdenPref::PconsWindow), 1);
    ui.pcons_step(&mut tree, 1, &[]);
    let order = |ui: &WorldUi| -> Vec<Pcon> {
        let (_, cells) = ui.pcons.window.as_ref().unwrap().frames();
        cells.iter().filter_map(|c| c.1.pcon()).collect()
    };
    assert_eq!(order(&ui), Pcon::ALL);
    let mut rows = eden_client::qol::lists::defaults(ListId::Pcons);
    rows.swap(0, 2);
    rows[0][1] = "42".to_owned();
    ui.options.set_list(ListId::Pcons, rows);
    ui.pcons_step(&mut tree, 2, &[]);
    let now = order(&ui);
    // GWToolbox's list starts Trifecta, Feast, Essence.
    assert_eq!(&now[..3], [Pcon::Essence, Pcon::Feast, Pcon::Trifecta]);
    let essence = ui.pcons.window.as_ref().unwrap().cell(&mut tree, 0);
    assert_eq!(
        essence.map(|c| (c.pcon, c.threshold)),
        Some((PconSlot::Pcon(Pcon::Essence), 42))
    );
    // The visible box off: the pcon leaves the window.
    let mut rows = eden_client::qol::lists::defaults(ListId::Pcons);
    rows[1][2] = "0".to_owned();
    ui.options.set_list(ListId::Pcons, rows);
    ui.pcons_step(&mut tree, 3, &[]);
    let now = order(&ui);
    assert_eq!(now.len(), Pcon::ALL.len() - 1);
    assert!(!now.contains(&Pcon::Feast), "hidden");
}

/// `PconRefiller`: hidden until its Visible box is ticked, then a cell in
/// an outpost (never in an explorable area) whose click sets its own
/// enable bit. Fails when the explorable filter is dropped.
#[test]
fn a_ticked_refiller_is_a_cell_outside_explorable_areas() {
    use eden_client::pcons::Refiller;
    use eden_client::qol::lists::ListId;
    let mut tree = tree();
    let mut ui = armed(&mut tree);
    ui.options.set_pref(PrefId::Eden(EdenPref::PconsWindow), 1);
    ui.name_context.map = Some(MissionMap::Outpost);
    let lockpick = PconSlot::Refiller(Refiller::Lockpick);
    let cell = |ui: &WorldUi| {
        let (_, cells) = ui.pcons.window.as_ref().unwrap().frames();
        cells.iter().find(|c| c.1 == lockpick).map(|c| c.0)
    };
    ui.pcons_step(&mut tree, 1, &[]);
    assert_eq!(cell(&ui), None, "hidden by default");
    let mut rows = eden_client::qol::lists::defaults(ListId::Pcons);
    let at = rows.iter().position(|r| r[0] == "lockpick").unwrap();
    rows[at][2] = "1".to_owned();
    ui.options.set_list(ListId::Pcons, rows);
    ui.pcons_step(&mut tree, 2, &[]);
    let id = cell(&ui).expect("ticked: shown in an outpost");
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(id)));
    assert_eq!(
        ui.options
            .prefs()
            .get(PrefId::Eden(EdenPref::PconsRefillersEnabled)),
        Refiller::Lockpick.bit()
    );
    assert_eq!(
        ui.options.prefs().get(PrefId::Eden(EdenPref::PconsEnabled)),
        Pcon::Essence.bit(),
        "the pcons' mask untouched"
    );
    ui.name_context.map = Some(MissionMap::Explorable);
    ui.pcons_step(&mut tree, 3, &[]);
    assert_eq!(cell(&ui), None, "not in an explorable area");
}

/// With no item of any pcon held, every cell shows its pcon's item model image
/// (`Pcon::GetTexture`). Fails when the icon comes only from a held item
/// (`None` here).
#[test]
fn every_cell_shows_its_pcons_image_held_or_not() {
    let mut tree = tree();
    let mut ui = armed(&mut tree);
    ui.options.set_pref(PrefId::Eden(EdenPref::PconsWindow), 1);
    ui.pcons_step(&mut tree, 1, &[]);
    let window = ui.pcons.window.as_ref().unwrap();
    let cells: Vec<_> = (0..).map_while(|i| window.cell(&mut tree, i)).collect();
    assert!(cells.len() + 1 >= Pcon::ALL.len(), "{}", cells.len());
    for cell in cells {
        assert_eq!(
            cell.icon.map(|s| s.file_id),
            cell.pcon.model_file_id(),
            "{:?}",
            cell.pcon
        );
    }
}

/// The Pcons settings reach the window and the master
/// switch: `show_enable_button` off hides the master button (the window
/// opens again); `hide_city_pcons_in_explorable_areas` drops the City
/// speedboost outside an outpost only; `disable_pcons_on_map_change`
/// turns the master switch off on the next map after an explorable one,
/// never with the setting off. Fails when `show_master` is not read, the City
/// filter ignores the setting or the map, or the map change ignores the setting
/// or the previous map.
#[test]
fn the_pcons_settings_reach_the_window_and_the_master_switch() {
    fn window(ui: &WorldUi) -> &eden_ui::game::pcons::PconsWindow {
        ui.pcons.window.as_ref().unwrap()
    }
    let mut tree = tree();
    let mut ui = armed(&mut tree);
    ui.options.set_pref(PrefId::Eden(EdenPref::PconsWindow), 1);
    ui.name_context.map = Some(MissionMap::Explorable);
    ui.pcons_step(&mut tree, 1, &[]);
    let has_city = |ui: &WorldUi| {
        let city = PconSlot::Pcon(Pcon::City);
        window(ui).frames().1.iter().any(|c| c.1 == city)
    };
    assert!(window(&ui).shows_master(), "GWToolbox's default: on");
    assert!(has_city(&ui), "off by default");
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsShowEnableButton), 0);
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsHideCityExplorable), 1);
    ui.pcons_step(&mut tree, 2, &[]);
    assert!(!window(&ui).shows_master());
    assert!(!has_city(&ui), "hidden in an explorable area");
    // Disable on map change: off by default, then on.
    ui.pcons.state.as_mut().unwrap().set_master(true);
    ui.name_context.map = Some(MissionMap::Outpost);
    ui.pcons_step(&mut tree, 3, &[]);
    assert!(has_city(&ui), "shown in an outpost");
    assert!(ui.pcons.state.as_ref().unwrap().master(), "setting off");
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsOffMapChange), 1);
    ui.name_context.map = Some(MissionMap::Explorable);
    ui.pcons_step(&mut tree, 4, &[]);
    assert!(
        ui.pcons.state.as_ref().unwrap().master(),
        "the previous map was an outpost"
    );
    ui.name_context.map = Some(MissionMap::Loading);
    ui.pcons_step(&mut tree, 5, &[]);
    assert!(ui.pcons.state.as_ref().unwrap().master(), "still loading");
    ui.name_context.map = Some(MissionMap::Outpost);
    ui.pcons_step(&mut tree, 6, &[]);
    assert!(
        !ui.pcons.state.as_ref().unwrap().master(),
        "left an explorable area"
    );
}

/// Shift+click with "Shift + Click toggles category"
/// sets the whole category to the clicked pcon's new state; without
/// Shift, or with the setting off, one pcon. "Tick with pcons": an
/// outpost's master click also sends the party ready signal; off, none.
/// Fails when the category loop is dropped, or the tick is sent without its
/// setting.
#[test]
fn shift_click_takes_the_category_and_the_master_click_ticks() {
    use eden_client::session::flow::PartyCommand;
    /// The game's key code for Shift (`storage_click`).
    const SHIFT: u8 = 0x02;
    let mut tree = tree();
    let mut ui = armed(&mut tree);
    ui.options.set_pref(PrefId::Eden(EdenPref::PconsWindow), 1);
    ui.pcons_step(&mut tree, 1, &[]);
    let (master, cells) = ui.pcons.window.as_ref().unwrap().frames();
    let cell = |p: Pcon| cells.iter().find(|c| c.1 == PconSlot::Pcon(p)).unwrap().0;
    let mask = |ui: &WorldUi| ui.options.prefs().get(PrefId::Eden(EdenPref::PconsEnabled));
    // Shift held, the setting off: Grail alone.
    ui.held_mods.key(SHIFT, true);
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(cell(Pcon::Grail))));
    assert_eq!(mask(&ui), Pcon::Essence.bit() | Pcon::Grail.bit());
    // The setting on: Grail off takes the conset off.
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsShiftCategory), 1);
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(cell(Pcon::Grail))));
    assert_eq!(mask(&ui), 0);
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(cell(Pcon::Soup))));
    assert_eq!(
        mask(&ui),
        Pcon::Kabob.bit() | Pcon::Soup.bit() | Pcon::Salad.bit()
    );
    // Shift up: one pcon.
    ui.held_mods.key(SHIFT, false);
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(cell(Pcon::Soup))));
    assert_eq!(mask(&ui), Pcon::Kabob.bit() | Pcon::Salad.bit());
    // Tick with pcons.
    let ticks = |ui: &mut WorldUi| {
        ui.take_requests()
            .into_iter()
            .filter_map(|r| match r {
                WorldRequest::Party(PartyCommand::Signal(on)) => Some(on),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    ui.name_context.map = Some(MissionMap::Outpost);
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(master)));
    assert_eq!(ticks(&mut ui), Vec::<bool>::new(), "the setting off");
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsTickWithPcons), 1);
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(master)));
    assert_eq!(ticks(&mut ui), [false], "the master went off");
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(master)));
    assert_eq!(ticks(&mut ui), [true]);
    ui.name_context.map = Some(MissionMap::Explorable);
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(master)));
    assert_eq!(
        ticks(&mut ui),
        Vec::<bool>::new(),
        "not in an explorable area"
    );
    // Every change ticks, as
    // `SetEnabled`: the master on in an explorable area, then turned off
    // by "Disable on map change" on arriving in an outpost.
    assert!(ui.pcons_notify(eden_ui::game::Notify::Activated(master)));
    assert!(ui.pcons.state.as_ref().unwrap().master());
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsOffMapChange), 1);
    ui.name_context.map = Some(MissionMap::Outpost);
    ui.pcons_step(&mut tree, 2, &[]);
    assert!(!ui.pcons.state.as_ref().unwrap().master());
    assert_eq!(
        ticks(&mut ui),
        [false],
        "the map change's SetEnabled(false)"
    );
}

/// In Urgoz's Warren the window shows "Off @ end" and
/// "Off @ boss" with "Show auto disable pcons checkboxes", a box sets
/// its pref, and the final objective (`188 QuestGoalComplete` 357) turns
/// the master switch off with its setting on. The lunar skills' adds
/// are dropped from the buff feed with their setting. Fails when the boxes show
/// without the setting, or the goal is not routed to the elite area.
#[test]
fn urgoz_shows_the_auto_off_boxes_and_its_last_goal_turns_the_pcons_off() {
    use eden_client::timers::objectives::elite::map;
    use eden_link::game::{BuffAgentId, BuffMessage, ItemMessage, MissionMessage};
    let mut tree = tree();
    let mut ui = armed(&mut tree);
    ui.options.set_pref(PrefId::Eden(EdenPref::PconsWindow), 1);
    ui.set_mission(Some(map::URGOZS_WARREN));
    ui.name_context.map = Some(MissionMap::Explorable);
    ui.pcons_step(&mut tree, 1, &[]);
    let boxes = |ui: &WorldUi| ui.pcons.window.as_ref().unwrap().boxes();
    assert_eq!(boxes(&ui), [None, None], "the setting off");
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsShowAutoOff), 1);
    ui.pcons_step(&mut tree, 2, &[]);
    let [Some(end), Some(boss)] = boxes(&ui) else {
        panic!("both boxes in Urgoz's Warren");
    };
    assert!(ui.pcons_notify(eden_ui::game::Notify::CheckedOn(end)));
    assert!(ui.pcons_notify(eden_ui::game::Notify::CheckedOn(boss)));
    let on = |ui: &WorldUi, p| ui.options.prefs().get(PrefId::Eden(p)) != 0;
    assert!(on(&ui, EdenPref::PconsOffObjectives));
    assert!(on(&ui, EdenPref::PconsOffFinalRoom));
    ui.pcons.state.as_mut().unwrap().set_master(true);
    ui.pcons_item(&ItemMessage::Mission(MissionMessage::GoalComplete {
        id: 356,
    }));
    assert!(ui.pcons.state.as_ref().unwrap().master(), "another goal");
    ui.pcons_item(&ItemMessage::Mission(MissionMessage::GoalComplete {
        id: 357,
    }));
    assert!(!ui.pcons.state.as_ref().unwrap().master(), "Urgoz's goal");
    // The lunar skills.
    let me = BuffAgentId(1);
    let lucky = BuffMessage::TargetAdd {
        agent: me,
        source: me,
        skill: 1927,
        level: 0,
        buff_id: 1,
    };
    let other = BuffMessage::TargetAdd {
        agent: me,
        source: me,
        skill: 2522,
        level: 0,
        buff_id: 2,
    };
    assert_eq!(
        ui.pcons_hide_lunar(&[lucky, other]),
        None,
        "the setting off"
    );
    ui.options
        .set_pref(PrefId::Eden(EdenPref::PconsHideLunarSkills), 1);
    assert_eq!(ui.pcons_hide_lunar(&[lucky, other]), Some(vec![other]));
}

/// Catches every character's pcon set lost at a map change to a file that did
/// not read; and the sets not taken in once it reads.
///
/// Fails if the write does not ask `Held`.
#[test]
fn an_unreadable_slots_file_is_kept_and_taken_in_once_it_reads() {
    use eden_base::account_store::TEST_ROOT;

    use eden_base::account_store::set_test_root;
    let dir = set_test_root("pcons-held");
    let path = super::by_character_path().expect("the test's");
    let mask = PrefId::Eden(EdenPref::PconsEnabled);
    let world = || {
        let mut ui = WorldUi::default();
        ui.account_inv.set_character("Alpha");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PconsByCharacter), 1);
        ui
    };
    let mut ui = world();
    ui.options.set_pref(mask, 5);
    ui.pcons_by_character();
    let good = std::fs::read(&path).expect("an absent file is created");

    let bad = b"eden-pcons-by-character";
    std::fs::write(&path, bad).expect("write");
    let mut ui = world();
    ui.options.set_pref(mask, 2);
    ui.pcons_by_character();
    assert_eq!(std::fs::read(&path).expect("read"), bad);

    std::fs::write(&path, &good).expect("write");
    ui.options.set_pref(mask, 3);
    ui.pcons_by_character();
    ui.pcons_by_character();
    assert_eq!(ui.options.pref(mask), 5, "the file's set");
    assert_eq!(std::fs::read(&path).expect("read"), good);
    TEST_ROOT.set(None);
    let _ = std::fs::remove_dir_all(&dir);
}
