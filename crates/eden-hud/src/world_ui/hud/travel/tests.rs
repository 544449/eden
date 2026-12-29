use eden_client::chat::{ChatUnits, CommType};
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::travel::{self, Here};
use eden_client::ui_strings::{Language, StringService};
use eden_ui::game::widgets::drop_list::DropList;
use eden_ui::game::{Notify, Resources, Tree};

use super::TpMaps;
use crate::world_ui::WorldUi;
use crate::world_ui::test_support::on_1280x800 as tree;
use crate::world_ui::test_support::tables;
use eden_ui::game::test_support::stepped_resources as res;

/// Kamadan, a default destination.
const KAMADAN: u32 = 449;
/// Gadd's Encampment, another.
const GADDS: u32 = 638;

/// In Kamadan, America English.
const HERE: Here = Here {
    mission: KAMADAN,
    outpost: true,
    district: (0, 0),
};

fn frame(
    ui: &mut WorldUi,
    tree: &mut Tree,
    res: &mut Resources,
    unlocked: &dyn Fn(u32) -> bool,
) -> Vec<ItemOrder> {
    let mut service = StringService::unavailable();
    ui.travel_frame_in(
        tree,
        res,
        &mut service,
        (Some(HERE), unlocked, None),
        &tables(),
    )
}

/// The button of destination `mission`.
fn button(ui: &WorldUi, mission: u32) -> eden_ui::game::FrameId {
    let w = ui.hud.travel.window.as_ref().expect("open");
    w.destinations()
        .iter()
        .find(|&&(_, m)| m == mission)
        .map(|&(b, _)| b)
        .expect("a destination")
}

/// A click on a Completion map travels once, in the current district: to the
/// map itself when it is unlocked, else to the nearest unlocked outpost;
/// nothing goes out with none unlocked or from that outpost. The playing
/// character chosen in the window is the same; another one sends no travel.
/// **Fails if** a locked map is travelled to, or the wrong character's click
/// moves the playing one.
#[test]
fn a_completion_map_travels_near() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    ui.account_inv.set_character("Synthetic Alpha");
    let none: [ItemOrder; 0] = [];
    let mut sent = |ui: &mut WorldUi, unlocked: &dyn Fn(u32) -> bool| {
        let orders = frame(ui, &mut tree, &mut res, unlocked);
        assert_eq!(frame(ui, &mut tree, &mut res, unlocked), none, "once");
        orders
    };
    ui.test_click_map(638, None);
    assert_eq!(sent(&mut ui, &|_| true), [travel(638, 0, 0, 0)]);
    ui.test_click_map(638, Some("Synthetic Alpha"));
    assert_eq!(sent(&mut ui, &|m| m == 640), [travel(640, 0, 0, 0)]);
    ui.test_click_map(638, None);
    assert_eq!(sent(&mut ui, &|_| false), none, "nothing unlocked");
    ui.test_click_map(KAMADAN, None);
    assert_eq!(sent(&mut ui, &|_| true), none, "already there");
    ui.test_click_map(638, Some("Synthetic Bravo"));
    assert_eq!(sent(&mut ui, &|_| true), none, "another character's");
}

/// Hidden by default and opened by its switch; nothing goes out
/// without a click; a click on a destination sends the client's own
/// `CtoS 177` once, in the chosen district (Europe French: `2`, `2`); a
/// locked map and the outpost the player is in send nothing; the close
/// box turns the switch off.
///
/// Fails when the click is sent with district 0 / language 0 (no list read), or
/// a click on a locked map is sent.
#[test]
fn a_click_sends_one_travel_and_nothing_else_does() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let all = |_: u32| true;
    let none: [ItemOrder; 0] = [];
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none);
    assert!(ui.hud.travel.window.is_none(), "hidden by default");
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelWindow), 1);
    for _ in 0..3 {
        assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none, "no click");
    }
    let district = ui.hud.travel.window.as_ref().expect("open").district;
    if let Some(d) = tree.control_mut::<DropList>(district) {
        d.set_selected(5);
    }
    let gadds = button(&ui, GADDS);
    assert!(ui.hud.on_notify(&mut tree, Notify::Activated(gadds), None));
    let sent = frame(&mut ui, &mut tree, &mut res, &all);
    assert_eq!(
        sent,
        [ItemOrder::Game(GameOrder::TravelMission {
            mission: 638,
            territory: 2,
            district: 0,
            language: 2,
            flag: 1,
        })]
    );
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none, "once");
    // Locked: nothing.
    let not_gadds = |m: u32| m != GADDS;
    assert!(ui.hud.on_notify(&mut tree, Notify::Activated(gadds), None));
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &not_gadds), none);
    // Already there (Kamadan, Current = America English): nothing.
    if let Some(d) = tree.control_mut::<DropList>(district) {
        d.set_selected(0);
    }
    let kamadan = button(&ui, KAMADAN);
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::Activated(kamadan), None)
    );
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none);
    // The switch off closes it.
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelWindow), 0);
    frame(&mut ui, &mut tree, &mut res, &all);
    assert!(ui.hud.travel.window.is_none());
}

