//! The dailies chat commands' rules.

use super::{
    DailyCommand, Rotation, When, entry, expand, join, name_units, parse, print_line, relative_in,
    time_text, type_units,
};
use crate::daily_quests::{Kind, Name, data};
use crate::eden_text::EdenText;
use crate::qol::lines::literal_body;
use crate::ui_strings::Language;

/// 2026-10-31 12:00 UTC.
const NOW: i64 = 1_793_448_000;
/// The Zaishen rotations' next start after [`NOW`]: 16:00 UTC that day.
const ZM_ROLLOVER: i64 = 1_793_462_400;

/// A map's invented `name_id`.
#[allow(clippy::unnecessary_wraps, reason = "the lookup's shape")]
fn map_name(map: u32) -> Option<u32> {
    0x1000_u32.checked_add(map)
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| (*s).to_owned()).collect()
}

fn lit(text: &str) -> Vec<u16> {
    literal_body(text).expect("a literal")
}

/// Each command's name, `tomorrow`, `take` and `travel`; another word is
/// the current entry, compared as typed.
#[test]
fn the_commands_are_gwtoolboxs() {
    let one = |k| Rotation::One(k);
    for (name, rotation) in [
        ("zm", one(Kind::ZaishenMission)),
        ("zb", one(Kind::ZaishenBounty)),
        ("zc", one(Kind::ZaishenCombat)),
        ("zv", one(Kind::ZaishenVanquish)),
        ("vanguard", one(Kind::Vanguard)),
        ("wanted", one(Kind::Wanted)),
        ("nicholas", Rotation::Nicholas),
        ("weekly", Rotation::Weekly),
    ] {
        assert_eq!(
            parse(name, &[]),
            Some(DailyCommand::One(rotation, When::Now))
        );
        let with = |w| parse(name, &words(&[w]));
        assert_eq!(
            with("tomorrow"),
            Some(DailyCommand::One(rotation, When::Tomorrow))
        );
        assert_eq!(with("take"), Some(DailyCommand::One(rotation, When::Take)));
        assert_eq!(
            with("travel"),
            Some(DailyCommand::One(rotation, When::Take))
        );
        assert_eq!(
            with("TOMORROW"),
            Some(DailyCommand::One(rotation, When::Now))
        );
    }
    for name in ["today", "daily", "dailies"] {
        assert_eq!(parse(name, &[]), Some(DailyCommand::Today));
    }
    assert_eq!(parse("tomorrow", &[]), Some(DailyCommand::Tomorrow));
    assert_eq!(parse("nick", &[]), None, "only `/tp nick`");
}

/// `/today` and `/tomorrow` re-send GWToolbox's sets; `/weekly` is the
/// two bonuses; `/nicholas` is Sandford before the Searing; `take` prints
/// where there is no giver.
#[test]
fn the_sets_are_gwtoolboxs() {
    use Kind::{
        Nicholas, Sandford, Vanguard, Wanted, WeeklyPve, WeeklyPvp, ZaishenBounty, ZaishenCombat,
        ZaishenMission, ZaishenVanquish,
    };
    let at = |w, ks: &[Kind]| ks.iter().map(|&k| (k, w)).collect::<Vec<_>>();
    let post = [
        ZaishenMission,
        ZaishenBounty,
        ZaishenCombat,
        ZaishenVanquish,
        Wanted,
        Nicholas,
    ];
    let mut today = post.to_vec();
    today.extend([WeeklyPve, WeeklyPvp]);
    assert_eq!(expand(DailyCommand::Today, false), at(When::Now, &today));
    assert_eq!(
        expand(DailyCommand::Tomorrow, false),
        at(When::Tomorrow, &post)
    );
    assert_eq!(
        expand(DailyCommand::Today, true),
        at(When::Now, &[Vanguard, Sandford])
    );
    assert_eq!(
        expand(DailyCommand::Tomorrow, true),
        at(When::Tomorrow, &[Vanguard, Sandford])
    );
    let one = |r, w| expand(DailyCommand::One(r, w), false);
    assert_eq!(
        one(Rotation::Weekly, When::Tomorrow),
        at(When::Tomorrow, &[WeeklyPve, WeeklyPvp])
    );
    assert_eq!(
        one(Rotation::One(ZaishenVanquish), When::Take),
        [(ZaishenVanquish, When::Take)]
    );
    assert_eq!(
        one(Rotation::One(Wanted), When::Take),
        [(Wanted, When::Take)]
    );
    assert_eq!(one(Rotation::Nicholas, When::Take), [(Nicholas, When::Now)]);
    assert_eq!(
        one(Rotation::Weekly, When::Take),
        at(When::Now, &[WeeklyPve, WeeklyPvp])
    );
}

