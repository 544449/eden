#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    reason = "test fixtures"
)]

use std::fmt::Write as _;

use eden_text::{CodedString, Param, Piece, parse};

use super::*;
use crate::inventory::{HighDetail, ItemData};

/// Every lookup hits: attribute `a` is `0x1000 + a`, every skill is one row,
/// runes and upgrades name `0x2000 + n`.
struct Tables(SkillRecord);

impl Tables {
    fn new() -> Self {
        Self(SkillRecord {
            name_id: 0x3000,
            description_id: 0x3001,
            ..SkillRecord::default()
        })
    }
}

impl ItemTables for Tables {
    fn attribute_name(&self, attribute: u32) -> Option<u32> {
        (attribute <= 0x32).then_some(0x1000 + attribute)
    }

    fn skill(&self, _skill: u32) -> Option<&SkillRecord> {
        Some(&self.0)
    }

    fn rune_name(&self, rune: u32) -> Option<u32> {
        Some(0x2000 + rune)
    }

    fn upgrade_text(&self, index: u32) -> Option<u32> {
        Some(0x2000 + index)
    }
}

fn item(item_type: u8, flags: u32, value: u32, codes: &[u32]) -> Item {
    Item {
        data: ItemData {
            item_type,
            value,
            flags,
            ..ItemData::default()
        },
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            count: 1,
            codes: codes.to_vec(),
            ..HighDetail::default()
        }),
        at: None,
        profession: crate::inventory::NO_PROFESSION,
        customized: false,
    }
}

/// `op` with `hi` and `lo`.
const fn code(op: u32, hi: u32, lo: u32) -> u32 {
    op << 20 | hi << 8 | lo
}

/// The coded tree as `id(params)` pieces, space-joined; numbers `#n`.
fn show(s: &CodedString) -> String {
    let mut out = String::new();
    for (n, piece) in s.pieces.iter().enumerate() {
        if n > 0 {
            out.push(' ');
        }
        match piece {
            Piece::Literal(units) => out.push_str(&String::from_utf16_lossy(units)),
            Piece::Coded(c) => {
                write!(out, "{:x}", c.id).expect("write");
                if !c.params.is_empty() {
                    let params: Vec<String> = c
                        .params
                        .iter()
                        .map(|p| match p {
                            Param::Number { value, .. } => format!("#{value}"),
                            Param::Literal { text, .. } => String::from_utf16_lossy(text),
                            Param::Segment { inner, .. } => show(inner),
                        })
                        .collect();
                    write!(out, "({})", params.join(",")).expect("write");
                }
            }
        }
    }
    out
}

fn describe(item: &Item) -> String {
    let wire = coded_description(item, flag::ALL, 0, 0, &Tables::new()).expect("a description");
    let bytes: Vec<u8> = wire.units().iter().flat_map(|u| u.to_le_bytes()).collect();
    show(&parse(&bytes).expect("parses"))
}

/// An axe: `0x27a`'s range with its requirement (`0x279`), then the value
/// line in buffer 2, after a line break.
#[test]
fn a_weapon_shows_its_damage_requirement_and_value() {
    let axe = item(
        2,
        1,
        35,
        &[
            code(0x279, 0x12, 9) | GROUP_END,
            code(0x27a, 28, 6) | GROUP_END,
        ],
    );
    assert_eq!(
        describe(&axe),
        "93b(988(94e,#6,#28)) 93e(9a8(9a9(1012,#9))) 2 93e(98a(959,9c2(#35)))"
    );
}

/// The value line prices the stack the item holds now: a `313` that set the
/// count to 3 after a detail that said 1 shows 3 x 35.
#[test]
fn the_value_line_prices_the_current_count() {
    let mut axe = item(2, 1, 35, &[]);
    axe.quantity = 3;
    assert_eq!(describe(&axe), "93e(98a(959,9c2(#105)))");
}

