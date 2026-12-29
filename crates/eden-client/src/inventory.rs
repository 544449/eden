//! The inventory: the items and inventories,
//! kept from the inventory
//! messages, and the bags' contents as the inventory windows read them.
//!
//! - [`InventoryStore::apply`]: the inventory messages.
//! - [`Item`]: the item's `ItemData`, its count and its high detail.
//! - [`Bag`], [`Inventory`]: bags by bag slot, gold.
//! - [`InventoryStore::bag_items`]: the bag items of a bag slot on the player's inventory.
//!
//! The location tuple is `(inventory, bag id, slot)` on the wire and
//! `(inventory, bag slot, slot)` here; [`BagId`] and [`BagSlot`]
//! keep them apart. Out-of-range input is refused:
//! an item id at or past [`MAX_ITEMS`], a slot past its bag, a bag slot past
//! [`BAG_SLOTS`]. Refused messages change nothing.
//!
//! Source: GWCA names, as labels only.

use std::collections::{BTreeMap, BTreeSet};

pub mod census;
pub mod naming;
pub mod sorting;
pub mod tools;
pub mod trade;
pub mod use_tool;

/// The client's bag slots.
pub const BAG_SLOTS: u8 = 0x15;
/// Slots `0..5` are the carried bags.
pub const BASIC_BAG_SLOTS: u8 = 5;
/// The first storage pane's slot (7–20 are panes 1–14).
pub const STORAGE_FIRST: u8 = 7;
/// Material storage's slot.
pub const MATERIALS_SLOT: u8 = 5;
/// The most gold a character carries.
pub const CHARACTER_GOLD_MAX: u32 = 100_000;
/// The most gold storage holds.
pub const STORAGE_GOLD_MAX: u32 = 1_000_000;
/// Eden's bound on the item id.
pub const MAX_ITEMS: u32 = 0x1_0000;
/// Eden's bound on inventories kept (the player's, storage, a trade's).
pub const MAX_INVENTORIES: usize = 64;
/// Eden's bound on bags in one inventory: far above the [`BAG_SLOTS`] slotted
/// bags and any count of slot-less ones a session holds; it only stops a
/// stream of fresh bag ids growing the list without end.
pub const MAX_BAGS: usize = 256;
/// The most codes one item keeps: the wire's repeat count is a `u8`.
pub const MAX_CODES: usize = 255;
/// The client's largest stack.
pub const STACK_SIZE_MAX: u16 = 250;
/// The inventory kind that is the player's.
pub const PLAYER_INVENTORY_KIND: u8 = 0;

/// `131 InteractUi` kind 0's flags.
pub mod storage_flag {
    /// The account has material storage.
    pub const MATERIALS: u32 = 0x1;
    /// The account has the anniversary pane.
    pub const ANNIVERSARY: u32 = 0x2;
}

/// A server-assigned bag id (0 = no bag), shared with the network through
/// `eden-orders`.
pub use eden_orders::BagId;

/// A client bag slot, `0..BAG_SLOTS` (the wire's is `+1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BagSlot(pub u8);

impl BagSlot {
    /// The backpack (0), belt pouch (1), bags (2, 3), equipment pack (4).
    #[must_use]
    pub const fn is_basic(self) -> bool {
        self.0 < BASIC_BAG_SLOTS
    }
}

/// The bag types of `319` and the slot each takes.
pub mod bag_type {
    /// A carried bag: the slot is the wire's index.
    pub const INVENTORY: u8 = 1;
    /// The equipped items: no slot.
    pub const EQUIPPED: u8 = 2;
    /// Unclaimed items: slot 6.
    pub const UNCLAIMED: u8 = 3;
    /// A storage pane: the slot is the wire's index.
    pub const STORAGE: u8 = 4;
    /// Material storage: slot 5.
    pub const MATERIALS: u8 = 5;
}

/// The bag slot for a bag type and the wire's index:
/// types 1 and 4 take the index, 3 is 6, 5 is 5, anything else none.
#[must_use]
pub fn bag_slot_for(bag_type: u8, index: u8) -> Option<BagSlot> {
    /// Unclaimed items' slot (the move-all order accepts only it).
    const UNCLAIMED_SLOT: u8 = 6;
    let slot = match bag_type {
        bag_type::INVENTORY | bag_type::STORAGE => index,
        bag_type::UNCLAIMED => UNCLAIMED_SLOT,
        bag_type::MATERIALS => MATERIALS_SLOT,
        _ => return None,
    };
    (slot < BAG_SLOTS).then_some(BagSlot(slot))
}