/// `tomorrow` is the entry after the current one, from the current one's
/// rollover: one second before it, the rollover's entry; at it, the one
/// after. Fails with GWToolbox's old `quest(now + 1 day)` with its own rollover
/// (the weekly rotations, and the start time).
#[test]
fn tomorrow_is_the_next_entry_from_the_rollover() {
    assert_eq!(Kind::ZaishenMission.rollover(NOW), ZM_ROLLOVER);
    for k in Kind::ALL {
        let r = k.rollover(NOW);
        let next = r + k.period();
        assert_eq!(entry(k, false, r - 1), (k.quest(r - 1), None), "{k:?}");
        assert_eq!(entry(k, true, r - 1), (k.quest(r), Some(r)), "{k:?} before");
        assert_eq!(entry(k, true, r), (k.quest(next), Some(next)), "{k:?} at");
        assert_eq!(k.index(r), (k.index(r - 1) + 1) % k.count(), "{k:?}");
    }
    // A week's rotation: the next week's entry, not today's again.
    let (pve, from) = entry(Kind::WeeklyPve, true, NOW);
    let from = from.expect("tomorrow");
    assert_eq!(pve, Kind::WeeklyPve.quest(from));
    assert_ne!(Kind::WeeklyPve.index(from), Kind::WeeklyPve.index(NOW));
    assert_eq!(
        (from - Kind::WeeklyPve.epoch()) % Kind::WeeklyPve.period(),
        0
    );
}

/// `RelativeTimeW`'s units for a time ahead, singular at 1.
#[test]
fn the_start_is_said_as_gwtoolbox_says_it() {
    use EdenText as T;
    for (ahead, want) in [
        (1, (T::DailyInSecond, 1)),
        (59, (T::DailyInSeconds, 59)),
        (60, (T::DailyInMinute, 1)),
        (3_599, (T::DailyInMinutes, 59)),
        (3_600, (T::DailyInHour, 1)),
        (14_400, (T::DailyInHours, 4)),
        (2 * 86_400 - 1, (T::DailyInHours, 47)),
        (2 * 86_400, (T::DailyInDays, 2)),
        (6 * 86_400, (T::DailyInDays, 6)),
        (14 * 86_400, (T::DailyInWeeks, 2)),
    ] {
        assert_eq!(relative_in(ahead), want, "{ahead}");
    }
    assert_eq!(time_text(ZM_ROLLOVER, NOW), "16:00");
    assert_eq!(time_text(ZM_ROLLOVER + 86_400, NOW), "11-01 16:00");
    // 2027-01-01 00:05.
    assert_eq!(time_text(1_798_761_900, NOW), "2027-01-01 00:05");
}

/// The lines: "Zaishen Mission: <map>"; tomorrow "…, in 4 hours @ 16:00:
/// <map>" (the zone's offset moves the clock, not the wait); Nicholas the
/// Traveler's gift "(map)"; Sandford's "5 <quest>"; the bonuses' literal
/// names.
#[test]
fn each_line_is_gwtoolboxs() {
    let en = Language::ENGLISH;
    let zm = Kind::ZaishenMission;
    let zm_name = map_name(zm.quest(NOW).map)
        .map(eden_text::encode_u32)
        .expect("a name");
    let zm_type = data::enc::ZAISHEN_MISSION.to_vec();
    assert_eq!(
        print_line(zm, false, (NOW, 0), en, &map_name),
        Some(join(&[zm_type.clone(), lit(": "), zm_name]))
    );
    let next = map_name(zm.quest(ZM_ROLLOVER).map)
        .map(eden_text::encode_u32)
        .expect("a name");
    assert_eq!(
        print_line(zm, true, (NOW, 0), en, &map_name),
        Some(join(&[
            zm_type.clone(),
            lit(", in 4 hours @ 16:00: "),
            next.clone()
        ]))
    );
    assert_eq!(
        print_line(zm, true, (NOW, 3_600), en, &map_name),
        Some(join(&[zm_type, lit(", in 4 hours @ 17:00: "), next]))
    );
    // Nicholas the Traveler.
    let nick = Kind::Nicholas.quest(NOW);
    let Name::Gift { item, quantity } = nick.name else {
        panic!("a gift");
    };
    let mut gift = crate::daily_quests::gift_name(item, quantity);
    gift.pop();
    let place = map_name(nick.map)
        .map(eden_text::encode_u32)
        .expect("a name");
    assert_eq!(
        name_units(Kind::Nicholas, nick, &map_name),
        Some(join(&[gift, lit(" ("), place, lit(")")]))
    );
    assert_eq!(
        type_units(Kind::Nicholas, en),
        Some(data::enc::NICHOLAS_THE_TRAVELLER.to_vec())
    );
    // Nicholas Sandford.
    let sandford = Kind::Sandford.quest(NOW);
    let quest = super::segment(sandford.name, sandford.map, &map_name).expect("a name");
    assert_eq!(
        name_units(Kind::Sandford, sandford, &map_name),
        Some(join(&[lit("5 "), quest]))
    );
    // The literal names.
    for (k, text) in [
        (Kind::WeeklyPve, "Weekly Bonus PvE"),
        (Kind::WeeklyPvp, "Weekly Bonus PvP"),
        (Kind::Vanguard, "Vanguard Quest"),
        (Kind::Sandford, "Nicholas Sandford"),
    ] {
        assert_eq!(type_units(k, en), Some(lit(text)), "{k:?}");
    }
    for k in [
        Kind::ZaishenBounty,
        Kind::ZaishenCombat,
        Kind::ZaishenVanquish,
        Kind::Wanted,
    ] {
        assert_eq!(
            type_units(k, en),
            k.location().map(<[u16]>::to_vec),
            "{k:?}"
        );
    }
    // Every rotation's line builds, today and tomorrow.
    for k in Kind::ALL {
        for tomorrow in [false, true] {
            assert!(
                print_line(k, tomorrow, (NOW, 0), en, &map_name).is_some(),
                "{k:?}"
            );
        }
    }
}
