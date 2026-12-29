//! GWToolbox's Ctrl+click item moves to and from the
//! Xunlai storage (`Modules/InventoryManager.cpp` `ItemClickCallback`
//! 2589–2635, `MoveItem` 2555–2587 and its helpers 243–453; switches
//! `GameSettings.h` 93–95, drawn at `GameSettings.cpp` 1794–1804).
//!
//! | GWToolbox / GWCA | Eden |
//! |---|---|
//! | `move_item_on_ctrl_click` (off), `move_item_to_current_storage_pane` (on), `move_materials_to_current_storage_pane` (off) | [`StoragePrefs`] |
//! | Ctrl held, a left click, `GetInstanceType == Outpost` | [`StoragePrefs::moves_on_click`] |
//! | `MoveItem`: an inventory item to storage, any other to the inventory (an unclaimed one's rest to storage) | [`plan`] |
//! | `move_item_to_storage` 405–434, `move_item_to_storage_page` 378–403, `move_materials_to_storage` 262–284, `move_item_to_inventory` 436–453 | the same names here |
//! | `complete_existing_stack` 303–337, `move_to_first_empty_slot` 339–376, the pending moves 243–255 | the same names, `Planner`'s `pending` |
//! | `IsSameItem` 2000–2006: same model file (or none), same dye for a dye, same encoded name | [`same_item`] (`ItemData::file_id`, `color`, the base name) |
//! | GWCA `GetIsStackable` (`interaction & 0x80000`), `GetIsMaterial` (`Materials_Zcoins`, not a Z-coin file 31202–31204), `GetMaterialSlot` (modifier `9480`'s `arg1`, below `BronzeZCoin` 36) | [`stackable`], [`is_material`], [`material_slot`] |
//! | GWCA `GW::Items::MoveItem(item, bag, slot, quantity)` → the client's item move order `(item, quantity, bag slot, slot)` | [`order`] |
//!
//! **The send** (as the client's): for an item that is neither equipped nor a
//! bag, `quantity ==` the item's count calls the move order `(item, bagSlot,
//! slot)` (`CtoS 114`), any other quantity the move order `(item, quantity,
//! bagSlot, slot)` (`CtoS 117`); both carry the target bag's `bagId` — Eden's
//! [`ItemOrder::Move`] and [`ItemOrder::MoveQuantity`].
//!
//! **OURS**: the Ctrl hold is the client's Alert hold (Ctrl by default) the
//! world UI already tracks; the birthday present's error line is not shown (it
//! is refused silently).
//!
//! **The extras**: a material storage slot holds
//! [`material_stack_size`] (GWCA's `GetMaterialStorageStackSize`, the
//! account feature `0x83`), [`plan_sized`] takes Shift+Ctrl's quantity, and
//! [`on_click`] / [`offers_on_double_click`] / [`to_carried_for_trade`] are
//! the rest of `ItemClickCallback`: the Identify All / Salvage All
//! Ctrl+clicks, and Alt+click / double click to the trade window.
//!
//! Source: behaviour transcribed from GWToolbox++ `InventoryManager.cpp`, `GameSettings.{h,cpp}`
//! and GWCA `Item.h`, `ItemMgr.cpp` (`origin/dev` `090f4ef59`); the send is the client's.

use std::collections::BTreeMap;

use crate::inventory::{BagSlot, Inventory, Item, ItemOrder};

/// The client's bag slots the moves walk (GWCA `Constants::Bag` − 1).
pub mod bag_slot {
    /// `Backpack`, the first carried bag.
    pub const BACKPACK: u8 = 0;
    /// `Bag_2`, the last carried bag `move_item_to_inventory` fills.
    pub const BAG_2: u8 = 3;
    /// `Equipment_Pack`, the last inventory bag (`IsInventoryItem`).
    pub const EQUIPMENT_PACK: u8 = 4;
    /// `Material_Storage`.
    pub const MATERIAL_STORAGE: u8 = 5;
    /// `Unclaimed_Items`.
    pub const UNCLAIMED: u8 = 6;
    /// `Storage_1`.
    pub const STORAGE_1: u8 = 7;
    /// `Storage_14`.
    pub const STORAGE_14: u8 = 20;
}

