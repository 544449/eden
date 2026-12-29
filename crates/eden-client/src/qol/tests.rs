//! The QOL rules against synthetic input.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test fixtures"
)]

use super::attention::{Attention, FlashPrefs, pinged_name, sanitize_name, window_title};
use super::floaters::FloaterFilter;
use super::lines::{
    FriendNames, Instance, Line, LinePrefs, PartyWatch, friend_status, online_friend, party_line,
    player_joined, player_left,
};
use super::widgets::{
    WidgetPrefs, distance, distance_percent, distance_units, health_percent, health_points,
};
use super::*;
use crate::floaters::{FloaterType, NumberSpawn};
use crate::friends::{Friend, category, status};
use crate::ui_strings::Language;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Every switch and number row defaults as GWToolbox ships it
/// (`GameSettings.h`, `ItemTooltipModule.h`, `ChatSettings.h`,
/// `ClockWidget.h`, `ResignLogModule.h`; the widgets, clock, notepad, Enemy
/// Window and Bonds widget hidden, `ToolboxUIElement::visible = false`).
#[test]
fn every_switch_defaults_as_gwtoolbox_ships_it() {
    use super::clock::{ClockPrefs, StampPrefs};
    use crate::options::{EdenPref, PrefId};
    let prefs = OptionsPrefs::new();
    let p = QolPrefs::from_prefs(&prefs);
    assert!(p.window_title);
    assert_eq!(
        p.flash,
        FlashPrefs {
            zoning: false,
            cinematic: true,
            trade: true,
            name_ping: true,
        }
    );
    assert_eq!(p.health, WidgetPrefs::default());
    assert_eq!(p.distance, WidgetPrefs::default());
    assert_eq!(
        p.floaters,
        FloaterFilter {
            zero_experience: true,
            ..FloaterFilter::default()
        }
    );
    assert_eq!(
        p.lines,
        LinePrefs {
            friend_login: true,
            friend_join_outpost: true,
            ..LinePrefs::default()
        }
    );
    assert!(!p.hide_skill_desc_explorable && !p.hide_skill_desc_outpost);
    assert!(!p.hide_item_desc_explorable && !p.hide_item_desc_outpost);
    assert_eq!(p.chat_stamps, StampPrefs::default());
    assert_eq!(
        p.clock,
        ClockPrefs {
            shown: false,
            h24: true,
            seconds: false,
        }
    );
    assert!(!p.hide_store_promo && !p.last_to_resign && !p.notepad);
    // Combined numbers and hidden known skills off; the Enemy Window with
    // level, last skill and the spellcast range; the Bonds widget with its
    // drop click on.
    assert!(!p.combine_floaters);
    assert!(!p.hide_known_skills);
    assert!(!p.hides_skill_row(5));
    assert_eq!(p.enemies, enemies::EnemyPrefs::default());
    assert_eq!(p.bonds, bonds::BondPrefs::default());
    let on = QolPrefs {
        hide_known_skills: true,
        ..p
    };
    assert!(on.hides_skill_row(5) && on.hides_skill_row(2) && !on.hides_skill_row(4));
    // Item tip, bonds offset, pcons per row and size, damage meter width
    // and timeout.
    for (pref, want) in [
        (EdenPref::HighPriceThreshold, 1000),
        (EdenPref::BondsOffset, 64),
        (EdenPref::PconsPerRow, 3),
        (EdenPref::PconsSize, 46),
        (EdenPref::DamageWidth, 100),
        (EdenPref::DamageTimeout, 7000),
    ] {
        assert_eq!(prefs.get(PrefId::Eden(pref)), want, "{pref:?}");
    }
    // Each one is an Eden switch with a spec.
    for pref in EdenPref::QOL {
        assert!(EdenPref::ALL.contains(&pref), "{pref:?}");
        assert!(
            crate::options::spec(PrefId::Eden(pref)).is_some(),
            "{pref:?}"
        );
    }
}

/// `OnSetFrameSkillDescription` and `OnGetItemDescription`: the switch of
/// the instance's kind, unless Alt is held; nothing while loading.
#[test]
fn a_description_hides_by_instance_unless_alt_is_held() {
    let skill_explorable = QolPrefs {
        hide_skill_desc_explorable: true,
        ..QolPrefs::default()
    };
    let skill_outpost = QolPrefs {
        hide_skill_desc_outpost: true,
        ..QolPrefs::default()
    };
    let item_outpost = QolPrefs {
        hide_item_desc_outpost: true,
        ..QolPrefs::default()
    };
    for (label, p, outpost, alt, skill, want) in [
        (
            "skill, explorable",
            skill_explorable,
            Some(false),
            false,
            true,
            true,
        ),
        (
            "skill, Alt shows it",
            skill_explorable,
            Some(false),
            true,
            true,
            false,
        ),
        (
            "skill, outpost off",
            skill_explorable,
            Some(true),
            false,
            true,
            false,
        ),
        ("skill, loading", skill_explorable, None, false, true, false),
        (
            "skill, outpost",
            skill_outpost,
            Some(true),
            false,
            true,
            true,
        ),
        (
            "skill, explorable off",
            skill_outpost,
            Some(false),
            false,
            true,
            false,
        ),
        (
            "item, outpost",
            item_outpost,
            Some(true),
            false,
            false,
            true,
        ),
        (
            "item, Alt shows it",
            item_outpost,
            Some(true),
            true,
            false,
            false,
        ),
        (
            "item, explorable off",
            item_outpost,
            Some(false),
            false,
            false,
            false,
        ),
        ("item, loading", item_outpost, None, false, false, false),
    ] {
        let hides = if skill {
            p.hides_skill_description(outpost, alt)
        } else {
            p.hides_item_description(outpost, alt)
        };
        assert_eq!(hides, want, "{label}");
    }
}

#[test]
fn each_cause_flashes_by_its_own_switch() {
    let all = [
        Attention::Zoning,
        Attention::Cinematic,
        Attention::Trade,
        Attention::NamePing,
    ];
    let defaults = QolPrefs::from_prefs(&OptionsPrefs::new()).flash;
    let flashed: Vec<_> = all.into_iter().filter(|&c| defaults.flashes(c)).collect();
    assert_eq!(
        flashed,
        [Attention::Cinematic, Attention::Trade, Attention::NamePing]
    );
    assert!(
        FlashPrefs {
            zoning: true,
            ..FlashPrefs::default()
        }
        .flashes(Attention::Zoning)
    );
}

/// "I'm following X" in group chat: `0x778 … 0xba9 0x107 X 0x1 …`.
fn ping(first: u16, name: &str) -> Vec<u16> {
    let mut units = vec![first, 0x10a, 0xba9, 0x107];
    units.extend(u(name));
    units.extend([0x1, 0x1]);
    units
}

