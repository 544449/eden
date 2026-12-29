//! Items as the server sends them (type, flags, value, codes and the coded base
//! name words, no player text), named as the client names them. The dyes'
//! expected names are the client's ("Vial of Dye [Blue]" …).

use super::*;
use crate::inventory::{HighDetail, ItemData, NO_PROFESSION};
use crate::retail_dat::slotted as plain;
/// One item: its label, type, flags, value, codes and base name words
/// (unterminated).
struct Fixture {
    what: &'static str,
    item_type: u8,
    flags: u32,
    value: u32,
    codes: &'static [u32],
    base: &'static [u16],
}

/// "Vial of Dye" (`0x285a`), as the dye trader lists it.
const DYE_BASE: &[u16] = &[0x285a];

const FIXTURES: &[Fixture] = &[
    Fixture {
        what: "trader dye, colour 2",
        item_type: 10,
        flags: 0x2108_0041,
        value: 1,
        codes: &[0x24d0_0201, 0x24e8_0002],
        base: DYE_BASE,
    },
    Fixture {
        what: "trader dye, colour 13",
        item_type: 10,
        flags: 0x2108_0041,
        value: 1,
        codes: &[0x24d0_0d01, 0x24e8_000d],
        base: DYE_BASE,
    },
    Fixture {
        what: "storage dye, colour 12",
        item_type: 10,
        flags: 0x2108_0041,
        value: 1,
        codes: &[0x24d0_0c01, 0x24e8_000c],
        base: DYE_BASE,
    },
    Fixture {
        what: "trader insignia",
        item_type: 8,
        flags: 0x2101_0600,
        value: 0,
        codes: &[
            0x25b8_0000,
            0x2408_01e6,
            0x2530_03cc,
            0x26d8_0500,
            0x2668_0000,
        ],
        base: &[0x8101, 0x593d],
    },
    Fixture {
        what: "storage insignia",
        item_type: 8,
        flags: 0x2101_0600,
        value: 25,
        codes: &[0x25b8_0000, 0x2408_01e3, 0xa530_03c6, 0xa728_0500],
        base: &[0x8101, 0x593c],
    },
    Fixture {
        what: "detail insignia",
        item_type: 8,
        flags: 0x2101_0601,
        value: 25,
        codes: &[
            0x25b8_0000,
            0x2408_01de,
            0xa530_03bc,
            0xa158_000a,
            0xa530_03bc,
            0xa118_000a,
        ],
        base: &[0x8101, 0x593b],
    },
    Fixture {
        what: "trader rune (base 0x59b8)",
        item_type: 8,
        flags: 0x2101_0600,
        value: 0,
        codes: &[
            0x25b8_0000,
            0x2408_020a,
            0x2530_0414,
            0x27e8_02a9,
            0x2668_0000,
        ],
        base: &[0x8101, 0x59b8],
    },
    Fixture {
        what: "trader rune (base 0x22b5)",
        item_type: 8,
        flags: 0x2112_0200,
        value: 0,
        codes: &[
            0x25b8_0000,
            0x2408_0212,
            0x2530_0425,
            0x2348_0a00,
            0x2668_0000,
        ],
        base: &[0x22b5],
    },
    Fixture {
        what: "trader rune (base 0x22b6)",
        item_type: 8,
        flags: 0x2112_0200,
        value: 0,
        codes: &[
            0x25b8_0000,
            0x2408_00bb,
            0x2530_0177,
            0x21e8_0003,
            0x2530_0177,
            0x20d8_004b,
            0x2668_0000,
        ],
        base: &[0x22b6],
    },
    Fixture {
        what: "trader rune (base 0x55bf)",
        item_type: 8,
        flags: 0x2112_0200,
        value: 0,
        codes: &[
            0x25b8_0000,
            0x2408_013d,
            0x2530_027b,
            0x21e8_2303,
            0x2530_027b,
            0x20d8_004b,
            0x2668_0000,
        ],
        base: &[0x55bf],
    },
    Fixture {
        what: "trader rune (base 0x1c71)",
        item_type: 8,
        flags: 0x2112_0600,
        value: 0,
        codes: &[
            0x25b8_0000,
            0x2408_0184,
            0x2530_0309,
            0x21e8_2c03,
            0x2530_0309,
            0x20d8_004b,
            0x2668_0000,
        ],
        base: &[0x8101, 0x1c71],
    },
    Fixture {
        what: "Mesmer rune, +1 Fast Casting",
        item_type: 8,
        flags: 0x2110_0201,
        value: 25,
        codes: &[0x25b8_0000, 0x2408_00af, 0x2530_015f, 0x21e8_0001],
        base: &[0x22b6],
    },
    Fixture {
        what: "Mesmer rune, +2 Domination Magic",
        item_type: 8,
        flags: 0x2150_0201,
        value: 50,
        codes: &[
            0x25b8_0000,
            0x2408_00b5,
            0x2530_016b,
            0x21e8_0202,
            0x2530_016b,
            0x20d8_0023,
        ],
        base: &[0x22b6],
    },
    Fixture {
        what: "Mesmer rune, +3 Illusion Magic",
        item_type: 8,
        flags: 0x2112_0201,
        value: 100,
        codes: &[
            0x25b8_0000,
            0x2408_00bb,
            0x2530_0177,
            0x21e8_0103,
            0x2530_0177,
            0x20d8_004b,
        ],
        base: &[0x22b6],
    },
    Fixture {
        what: "Vigor rune, rank 1",
        item_type: 8,
        flags: 0x2110_0201,
        value: 25,
        codes: &[0x25b8_0000, 0x2408_00ff, 0x2530_01ff, 0x27e8_02c2],
        base: &[0x22b5],
    },
    Fixture {
        what: "Vigor rune, rank 2",
        item_type: 8,
        flags: 0x2150_0201,
        value: 50,
        codes: &[0x25b8_0000, 0x2408_0100, 0x2530_0201, 0x27e9_02c2],
        base: &[0x22b5],
    },
    Fixture {
        what: "Vigor rune, rank 3 (storage)",
        item_type: 8,
        flags: 0x2112_0200,
        value: 25,
        codes: &[0x25b8_0000, 0x2408_0101, 0x2530_0203, 0x27ea_02c2],
        base: &[0x22b5],
    },
    Fixture {
        what: "Absorption rune, rank 1",
        item_type: 8,
        flags: 0x2110_0201,
        value: 25,
        codes: &[0x25b8_0000, 0x2408_00fc, 0x2530_01f9, 0x27e8_02ea],
        base: &[0x22ba],
    },
    Fixture {
        what: "Absorption rune, rank 3",
        item_type: 8,
        flags: 0x2112_0201,
        value: 100,
        codes: &[0x25b8_0000, 0x2408_00fe, 0x2530_01fd, 0x27ea_02ea],
        base: &[0x22ba],
    },
    Fixture {
        what: "equipped sword with mods",
        item_type: 27,
        flags: 0x2e03_0441,
        value: 220,
        codes: &[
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
        base: &[0x28d6],
    },
    Fixture {
        what: "inventory material",
        item_type: 11,
        flags: 0x2008_0221,
        value: 3,
        codes: &[0x2508_0900],
        base: &[0x22d8, 0xa4a4, 0xed0d, 0x4304],
    },
    Fixture {
        what: "inventory armour with an insignia",
        item_type: 16,
        flags: 0x2011_0007,
        value: 200,
        codes: &[
            0x21f8_1101,
            0x2408_01fa,
            0x2628_0001,
            0x2408_00bf,
            0x2530_017f,
            0x21e8_1403,
            0x2530_017f,
            0x20d8_004b,
            0xa3c8_5000,
            0x8040_0000,
            0xa0f8_1400,
            0xa530_03f4,
            0xa128_000a,
        ],
        base: &[0x8102, 0x0a1c],
    },
    Fixture {
        what: "equipped armour with an insignia",
        item_type: 19,
        flags: 0x2011_0007,
        value: 400,
        codes: &[
            0x2628_0001,
            0x2408_00bf,
            0x2530_017f,
            0x21e8_1403,
            0x2530_017f,
            0x20d8_004b,
            0x2408_01e8,
            0xa3c8_5000,
            0x8040_0000,
            0xa0f8_1400,
            0x8070_03d0,
            0x8090_0000,
            0xa530_03d0,
            0xa0f8_0a00,
        ],
        base: &[0x8102, 0x0a5e],
    },
    // An inventory wand: an inscription-slot rune, then `0x28a` attribute 23.
    Fixture {
        what: "inventory wand, 0x28a attribute 23",
        item_type: 22,
        flags: 0x2e12_0441,
        value: 336,
        codes: &[
            0x2798_0a0a,
            0x24b8_0500,
            0x2408_022a,
            0x2530_0455,
            0x28a8_1704,
            0x2408_0165,
            0x2532_02ca,
            0x2278_320f,
            0x2698_0004,
            0xa7a8_160b,
        ],
        base: &[0x8101, 0x434c, 0xcc16, 0xbfcc, 0x4753],
    },
];

fn item(f: &Fixture) -> Item {
    let mut units = f.base.to_vec();
    units.push(TERM_FINAL);
    Item {
        data: ItemData {
            item_type: f.item_type,
            flags: f.flags,
            value: f.value,
            ..ItemData::default()
        },
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            model_id: 0,
            count: 1,
            name: Some(WireText::from_wire(units)),
            codes: f.codes.to_vec(),
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    }
}

/// A dye's name is string `0x934` with `base` and string `8` of the colour: the
/// colour in the B affix, the dyed `B` template. A non-`PvP` unique dye keeps
/// its base name; an inscription written first keeps the B affix. Fails when
/// the `0x24d` arm does not write it ("Vial of Dye" alone).
#[test]
fn a_dye_is_named_by_its_colour() {
    let dye = item(&FIXTURES[0]);
    let colour = text_id(0x86e).expect("Blue");
    let b = encode(affix::DYE, &[Param::Str(&colour)]).expect("b");
    let base = dye
        .high
        .as_ref()
        .and_then(|h| h.name.clone())
        .expect("base");
    let want = encode(affix::B[1], &[Param::Str(&base), Param::Str2(&b)]).expect("want");
    assert_eq!(coded_name_with(&dye, flag::NONE, 0, &NoTables), Some(want));

    let mut unique = dye.clone();
    unique.data.flags |= 0x10;
    assert_eq!(
        coded_name_with(&unique, flag::NONE, 0, &NoTables),
        Some(base),
        "a non-PvP unique keeps the base name"
    );
    let parts = name_parts(&dye, flag::NONE, &NoTables);
    assert_eq!(parts.affix_b, Some(AffixB::Dye(0x86e)));
    assert!(parts.dyed);
}

/// Attribute `a` is named `0x1000 + a`; no rune has a text of its own.
struct Attributes;

impl ItemTables for Attributes {
    fn attribute_name(&self, attribute: u32) -> Option<u32> {
        0x1000_u32.checked_add(attribute)
    }
    fn skill(&self, _: u32) -> Option<&crate::skill::SkillRecord> {
        None
    }
}

/// A profession rune ("Mesmer Rune": an inscription-slot rune with no text,
/// then `0x21e` attribute 0): the B affix takes the attribute's name. Fails
/// when the `0x21e` arm does not write it.
#[test]
fn a_profession_rune_takes_its_attribute_name() {
    let rune = FIXTURES
        .iter()
        .find(|f| f.what == "trader rune (base 0x22b6)")
        .map(item)
        .expect("fixture");
    let parts = name_parts(&rune, flag::NONE, &Attributes);
    assert_eq!(
        parts.affix_b,
        Some(AffixB::Ranked {
            rank: 0x95c,
            attribute: 0x1000
        })
    );
}

/// One skill's record; attributes as [`Attributes`].
struct OneSkill(crate::skill::SkillRecord);

impl ItemTables for OneSkill {
    fn attribute_name(&self, attribute: u32) -> Option<u32> {
        0x1000_u32.checked_add(attribute)
    }
    fn skill(&self, skill: u32) -> Option<&crate::skill::SkillRecord> {
        (skill == self.0.id.0).then_some(&self.0)
    }
}

/// The five remaining B affix writers. The wand (`0x28a` attribute 23 after an
/// inscription-slot rune) takes the profession suffix `0x135b1`; invented codes
/// for the four with no survey fixture: `0x241` the attribute's name, `0x242`
/// the skill's in the `8` wrapper, `0x222` / `0x224` right after a `vs.` code 8
/// the slaying name ([`SLAYING`]`[kind]`), not without the code 8; the first
/// writer keeps the slot. Fails when the `0x28a` arm does not write.
#[test]
fn the_remaining_slot_writers_name_their_affix() {
    use super::describe::{PROFESSION_SUFFIX, SLAYING};
    let wand = FIXTURES
        .iter()
        .find(|f| f.what.starts_with("inventory wand"))
        .map(item)
        .expect("fixture");
    let parts = name_parts(&wand, flag::NONE, &Attributes);
    assert_eq!(parts.affix_b, Some(AffixB::Text(0x135b1)));
    assert!(PROFESSION_SUFFIX.contains(&(23, 0x135b1)));
    let with = |codes: Vec<u32>| {
        let mut it = wand.clone();
        if let Some(h) = it.high.as_mut() {
            h.codes = codes;
        }
        name_parts(&it, flag::NONE, &Attributes).affix_b
    };
    // `0x2530_0455` is the wand's inscription-slot rune (it sets `seen & 4`).
    let rune = 0x2530_0455;
    assert_eq!(
        with(vec![rune, 0x2418_1405]),
        Some(AffixB::Text(0x1000 + 0x14)),
        "0x241: the attribute's name"
    );
    assert_eq!(with(vec![0x2418_1405]), None, "0x241 needs the rune first");
    assert_eq!(
        with(vec![0x0080_0300, 0x2228_0f00]),
        Some(AffixB::Text(SLAYING[3])),
        "0x222 after code 8 kind 3"
    );
    assert_eq!(
        with(vec![0x0080_0500, 0x2248_0f00]),
        Some(AffixB::Text(SLAYING[5])),
        "0x224 after code 8 kind 5"
    );
    assert_eq!(with(vec![0x2228_0f00]), None, "0x222 alone writes nothing");
    assert_eq!(
        with(vec![rune, 0x28a8_1704, 0x2418_1405]),
        Some(AffixB::Text(0x135b1)),
        "the first writer keeps the slot"
    );
    // `0x242`: the skill `code & 0x3ffff` (here 706), its name in the
    // wrapper.
    let tables = OneSkill(crate::skill::SkillRecord {
        id: crate::skill::SkillId(706),
        name_id: 0x2222,
        ..crate::skill::SkillRecord::default()
    });
    let mut it = wand.clone();
    if let Some(h) = it.high.as_mut() {
        h.codes = vec![rune, 0x2420_02c2];
    }
    assert_eq!(
        name_parts(&it, flag::NONE, &tables).affix_b,
        Some(AffixB::Skill(0x2222)),
        "0x242: the skill's name"
    );
}

/// The survey items decoded through the retail string table and the exe's
/// tables (`SkillData::from_exe`, the tables `set_tables` hands over): the
/// dyes read as the client's, the runes and insignias read their own names
/// (not the bare base name). They read "Survivor Insignia", "Prodigy's Insignia
/// [Mesmer]", "Rune of Vitae", "Mesmer Rune of Minor Fast Casting" / "… Major
/// Domination Magic" / "… Superior Illusion Magic", "Barbed Crystalline Sword",
/// "Dreadnought Elite Platemail Helm".
#[test]
#[ignore = "requires the real Gw.dat and Gw.exe (EDEN_GAME_DAT)"]
#[allow(clippy::too_many_lines, reason = "one retail survey, listed in order")]
fn the_survey_items_decode_as_the_client_names_them() {
    use crate::ui_strings::{Language, StringKey, StringService};

    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let tables = crate::skill::SkillData::from_exe(&exe).expect("skill tables");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    // The text runs, a number slot as `{n}`, and the slots'
    // values (the numbers a frame draws into them).
    let mut decode_slots = |w: WireText| -> (String, Vec<crate::ui_strings::ParamText>) {
        let h = s.submit_wire(w);
        let text = match crate::retail_dat::one(&mut s, StringKey::Wire(h)) {
            Ok(t) => (plain(&t), t.params().to_vec()),
            Err(_) => Default::default(),
        };
        s.release(h);
        text
    };
    let mut decode = |w: WireText| decode_slots(w).0;
    let mut names = Vec::new();
    for f in FIXTURES {
        let it = item(f);
        let base = decode(it.high.as_ref().and_then(|h| h.name.clone()).expect("base"));
        let name = decode(coded_name_with(&it, flag::NONE, 0, &tables).expect("name"));
        println!("{}: {base:?} -> {name:?}", f.what);
        names.push((f, base, name));
    }
    let name_of = |what: &str| {
        names
            .iter()
            .find(|(f, _, _)| f.what == what)
            .map_or_else(String::new, |(_, _, n)| n.clone())
    };
    assert_eq!(name_of("trader dye, colour 2"), "Vial of Dye [Blue]");
    assert_eq!(name_of("trader dye, colour 13"), "Vial of Dye [Pink]");
    assert_eq!(name_of("storage dye, colour 12"), "Vial of Dye [White]");
    // The rank word by the attribute bonus (the retail
    // client's names).
    assert_eq!(
        name_of("Mesmer rune, +1 Fast Casting"),
        "Mesmer Rune of Minor Fast Casting"
    );
    assert_eq!(
        name_of("Mesmer rune, +2 Domination Magic"),
        "Mesmer Rune of Major Domination Magic"
    );
    assert_eq!(
        name_of("Mesmer rune, +3 Illusion Magic"),
        "Mesmer Rune of Superior Illusion Magic"
    );
    assert_eq!(name_of("trader rune (base 0x22b5)"), "Rune of Vitae");
    // The `0x28a` wand's profession suffix (decoded name printed above).
    assert!(
        name_of("inventory wand, 0x28a attribute 23").ends_with("of the Ranger"),
        "{}",
        name_of("inventory wand, 0x28a attribute 23")
    );
    // The 0x27e runes (the compound skill): the skill's name and
    // the rank word.
    assert_eq!(name_of("Vigor rune, rank 1"), "Rune of Minor Vigor");
    assert_eq!(name_of("Vigor rune, rank 2"), "Rune of Major Vigor");
    assert_eq!(
        name_of("Vigor rune, rank 3 (storage)"),
        "Rune of Superior Vigor"
    );
    assert_eq!(
        name_of("Absorption rune, rank 1"),
        "Warrior Rune of Minor Absorption"
    );
    assert_eq!(
        name_of("Absorption rune, rank 3"),
        "Warrior Rune of Superior Absorption"
    );
    for (f, base, name) in &names {
        if f.item_type == 8 {
            assert_ne!(name, base, "{}: the rune's own name", f.what);
        }
    }
    // `0x25b` (target 0) ends an insignia's description with the
    // client's "Attaches to: Armor".
    let insignia = FIXTURES
        .iter()
        .find(|f| f.what == "trader insignia")
        .map(item)
        .expect("fixture");
    let (desc, values) = decode_slots(
        super::describe::coded_description(&insignia, 0xff, 0, 0, &tables).expect("description"),
    );
    println!("trader insignia description: {desc:?}");
    assert!(desc.contains("Attaches to: Armor"), "{desc}");
    // `0x26d` (Health +5 per piece, Survivor Insignia): the
    // numbers are slots the frame fills ("Health +15 (on chest armor)" …),
    // not text runs; the three lines carry 15, 10 and 5.
    assert!(desc.contains("Health +{0} (on chest armor)"), "{desc}");
    let expected: Vec<_> = ["15", "10", "5"]
        .iter()
        .map(|v| crate::ui_strings::ParamText::expected(v))
        .collect();
    assert_eq!(values, expected);
}
