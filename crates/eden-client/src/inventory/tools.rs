//! GWToolbox's inventory helpers on Eden's store: what an item is (kits,
//! rarity, identified, salvageable) and the batch jobs built on it, starting
//! with Identify All.
//!
//! | Here | GWToolbox (`GWToolboxdll/Modules/`) |
//! |---|---|
//! | [`modifier`], [`Kind`] | `InventoryItem::GetModifier`, `IsIdentificationKit` / `IsLesserKit` / `IsExpertSalvageKit` / `IsPerfectSalvageKit` (mod `0x25E8`), `GetUses` (mod `0x2458`) |
//! | the [`Item`] predicates | `InventoryItem.h`: `GetIsIdentified` (`flags & 1`), `IsPurple` / `IsGold` / `IsGreen` (`0x40_0000` / `0x2_0000` / `0x10`), `IsUsable` (`0x100_0000`); `IsWeapon` / `IsArmor` by item type; `IsSalvagable(false)` and `CanBeIdentified` |
//! | [`IdentifyAll`] | `InventoryManager.cpp`: `GetNextUnidentifiedItem`, `Identify`, `IdentifyAll`, `ContinueIdentify`, the 5 s give-up in `Update` |
//! | [`SalvageAll`], [`salvage_candidates`] | `GetNextUnsalvagedItem`, `SalvageAll`, `Salvage`, `IsPendingSalvage`, `ContinueSalvage` (the session's materials, `GW::Items::SalvageMaterials`), `GetAvailableInventorySlot` |
//!
//! Eden's divergences, recorded: "Identify All Blue Items" and "Salvage All
//! White Items" are not offered (GWToolbox reads blue off the composed name,
//! `single_item_name[0] == 0xA3F`, and Eden composes no names), and an
//! unidentified item without a rarity flag counts as an unidentified blue;
//! GWToolbox's trophy rule (`GetRarity == White && info_string`) is taken
//! as never salvageable for the same reason; customised items are not
//! excluded (Eden does not read the flag); the lesser-kit prompt GWToolbox
//! clicks through is the client's own UI, which Eden does not show.
//! `salvage_rare_mats`, `salvage_nicholas_items`
//! ([`SalvageRules`]) and `identify_greens` ([`IdentifyAll::new`]) are the
//! Options' switches; a Nicholas item is one either Nicholas collects, by
//! its coded name (`DailyQuests::IsNicholasItem`,
//! [`crate::qol::nicholas_tip::is_nicholas_item`]).
//!
//! Source: transcribed from GWToolbox++ `InventoryItem.cpp/.h` and
//! `InventoryManager.cpp`. GWCA names are labels only.

use super::use_tool::UseAction;
use super::{BagSlot, InventoryStore, Item, ItemOrder};

/// The item-type byte, named as GWCA labels it.
pub mod item_type {
    /// The client's "Armor" (slot 2; GWCA's `Salvage`).
    pub const SALVAGE: u8 = 0;
    /// Axe.
    pub const AXE: u8 = 2;
    /// Boots.
    pub const BOOTS: u8 = 4;
    /// Bow.
    pub const BOW: u8 = 5;
    /// A carried bundle (flag, repair kit).
    pub const BUNDLE: u8 = 6;
    /// Chest piece.
    pub const CHESTPIECE: u8 = 7;
    /// Usable.
    pub const USABLE: u8 = 9;
    /// Materials and Z-coins.
    pub const MATERIALS_ZCOINS: u8 = 11;
    /// Off-hand.
    pub const OFFHAND: u8 = 12;
    /// Gloves.
    pub const GLOVES: u8 = 13;
    /// Hammer.
    pub const HAMMER: u8 = 15;
    /// Headpiece.
    pub const HEADPIECE: u8 = 16;
    /// The client's "Miscellaneous item" (GWCA's `CC_Shards`).
    pub const CC_SHARDS: u8 = 17;
    /// Leggings.
    pub const LEGGINGS: u8 = 19;
    /// Quest item.
    pub const QUEST_ITEM: u8 = 21;
    /// Wand.
    pub const WAND: u8 = 22;
    /// Shield.
    pub const SHIELD: u8 = 24;
    /// Staff.
    pub const STAFF: u8 = 26;
    /// Sword.
    pub const SWORD: u8 = 27;
    /// Trophy.
    pub const TROPHY: u8 = 30;
    /// Daggers.
    pub const DAGGERS: u8 = 32;
    /// Scythe.
    pub const SCYTHE: u8 = 35;
    /// Spear.
    pub const SPEAR: u8 = 36;
    /// Storybook.
    pub const STORYBOOK: u8 = 43;
}