#[test]
fn a_follow_or_target_ping_in_group_chat_names_its_player() {
    let group = crate::chat::CommType::Group.wire();
    assert_eq!(
        pinged_name(group, &ping(0x778, "Ann Example")),
        Some(u("Ann Example"))
    );
    assert_eq!(
        pinged_name(group, &ping(0x781, "Ann Example")),
        Some(u("Ann Example"))
    );
    // Another message, another channel, no name segment: nothing.
    assert_eq!(pinged_name(group, &ping(0x779, "Ann Example")), None);
    let all = crate::chat::CommType::All.wire();
    assert_eq!(pinged_name(all, &ping(0x778, "Ann Example")), None);
    assert_eq!(pinged_name(group, &[0x778, 0x1]), None);
    // An unterminated name is refused.
    assert_eq!(pinged_name(group, &[0x778, 0xba9, 0x107, 0x41]), None);
}

#[test]
fn a_pinged_name_is_sanitized_as_gwtoolbox_does() {
    assert_eq!(sanitize_name(&u("Ann Example [ABC]")), u("Ann Example"));
    assert_eq!(sanitize_name(&u("Ann Example (2)")), u("Ann Example"));
    assert_eq!(sanitize_name(&u("Ann")), u("Ann"));
}

#[test]
fn the_title_is_the_name_while_on_else_the_default() {
    let name = u("Ann Example");
    assert_eq!(window_title(true, Some(&name), "Eden"), "Ann Example");
    assert_eq!(window_title(false, Some(&name), "Eden"), "Eden");
    assert_eq!(window_title(true, None, "Eden"), "Eden");
    assert_eq!(window_title(true, Some(&[]), "Eden"), "Eden");
}

fn number(agent: u32, ty: FloaterType, amount: i32) -> NumberSpawn {
    NumberSpawn {
        agent,
        ty,
        amount,
        relation_agent: 0,
        skill: None,
    }
}

/// `kAgentOverheadNumber` case 0 / 1: each switch blocks its own sign and
/// side, zero blocks zero only.
#[test]
fn each_number_filter_blocks_its_own_sign_and_side() {
    const ME: u32 = 7;
    const FOE: u32 = 9;
    let cases = [
        (FloaterType::Health, ME, -10, "damage_received"),
        (FloaterType::Health, FOE, -10, "damage_dealt"),
        (FloaterType::Health, ME, 10, "heals_received"),
        (FloaterType::Health, FOE, 10, "heals_given"),
        (FloaterType::Health, FOE, 0, "zero"),
        (FloaterType::Energy, ME, 0, "zero"),
    ];
    let with = |name: &str| {
        let mut f = FloaterFilter::default();
        match name {
            "damage_received" => f.damage_received = true,
            "damage_dealt" => f.damage_dealt = true,
            "heals_received" => f.heals_received = true,
            "heals_given" => f.heals_given = true,
            "zero" => f.zero = true,
            _ => unreachable!(),
        }
        f
    };
    for (ty, agent, amount, switch) in cases {
        let n = number(agent, ty, amount);
        assert!(
            !FloaterFilter::default().blocks_number(&n, Some(ME)),
            "{switch}"
        );
        for (other, _, _, other_switch) in cases {
            let _ = other;
            let blocked = with(other_switch).blocks_number(&n, Some(ME));
            assert_eq!(
                blocked,
                other_switch == switch,
                "{switch} under {other_switch}"
            );
        }
    }
    // Energy is never damage or healing.
    assert!(!with("damage_received").blocks_number(&number(ME, FloaterType::Energy, -5), Some(ME)));
}

/// Case 2: XP (stat 0) and faction (stats 1, 3, 5, 11); zero by the zero-XP
/// switch, which is on by default.
#[test]
fn the_xp_and_faction_lines_filter_by_stat_and_zero() {
    let defaults = QolPrefs::from_prefs(&OptionsPrefs::new()).floaters;
    assert!(defaults.blocks_stat(0, 0), "+0 XP, default");
    assert!(defaults.blocks_stat(1, 0), "+0 Faction, default");
    assert!(!defaults.blocks_stat(0, 38));
    let xp = FloaterFilter {
        experience: true,
        ..FloaterFilter::default()
    };
    assert!(xp.blocks_stat(0, 38));
    assert!(!xp.blocks_stat(3, 38));
    let faction = FloaterFilter {
        faction: true,
        ..FloaterFilter::default()
    };
    assert!(faction.blocks_stat(11, 5));
    assert!(!faction.blocks_stat(0, 5));
    assert!(!faction.blocks_stat(2, 5), "stat 2 raises no line");
}

fn friend(st: u8) -> Friend {
    Friend {
        id: 1,
        category: category::FRIEND,
        status: st,
        guid: [0; 16],
        friend_name: u("Ann's account"),
        character_name: u("Ann Example"),
        mission: 0,
    }
}

#[test]
fn a_friend_line_needs_a_known_status_and_a_side_change() {
    let p = LinePrefs {
        friend_login: true,
        friend_logout: true,
        ..LinePrefs::default()
    };
    let names = FriendNames::of(&friend(status::ONLINE));
    assert_eq!(
        friend_status(&p, status::OFFLINE, &friend(status::ONLINE)),
        Some(Line::FriendLoggedIn(names.clone()))
    );
    assert_eq!(
        friend_status(&p, status::AWAY, &friend(status::OFFLINE)),
        Some(Line::FriendLoggedOut(names))
    );
    assert_eq!(
        friend_status(&p, status::UNKNOWN, &friend(status::ONLINE)),
        None
    );
    assert_eq!(
        friend_status(&p, status::ONLINE, &friend(status::AWAY)),
        None
    );
    let defaults = QolPrefs::from_prefs(&OptionsPrefs::new()).lines;
    assert_eq!(
        friend_status(&defaults, status::ONLINE, &friend(status::OFFLINE)),
        None
    );
}

#[test]
fn an_outpost_join_needs_the_outpost_a_settled_map_and_a_new_agent() {
    let p = LinePrefs {
        player_join_outpost: true,
        friend_join_outpost: true,
        ..LinePrefs::default()
    };
    let at = Instance {
        outpost: true,
        settled: true,
    };
    let name = u("Bo Example");
    assert_eq!(
        player_joined(&p, at, &name, false, None),
        Some(Line::PlayerEntered(name.clone()))
    );
    let names = FriendNames::of(&friend(status::ONLINE));
    assert_eq!(
        player_joined(&p, at, &name, false, Some(names.clone())),
        Some(Line::FriendEntered(names.clone()))
    );
    for (at, present) in [
        (
            Instance {
                outpost: false,
                settled: true,
            },
            false,
        ),
        (
            Instance {
                outpost: true,
                settled: false,
            },
            false,
        ),
        (at, true),
    ] {
        assert_eq!(
            player_joined(&p, at, &name, present, None),
            None,
            "{at:?} {present}"
        );
    }
    // The default: only friends.
    let defaults = QolPrefs::from_prefs(&OptionsPrefs::new()).lines;
    assert_eq!(player_joined(&defaults, at, &name, false, None), None);
    assert_eq!(
        player_joined(&defaults, at, &name, false, Some(names.clone())),
        Some(Line::FriendEntered(names))
    );
}