/// One inventory message, as the link typed it (`eden-client` has no
/// `eden-network` edge).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InventoryUpdate {
    /// `313`.
    Count {
        /// The item.
        item: u32,
        /// The count.
        quantity: u32,
    },
    /// `318` / `331`.
    Place {
        /// The inventory.
        inventory: u16,
        /// The item.
        item: u32,
        /// The bag.
        bag: BagId,
        /// The slot in it.
        slot: u8,
    },
    /// `319`.
    AddBag {
        /// The inventory.
        inventory: u16,
        /// The bag type.
        bag_type: u8,
        /// The wire's bag index.
        index: u8,
        /// The bag id.
        bag: BagId,
        /// Capacity.
        slots: u8,
        /// The bag's own item (0: none).
        item: u32,
    },
    /// `326 InventoryEquipBag`:
    /// `item` leaves its slot and becomes the bag
    /// `bag`, [`bag_type::INVENTORY`], at `slot`.
    BagEquipped {
        /// The inventory.
        inventory: u16,
        /// The wire's bag slot.
        slot: u8,
        /// The bag id.
        bag: BagId,
        /// Capacity.
        slots: u8,
        /// The bag's item.
        item: u32,
    },
    /// `332 InventoryMoveBag`:
    /// the bags at two basic slots swap; `to` may be empty.
    BagMoved {
        /// The inventory.
        inventory: u16,
        /// The slot whose bag moves.
        from: u8,
        /// Where it goes.
        to: u8,
    },
    /// `339 InventoryUnequipBag`: the bag that is `item`
    /// goes, then `item` to `slot` of `bag`.
    BagUnequipped {
        /// The inventory.
        inventory: u16,
        /// The bag's item.
        item: u32,
        /// The bag it lands in.
        bag: BagId,
        /// The slot there.
        slot: u8,
    },
    /// `323 InventoryCompact`: the bag's
    /// items packed to its front, order kept.
    Compact {
        /// The inventory.
        inventory: u16,
        /// The bag.
        bag: BagId,
    },
    /// `320`/`321`/`335`/`336`: `delta` added to the character's or the
    /// storage gold.
    Gold {
        /// The inventory.
        inventory: u16,
        /// Storage gold.
        account: bool,
        /// Signed change.
        delta: i64,
    },
    /// `324`.
    Create {
        /// The inventory.
        inventory: u16,
        /// Kind; [`PLAYER_INVENTORY_KIND`] is the player's.
        kind: u8,
    },
    /// `325`.
    Destroy {
        /// The inventory.
        inventory: u16,
    },
    /// `329`.
    GrowBag {
        /// The inventory.
        inventory: u16,
        /// The bag.
        bag: BagId,
        /// New capacity.
        slots: u8,
    },
    /// `333`.
    Remove {
        /// The inventory.
        inventory: u16,
        /// The item.
        item: u32,
    },
    /// `334`.
    RemoveBag {
        /// The inventory.
        inventory: u16,
        /// The bag.
        bag: BagId,
    },
    /// `338`.
    Swap {
        /// The inventory.
        inventory: u16,
        /// One item.
        a: u32,
        /// The other.
        b: u32,
    },
    /// `350`/`353`: an item's detail; `high` for `353`. An item already in
    /// the table keeps its place only while it is in the inventory
    /// (e.g. not after its bag's `334`).
    Detail {
        /// The item.
        item: u32,
        /// `ItemData`.
        data: ItemData,
        /// The formula plus one; 0 = none.
        formula: u16,
        /// Material-salvageable.
        salvageable: u8,
        /// The high half (`353`/`354`), or `None` (`350`/`351` revoke it).
        high: Option<HighDetail>,
    },
    /// `351`/`354`, a [`Self::Detail`] that frees the item first: the old
    /// item goes, so a fresh one is made with
    /// no bag, slot or equip-set mask. The bag's own slot is not touched.
    DetailReset {
        /// The item.
        item: u32,
        /// `ItemData`.
        data: ItemData,
        /// The formula plus one; 0 = none.
        formula: u16,
        /// Material-salvageable.
        salvageable: u8,
        /// The high half (`354`), or `None` (`351`).
        high: Option<HighDetail>,
    },
    /// `346`: the item's profession.
    Profession {
        /// The item.
        item: u32,
        /// The profession id.
        profession: u8,
    },
    /// `314 Customize`: the item gets its custom name (GWCA's `customized`); a
    /// re-detail clears it.
    Customize {
        /// The item.
        item: u32,
    },
    /// `352 ReportDetailHigh`: the high half alone, for a known item
    /// (it writes the count too).
    DetailHigh {
        /// The item.
        item: u32,
        /// The high half.
        high: HighDetail,
    },
    /// `355`: a salvage session opened on `item`.
    SalvageOpen {
        /// The item.
        item: u32,
    },
    /// `356`/`357`/`358`: the session closed or took its materials.
    SalvageClosed,
    /// `131 InteractUi` kind 0: the server opened the Xunlai storage.
    StorageOpen {
        /// Bit 1 material storage,
        /// bit 2 the anniversary pane.
        flags: u32,
    },
    /// `0–9`: the trade session.
    Trade(trade::TradeMessage),
    /// `239 StatVisUpdate`: `bits = bits & !mask | value`.
    StatVis {
        /// The new bits.
        value: u32,
        /// Which bits change.
        mask: u32,
    },
    /// `114 HeroActivate`: a hero's agent and its inventory.
    HeroActivate {
        /// The hero's agent.
        agent: u32,
        /// The hero's id.
        hero: u16,
        /// The hero's inventory.
        inventory: u32,
    },
    /// `117 HeroDeactivate`: the agent's hero record goes.
    HeroDeactivate {
        /// The agent.
        agent: u32,
    },
}

