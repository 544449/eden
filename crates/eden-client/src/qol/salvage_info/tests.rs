use super::{ElementTable, FEATHER, SalvageInfo, element_name, is_rare, salvage_info};
use crate::agent_text::names::literal_name;
use crate::inventory::tools::{flag, item_type};
use crate::inventory::{HighDetail, Item, ItemData};
use crate::vendor::craft::{FormulaDef, Material};

/// Invented name ids, one per element (`0x9000 + element`).
fn names() -> ElementTable {
    ElementTable::from_names((0x9000..0x9000 + 42).collect())
}

fn sword(name: bool) -> Item {
    let data = ItemData {
        item_type: item_type::SWORD,
        ..ItemData::default()
    };
    let high = HighDetail {
        count: 1,
        name: name.then(|| literal_name("Sword")).flatten(),
        ..HighDetail::default()
    };
    Item {
        formula: 7,
        ..Item::detailed(data, high)
    }
}

fn def(elements: &[u32]) -> FormulaDef {
    FormulaDef {
        materials: elements
            .iter()
            .map(|&element| Material { element, count: 1 })
            .collect(),
        ..FormulaDef::default()
    }
}

/// `AppendSalvageInfo` 149: past `Feather` (11) is rare; 11 itself is
/// common. Catches `>=` for `>`.
#[test]
fn elements_past_feather_are_rare() {
    assert!(!is_rare(0));
    assert!(!is_rare(FEATHER));
    assert!(is_rare(FEATHER + 1));
    assert!(is_rare(40));
}

/// The formula's materials split into the two lists in its order, by
/// their element names. Catches a lost order or a wrong split.
#[test]
fn a_salvageable_item_lists_its_formula_materials() {
    let t = names();
    let info = salvage_info(&sword(true), Some(&def(&[6, 16, 1, 27])), |e| t.name(e));
    assert_eq!(
        info,
        Some(SalvageInfo {
            common: vec![0x9006, 0x9001],
            rare: vec![0x9010, 0x901b],
        })
    );
}

/// No section: an unsalvageable item (green, usable, no formula), an item
/// with no name, a formula with no materials, no named material. A
/// material without a name is left out. Catches each gate dropped.
#[test]
fn the_gates_leave_the_section_out() {
    let t = names();
    let name = |e| t.name(e);
    let mats = def(&[6]);
    let mut green = sword(true);
    green.data.flags = flag::GREEN;
    assert_eq!(salvage_info(&green, Some(&mats), name), None);
    let mut usable = sword(true);
    usable.data.flags = flag::USABLE;
    assert_eq!(salvage_info(&usable, Some(&mats), name), None);
    let mut no_formula = sword(true);
    no_formula.formula = 0;
    assert_eq!(salvage_info(&no_formula, Some(&mats), name), None);
    assert_eq!(salvage_info(&sword(false), Some(&mats), name), None);
    assert_eq!(salvage_info(&sword(true), None, name), None);
    assert_eq!(salvage_info(&sword(true), Some(&def(&[])), name), None);
    assert_eq!(salvage_info(&sword(true), Some(&def(&[99])), name), None);
    assert_eq!(
        salvage_info(&sword(true), Some(&def(&[99, 12])), name),
        Some(SalvageInfo {
            common: Vec::new(),
            rare: vec![0x900c],
        })
    );
}

/// The client's element table: 42 rows, every one named; row 0 is
/// `0x9df`, past the table is no name.
#[test]
fn the_client_element_table_names_every_element() {
    let t = ElementTable::client();
    assert_eq!(t.len(), 42);
    assert_eq!(element_name(0), Some(0x9df));
    assert_eq!(element_name(FEATHER), Some(0x9eb));
    assert_eq!(element_name(41), Some(0x0001_3b6b));
    assert_eq!(element_name(42), None);
    assert!((0..42).all(|e| t.name(e).is_some_and(|id| id != 0)));
}