/// "Close on travel" turns the window's switch off once a
/// travel goes (not when nothing goes); a Zaishen button sends its
/// `/tp zb`, and with the switch off the window has none. Fails without
/// `close_on_travel`, or when the Zaishen words are not taken.
#[test]
fn close_on_travel_and_the_zaishen_buttons() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let all = |_: u32| true;
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelWindow), 1);
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelCloseOnTravel), 1);
    frame(&mut ui, &mut tree, &mut res, &all);
    let zaishen = ui
        .hud
        .travel
        .window
        .as_ref()
        .expect("open")
        .zaishen()
        .to_vec();
    assert_eq!(zaishen.len(), 4, "shown by default");
    // Already in Kamadan: nothing goes, the window stays.
    let kamadan = button(&ui, KAMADAN);
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::Activated(kamadan), None)
    );
    assert!(
        frame(&mut ui, &mut tree, &mut res, &all).is_empty(),
        "expected none"
    );
    assert!(ui.options.pref(PrefId::Eden(EdenPref::TravelWindow)) != 0);
    // Zaishen Bounty: `/tp zb`, the giver's outpost.
    assert!(
        ui.hud
            .on_notify(&mut tree, Notify::Activated(zaishen[0]), None)
    );
    let sent = frame(&mut ui, &mut tree, &mut res, &all);
    let giver = eden_client::daily_quests::Kind::ZaishenBounty
        .giver(true)
        .expect("a giver");
    assert!(
        matches!(sent.as_slice(), [ItemOrder::Game(GameOrder::TravelMission { mission, .. })]
            if u32::from(*mission) == giver),
        "{sent:?}"
    );
    assert_eq!(
        ui.options.pref(PrefId::Eden(EdenPref::TravelWindow)),
        0,
        "closed"
    );
    frame(&mut ui, &mut tree, &mut res, &all);
    assert!(ui.hud.travel.window.is_none());
    // The switch off: no Zaishen buttons.
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelZaishenButtons), 0);
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelWindow), 1);
    frame(&mut ui, &mut tree, &mut res, &all);
    assert!(
        ui.hud
            .travel
            .window
            .as_ref()
            .expect("open")
            .zaishen()
            .is_empty(),
        "the Zaishen buttons are off"
    );
}

fn travel(mission: u16, territory: u8, district: u16, language: u8) -> ItemOrder {
    ItemOrder::Game(GameOrder::TravelMission {
        mission,
        territory,
        district,
        language,
        flag: 1,
    })
}

/// The window's buttons are the Options list's, read
/// live (an edit opens the window again with the new buttons), and a
/// destination with its own district (Europe Italian, 3) travels there
/// whatever the window's list says. Fails when the window opens with the
/// defaults (no 642 button), or the destination's district is not read.
#[test]
fn the_destinations_are_the_lists() {
    use eden_client::qol::lists::ListId;
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let all = |_: u32| true;
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelWindow), 1);
    frame(&mut ui, &mut tree, &mut res, &all);
    let row = |cells: [&str; 3]| cells.iter().map(|&c| c.to_owned()).collect::<Vec<_>>();
    ui.options.set_list(
        ListId::TravelDestinations,
        vec![row(["642", "6", "3"]), row(["138", "0", "0"])],
    );
    frame(&mut ui, &mut tree, &mut res, &all);
    let maps: Vec<u32> = ui
        .hud
        .travel
        .window
        .as_ref()
        .expect("open")
        .destinations()
        .iter()
        .map(|&(_, m)| m)
        .collect();
    assert_eq!(maps, [642, 138]);
    let eotn = button(&ui, 642);
    assert!(ui.hud.on_notify(&mut tree, Notify::Activated(eotn), None));
    // Europe Italian: territory 2, language 4, district 3.
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(642, 2, 3, 4)]
    );
    let toa = button(&ui, 138);
    assert!(ui.hud.on_notify(&mut tree, Notify::Activated(toa), None));
    // Current: here's, America English.
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(138, 0, 0, 0)]
    );
}

