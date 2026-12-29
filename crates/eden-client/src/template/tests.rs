//! The codec against a known code and the decoder's rejects.

use super::apply::{
    self, CREATE_FLAG, Equipped, PvpCreate, SkillTarget, chat_text, clean_name, equipment_apply,
    skills_apply, skills_can_apply,
};
use super::{
    BitReader, BitWriter, EQUIP_ITEM_BITS, EQUIP_MOD_BITS, EquipItem, EquipTemplate, SkillTemplate,
    TemplateError, TemplateTables, TemplateType, code_type, decode_equip, decode_skill,
    decode_skill_body, encode_equip, encode_skill,
};

/// A "Send to chat" code (`CtoS 100`).
const SAMPLE: &str = "OgkjYxXYpS8Weh/GDZ8G0GbGCAA";
/// Loading it sends `65 / 16 / 93`.
const RANGER: u32 = 2;
const PARAGON: u32 = 9;
const ATTRIBUTES: [(u32, u32); 3] = [(22, 12), (23, 8), (37, 10)];
const BAR: [u32; 8] = [1468, 2142, 447, 1603, 444, 436, 411, 2];
/// A Paragon skill on the bar.
const PARAGON_SKILL: u32 = 1603;
/// A common skill on the bar.
const COMMON_SKILL: u32 = 2;
/// A skill no template may name (equip type not 1, invented).
const VETOED: u32 = 3000;
/// The synthetic table's size (the client's skill row count).
const SKILLS: u32 = 0xd73;
/// A Ranger primary-only attribute (Expertise, as the synthetic table has it).
const PRIMARY_ONLY: u32 = 23;

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Ranger skills by default; [`PARAGON_SKILL`] Paragon, [`COMMON_SKILL`]
/// common, [`VETOED`] not templatable.
struct Tables;

impl TemplateTables for Tables {
    fn skill_count(&self) -> u32 {
        SKILLS
    }

    fn skill_columns(&self, skill: u32) -> Option<(u8, u8)> {
        let profession = match skill {
            PARAGON_SKILL => 9,
            COMMON_SKILL => 0,
            _ => 2,
        };
        Some((profession, u8::from(skill != VETOED)))
    }

    fn skill_alias(&self, _: u32) -> Option<u32> {
        None
    }

    fn attribute(&self, attribute: u32) -> Option<(u8, u32)> {
        match attribute {
            22 => Some((2, 0)),
            PRIMARY_ONLY => Some((2, 1)),
            37 => Some((9, 0)),
            38 => Some((9, 1)),
            _ => Some((11, 0)),
        }
    }
}

fn sample() -> SkillTemplate {
    let mut t = SkillTemplate {
        primary: RANGER,
        secondary: PARAGON,
        attribute_count: 3,
        skills: BAR,
        ..SkillTemplate::default()
    };
    for (i, (a, r)) in ATTRIBUTES.into_iter().enumerate() {
        t.attributes[i] = a;
        t.ranks[i] = r;
    }
    t
}

#[test]
fn the_sample_code_decodes_to_its_load() {
    let t = decode_skill(&units(SAMPLE), &Tables).expect("valid");
    assert_eq!(t, sample());
    assert_eq!(code_type(&units(SAMPLE)), Some(TemplateType::Skill));
    let apply = skills_apply(&t, &Tables);
    assert_eq!(apply.secondary, Some(9), "CtoS 65 {{agent, 9}}");
    assert_eq!(apply.attributes, ATTRIBUTES.to_vec(), "CtoS 16");
    assert_eq!(apply.bar, BAR, "CtoS 93");
}

#[test]
fn the_encoder_writes_the_sample_code_back() {
    assert_eq!(encode_skill(&sample()), units(SAMPLE));
}

#[test]
fn a_character_outside_the_alphabet_truncates() {
    let tail = format!("{SAMPLE}!!!!");
    assert_eq!(decode_skill(&units(&tail), &Tables), Ok(sample()));
    let (head, rest) = SAMPLE.split_at(10);
    let cut = format!("{head}!{rest}");
    assert_eq!(
        decode_skill(&units(&cut), &Tables),
        Err(TemplateError::Invalid),
        "the shortened body reads past the end"
    );
    let wide = [units(head), vec![0x0141], units(rest)].concat();
    assert_eq!(decode_skill(&wide, &Tables), Err(TemplateError::Invalid));
}