/// `MaxSlotSize` for any bag but material storage (`ITEM_STACK_SIZE_MAX`).
pub const STACK_MAX: u16 = 250;
/// `MaxSlotSize` for material storage without the account's upgrade
/// (`GetMaterialStorageStackSize`'s default; see the module docs).
pub const MATERIAL_STACK_MAX: u16 = 250;
/// The account feature id whose total GWCA's
/// `GetMaterialStorageStackSize` reads.
pub const MATERIAL_STORAGE_FEATURE: u32 = 0x83;
/// `MoveItem`'s refused model file (a birthday present, `0x0002f301`).
pub const BIRTHDAY_PRESENT_FILE: u32 = 0x0002_f301;
/// `GetIsStackable`'s bit (`interaction & 0x80000`).
const STACKABLE: u32 = 0x8_0000;
/// Item type 10, the client's "Dye" (`client_ids`).
const TYPE_DYE: u8 = 10;
/// Item type 11, the client's "Crafting material" (`client_ids`).
const TYPE_MATERIALS: u8 = 11;
/// GWCA `GetIsZcoin`'s model files (copper, gold, silver; `client_ids`).
pub(crate) const ZCOIN_FILES: [u32; 3] = [31202, 31203, 31204];
/// `GetMaterialSlot`'s modifier (`9480`).
const MOD_MATERIAL_SLOT: u32 = 9480;
/// GWCA `MaterialSlot::BronzeZCoin` (38, after `JadeiteShard` 37): the first
/// slot `GetMaterialSlot` refuses.
const MATERIAL_SLOT_END: u8 = 38;
/// The client's element count, its "not a material": an item whose element
/// is below it is a material, the Z-coins among them.
const ELEMENTS: u8 = 41;
/// `GetModifier`'s identifier (`mod >> 16`) and `arg1` (`mod >> 8 & 0xff`).
const MOD_IDENTIFIER_SHIFT: u32 = 16;
const MOD_ARG1_SHIFT: u32 = 8;
const BYTE: u32 = 0xff;

/// The switches (`GameSettings.h` 93–95).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct StoragePrefs {
    /// `move_item_on_ctrl_click`.
    pub ctrl_click: bool,
    /// `move_item_to_current_storage_pane`.
    pub to_current_pane: bool,
    /// `move_materials_to_current_storage_pane`.
    pub materials_to_current_pane: bool,
    /// `identify_all_on_ctrl_click` (`InventoryManager.h`
    /// 80, off).
    pub identify_all_on_ctrl_click: bool,
    /// `salvage_all_on_ctrl_click` (`InventoryManager.h`
    /// 79, off).
    pub salvage_all_on_ctrl_click: bool,
    /// `move_to_trade_on_double_click` (`InventoryManager.h`
    /// 77, on).
    pub trade_on_double_click: bool,
    /// `move_to_trade_on_alt_click` (`InventoryManager.h`
    /// 78, off).
    pub trade_on_alt_click: bool,
}

impl Default for StoragePrefs {
    fn default() -> Self {
        Self {
            ctrl_click: false,
            to_current_pane: true,
            materials_to_current_pane: false,
            identify_all_on_ctrl_click: false,
            salvage_all_on_ctrl_click: false,
            trade_on_double_click: true,
            trade_on_alt_click: false,
        }
    }
}

impl StoragePrefs {
    /// `ItemClickCallback`'s gate (2599, 2626): Ctrl held, the switch on, in
    /// an outpost.
    #[must_use]
    pub const fn moves_on_click(&self, ctrl: bool, outpost: bool) -> bool {
        ctrl && self.ctrl_click && outpost
    }
}

/// `GetIsStackable`.
#[must_use]
pub const fn stackable(item: &Item) -> bool {
    item.data.flags & STACKABLE != 0
}

/// `GetIsMaterial`.
#[must_use]
pub fn is_material(item: &Item) -> bool {
    item.data.item_type == TYPE_MATERIALS && !ZCOIN_FILES.contains(&item.data.file_id)
}