/// `/tp` goes with the window hidden, through the
/// Options aliases (a user alias in Europe German, `toa`), a district
/// suffix (`ae1`), and `/tp fav2` (the second user destination); the
/// player's typed line only. Fails when the aliases list is not read (the user
/// alias).
#[test]
fn tp_travels_by_the_aliases() {
    use eden_client::qol::lists::ListId;
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let all = |_: u32| true;
    let words = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let none: [ItemOrder; 0] = [];
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none);
    let mut rows = eden_client::qol::lists::defaults(ListId::TravelAliases);
    rows.push(
        ["mine", "638", "5", "0"]
            .iter()
            .map(|&c| c.to_owned())
            .collect(),
    );
    ui.options.set_list(ListId::TravelAliases, rows);
    ui.qol_tp_command(&words("mine"));
    // Europe German: territory 2, language 3.
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(638, 2, 0, 3)]
    );
    ui.qol_tp_command(&words("toa ae1"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(138, 0, 1, 0)]
    );
    ui.qol_tp_command(&words("fav2"));
    // The second default destination, Domain of Anguish, Current.
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(474, 0, 0, 0)]
    );
    ui.qol_tp_command(&words("kamadan"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        none,
        "the names have not landed"
    );
}

fn area(map: u32, name: &str) -> travel::SearchArea {
    travel::SearchArea {
        map,
        name: name.into(),
        outpost: true,
    }
}

/// `/tp <name>` waits for the names, then travels to
/// `FindMatchingMapVec`'s pick in the typed district (of two prefixes
/// the smaller name); an unknown name sends nothing. Fails when the search's
/// district is dropped (Current).
#[test]
fn tp_by_name_travels_once_the_names_land() {
    /// GWCA `Vizunah_Square_Local_Quarter_outpost` / `..._Foreign_...`.
    const VIZUNAH_LOCAL: u16 = 291;
    const VIZUNAH_FOREIGN: u32 = 292;
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let all = |_: u32| true;
    let words = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let none: [ItemOrder; 0] = [];
    // The lists' keys, one whose name never lands here: without them the
    // keys come from this machine's game executable (`exe_tables`), and with no
    // readable exe the lists build empty, ending the search at once.
    ui.hud.travel.areas.keys = Some([
        Vec::new(),
        vec![(GADDS, eden_client::ui_strings::StringKey::Id(1), true)],
    ]);
    ui.qol_tp_command(&words("Gadd's ae1"));
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none, "pending");
    ui.hud.travel.areas.ready[1] = Some(vec![
        area(GADDS, "gadds encampment"),
        area(u32::from(VIZUNAH_LOCAL), "vizunah square local quarter"),
        area(VIZUNAH_FOREIGN, "vizunah square foreign quarter"),
    ]);
    // America 1: territory 0, language 0, district 1.
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(638, 0, 1, 0)]
    );
    // Two prefixes: the smaller name; a longer query: the other.
    ui.qol_tp_command(&words("vizunah sq"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(292, 0, 0, 0)]
    );
    ui.qol_tp_command(&words("vizunah square l"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(VIZUNAH_LOCAL, 0, 0, 0)]
    );
    ui.qol_tp_command(&words("nowhere"));
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none);
    // Names read in the other language are dropped (the
    // "Use English map names" switch turned): built again.
    ui.hud.travel.areas.ready_english = Some(true);
    ui.qol_tp_command(&words("gadds"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        none,
        "built again"
    );
    assert!(ui.hud.travel.areas.ready[1].is_none());
    // Off, English is never searched (here: no English row either way).
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelSearchEnglish), 0);
    frame(&mut ui, &mut tree, &mut res, &all);
    assert_eq!(ui.hud.travel.areas.ready_english, Some(false));
}