#[test]
fn the_decoder_refuses_what_the_client_refuses() {
    let reject = |edit: &dyn Fn(&mut SkillTemplate)| {
        let mut t = sample();
        edit(&mut t);
        decode_skill(&encode_skill(&t), &Tables)
    };
    assert_eq!(reject(&|t| t.primary = 0), Err(TemplateError::Invalid));
    assert_eq!(
        reject(&|t| t.secondary = 0),
        Err(TemplateError::Invalid),
        "37 is the Paragon's"
    );
    assert_eq!(reject(&|t| t.ranks[0] = 13), Err(TemplateError::Invalid));
    assert_eq!(
        reject(&|t| t.skills[0] = VETOED),
        Err(TemplateError::Invalid)
    );
    assert_eq!(
        reject(&|t| t.skills[0] = SKILLS),
        Err(TemplateError::Invalid)
    );
    // A primary-only attribute of the secondary.
    assert_eq!(
        reject(&|t| {
            t.primary = PARAGON;
            t.secondary = RANGER;
            t.skills = [0; 8];
        }),
        Err(TemplateError::Invalid),
        "Expertise on a secondary Ranger"
    );
    // No secondary and only Ranger content is legal.
    let ok = reject(&|t| {
        t.secondary = 0;
        t.attribute_count = 2;
        t.skills = [1468, 0, 0, 0, 0, 0, 0, COMMON_SKILL];
    });
    assert!(ok.is_ok(), "{ok:?}");
}

#[test]
fn a_forged_attribute_count_is_clamped_and_invalid() {
    let mut w = BitWriter::default();
    w.write(2, 0);
    w.write(4, RANGER);
    w.write(4, 0);
    w.write(4, 15);
    w.write(4, 2);
    for _ in 0..15 {
        w.write(6, 22);
        w.write(4, 1);
    }
    w.write(4, 0);
    for _ in 0..8 {
        w.write(8, 0);
    }
    let bytes = w.finish();
    let (t, ok) = decode_skill_body(&mut BitReader::new(&bytes), &Tables);
    assert!(!ok);
    assert_eq!(t.attribute_count, 15, "stored unclamped");
}

#[test]
fn the_header_gates_the_type_and_version() {
    let equip = EquipTemplate {
        count: 1,
        ..EquipTemplate::default()
    };
    let code = encode_equip(&equip);
    assert_eq!(decode_skill(&code, &Tables), Err(TemplateError::WrongType));
    assert_eq!(decode_equip(&units(SAMPLE)), Err(TemplateError::WrongType));
    // Version 1.
    let mut w = BitWriter::default();
    w.write(4, 14);
    w.write(4, 1);
    w.write(8, 0);
    let code = super::base64_encode(&w.finish());
    assert_eq!(decode_skill(&code, &Tables), Err(TemplateError::WrongType));
    assert_eq!(code_type(&code), None);
    // No header: the first nibble is consumed and the body follows.
    let body = super::encode_skill_bytes(&sample());
    let mut r = BitReader::new(&body);
    r.read(8);
    let mut w = BitWriter::default();
    w.write(4, 0);
    while !r.eof() {
        w.write(1, r.read(1));
    }
    let legacy = super::base64_encode(&w.finish());
    assert_eq!(decode_skill(&legacy, &Tables), Ok(sample()));
}

/// An equipment Load: `CtoS 134` × 6 (`slot, item, mods, color`).
const LOADED: [(u32, u32, &[u32], u32); 6] = [
    (0, 0x73, &[0x6f, 0x8f, 0x152], 9),
    (2, 0x26, &[0x122, 0x9e], 9),
    (3, 0x6a, &[0x122, 0x12d], 9),
    (4, 0x58, &[0x122, 0x12f], 9),
    (5, 0x12, &[0x122, 0x161], 9),
    (6, 0x3b, &[0x122, 0x12c], 9),
];

fn loaded() -> EquipTemplate {
    let mut t = EquipTemplate {
        count: 6,
        ..EquipTemplate::default()
    };
    for (out, (slot, item, mods, color)) in t.items.iter_mut().zip(LOADED) {
        *out = EquipItem {
            slot,
            item,
            mod_count: u32::try_from(mods.len()).unwrap_or(0),
            mods: [0; 3],
            color,
        };
        for (m, &v) in out.mods.iter_mut().zip(mods) {
            *m = v;
        }
    }
    t
}