/// `GetMaterialSlot`: modifier `9480`'s `arg1`, `None` without it or for a
/// Z-coin slot.
#[must_use]
pub fn material_slot(item: &Item) -> Option<u8> {
    element(item).filter(|&slot| slot < MATERIAL_SLOT_END)
}

/// The item's element, its slot in material storage: modifier `9480`'s
/// `arg1`; `None` for an item that is no material.
#[must_use]
pub fn element(item: &Item) -> Option<u8> {
    let codes = item.high.as_ref()?.codes.as_slice();
    let code = codes
        .iter()
        .find(|&&c| c >> MOD_IDENTIFIER_SHIFT == MOD_MATERIAL_SLOT)?;
    let slot = u8::try_from(code >> MOD_ARG1_SHIFT & BYTE).ok()?;
    (slot < ELEMENTS).then_some(slot)
}

/// The storage window's Deposit All Materials: every material in the five
/// carried bags, bag by bag, its whole stack moved to its element's slot of
/// material storage. The room left there is not looked at: the server
/// decides what a full slot takes. Empty (the button is disabled) with no
/// material carried, or without material storage.
#[must_use]
pub fn deposit_materials<'a>(
    inv: &Inventory,
    items: &dyn Fn(u32) -> Option<&'a Item>,
) -> Vec<ItemOrder> {
    let Some(storage) = inv.bag_at(BagSlot(bag_slot::MATERIAL_STORAGE)) else {
        return Vec::new();
    };
    (bag_slot::BACKPACK..=bag_slot::EQUIPMENT_PACK)
        .filter_map(|bag| inv.bag_at(BagSlot(bag)))
        .flat_map(|bag| bag.items.iter().copied().flatten())
        .filter_map(|id| {
            let slot = element(items(id)?)?;
            (usize::from(slot) < storage.items.len()).then_some(ItemOrder::Move {
                item: id,
                bag: storage.id,
                slot,
            })
        })
        .collect()
}

/// `IsSameItem`: the same model file (or none on `a`), the same dye for a
/// dye, the same encoded base name.
#[must_use]
pub fn same_item(a: &Item, b: &Item) -> bool {
    let name = |i: &Item| i.high.as_ref().and_then(|h| h.name.clone());
    (a.data.file_id == 0 || a.data.file_id == b.data.file_id)
        && (a.data.item_type != TYPE_DYE || a.data.color == b.data.color)
        && name(a) == name(b)
}

/// The client's item move helper `(item, quantity, bag, slot)`: the whole stack moves
/// with `CtoS 114`, a part with `CtoS 117` (module docs).
#[must_use]
pub fn order(
    item: u32,
    count: u16,
    quantity: u16,
    bag: crate::inventory::BagId,
    slot: u8,
) -> ItemOrder {
    if quantity == count {
        ItemOrder::Move { item, bag, slot }
    } else {
        ItemOrder::MoveQuantity {
            item,
            quantity: u32::from(quantity),
            bag,
            slot,
        }
    }
}

/// One `MoveItem` over the player's inventory: the pending moves and the
/// orders made.
struct Planner<'a> {
    inv: &'a Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    /// `pending_moves`: (bag slot, slot) → (quantity, item).
    pending: BTreeMap<(u8, usize), (u16, u32)>,
    orders: Vec<ItemOrder>,
    /// `GetMaterialStorageStackSize` ([`material_stack_size`]).
    material_max: u16,
}

