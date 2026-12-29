//! GWToolbox's `/withdraw` and `/deposit` (`Modules/ChatCommands.cpp`
//! `CmdWithdraw` / `CmdDeposit` 2858-2866 through `CmdGoldItemCommand`
//! 1756-1783): gold between the character and the Xunlai storage, or items by
//! model id (`InventoryManager::RefillUpToQuantity` 1821-1850 /
//! `StoreItems` 1852-1871).
//!
//! | GWToolbox / GWCA | Eden |
//! |---|---|
//! | `CmdGoldItemCommand`: one argument = gold (`max` / `all` = as much as fits, else a number ≤ 65535, `k`/`p` suffix ×1000); more = a quantity ≤ 65535 and model ids | [`parse`], [`GoldItemArg`] |
//! | GWCA `DepositGold(amount)` (`ItemMgr.cpp` 877-895): 0 = `min(1 000 000 − storage, character)`; else refused past the storage's 1 000 000 or the character's gold | [`deposit`] |
//! | GWCA `WithdrawGold(amount)` (897-915): 0 = `min(storage, 100 000 − character)`; else refused past the character's 100 000 or the storage's gold | [`withdraw`] |
//! | the chest packet (op 6 / 7) → the client's gold transfer order (`CtoS 124 {character, storage}`, the totals after) | `ItemOrder::TransferGold` (the storage window's gold prompt's own send) |
//! | GWCA `CanAccessXunlaiChest` (545-553): an outpost, not pre-Searing, not Melandru's Accord | [`can_access_storage`] |
//! | `RefillUpToQuantity`: per model, carried (Backpack..Equipment Pack) below `quantity` → the rest from storage (Material Storage..Storage 14), `move_item_to_inventory` | [`refill_up_to`] |
//! | `StoreItems`: per model, up to `quantity` from Backpack..Bag 2, `move_item_to_storage` | [`store_items`] |
//! | `WithdrawItemsByName` (the Daily Quests window's Nicholas menu): by coded name, the carried ones counted first | [`withdraw_by_name`] |
//!
//! OURS: a gold move of 0 sends nothing (GWCA sends the packet with 0, which
//! moves nothing). The syntax line is GWToolbox's English (`withdraw_syntax` /
//! `deposit_syntax`, 317-324) through `EdenText`.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) / GWCA. The two
//! limits are the client's: max deposit = `min(character, 1 000 000 − storage)`,
//! max withdraw = `min(storage, 100 000 − character)`, the client's own "all"
//! amounts. As GWCA does: an explicit amount past a limit is refused (the client's gold edit clamps
//! instead), and [`can_access_storage`] (the client opens the storage when the server's chest
//! interaction says so, without this check).

#[cfg(test)]
mod tests;

use crate::inventory::{Inventory, Item, ItemOrder};
use crate::qol::storage_move::{self, StoragePrefs, bag_slot};

/// The storage gold limit (the client's deposit cap, `1000000`).
pub const STORAGE_GOLD_MAX: u32 = 1_000_000;
/// The character gold limit (the client's withdraw cap, `100000`).
pub const CHARACTER_GOLD_MAX: u32 = 100_000;
/// `CmdGoldItemCommand`'s quantity bound (`<= 0xFFFF`).
const QUANTITY_MAX: u32 = 0xFFFF;
/// The `k` / `p` suffix's factor.
const PLATINUM: u32 = 1000;

/// What a `/withdraw` or `/deposit` line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoldItemArg {
    /// Gold; 0 = as much as fits (`max`, `all`).
    Gold(u32),
    /// Items: up to `quantity` of each model id.
    Items {
        /// The quantity.
        quantity: u16,
        /// The model ids.
        models: Vec<u32>,
    },
}

