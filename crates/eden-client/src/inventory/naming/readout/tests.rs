//! The readout over two items: a sword with fourteen words, and a leg armor in
//! the left hand's place, without a name or words.

use super::*;
use crate::inventory::{HighDetail, NO_PROFESSION};
use crate::skill::{SkillId, SkillRecord};

/// The sword's words, as sent.
const SWORD: [u32; 14] = [
    0x2798_1409,
    0x24b8_0200,
    0x2768_009e,
    0x2408_0098,
    0x2530_0130,
    0x2468_01e2,
    0x2408_00dd,
    0x2530_01bb,
    0x2348_1a00,
    0x2408_015c,
    0x2532_02b8,
    0x22d8_0005,
    0xa7a8_160f,
    0xa498_7800,
];

fn item(data: ItemData, high: Option<HighDetail>) -> Item {
    Item {
        data,
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high,
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    }
}

fn sword(name: &[u16], codes: &[u32]) -> Item {
    let data = ItemData {
        file_id: 9454,
        item_type: 27,
        material: 3,
        color: 9,
        value: 0,
        flags: 0x3e11_1100,
    };
    let high = HighDetail {
        model_id: 18114,
        count: 1,
        name: Some(WireText::from_wire(name.to_vec())),
        codes: codes.to_vec(),
    };
    item(data, Some(high))
}

fn leg_armor() -> Item {
    let data = ItemData {
        file_id: 425,
        item_type: 19,
        material: 9,
        color: 9,
        value: 0,
        flags: 0x3011_1106,
    };
    item(data, None)
}

/// Attribute `a` is string `0x1000 + a`, a rune `r` `0x2000 + r`, and the
/// one skill the sword names `0x3000`.
struct Tables(SkillRecord);

impl Tables {
    fn new() -> Self {
        Self(SkillRecord {
            id: SkillId(0x1e2),
            name_id: 0x3000,
            ..SkillRecord::default()
        })
    }
}

impl ItemTables for Tables {
    fn attribute_name(&self, attribute: u32) -> Option<u32> {
        0x1000_u32.checked_add(attribute)
    }
    fn skill(&self, skill: u32) -> Option<&SkillRecord> {
        (skill == self.0.id.0).then_some(&self.0)
    }
    fn rune_name(&self, rune: u32) -> Option<u32> {
        0x2000_u32.checked_add(rune)
    }
}

/// The leg armor's row: a Mesmer's.
const HOSE: TableRow = TableRow {
    row: 91,
    name_id: 0xda42,
    profession: 5,
};

fn worn(slot: EquipSlot, id: u32, item: Option<&Item>) -> WornSlot<'_> {
    WornSlot {
        slot,
        id,
        item,
        table: None,
    }
}

/// A string's coded words, its line breaks (string 2) as line ends.
#[allow(
    clippy::unnecessary_wraps,
    reason = "a reader as `Readout::lines` takes it"
)]
fn words(t: &WireText) -> Option<String> {
    Some(t.redacted_words().replace(" 0002 0102 0002 ", "\n"))
}

/// All fourteen words print raw and in order, each with what it adds: the four
/// without an arm "unknown", the requirement and the damage type no line of
/// their own, the prefix and the suffix a new name, the rest a line. Catches a
/// word left out, a word explained that the game does not read, and an unknown
/// one passed over.
#[test]
fn every_word_of_a_sword_is_printed_with_its_text() {
    let sword = sword(&[0x279d, 0], &SWORD);
    let slots = [worn(EquipSlot::RightHand, 1090, Some(&sword))];
    let lines = Readout::of(&slots, &Tables::new()).lines(&words);
    let row = |n: usize| {
        let start = format!("  word {n:>2}: ");
        let at = lines.iter().position(|l| l.starts_with(&start));
        at.and_then(|at| lines.get(at)?.strip_prefix(&start))
            .unwrap_or_else(|| panic!("no word {n} in {lines:#?}"))
    };
    for (n, code) in (1..).zip(SWORD) {
        assert!(
            row(n).starts_with(&format!("{code:08x} (op ")),
            "{}",
            row(n)
        );
    }
    for n in [3, 4, 7, 10] {
        assert!(row(n).ends_with("): unknown"), "{}", row(n));
    }
    for n in [1, 2] {
        assert!(row(n).ends_with("): no line of its own"), "{}", row(n));
    }
    for n in [5, 8] {
        assert!(row(n).contains("): the name becomes "), "{}", row(n));
    }
    for n in [6, 9, 11, 12, 13, 14] {
        assert!(!row(n).contains("unknown"), "{}", row(n));
        assert!(!row(n).contains("no line"), "{}", row(n));
        assert!(!row(n).contains("the name becomes"), "{}", row(n));
    }
    assert!(!lines.iter().any(|l| l.starts_with("  word 15")));
    let all = lines.join("\n");
    for part in [
        "\n1090 | 0 right hand | ",
        " | blue | 27 ",
        " | not sent (0xb) | 9454 (0x24EE) | 18114 | 09 00 ",
        " | 3 | 0 | 0x3E111100 | ",
        "\nslot 0 (right hand), item 1090, raw:\n  dye word 0x0009, count 1, quantity 1, \
         formula 0, salvageable 0, customized no\n  flags 0x100 ",
        "; 0x4000000 has an inscription",
        "\n  coded name 279d 0000\n",
    ] {
        assert!(all.contains(part), "{part} not in\n{all}");
    }
    let cells = |start: &str| {
        let row = lines.iter().find(|l| l.starts_with(start));
        row.map(|l| l.split(" | ").count())
    };
    assert_eq!(cells("1090 | "), cells("item no. | "), "{all}");
}