/// `ItemData.flags` bits GWToolbox reads.
pub mod flag {
    /// `GetIsIdentified`.
    pub const IDENTIFIED: u32 = 0x1;
    /// `IsGreen`.
    pub const GREEN: u32 = 0x10;
    /// `IsGold`.
    pub const GOLD: u32 = 0x2_0000;
    /// `IsPurple`.
    pub const PURPLE: u32 = 0x40_0000;
    /// `IsUsable`.
    pub const USABLE: u32 = 0x100_0000;
}

/// The kit modifier (`0x25E8`) and its `arg1` values.
mod kit {
    /// The modifier.
    pub(super) const MOD: u32 = 0x25e8;
    /// An identification kit.
    pub(super) const IDENTIFICATION: u32 = 1;
    /// An expert salvage kit.
    pub(super) const EXPERT_SALVAGE: u32 = 2;
    /// A (lesser) salvage kit.
    pub(super) const LESSER_SALVAGE: u32 = 3;
    /// A perfect salvage kit.
    pub(super) const PERFECT_SALVAGE: u32 = 6;
}

/// The uses modifier (`GetUses`: `arg2`, else 1, times the count).
const USES_MOD: u32 = 0x2458;
/// The model file GWToolbox never identifies (`CanBeIdentified`).
const NEVER_IDENTIFIED_FILE: u32 = 0x44cac;

/// `GW::ItemModifier::identifier`: the high half of a code word.
const fn identifier(code: u32) -> u32 {
    code >> 16
}

/// `arg1`: bits 8..16.
const fn arg1(code: u32) -> u32 {
    (code >> 8) & 0xff
}

/// `arg2`: bits 0..8.
const fn arg2(code: u32) -> u32 {
    code & 0xff
}

/// `GetModifier`: the first code with `id`, from high detail.
#[must_use]
pub fn modifier(item: &Item, id: u32) -> Option<u32> {
    item.high
        .as_ref()?
        .codes
        .iter()
        .copied()
        .find(|&c| identifier(c) == id)
}

/// What a kit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An identification kit.
    IdentificationKit,
    /// A (lesser) salvage kit.
    SalvageKit,
    /// An expert salvage kit.
    ExpertSalvageKit,
    /// A perfect salvage kit.
    PerfectSalvageKit,
    /// Anything else.
    Other,
}

/// The item's [`Kind`].
#[must_use]
pub fn kind(item: &Item) -> Kind {
    match modifier(item, kit::MOD).map(arg1) {
        Some(kit::IDENTIFICATION) => Kind::IdentificationKit,
        Some(kit::LESSER_SALVAGE) => Kind::SalvageKit,
        Some(kit::EXPERT_SALVAGE) => Kind::ExpertSalvageKit,
        Some(kit::PERFECT_SALVAGE) => Kind::PerfectSalvageKit,
        _ => Kind::Other,
    }
}

/// `GetUses`.
#[must_use]
pub fn uses(item: &Item) -> u32 {
    modifier(item, USES_MOD)
        .map_or(1, arg2)
        .saturating_mul(u32::from(item.quantity))
}

const fn has(item: &Item, bit: u32) -> bool {
    item.data.flags & bit != 0
}

/// `GetIsIdentified`.
#[must_use]
pub const fn is_identified(item: &Item) -> bool {
    has(item, flag::IDENTIFIED)
}

/// `IsPurple`.
#[must_use]
pub const fn is_purple(item: &Item) -> bool {
    has(item, flag::PURPLE)
}

/// `IsGold`.
#[must_use]
pub const fn is_gold(item: &Item) -> bool {
    has(item, flag::GOLD)
}

/// `IsGreen`.
#[must_use]
pub const fn is_green(item: &Item) -> bool {
    has(item, flag::GREEN)
}

/// `IsWeapon`.
#[must_use]
pub const fn is_weapon(item: &Item) -> bool {
    use item_type as t;
    matches!(
        item.data.item_type,
        t::AXE
            | t::SWORD
            | t::SHIELD
            | t::SCYTHE
            | t::BOW
            | t::WAND
            | t::STAFF
            | t::OFFHAND
            | t::DAGGERS
            | t::HAMMER
            | t::SPEAR
    )
}