/// An active hero as the inventory reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeroInventory {
    /// The hero's id.
    pub hero: u16,
    /// The hero's inventory (its inventory key).
    pub inventory: u16,
}

/// The part of an item's high detail Eden reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighDetail {
    /// The model id.
    pub model_id: u32,
    /// The stack count (stored as a `u16`).
    pub count: u16,
    /// The base name (the message's string). A customised
    /// item's may carry a character name: sealed, never logged.
    pub name: Option<crate::ui_strings::WireText>,
    /// The mod code stream.
    pub codes: Vec<u32>,
}

/// An item order the UI asks the game link to send (`CtoS 105`,
/// `108`, `114`, `117`, `126`): the shared
/// `eden-orders` enum. The quest log's orders are
/// built by [`crate::quest_log::QuestCommand::item_order`], the merchant's by
/// [`crate::vendor::TransactCommand::order`].
pub use eden_orders::ItemOrder;

/// An item's `ItemData`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemData {
    /// The model/icon file id (the wire's `& 0x7fff_ffff`).
    pub file_id: u32,
    /// The item type.
    pub item_type: u8,
    /// The material id.
    pub material: u8,
    /// The dye colour word (`ui_art::ItemDye`).
    pub color: u16,
    /// The value.
    pub value: u32,
    /// `ItemData.flags`.
    pub flags: u32,
}

/// `ItemData.flags`: the item takes both hands (a bow too).
pub const ITEM_FLAG_TWO_HANDED: u32 = 0x20_0000;

/// Which hand items (lead, off-hand) stay equipped but are not in use: the
/// off-hand under a two-handed lead (its flags word `lead_flags`; 0 for an
/// empty hand), and both while a `bundle` is carried. Such an item keeps its
/// slot, with the red "no" sign, and is not held.
#[must_use]
pub const fn hands_at_rest(lead_flags: u32, bundle: bool) -> [bool; 2] {
    [bundle, bundle || lead_flags & ITEM_FLAG_TWO_HANDED != 0]
}

/// The wire's file-id mask.
pub const FILE_ID_MASK: u32 = 0x7fff_ffff;

/// The default item profession: profession id 0xb, no
/// profession.
pub const NO_PROFESSION: u8 = 0xb;

/// One item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// `ItemData`.
    pub data: ItemData,
    /// The stack count (a detail resets it to 1).
    pub quantity: u16,
    /// The formula plus one; 0 = none.
    pub formula: u16,
    /// Material-salvageable.
    pub salvageable: u8,
    /// High detail, when known.
    pub high: Option<HighDetail>,
    /// Where it is: inventory, bag, slot.
    pub at: Option<(u16, BagId, u8)>,
    /// Its profession: set by `346`; a detail resets it to [`NO_PROFESSION`].
    pub profession: u8,
    /// It has a custom name (`314`); a detail clears it.
    pub customized: bool,
}

