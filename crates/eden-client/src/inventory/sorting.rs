//! GWToolbox's inventory sorting on Eden's store: combine partial stacks,
//! then put every item of the carried bags in type order, by moves the
//! server carries out (`CtoS 117`, `114`), each phase waited on until the
//! slots read as planned.
//!
//! | Here | GWToolbox (`GWToolboxdll/Windows/InventorySorting.cpp`) |
//! |---|---|
//! | [`SORT_ORDER`] | `ResetSortOrder` |
//! | [`priority`] | `GetItemSortPriority` (type rank `<< 24` \| `model_file_id & 0xFFFFFF`) |
//! | the combine phase | `CombineStacks`: stackable (`flags & 0x8_0000`) stacks under 250 grouped by `IsSameItem`, largest first, the smallest poured into the largest |
//! | the sort phase | `SortInventory`: one move per item not already in its slot, then `WaitForExpectations` (5 s) |
//!
//! Eden's divergences, recorded: `StoreMaterials` (the material storage
//! deposit GWToolbox runs first) is `Pending` until the storage window;
//! Nicholas's items take the model-file key like any other (GWToolbox orders
//! them by the week Nicholas asks for them); `IsSameItem`'s name comparison is
//! the model id and colour words (Eden composes no names). The bags are
//! Backpack..Bag 2, or ..Equipment Pack with `sort_equipment_pack`
//! ([`SortJob::new`]; GWToolbox's `SortInventory(Backpack, end_bag)`,
//! `InventorySorting.cpp` 326, 366).
//!
//! Source: transcribed from GWToolbox++ `InventorySorting.cpp`.
//! GWCA names are labels only.

#[cfg(test)]
mod tests;

use super::tools::{Step, item_type as t};
use super::{BagId, BagSlot, InventoryStore, Item, ItemOrder, STACK_SIZE_MAX};

/// `ResetSortOrder`: the type ranks; a type not listed sorts last.
pub const SORT_ORDER: [u8; 24] = [
    t::SALVAGE,
    t::MATERIALS_ZCOINS,
    t::TROPHY,
    DYE,
    RUNE_MOD,
    t::CC_SHARDS,
    t::USABLE,
    KEY,
    t::AXE,
    t::SWORD,
    t::HAMMER,
    t::BOW,
    t::STAFF,
    t::WAND,
    t::OFFHAND,
    t::DAGGERS,
    t::SCYTHE,
    t::SPEAR,
    t::SHIELD,
    t::HEADPIECE,
    t::CHESTPIECE,
    t::LEGGINGS,
    t::BOOTS,
    t::GLOVES,
];
/// Item type10, the client's "Dye" (`client_ids`).
const DYE: u8 = 10;
/// Item type8, the client's "Upgrade component" (`client_ids`).
const RUNE_MOD: u8 = 8;
/// Item type18, the client's "Key" (`client_ids`).
const KEY: u8 = 18;

/// `GetIsStackable`: `interaction & 0x80000`.
const STACKABLE: u32 = 0x8_0000;
/// The bags sorted: Backpack to Bag 2.
const LAST_BAG: u8 = 3;
/// Or to the Equipment Pack (`sort_equipment_pack`).
const LAST_BAG_PACK: u8 = 4;
/// `WaitForExpectations`' bound.
pub const SORT_WAIT_MS: u32 = 5000;
/// `GetItemSortPriority`'s secondary key mask.
const MODEL_KEY_MASK: u32 = 0xff_ffff;
/// The type rank's shift.
const RANK_SHIFT: u32 = 24;

/// `GetItemSortPriority`.
#[must_use]
pub fn priority(item: &Item) -> u32 {
    let rank = SORT_ORDER
        .iter()
        .position(|&ty| ty == item.data.item_type)
        .unwrap_or(SORT_ORDER.len());
    let rank = u32::try_from(rank).unwrap_or(u32::MAX) & 0xff;
    (rank << RANK_SHIFT) | (item.data.file_id & MODEL_KEY_MASK)
}