#[test]
fn an_outpost_leave_needs_the_outpost_and_a_name() {
    let p = LinePrefs {
        player_leave_outpost: true,
        ..LinePrefs::default()
    };
    let name = u("Bo Example");
    assert_eq!(
        player_left(&p, true, Some(&name), None),
        Some(Line::PlayerLeft(name.clone()))
    );
    assert_eq!(player_left(&p, false, Some(&name), None), None);
    assert_eq!(player_left(&p, true, None, None), None);
    let defaults = QolPrefs::from_prefs(&OptionsPrefs::new()).lines;
    let names = FriendNames::of(&friend(status::ONLINE));
    assert_eq!(player_left(&defaults, true, Some(&name), Some(names)), None);
}

#[test]
fn only_an_online_friend_is_named() {
    let list = [friend(status::AWAY), {
        let mut f = friend(status::ONLINE);
        f.category = category::IGNORE;
        f
    }];
    assert_eq!(online_friend(&list, &u("Ann Example")), None);
    let list = [friend(status::ONLINE)];
    assert!(online_friend(&list, &u("Ann Example")).is_some());
    assert_eq!(online_friend(&list, &u("Bo Example")), None);
}

/// `MessageOnPartyChange`: the first look records; a grown party names the
/// new players, a shrunk one the missing; leaving a party of three or more
/// names no one; outside an outpost nothing.
#[test]
fn the_party_watch_names_joins_and_leaves_as_gwtoolbox() {
    const ME: u32 = 1;
    let mut w = PartyWatch::default();
    assert_eq!(w.look(true, &[ME], ME), []);
    assert_eq!(w.look(true, &[ME, 2], ME), [(true, 2)]);
    assert_eq!(w.look(true, &[ME, 2, 3], ME), [(true, 3)]);
    assert_eq!(w.look(true, &[ME, 3], ME), [(false, 2)]);
    assert_eq!(w.look(false, &[ME], ME), []);
    // I join another's party of three, then leave it.
    let mut w = PartyWatch::default();
    assert_eq!(w.look(true, &[4, 5, ME], ME), []);
    assert_eq!(w.look(true, &[ME], ME), []);
    // A map change re-records.
    let mut w = PartyWatch::default();
    let _ = w.look(true, &[ME, 2], ME);
    w.reset();
    assert_eq!(w.look(true, &[ME, 2, 3], ME), []);
}

#[test]
fn a_party_line_follows_its_switch() {
    let p = LinePrefs {
        player_join_party: true,
        ..LinePrefs::default()
    };
    let name = u("Bo Example");
    assert_eq!(
        party_line(&p, true, &name),
        Some(Line::JoinedParty(name.clone()))
    );
    assert_eq!(party_line(&p, false, &name), None);
    assert_eq!(party_line(&p, true, &[]), None);
}

/// A line composes as a literal chat body with both names in it.
#[test]
fn a_line_composes_as_a_literal_body() {
    let names = FriendNames::of(&friend(status::ONLINE));
    let line = Line::FriendLoggedIn(names).compose(Language(0)).unwrap();
    assert_eq!(&line[..2], &[0x108, 0x107]);
    assert_eq!(line.last(), Some(&0x1));
    let text = String::from_utf16(&line[2..line.len() - 1]).unwrap();
    assert_eq!(text, "Ann Example (Ann's account) has just logged in.");
    let text = Line::LeftParty(u("Bo Example"))
        .compose(Language(3))
        .unwrap();
    assert!(String::from_utf16_lossy(&text).contains("Bo Example"));
    // A control unit in a name is refused.
    assert_eq!(Line::PlayerLeft(vec![0x41, 0x2]).compose(Language(0)), None);
    // `Debug` names no one.
    assert_eq!(
        format!("{:?}", Line::PlayerLeft(u("Bo Example"))),
        "PlayerLeft"
    );
}

/// GWCA's `%02d` timestamp: padded, 24 h on its switch, seconds on theirs.
#[test]
fn the_chat_stamp_flags_follow_the_two_switches() {
    use super::clock::StampPrefs;
    use crate::player_stats::TimeFlags;
    let f = |h24, seconds| StampPrefs { h24, seconds }.flags().0;
    assert_eq!(f(false, false), TimeFlags::PAD);
    assert_eq!(f(true, false), TimeFlags::PAD | TimeFlags::H24);
    assert_eq!(f(false, true), TimeFlags::PAD | TimeFlags::SECONDS);
    assert_eq!(f(true, false) & TimeFlags::AM_PM, 0, "no AM/PM word");
}

#[test]
fn the_clock_formats_as_gwtoolbox() {
    use super::clock::{ClockPrefs, clock_text, second_of, time_of_day};
    // 1601-01-01 + 13:05:09.
    let t = (13 * 3600 + 5 * 60 + 9) * 10_000_000_u64;
    assert_eq!(time_of_day(t), (13, 5, 9));
    assert_eq!(second_of(t), 9);
    let words = ["a.m.", "p.m."];
    let p = |h24, seconds| ClockPrefs {
        shown: true,
        h24,
        seconds,
    };
    assert_eq!(clock_text((13, 5, 9), p(true, false), words), "13:05");
    assert_eq!(clock_text((13, 5, 9), p(true, true), words), "13:05:09");
    assert_eq!(clock_text((13, 5, 9), p(false, false), words), "1:05 p.m.");
    assert_eq!(
        clock_text((0, 5, 9), p(false, true), words),
        "12:05:09 a.m."
    );
    assert_eq!(clock_text((12, 0, 0), p(false, false), words), "12:00 p.m.");
}

fn player(player: u32, connected: bool, name: &str) -> super::resign::PartyPlayer {
    super::resign::PartyPlayer {
        player,
        connected,
        name: u(name),
    }
}

/// "<name> has resigned.": the prefix and the literal name.
#[test]
fn a_resign_message_names_its_player() {
    use super::resign::{RESIGNED_PREFIX, resigned_name};
    let mut text = RESIGNED_PREFIX.to_vec();
    text.extend(u("Bo Example"));
    text.push(0x1);
    assert_eq!(resigned_name(&text), Some(u("Bo Example")));
    text[0] = 0x7bfe;
    assert_eq!(resigned_name(&text), None);
    assert_eq!(resigned_name(&RESIGNED_PREFIX), None, "no end");
}