/// The static tables' sub-tables start where their lists do.
#[test]
fn the_static_sub_tables_start_at_their_lists() {
    let list = |base, end| static_list(base, end).collect::<Vec<_>>();
    assert_eq!(list(rows::MINION_COUNTS, 0), [1, 3, 5]);
    assert_eq!(list(rows::SPIRIT_COUNTS, 0), [1, 2, 3]);
    assert_eq!(list(rows::AFFECTED_COUNTS, 0), [1, 2, 3, 4]);
    assert_eq!(list(rows::HEALTH_PERCENTS, 0), [80, 60, 40, 20]);
    assert_eq!(
        list(rows::ARMOR_ATTRIBUTES, NO_TEXT),
        [0x82e, 0x830, 0x834, 0x836]
    );
    assert_eq!(
        attribute_group(0x2d),
        Some(&[0x838, 0x81e, 0x82c, 0x832, 0x862][..])
    );
    assert_eq!(
        attribute_group(0x32),
        Some(&[0x860, 0x864, 0x866, 0x862][..])
    );
    assert_eq!(static_entry(rows::TABLE_263, 1), Some(0x98c));
    assert_eq!(static_entry(rows::TABLE_267, 0), Some(0x98d));
    assert_eq!(static_entry(rows::TABLE_25E, 0), Some(0x98e));
    assert_eq!(static_entry(rows::TABLE_261, 4), Some(0x10f2c));
}

/// A colour-2 statement takes the rarity's colour (gold `0x940`), and two
/// statements of one priority are a line apart.
#[test]
fn modifiers_take_the_rarity_colour() {
    let rare = item(
        2,
        0x2_0000,
        0,
        &[
            code(0x223, 0, 15) | GROUP_END,
            code(0x21d, 10, 0) | GROUP_END,
        ],
    );
    assert_eq!(describe(&rare), "940(985(94c,#15)) 2 940(985(946,#10))");
}

/// `0x248` waits for the last of its kind; a later one alone writes.
#[test]
fn only_the_last_damage_range_writes() {
    let two = item(
        2,
        0,
        0,
        &[
            code(0x248, 10, 5) | GROUP_END,
            code(0x248, 20, 7) | GROUP_END,
        ],
    );
    assert_eq!(describe(&two), "93b(988(94e,#7,#20))");
}

/// Per-piece armour bonuses: a head ×3; an upgrade (any
/// other type) all three pieces with their conditions, between its type
/// statement (buffer 0) and its type line (buffer 2).
#[test]
fn per_piece_bonuses_follow_the_item_type() {
    let head = item(7, 0, 0, &[code(0x26c, 0, 1) | GROUP_END]);
    assert_eq!(describe(&head), "93c(984(94f,#3))");
    let rune = item(8, 0, 0, &[code(0x26c, 0, 1) | GROUP_END]);
    assert_eq!(
        describe(&rune),
        "93b(996) 2 93c(984(94f,#3)) 93e(9a8(ca67)) 2 93c(984(94f,#2)) 93e(9a8(ca68)) 2 \
         93c(984(94f,#1)) 93e(9a8(ca69)) 2 93e(997)"
    );
}

/// The type statements and the type line: a material in buffer 0, the
/// salvage hint in buffer 2.
#[test]
fn type_lines() {
    let material = item(0xb, 0x20, 0, &[]);
    assert_eq!(describe(&material), "93b(99a)");
    let salvage = item(0, 0, 0, &[]);
    assert_eq!(describe(&salvage), "93b(99d) 2 93e(99e)");
}

/// No codes, no flags, no value: nothing.
#[test]
fn a_plain_item_has_none() {
    let plain = item(2, 0, 0, &[]);
    assert_eq!(
        coded_description(&plain, flag::ALL, 0, 0, &Tables::new()),
        None
    );
}

/// Two conditions are joined by `0x9ab`.
#[test]
fn conditions_join() {
    let both = item(2, 0, 0, &[code(0x9, 0, 0), code(0x210, 0, 5) | GROUP_END]);
    // `9` "while attacking", then `0x210`'s own (none): one condition.
    assert_eq!(describe(&both), "93c(984(944,#5)) 93e(9a8(9b4))");
    let two = item(
        2,
        0,
        0,
        &[
            code(0x9, 0, 0),
            code(0x3, 0, 0),
            code(0x210, 0, 5) | GROUP_END,
        ],
    );
    assert_eq!(describe(&two), "93c(984(944,#5)) 93e(9a8(9b4 9ab 9ad))");
}

