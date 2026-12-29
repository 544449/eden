//! Merchant, collector, crafter and storage pages.

use eden_client::ui_strings::StringKey;

use super::status_pages::item;
use super::{BOW, FOCUS, SHIELD, SHOT_PROFESSION, SWORD, WAND, long_name, name};

/// The weaponsmith's Customize page's flat price (**invented**).
const CUSTOMIZE_PRICE: u32 = 250;

pub(super) fn vendor_view(trader: bool) -> eden_ui::game::vendor::VendorView {
    use eden_ui::game::vendor::{PageKind, PageView, RowView, VendorView};
    let rows = (1u8..=4)
        .zip([100, 250, 1_500, 12_000])
        .map(|(p, price)| RowView {
            item: u32::from(p),
            name: name(p),
            icon: None,
            price,
            count: None,
            craft: None,
        })
        .collect();
    VendorView {
        // A long merchant name (the overflow census).
        title: long_name(),
        tabs: if trader {
            vec![PageKind::TradeBuy, PageKind::TradeSell]
        } else {
            vec![PageKind::Buy, PageKind::Sell]
        },
        active: 0,
        page: PageView {
            kind: if trader {
                PageKind::TradeBuy
            } else {
                PageKind::Buy
            },
            rows,
            selected: Some(1),
            quantity: 3,
            quantity_shown: !trader,
            action_enabled: !trader,
            gold: 23_456,
            bags: Vec::new(),
            headers: Vec::new(),
            detail_shown: !trader,
            detail_price: 750,
            detail_desc: Some(name(6)),
            quote: trader.then_some(true),
            help: None,
            // The rune trader's buttons, the Monk's checked.
            professions: trader.then_some(eden_ui::game::vendor::ProfessionsView {
                checked: Some(SHOT_PROFESSION),
            }),
            detail_craft: None,
            collect: None,
        },
    }
}

/// The collector's page (**invented**, a Zaishen coin trader): the Buy
/// page's four rows as rewards, a trophy whose need is 5 with 2 still
/// needed, a profession name standing in for the `197` text, the second
/// reward chosen; Exchange disabled (still short).
pub(super) fn collect_view() -> eden_ui::game::vendor::VendorView {
    use eden_ui::game::vendor::{CollectView, PageKind};
    let mut v = vendor_view(false);
    v.tabs = vec![PageKind::Collect];
    v.page.kind = PageKind::Collect;
    v.page.quantity_shown = false;
    v.page.action_enabled = false;
    for row in &mut v.page.rows {
        row.price = 0;
    }
    v.page.collect = Some(CollectView {
        trophy: Some((None, COLLECT_NEED)),
        remaining: COLLECT_REMAINING,
        need_text: None,
        text: Some(name(7)),
    });
    v
}

/// The collector shot's trophy need and what is still needed.
const COLLECT_NEED: u32 = 5;

/// See [`COLLECT_NEED`].
const COLLECT_REMAINING: u32 = 2;

/// The crafter's page (**invented** recipes): each row one to four
/// materials (elements 0x26, 5, 0xc, 0x1d), the third short of its second
/// material, the last costing the stat too; the second selected at 2.
pub(super) fn craft_view() -> eden_ui::game::vendor::VendorView {
    use eden_ui::game::vendor::PageKind;
    use eden_ui::game::vendor::craft::{CellView, CraftView};
    const ELEMENTS: [u32; 4] = [0x26, 5, 0xc, 0x1d];
    let recipe = |n: usize, q: u32| {
        let mut cells = [None; 4];
        for (i, (cell, &element)) in cells.iter_mut().zip(&ELEMENTS).take(n).enumerate() {
            let need = q.saturating_mul(10);
            *cell = Some(CellView {
                element,
                need,
                have: if n == 3 && i == 1 {
                    need.checked_div(2).unwrap_or(0)
                } else {
                    need.saturating_mul(3)
                },
            });
        }
        CraftView {
            cells,
            stat: (n == 4).then_some((q.saturating_mul(2), 1)),
        }
    };
    let mut v = vendor_view(false);
    v.tabs = vec![PageKind::Craft];
    v.page.kind = PageKind::Craft;
    v.page.quantity = 2;
    v.page.detail_price = 500;
    for (i, row) in v.page.rows.iter_mut().enumerate() {
        row.craft = Some(recipe(i.saturating_add(1), 1));
    }
    v.page.detail_craft = Some(recipe(2, 2));
    v
}

