//! `DailyQuestsWindow.cpp`'s rules.
#![allow(clippy::cast_possible_truncation, reason = "map ids that fit a u16")]

use super::{
    DATE_PX, DEFAULT_DAYS, Day, Kind, Name, Quest, SECONDS_PER_DAY, SECONDS_PER_WEEK, Shown,
    Target, alert_line, civil, coded_name, columns, data, day, gift_name, is_pre_searing,
    is_zm_outpost, map, targets, unix_of_filetime, zm_alert,
};

/// 2026-10-31 12:00 UTC.
const NOW: i64 = 1_793_448_000;

/// The rotation lengths and periods are GWToolbox's (`ZAISHEN_BOUNTY_COUNT`
/// … 32–41, `SECONDSINAWEEK`), and each table's first and last entries are
/// its rows.
#[test]
fn the_tables_are_gwtoolbox_s() {
    let counts = [
        (Kind::ZaishenMission, 69),
        (Kind::ZaishenBounty, 66),
        (Kind::ZaishenCombat, 28),
        (Kind::ZaishenVanquish, 136),
        (Kind::Wanted, 21),
        (Kind::Nicholas, 137),
        (Kind::WeeklyPve, 9),
        (Kind::WeeklyPvp, 6),
        (Kind::Vanguard, 9),
        (Kind::Sandford, 52),
    ];
    for (k, n) in counts {
        assert_eq!(k.count(), n, "{k:?}");
    }
    assert_eq!(Kind::Nicholas.period(), SECONDS_PER_WEEK);
    assert_eq!(Kind::WeeklyPvp.period(), SECONDS_PER_WEEK);
    assert_eq!(Kind::ZaishenBounty.period(), SECONDS_PER_DAY);
    // Augury Rock first, The Frost Gate last.
    assert_eq!(data::ZAISHEN_MISSION[0], Quest::map(119));
    assert_eq!(data::ZAISHEN_MISSION[68], Quest::map(21));
    assert_eq!(
        data::ZAISHEN_BOUNTY[0],
        Quest::literal(443, "Droajam, Mage of the Sands")
    );
    assert_eq!(data::ZAISHEN_BOUNTY[65], Quest::literal(64, "Verata"));
    assert_eq!(
        data::ZAISHEN_COMBAT[27],
        Quest::coded(71, data::enc::ALLIANCE_BATTLES)
    );
    assert_eq!(data::NICHOLAS[0].map, 101);
    assert_eq!(data::NICHOLAS[0].quantity, 3);
    assert_eq!(data::NICHOLAS[0].item, data::enc::RED_IRIS_FLOWERS);
    assert_eq!(data::WANTED[0], Quest::literal(0, "Justiciar Kimii"));
    assert_eq!(data::VANGUARD[8], Quest::literal(0, "Footman Tate"));
    assert_eq!(
        data::WEEKLY_BONUS_PVE[5],
        Quest::coded(0, data::enc::ZAISHEN_MISSION_BONUS)
    );
}

/// `Get…Idx`: whole periods since the epoch, modulo the length; the
/// rollover is the next period's start.
#[test]
fn the_index_counts_periods_from_the_epoch() {
    let k = Kind::ZaishenMission;
    let e = k.epoch();
    assert_eq!(k.index(e), 0);
    assert_eq!(k.index(e + SECONDS_PER_DAY - 1), 0);
    assert_eq!(k.index(e + SECONDS_PER_DAY), 1);
    assert_eq!(k.index(e + 69 * SECONDS_PER_DAY), 0, "wraps");
    assert_eq!(k.rollover(e + 5), e + SECONDS_PER_DAY);
    // 2026-10-31 12:00 UTC: entry 62, Zaishen Mission at map 494.
    assert_eq!(k.index(NOW), 62);
    assert_eq!(k.quest(NOW), Quest::map(494));
    let n = Kind::Nicholas;
    assert_eq!(n.index(n.epoch() + SECONDS_PER_WEEK + 3), 1);
    assert_eq!(
        n.quest(n.epoch()).name,
        Name::Gift {
            item: data::enc::RED_IRIS_FLOWERS,
            quantity: 3
        }
    );
    assert_eq!(n.quest(n.epoch()).map, 101);
    // The weekly bonuses share their epoch.
    let w = Kind::WeeklyPve;
    assert_eq!(w.index(w.epoch() + 2 * SECONDS_PER_WEEK), 2);
    assert_eq!(Kind::WeeklyPvp.index(w.epoch() + 7 * SECONDS_PER_WEEK), 1);
}