/// `/tp quest` travels to the active quest's `mapTo`
/// (nothing without one), `/tp nick` to Nicholas's map this week,
/// `/tp outpost` to the outpost nearest the player's spot; `gh` and
/// `stop` go to the maps. Fails when `/tp quest` reads no active quest.
#[test]
fn tp_words_travel_near_their_maps() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let all = |_: u32| true;
    let words = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let none: [ItemOrder; 0] = [];
    ui.qol_tp_command(&words("quest"));
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none, "no quest");
    ui.hud.quests.test_add_active(7, 638);
    ui.qol_tp_command(&words("quest"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(638, 0, 0, 0)]
    );
    let now = 1_750_000_000;
    let nick = eden_client::daily_quests::Kind::Nicholas.quest(now).map;
    ui.qol_tp_command_at(&words("nick"), now);
    let sent = frame(&mut ui, &mut tree, &mut res, &all);
    assert_eq!(
        sent,
        [travel(u16::try_from(nick).unwrap_or(0), 0, 0, 0)],
        "every map an outpost here"
    );
    // `outpost`: nothing without the player's spot; with it, the
    // nearest (every label at one point: the first).
    ui.qol_tp_command(&words("outpost"));
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none, "no spot");
    ui.qol_tp_command(&words("outpost"));
    let mut service = StringService::unavailable();
    let sent = ui.travel_frame_in(
        &mut tree,
        &mut res,
        &mut service,
        (Some(HERE), &all, Some([100.0, 100.0])),
        &tables(),
    );
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(ui.take_tp_maps(), TpMaps::default());
    ui.qol_tp_command(&words("gh"));
    ui.qol_tp_command(&words("stop"));
    assert_eq!(
        ui.take_tp_maps(),
        TpMaps {
            guild_hall: true,
            stop: true
        }
    );
    assert_eq!(ui.take_tp_maps(), TpMaps::default(), "once");
}

/// `/tp zm` and `/tp zb` travel to the Great Temple of
/// Balthazar once it is unlocked, else Embark Beach; `/tp zv` always to
/// Embark Beach (`GetQuestGiverOutpost`). Fails when `giver` is called with
/// `true` regardless.
#[test]
fn tp_daily_words_travel_to_the_quest_giver() {
    use eden_client::daily_quests::map::{EMBARK_BEACH, GREAT_TEMPLE_OF_BALTHAZAR};
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let words = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let id = |m: u32| u16::try_from(m).unwrap_or(0);
    let all = |_: u32| true;
    let no_gtob = |m: u32| m != GREAT_TEMPLE_OF_BALTHAZAR;
    ui.qol_tp_command(&words("zm"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(id(GREAT_TEMPLE_OF_BALTHAZAR), 0, 0, 0)]
    );
    ui.qol_tp_command(&words("zb"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &no_gtob),
        [travel(id(EMBARK_BEACH), 0, 0, 0)]
    );
    ui.qol_tp_command(&words("zv"));
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(id(EMBARK_BEACH), 0, 0, 0)]
    );
}

/// With today's bounty in the log (its coded name at the
/// bounty location), `/tp zb` goes to the nearest outpost to its `map_to`
/// (every map an outpost here: the map), Embark Beach swapped for the
/// Great Temple; a vanquish at the bounty location is not today's
/// vanquish, so `/tp zv` still goes to the giver. Fails on the giver despite
/// the quest in the log, Embark Beach kept, or the location not checked.
#[test]
fn tp_daily_words_with_the_quest_in_the_log_travel_near_its_map() {
    use eden_client::daily_quests::map::{EMBARK_BEACH, GREAT_TEMPLE_OF_BALTHAZAR};
    use eden_client::daily_quests::{Kind, Name, coded_name, data::enc};
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let words = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let id = |m: u32| u16::try_from(m).unwrap_or(0);
    let all = |_: u32| true;
    let now = 1_793_448_000;
    let bounty = Kind::ZaishenBounty.quest(now);
    let name = match bounty.name {
        Name::Map => vec![0x1234],
        other => coded_name(other).expect("codes"),
    };
    ui.hud
        .quests
        .test_add_daily(3, (enc::ZAISHEN_BOUNTY, &name), id(bounty.map));
    ui.qol_tp_command_at(&words("zb"), now);
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(id(bounty.map), 0, 0, 0)]
    );
    ui.hud
        .quests
        .test_add_daily(3, (enc::ZAISHEN_BOUNTY, &name), id(EMBARK_BEACH));
    ui.qol_tp_command_at(&words("zb"), now);
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(id(GREAT_TEMPLE_OF_BALTHAZAR), 0, 0, 0)]
    );
    let vanquish = Kind::ZaishenVanquish.quest(now);
    ui.hud
        .quests
        .test_add_daily(4, (enc::ZAISHEN_BOUNTY, &[0x4321]), id(vanquish.map));
    ui.qol_tp_command_at(&words("zv"), now);
    assert_eq!(
        frame(&mut ui, &mut tree, &mut res, &all),
        [travel(id(EMBARK_BEACH), 0, 0, 0)]
    );
}