#[test]
fn an_equipment_template_round_trips_into_its_creates() {
    assert_eq!((EQUIP_ITEM_BITS, EQUIP_MOD_BITS), (9, 9), "0x158 and 0x187");
    let code = encode_equip(&loaded());
    assert_eq!(code.first(), Some(&u16::from(b'P')));
    assert_eq!(code_type(&code), Some(TemplateType::Equipment));
    let t = decode_equip(&code).expect("valid");
    assert_eq!(t, loaded());
    // Every slot holds a replaceable PvP item.
    let pvp = Some(Equipped {
        pvp: true,
        pvp_index: 1,
    });
    let creates = equipment_apply(&t, true, |_| pvp);
    let want: Vec<PvpCreate> = t
        .used()
        .map(|i| PvpCreate {
            item: i.item,
            mod_count: i.mod_count,
            mods: i.mods,
            color: i.color,
            slot: i.slot,
            flag: CREATE_FLAG,
        })
        .collect();
    assert_eq!(creates, want);
}

#[test]
fn the_equipment_decoder_refuses_colour_1_and_large_ids() {
    let reject = |edit: &dyn Fn(&mut EquipItem)| {
        let mut t = loaded();
        edit(&mut t.items[1]);
        decode_equip(&encode_equip(&t))
    };
    assert_eq!(reject(&|i| i.color = 1), Err(TemplateError::Invalid));
    assert_eq!(reject(&|i| i.color = 14), Err(TemplateError::Invalid));
    assert_eq!(reject(&|i| i.item = 343), Err(TemplateError::Invalid));
    assert_eq!(reject(&|i| i.mods[0] = 390), Err(TemplateError::Invalid));
    assert!(reject(&|i| i.color = 0).is_ok());
}

#[test]
fn the_player_keeps_non_pvp_items_and_a_zero_index_keeps_the_slot_item() {
    let mut t = loaded();
    t.items[0].item = 0;
    let creates = equipment_apply(&t, true, |slot| match slot {
        0 => Some(Equipped {
            pvp: true,
            pvp_index: 0x40,
        }),
        2 => Some(Equipped {
            pvp: false,
            pvp_index: 0,
        }),
        _ => None,
    });
    let slots: Vec<u32> = creates.iter().map(|c| c.slot).collect();
    assert_eq!(slots, [0, 3, 4, 5, 6]);
    assert_eq!(creates.first().map(|c| c.item), Some(0x40));
    // A PvP item without an index: nothing to create for the player; a
    // hero's create carries the template's 0.
    let bare = |_| {
        Some(Equipped {
            pvp: true,
            pvp_index: 0,
        })
    };
    assert_eq!(equipment_apply(&t, true, bare).len(), 5);
    let hero = equipment_apply(&t, false, bare);
    assert_eq!(hero.first().map(|c| (c.slot, c.item)), Some((0, 0)));
}

/// An equipped item's index is its code `0x276`'s value, for a `PvP` item
/// and inside the table only.
#[test]
fn an_equipped_item_gives_its_own_pvp_index() {
    const PVP: u32 = 0x1000_0000;
    let codes = [0x2560_0009, 0x2760_0040, 0xc000_0000, 0x2760_0041];
    let of = |flags, codes: &[u32]| {
        let e = Equipped::of(flags, codes);
        (e.pvp, e.pvp_index)
    };
    assert_eq!(of(PVP | 2, &codes), (true, 0x40));
    assert_eq!(of(2, &codes), (false, 0), "not a PvP item");
    assert_eq!(of(PVP, &codes[2..]), (true, 0), "past the end marker");
    assert_eq!(of(PVP, &[0x2760_0156]), (true, 0x156), "the last item");
    assert_eq!(of(PVP, &[0x2760_0157]), (true, 0), "past the table");
}