/// `CheckAndWarnIfNotResigned`: the warning once every other connected
/// player resigned and I have not; a disconnected player does not count;
/// a map load forgets the resigns.
#[test]
fn the_last_to_resign_is_warned() {
    use super::resign::{ResignWatch, Status};
    const ME: u32 = 1;
    let players = [
        player(ME, true, "Ann Example"),
        player(2, true, "Bo Example"),
        player(3, true, "Cy Example [ABC]"),
        player(4, false, "Di Example"),
    ];
    let mut w = ResignWatch::default();
    w.update(&players);
    assert_eq!(w.status(4), Status::NotInParty);
    assert_eq!(w.status(2), Status::Connected);
    assert!(w.resigned(&u("Bo Example"), &players));
    assert!(!w.last_to_resign(ME, &players), "Cy has not");
    assert!(w.resigned(&u("Cy Example"), &players), "sanitized");
    assert!(w.last_to_resign(ME, &players));
    assert!(w.resigned(&u("Ann Example"), &players));
    assert!(!w.last_to_resign(ME, &players), "I resigned");
    assert!(!w.resigned(&u("Ed Example"), &players));
    w.map_loaded(&players);
    assert_eq!(w.status(2), Status::Connected, "forgotten, then seen");
    assert!(!w.last_to_resign(ME, &players[..1]), "alone");
}

#[test]
fn the_lockpick_rule_counts_and_names_as_gwtoolbox() {
    use super::lockpicks::{LOCKED_CHEST_NAME, LOCKPICK_MODEL, count, is_locked_chest, line};
    let mut name = LOCKED_CHEST_NAME.to_vec();
    assert!(is_locked_chest(&name));
    name.push(0);
    assert!(is_locked_chest(&name), "terminated");
    assert!(!is_locked_chest(&[0x8101, 0x6303]));
    assert_eq!(
        count([(LOCKPICK_MODEL, 3), (17, 9), (LOCKPICK_MODEL, 2)]),
        5
    );
    let units = line(5);
    assert!(crate::chat::line::valid(&units), "{units:x?}");
    assert_eq!(&units[..2], &[0xa35, 0x101]);
}

/// The clock's zone, a fixed offset injected: east, west and
/// across midnight.
#[test]
fn the_clock_shifts_utc_by_the_zone_offset() {
    use super::clock::{local_filetime, time_of_day};
    let utc = (13 * 3600 + 5 * 60 + 9) * 10_000_000_u64 + 86_400 * 10_000_000;
    assert_eq!(time_of_day(local_filetime(utc, 2 * 3600)), (15, 5, 9));
    assert_eq!(time_of_day(local_filetime(utc, -5 * 3600)), (8, 5, 9));
    assert_eq!(time_of_day(local_filetime(utc, 11 * 3600)), (0, 5, 9));
    assert_eq!(time_of_day(local_filetime(utc, 0)), (13, 5, 9));
    assert_eq!(
        time_of_day(local_filetime(utc, 5 * 3600 + 1800)),
        (18, 35, 9)
    );
}

/// The client's title rule: a player, a tier, hovered, in an outpost; the
/// colour the consider colour's RGB × 3/4 with its alpha.
#[test]
fn the_title_line_follows_the_clients_rule() {
    use super::name_title::{shows_player_title, title_colour};
    assert!(shows_player_title(true, 0x55, true, true));
    assert!(!shows_player_title(false, 0x55, true, true), "not a player");
    assert!(!shows_player_title(true, 0, true, true), "no tier");
    assert!(!shows_player_title(true, 0x55, false, true), "not hovered");
    assert!(!shows_player_title(true, 0x55, true, false), "explorable");
    assert_eq!(title_colour(0xFF40_FF40), 0xFF30_BF30);
    assert_eq!(title_colour(0xC0FF_0000), 0xC0BF_0000);
}

/// GWToolbox's lockpick line: its switch, the chest's name, not hovered;
/// the line is a valid title text.
#[test]
fn the_lockpick_line_rides_a_chest_tag_that_is_not_hovered() {
    use super::lockpicks::{LOCKED_CHEST_NAME, title};
    use super::name_title::shows_lockpicks;
    use crate::ui_strings::WireText;
    let mut units = LOCKED_CHEST_NAME.to_vec();
    units.push(0);
    let chest = WireText::from_wire(units);
    let other = WireText::from_wire(vec![0x8101, 0x6303, 0]);
    assert!(shows_lockpicks(true, Some(&chest), false));
    assert!(!shows_lockpicks(false, Some(&chest), false), "off");
    assert!(!shows_lockpicks(true, Some(&chest), true), "hovered");
    assert!(!shows_lockpicks(true, Some(&other), false));
    assert!(!shows_lockpicks(true, None, false));
    assert!(title(3).is_some());
    let defaults = QolPrefs::from_prefs(&OptionsPrefs::new());
    assert!(!defaults.lockpick_line, "off by default");
}

/// A displayed tier's coded name needs its `243` row.
#[test]
fn a_tier_title_needs_its_row() {
    use crate::titles::{TitleBook, TitleUpdate};
    let mut book = TitleBook::default();
    assert!(book.tier_title(0x55, 0).is_none());
    let _ = book.apply(TitleUpdate::Tier {
        tier: 0x55,
        flags: 0,
        rank: 3,
        name: vec![0x108, 0x107, 0x41, 0x1],
    });
    assert!(book.tier_title(0x55, 0).is_some());
    assert!(book.tier_title(0x56, 0).is_none());
}

#[test]
fn the_widgets_format_as_gwtoolbox() {
    assert_eq!(health_percent(0.854), "85%");
    assert_eq!(health_percent(-1.0), "-");
    assert_eq!(health_points(0.5, 480), "240 / 480");
    assert_eq!(health_points(0.5, 0), "-");
    let d = distance([0.0, 0.0], [3000.0, 4000.0]);
    assert!((d - 5000.0).abs() < f32::EPSILON);
    assert_eq!(distance_percent(d), "100 %");
    assert_eq!(distance_percent(250.0), " 5 %");
    assert_eq!(distance_units(1012.4), "1012");
    let w = WidgetPrefs {
        shown: true,
        hide_in_outpost: true,
    };
    assert!(w.drawn(false));
    assert!(!w.drawn(true));
    assert!(!WidgetPrefs::default().drawn(false));
}

fn seen(agent: u32, enemy: bool, alive: bool, distance: f32) -> enemies::Seen {
    enemies::Seen {
        agent,
        enemy,
        alive,
        hp: 0.5,
        casting: None,
        distance_sq: distance * distance,
    }
}