/// `CmdGoldItemCommand`'s arguments (after the command word); `None` is
/// GWToolbox's "Incorrect syntax" line.
#[must_use]
pub fn parse(args: &[String]) -> Option<GoldItemArg> {
    let uint = |s: &str| crate::qol::dialog::parse_uint(s, 10);
    match args {
        [] => None,
        [amount] => {
            if amount == "max" || amount == "all" {
                return Some(GoldItemArg::Gold(0));
            }
            let (digits, factor) = match amount.strip_suffix(['k', 'p']) {
                Some(d) => (d, PLATINUM),
                None => (amount.as_str(), 1),
            };
            let n = uint(digits).filter(|&n| n <= QUANTITY_MAX)?;
            Some(GoldItemArg::Gold(n.saturating_mul(factor)))
        }
        [quantity, models @ ..] => {
            let quantity = u16::try_from(uint(quantity).filter(|&n| n <= QUANTITY_MAX)?).ok()?;
            let models = models
                .iter()
                .map(|m| uint(m))
                .collect::<Option<Vec<u32>>>()?;
            Some(GoldItemArg::Items { quantity, models })
        }
    }
}

/// GWCA `CanAccessXunlaiChest`.
#[must_use]
pub const fn can_access_storage(outpost: bool, pre_searing: bool, melandrus_accord: bool) -> bool {
    outpost && !pre_searing && !melandrus_accord
}

/// GWCA `DepositGold(amount)` over `(character, storage)`: the totals
/// after, `None` when it is refused or moves nothing.
#[must_use]
pub fn deposit(amount: u32, (character, storage): (u32, u32)) -> Option<(u32, u32)> {
    let moved = if amount == 0 {
        STORAGE_GOLD_MAX.saturating_sub(storage).min(character)
    } else {
        if storage.saturating_add(amount) > STORAGE_GOLD_MAX || amount > character {
            return None;
        }
        amount
    };
    // `moved` is at most `character` and keeps storage within its cap.
    (moved > 0).then(|| {
        (
            character.saturating_sub(moved),
            storage.saturating_add(moved),
        )
    })
}

/// GWCA `WithdrawGold(amount)`: as [`deposit`], the other way.
#[must_use]
pub fn withdraw(amount: u32, (character, storage): (u32, u32)) -> Option<(u32, u32)> {
    let moved = if amount == 0 {
        storage.min(CHARACTER_GOLD_MAX.saturating_sub(character))
    } else {
        if character.saturating_add(amount) > CHARACTER_GOLD_MAX || amount > storage {
            return None;
        }
        amount
    };
    // `moved` is at most `storage` and keeps the character within its cap.
    (moved > 0).then(|| {
        (
            character.saturating_add(moved),
            storage.saturating_sub(moved),
        )
    })
}

/// The client's gold transfer order for a move's totals.
#[must_use]
pub const fn transfer((character, storage): (u32, u32)) -> ItemOrder {
    ItemOrder::TransferGold { character, storage }
}

/// The items of model `model` in the bags `from..=to` (bag slots), in bag
/// then slot order.
fn items_in<'a>(
    inv: &Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    bags: (u8, u8),
    model: u32,
) -> Vec<u32> {
    items_where(inv, items, bags, &|i| {
        i.high.as_ref().is_some_and(|h| h.model_id == model)
    })
}

/// `FindItemsBy(from, to, cmp)`: the items in the bags `from..=to` (bag
/// slots) `cmp` takes, in bag then slot order.
fn items_where<'a>(
    inv: &Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    (from, to): (u8, u8),
    cmp: &dyn Fn(&Item) -> bool,
) -> Vec<u32> {
    inv.bags
        .iter()
        .filter(|b| b.slot.is_some_and(|s| (from..=to).contains(&s.0)))
        .flat_map(|b| b.items.iter().flatten().copied())
        .filter(|&id| items(id).is_some_and(cmp))
        .collect()
}

/// `is_same_item` of `WithdrawItemsByName`: the item's coded name is
/// `name` (`wcscmp`: up to the first 0).
fn named(item: &Item, name: &[u16]) -> bool {
    let cut = |u: &[u16]| u.iter().position(|&c| c == 0).unwrap_or(u.len());
    item.high
        .as_ref()
        .and_then(|h| h.name.as_ref())
        .is_some_and(|n| {
            let units = n.units();
            units.get(..cut(units)) == name.get(..cut(name))
        })
}