#[cfg(test)]
impl Item {
    /// One piece with high detail, placed nowhere.
    pub(crate) fn detailed(data: ItemData, high: HighDetail) -> Self {
        Self {
            data,
            quantity: 1,
            formula: 0,
            salvageable: 0,
            high: Some(high),
            at: None,
            profession: NO_PROFESSION,
            customized: false,
        }
    }
}

/// One bag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bag {
    /// The bag type.
    pub bag_type: u8,
    /// Its bag slot, if it has one.
    pub slot: Option<BagSlot>,
    /// The bag id.
    pub id: BagId,
    /// The item that is the bag (0: none).
    pub item: u32,
    /// The items by slot; the length is the capacity.
    pub items: Vec<Option<u32>>,
}

/// One inventory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    /// The inventory kind.
    pub kind: u8,
    /// Its bags.
    pub bags: Vec<Bag>,
    /// Character gold.
    pub gold: u32,
    /// Storage gold.
    pub gold_account: u32,
}

impl Inventory {
    fn bag_mut(&mut self, id: BagId) -> Option<&mut Bag> {
        self.bags.iter_mut().find(|b| b.id == id)
    }

    /// The bag at `slot`.
    #[must_use]
    pub fn bag_at(&self, slot: BagSlot) -> Option<&Bag> {
        self.bags.iter().find(|b| b.slot == Some(slot))
    }

    /// Clears `item` from whichever slot holds it.
    fn take(&mut self, item: u32) {
        for bag in &mut self.bags {
            for s in &mut bag.items {
                if *s == Some(item) {
                    *s = None;
                }
            }
        }
    }
}

/// The items and inventories.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InventoryStore {
    items: BTreeMap<u32, Item>,
    inventories: BTreeMap<u16, Inventory>,
    player: Option<u16>,
    /// The open salvage session's item (`355` until `356`–`358`).
    salvage: Option<u32>,
    /// A storage open not yet taken ([`Self::take_storage_open`]).
    storage_open: bool,
    /// The last storage open's flags ([`Self::storage_flags`]).
    storage_flags: u32,
    /// The trade session.
    trade: trade::TradeSession,
    /// The player's equipment visibility bits.
    stat_vis: u32,
    /// Active heroes by agent (`114` / `117`).
    heroes: BTreeMap<u32, HeroInventory>,
    /// The items in the inventory: set by an add, a move, a swap, equipping a
    /// bag and adding a bag (the bag's own item); cleared by a removal, an
    /// inventory's end and a bag's removal (the bag's items, which keep their
    /// bag and slot). A new detail keeps an item's place only while it is set.
    /// Bounded by [`MAX_ITEMS`].
    placed: BTreeSet<u32>,
}

