//! The Signet of Capture dialog's strings against the retail archive.
//! `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::{list_title, text};
use crate::retail_dat::{one, slotted as plain};
use crate::ui_strings::{Language, StringKey, StringService};

/// Each string decodes to its English text, the list titles with the
/// profession names in.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_capture_strings_decode() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let monk = crate::profession_string_id(3).expect("monk");
    let necro = crate::profession_string_id(4).expect("necromancer");
    let two = list_title(monk, Some(necro));
    let solo = list_title(monk, None);
    let mut wrong = Vec::new();
    for (key, want) in [
        (StringKey::Id(text::ACCEPT), "Capture"),
        (StringKey::Id(text::CANCEL), "Cancel"),
        (StringKey::Id(text::BOSSES), "Bosses in Range:"),
        (
            StringKey::Id(text::SOME_NEW),
            "Select one of the following skills, then press \"Capture.\" The selected skill \
             will permanently replace Signet of Capture in your skill list.",
        ),
        (
            StringKey::Id(text::ALL_KNOWN),
            "You have already learned all of the following skills. Seek out new bosses in \
             order to capture more skills.",
        ),
        (
            StringKey::Id(text::NONE),
            "No valid skills were found. You can only capture skills that correspond to \
             your professions.",
        ),
        (
            StringKey::nested(two.0, &two.1).expect("two"),
            "Monk/Necromancer Skills",
        ),
        (
            StringKey::nested(solo.0, &solo.1).expect("one"),
            "Monk Skills",
        ),
        // The caption.
        (StringKey::Id(text::CAPTION), "Skill Capture"),
        // The not-owned tip, a profession name standing
        // in for the skill's (any table string fills `%str1%`).
        (
            super::not_owned_tip(monk, 2).expect("chapter 2"),
            "You cannot capture Monk because your account does not have access to Guild \
             Wars Factions.",
        ),
        (
            StringKey::Id(super::CHAPTER_PRODUCT_NAMES[1]),
            "Guild Wars Prophecies",
        ),
        (
            StringKey::Id(super::CHAPTER_PRODUCT_NAMES[2]),
            "Guild Wars Factions",
        ),
        (
            StringKey::Id(super::CHAPTER_PRODUCT_NAMES[3]),
            "Guild Wars Nightfall",
        ),
        (
            StringKey::Id(super::CHAPTER_PRODUCT_NAMES[4]),
            "Guild Wars: Eye of the North",
        ),
        (
            StringKey::Id(super::CHAPTER_PRODUCT_NAMES[5]),
            "Bonus Mission Pack",
        ),
    ] {
        let shown = one(&mut s, key).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
        println!("{key:?}: {shown:?}");
        if shown != want {
            wrong.push(shown);
        }
    }
    assert!(wrong.is_empty(), "differs: {wrong:?}");
}

/// The skill tome window's strings (`super::super::tome`)
/// decode likewise, its list titles with the profession name in.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_tome_strings_decode() {
    use super::super::tome::{self, TomeBegin};
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let monk = crate::profession_string_id(3).expect("monk");
    let title = |elite: u8| {
        let t = TomeBegin::from_wire(1, 3, elite).expect("a tome");
        StringKey::nested(tome::list_title(&t), &[monk]).expect("a title")
    };
    let mut wrong = Vec::new();
    for (key, want) in [
        (StringKey::Id(tome::text::LEARN), "Learn"),
        (StringKey::Id(tome::text::CANCEL), "Cancel"),
        (
            StringKey::Id(tome::text::HELP),
            "Select a skill from the list below, and then press \"Learn\" to use the Tome. \
             The list only contains skills that have been unlocked for your account.",
        ),
        (title(0), "Monk Skills"),
        (title(1), "Elite Monk Skills"),
    ] {
        let shown = one(&mut s, key).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
        println!("{key:?}: {shown:?}");
        if shown != want {
            wrong.push(shown);
        }
    }
    assert!(wrong.is_empty(), "differs: {wrong:?}");
}