/// An armor piece in a slot that is not its own stays there, says what was not
/// sent, and takes the table's name only marked as such; an empty slot and an
/// item without data are both listed. Catches a slot skipped, and a name shown
/// as if the server had sent it.
#[test]
fn an_item_without_words_prints_what_came_where_it_came() {
    let legs = leg_armor();
    let slots = [
        worn(EquipSlot::RightHand, 0, None),
        WornSlot {
            table: Some(HOSE),
            ..worn(EquipSlot::LeftHand, 1091, Some(&legs))
        },
        worn(EquipSlot::Head, 1094, None),
    ];
    let lines = Readout::of(&slots, &Tables::new()).lines(&words);
    let has = |line: &str| assert!(lines.iter().any(|l| l == line), "{line} in {lines:#?}");
    has("0 | 0 right hand | empty");
    has("1094 | 6 head | no item data sent");
    has("  no coded name sent");
    has("  no modifier words sent");
    let all = lines.join("\n");
    for part in [
        "\n1091 | 1 left hand | ",
        " (looked up, not sent) | common | 19 ",
        " | not sent (0xb), table: ",
        " (5) | 425 (0x1A9) | not sent | 09 00 ",
        " | 0x30111106 | no modifier words sent\n",
        "count not sent",
        "looked up in the game's PvP item table by model file and type: row 91, ",
        "0x4 drawn as part of the body",
    ] {
        assert!(all.contains(part), "{part} not in\n{all}");
    }
}

/// The rarity is the game's name colour, read from the flags of an item sent
/// without a name too. Catches a red `PvP` armor called common, and the flags'
/// order swapped.
#[test]
fn the_rarity_is_read_without_a_name() {
    let rarities = [
        (0x2, "common"),
        (0x40_0002, "purple"),
        (0x42_0002, "gold"),
        (0x42_0012, "green"),
        (0x1042_0012, "red"),
    ];
    for (flags, rarity) in rarities {
        let mut armor = leg_armor();
        armor.data.flags = flags;
        let slots = [worn(EquipSlot::Legs, 1091, Some(&armor))];
        let lines = Readout::of(&slots, &Tables::new()).lines(&words);
        let row = lines.iter().find(|l| l.starts_with("1091 | "));
        let cell = row.and_then(|l| l.split(" | ").nth(3));
        assert_eq!(cell, Some(rarity), "0x{flags:X}");
    }
}

/// The profession is the one sent for the item, and the table's only beside it,
/// marked. Catches the table's shown as sent, and a sent one called "not sent".
#[test]
fn a_profession_that_was_not_sent_is_not_guessed() {
    let any = TableRow {
        profession: ANY_PROFESSION,
        ..HOSE
    };
    let cases = [
        (NO_PROFESSION, None, "not sent (0xb)"),
        (NO_PROFESSION, Some(HOSE), "not sent (0xb), table: text (5)"),
        (NO_PROFESSION, Some(any), "not sent (0xb), table: any (0xb)"),
        (5, None, "text (5)"),
        (1, Some(HOSE), "text (1), table: text (5)"),
    ];
    for (sent, table, expected) in cases {
        let mut armor = leg_armor();
        armor.profession = sent;
        let slots = [WornSlot {
            table,
            ..worn(EquipSlot::Legs, 1091, Some(&armor))
        }];
        let lines = Readout::of(&slots, &Tables::new()).lines(&|_| Some("text".to_owned()));
        let row = lines.iter().find(|l| l.starts_with("1091 | "));
        let cell = row.and_then(|l| l.split(" | ").nth(5));
        assert_eq!(cell, Some(expected));
    }
}