impl<'a> Planner<'a> {
    fn item(&self, id: u32) -> Option<&'a Item> {
        (self.items)(id)
    }

    /// `MaxSlotSize` (`InventoryManager.cpp` 257–260).
    const fn max_slot(&self, bag: u8) -> u16 {
        if bag == bag_slot::MATERIAL_STORAGE {
            self.material_max
        } else {
            STACK_MAX
        }
    }

    fn pending(&self, bag: u8, slot: usize) -> (u16, Option<u32>) {
        self.pending
            .get(&(bag, slot))
            .map_or((0, None), |&(q, i)| (q, Some(i)))
    }

    /// `set_pending_move` and `GW::Items::MoveItem`.
    fn send(&mut self, id: u32, item: &Item, bag: u8, slot: usize, quantity: u16) {
        let Some(target) = self.inv.bag_at(BagSlot(bag)) else {
            return;
        };
        let Ok(to) = u8::try_from(slot) else {
            return;
        };
        let entry = self.pending.entry((bag, slot)).or_insert((0, id));
        entry.0 = entry.0.saturating_add(quantity);
        entry.1 = id;
        self.orders
            .push(order(id, item.quantity, quantity, target.id, to));
    }

    /// `move_materials_to_storage`.
    fn materials_to_storage(&mut self, id: u32, item: &Item, quantity: u16) -> u16 {
        let Some(slot) = material_slot(item).map(usize::from) else {
            return 0;
        };
        let bag = bag_slot::MATERIAL_STORAGE;
        let Some(pane) = self.inv.bag_at(BagSlot(bag)) else {
            return 0;
        };
        let mut space = self.max_slot(bag);
        if let Some(existing) = pane
            .items
            .get(slot)
            .copied()
            .flatten()
            .and_then(|i| self.item(i))
        {
            space = space.saturating_sub(existing.quantity);
        }
        space = space.saturating_sub(self.pending(bag, slot).0);
        let will = quantity.min(space);
        if will > 0 {
            self.send(id, item, bag, slot, will);
        }
        will
    }

    /// `complete_existing_stack(item, first, last, quantity)`.
    fn complete_stack(&mut self, id: u32, item: &Item, bags: (u8, u8), quantity: u16) -> u16 {
        if !stackable(item) {
            return 0;
        }
        let to_move = item.quantity.min(quantity);
        let mut remaining = to_move;
        for bag in bags.0..=bags.1 {
            let Some(b) = self.inv.bag_at(BagSlot(bag)) else {
                continue;
            };
            let max = self.max_slot(bag);
            for (slot, other) in b.items.iter().enumerate() {
                let Some(other_id) = *other else {
                    continue;
                };
                let Some(other) = self.item(other_id) else {
                    continue;
                };
                if other_id == id || !same_item(item, other) || other.quantity >= max {
                    continue;
                }
                let available = max
                    .saturating_sub(self.pending(bag, slot).0)
                    .saturating_sub(other.quantity);
                let will = available.min(remaining);
                if will > 0 {
                    self.send(id, item, bag, slot, will);
                    remaining = remaining.saturating_sub(will);
                }
                if remaining == 0 {
                    return to_move;
                }
            }
        }
        to_move.saturating_sub(remaining)
    }

    /// `move_to_first_empty_slot(item, first, last, quantity)`: one order
    /// into the first empty slot that takes it.
    fn first_empty(&mut self, id: u32, item: &Item, bags: (u8, u8), quantity: u16) -> u16 {
        let quantity = item.quantity.min(quantity);
        let stacks = stackable(item);
        for bag in bags.0..=bags.1 {
            let Some(b) = self.inv.bag_at(BagSlot(bag)) else {
                continue;
            };
            let max = self.max_slot(bag);
            for slot in 0..b.items.len() {
                if b.items.get(slot).copied().flatten().is_some() {
                    continue;
                }
                let (pending, pending_item) = self.pending(bag, slot);
                if pending > 0 {
                    let same = pending_item
                        .and_then(|p| self.item(p))
                        .is_some_and(|p| same_item(item, p));
                    if !stacks || !same {
                        continue;
                    }
                }
                let will = quantity.min(max.saturating_sub(pending));
                if will > 0 {
                    self.send(id, item, bag, slot, will);
                    return will;
                }
            }
        }
        0
    }

    /// `move_item_to_storage_page(item, page, quantity)`; `pane` is the
    /// open pane's bag slot.
    fn move_item_to_storage_page(&mut self, id: u32, item: &Item, pane: u8, quantity: u16) -> u16 {
        let to_move = item.quantity.min(quantity);
        let mut remaining = to_move;
        if pane == bag_slot::MATERIAL_STORAGE {
            if !is_material(item) {
                return 0;
            }
            remaining = remaining.saturating_sub(self.materials_to_storage(id, item, remaining));
        }
        if !(bag_slot::STORAGE_1..=bag_slot::STORAGE_14).contains(&pane) {
            return to_move.saturating_sub(remaining);
        }
        if remaining > 0 {
            remaining =
                remaining.saturating_sub(self.complete_stack(id, item, (pane, pane), remaining));
        }
        if remaining > 0 {
            remaining =
                remaining.saturating_sub(self.first_empty(id, item, (pane, pane), remaining));
        }
        to_move.saturating_sub(remaining)
    }

    /// `move_item_to_storage(item, quantity)`; `open_pane`: the storage
    /// window's pane while it is open (`GetIsStorageOpen`, `GetStoragePage`).
    fn move_item_to_storage(
        &mut self,
        id: u32,
        item: &Item,
        quantity: u16,
        open_pane: Option<u8>,
        prefs: StoragePrefs,
    ) -> u16 {
        let to_move = item.quantity.min(quantity);
        let mut remaining = to_move;
        let material = is_material(item);
        if let Some(pane) = open_pane.filter(|_| material && prefs.materials_to_current_pane)
            && remaining > 0
        {
            remaining =
                remaining.saturating_sub(self.move_item_to_storage_page(id, item, pane, remaining));
        }
        if remaining > 0 && material {
            remaining = remaining.saturating_sub(self.materials_to_storage(id, item, remaining));
        }
        if let Some(pane) = open_pane.filter(|_| prefs.to_current_pane)
            && remaining > 0
        {
            remaining =
                remaining.saturating_sub(self.move_item_to_storage_page(id, item, pane, remaining));
        }
        let storage = (bag_slot::STORAGE_1, bag_slot::STORAGE_14);
        if remaining > 0 {
            remaining = remaining.saturating_sub(self.complete_stack(id, item, storage, remaining));
        }
        while remaining > 0 {
            let moved = self.first_empty(id, item, storage, remaining);
            if moved == 0 {
                break;
            }
            remaining = remaining.saturating_sub(moved);
        }
        to_move.saturating_sub(remaining)
    }

    /// `move_item_to_inventory(item, quantity)`.
    fn move_item_to_inventory(&mut self, id: u32, item: &Item, quantity: u16) -> u16 {
        let carried = (bag_slot::BACKPACK, bag_slot::BAG_2);
        let to_move = item.quantity.min(quantity);
        let mut remaining = to_move;
        remaining = remaining.saturating_sub(self.complete_stack(id, item, carried, remaining));
        while remaining > 0 {
            let moved = self.first_empty(id, item, carried, remaining);
            if moved == 0 {
                break;
            }
            remaining = remaining.saturating_sub(moved);
        }
        to_move.saturating_sub(remaining)
    }
}