/// `IsArmor`.
#[must_use]
pub const fn is_armor(item: &Item) -> bool {
    use item_type as t;
    matches!(
        item.data.item_type,
        t::HEADPIECE | t::CHESTPIECE | t::LEGGINGS | t::BOOTS | t::GLOVES
    )
}

/// `IsSalvagable(false, false)`: the item alone, not its bag.
#[must_use]
pub const fn is_salvageable(item: &Item) -> bool {
    use item_type as t;
    if item.formula == 0 || has(item, flag::USABLE) || is_green(item) {
        return false;
    }
    match item.data.item_type {
        // `GetRarity == White && info_string`: Eden has neither.
        t::TROPHY => false,
        t::SALVAGE | t::CC_SHARDS => true,
        t::MATERIALS_ZCOINS => item.salvageable != 0,
        _ => is_weapon(item) || is_armor(item),
    }
}

/// `CanBeIdentified`.
#[must_use]
pub const fn can_be_identified(item: &Item) -> bool {
    use item_type as t;
    if is_identified(item) {
        return false;
    }
    if is_salvageable(item) {
        return true;
    }
    if matches!(
        item.data.item_type,
        t::BUNDLE | t::USABLE | t::QUEST_ITEM | t::STORYBOOK
    ) {
        return false;
    }
    if is_weapon(item) || is_armor(item) {
        return true;
    }
    !is_green(item) && item.data.file_id != NEVER_IDENTIFIED_FILE
}

/// The rare-material modifier (`IsRareMaterial`: `arg1 > 11`).
const MATERIAL_MOD: u32 = 0x2508;
/// `IsRareMaterial`'s threshold.
const RARE_MATERIAL_ABOVE: u32 = 11;

/// `IsRareMaterial`.
#[must_use]
pub fn is_rare_material(item: &Item) -> bool {
    modifier(item, MATERIAL_MOD).is_some_and(|m| arg1(m) > RARE_MATERIAL_ABOVE)
}

/// Which items Salvage All takes (`SalvageAllType`, less `White`: Eden
/// cannot tell white from blue, see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SalvageFilter {
    /// White and identified blue.
    BlueAndLower,
    /// …and identified purple.
    PurpleAndLower,
    /// …and identified gold.
    GoldAndLower,
}

/// The bags Salvage All walks: backpack to bag 2 (`GetNextUnsalvagedItem`).
const SALVAGE_BAGS: core::ops::RangeInclusive<u8> = 0..=3;

/// GWToolbox's "Salvage All options"
/// (`InventoryManager.h` 65-66).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SalvageRules {
    /// `salvage_rare_mats` (off): rare materials are taken.
    pub rare_mats: bool,
    /// `salvage_nicholas_items` (on): Nicholas's items are taken.
    pub nicholas: bool,
}

impl Default for SalvageRules {
    fn default() -> Self {
        Self {
            rare_mats: false,
            nicholas: true,
        }
    }
}

/// `GetNextUnsalvagedItem`'s test for one item under `rules`. An
/// unidentified item without a rarity flag is taken for an unidentified
/// blue and skipped.
#[must_use]
pub fn salvage_takes(item: &Item, filter: SalvageFilter, rules: SalvageRules) -> bool {
    if item.data.value == 0 || !is_salvageable(item) || is_armor(item) {
        return false;
    }
    if is_rare_material(item) && !rules.rare_mats {
        return false;
    }
    if !rules.nicholas && crate::qol::nicholas_tip::is_nicholas_item(item) {
        return false;
    }
    if !is_identified(item) {
        return false;
    }
    if is_gold(item) {
        filter >= SalvageFilter::GoldAndLower
    } else if is_purple(item) {
        filter >= SalvageFilter::PurpleAndLower
    } else {
        true
    }
}

/// GWToolbox's `salvage_from_backpack`, `salvage_from_belt_pouch`,
/// `salvage_from_bag_1`, `salvage_from_bag_2` (each on): which of
/// `SALVAGE_BAGS` Salvage All takes from (`IsBagToSalvageFrom`, 80–89).
pub type SalvageBags = [bool; 4];

/// The items Salvage All would take now from `bags` under `rules`, bag by
/// bag, slot by slot (the confirmation's count).
#[must_use]
pub fn salvage_candidates(
    store: &InventoryStore,
    filter: SalvageFilter,
    bags: SalvageBags,
    rules: SalvageRules,
) -> Vec<u32> {
    SALVAGE_BAGS
        .zip(bags)
        .filter(|&(_, on)| on)
        .filter_map(|(slot, _)| store.bag_items(BagSlot(slot)))
        .flat_map(|items| items.iter().flatten().copied())
        .filter(|&id| {
            store
                .item(id)
                .is_some_and(|i| salvage_takes(i, filter, rules))
        })
        .collect()
}