impl InventoryStore {
    /// One message. Returns whether anything changed; a refused message
    /// (out of range, unknown inventory or bag) changes nothing.
    #[allow(clippy::too_many_lines, reason = "one arm per inventory message")]
    pub fn apply(&mut self, update: InventoryUpdate) -> bool {
        match update {
            InventoryUpdate::StorageOpen { flags } => {
                self.storage_open = true;
                self.storage_flags = flags;
                true
            }
            InventoryUpdate::Trade(update) => self.trade.apply(update),
            InventoryUpdate::HeroActivate {
                agent,
                hero,
                inventory,
            } => {
                // A key past `u16` is no inventory Eden can hold.
                let Ok(inventory) = u16::try_from(inventory) else {
                    return false;
                };
                if self.heroes.len() >= MAX_INVENTORIES && !self.heroes.contains_key(&agent) {
                    return false;
                }
                let record = HeroInventory { hero, inventory };
                self.heroes.insert(agent, record) != Some(record)
            }
            InventoryUpdate::HeroDeactivate { agent } => self.heroes.remove(&agent).is_some(),
            InventoryUpdate::StatVis { value, mask } => {
                // `old & ~mask | value`.
                self.stat_vis = self.stat_vis & !mask | value;
                true
            }
            InventoryUpdate::SalvageOpen { item } => {
                self.salvage = Some(item);
                true
            }
            InventoryUpdate::SalvageClosed => self.salvage.take().is_some(),
            InventoryUpdate::Count { item, quantity } => {
                let Some(it) = self.items.get_mut(&item) else {
                    return false;
                };
                it.quantity = u16::try_from(quantity).unwrap_or(u16::MAX);
                true
            }
            // An unknown item is ignored.
            InventoryUpdate::Profession { item, profession } => {
                let Some(it) = self.items.get_mut(&item) else {
                    return false;
                };
                it.profession = profession;
                true
            }
            // An unknown item is ignored.
            InventoryUpdate::Customize { item } => {
                let Some(it) = self.items.get_mut(&item) else {
                    return false;
                };
                it.customized = true;
                true
            }
            // Assumed: an unknown item is ignored.
            InventoryUpdate::DetailHigh { item, mut high } => {
                let Some(it) = self.items.get_mut(&item) else {
                    return false;
                };
                high.codes.truncate(MAX_CODES);
                it.quantity = high.count;
                it.high = Some(high);
                true
            }
            InventoryUpdate::Detail {
                item,
                data,
                formula,
                salvageable,
                high,
            } => {
                if item >= MAX_ITEMS {
                    return false;
                }
                let data = ItemData {
                    file_id: data.file_id & FILE_ID_MASK,
                    ..data
                };
                // A new detail keeps the
                // bag and slot only while the item is in the inventory.
                let at = self
                    .items
                    .get(&item)
                    .and_then(|i| i.at)
                    .filter(|_| self.placed.contains(&item));
                // The count is 1, or the message's with high detail.
                let quantity = high.as_ref().map_or(1, |h| h.count);
                self.items.insert(
                    item,
                    Item {
                        data,
                        quantity,
                        formula,
                        salvageable,
                        high: high.map(|mut h| {
                            h.codes.truncate(MAX_CODES);
                            h
                        }),
                        at,
                        // The default.
                        profession: NO_PROFESSION,
                        // A detail clears it.
                        customized: false,
                    },
                );
                true
            }
            InventoryUpdate::DetailReset {
                item,
                data,
                formula,
                salvageable,
                high,
            } => {
                if item >= MAX_ITEMS {
                    return false;
                }
                // Freed: the detail that follows makes
                // a fresh item, placed nowhere.
                self.placed.remove(&item);
                if let Some(it) = self.items.get_mut(&item) {
                    it.at = None;
                }
                self.apply(InventoryUpdate::Detail {
                    item,
                    data,
                    formula,
                    salvageable,
                    high,
                })
            }
            InventoryUpdate::Create { inventory, kind } => {
                // An instance's inventories end with it, with no message, and
                // a later one gives their numbers out again: this one is new.
                self.apply(InventoryUpdate::Destroy { inventory });
                if self.inventories.len() >= MAX_INVENTORIES {
                    return false;
                }
                self.inventories.insert(
                    inventory,
                    Inventory {
                        kind,
                        ..Inventory::default()
                    },
                );
                if kind == PLAYER_INVENTORY_KIND {
                    self.player = Some(inventory);
                }
                true
            }
            InventoryUpdate::Destroy { inventory } => {
                if self.player == Some(inventory) {
                    self.player = None;
                }
                // Its items lose their bag, slot and membership.
                for (id, item) in &mut self.items {
                    if item.at.is_some_and(|(inv, ..)| inv == inventory) {
                        item.at = None;
                        self.placed.remove(id);
                    }
                }
                self.inventories.remove(&inventory).is_some()
            }
            InventoryUpdate::AddBag {
                inventory,
                bag_type,
                index,
                bag,
                slots,
                item,
            } => {
                let Some(inv) = self.inventories.get_mut(&inventory) else {
                    return false;
                };
                let slot = bag_slot_for(bag_type, index);
                let replaces = |b: &Bag| b.id == bag || (slot.is_some() && b.slot == slot);
                // A slot-less bag with a fresh id is a new bag: past
                // `MAX_BAGS` the add is refused.
                if inv.bags.len() >= MAX_BAGS && !inv.bags.iter().any(replaces) {
                    return false;
                }
                inv.bags.retain(|b| !replaces(b));
                inv.bags.push(Bag {
                    bag_type,
                    slot,
                    id: bag,
                    item,
                    items: vec![None; usize::from(slots)],
                });
                // The bag's item is in the inventory.
                if item != 0 && item < MAX_ITEMS {
                    self.placed.insert(item);
                }
                true
            }
            InventoryUpdate::GrowBag {
                inventory,
                bag,
                slots,
            } => {
                let Some(b) = self
                    .inventories
                    .get_mut(&inventory)
                    .and_then(|inv| inv.bag_mut(bag))
                else {
                    return false;
                };
                // A shrink keeps nothing past the new end.
                b.items.resize(usize::from(slots), None);
                true
            }
            InventoryUpdate::RemoveBag { inventory, bag } => {
                let Some(inv) = self.inventories.get_mut(&inventory) else {
                    return false;
                };
                // `RemoveBag`: the bag's items leave the inventory
                // but keep their bag and slot.
                for b in inv.bags.iter().filter(|b| b.id == bag) {
                    for id in b.items.iter().flatten() {
                        self.placed.remove(id);
                    }
                }
                let before = inv.bags.len();
                inv.bags.retain(|b| b.id != bag);
                before != inv.bags.len()
            }
            InventoryUpdate::Place {
                inventory,
                item,
                bag,
                slot,
            } => self.place(inventory, item, bag, slot),
            InventoryUpdate::Remove { inventory, item } => {
                let Some(inv) = self.inventories.get_mut(&inventory) else {
                    return false;
                };
                inv.take(item);
                // Bag, slot and inventory membership cleared.
                self.placed.remove(&item);
                if let Some(it) = self.items.get_mut(&item) {
                    it.at = None;
                }
                true
            }
            InventoryUpdate::BagEquipped {
                inventory,
                slot,
                bag,
                slots,
                item,
            } => {
                self.apply(InventoryUpdate::Remove { inventory, item })
                    && self.apply(InventoryUpdate::AddBag {
                        inventory,
                        bag_type: bag_type::INVENTORY,
                        index: slot,
                        bag,
                        slots,
                        item,
                    })
            }
            InventoryUpdate::BagMoved {
                inventory,
                from,
                to,
            } => {
                let (from, to) = (BagSlot(from), BagSlot(to));
                let Some(inv) = self.inventories.get_mut(&inventory) else {
                    return false;
                };
                // Both slots must be basic, with a bag at `from`.
                if !from.is_basic() || !to.is_basic() || inv.bag_at(from).is_none() {
                    return false;
                }
                for b in &mut inv.bags {
                    if b.slot == Some(from) {
                        b.slot = Some(to);
                    } else if b.slot == Some(to) {
                        b.slot = Some(from);
                    }
                }
                true
            }
            InventoryUpdate::BagUnequipped {
                inventory,
                item,
                bag,
                slot,
            } => {
                let Some(inv) = self.inventories.get_mut(&inventory) else {
                    return false;
                };
                if item != 0 {
                    inv.bags.retain(|b| b.item != item);
                }
                self.place(inventory, item, bag, slot)
            }
            InventoryUpdate::Compact { inventory, bag } => {
                let Some(b) = self
                    .inventories
                    .get_mut(&inventory)
                    .and_then(|inv| inv.bag_mut(bag))
                else {
                    return false;
                };
                let len = b.items.len();
                let packed: Vec<u32> = b.items.iter().flatten().copied().collect();
                b.items = packed.iter().copied().map(Some).collect();
                b.items.resize(len, None);
                for (slot, id) in packed.iter().enumerate() {
                    if let (Some(it), Ok(slot)) = (self.items.get_mut(id), u8::try_from(slot)) {
                        it.at = Some((inventory, bag, slot));
                    }
                }
                true
            }
            InventoryUpdate::Swap { inventory, a, b } => {
                // A swap finds the inventory by the message's key and trades
                // the two items' **own** bag slots: both removed, each added
                // at the other's. The message's inventory is not compared
                // with the items'.
                let (Some(at_a), Some(at_b)) = (
                    self.items.get(&a).and_then(|i| i.at),
                    self.items.get(&b).and_then(|i| i.at),
                ) else {
                    tracing::info!(
                        inventory,
                        a,
                        b,
                        a_placed = self.items.get(&a).is_some_and(|i| i.at.is_some()),
                        b_placed = self.items.get(&b).is_some_and(|i| i.at.is_some()),
                        "StoC 338 swap: an item is in no bag slot; ignored"
                    );
                    return false;
                };
                if at_a.0 != inventory || at_b.0 != inventory {
                    tracing::info!(
                        inventory,
                        a_in = at_a.0,
                        b_in = at_b.0,
                        "StoC 338 swap: the items' inventory is not the message's; swapped as the client does"
                    );
                }
                // Both places are checked first: a slot past a shrunk bag
                // would refuse the second after the first had moved `a`.
                if !self.slot_exists(at_a) || !self.slot_exists(at_b) {
                    return false;
                }
                self.place(at_b.0, a, at_b.1, at_b.2) && self.place(at_a.0, b, at_a.1, at_a.2)
            }
            InventoryUpdate::Gold {
                inventory,
                account,
                delta,
            } => {
                let Some(inv) = self.inventories.get_mut(&inventory) else {
                    return false;
                };
                let field = if account {
                    &mut inv.gold_account
                } else {
                    &mut inv.gold
                };
                let next = i64::from(*field)
                    .saturating_add(delta)
                    .clamp(0, i64::from(u32::MAX));
                *field = u32::try_from(next).unwrap_or(0);
                self.trade.gold_changed(self.gold().0);
                true
            }
        }
    }

