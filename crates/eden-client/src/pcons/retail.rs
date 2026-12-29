//! The pcons' effect skill ids against the retail executable: each id's
//! own name (skill table row → its name id → the archive's English text)
//! must name the effect GWCA's constant does. `#[ignore]`: needs the game executable
//! beside `EDEN_GAME_DAT`.

use std::time::{Duration, Instant};

use super::effect;
use crate::retail_dat::{one, plain};
use crate::skill::{SkillData, SkillId};
use crate::ui_strings::{Language, StringKey, StringService};

/// Every effect id the rules read, with the words its English name holds.
const NAMES: [(u32, &str); 30] = [
    (effect::ESSENCE, "Essence of Celerity"),
    (effect::GRAIL, "Grail of Might"),
    (effect::ARMOR, "Armor of Salvation"),
    (effect::RED_ROCK, "Red Rock Candy"),
    (effect::BLUE_ROCK, "Blue Rock Candy"),
    (effect::GREEN_ROCK, "Green Rock Candy"),
    (effect::GOLDEN_EGG, "Golden Egg"),
    (effect::CANDY_APPLE, "Candy Apple"),
    (effect::CANDY_CORN, "Candy Corn"),
    (effect::CUPCAKE, "Birthday Cupcake"),
    (effect::PUMPKIN_PIE, "Pie Induced Ecstasy"),
    (effect::WAR_SUPPLIES, "Well-Supplied"),
    (effect::KABOB, "Drake Skin"),
    (effect::SKALEFIN_SOUP, "Skale Vigor"),
    (effect::PAHNAI_SALAD, "Pahnai Salad"),
    (effect::LUNAR_BLESSING, "Lunar Blessing"),
    (effect::SUGAR[0], "Sugar Rush"),
    (effect::SUGAR[1], "Sugar Rush"),
    (effect::SUGAR[2], "Sugar Rush"),
    (effect::SUGAR[3], "Sugar Jolt"),
    (effect::SUGAR[4], "Sugar Jolt"),
    (effect::INSIGHTS[0], "Adventurer's Insight"),
    (effect::INSIGHTS[1], "Berserker's Insight"),
    (effect::INSIGHTS[2], "Hero's Insight"),
    (effect::INSIGHTS[3], "Hunter's Insight"),
    (effect::INSIGHTS[4], "Lightbringer's Insight"),
    (effect::INSIGHTS[5], "Rampager's Insight"),
    (effect::INSIGHTS[6], "Slayer's Insight"),
    // Stalker's Ration and Bird's Eye Compass (`48c1790eb`).
    (effect::SEEK_AND_DESTROY, "Seek and Destroy"),
    (effect::BIRDS_EYE_VIEW, "Bird's Eye View"),
];

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_effect_ids_name_their_effects_in_the_retail_exe() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let skills = SkillData::from_exe(&exe).expect("skill tables");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    s.set_skills(skills.clone());
    let mut wrong = Vec::new();
    for (id, words) in NAMES {
        let rec = skills.get(SkillId(id)).expect("a row for the id");
        let name = one(&mut s, StringKey::Id(rec.name_id))
            .map_or_else(|e| format!("<{e}>"), |t| plain(&t));
        println!("skill {id}: {name}");
        if !name.contains(words) {
            wrong.push((id, words, name));
        }
    }
    assert!(wrong.is_empty(), "ids whose name differs: {wrong:?}");
}

/// The text ids whose English text is one of `names` exactly, by name,
/// found by walking the whole id space in batches.
fn ids_named(
    s: &mut StringService,
    names: &[&str],
) -> std::collections::BTreeMap<String, Vec<u32>> {
    const BATCH: u32 = 4096;
    let mut found = std::collections::BTreeMap::<String, Vec<u32>>::new();
    let mut start = 0_u32;
    let mut empty = 0_u32;
    loop {
        let end = start.saturating_add(BATCH);
        let keys: Vec<StringKey> = (start..end).map(StringKey::Id).collect();
        for &k in &keys {
            s.request(k);
        }
        let mut left: std::collections::HashSet<StringKey> = keys.iter().copied().collect();
        let mut any = false;
        let begun = Instant::now();
        while !left.is_empty() {
            for landed in s.poll() {
                if !left.remove(&landed.key) {
                    continue;
                }
                let StringKey::Id(id) = landed.key else {
                    continue;
                };
                if let Ok(t) = landed.result {
                    any = true;
                    let text = plain(&t);
                    if names.contains(&text.as_str()) {
                        found.entry(text).or_default().push(id);
                    }
                }
            }
            assert!(begun.elapsed() < Duration::from_secs(60), "a batch stalled");
            std::thread::sleep(Duration::from_millis(1));
        }
        // Past the id space every batch fails (a gap of a few files is not
        // the end).
        empty = if any { 0 } else { empty.saturating_add(1) };
        if empty >= 8 {
            return found;
        }
        start = start.saturating_add(BATCH);
    }
}

/// The refillers' German names (`de.tsv`) are the client's own German item
/// names: each English name's text ids, read in German, hold the German
/// line (names the archive keeps encrypted are skipped). Catches a German line
/// that is Eden's wording or still English. `#[ignore]`: needs the game
/// executable beside `EDEN_GAME_DAT`.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_refillers_german_names_are_the_clients() {
    use super::refiller::Refiller;
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let german = Language(3);
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut names: Vec<&str> = Refiller::ALL.iter().map(|r| r.chat_name()).collect();
    names.push("Birthday Cupcake");
    let found = ids_named(&mut s, &names);
    let mut wrong = Vec::new();
    for name in names {
        let ids = found.get(name).cloned().unwrap_or_default();
        let mut words = Vec::new();
        for id in ids {
            assert!(s.request_in(StringKey::Id(id), german), "no German table");
            let begun = Instant::now();
            let landed = loop {
                let _ = s.poll();
                let key = StringKey::Id(id);
                if let Some((_, l)) = s.poll_in(|l, k| l == german && k == key).pop() {
                    break l;
                }
                assert!(begun.elapsed() < Duration::from_secs(10), "nothing landed");
                std::thread::sleep(Duration::from_millis(1));
            };
            words.push(
                landed
                    .result
                    .map_or_else(|e| format!("<{e}>"), |t| plain(&t)),
            );
        }
        println!("{name}: {words:?}");
        // An encrypted name (most summoning stones) reads only with the key
        // the item arrives with: nothing to compare here.
        let Some(r) = Refiller::ALL.iter().find(|r| r.chat_name() == name) else {
            continue;
        };
        if words.is_empty() {
            continue;
        }
        let ours = crate::eden_text::template(r.name(), german);
        if !words.iter().any(|w| w == ours) {
            wrong.push((name, ours, words));
        }
    }
    assert!(
        wrong.is_empty(),
        "German lines that are not the client's: {wrong:#?}"
    );
}