/// A searchable name that failed for good searches as empty: the list is
/// ready once every other name has landed. Fails if a failed name counts as
/// pending: the list is never ready and `/tp <name>` never answers.
#[test]
fn a_failed_name_does_not_hold_the_search_list_back() {
    use eden_client::ui_art::RichText;
    use eden_client::ui_strings::{Landed, StringError, StringKey, UiText};
    let mut res = res();
    let (kept, failed) = (StringKey::Id(0x10), StringKey::Id(0x11));
    let mut lists = super::SearchLists {
        keys: Some([vec![(1, kept, true), (2, failed, true)], Vec::new()]),
        ..super::SearchLists::default()
    };
    assert!(lists.names(&mut res, true, false).is_none(), "asked");
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: kept,
        epoch,
        result: Ok(std::sync::Arc::new(UiText::from_rich(RichText::plain(
            "Kamadan",
        )))),
    });
    res.strings().land(Landed {
        key: failed,
        epoch,
        result: Err(StringError::Absent),
    });
    assert_eq!(
        lists
            .names(&mut res, true, false)
            .map(|(areas, _)| areas.len()),
        Some(2)
    );
}

/// A mission table whose row `i` is named `0x1000 + i`.
fn missions() -> eden_client::ui_missions::MissionNames {
    use eden_client::ui_missions::{MissionNames, NAME_ID_OFFSET, STRIDE};
    let mut bytes = Vec::new();
    for i in 0..900_u32 {
        let mut row = vec![0_u8; STRIDE];
        row[NAME_ID_OFFSET..NAME_ID_OFFSET + 4]
            .copy_from_slice(&0x1000_u32.saturating_add(i).to_le_bytes());
        bytes.extend_from_slice(&row);
    }
    MissionNames::from_rows(&bytes).expect("rows")
}

/// `refusal`'s line for `map`, as [`missions`] names it.
fn refusal_line(refusal: travel::Refusal, map: u32) -> ChatUnits {
    let line = refusal.line(Some(0x1000_u32.saturating_add(map)), Language(0));
    ChatUnits::from_wire(line.expect("a line"))
}