/// `EnemyWindow::Draw`: living enemies only, nearest first, the unseen
/// dropped, the range applied at the rows; an outpost clears first; no
/// observed agent leaves the list as it was.
#[test]
fn the_enemy_window_keeps_living_enemies_nearest_first() {
    let mut t = enemies::EnemyTracker::default();
    let frame = [
        seen(1, true, true, 900.0),
        seen(2, true, true, 300.0),
        seen(3, false, true, 100.0),
        seen(4, true, false, 100.0),
        seen(5, true, true, 2000.0),
    ];
    t.update(0, false, Some(&frame), 1.0);
    let rows =
        |t: &enemies::EnemyTracker, range| t.rows(range).map(|e| e.agent).collect::<Vec<_>>();
    assert_eq!(rows(&t, enemies::RANGE_DEFAULT), [2, 1]);
    assert_eq!(rows(&t, enemies::RANGE_MAX), [2, 1, 5]);
    t.update(10, false, Some(&frame[..1]), 1.0);
    assert_eq!(rows(&t, enemies::RANGE_MAX), [1], "the unseen go");
    t.update(20, false, None, 1.0);
    assert_eq!(rows(&t, enemies::RANGE_MAX), [1], "no observer: kept");
    t.update(30, true, None, 1.0);
    assert_eq!(
        rows(&t, enemies::RANGE_MAX),
        Vec::<u32>::new(),
        "an outpost clears"
    );
}

/// `WriteEnemyName` and the columns: the cast is stamped while casting and
/// kept after; its name trails under 3 s; `m:ss` since, `-` before; pips
/// `ceil(max × rate / 2)` within 1..=10; the marks' order and the bar's
/// colour.
#[test]
fn the_enemy_rows_name_the_last_cast_and_its_age() {
    let mut t = enemies::EnemyTracker::default();
    let mut casting = seen(7, true, true, 100.0);
    t.update(0, false, Some(&[casting]), 1.0);
    let e = *t.rows(enemies::RANGE_DEFAULT).next().unwrap();
    assert_eq!(enemies::since_text(&e, 0), "-");
    casting.casting = Some(312);
    t.update(1_000, false, Some(&[casting]), 1.0);
    casting.casting = None;
    t.update(2_000, false, Some(&[casting]), 1.0);
    let e = *t.rows(enemies::RANGE_DEFAULT).next().unwrap();
    assert_eq!(e.last_skill, Some(312));
    let prefs = enemies::EnemyPrefs::default();
    assert_eq!(enemies::name_line(&prefs, &e, 3_999), (true, Some(312)));
    assert_eq!(enemies::name_line(&prefs, &e, 4_000), (true, None));
    let off = enemies::EnemyPrefs {
        level: false,
        last_skill: false,
        ..prefs
    };
    assert_eq!(enemies::name_line(&off, &e, 1_500), (false, None));
    assert_eq!(enemies::since_text(&e, 1_000 + 75_000), "1:15");
    assert_eq!(enemies::regen_pips(480, 0.0), None);
    assert_eq!(enemies::regen_pips(480, 3.0 / 480.0), Some(2));
    assert_eq!(enemies::regen_pips(480, -0.01), None, "degeneration");
    assert_eq!(enemies::regen_pips(480, 22.0 / 480.0), None, "past ten");
    assert_eq!(enemies::pips_text(3), ">>>");
    assert_eq!(enemies::bar_colour(true), enemies::BAR_CASTING);
}

/// `BondsWidget`: the bar's enabled bonds in slot order; one cell per
/// buff on a member with a bar (an ally's only with `show_allies`); a click
/// drops every buff of that skill on that target; the grid sits left of
/// the party window unless that leaves the screen.
#[test]
fn the_bonds_widget_places_the_players_bonds() {
    const LIFE_BOND: u32 = 241;
    const PROTECTIVE_BOND: u32 = 263;
    const WATCHFUL_INTERVENTION: u32 = 1504;
    const SPLINTER_WEAPON: u32 = 792;
    let weapon = |s: u32| s == SPLINTER_WEAPON;
    let mut prefs = bonds::BondPrefs::default();
    let cols = bonds::columns(
        &[
            1,
            PROTECTIVE_BOND,
            WATCHFUL_INTERVENTION,
            LIFE_BOND,
            SPLINTER_WEAPON,
            0,
        ],
        &prefs,
        weapon,
    );
    assert_eq!(
        cols,
        [PROTECTIVE_BOND, LIFE_BOND],
        "an off-by-default bond is left out, and the weapon spell while its switch is off"
    );
    // "Show weapon spells": the bar's weapon spell gets its column, in slot order.
    prefs.weapon_spells = true;
    assert_eq!(
        bonds::columns(&[SPLINTER_WEAPON, LIFE_BOND, 1], &prefs, weapon),
        [SPLINTER_WEAPON, LIFE_BOND]
    );
    // A bond switched off (Protective Bond, row 8) is
    // left out, one switched on (Watchful Intervention, row 15) shown.
    prefs.enabled = (bonds::ENABLED_DEFAULT & !(1 << 8)) | 1 << 15;
    assert_eq!(
        bonds::columns(
            &[PROTECTIVE_BOND, WATCHFUL_INTERVENTION, LIFE_BOND],
            &prefs,
            weapon
        ),
        [WATCHFUL_INTERVENTION, LIFE_BOND]
    );
    let members = [
        bonds::Member {
            agent: 10,
            ally: false,
        },
        bonds::Member {
            agent: 11,
            ally: true,
        },
    ];
    let buff = |buff_id, skill, target| bonds::Buff {
        buff_id,
        skill,
        target,
    };
    let buffs = [
        buff(1, LIFE_BOND, 10),
        buff(2, PROTECTIVE_BOND, 11),
        buff(3, LIFE_BOND, 99),
        buff(4, 1, 10),
    ];
    let prefs = bonds::BondPrefs::default();
    let cells = bonds::cells(&prefs, &cols, &members, &buffs);
    assert_eq!(
        cells,
        [
            bonds::Cell {
                row: 0,
                column: 1,
                skill: LIFE_BOND,
                target: 10
            },
            bonds::Cell {
                row: 1,
                column: 0,
                skill: PROTECTIVE_BOND,
                target: 11
            },
        ]
    );
    let no_allies = bonds::BondPrefs {
        allies: false,
        ..prefs
    };
    assert_eq!(bonds::cells(&no_allies, &cols, &members, &buffs).len(), 1);
    assert_eq!(bonds::drops(&buffs, 10, LIFE_BOND), [1]);
    let gap = bonds::USER_OFFSET;
    assert!((bonds::window_x(500.0, 700.0, 40.0, gap, false) - 396.0).abs() < f32::EPSILON);
    assert!((bonds::window_x(50.0, 250.0, 40.0, gap, false) - 314.0).abs() < f32::EPSILON);
    // "Show on top of health bars".
    assert!((bonds::window_x(500.0, 700.0, 40.0, gap, true) - 564.0).abs() < f32::EPSILON);
    let shown = bonds::BondPrefs {
        shown: true,
        hide_in_outpost: true,
        ..prefs
    };
    assert!(shown.drawn(false));
    assert!(!shown.drawn(true));
    assert!(!prefs.drawn(false), "hidden by default");
}