    /// Whether `(inventory, bag, slot)` is a slot of a bag the store holds.
    fn slot_exists(&self, (inventory, bag, slot): (u16, BagId, u8)) -> bool {
        self.inventories
            .get(&inventory)
            .and_then(|inv| inv.bags.iter().find(|b| b.id == bag))
            .is_some_and(|b| usize::from(slot) < b.items.len())
    }

    /// Adds or moves `item` to `slot` of `bag`, leaving its
    /// old slot.
    fn place(&mut self, inventory: u16, item: u32, bag: BagId, slot: u8) -> bool {
        if item >= MAX_ITEMS {
            return false;
        }
        let fits = self
            .inventories
            .get_mut(&inventory)
            .and_then(|inv| inv.bag_mut(bag))
            .is_some_and(|b| usize::from(slot) < b.items.len());
        if !fits {
            return false;
        }
        if let Some((old_inv, ..)) = self.items.get(&item).and_then(|i| i.at)
            && let Some(old) = self.inventories.get_mut(&old_inv)
        {
            old.take(item);
        }
        let Some(b) = self
            .inventories
            .get_mut(&inventory)
            .and_then(|inv| inv.bag_mut(bag))
        else {
            return false;
        };
        if let Some(s) = b.items.get_mut(usize::from(slot))
            && let Some(other) = s.replace(item)
            && other != item
            && let Some(o) = self.items.get_mut(&other)
        {
            o.at = None;
        }
        self.items
            .entry(item)
            .or_insert(Item {
                data: ItemData::default(),
                quantity: 1,
                formula: 0,
                salvageable: 0,
                high: None,
                at: None,
                profession: NO_PROFESSION,
                customized: false,
            })
            .at = Some((inventory, bag, slot));
        // Now in the inventory.
        self.placed.insert(item);
        true
    }

