#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "tests"
)]

use super::*;
use crate::daily_quests::data::{WEEKLY_BONUS_PVE, WEEKLY_BONUS_PVP};
use crate::daily_quests::{Kind, Name};

/// Unix seconds of a UTC date and time.
fn at(year: i64, month: u32, day: u32, hour: u32) -> u64 {
    unix_of(year, (month, day, hour, 0))
}

/// The string id of a one-id encoded string (`[0x8100 + hi, 0x100 + lo]`): `hi · 0x7f00 + lo`.
fn coded_id(name: &Name) -> u32 {
    let Name::Coded(words) = name else {
        panic!("a coded name");
    };
    let [hi, lo] = [words[0], words[1]].map(|w| u32::from(w & 0x7fff) - 0x100);
    hi * 0x7f00 + lo
}

/// The client's weekly bonus agrees with GWToolbox's rotation
/// (`DailyQuestsWindow.cpp`, `daily_quests::data`), an independent source
/// (it counts weeks 15:00 UTC and names its bonuses by
/// string): for 30 weeks from that epoch, the header id of
/// this week's event is GWToolbox's bonus name, `PvE` and `PvP`. So the epoch
/// (222660 minutes), the period, both tables and the event rows hold together.
/// Fails when the `PvE` table is rotated by one.
#[test]
fn the_weekly_bonus_matches_gwtoolboxs_rotation() {
    let epoch = u64::try_from(Kind::WeeklyPve.epoch()).expect("after 1970");
    for week in 0..30_u64 {
        let unix = epoch + week * 7 * 86_400 + 3_600;
        let i = usize::try_from(week).expect("small");
        let pve = event_item(weekly_pve(unix)).expect("a PvE row");
        let pvp = event_item(weekly_pvp(unix)).expect("a PvP row");
        assert_eq!(
            pve.header,
            coded_id(&WEEKLY_BONUS_PVE[i % 9].name),
            "PvE, week {week}"
        );
        assert_eq!(
            pvp.header,
            coded_id(&WEEKLY_BONUS_PVP[i % 6].name),
            "PvP, week {week}"
        );
    }
}

/// The week turns on Monday 15:00 UTC (222660 minutes after 2001 is
/// 2001-06-04 15:00, a Monday). Fails with the origin at 0.
#[test]
fn the_week_turns_on_monday_at_fifteen_utc() {
    let before = at(2026, 11, 9, 14) + 59 * 60;
    let after = at(2026, 11, 9, 15);
    assert_ne!(weekly_pve(before), weekly_pve(after));
    assert_eq!(weekly_pve(after), weekly_pve(at(2026, 11, 16, 14)));
}

/// A window shows strictly inside its start and end; Wintersday (row 3)
/// runs into the next year and row 4 covers that tail; on a day no window
/// holds, only the two bonuses are listed. Fails with row 3's end in the same
/// year (Dec 20 would list nothing).
#[test]
fn yearly_windows_open_and_close_on_their_dates() {
    let wintersday = MotdItem {
        header: 0x18613,
        text: 0x18614,
    };
    assert_eq!(yearly(at(2026, 12, 20, 0)), [wintersday]);
    assert_eq!(yearly(at(2027, 1, 1, 12)), [wintersday]);
    assert_eq!(yearly(at(2026, 12, 12, 20)), [], "start is exclusive");
    // Halloween (row 2) and row 12 overlap on Oct 31.
    let both = yearly(at(2026, 10, 31, 12));
    assert_eq!(both.len(), 2);
    assert_eq!(both[0].header, 0x1860f);
    assert_eq!(both[1].header, 0x1860d);
    let quiet = at(2026, 12, 1, 0);
    assert_eq!(yearly(quiet), []);
    let listed = items(quiet);
    assert_eq!(listed.len(), 2, "this week's PvE and PvP bonuses");
    assert_eq!(listed[0], event_item(weekly_pve(quiet)).expect("PvE"));
}

/// The week that holds the epoch minute is week 0: `PvE` event 12, `PvP` 28;
/// `UNIX_2001` is the Unix time of 2001-01-01 00:00 UTC.
#[test]
fn the_epoch_week_picks_the_first_events() {
    assert_eq!(UNIX_2001, 978_307_200);
    let epoch = UNIX_2001 + WEEK_ORIGIN * 60;
    assert_eq!((weekly_pve(epoch), weekly_pvp(epoch)), (12, 28));
    let late = epoch + WEEK * 60 - 1;
    assert_eq!((weekly_pve(late), weekly_pvp(late)), (12, 28));
}

/// Every event either table can return has a row. Fails when event 25's row is
/// dropped.
#[test]
fn every_weekly_event_has_an_item() {
    for e in WEEKLY_PVE.iter().chain(&WEEKLY_PVP) {
        assert!(event_item(*e).is_some(), "event {e}");
    }
    assert_eq!(event_item(0), None);
}

/// The MOTD file's sections filtered by `exact` and
/// `partial` tokens for English (0) in America (0); `ChatFilter`, comments,
/// an unknown token and a non-matching language drop out; markup is
/// dropped from the texts.
#[test]
fn the_motd_file_lists_the_matching_sections() {
    use super::{FileItem, file_items};
    let ini = "\u{feff};[0]\r\n;header=\"commented\"\r\n\
        [0]\r\nexact=LangEnglish\r\nheader=\"One\"\r\ntext=\"See <a=1>here</a>.\"\r\n\
        [1]\r\nexact=LangFrench\r\nheader=\"Deux\"\r\ntext=\"x\"\r\n\
        [2]\r\npartial=LocEurope LocAmerica\r\nheader=\"Both\"\r\ntext=\"y\"\r\n\
        [3]\r\nexact=LangKlingon\r\nheader=\"Bad\"\r\ntext=\"z\"\r\n\
        [ChatFilter]\r\nheader=\"no\"\r\n";
    let bytes: Vec<u8> = ini.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let items = file_items(&bytes, 0, 0);
    assert_eq!(
        items,
        vec![
            FileItem {
                header: "One".into(),
                text: "See here.".into()
            },
            FileItem {
                header: "Both".into(),
                text: "y".into()
            },
        ]
    );
    // French (2) in Europe (2): only [1] and [2].
    let fr: Vec<String> = file_items(&bytes, 2, 2)
        .into_iter()
        .map(|i| i.header)
        .collect();
    assert_eq!(fr, ["Deux", "Both"]);
    assert_eq!(
        file_items(&[], 0, 0),
        Vec::<crate::login_motd::FileItem>::new()
    );
}

/// A token's bit follows from its language or territory id; names match
/// in any case; a list ors its tokens; an empty list is 0, an unknown name
/// `None`. Catches a location token shifted from 1 instead of `0x10000` and
/// pins the Chinese tokens' ids (CHS language 7, CHT territory 3).
#[test]
fn a_tokens_bit_follows_from_its_id() {
    assert_eq!(token_bits("LangEnglish"), Some(1));
    assert_eq!(token_bits("loceurope"), Some(0x1_0000 << 2));
    assert_eq!(token_bits("LangCHS LangCHT"), Some(0x80 | 0x40));
    assert_eq!(token_bits("LocCHS\tLocCHN"), Some(0x20_0000 | 0x40_0000));
    assert_eq!(token_bits("LocCHT"), Some(0x8_0000));
    assert_eq!(token_bits(""), Some(0));
    assert_eq!(token_bits("LangKlingon"), None);
    assert_eq!(LANGUAGE_TOKENS.len() + LOCATION_TOKENS.len(), 18);
}