/// `Draw`'s columns: post-Searing the eight in order (a switch drops its
/// column), the pre-Searing two after them with "other"; pre-Searing the
/// two first.
#[test]
fn the_columns_follow_the_switches_and_the_searing() {
    let all = Shown::default();
    let post = columns(&all, false, false);
    assert_eq!(
        post,
        [
            Kind::ZaishenMission,
            Kind::ZaishenBounty,
            Kind::ZaishenCombat,
            Kind::ZaishenVanquish,
            Kind::Wanted,
            Kind::Nicholas,
            Kind::WeeklyPve,
            Kind::WeeklyPvp,
        ]
    );
    let no_combat = Shown {
        combat: false,
        ..Shown::default()
    };
    assert!(!columns(&no_combat, false, false).contains(&Kind::ZaishenCombat));
    assert_eq!(columns(&all, true, false), [Kind::Vanguard, Kind::Sandford]);
    let pre_other = columns(&all, true, true);
    assert_eq!(pre_other.len(), 10);
    assert_eq!(pre_other[..2], [Kind::Vanguard, Kind::Sandford]);
    let post_other = columns(&all, false, true);
    assert_eq!(post_other[8..], [Kind::Vanguard, Kind::Sandford]);
    // GWToolbox's widths.
    assert_eq!(DATE_PX, 120);
    assert_eq!(Kind::ZaishenCombat.width_px(), 135);
    assert_eq!(Kind::WeeklyPve.width_px(), 145);
    assert_eq!(DEFAULT_DAYS, 90);
}

/// The context menu's travel: today's Zaishen quest at its giver (the
/// Great Temple once unlocked, else Embark Beach; vanquishes Embark Beach;
/// Wanted Lion's Arch); another day's nothing; with the quest in the log
/// its map's nearest outpost first; Nicholas his map's nearest outpost; the
/// bonuses and pre-Searing rows nothing.
#[test]
fn a_click_travels_as_gwtoolbox_s_menu() {
    let tomorrow = NOW + SECONDS_PER_DAY;
    assert_eq!(
        targets(Kind::ZaishenMission, NOW, NOW, false, true),
        [Target::Giver(map::GREAT_TEMPLE_OF_BALTHAZAR)]
    );
    assert_eq!(
        targets(Kind::ZaishenBounty, NOW, NOW, false, false),
        [Target::Giver(map::EMBARK_BEACH)]
    );
    assert_eq!(
        targets(Kind::ZaishenVanquish, NOW, NOW, false, true),
        [Target::Giver(map::EMBARK_BEACH)]
    );
    assert_eq!(
        targets(Kind::Wanted, NOW, NOW, false, true),
        [Target::Giver(map::LIONS_ARCH)]
    );
    assert!(
        targets(Kind::ZaishenMission, tomorrow, NOW, false, true).is_empty(),
        "no target tomorrow"
    );
    assert_eq!(
        targets(Kind::ZaishenMission, NOW, NOW, true, true),
        [
            Target::Nearest(494),
            Target::Giver(map::GREAT_TEMPLE_OF_BALTHAZAR)
        ]
    );
    let nick = Kind::Nicholas.quest(tomorrow).map;
    assert_eq!(
        targets(Kind::Nicholas, tomorrow, NOW, false, true),
        [Target::Nearest(nick)]
    );
    for k in [
        Kind::WeeklyPve,
        Kind::WeeklyPvp,
        Kind::Vanguard,
        Kind::Sandford,
    ] {
        assert!(targets(k, NOW, NOW, false, true).is_empty(), "{k:?}");
    }
}