/// `BondsWidget::Draw`'s click: a drawn buff drops (or, with
/// `click_to_drop` off, takes the click and does nothing); an empty cell
/// casts its column's bond on its member with `click_to_cast`.
#[test]
fn a_press_on_a_bond_cell_drops_or_casts() {
    use bonds::Press;
    const PROTECTIVE_BOND: u32 = 263;
    const LIFE_BOND: u32 = 241;
    let cols = [PROTECTIVE_BOND, LIFE_BOND];
    let members = [
        bonds::Member {
            agent: 10,
            ally: false,
        },
        bonds::Member {
            agent: 11,
            ally: true,
        },
    ];
    let buffs = [bonds::Buff {
        buff_id: 7,
        skill: LIFE_BOND,
        target: 10,
    }];
    let prefs = bonds::BondPrefs::default();
    let cells = bonds::cells(&prefs, &cols, &members, &buffs);
    let at =
        |p: &bonds::BondPrefs, cell| bonds::press(p, (&cols, &members), (&cells, &buffs), cell);
    assert_eq!(at(&prefs, (0, 1)), Press::Drop(vec![7]), "a drawn bond");
    assert_eq!(
        at(&prefs, (0, 0)),
        Press::Cast {
            skill: PROTECTIVE_BOND,
            target: 10
        }
    );
    assert_eq!(
        at(&prefs, (1, 1)),
        Press::Cast {
            skill: LIFE_BOND,
            target: 11
        }
    );
    assert_eq!(at(&prefs, (0, 2)), Press::None, "past the columns");
    assert_eq!(at(&prefs, (2, 0)), Press::None, "past the rows");
    let no_drop = bonds::BondPrefs {
        click_drop: false,
        ..prefs
    };
    assert_eq!(at(&no_drop, (0, 1)), Press::None, "the drawn bond takes it");
    let no_cast = bonds::BondPrefs {
        click_cast: false,
        ..prefs
    };
    assert_eq!(at(&no_cast, (0, 0)), Press::None);
    assert!(no_cast.clickable() && no_drop.clickable());
    assert!(
        !bonds::BondPrefs {
            click_cast: false,
            ..no_drop
        }
        .clickable()
    );
    let no_allies = bonds::BondPrefs {
        allies: false,
        ..prefs
    };
    assert_eq!(at(&no_allies, (1, 0)), Press::None, "an ally's hidden row");
    assert_eq!(
        bonds::cast_slot(&[0, LIFE_BOND, 5, LIFE_BOND], LIFE_BOND),
        Some(1)
    );
    assert_eq!(bonds::cast_slot(&[0, 5], LIFE_BOND), None);
}

/// `IsHiddenFromMerchants`: a zero value hides with `hide_unsellable_items`,
/// a gold name (`ItemRare`, flags `0x20000` without the unique bit) with
/// `hide_golds_from_merchant`; off, nothing hides.
#[test]
fn the_merchant_filters_hide_unsellable_and_gold_items() {
    const GOLD: u32 = 0x2_0000;
    const UNIQUE: u32 = 0x10;
    let none = merchant::HiddenItems::default();
    let item = |value, flags| merchant::MerchantItem {
        value,
        flags,
        ..merchant::MerchantItem::default()
    };
    let off = merchant::MerchantPrefs::default();
    assert!(!off.hides(&item(0, GOLD), &none));
    let on = merchant::MerchantPrefs {
        unsellable: true,
        golds: true,
        weapon_sets: false,
    };
    assert!(on.hides(&item(0, 0), &none));
    assert!(on.hides(&item(100, GOLD), &none));
    assert!(
        !on.hides(&item(100, GOLD | UNIQUE), &none),
        "green, not gold"
    );
    assert!(!on.hides(&item(100, 0x40_0000), &none), "purple");
}

/// `hide_weapon_sets_and_customized_items` hides an item that is
/// customised (`314`) or in a weapon set; the per-item list hides by model
/// id whatever the switches; "Hide this when selling" needs a model and a
/// value, and its second press shows the item again.
#[test]
fn the_merchant_hides_weapon_sets_customized_items_and_the_listed_models() {
    let mut list = merchant::HiddenItems::default();
    let sword = merchant::MerchantItem {
        value: 50,
        flags: 0,
        model_id: 0x7a1,
        customized: false,
        in_weapon_set: false,
    };
    let off = merchant::MerchantPrefs::default();
    let on = merchant::MerchantPrefs {
        weapon_sets: true,
        ..off
    };
    assert!(!on.hides(&sword, &list));
    let in_set = merchant::MerchantItem {
        in_weapon_set: true,
        ..sword
    };
    let customized = merchant::MerchantItem {
        customized: true,
        ..sword
    };
    assert!(on.hides(&in_set, &list) && on.hides(&customized, &list));
    assert!(!off.hides(&in_set, &list) && !off.hides(&customized, &list));
    assert!(merchant::HiddenItems::can_flag(&sword));
    assert!(!merchant::HiddenItems::can_flag(&merchant::MerchantItem {
        value: 0,
        ..sword
    }));
    assert!(list.toggle(sword.model_id), "hidden after the first press");
    assert!(
        off.hides(&sword, &list),
        "the list hides with every switch off"
    );
    let text = list.to_text();
    assert_eq!(merchant::HiddenItems::parse(&text), list);
    assert_eq!(
        merchant::HiddenItems::parse("x\n0\n1953\n"),
        merchant::HiddenItems::parse("1953")
    );
    assert!(!list.toggle(sword.model_id), "shown after the second press");
    assert!(!off.hides(&sword, &list));
}

/// `314` marks the item customised; a re-detail
/// (the low-detail add → the item's free) clears it; an unknown item is refused.
#[test]
fn a_customize_message_marks_the_item_until_its_next_detail() {
    use crate::inventory::{InventoryStore, InventoryUpdate, ItemData};
    let mut store = InventoryStore::default();
    let detail = || InventoryUpdate::Detail {
        item: 7,
        data: ItemData {
            value: 10,
            ..ItemData::default()
        },
        formula: 0,
        salvageable: 0,
        high: None,
    };
    assert!(!store.apply(InventoryUpdate::Customize { item: 7 }));
    assert!(store.apply(detail()));
    assert!(store.apply(InventoryUpdate::Customize { item: 7 }));
    assert!(store.item(7).is_some_and(|i| i.customized));
    assert!(store.apply(detail()));
    assert!(store.item(7).is_some_and(|i| !i.customized));
}