/// The blue bit the composer sets agrees with `enhanced`'s independent
/// version of the same rules, over every opcode and a spread of arguments whose
/// lookups hit (a missed lookup writes nothing in the client, which `enhanced`
/// counts as written: its assumption), item types and flags.
#[test]
fn the_blue_bit_agrees_with_enhanced() {
    let tables = Tables::new();
    let mut mismatches = Vec::new();
    let ops = (0u32..0x20).chain(0x200..0x290);
    for op in ops {
        for (h, l) in [(1, 1), (9, 9), (3, 2), (5, 1), (2, 3)] {
            for item_type in [2u8, 5, 7, 8, 0x13] {
                for flags in [0u32, 0x80_0000, 0x20_0000] {
                    let c = code(op, h, l) | GROUP_END;
                    let it = item(item_type, flags, 0, &[c]);
                    let ours = composer_blue(&it, &tables);
                    let theirs = super::super::enhanced(item_type, flags, &[c]);
                    if ours != theirs {
                        mismatches.push(format!(
                            "op {op:#x} hi {h} lo {l} type {item_type} flags {flags:#x}: \
                             composer {ours}, enhanced {theirs}"
                        ));
                    }
                }
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// Every template id the composer names resolves in the retail English
/// table (the names in `text` are those texts).
#[test]
#[ignore = "requires the real Gw.dat and Gw.exe"]
#[allow(clippy::too_many_lines, reason = "the id list")]
fn the_template_ids_resolve() {
    use std::time::{Duration, Instant};

    use crate::ui_strings::{Language, StringKey, StringService};
    use text as t;

    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut service = StringService::open(&dat, &exe, Language::ENGLISH).expect("opens");
    let mut ids = vec![
        t::LINE_BREAK,
        t::ONLY,
        t::MINUS,
        t::MINUS_PERCENT,
        t::HALVES,
        t::HALVES_OF,
        t::PLUS,
        t::PLUS_PERCENT,
        t::VALUE,
        t::VALUE_PERCENT,
        t::RANGE,
        t::TYPED_RANGE,
        t::LABELLED,
        t::PAIR,
        t::CONDITION,
        t::REQUIRES,
        t::REQUIRES_LEVEL,
        t::CONDITION_JOIN,
        t::VS_DAMAGE,
        t::VS_ELEMENTAL,
        t::VS_HEXED,
        t::VS,
        t::VS_PHYSICAL,
        t::STACKING,
        t::NON_STACKING,
        t::WHILE_BELOW,
        t::WHILE_ATTACKING,
        t::WHILE_CASTING,
        t::WHILE_ENCHANTED,
        t::WHILE_HEXED,
        t::WHILE_HOLDING,
        t::WHILE_STANCE,
        t::WHILE_BELOW_PERCENT,
        t::WHILE_ABOVE_PERCENT,
        t::WHILE_USING,
        t::WHILE_PREPARATION,
        t::WHILE_ACTIVATING,
        t::CHANCE_USING_SKILLS,
        t::GOLD,
        t::PLATINUM,
        t::PLATINUM_GOLD,
        t::PLATINUM_AND_GOLD,
        t::CUSTOMIZED_FOR,
        t::INFUSED,
        t::ARMOR,
        t::ARMOR_PENETRATION,
        t::ATTACK_SPEED,
        t::CASTING_TIME,
        t::CHANCE,
        t::USES_REMAINING,
        t::COLOR,
        t::CRITICAL_HIT,
        t::DAMAGE,
        t::DMG,
        t::ENERGY,
        t::ENERGY_ON_HIT,
        t::ENERGY_REGENERATION,
        t::HEALTH,
        t::HEALTH_REGENERATION,
        t::LIFE_DRAINING,
        t::LEVEL,
        t::LEVELS,
        t::MISS_CHANCE,
        t::SKILL_RECHARGE,
        t::VALUE_LABEL,
        t::ATTRIB_ENERGY,
        t::ATTRIB_ENERGY_RECOVERY,
        t::ATTRIB_HEALTH,
        t::ATTRIB_REGENERATION,
        t::SALVAGE_ITEM,
        t::UPGRADE_COMPONENT,
        t::RARE_MATERIAL,
        t::COMMON_MATERIAL,
        t::QUEST_ITEM,
        t::BOTH_HANDS,
        t::TWO_HANDED,
        t::UNIDENTIFIED,
        t::INSCRIPTION_NONE,
        t::NO_INSIGNIA,
        t::USE_SALVAGE_KITS,
        t::APPLY_UPGRADE,
        t::APPLY,
        t::GUILD_HALL,
        t::ONE_USE,
        t::USE_TO_OPEN,
        t::TAKE_OUT,
        t::SELLING_PRICE,
        t::DEDICATED,
        t::HOLDS_ITEMS,
        t::DOUBLE_ADRENALINE,
        t::ENCHANTMENTS_LONGER,
        t::FAST_RECHARGE,
        t::LENGTHENS,
        t::HIGHLY_SALVAGEABLE,
        t::IMPROVED_SALE,
        t::REDUCES,
        t::MINIONS,
        t::SPIRITS,
        t::ATTACHES_TO,
        t::DEPENDS_ON_LEVEL,
        t::ON_CHEST,
        t::ON_LEGS,
        t::ON_OTHER,
        t::PET_ALIVE,
        t::RECHARGING_SKILLS,
        t::AFFECTED_BY_SHOUT,
        t::AFFECTED_BY,
        t::NOT_AFFECTED_BY,
        t::AFFECTED_BY_MORE,
        t::DAMAGE_RECEIVED_UP,
        t::PER_SIGNET,
        t::RECEIVED_PHYSICAL,
        t::HALVES_ITEM_ATTRIBUTE,
        t::INSCRIPTION,
        t::INSCRIBABLE,
        t::ITEMS_ATTRIBUTE,
        t::TWO_HANDED_OF,
        t::RANK_LOWER,
        t::INFINITE,
        t::CONDITION_UNMET,
        t::CONDITION_MET,
    ];
    ids.extend(COLOURS.iter().copied().filter(|&c| c != NO_TEXT));
    ids.extend(DAMAGE_TYPES);
    ids.extend(SPECIES);
    ids.extend(CONDITIONS);
    ids.extend(DYES);
    ids.extend(
        STATIC
            .iter()
            .copied()
            .filter(|&v| v > 0x100 && v != NO_TEXT),
    );
    ids.sort_unstable();
    ids.dedup();
    for &id in &ids {
        service.request(StringKey::Id(id));
    }
    let deadline = Instant::now() + Duration::from_mins(2);
    let mut landed = Vec::new();
    while landed.len() < ids.len() {
        landed.extend(service.poll());
        assert!(
            Instant::now() < deadline,
            "only {} of {} landed",
            landed.len(),
            ids.len()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let failed: Vec<String> = landed
        .iter()
        .filter(|l| l.result.is_err())
        .map(|l| format!("{:?}", l.key))
        .collect();
    assert!(failed.is_empty(), "unresolved: {failed:?}");
}

/// An upgrade's target line (`0x25b`, the type in `hi`) is "Attaches to"
/// the type's name; a type with no name writes no such line.
#[test]
fn a_target_type_with_no_name_writes_no_attaches_to_line() {
    let attaches = format!("{:x}", text::ATTACHES_TO);
    let target = |ty: u32| describe(&item(8, 1, 0, &[code(0x25b, ty, 0) | GROUP_END]));
    let named = target(0);
    assert!(named.contains(&attaches), "{named}");
    for (ty, name) in TYPE_NAMES.iter().enumerate() {
        if name.is_none() {
            let line = target(u32::try_from(ty).expect("46 types"));
            assert!(!line.contains(&attaches), "type {ty}: {line}");
        }
    }
}

/// The bow-kind code has an arm on every item: only a bow gets its line, no
/// other item's code is unknown.
#[test]
fn a_bow_kind_on_another_item_is_read_without_a_line() {
    let kind = code(0x261, 1, 0);
    for ty in [item_type::BOW, item_type::DAGGERS] {
        assert!(
            code_use(&item(ty, 1, 0, &[]), kind) == CodeUse::Read,
            "{ty}"
        );
    }
    let two_handed = format!("{:x}", text::TWO_HANDED_OF);
    let line = |ty: u8| describe(&item(ty, 1, 35, &[kind | GROUP_END]));
    assert!(line(item_type::BOW).contains(&two_handed));
    assert!(!line(item_type::DAGGERS).contains(&two_handed));
}