/// A name inside an item's name is `<name>` in every string handed out and in
/// the coded words. Catches a player's name in a report.
#[test]
fn a_name_inside_an_items_name_is_never_handed_out() {
    let name: Vec<u16> = "Zyx".encode_utf16().collect();
    let mut coded = vec![0x0a35, 0x0107];
    coded.extend_from_slice(&name);
    coded.extend_from_slice(&[0x0001, 0]);
    let sword = sword(&coded, &SWORD);
    let slots = [worn(EquipSlot::RightHand, 1090, Some(&sword))];
    let readout = Readout::of(&slots, &Tables::new());
    let mark: Vec<u16> = "<name>".encode_utf16().collect();
    let holds = |t: &WireText, run: &[u16]| t.units().windows(run.len()).any(|w| w == run);
    for texts in [readout.texts(), readout.window_texts()] {
        assert!(texts.iter().any(|t| holds(t, &mark)), "the name's texts");
        assert!(!texts.iter().any(|t| holds(t, &name)));
    }
    let view = readout.slots(&words);
    let shown = view.first().and_then(|s| s.item.as_ref()?.name.as_ref());
    let shown = shown.expect("its coloured name");
    assert!(holds(shown, &mark) && !holds(shown, &name), "the window's");
    let all = readout.lines(&words).join("\n");
    assert!(
        all.contains("coded name 0a35 0107 <name> 0001 0000"),
        "{all}"
    );
}

/// Every coded string the lines read is in [`Readout::texts`], so the caller
/// asked for all of them. Catches a text printed as "not read" for good.
#[test]
fn every_text_the_lines_read_is_asked_for() {
    let (sword, legs) = (sword(&[0x279d, 0], &SWORD), leg_armor());
    let slots = [
        worn(EquipSlot::RightHand, 1090, Some(&sword)),
        WornSlot {
            table: Some(HOSE),
            ..worn(EquipSlot::LeftHand, 1091, Some(&legs))
        },
    ];
    let readout = Readout::of(&slots, &Tables::new());
    let texts = readout.texts();
    let lines = readout.lines(&|t| texts.contains(t).then(|| "text".to_owned()));
    assert!(!lines.iter().any(|l| l.contains("not read")), "{lines:#?}");
}

/// A window's view of the same items: the name in its rarity's colour template,
/// the table's marked as looked up, the lines, the raw values, and what each
/// word adds; every string it hands out was asked for. Catches a name in the
/// wrong colour, a looked-up one shown as sent, and an unknown word passed
/// over.
#[test]
fn the_window_view_has_the_coloured_names_and_the_raw_values() {
    let (sword, legs) = (sword(&[0x279d, 0], &SWORD), leg_armor());
    let slots = [
        worn(EquipSlot::RightHand, 1090, Some(&sword)),
        WornSlot {
            table: Some(HOSE),
            ..worn(EquipSlot::LeftHand, 1091, Some(&legs))
        },
        worn(EquipSlot::Chest, 0, None),
        worn(EquipSlot::Head, 1094, None),
    ];
    let readout = Readout::of(&slots, &Tables::new());
    let texts = readout.window_texts();
    let read = |t: &WireText| {
        assert!(texts.contains(t), "not asked for: {}", t.redacted_words());
        words(t)
    };
    let view = readout.slots(&read);
    let ids: Vec<_> = view.iter().map(|s| (s.number, s.id)).collect();
    assert_eq!(ids, [(0, 1090), (1, 1091), (2, 0), (6, 1094)]);
    let item = |n: usize| view.get(n).and_then(|s| s.item.as_ref());
    assert!(item(2).is_none() && item(3).is_none());
    let (sword, legs) = (item(0).expect("the sword"), item(1).expect("the armor"));

    let in_colour = |name: &Option<WireText>, template: u32| {
        let name = name.as_ref().expect("a name");
        assert!(texts.contains(name), "its name was not asked for");
        let open = text_id(template).expect("a template");
        let open = open.units().split_last().map_or(&[][..], |(_, head)| head);
        name.units().starts_with(open)
    };
    assert!(in_colour(&sword.name, colour::ITEM_ENHANCE));
    assert!(in_colour(&legs.name, colour::ITEM_COMMON));
    assert!(!sword.looked_up && legs.looked_up);

    assert!(sword.lines.len() > 1 && legs.lines.is_empty());
    let raw = &sword.raw;
    let codes: Vec<u32> = raw.words.iter().map(|w| w.code).collect();
    assert_eq!(codes, SWORD);
    let unknown = raw.words.iter().filter(|w| w.unknown).count();
    let silent = raw.words.iter().filter(|w| w.gains.is_empty()).count();
    assert_eq!((unknown, silent), (4, 6));
    assert_eq!((raw.file, raw.model, raw.dye), (9454, Some(18114), [9, 0]));
    assert_eq!((raw.material, raw.value, raw.flags), (3, 0, 0x3e11_1100));
    assert_eq!((raw.item_type.0, &raw.profession), (27, &None));
    assert_eq!(raw.table_profession, None);

    let raw = &legs.raw;
    assert!(raw.words.is_empty() && raw.model.is_none());
    assert_eq!(raw.table_profession.as_ref().map(|p| p.0), Some(5));
}