/// `IsSameItem`, as Eden can tell it.
fn same_item(a: &Item, b: &Item) -> bool {
    a.data.file_id == b.data.file_id
        && a.data.item_type == b.data.item_type
        && a.data.color == b.data.color
        && a.data.material == b.data.material
        && a.high.as_ref().map(|h| h.model_id) == b.high.as_ref().map(|h| h.model_id)
}

/// What one slot should hold once a phase's moves land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expect {
    /// This many of whatever is there; 0 is empty.
    Quantity(u16),
    /// This item.
    Item(u32),
}

/// Where the job is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Combine,
    CombineWait,
    Sort,
    SortWait,
}

/// Sort Inventory: combine, then sort, each phase's moves sent together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortJob {
    phase: Phase,
    expect: Vec<(BagSlot, usize, Expect)>,
    since: u32,
    /// The last bag slot sorted.
    last: u8,
}

impl Default for SortJob {
    fn default() -> Self {
        Self::new(false)
    }
}

impl SortJob {
    /// A job over Backpack..Bag 2, or ..Equipment Pack when `with_pack`.
    #[must_use]
    pub const fn new(with_pack: bool) -> Self {
        Self {
            phase: Phase::Combine,
            expect: Vec::new(),
            since: 0,
            last: if with_pack { LAST_BAG_PACK } else { LAST_BAG },
        }
    }
}

/// The occupied slots of the sorted bags, in order: bag, slot, item.
fn occupied(store: &InventoryStore, last: u8) -> Vec<(BagSlot, usize, u32)> {
    (0..=last)
        .map(BagSlot)
        .filter_map(|b| store.bag_items(b).map(|items| (b, items)))
        .flat_map(|(b, items)| {
            items
                .iter()
                .enumerate()
                .filter_map(move |(s, id)| id.map(|id| (b, s, id)))
        })
        .collect()
}

/// The bag id at `slot` of the player's inventory.
fn bag_id(store: &InventoryStore, slot: BagSlot) -> Option<BagId> {
    store.player()?.bag_at(slot).map(|b| b.id)
}

impl SortJob {
    /// One tick at `now_ms`.
    pub fn step(&mut self, store: &InventoryStore, now_ms: u32) -> Step {
        loop {
            match self.phase {
                Phase::Combine => {
                    let commands = self.plan_combine(store);
                    if commands.is_empty() {
                        self.phase = Phase::Sort;
                        continue;
                    }
                    self.phase = Phase::CombineWait;
                    self.since = now_ms;
                    return Step::SendAll(commands);
                }
                Phase::Sort => {
                    let commands = self.plan_sort(store);
                    if commands.is_empty() {
                        return Step::Done;
                    }
                    self.phase = Phase::SortWait;
                    self.since = now_ms;
                    return Step::SendAll(commands);
                }
                Phase::CombineWait | Phase::SortWait => {
                    if self.met(store) {
                        if self.phase == Phase::SortWait {
                            return Step::Done;
                        }
                        self.phase = Phase::Sort;
                        continue;
                    }
                    return if now_ms.wrapping_sub(self.since) > SORT_WAIT_MS {
                        Step::TimedOut
                    } else {
                        Step::Wait
                    };
                }
            }
        }
    }

    /// `WaitForExpectations`.
    fn met(&self, store: &InventoryStore) -> bool {
        self.expect.iter().all(|&(bag, slot, want)| {
            let have = store
                .bag_items(bag)
                .and_then(|items| items.get(slot).copied().flatten());
            match want {
                Expect::Quantity(0) => have.is_none(),
                Expect::Quantity(q) => have
                    .and_then(|id| store.item(id))
                    .is_some_and(|i| i.quantity == q),
                Expect::Item(id) => have == Some(id),
            }
        })
    }

