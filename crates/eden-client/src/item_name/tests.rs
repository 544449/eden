//! The wiki name's affixes, and both names decoded through a string service
//! over synthetic text files; plus a retail-gated print of survey items' names
//! in English and German.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic,
    reason = "test fixtures"
)]

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::*;
use crate::inventory::{HighDetail, ItemData, NO_PROFESSION};
use crate::skill::SkillRecord;
use crate::ui_strings::{NotServed, TextFiles};

/// Rune `r`'s name is string `r`.
struct Runes;

impl ItemTables for Runes {
    fn attribute_name(&self, _: u32) -> Option<u32> {
        None
    }
    fn skill(&self, _: u32) -> Option<&SkillRecord> {
        None
    }
    fn rune_name(&self, rune: u32) -> Option<u32> {
        Some(rune)
    }
}

/// The base name's string id.
const BASE: u32 = 1;
/// A prefix rune's name ("Fiery").
const PREFIX: u32 = 3;
/// A slot-B rune's name ("of Fortitude").
const SUFFIX: u32 = 4;

/// A rune code (`naming`'s `name_tests`): opcode 7, rune `r`, the slot bit.
const fn rune(r: u32, slot_b: bool) -> u32 {
    7 << 20 | r << 1 | if slot_b { 1 } else { 0 }
}

fn coded(id: u32) -> WireText {
    let mut u = encode_u32(id);
    u.push(TERM_FINAL);
    WireText::from_wire(u)
}

fn item(flags: u32, codes: Vec<u32>) -> Item {
    Item {
        data: ItemData {
            item_type: 0x1a,
            flags,
            ..ItemData::default()
        },
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            name: Some(coded(BASE)),
            codes,
            ..HighDetail::default()
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    }
}

/// The encoded text `(template, 10 base, 11 …)` as GWToolbox's `std::format`
/// builds it.
fn wiki(template: u32, affixes: &[u32]) -> WireText {
    let mut u = encode_u32(template);
    let ids = std::iter::once(BASE).chain(affixes.iter().copied());
    for (tag, id) in (eden_text::PARAM_SEGMENT_FIRST..).zip(ids) {
        u.push(tag);
        u.extend(encode_u32(id));
        u.push(TERM_INTERMEDIATE);
    }
    u.push(TERM_FINAL);
    WireText::from_wire(u)
}

/// `GetItemEncNameWithoutMods`: an upgradable affix goes, a fixed one
/// (interaction bit 14 prefix, 15 suffix) stays, in GWToolbox's templates.
///
/// Fails when every affix is kept (no bit tests).
#[test]
fn the_wiki_name_keeps_only_the_affixes_that_cannot_be_upgraded() {
    let codes = vec![rune(PREFIX, false), rune(SUFFIX, true)];
    let check = |flags: u32| wiki_coded_name(&item(flags, codes.clone()), &Runes);
    assert_eq!(check(0), Some(coded(BASE)), "both upgradable");
    assert_eq!(check(PREFIX_FIXED), Some(wiki(affix::A, &[PREFIX])));
    assert_eq!(check(SUFFIX_FIXED), Some(wiki(affix::B[0], &[SUFFIX])));
    assert_eq!(
        check(PREFIX_FIXED | SUFFIX_FIXED),
        Some(wiki(affix::AB[0], &[PREFIX, SUFFIX]))
    );
    let mut upgrade = item(PREFIX_FIXED | SUFFIX_FIXED, codes);
    upgrade.data.item_type = naming::TYPE_UPGRADE;
    assert_eq!(
        wiki_coded_name(&upgrade, &Runes),
        Some(coded(BASE)),
        "type 8"
    );
    let mut bare = item(0, Vec::new());
    bare.high = None;
    assert_eq!(wiki_coded_name(&bare, &Runes), None, "no high detail");
}

/// Records per synthetic file: one file holds ids `0..SPF`.
const SPF: u32 = 0x1000;
/// The session's language here.
const GERMAN: Language = Language(3);