/// `WithdrawItemsByName(name_enc, amount)` (`InventoryManager.cpp`
/// 1904-1930, `check_already_withdrawn` on): the carried ones
/// (Backpack..Equipment Pack) count first; the rest up to `amount` from
/// storage (Material Storage..Storage 14), `move_item_to_inventory`.
#[must_use]
pub fn withdraw_by_name<'a>(
    (amount, name): (u32, &[u16]),
    inv: &'a Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    (prefs, material_max): (StoragePrefs, u16),
) -> Vec<ItemOrder> {
    if name.is_empty() {
        return Vec::new();
    }
    let is_same = |i: &Item| named(i, name);
    let carried: u32 = items_where(
        inv,
        items,
        (bag_slot::BACKPACK, bag_slot::EQUIPMENT_PACK),
        &is_same,
    )
    .into_iter()
    .filter_map(items)
    .map(|i| u32::from(i.quantity))
    .sum();
    let Some(mut to_move) = amount.checked_sub(carried).filter(|&n| n > 0) else {
        return Vec::new();
    };
    let stored = (bag_slot::MATERIAL_STORAGE, bag_slot::STORAGE_14);
    let ids = items_where(inv, items, stored, &is_same);
    storage_move::plan_batch(inv, items, (None, prefs), material_max, |batch| {
        for id in ids {
            let n = u16::try_from(to_move).unwrap_or(u16::MAX);
            to_move = to_move.saturating_sub(u32::from(batch.to_inventory(id, n)));
            if to_move < 1 {
                break;
            }
        }
    })
}

/// `count_items`: their quantity.
fn count<'a>(
    inv: &Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    bags: (u8, u8),
    model: u32,
) -> u32 {
    items_in(inv, items, bags, model)
        .into_iter()
        .filter_map(items)
        .map(|i| u32::from(i.quantity))
        .sum()
}

/// `RefillUpToQuantity(quantity, models)`: the orders that bring each model
/// up to `quantity` carried, from storage (each move sees the ones before).
#[must_use]
pub fn refill_up_to<'a>(
    (quantity, models): (u16, &[u32]),
    inv: &'a Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    (prefs, material_max): (StoragePrefs, u16),
) -> Vec<ItemOrder> {
    storage_move::plan_batch(inv, items, (None, prefs), material_max, |batch| {
        for &model in models {
            let carried = count(
                inv,
                items,
                (bag_slot::BACKPACK, bag_slot::EQUIPMENT_PACK),
                model,
            );
            let Some(mut to_move) = u32::from(quantity).checked_sub(carried).filter(|&n| n > 0)
            else {
                continue;
            };
            let stored = (bag_slot::MATERIAL_STORAGE, bag_slot::STORAGE_14);
            for id in items_in(inv, items, stored, model) {
                let n = u16::try_from(to_move).unwrap_or(u16::MAX);
                to_move = to_move.saturating_sub(u32::from(batch.to_inventory(id, n)));
                if to_move < 1 {
                    break;
                }
            }
        }
    })
}

/// `StoreItems(quantity, models)`: up to `quantity` of each model from the
/// carried bags (Backpack..Bag 2) into storage.
#[must_use]
pub fn store_items<'a>(
    (quantity, models): (u16, &[u32]),
    inv: &'a Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    pane: (Option<u8>, StoragePrefs),
    material_max: u16,
) -> Vec<ItemOrder> {
    storage_move::plan_batch(inv, items, pane, material_max, |batch| {
        for &model in models {
            let mut to_move = quantity;
            for id in items_in(inv, items, (bag_slot::BACKPACK, bag_slot::BAG_2), model) {
                to_move = to_move.saturating_sub(batch.to_storage(id, to_move));
                if to_move < 1 {
                    break;
                }
            }
        }
    })
}
