#![allow(clippy::expect_used, reason = "test fixtures")]

use super::*;
use crate::inventory::{HighDetail, ItemData, NO_PROFESSION};

/// Two elements the fixtures use.
const IRON: u32 = 0x26;
const WOOD: u32 = 5;

/// A material item of `element` (code `0x250`, value 2 = the element),
/// `quantity` in the stack.
fn material(element: u32, quantity: u16) -> Item {
    Item {
        data: ItemData {
            item_type: MATERIAL_TYPE,
            ..ItemData::default()
        },
        quantity,
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            model_id: 0,
            count: 0,
            name: None,
            codes: vec![ELEMENT_OPCODE << 20 | element << 8],
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    }
}

fn cache(stacks: &[(u32, u32, u16)]) -> ElementCache {
    let mut cache = ElementCache::default();
    for &(id, element, quantity) in stacks {
        cache.add(id, &material(element, quantity));
    }
    cache
}

fn def(gold: u32, stat: u32, materials: &[(u32, u32)]) -> FormulaDef {
    FormulaDef {
        gold,
        stat,
        materials: materials
            .iter()
            .map(|&(element, count)| Material { element, count })
            .collect(),
        repeat: 1,
    }
}

/// The cache add: materials only, under their element (the default
/// without the code); counts summed, stacks in order.
#[test]
fn the_cache_sums_materials_by_element() {
    let mut c = cache(&[(1, IRON, 200), (2, WOOD, 10), (3, IRON, 50)]);
    let mut not_material = material(IRON, 99);
    not_material.data.item_type = 0;
    c.add(4, &not_material);
    let mut no_code = material(IRON, 7);
    no_code.high = None;
    c.add(5, &no_code);
    assert_eq!(c.count(IRON), 250);
    assert_eq!(c.stacks_of(IRON), &[(1, 200), (3, 50)]);
    assert_eq!(c.count(WOOD), 10);
    assert_eq!(
        c.count(ELEMENT_NONE),
        7,
        "no high detail: the default element"
    );
    assert_eq!(c.count(0x2a), 0, "past the table");
}

/// The affordable maximum: the least of gold, the stat and each material
/// over `count · multiplier`, then the caps 1 / 250 / 10.
#[test]
fn affordability_takes_the_least_then_caps() {
    let c = cache(&[(1, IRON, 250), (2, WOOD, 40)]);
    let funds = |gold, stat| Funds {
        gold,
        stat,
        cache: &c,
    };
    let d = def(100, 0, &[(IRON, 5), (WOOD, 2)]);
    // Gold 30, iron 250/5 = 50, wood 40/2 = 20 → 20, capped at 10.
    assert_eq!(max_affordable(&d, 1, &funds(3_000, 0), 0), 10);
    assert_eq!(max_affordable(&d, 1, &funds(3_000, 0), FLAG_BUY_250), 20);
    assert_eq!(
        max_affordable(&d, 2, &funds(3_000, 0), FLAG_BUY_250),
        10,
        "wood 40/4"
    );
    assert_eq!(max_affordable(&d, 1, &funds(3_000, 0), FLAG_CRAFT_ONE), 1);
    assert_eq!(
        max_affordable(&d, 1, &funds(99, 0), FLAG_BUY_250),
        0,
        "no gold"
    );
    let costly = def(0, 3, &[]);
    assert_eq!(max_affordable(&costly, 1, &funds(0, 10), FLAG_BUY_250), 3);
    assert_eq!(max_affordable(&costly, 1, &funds(0, 2), 0), 0);
    let free = def(0, 0, &[]);
    assert_eq!(
        max_affordable(&free, 1, &funds(0, 0), FLAG_BUY_250),
        BUY_MAX_STACKED
    );
    let zero = def(0, 0, &[(IRON, 0)]);
    assert_eq!(
        max_affordable(&zero, 1, &funds(0, 0), 0),
        0,
        "the client refuses it"
    );
}