/// `InventoryManager::MoveItem(item)`: the orders that move the whole stack
/// of `id` out of the inventory into storage, or out of storage (or the
/// unclaimed items) into the inventory; empty when nothing can move.
#[must_use]
pub fn plan<'a>(
    id: u32,
    inv: &'a Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    open_pane: Option<u8>,
    prefs: StoragePrefs,
) -> Vec<ItemOrder> {
    let size = Sizing {
        quantity: u16::MAX,
        material_max: MATERIAL_STACK_MAX,
    };
    plan_sized(id, inv, items, open_pane, prefs, size)
}

/// How much of a stack [`plan_sized`] moves, and what a
/// material storage slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizing {
    /// `MoveItem(item, quantity)`'s `quantity` (`min` with the stack's;
    /// Shift+Ctrl's split prompt), [`u16::MAX`] for the whole stack.
    pub quantity: u16,
    /// `GetMaterialStorageStackSize` ([`material_stack_size`]).
    pub material_max: u16,
}

/// GWCA's `GetMaterialStorageStackSize`: `total × 250 + 250`, `total` the
/// account's [`MATERIAL_STORAGE_FEATURE`] row's first value (the account
/// feature total); 250 without the row.
#[must_use]
pub fn material_stack_size(total: u32) -> u16 {
    let size = total
        .saturating_add(1)
        .saturating_mul(u32::from(MATERIAL_STACK_MAX));
    u16::try_from(size).unwrap_or(u16::MAX)
}