    /// `CombineStacks`' merge commands.
    fn plan_combine(&mut self, store: &InventoryStore) -> Vec<ItemOrder> {
        let stacks: Vec<(BagSlot, usize, u32, &Item)> = occupied(store, self.last)
            .into_iter()
            .filter_map(|(b, s, id)| store.item(id).map(|i| (b, s, id, i)))
            .filter(|(.., i)| {
                i.data.flags & STACKABLE != 0 && i.quantity > 0 && i.quantity < STACK_SIZE_MAX
            })
            .collect();
        let mut assigned = vec![false; stacks.len()];
        let mut commands = Vec::new();
        self.expect.clear();
        for i in 0..stacks.len() {
            if assigned.get(i).copied().unwrap_or(true) {
                continue;
            }
            let Some(&(.., first)) = stacks.get(i) else {
                continue;
            };
            let mut group: Vec<usize> = vec![i];
            for (j, stack) in stacks.iter().enumerate().skip(i.saturating_add(1)) {
                if !assigned.get(j).copied().unwrap_or(true) && same_item(first, stack.3) {
                    group.push(j);
                }
            }
            if group.len() < 2 {
                continue;
            }
            for &g in &group {
                if let Some(a) = assigned.get_mut(g) {
                    *a = true;
                }
            }
            group.sort_by_key(|&g| core::cmp::Reverse(stacks.get(g).map_or(0, |s| s.3.quantity)));
            let mut qty: Vec<u16> = group
                .iter()
                .map(|&g| stacks.get(g).map_or(0, |s| s.3.quantity))
                .collect();
            // `group.len ≥ 2`, and `src > dst ≥ 0` while the loop runs.
            let (mut dst, mut src) = (0usize, group.len().saturating_sub(1));
            while dst < src {
                let space = STACK_SIZE_MAX.saturating_sub(qty.get(dst).copied().unwrap_or(0));
                if space == 0 {
                    dst = dst.saturating_add(1);
                    continue;
                }
                let to_move = space.min(qty.get(src).copied().unwrap_or(0));
                let (Some(&(db, ds, ..)), Some(&(.., src_id, _))) = (
                    group.get(dst).and_then(|&g| stacks.get(g)),
                    group.get(src).and_then(|&g| stacks.get(g)),
                ) else {
                    break;
                };
                if let (Some(bag), Ok(slot)) = (bag_id(store, db), u8::try_from(ds)) {
                    commands.push(ItemOrder::MoveQuantity {
                        item: src_id,
                        quantity: u32::from(to_move),
                        bag,
                        slot,
                    });
                }
                if let Some(q) = qty.get_mut(dst) {
                    *q = q.saturating_add(to_move);
                }
                if let Some(q) = qty.get_mut(src) {
                    *q = q.saturating_sub(to_move);
                }
                if qty.get(src).copied() == Some(0) {
                    src = src.saturating_sub(1);
                }
                if qty.get(dst).copied().unwrap_or(0) >= STACK_SIZE_MAX {
                    dst = dst.saturating_add(1);
                }
            }
            for (&g, &q) in group.iter().zip(&qty) {
                if let Some(&(b, s, ..)) = stacks.get(g) {
                    self.expect.push((b, s, Expect::Quantity(q)));
                }
            }
        }
        commands
    }

    /// `SortInventory`'s move commands.
    fn plan_sort(&mut self, store: &InventoryStore) -> Vec<ItemOrder> {
        let mut items: Vec<(u32, u32)> = occupied(store, self.last)
            .into_iter()
            .filter_map(|(.., id)| store.item(id).map(|i| (id, priority(i))))
            .collect();
        items.sort_by_key(|&(_, p)| p);
        let slots = (0..=self.last)
            .map(BagSlot)
            .filter_map(|b| store.bag_items(b).map(|items| (b, items.len())))
            .flat_map(|(b, n)| (0..n).map(move |s| (b, s)));
        let mut commands = Vec::new();
        self.expect.clear();
        for ((bag, slot), (id, _)) in slots.zip(items) {
            let here = store
                .bag_items(bag)
                .and_then(|items| items.get(slot).copied().flatten());
            if here != Some(id)
                && let (Some(to), Ok(s)) = (bag_id(store, bag), u8::try_from(slot))
            {
                commands.push(ItemOrder::Move {
                    item: id,
                    bag: to,
                    slot: s,
                });
            }
            self.expect.push((bag, slot, Expect::Item(id)));
        }
        commands
    }
}