/// `GetAvailableInventorySlot`'s answer reduced to "is there one": an empty
/// slot in the backpack to bag 2.
fn has_free_slot(store: &InventoryStore) -> bool {
    SALVAGE_BAGS
        .filter_map(|slot| store.bag_items(BagSlot(slot)))
        .any(|items| items.iter().any(Option::is_none))
}

/// What one salvage waits on (`IsPendingSalvage`): the kit's uses and the
/// item's count when it began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingSalvage {
    item: u32,
    kit_uses: u32,
    quantity: u16,
    since: u32,
    material_sent: bool,
}

/// Salvage All: one session at a time — `CtoS 119 {inventory, kit, item}`,
/// then `122` (the materials) when the session opens, the next item once
/// both the kit's uses and the item's count moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SalvageAll {
    kit: u32,
    queue: Vec<u32>,
    pending: Option<PendingSalvage>,
    /// Items salvaged so far.
    pub salvaged: u32,
}

/// GWToolbox's give-up: no progress in 5 s.
pub const SALVAGE_TIMEOUT_MS: u32 = 5000;

impl SalvageAll {
    /// A job over `items` (the confirmed candidates) with `kit`.
    #[must_use]
    pub const fn new(kit: u32, items: Vec<u32>) -> Self {
        Self {
            kit,
            queue: items,
            pending: None,
            salvaged: 0,
        }
    }

    /// One tick at `now_ms` (`ContinueSalvage`, `SalvageAll`).
    pub fn step(&mut self, store: &InventoryStore, now_ms: u32) -> Step {
        if let Some(p) = self.pending.as_mut() {
            let kit_moved = store.item(self.kit).is_none_or(|k| uses(k) != p.kit_uses);
            let item_moved = store.item(p.item).is_none_or(|i| i.quantity != p.quantity);
            if !(kit_moved && item_moved) {
                if now_ms.wrapping_sub(p.since) > SALVAGE_TIMEOUT_MS {
                    return Step::TimedOut;
                }
                if !p.material_sent && store.salvage_session() == Some(p.item) {
                    p.material_sent = true;
                    p.since = now_ms;
                    return Step::Send(ItemOrder::SalvageMaterial);
                }
                return Step::Wait;
            }
            self.pending = None;
            self.salvaged = self.salvaged.saturating_add(1);
        }
        if !has_free_slot(store) {
            return Step::Done;
        }
        let Some(kit) = store.item(self.kit).filter(|k| {
            matches!(
                kind(k),
                Kind::SalvageKit | Kind::ExpertSalvageKit | Kind::PerfectSalvageKit
            )
        }) else {
            return Step::Done;
        };
        let kit_uses = uses(kit);
        // Skip what moved or was consumed since the confirmation.
        while let Some(&item) = self.queue.first() {
            self.queue.remove(0);
            let Some(it) = store.item(item) else {
                continue;
            };
            let Some(inventory) = store.inventory_of(item) else {
                continue;
            };
            self.pending = Some(PendingSalvage {
                item,
                kit_uses,
                quantity: it.quantity,
                since: now_ms,
                material_sent: false,
            });
            return Step::Send(ItemOrder::SalvageBegin {
                inventory,
                kit: self.kit,
                item,
            });
        }
        Step::Done
    }
}

/// The item types the bag's use sends a use order
/// for: usable, scroll, present, minipet, storybook. Kits enter a tool drag
/// (`super::use_tool`); runes, dyes and quest items start drags Eden does not
/// build (`Pending`).
const USE_TYPES: [u8; 5] = [
    item_type::USABLE,
    SCROLL,
    PRESENT,
    MINIPET,
    item_type::STORYBOOK,
];
/// Item type31, the client's "Scroll".
const SCROLL: u8 = 31;
/// Item type33 (no client name; slot 9).
const PRESENT: u8 = 33;
/// Item type34, the client's "Miniature".
const MINIPET: u8 = 34;

/// The client's equip-mask zero types: exactly the
/// rows whose slot word is 9, "none".
const NOT_EQUIPPABLE: u64 = 0xbe6_e0b6_4f08;
/// The equip mask's bound.
const EQUIP_TYPES: u8 = 0x2e;

