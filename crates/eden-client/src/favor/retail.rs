//! The favor lines, the time strings and the skill against the retail data:
//! each id's English text. `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::{FAVOR_SKILL, TIME_TEMPLATE, TIME_UNITS, line};
use crate::retail_dat::one;
use crate::skill::{SkillData, SkillId};
use crate::ui_strings::{Language, StringKey, StringService, UiText};

fn plain(t: &UiText) -> String {
    crate::retail_dat::with_slots(t, |_| "#".to_owned())
}

/// A coded id's words as the string id (the value chain).
fn id_of(words: [u16; 2]) -> u32 {
    let digit = |w: u16| u32::from((w & 0x7fff).saturating_sub(0x100));
    let [hi, lo] = words;
    digit(hi)
        .saturating_mul(eden_text::value::VALUE_RADIX)
        .saturating_add(digit(lo))
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_favor_ids_say_what_gwtoolbox_reads_in_the_retail_data() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let skills = SkillData::from_exe(&exe).expect("skill tables");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    s.set_skills(skills.clone());
    let mut text =
        |id: u32| one(&mut s, StringKey::Id(id)).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
    let mut wrong = Vec::new();
    for (words, minutes) in line::ALL {
        let t = text(id_of(words));
        println!("line {words:04x?}: {t}");
        let want = if minutes { "minute" } else { "achievement" };
        if !(t.to_lowercase().contains("favor") && t.contains(want)) {
            wrong.push(t);
        }
    }
    // The broadcasts are encrypted in the archive.
    for words in [line::BROADCAST_MINUTES, line::BROADCAST_NEEDED] {
        println!("broadcast {words:04x?}: {}", text(id_of(words)));
    }
    let t = text(TIME_TEMPLATE);
    println!("time template {TIME_TEMPLATE:#x}: {t}");
    for ((_, unit), want) in TIME_UNITS
        .into_iter()
        .zip(["week", "day", "hour", "minute", "second"])
    {
        let u = text(unit);
        println!("unit {unit:#x}: {u}");
        if !u.contains(want) {
            wrong.push(u);
        }
    }
    let name = skills
        .get(SkillId(FAVOR_SKILL))
        .map(|r| r.name_id)
        .map(text);
    println!("skill {FAVOR_SKILL}: {name:?}");
    if name.as_deref() != Some("Favor of the Gods") {
        wrong.push(format!("{name:?}"));
    }
    // The word each language has for it: Eden's own texts use the same.
    let name_id = skills.get(SkillId(FAVOR_SKILL)).map_or(0, |r| r.name_id);
    for language in s.languages().to_vec() {
        s.set_language(language);
        let mut text = |id: u32| {
            one(&mut s, StringKey::Id(id)).map_or_else(|e| format!("<{e}>"), |t| plain(&t))
        };
        let name = text(name_id);
        println!("{language:?}: {name}");
        for (words, _) in line::ALL {
            println!("  {}", text(id_of(words)));
        }
        if name.is_empty() || name.starts_with('<') {
            wrong.push(format!("{language:?} {name}"));
        }
    }
    assert!(wrong.is_empty(), "differs: {wrong:?}");
}