    /// The open salvage session's item.
    #[must_use]
    pub const fn salvage_session(&self) -> Option<u32> {
        self.salvage
    }

    /// The equipment visibility bits.
    #[must_use]
    pub const fn stat_vis(&self) -> u32 {
        self.stat_vis
    }

    /// The trade session.
    #[must_use]
    pub const fn trade(&self) -> &trade::TradeSession {
        &self.trade
    }

    /// The trade session, to order on.
    pub const fn trade_mut(&mut self) -> &mut trade::TradeSession {
        &mut self.trade
    }

    /// The character's and the storage's gold.
    #[must_use]
    pub fn gold(&self) -> (u32, u32) {
        self.player().map_or((0, 0), |p| (p.gold, p.gold_account))
    }

    /// The most gold to deposit: nothing once
    /// storage holds more than [`STORAGE_GOLD_MAX`] − 1, else the
    /// character's gold up to the room left.
    #[must_use]
    pub fn max_deposit(&self) -> u32 {
        let (gold, account) = self.gold();
        if account >= STORAGE_GOLD_MAX {
            0
        } else {
            gold.min(STORAGE_GOLD_MAX.saturating_sub(account))
        }
    }

    /// The most gold to withdraw: the same, the other
    /// way, under [`CHARACTER_GOLD_MAX`].
    #[must_use]
    pub fn max_withdraw(&self) -> u32 {
        let (gold, account) = self.gold();
        if gold >= CHARACTER_GOLD_MAX {
            0
        } else {
            account.min(CHARACTER_GOLD_MAX.saturating_sub(gold))
        }
    }

    /// Whether gold can move: `(deposit, withdraw)`.
    #[must_use]
    pub fn can_transfer_gold(&self) -> (bool, bool) {
        let (gold, account) = self.gold();
        (
            account < STORAGE_GOLD_MAX && gold != 0,
            account != 0 && gold < CHARACTER_GOLD_MAX,
        )
    }

    /// Whether the server opened the storage since the last call.
    pub const fn take_storage_open(&mut self) -> bool {
        let open = self.storage_open;
        self.storage_open = false;
        open
    }