/// The client's equip mask of a type:
/// `type < 0x2e` and its bit clear in `NOT_EQUIPPABLE` give
/// `1 << equip slot(type)`, anything else 0. Types 0, 1, 6, 25, 28 and 42
/// are equippable here too (GWToolbox's `IsEquippable` leaves them out).
#[must_use]
pub fn type_equip_mask(item_type: u8) -> u32 {
    if item_type >= EQUIP_TYPES || NOT_EQUIPPABLE & (1 << item_type) != 0 {
        return 0;
    }
    1u32.checked_shl(crate::pvp_catalogue::equip_slot(u32::from(item_type)))
        .unwrap_or(0)
}
/// Item type 3, a bag.
pub const BAG_TYPE: u8 = 3;
/// The unclaimed-items bag slot (the can-equip test refuses items in it).
const UNCLAIMED: BagSlot = BagSlot(6);

/// The can-equip test's type test: not type 0, and a
/// non-zero [`type_equip_mask`].
#[must_use]
pub fn type_can_equip(item_type: u8) -> bool {
    item_type != 0 && type_equip_mask(item_type) != 0
}

/// The can-equip test: high detail, not in unclaimed items,
/// an equippable type, not type 0 ([`type_can_equip`]).
#[must_use]
pub fn can_equip(store: &InventoryStore, id: u32) -> bool {
    let Some(item) = store.item(id) else {
        return false;
    };
    let t = item.data.item_type;
    let in_unclaimed = store
        .player()
        .and_then(|inv| inv.bag_at(UNCLAIMED))
        .is_some_and(|b| b.items.contains(&Some(id)));
    item.high.is_some() && !in_unclaimed && type_can_equip(t)
}

/// The equip slots `id` goes in, as the equipment pane's drag test
/// reads them (the slot's drag-target update, kind 5:
/// the can-equip test, then the item's equip mask `& slot mask`):
/// the equip mask is `1 << equip slot(type)`
/// (table column 0, `crate::pvp_catalogue::equip_slot`), 0
/// for an item [`can_equip`] refuses. Assumed: the item's equip mask is its
/// type's mask alone.
#[must_use]
pub fn equip_mask(store: &InventoryStore, id: u32) -> u32 {
    if !can_equip(store, id) {
        return 0;
    }
    store
        .item(id)
        .map_or(0, |item| type_equip_mask(item.data.item_type))
}

/// The item types a weapon slot takes: the item's equip mask `& 3`
/// (weapon or off-hand). The client's slot word
/// also puts 1, 6, 28 and 42 in a hand; they are
/// not listed.
const WEAPON_SLOT_TYPES: [u8; 11] = [
    item_type::AXE,
    item_type::BOW,
    item_type::OFFHAND,
    item_type::HAMMER,
    item_type::WAND,
    item_type::SHIELD,
    item_type::STAFF,
    item_type::SWORD,
    item_type::DAGGERS,
    item_type::SCYTHE,
    item_type::SPEAR,
];

/// The weapon slot's drop test (`0x2a`/`0x28`): [`can_equip`] and a
/// weapon or off-hand type (`WEAPON_SLOT_TYPES`).
#[must_use]
pub fn takes_weapon_slot(store: &InventoryStore, id: u32) -> bool {
    can_equip(store, id)
        && store
            .item(id)
            .is_some_and(|item| WEAPON_SLOT_TYPES.contains(&item.data.item_type))
}

/// The bag's double click: a usable item
/// (`flags & 0x100_0000`) goes to the use
/// [`super::use_tool::on_use`]), which orders a use for `USE_TYPES` or
/// starts a kit's tool drag; else an equippable one is equipped
/// (the equip order, `CtoS 48`); else a bag is equipped in the first
/// free slot (the equip-bag order `(item, -1)`, `CtoS 107`). The market-cost
/// prompt both arms open first is `Pending` (Eden has no market cost).
#[must_use]
pub fn double_click(store: &InventoryStore, id: u32) -> Option<UseAction> {
    let item = store.item(id)?;
    if has(item, flag::USABLE) {
        return super::use_tool::on_use(item, id, &USE_TYPES);
    }
    if can_equip(store, id) {
        return Some(UseAction::Order(ItemOrder::Equip { item: id }));
    }
    // The equip-bag order `(item, -1)`: wire slot `-1 + 1`, the first free
    // basic slot.
    (item.data.item_type == BAG_TYPE).then_some(UseAction::Order(ItemOrder::EquipBag {
        item: id,
        wire_slot: 0,
    }))
}