/// [`plan`] with GWToolbox's `MoveItem(item, quantity)` and the account's
/// material storage size.
#[must_use]
pub fn plan_sized<'a>(
    id: u32,
    inv: &'a Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    open_pane: Option<u8>,
    prefs: StoragePrefs,
    size: Sizing,
) -> Vec<ItemOrder> {
    let Some(item) = items(id) else {
        return Vec::new();
    };
    if item.data.file_id == BIRTHDAY_PRESENT_FILE {
        return Vec::new();
    }
    let Some(bag) = inv
        .bags
        .iter()
        .find(|b| b.items.contains(&Some(id)))
        .and_then(|b| b.slot)
    else {
        return Vec::new();
    };
    let mut p = Planner {
        inv,
        items,
        pending: BTreeMap::new(),
        orders: Vec::new(),
        material_max: size.material_max,
    };
    let all = item.quantity.min(size.quantity);
    if bag.0 <= bag_slot::EQUIPMENT_PACK {
        p.move_item_to_storage(id, item, all, open_pane, prefs);
    } else {
        let remaining = all.saturating_sub(p.move_item_to_inventory(id, item, all));
        if remaining > 0 && bag.0 == bag_slot::UNCLAIMED {
            p.move_item_to_storage(id, item, remaining, open_pane, prefs);
        }
    }
    p.orders
}

/// Several `MoveItem`s over one set of pending moves (GWToolbox's
/// `RefillUpToQuantity` / `StoreItems` loop `move_item_to_inventory` /
/// `move_item_to_storage` over items, each seeing the moves before it):
/// `batch` makes the moves through a [`Batch`], the orders are returned.
pub fn plan_batch<'a>(
    inv: &'a Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
    (open_pane, prefs): (Option<u8>, StoragePrefs),
    material_max: u16,
    batch: impl FnOnce(&mut Batch<'_, 'a>),
) -> Vec<ItemOrder> {
    let mut planner = Planner {
        inv,
        items,
        pending: BTreeMap::new(),
        orders: Vec::new(),
        material_max,
    };
    batch(&mut Batch {
        planner: &mut planner,
        open_pane,
        prefs,
    });
    planner.orders
}

/// The moves of one [`plan_batch`].
pub struct Batch<'p, 'a> {
    planner: &'p mut Planner<'a>,
    open_pane: Option<u8>,
    prefs: StoragePrefs,
}

impl std::fmt::Debug for Batch<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Batch").finish_non_exhaustive()
    }
}

impl Batch<'_, '_> {
    /// `move_item_to_inventory(item, quantity)`: how many it moved.
    pub fn to_inventory(&mut self, id: u32, quantity: u16) -> u16 {
        match self.planner.item(id) {
            Some(item) => self.planner.move_item_to_inventory(id, item, quantity),
            None => 0,
        }
    }

    /// `move_item_to_storage(item, quantity)`: how many it moved.
    pub fn to_storage(&mut self, id: u32, quantity: u16) -> u16 {
        match self.planner.item(id) {
            Some(item) => {
                self.planner
                    .move_item_to_storage(id, item, quantity, self.open_pane, self.prefs)
            }
            None => 0,
        }
    }
}

/// What a click on an item does, `ItemClickCallback`
/// (`InventoryManager.cpp` 2589–2668) in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickAction {
    /// Nothing of GWToolbox's (the client's own click).
    None,
    /// Ctrl on an identification kit: `IdentifyAll(All)` (2603–2614).
    IdentifyAll,
    /// Ctrl on a salvage kit: the Salvage All window, gold and lower
    /// (2615–2625).
    SalvageAll,
    /// Ctrl+Shift on a stack: the client's quantity prompt, then
    /// `MoveItem(item, quantity)` (2628–2629, `prompt_split_stack` 618–626,
    /// `OnPreUIMessage` `kSendMoveItem` 1146–1154).
    SplitPrompt,
    /// Ctrl: `MoveItem(item)` (2631).
    Move,
    /// Alt with a trade open: offer it (2637–2650).
    Offer,
}