/// One text file of `SPF` records, `texts` at their ids, the rest absent
/// (the layout of `ui_strings`' tests).
fn file(language: u8, texts: &[(u32, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for id in 0..SPF {
        let payload: Vec<u8> = texts
            .iter()
            .find(|(i, _)| *i == id)
            .map_or_default(|(_, s)| s.encode_utf16().flat_map(u16::to_le_bytes).collect());
        let size = u16::try_from(6 + payload.len()).unwrap();
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.push(16);
        out.push(0);
        out.extend_from_slice(&payload);
    }
    out.extend_from_slice(&[language, 0]);
    out
}

struct Files(HashMap<u8, Vec<u8>>);

impl TextFiles for Files {
    fn file(&self, language: Language, file_index: u32) -> Result<Option<Vec<u8>>, NotServed> {
        if file_index != 0 {
            return Ok(None);
        }
        Ok(self.0.get(&language.0).cloned())
    }
}

fn service() -> StringService {
    let templates = [
        (affix::A, "%str2% %str1%"),
        (affix::AB[0], "%str2% %str1% %str3%"),
        (naming::colour::ITEM_COMMON, "%str1%"),
        (naming::colour::ITEM_ENHANCE, "%str1%"),
    ];
    let mut en = vec![(BASE, "Sword"), (PREFIX, "Fiery"), (SUFFIX, "of Fortitude")];
    en.extend(templates);
    let mut de = vec![
        (BASE, "Schwert"),
        (PREFIX, "Feurig"),
        (SUFFIX, "der Tapferkeit"),
    ];
    de.extend(templates);
    let files = Files(HashMap::from([(0, file(0, &en)), (3, file(3, &de))]));
    StringService::spawn(files, SPF, 1, GERMAN, vec![Language::ENGLISH, GERMAN]).expect("a thread")
}

/// Polls `names` until `id`'s names land.
fn wait(service: &mut StringService, names: &mut ItemNames, id: u32) -> ItemName {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let _ = service.poll();
        names.poll(service);
        if let Some(n) = names.get(id) {
            return n;
        }
        assert!(Instant::now() < deadline, "nothing landed");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The complete name in the session's language (German here) and the wiki
/// name in English, each decoded; a released tracker keeps no wire.
///
/// Fails when the English one is asked for in the session's language.
#[test]
fn an_item_s_names_decode_in_the_session_language_and_in_english() {
    let mut service = service();
    let mut names = ItemNames::default();
    let sword = item(PREFIX_FIXED, vec![rune(PREFIX, false), rune(SUFFIX, true)]);
    names.request(&mut service, 7, &sword, &Runes);
    assert_eq!(names.get(7), None, "nothing landed yet");
    assert_eq!(
        wait(&mut service, &mut names, 7),
        ItemName {
            name: "Feurig Schwert der Tapferkeit".to_owned(),
            name_en: "Fiery Sword".to_owned(),
        }
    );
    names.release(&mut service);
    assert_eq!(service.wires(), 0);
    assert_eq!(names.get(7), None);
}

/// A survey item: what, type, interaction, codes, base name words.
type Survey = (&'static str, u8, u32, &'static [u32], &'static [u16]);

/// Retail: survey items (`naming`'s `survey_tests`) named in English and
/// German through the archive and the game executable's tables. Prints them; asserts
/// only that each name decodes to text.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn survey_items_are_named_from_the_retail_tables() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let tables = crate::skill::SkillData::from_exe(&exe).expect("item tables");
    let mut service = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    // (what, type, interaction, codes, base words).
    let survey: [Survey; 3] = [
        (
            "trader dye, colour 2",
            10,
            0x2108_0041,
            &[0x24d0_0201, 0x24e8_0002],
            &[0x285a],
        ),
        (
            "equipped sword with mods",
            27,
            0x2e03_0441,
            &[
                0x2798_140d,
                0x24b8_0200,
                0x2408_0093,
                0x2530_0126,
                0x2468_01de,
                0x2408_0165,
                0x2532_02ca,
                0x2278_320e,
                0xa7a8_160f,
            ],
            &[0x28d6],
        ),
        (
            "trader rune (base 0x593d)",
            8,
            0x2101_0600,
            &[
                0x25b8_0000,
                0x2408_01e6,
                0x2530_03cc,
                0x26d8_0500,
                0x2668_0000,
            ],
            &[0x8101, 0x593d],
        ),
    ];
    let items: Vec<Item> = survey
        .iter()
        .map(|&(_, item_type, flags, codes, base)| {
            let mut units = base.to_vec();
            units.push(TERM_FINAL);
            Item {
                data: ItemData {
                    item_type,
                    flags,
                    value: 1,
                    ..ItemData::default()
                },
                quantity: 1,
                formula: 0,
                salvageable: 0,
                high: Some(HighDetail {
                    model_id: 0,
                    count: 1,
                    name: Some(WireText::from_wire(units)),
                    codes: codes.to_vec(),
                }),
                at: None,
                profession: NO_PROFESSION,
                customized: false,
            }
        })
        .collect();
    for language in [Language::ENGLISH, GERMAN] {
        service.set_language(language);
        let mut names = ItemNames::default();
        for (id, it) in (0u32..).zip(&items) {
            names.request(&mut service, id, it, &tables);
        }
        for (id, (what, ..)) in (0u32..).zip(&survey) {
            let n = wait(&mut service, &mut names, id);
            println!(
                "language {}: {what}: name {:?}, name_en {:?}",
                language.0, n.name, n.name_en
            );
            assert!(!n.name.is_empty() && !n.name_en.is_empty(), "{what}");
        }
        names.release(&mut service);
    }
}