/// The merchant's Sell page (**invented** rows): the bag selector with the
/// equipped group off, bag 2 missing, bag 3 off; two shown groups, the
/// second empty.
/// The weaponsmith's Customize page (**invented** rows, the Sell page's
/// groups): no row prices, the detail at [`CUSTOMIZE_PRICE`], the second
/// row chosen and Customize enabled.
pub(super) fn customize_view() -> eden_ui::game::vendor::VendorView {
    use eden_ui::game::vendor::PageKind;
    let mut v = sell_view();
    v.tabs = vec![PageKind::Customize];
    v.active = 0;
    v.page.kind = PageKind::Customize;
    for row in &mut v.page.rows {
        row.count = None;
        row.price = CUSTOMIZE_PRICE;
    }
    v.page.quantity = 1;
    v.page.quantity_shown = false;
    v.page.detail_price = CUSTOMIZE_PRICE;
    v.page.action_enabled = true;
    v
}

pub(super) fn sell_view() -> eden_ui::game::vendor::VendorView {
    use eden_client::vendor::bags::{EMPTY_BAG, EQUIPPED, ORDER};
    use eden_ui::game::vendor::{BagView, HeaderView, PageKind};
    let mut v = vendor_view(false);
    v.active = 1;
    v.page.kind = PageKind::Sell;
    for (i, row) in v.page.rows.iter_mut().enumerate() {
        row.count = Some(u16::try_from(i).map_or(1, |n| n.saturating_add(1)));
    }
    v.page.bags = ORDER
        .iter()
        .map(|&bag| BagView {
            bag,
            enabled: bag != 2,
            checked: !matches!(bag, EQUIPPED | 2 | 3),
        })
        .collect();
    v.page.headers = vec![
        HeaderView {
            before: 0,
            text: name(6),
        },
        HeaderView {
            before: v.page.rows.len(),
            text: StringKey::Id(EMPTY_BAG),
        },
    ];
    v
}

/// The storage page (**invented**): six unlocked panes of 25 slots (the
/// last the anniversary pane), the weapons in the first, and material storage
/// with three stacks.
pub(super) fn storage_view() -> eden_ui::game::inventory::storage::StorageView {
    use eden_ui::game::inventory::BagView;
    use eden_ui::game::inventory::storage::StorageView;
    /// A storage pane's slots.
    const PANE_SLOTS: usize = 25;
    /// The material storage bag's slots (`MaterialSlot::Count`).
    const MATERIAL_SLOTS: usize = 41;
    /// The first storage pane's bag slot.
    const FIRST_PANE: u8 = 7;
    /// The unlocked panes.
    const PANES: u8 = 6;
    /// `(element, stack)` in material storage.
    const MATERIALS: [(usize, u16); 3] = [(0x0b, 250), (0x10, 37), (0x1d, 1)];
    let pane = |items: &[(u32, u8)]| BagView {
        slots: (0..PANE_SLOTS)
            .map(|i| items.get(i).and_then(|&m| item(m)))
            .collect(),
        title: None,
    };
    let mut materials = BagView {
        slots: vec![None; MATERIAL_SLOTS],
        title: None,
    };
    for &(element, quantity) in &MATERIALS {
        if let Some(s) = materials.slots.get_mut(element) {
            *s = item(SWORD).map(|i| eden_ui::game::inventory::SlotItem { quantity, ..i });
        }
    }
    StorageView {
        panes: (0..PANES)
            .map(|i| {
                let items: &[(u32, u8)] = if i == 0 {
                    &[SWORD, SHIELD, BOW, WAND, FOCUS]
                } else {
                    &[]
                };
                (FIRST_PANE.saturating_add(i), pane(items))
            })
            .collect(),
        materials: Some(materials),
        anniversary: true,
        gold: 123_456,
        can_deposit: true,
        can_withdraw: true,
        can_deposit_materials: true,
    }
}