/// The equipment check over the two tables' profession columns: a Mesmer's
/// chest (item 0x6a), and unlock 0x122 a Mesmer's insignia.
#[test]
fn the_equipment_check_reads_the_professions_of_the_armour() {
    use crate::pvp_catalogue::{
        ANY_PROFESSION, ITEM_COUNT, ITEM_STRIDE, PvpCatalogue, UNLOCK_COUNT, UNLOCK_STRIDE,
    };
    const MESMER: u8 = 5;
    let column = |count: usize, stride: usize, at: usize, own: usize| -> Vec<u8> {
        (0..count)
            .flat_map(|i| {
                let p = if i == own {
                    u32::from(MESMER)
                } else {
                    ANY_PROFESSION
                };
                let mut row = vec![0u8; stride];
                row[at..at + 4].copy_from_slice(&p.to_le_bytes());
                row
            })
            .collect()
    };
    let tables = PvpCatalogue::from_bytes(
        &column(ITEM_COUNT, ITEM_STRIDE, 0x10, 0x6a),
        &column(UNLOCK_COUNT, UNLOCK_STRIDE, 0x18, 0x122),
    )
    .expect("the synthetic tables");
    let t = loaded();
    let mesmer = apply::EquipTarget {
        observer: false,
        controlled: true,
        prebuilt: true,
        map: 0,
        primary: MESMER,
    };
    let check = |target: &apply::EquipTarget, t: &EquipTemplate| {
        apply::equipment_can_apply(target, t, &tables)
    };
    assert_eq!(check(&mesmer, &t), (true, 0, MESMER));
    let ranger = apply::EquipTarget {
        primary: 2,
        ..mesmer
    };
    assert_eq!(check(&ranger, &t), (false, apply::error::PRIMARY, MESMER));
    // With no item of its own, a slot asks its upgrades.
    let mut kept = t;
    kept.items[2].item = 0;
    assert_eq!(
        check(&ranger, &kept),
        (false, apply::error::PRIMARY, MESMER)
    );
    // A weapon's profession does not count, and nothing named is "any".
    let mut weapon = t;
    weapon.count = 1;
    weapon.items[0].item = 0x6a;
    assert_eq!(check(&ranger, &weapon), (true, 0, 11));
    let abroad = apply::EquipTarget { map: 7, ..mesmer };
    assert_eq!(check(&abroad, &t), (false, apply::error::NOT_HERE, MESMER));
    // The two refusals that come before the items: profession 0.
    let observer = apply::EquipTarget {
        observer: true,
        ..mesmer
    };
    assert_eq!(check(&observer, &t), (false, apply::error::NOT_HERE, 0));
    let roleplayer = apply::EquipTarget {
        prebuilt: false,
        ..mesmer
    };
    assert_eq!(check(&roleplayer, &t), (false, 0, 0));
}

/// The icons read the template's colour as a dye (0: undyed), never as a
/// packed shift; a row without a model has none.
#[test]
fn a_pvp_items_icon_takes_the_templates_dye() {
    use crate::pvp_catalogue::{
        ITEM_COUNT, ITEM_STRIDE, PvpCatalogue, UNLOCK_COUNT, UNLOCK_STRIDE,
    };
    let mut items = vec![0u8; ITEM_COUNT * ITEM_STRIDE];
    let mut unlocks = vec![0u8; UNLOCK_COUNT * UNLOCK_STRIDE];
    let put = |t: &mut Vec<u8>, at: usize, v: u32| t[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut items, ITEM_STRIDE, 100);
    put(&mut items, ITEM_STRIDE + 0xc, 6);
    put(&mut items, ITEM_STRIDE + 0x18, 4);
    put(&mut unlocks, UNLOCK_STRIDE, 200);
    put(&mut unlocks, UNLOCK_STRIDE + 0x10, 0x1_0000);
    let c = PvpCatalogue::from_bytes(&items, &unlocks).expect("the synthetic tables");
    let dye = |flags, color, material| crate::ui_art::ItemDye {
        flags,
        color,
        material,
    };
    assert_eq!(c.item_icon(1, 9), Some((100, dye(0x2000_0004, 9, 6))));
    assert_eq!(c.item_icon(2, 9), None);
    assert_eq!(c.unlock_icon(1), Some((200, dye(0x2001_0000, 0, 0))));
    assert_eq!(c.unlock_icon(2), None);
}

#[test]
fn can_apply_wants_an_outpost_the_primary_and_an_unlocked_secondary() {
    let t = sample();
    let here = SkillTarget {
        observer: false,
        map: 0,
        primary: 2,
        controlled: true,
        secondary_bits: 1 << 9,
        chapter: None,
    };
    assert_eq!(skills_can_apply(&here, &t, &Tables), 0);
    let explorable = SkillTarget { map: 1, ..here };
    assert_eq!(
        skills_can_apply(&explorable, &t, &Tables),
        apply::error::NOT_HERE
    );
    let warrior = SkillTarget { primary: 1, ..here };
    assert_eq!(
        skills_can_apply(&warrior, &t, &Tables),
        apply::error::PRIMARY
    );
    let locked = SkillTarget {
        secondary_bits: 0,
        ..here
    };
    assert_eq!(
        skills_can_apply(&locked, &t, &Tables),
        apply::error::SECONDARY_LOCKED
    );
    let heroic = SkillTarget {
        controlled: false,
        ..locked
    };
    assert_eq!(skills_can_apply(&heroic, &t, &Tables), 0, "heroes skip it");
}