/// `OnMapLoaded_CheckZaishenMission`: on, an outpost, not pre-Searing, at
/// today's mission or a joint mission's entry outposts.
#[test]
fn the_zaishen_mission_alert_is_gwtoolbox_s() {
    // A day whose mission is Vizunah Square (entry 45).
    let k = Kind::ZaishenMission;
    let viz = k.epoch() + 45 * SECONDS_PER_DAY + 10;
    assert_eq!(k.quest(viz).map, map::VIZUNAH_SQUARE_MISSION);
    assert_eq!(
        zm_alert(true, true, false, map::VIZUNAH_LOCAL, viz),
        Some(map::VIZUNAH_SQUARE_MISSION)
    );
    assert_eq!(
        zm_alert(true, true, false, map::VIZUNAH_FOREIGN, viz),
        Some(map::VIZUNAH_SQUARE_MISSION)
    );
    assert_eq!(zm_alert(false, true, false, map::VIZUNAH_LOCAL, viz), None);
    assert_eq!(zm_alert(true, false, false, map::VIZUNAH_LOCAL, viz), None);
    assert_eq!(zm_alert(true, true, true, map::VIZUNAH_LOCAL, viz), None);
    assert_eq!(zm_alert(true, true, false, map::CAVALON, viz), None);
    assert!(is_zm_outpost(
        map::HOUSE_ZU_HELTZER,
        map::UNWAKING_WATERS_MISSION
    ));
    assert!(is_zm_outpost(494, 494));
    assert!(!is_zm_outpost(493, 494));
    assert!(is_pre_searing(Some(7)));
    assert!(!is_pre_searing(Some(2)));
    assert!(!is_pre_searing(None));
}

/// Nicholas's name: `0xa35` with the quantity and the item; the other
/// names terminated, a literal wrapped.
#[test]
fn the_names_are_gwtoolbox_s_coded_strings() {
    assert_eq!(
        gift_name(&[0x271e, 0xdbdf], 3),
        [0x0a35, 0x0101, 0x0103, 0x010a, 0x271e, 0xdbdf, 0x0001, 0]
    );
    assert_eq!(coded_name(Name::Map), None);
    assert_eq!(
        coded_name(Name::Coded(&[0x8103, 0x0ae9])),
        Some(vec![0x8103, 0x0ae9, 0])
    );
    assert_eq!(
        coded_name(Name::Literal("Urgoz")),
        Some(vec![0x108, 0x107, 0x55, 0x72, 0x67, 0x6f, 0x7a, 0x1, 0])
    );
}

/// The wiki's search name: a literal as it is, a map by its name id (none
/// without one), Nicholas's item without its count.
/// Catches the gift's "`n` `item`" searched for, or a string without its
/// terminator.
#[test]
fn the_wiki_name_is_the_english_name() {
    use super::{WikiName, wiki_name};
    let coded = |u: Vec<u16>| Some(WikiName::Coded(crate::ui_strings::WireText::from_wire(u)));
    assert_eq!(
        wiki_name(Name::Literal("Urgoz"), None),
        Some(WikiName::Text("Urgoz"))
    );
    assert_eq!(wiki_name(Name::Map, None), None);
    let mut map = eden_text::encode_u32(0x1234);
    map.push(0);
    assert_eq!(wiki_name(Name::Map, Some(0x1234)), coded(map));
    let gift = Name::Gift {
        item: &[0x271e, 0xdbdf],
        quantity: 3,
    };
    assert_eq!(wiki_name(gift, None), coded(vec![0x271e, 0xdbdf, 0]));
}