    /// The last storage open's flags: `{materials, anniversary}`.
    #[must_use]
    pub const fn storage_flags(&self) -> (bool, bool) {
        (
            self.storage_flags & storage_flag::MATERIALS != 0,
            self.storage_flags & storage_flag::ANNIVERSARY != 0,
        )
    }

    /// The unlocked storage panes' slots, in order (the storage bags the
    /// server added).
    #[must_use]
    pub fn storage_panes(&self) -> Vec<BagSlot> {
        self.player().map_or_else(Vec::new, |inv| {
            (STORAGE_FIRST..BAG_SLOTS)
                .map(BagSlot)
                .filter(|&s| {
                    inv.bag_at(s)
                        .is_some_and(|b| b.bag_type == bag_type::STORAGE)
                })
                .collect()
        })
    }

    /// The inventory holding `item`.
    #[must_use]
    pub fn inventory_of(&self, item: u32) -> Option<u16> {
        self.items.get(&item)?.at.map(|(inventory, ..)| inventory)
    }

    /// The player's inventory id (the controlled agent's).
    #[must_use]
    pub const fn player_inventory(&self) -> Option<u16> {
        self.player
    }

    /// The player's inventory.
    #[must_use]
    pub fn player(&self) -> Option<&Inventory> {
        self.player.and_then(|id| self.inventories.get(&id))
    }

    /// An item.
    #[must_use]
    pub fn item(&self, id: u32) -> Option<&Item> {
        self.items.get(&id)
    }

    /// Every item the store holds (the material viewer learns
    /// their icons).
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.items.values()
    }

    /// The equipped items by equip slot (the inventory's equipped
    /// bag, the one `InventoryAddBag` type 2 makes), or `None` without that
    /// bag.
    #[must_use]
    pub fn equipped(&self) -> Option<&[Option<u32>]> {
        self.equipped_in(self.player?)
    }

    /// The items a `338` swap of `a` and `b` takes out of the
    /// weapon sets, asked before the swap is applied: an item going into
    /// a storage bag (the other's bag of type 4) leaves every weapon set.
    #[must_use]
    pub fn swap_set_removals(&self, a: u32, b: u32) -> Vec<u32> {
        let in_storage = |item: u32| {
            self.items
                .get(&item)
                .and_then(|i| i.at)
                .and_then(|(inv, bag, _)| {
                    self.inventories
                        .get(&inv)?
                        .bags
                        .iter()
                        .find(|b| b.id == bag)
                })
                .is_some_and(|found| found.bag_type == bag_type::STORAGE)
        };
        let mut out = Vec::new();
        if in_storage(a) {
            out.push(b);
        }
        if in_storage(b) {
            out.push(a);
        }
        out
    }

    /// [`Self::equipped`] for inventory `inventory` (a hero's).
    #[must_use]
    pub fn equipped_in(&self, inventory: u16) -> Option<&[Option<u32>]> {
        self.inventories
            .get(&inventory)?
            .bags
            .iter()
            .find(|b| b.bag_type == bag_type::EQUIPPED)
            .map(|b| b.items.as_slice())
    }

    /// An agent's inventory:
    /// the controlled agent's is the player's inventory, a hero's is its
    /// record's; any other agent has none.
    #[must_use]
    pub fn inventory_of_agent(&self, agent: u32, controlled: Option<u32>) -> Option<u16> {
        if controlled == Some(agent) {
            return self.player;
        }
        self.heroes.get(&agent).map(|h| h.inventory)
    }

    /// The active heroes by agent.
    pub fn heroes(&self) -> impl Iterator<Item = (u32, HeroInventory)> + '_ {
        self.heroes.iter().map(|(&agent, &h)| (agent, h))
    }

    /// The bag items of `slot` on the player's inventory: the bag's
    /// items by slot, or `None` without that bag.
    #[must_use]
    pub fn bag_items(&self, slot: BagSlot) -> Option<&[Option<u32>]> {
        self.player()?.bag_at(slot).map(|b| b.items.as_slice())
    }

    /// The item that is the player's bag at
    /// `slot`, `None` without one (the merchant's bag selector).
    #[must_use]
    pub fn bag_item(&self, slot: BagSlot) -> Option<u32> {
        self.player()?
            .bag_at(slot)
            .map(|b| b.item)
            .filter(|&item| item != 0)
    }
}

#[cfg(test)]
mod tests;