#[test]
fn a_saved_name_is_cleaned_as_skill_save_cleans_it() {
    let clean = |s: &str| clean_name(&units(s)).map(|u| String::from_utf16_lossy(&u));
    assert_eq!(clean("  ..My: Build?  ").as_deref(), Some("My Build"));
    assert_eq!(clean("../x\\y").as_deref(), Some("xy"));
    assert_eq!(clean(" . "), None);
    assert_eq!(
        chat_text(&units("Ann's Skills"), &units("OA")),
        units("[Ann's Skills;OA]")
    );
}

/// What `/load` and `/pingbuild` may be handed — empty, whitespace, a build
/// name that is not a code, every prefix of a valid code, and long garbage — each decodes to an
/// error or a template without a panic, and the empty and non-code inputs are refused. **Fails
/// if** the decoder panics on truncation or accepts a name as a code.
#[test]
fn malformed_codes_from_a_chat_line_are_refused_without_a_panic() {
    assert!(decode_skill(&units(""), &Tables).is_err());
    assert!(decode_skill(&units("   "), &Tables).is_err());
    assert!(decode_skill(&units("my build"), &Tables).is_err());
    let code = encode_skill(&sample());
    for n in 0..code.len() {
        let _ = decode_skill(&code[..n], &Tables);
    }
    let garbage: Vec<u16> = (0..4096u32)
        .map(|i| u16::try_from(i % 200 + 32).unwrap_or(65))
        .collect();
    let _ = decode_skill(&garbage, &Tables);
    let _ = decode_equip(&garbage);
    assert!(decode_equip(&units("[name;code]")).is_err());
}

/// `GetPreferredSkillOrder`: the first
/// preferred bar holding exactly the loading bar's skills gives its order;
/// a bar missing one of them does not. **Fails if** a partial match
/// reorders or the first match is not the one taken.
#[test]
fn a_preferred_order_reorders_a_bar_of_the_same_skills() {
    use super::preferred_order;
    let bar = [1, 2, 3, 4, 5, 6, 7, 8];
    let other = [9, 2, 3, 4, 5, 6, 7, 8];
    let mine = [8, 7, 6, 5, 4, 3, 2, 1];
    let later = [2, 1, 3, 4, 5, 6, 7, 8];
    assert_eq!(preferred_order(&bar, &[other, mine, later]), Some(mine));
    assert_eq!(preferred_order(&bar, &[other]), None);
}

/// A code's type from the whole code: a skill code, an equipment code, a code
/// without the header (first nibble 1: equipment, else a skill bar), and the
/// refusals. **Fails if** only the header is read (a bad body passes) or a
/// legacy nibble-1 code is taken as a skill bar.
#[test]
fn the_type_from_code_decodes_the_whole_code() {
    use super::type_from_code;
    assert_eq!(
        type_from_code(&units(SAMPLE), &Tables),
        Some(TemplateType::Skill)
    );
    let equip = encode_equip(&loaded());
    assert_eq!(
        type_from_code(&equip, &Tables),
        Some(TemplateType::Equipment)
    );
    // The header kept, the body cut short.
    let cut = units(SAMPLE.get(..6).expect("ascii"));
    assert_eq!(code_type(&cut), Some(TemplateType::Skill));
    assert_eq!(type_from_code(&cut, &Tables), None);
    // An equipment body without the header, after nibble 1.
    let body = super::encode_equip_bytes(&loaded());
    let mut r = BitReader::new(&body);
    r.read(8);
    let mut w = BitWriter::default();
    w.write(4, 1);
    while !r.eof() {
        w.write(1, r.read(1));
    }
    let legacy = super::base64_encode(&w.finish());
    assert_eq!(
        type_from_code(&legacy, &Tables),
        Some(TemplateType::Equipment)
    );
    // GWToolbox's `auto_url` link repeats the address as its code: the
    // base64 stops at the `:`, and five characters hold no template.
    for bad in [
        "",
        "x",
        "Build",
        "zzzzzzzzzzzzzzzzzzzz",
        "https://a.invalid/x",
    ] {
        assert_eq!(type_from_code(&units(bad), &Tables), None, "{bad}");
    }
}