/// The Craft click: gold per unit; whole stacks in order until the need is
/// held; over 16 stacks the error instead.
#[test]
fn the_order_gives_whole_stacks() {
    let c = cache(&[(1, IRON, 10), (2, IRON, 10), (3, IRON, 10), (4, WOOD, 5)]);
    let d = def(10, 0, &[(IRON, 15), (WOOD, 1)]);
    let CraftClick::Order(TransactCommand::Craft {
        item,
        quantity,
        gold,
        stacks,
        count,
    }) = craft_order(77, 1, &d, 1, &c)
    else {
        panic!("an order");
    };
    assert_eq!((item, quantity, gold), (77, 1, 10));
    assert_eq!(
        &stacks[..usize::from(count)],
        &[1, 2, 4],
        "15 iron: two stacks"
    );

    let CraftClick::Order(TransactCommand::Craft {
        stacks,
        count,
        gold,
        ..
    }) = craft_order(77, 2, &d, 1, &c)
    else {
        panic!("an order");
    };
    assert_eq!(gold, 20);
    assert_eq!(
        &stacks[..usize::from(count)],
        &[1, 2, 3, 4],
        "30 iron: three"
    );

    let many: Vec<(u32, u32, u16)> = (1..=17).map(|i| (i, IRON, 1)).collect();
    let d = def(0, 0, &[(IRON, 17)]);
    assert_eq!(
        craft_order(77, 1, &d, 1, &cache(&many)),
        CraftClick::TooManyStacks
    );
}

/// `VendorSession::craft`: only on the crafter's page and its own rows;
/// an order marks the page waiting, the stack error does not.
#[test]
fn the_session_crafts_on_its_page() {
    use super::super::{ServiceUpdate, VendorSession, service};
    let mut s = VendorSession::default();
    s.apply(ServiceUpdate::Begin { agent: 9 });
    s.apply(ServiceUpdate::Items(vec![77]));
    s.apply(ServiceUpdate::Inventory {
        service: service::CRAFT,
        factor: 1.0,
    });
    let c = cache(&[(1, IRON, 20)]);
    let d = def(10, 0, &[(IRON, 15)]);
    assert_eq!(s.craft(0, 78, 1, &d, 1, &c), None, "not offered");
    assert_eq!(s.craft(0, 77, 0, &d, 1, &c), None, "no quantity");
    assert!(matches!(
        s.craft(0, 77, 1, &d, 1, &c),
        Some(CraftClick::Order(_))
    ));
    assert!(s.pages()[0].pending);
    assert_eq!(
        s.apply(ServiceUpdate::Success {
            service: service::CRAFT
        }),
        Some(super::super::VendorEvent::Succeeded {
            service: service::CRAFT,
            sound: Some(SOUND_SUCCESS)
        })
    );
}

/// The retail executables' formula table (`crate::retail_exes`, oldest build
/// first): from the first build that reads it so on, every build does — about
/// fifteen hundred rows, formula 0 is 10 gold and 15 of element `0x26`, formula
/// 100 is 1000 gold, 25 of element 5 and 4 of element `0xc`. An older build may
/// hold another table. At least one reads.
#[test]
#[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
fn the_retail_formula_table_reads() {
    let Some(exes) = crate::retail_exes::executables() else {
        return;
    };
    let row_100 = [
        Material {
            element: 5,
            count: 0x19,
        },
        Material {
            element: 0xc,
            count: 4,
        },
    ];
    let mut read = 0;
    for exe in &exes {
        let file = exe.path.display();
        let bytes = std::fs::read(&exe.path).expect("a retail executable");
        let image = PeImage::parse(&bytes).expect("a PE");
        let outcome = FormulaTable::from_image(&image)
            .map_err(|e| format!("{e:?}"))
            .and_then(|table| {
                if !(1000..3000).contains(&table.len()) {
                    return Err(format!("{} rows", table.len()));
                }
                if table.get(0) != Some(&def(10, 0, &[(IRON, 15)])) {
                    return Err(format!("formula 0 {:?}", table.get(0)));
                }
                match table.get(100) {
                    Some(f) if f.gold == 1_000 && f.materials == row_100 => Ok(()),
                    other => Err(format!("formula 100 {other:?}")),
                }
            });
        match outcome {
            Ok(()) => read += 1,
            Err(e) if read == 0 => println!("{file} (build {}): an older table, {e}", exe.build),
            Err(e) => panic!("{file}: {e}"),
        }
    }
    assert!(read > 0, "no executable's formula table reads as expected");
}