/// `ExploitableCorpseWidget::Draw`: dead, unused, in range, a player's or a
/// fleshy NPC's; shown outside outposts while the bar exploits corpses (or
/// always with that switch off).
#[test]
fn the_corpse_widget_counts_exploitable_corpses() {
    use crate::agent_stats::STATUS_DEAD;
    let body = |player, status, class_flags, d: f32| corpses::Body {
        player,
        status,
        class_flags,
        distance_sq: d * d,
    };
    let bodies = [
        body(true, STATUS_DEAD, 0, 100.0),
        body(false, STATUS_DEAD, corpses::FLESHY, 500.0),
        body(false, STATUS_DEAD, 0, 500.0),
        body(false, STATUS_DEAD, 0, 600.0),
        body(true, STATUS_DEAD | corpses::USED_CORPSE, 0, 100.0),
        body(true, 0, 0, 100.0),
        body(true, STATUS_DEAD, 0, 2000.0),
    ];
    assert_eq!(corpses::count(bodies, corpses::RANGE_DEFAULT), 2);
    assert!(corpses::has_exploiting_skill([
        0,
        corpses::EXPLOITS_CORPSE | 4
    ]));
    assert!(!corpses::has_exploiting_skill([4]));
    let shown = corpses::CorpsePrefs {
        shown: true,
        ..corpses::CorpsePrefs::default()
    };
    assert!(shown.drawn(false, true));
    assert!(!shown.drawn(false, false), "no exploiting skill");
    assert!(!shown.drawn(true, true), "an outpost");
    let any = corpses::CorpsePrefs {
        only_with_skill: false,
        ..shown
    };
    assert!(any.drawn(false, false));
    assert!(!corpses::CorpsePrefs::default().drawn(false, true));
}

/// `ChatFilter::ShouldIgnore`: a drop by player number (rare = gold or the
/// listed items, ally vs self), ashes, a pick-up of a lockpick, targeting
/// from me vs others, and the defaults (`PvP`, 9 Rings, lunar gold on; a
/// guild announcement off). A player's own text never blocks.
#[test]
fn the_chat_filter_blocks_its_categories() {
    use chat_filter::{ChatFilterPrefs, Context};
    let me = Context {
        sender_is_me: true,
        player_number: Some(5),
        player_name: None,
        challenge: false,
    };
    let other = Context {
        sender_is_me: false,
        ..me
    };
    let drop = |rarity: u16, number: u16| {
        vec![
            0x7f1, 0x9a9d, 0xe943, 0xb33, 0x10a, 0x2001, 0x1, 0x10b, rarity, 0x10a, 0x3001, 0x1,
            0x1, 0x10f, number,
        ]
    };
    let none = ChatFilterPrefs {
        pvp: false,
        nine_rings: false,
        lunars: false,
        no_one_hears: false,
        ..ChatFilterPrefs::default()
    };
    let self_rare = ChatFilterPrefs {
        self_drop_rare: true,
        ..none
    };
    assert!(self_rare.blocks(&drop(0xa40, 0x105), &me));
    assert!(!self_rare.blocks(&drop(0xa40, 0x106), &me), "an ally's");
    assert!(!self_rare.blocks(&drop(0x108, 0x105), &me), "common");
    let ally_common = ChatFilterPrefs {
        ally_drop_common: true,
        ..none
    };
    assert!(ally_common.blocks(&drop(0x108, 0x106), &me));
    let ashes = ChatFilterPrefs {
        ashes: true,
        ..none
    };
    let ashes_drop = [
        0x7f0, 0xfab6, 0xc4e6, 0x1b50, 0x10a, 0x2001, 0x1, 0x10b, 0x108, 0x10a, 0x6c21, 0x1, 0x1,
    ];
    assert!(ashes.blocks(&ashes_drop, &me));
    assert!(!none.blocks(&ashes_drop, &me));
    let pickup = [0x7fc, 0x10a, 0x108, 0x10a, 0x8101, 0x730e, 0x1, 0x1];
    let pick_rare = ChatFilterPrefs {
        player_pickup_rare: true,
        ..none
    };
    assert!(pick_rare.blocks(&pickup, &me), "a lockpick is rare");
    let targeting = ChatFilterPrefs {
        targeting_others: true,
        ..none
    };
    assert!(targeting.blocks(&[0x76f, 0x10a, 0x2001, 0x1], &other));
    assert!(!targeting.blocks(&[0x76f, 0x10a, 0x2001, 0x1], &me));
    let defaults = ChatFilterPrefs::default();
    assert!(defaults.blocks(&[0x8102, 0x4650], &me), "PvP update");
    assert!(defaults.blocks(&[0x8101, 0x1867], &me), "9 Rings");
    assert!(defaults.blocks(
        &[
            0x7cc, 0x962d, 0xfeb5, 0x1d08, 0x10a, 0xac2, 0x101, 0x164, 0x1
        ],
        &me
    ));
    assert!(!defaults.blocks(&[0x314, 0x10a, 0x2001, 0x1], &me));
    let all = ChatFilterPrefs {
        guild_announcement: true,
        ..defaults
    };
    assert!(all.blocks(&[0x314, 0x10a, 0x2001, 0x1], &me));
    assert!(
        !all.blocks(&[0x108, 0x107, 0x41, 0x1], &me),
        "a player's text"
    );
    assert_eq!(
        QolPrefs::from_prefs(&OptionsPrefs::default()).chat_filter,
        defaults
    );
}

/// GWToolbox's numbers that were constants are
/// read from their prefs (defaults: GWToolbox's), and each rule follows its
/// pref: the HP threshold drops healthier enemies, the last-skill window
/// ends the name's trail, the corpse range counts farther bodies.
#[test]
fn the_enemy_and_corpse_numbers_follow_their_prefs() {
    use crate::options::{EdenPref, PrefId};
    let defaults = QolPrefs::from_prefs(&OptionsPrefs::default());
    assert_eq!(defaults.enemies, enemies::EnemyPrefs::default());
    assert_eq!(defaults.corpses.range, corpses::RANGE_DEFAULT);
    let mut p = OptionsPrefs::default();
    for (pref, v) in [
        (EdenPref::EnemyRange, 2000),
        (EdenPref::EnemyHpPercent, 40),
        (EdenPref::EnemyLastSkillMs, 500),
        (EdenPref::CorpseRange, 2500),
    ] {
        assert!(p.set(PrefId::Eden(pref), v), "{pref:?}");
    }
    let q = QolPrefs::from_prefs(&p);
    assert_eq!(q.enemies.range, 2000);
    let mut t = enemies::EnemyTracker::default();
    let mut caster = seen(1, true, true, 100.0);
    caster.casting = Some(9);
    t.update(0, false, Some(&[caster]), q.enemies.hp_threshold());
    assert_eq!(t.rows(enemies::RANGE_MAX).count(), 0, "at 50% over 40%");
    t.update(0, false, Some(&[caster]), defaults.enemies.hp_threshold());
    let e = *t.rows(enemies::RANGE_MAX).next().unwrap();
    assert_eq!(enemies::name_line(&q.enemies, &e, 499).1, Some(9));
    assert_eq!(enemies::name_line(&q.enemies, &e, 500).1, None);
    let far = corpses::Body {
        player: true,
        status: crate::agent_stats::STATUS_DEAD,
        class_flags: 0,
        distance_sq: 2000.0 * 2000.0,
    };
    assert_eq!(corpses::count([far], defaults.corpses.range), 0);
    assert_eq!(corpses::count([far], q.corpses.range), 1);
}