/// The modifiers held at a click (`ImGui::IsKeyDown(ImGuiMod_*)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClickMods {
    /// Ctrl (Eden: the client's Alert hold).
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt.
    pub alt: bool,
}

/// What kind of kit the clicked item is (`IsIdentificationKit`,
/// `IsSalvageKit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitKind {
    /// An identification kit.
    Identify,
    /// A salvage kit (any of the three).
    Salvage,
    /// Anything else.
    Other,
}

/// `ItemClickCallback`'s left click: the kits first (anywhere), then the
/// storage move (in an outpost, Shift on a stack of 2 or more asks how
/// many), then Alt's trade offer while a trade is open (`IsTradeWindowOpen`
/// is an outpost's trade).
#[must_use]
pub const fn on_click(
    prefs: StoragePrefs,
    kit: KitKind,
    mods: ClickMods,
    outpost: bool,
    quantity: u16,
    trade_open: bool,
) -> ClickAction {
    if mods.ctrl {
        match kit {
            KitKind::Identify if prefs.identify_all_on_ctrl_click => {
                return ClickAction::IdentifyAll;
            }
            KitKind::Salvage if prefs.salvage_all_on_ctrl_click => {
                return ClickAction::SalvageAll;
            }
            _ => {}
        }
        if prefs.moves_on_click(true, outpost) {
            return if mods.shift && quantity > 1 {
                ClickAction::SplitPrompt
            } else {
                ClickAction::Move
            };
        }
    }
    if mods.alt && prefs.trade_on_alt_click && trade_open && outpost {
        ClickAction::Offer
    } else {
        ClickAction::None
    }
}

/// `ItemClickCallback`'s double click (2652–2667): with the switch on and
/// an outpost trade open, the item is offered and the client's own double
/// click (use) is blocked.
#[must_use]
pub const fn offers_on_double_click(prefs: StoragePrefs, outpost: bool, trade_open: bool) -> bool {
    prefs.trade_on_double_click && outpost && trade_open
}

/// `InventoryItem::IsTradable` (`InventoryItem.h` 58–61):
/// the interaction word's (Eden's `ItemData::flags`) `0x100` is clear.
pub const NOT_TRADABLE: u32 = 0x100;

/// `InventoryItem::CanOfferToTrade` (`InventoryManager.cpp`
/// 2696–2703), which the Alt+click (2639) and the double click (2656) ask
/// before they offer: the item is tradable, the trade is open, the item is
/// not already offered and fewer than seven are (`player_items->size <
/// 7`). A double click refused here is still kept from the client's use.
#[must_use]
pub fn can_offer_to_trade(
    id: u32,
    item: &Item,
    trade: &crate::inventory::trade::TradeSession,
) -> bool {
    item.data.flags & NOT_TRADABLE == 0
        && trade.open
        && !trade.mine.items.iter().any(|t| t.item == id)
        && trade.mine.items.len() < crate::inventory::trade::MAX_OFFER_ITEMS
}

/// The trade offer's first step (2641–2648): an item outside the carried
/// bags moves whole to the first empty slot of Backpack … Bag 2
/// (`move_to_first_empty_slot`), and is offered when it lands; `None` for
/// an item already in the inventory (offer it now); `Some(empty)` when no
/// slot takes it ("Failed to move item to inventory for trading").
#[must_use]
pub fn to_carried_for_trade<'a>(
    id: u32,
    inv: &'a Inventory,
    items: &'a dyn Fn(u32) -> Option<&'a Item>,
) -> Option<Vec<ItemOrder>> {
    let item = items(id)?;
    let bag = inv
        .bags
        .iter()
        .find(|b| b.items.contains(&Some(id)))
        .and_then(|b| b.slot)?;
    if bag.0 <= bag_slot::EQUIPMENT_PACK {
        return None;
    }
    let mut p = Planner {
        inv,
        items,
        pending: BTreeMap::new(),
        orders: Vec::new(),
        material_max: MATERIAL_STACK_MAX,
    };
    p.first_empty(
        id,
        item,
        (bag_slot::BACKPACK, bag_slot::BAG_2),
        item.quantity,
    );
    Some(p.orders)
}

#[cfg(test)]
mod tests;