/// The alert's body: the template's literal halves around the map's coded
/// name, joined by `0x2`.
#[test]
fn the_alert_line_puts_the_map_where_the_template_says() {
    let lit = |s: &str| {
        let mut u = vec![0x108, 0x107];
        u.extend(s.encode_utf16());
        u.push(0x1);
        u
    };
    let mut want = lit("Today: ");
    want.push(0x2);
    want.extend(eden_text::encode_u32(0x1234));
    assert_eq!(alert_line("Today: %str1%", 0x1234), Some(want));
    let mut want = eden_text::encode_u32(0x1234);
    want.push(0x2);
    want.extend(lit(" heute"));
    assert_eq!(alert_line("%str1% heute", 0x1234), Some(want));
}

/// The rows' days: Today, Tomorrow, then the local date.
#[test]
fn the_rows_are_today_tomorrow_then_dates() {
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(civil(20_757), (2026, 10, 31));
    assert_eq!(civil(20_758), (2026, 11, 1));
    assert_eq!(civil(-1), (1969, 12, 31));
    assert_eq!(day(0, NOW), Day::Today);
    assert_eq!(day(1, NOW), Day::Tomorrow);
    assert_eq!(
        day(2, NOW + 2 * SECONDS_PER_DAY),
        Day::Date {
            year: 2026,
            month: 11,
            day: 2
        }
    );
    // 1970-01-01 as a FILETIME.
    assert_eq!(unix_of_filetime(116_444_736_000_000_000), 0);
}

/// `GetQuestByName` on coded forms. A bounty entry is found
/// at the bounty location by its coded name (a terminator on the log's copy
/// is ignored), not at another location; a map-named vanquish whose name
/// will not encode is found by `map_to` (Eden's fallback); Nicholas has
/// no location. The travel map swaps Embark Beach for the Great Temple.
/// Catches the location not checked, the terminator compared, no fallback, or
/// Embark Beach kept.
#[test]
fn a_daily_in_the_log_is_found_by_coded_name_then_map_to() {
    use super::{log_travel_map, quest_in_log};
    use crate::quest_log::Quest as LogQuest;
    let entry = |location: &[u16], name: Vec<u16>, map_to: u16| LogQuest {
        id: 1,
        log_state: 0,
        location: location.to_vec(),
        name,
        npc: Vec::new(),
        map_from: 0,
        marker: [f32::INFINITY; 2],
        map_to,
        description: Vec::new(),
        objectives: Vec::new(),
    };
    let bounty = Quest::literal(443, "Droajam, Mage of the Sands");
    let name = coded_name(bounty.name).expect("a literal codes");
    let none = |_: u32| None;
    let elsewhere = [entry(data::enc::ZAISHEN_COMBAT, name.clone(), 443)];
    assert!(quest_in_log(Kind::ZaishenBounty, bounty, &elsewhere, &none).is_none());
    let log = [
        entry(data::enc::ZAISHEN_COMBAT, name.clone(), 443),
        entry(data::enc::ZAISHEN_BOUNTY, name, map::EMBARK_BEACH as u16),
    ];
    let found = quest_in_log(Kind::ZaishenBounty, bounty, &log, &none).expect("in the log");
    assert_eq!(found.map_to, map::EMBARK_BEACH as u16);
    assert_eq!(
        log_travel_map(found.map_to),
        Some(map::GREAT_TEMPLE_OF_BALTHAZAR)
    );
    assert_eq!(log_travel_map(0), None);
    assert_eq!(log_travel_map(196), Some(196));
    let vanquish = Quest::map(196);
    let by_map = [entry(data::enc::ZAISHEN_VANQUISH, vec![0x1234], 196)];
    assert!(quest_in_log(Kind::ZaishenVanquish, vanquish, &by_map, &none).is_some());
    assert!(quest_in_log(Kind::Nicholas, vanquish, &by_map, &none).is_none());
}