/// The bonds widget sits its pref's offset from the party window.
#[test]
fn the_bonds_offset_is_read_from_its_pref() {
    use crate::options::{EdenPref, PrefId};
    let mut p = OptionsPrefs::default();
    assert!(p.set(PrefId::Eden(EdenPref::BondsOffset), 10));
    let q = QolPrefs::from_prefs(&p);
    #[allow(clippy::cast_precision_loss, reason = "a small offset")]
    let x = bonds::window_x(500.0, 700.0, 40.0, q.bonds.offset as f32, q.bonds.overlay);
    assert!((x - 450.0).abs() < f32::EPSILON, "500 − 10 − 40: {x}");
}

/// The player's and heroes' effects in their bond column, a maintained one
/// skipped, the overlay only below the agent's current attribute level. **Fails if** the
/// overlay compares the wrong way, a maintained effect is drawn twice, or a non-column effect
/// lands in the grid.
#[test]
fn party_effects_take_the_low_attribute_overlay() {
    const REFRAIN: u32 = 1576;
    const OTHER: u32 = 999;
    let cols = [REFRAIN];
    let members = [
        bonds::Member {
            agent: 10,
            ally: false,
        },
        bonds::Member {
            agent: 11,
            ally: false,
        },
    ];
    let e = |agent, skill, level| bonds::PartyEffect {
        agent,
        skill,
        level,
    };
    let effects = [e(10, REFRAIN, 9), e(11, REFRAIN, 12), e(10, OTHER, 1)];
    let cells = bonds::effect_cells((&cols, &members), &effects, |_, _| false, |_, _| Some(12));
    assert_eq!(cells.len(), 2, "the non-column effect is not drawn");
    assert_eq!((cells[0].0.row, cells[0].1), (0, true), "9 < 12: overlaid");
    assert_eq!((cells[1].0.row, cells[1].1), (1, false), "12 = 12: not");
    let kept = bonds::effect_cells((&cols, &members), &effects, |a, _| a == 10, |_, _| None);
    assert_eq!(kept.len(), 1, "maintained on 10: skipped");
    assert!(!kept[0].1, "no level known: no overlay");
    assert_eq!(bonds::BondPrefs::default().low_attribute, 0x4C00_0000);
}

/// GWToolbox's optional modules off do nothing: with the Chat Filter off no
/// category, content or author filter and no inactive-channel block, with
/// the Item Filter off no drop hidden or tracked, with the Item Tooltip off
/// none of its lines; back on, the switches are as set. Catches a module switch
/// not read.
#[test]
fn the_modules_off_do_nothing() {
    let mut prefs = OptionsPrefs::new();
    for p in [
        EdenPref::ChatHideAway,
        EdenPref::ChatBlockInactiveChannels,
        EdenPref::ChatFilterByContent,
        EdenPref::HideDropWhite,
        EdenPref::DropTracking,
        EdenPref::ShowSalvageInfo,
        EdenPref::HideItemDescOutpost,
    ] {
        prefs.set(PrefId::Eden(p), 1);
    }
    let on = QolPrefs::from_prefs(&prefs);
    assert!(on.chat_filter.away && on.block_inactive_channels && on.drops.tracking);
    assert!(on.show_salvage_info && on.hide_item_desc_outpost);
    assert!(chat_filter::ContentPrefs::from_prefs(&prefs).by_content);
    assert!(prefs.drop_rules().white);
    for p in [
        EdenPref::ChatFilterModule,
        EdenPref::ItemFilterModule,
        EdenPref::ItemTooltipModule,
    ] {
        prefs.set(PrefId::Eden(p), 0);
    }
    let off = QolPrefs::from_prefs(&prefs);
    assert_eq!(off.chat_filter, chat_filter::ChatFilterPrefs::NONE);
    assert!(!off.block_inactive_channels && !off.drops.tracking);
    assert!(!off.show_salvage_info && !off.hide_item_desc_outpost);
    assert_eq!(
        chat_filter::ContentPrefs::from_prefs(&prefs),
        chat_filter::ContentPrefs::default()
    );
    assert_eq!(prefs.drop_rules(), crate::drop_filter::DropRules::default());
}

/// The Quest, Party Window and In-game rendering modules off do nothing:
/// the quest path's surfaces and the quest log's behaviours read off (the
/// Pathfinding switch stays), the terrain line also needs the In-game
/// rendering module, which also stops the navmesh overlay in the world;
/// the party window's extras read off. Catches a module switch not read.
#[test]
fn the_quest_party_and_world_modules_off_do_nothing() {
    let mut prefs = OptionsPrefs::new();
    for p in [EdenPref::QuestPathTerrain, EdenPref::PartyPlayerNumbers] {
        prefs.set(PrefId::Eden(p), 1);
    }
    let on = prefs.quest_path();
    assert!(on.compass && on.terrain && on.double_click_travel);
    assert!(prefs.navmesh_overlay().in_world);
    let party = QolPrefs::from_prefs(&prefs);
    assert!(party.special_npcs && party.party_names.player_numbers);
    prefs.set(PrefId::Eden(EdenPref::WorldRendererModule), 0);
    let no_world = prefs.quest_path();
    assert!(
        no_world.compass && !no_world.terrain,
        "the line on the ground only"
    );
    assert!(!prefs.navmesh_overlay().in_world);
    prefs.set(PrefId::Eden(EdenPref::WorldRendererModule), 1);
    prefs.set(PrefId::Eden(EdenPref::QuestModule), 0);
    let off = prefs.quest_path();
    assert!(!off.compass && !off.terrain && !off.double_click_travel && !off.keep_current_quest);
    assert_eq!(off.enabled, on.enabled, "the Pathfinding switch is its own");
    prefs.set(PrefId::Eden(EdenPref::PartyWindowModule), 0);
    let party = QolPrefs::from_prefs(&prefs);
    assert!(!party.special_npcs && !party.party_names.player_numbers);
}