/// A refused travel writes one line on GWToolbox's channel and sends nothing,
/// whoever asked: `/tp`, a Completion map, the window's button. A travel that
/// goes writes none, nor does one asked while loading.
/// **Fails if** a route refuses silently, names another map or writes twice.
#[test]
fn a_refused_travel_writes_its_line() {
    use travel::Refusal::{AlreadyThere, Locked, NoOutpost};
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    ui.hud.travel.missions = Some(missions());
    let words = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let none: [ItemOrder; 0] = [];
    let all = |_: u32| true;
    let locked = |_: u32| false;
    let mut want: Vec<ChatUnits> = Vec::new();
    let lines = |ui: &WorldUi| ui.chat.queued_texts();

    // A travel that goes.
    ui.test_click_map(GADDS, None);
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all).len(), 1);
    assert_eq!(lines(&ui), want, "no line for a travel");

    // The Completion click.
    ui.test_click_map(GADDS, None);
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &locked), none);
    want.push(refusal_line(NoOutpost, GADDS));
    assert_eq!(lines(&ui), want, "Completion, none near");
    ui.test_click_map(KAMADAN, None);
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none);
    want.push(refusal_line(AlreadyThere, KAMADAN));
    assert_eq!(lines(&ui), want, "Completion, already there");

    // `/tp`: a map near the player's spot, and a quest's.
    ui.qol_tp_command(&words("outpost"));
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &locked), none);
    want.push(refusal_line(NoOutpost, KAMADAN));
    assert_eq!(lines(&ui), want, "/tp, none near the player");
    ui.hud.quests.test_add_active(7, 449);
    ui.qol_tp_command(&words("quest"));
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none);
    want.push(refusal_line(AlreadyThere, KAMADAN));
    assert_eq!(lines(&ui), want, "/tp, already there");

    // The window's buttons.
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelWindow), 1);
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), none);
    #[allow(clippy::type_complexity, reason = "the test's table of three columns")]
    let buttons: [(u32, &dyn Fn(u32) -> bool, travel::Refusal); 2] =
        [(GADDS, &locked, Locked), (KAMADAN, &all, AlreadyThere)];
    for (map, unlocked, refusal) in buttons {
        let b = button(&ui, map);
        assert!(ui.hud.on_notify(&mut tree, Notify::Activated(b), None));
        assert_eq!(frame(&mut ui, &mut tree, &mut res, unlocked), none);
        assert_eq!(frame(&mut ui, &mut tree, &mut res, unlocked), none);
        want.push(refusal_line(refusal, map));
        assert_eq!(lines(&ui), want, "the window's button, once");
    }

    // While loading: nothing, silently.
    ui.test_click_map(GADDS, None);
    let mut service = StringService::unavailable();
    let sent = ui.travel_frame_in(
        &mut tree,
        &mut res,
        &mut service,
        (None, &all, None),
        &tables(),
    );
    assert_eq!(sent, none);
    assert_eq!(lines(&ui), want, "loading");
    assert!(
        ui.chat
            .queued_channels()
            .iter()
            .all(|&c| c == CommType::Type4.wire())
    );
}

/// `/tp` with no argument, an unknown favourite and an unknown outpost each
/// write GWToolbox's error once and send nothing; a known name writes none.
/// **Fails if** one is silent, or the outpost's line lacks the typed words.
#[test]
fn a_bad_tp_word_writes_its_error() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut ui = WorldUi::default();
    let all = |_: u32| true;
    let words = |l: &str| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    ui.hud.travel.areas.keys = Some([Vec::new(), Vec::new()]);
    ui.hud.travel.areas.ready[1] = Some(vec![area(GADDS, "gadds encampment")]);
    ui.hud.travel.areas.ready_english = Some(false);
    ui.set_option_pref(PrefId::Eden(EdenPref::TravelSearchEnglish), 0);
    ui.qol_tp_command(&words("gadds"));
    assert_eq!(frame(&mut ui, &mut tree, &mut res, &all).len(), 1);
    assert_eq!(ui.chat.queued(), 0, "a known one");
    let line = |text: &str| {
        let units = eden_client::qol::lines::literal_body(text);
        ChatUnits::from_wire(units.expect("a literal"))
    };
    let mut want = Vec::new();
    let favourite = "[Error] Did not recognize favourite";
    for (typed, text) in [
        ("", "[Error] Please provide an argument"),
        ("favx", favourite),
        ("fav999", favourite),
        (
            "The No Where",
            "[Error] Did not recognize outpost 'the no where'",
        ),
    ] {
        ui.qol_tp_command(&words(typed));
        for _ in 0..2 {
            assert_eq!(frame(&mut ui, &mut tree, &mut res, &all), []);
        }
        want.push(line(text));
        assert_eq!(ui.chat.queued_texts(), want, "{typed}");
    }
    assert_eq!(ui.chat.queued_channels(), [CommType::Type4.wire(); 4]);
}

/// The quest travels the maps refused write the same lines. **Fails if**
/// they are dropped or name another map.
#[test]
fn a_refused_quest_travel_writes_its_line() {
    use travel::Refusal::{AlreadyThere, NoOutpost};
    let mut ui = WorldUi::default();
    ui.hud.travel.missions = Some(missions());
    ui.travels_refused(vec![(NoOutpost, GADDS), (AlreadyThere, KAMADAN)]);
    let want = [
        refusal_line(NoOutpost, GADDS),
        refusal_line(AlreadyThere, KAMADAN),
    ];
    assert_eq!(ui.chat.queued_texts(), want);
}