/// The client's destroyable test (the bag data): an item that
/// provides a bag only while that bag is empty and is not the backpack.
#[must_use]
pub fn is_destroyable(store: &InventoryStore, id: u32) -> bool {
    let Some(inv) = store.player() else {
        return true;
    };
    match inv.bags.iter().find(|b| b.item == id) {
        Some(bag) => bag.slot != Some(BagSlot(0)) && bag.items.iter().all(Option::is_none),
        None => true,
    }
}

/// GWToolbox's `InventoryOverlayWidget`: the outline colour for an item, by
/// type (`item_highlight_colors_by_type`: usable items in gold,
/// `ImColor(255, 204, 86)`). Its by-name table (Creme Brulee in white) needs
/// the item's name, which Eden does not compose.
#[must_use]
pub const fn overlay_colour(item: &Item) -> Option<[u8; 4]> {
    /// `ImColor(255, 204, 86)`.
    const USABLE_GOLD: [u8; 4] = [255, 204, 86, 255];
    if item.data.item_type == item_type::USABLE {
        Some(USABLE_GOLD)
    } else {
        None
    }
}

/// Which items Identify All takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentifyFilter {
    /// Every unidentified item (greens only with `identify_greens`).
    All,
    /// Purple ones.
    Purple,
    /// Gold ones.
    Gold,
}

impl IdentifyFilter {
    const fn takes(self, item: &Item, greens: bool) -> bool {
        match self {
            Self::All => greens || !is_green(item),
            Self::Purple => is_purple(item),
            Self::Gold => is_gold(item),
        }
    }
}

/// The carried bags GWToolbox walks: backpack to equipment pack.
const CARRIED: core::ops::RangeInclusive<u8> = 0..=4;

/// GWToolbox's give-up: an identify that has not landed in 5 s.
pub const IDENTIFY_TIMEOUT_MS: u32 = 5000;

/// What a batch job's step wants.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "ItemOrder carries the guild MOTD's fixed buffer (GameOrder::GuildSetMotd)"
)]
pub enum Step {
    /// Send this.
    Send(ItemOrder),
    /// Send these, in order (a sort phase).
    SendAll(Vec<ItemOrder>),
    /// An order is in flight.
    Wait,
    /// Nothing left, or the tool is gone: the job ends.
    Done,
    /// The last order never landed: the job ends.
    TimedOut,
}

/// Identify All: one `CtoS 108 {kit, item}` at a time, the next once the
/// last item reads identified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyAll {
    kit: u32,
    filter: IdentifyFilter,
    /// [`IdentifyFilter::All`] takes greens.
    greens: bool,
    pending: Option<(u32, u32)>,
    /// Items identified so far.
    pub identified: u32,
}

impl IdentifyAll {
    /// A job using `kit`; `greens` is `identify_greens`.
    #[must_use]
    pub const fn new(kit: u32, filter: IdentifyFilter, greens: bool) -> Self {
        Self {
            kit,
            filter,
            greens,
            pending: None,
            identified: 0,
        }
    }

    /// `GetNextUnidentifiedItem`: the first item the filter takes, bag by
    /// bag, slot by slot.
    fn next(&self, store: &InventoryStore) -> Option<u32> {
        CARRIED
            .filter_map(|slot| store.bag_items(BagSlot(slot)))
            .flat_map(|items| items.iter().flatten().copied())
            .find(|&id| {
                store
                    .item(id)
                    .is_some_and(|i| can_be_identified(i) && self.filter.takes(i, self.greens))
            })
    }

    /// One tick at `now_ms`.
    pub fn step(&mut self, store: &InventoryStore, now_ms: u32) -> Step {
        if let Some((item, since)) = self.pending {
            let landed = store.item(item).is_none_or(is_identified);
            if !landed {
                return if now_ms.wrapping_sub(since) > IDENTIFY_TIMEOUT_MS {
                    Step::TimedOut
                } else {
                    Step::Wait
                };
            }
            self.pending = None;
            self.identified = self.identified.saturating_add(1);
        }
        let Some(item) = self.next(store) else {
            return Step::Done;
        };
        let kit_ok = store
            .item(self.kit)
            .is_some_and(|k| kind(k) == Kind::IdentificationKit);
        if !kit_ok {
            return Step::Done;
        }
        self.pending = Some((item, now_ms));
        Step::Send(ItemOrder::Interact {
            tool: self.kit,
            item,
        })
    }
}
