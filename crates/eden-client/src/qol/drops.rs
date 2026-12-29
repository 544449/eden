//! GWToolbox's drop tracker (`Modules/ItemDrops.cpp`,
//! `Windows/DropTrackerWindow.cpp`): every item agent seen once per map is
//! logged with its name, type, rarity, quantity, value and map; the window
//! lists the log or groups it.
//!
//! | GWToolbox / GWCA | Eden |
//! |---|---|
//! | `ShouldTrackItem` (`ItemDrops.cpp` 364): `track_drops`, an item, not `ItemType::Bundle` | [`DropLog::observe`]'s `track`, the item record, [`item_type::BUNDLE`] |
//! | `OnAgentAdd` 382–390: once per `agent_id ^ x*1000 ^ y*1000 << 16` | once per (agent, item id) ([`DropLog::observe`]) |
//! | `OnMapLoad` 414–420: `already_seen_items.clear` | [`DropLog::map_loaded`] |
//! | `PendingDrop::PendingDrop` 800–848 | [`Drop::of`] |
//! | `GW::Items::GetRarity` (`ToolboxUtils.cpp` 571–579) | [`Rarity::of`] |
//! | `GetTotalGoldValue` 768–779 | [`DropLog::total_gold_value`] |
//! | `DropTrackerWindow.cpp` 333–355 (the group keys), 108–280 (the group rows) | [`GroupMode`], [`DropLog::groups`] |
//!
//! The item modifiers GWToolbox reads (`GetModifier`: `mod >> 16` is the
//! identifier, `arg1 = mod >> 8 & 0xff`, `arg2 = mod & 0xff`): `0x2798` the
//! requirement (`arg1` the attribute, `arg2 & 0xf` the value), `0xa7a8` the
//! damage (`arg2` min, `arg1` max), `0x24b8` the damage type (`arg1`).
//!
//! **OURS**: Eden looks at the session's item agents every frame and logs one
//! as soon as its item record is known (GWToolbox only at the agent's spawn
//! packet, and only when the item record is already there); the once-per-map
//! key is the item id, not the position hash; a log entry made before its
//! item's high detail arrives takes its name later ([`DropLog::fill_names`]).
//! Groups are ordered by GWToolbox's English names for rarity, type and weapon
//! (its `std::map<std::string>` order), by map id and by the coded name's units
//! for the map and item-name groups (GWToolbox sorts those by the decoded name,
//! which Eden only has at draw time).
//!
//! **Not ported**: the CSV file (`WriteDropToCSV`, "Save to disk"), the
//! icon column, the party counts and hard mode (CSV-only fields).
//!
//! Source: behaviour transcribed from GWToolbox++ `ItemDrops.{h,cpp}`,
//! `DropTrackerWindow.{h,cpp}`, `Utils/ToolboxUtils.cpp` and GWCA
//! `Constants.h` (`origin/dev` `090f4ef59`). `Rarity`, `DamageType` and the
//! interaction bits are GWCA's.

use std::collections::{BTreeMap, BTreeSet};

use crate::eden_text::EdenText;
use crate::inventory::Item;
use crate::inventory::naming::{self, flag};
use crate::ui_strings::WireText;

/// The item-type values the tracker names, labelled as GWCA does; the
/// client's own names are in `client_ids`.
pub mod item_type {
    /// `Salvage` (the client's "Armor").
    pub const SALVAGE: u8 = 0;
    /// `Axe`.
    pub const AXE: u8 = 2;
    /// `Bag`.
    pub const BAG: u8 = 3;
    /// `Boots`.
    pub const BOOTS: u8 = 4;
    /// `Bow`.
    pub const BOW: u8 = 5;
    /// `Bundle` (`Flag_RepairKit`): never tracked.
    pub const BUNDLE: u8 = 6;
    /// `Chestpiece`.
    pub const CHESTPIECE: u8 = 7;
    /// `Rune_Mod`.
    pub const RUNE_MOD: u8 = 8;
    /// `Usable`.
    pub const USABLE: u8 = 9;
    /// `Dye`.
    pub const DYE: u8 = 10;
    /// `Materials_Zcoins`.
    pub const MATERIALS: u8 = 11;
    /// `Offhand`.
    pub const OFFHAND: u8 = 12;
    /// `Gloves`.
    pub const GLOVES: u8 = 13;
    /// `Hammer`.
    pub const HAMMER: u8 = 15;
    /// `Headpiece`.
    pub const HEADPIECE: u8 = 16;
    /// `CC_Shards` (the client's "Miscellaneous item").
    pub const CC_SHARDS: u8 = 17;
    /// `Key`.
    pub const KEY: u8 = 18;
    /// `Leggings`.
    pub const LEGGINGS: u8 = 19;
    /// `Gold_Coin`: its value is the amount (`GetTotalGoldValue`).
    pub const GOLD_COIN: u8 = 20;
    /// `Quest_Item`.
    pub const QUEST_ITEM: u8 = 21;
    /// `Wand`.
    pub const WAND: u8 = 22;
    /// `Shield`.
    pub const SHIELD: u8 = 24;
    /// `Staff`.
    pub const STAFF: u8 = 26;
    /// `Sword`.
    pub const SWORD: u8 = 27;
    /// `Kit`.
    pub const KIT: u8 = 29;
    /// `Trophy`.
    pub const TROPHY: u8 = 30;
    /// `Scroll`.
    pub const SCROLL: u8 = 31;
    /// `Daggers`.
    pub const DAGGERS: u8 = 32;
    /// `Present`.
    pub const PRESENT: u8 = 33;
    /// `Minipet`.
    pub const MINIPET: u8 = 34;
    /// `Scythe`.
    pub const SCYTHE: u8 = 35;
    /// `Spear`.
    pub const SPEAR: u8 = 36;
    /// `Storybook`.
    pub const STORYBOOK: u8 = 43;
    /// `Costume`.
    pub const COSTUME: u8 = 44;
    /// `Costume_Headpiece`.
    pub const COSTUME_HEADPIECE: u8 = 45;
}

/// `DropTrackerWindow::Settings::icon_size`'s default (`DropTrackerWindow.h` 21).
pub const ICON_SIZE_DEFAULT: u32 = 48;
/// "Item Icon Size"'s top (`DragFloat(.., 16, 0, 64)`, `DropTrackerWindow.cpp` 486).
pub const ICON_SIZE_MAX: u32 = 64;

/// The tracker's switches: `ItemDrops::Settings::track_drops` and the
/// window's `visible`, both off (`ItemDrops.h`, `ToolboxUIElement`), and
/// the drop table's icon size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropPrefs {
    /// "Drop Tracking Enabled".
    pub tracking: bool,
    /// The Drop Tracker window is shown.
    pub window: bool,
    /// "Item Icon Size" (units; 0: no icons).
    pub icon_size: u32,
}

/// `GetItemTypeName`'s names (`ToolboxUtils.cpp` 598–671); any other type
/// is [`EdenText::DropTypeUnknown`].
const TYPE_NAMES: [(u8, EdenText); 35] = {
    use EdenText as T;
    use item_type as t;
    [
        (t::SALVAGE, T::DropTypeSalvage),
        (t::AXE, T::DropTypeAxe),
        (t::BAG, T::DropTypeBag),
        (t::BOOTS, T::DropTypeBoots),
        (t::BOW, T::DropTypeBow),
        (t::BUNDLE, T::DropTypeBundle),
        (t::CHESTPIECE, T::DropTypeChestpiece),
        (t::RUNE_MOD, T::DropTypeRune),
        (t::USABLE, T::DropTypeUsable),
        (t::DYE, T::DropTypeDye),
        (t::MATERIALS, T::DropTypeMaterials),
        (t::OFFHAND, T::DropTypeOffhand),
        (t::GLOVES, T::DropTypeGloves),
        (t::HAMMER, T::DropTypeHammer),
        (t::HEADPIECE, T::DropTypeHeadpiece),
        (t::CC_SHARDS, T::DropTypeCcShards),
        (t::KEY, T::DropTypeKey),
        (t::LEGGINGS, T::DropTypeLeggings),
        (t::GOLD_COIN, T::DropTypeGold),
        (t::QUEST_ITEM, T::DropTypeQuestItem),
        (t::WAND, T::DropTypeWand),
        (t::SHIELD, T::DropTypeShield),
        (t::STAFF, T::DropTypeStaff),
        (t::SWORD, T::DropTypeSword),
        (t::KIT, T::DropTypeKit),
        (t::TROPHY, T::DropTypeTrophy),
        (t::SCROLL, T::DropTypeScroll),
        (t::DAGGERS, T::DropTypeDaggers),
        (t::PRESENT, T::DropTypePresent),
        (t::MINIPET, T::DropTypeMinipet),
        (t::SCYTHE, T::DropTypeScythe),
        (t::SPEAR, T::DropTypeSpear),
        (t::STORYBOOK, T::DropTypeStorybook),
        (t::COSTUME, T::DropTypeCostume),
        (t::COSTUME_HEADPIECE, T::DropTypeCostumeHeadpiece),
    ]
};

/// `GetItemTypeName(type)`.
#[must_use]
pub fn type_name(item_type: u8) -> EdenText {
    TYPE_NAMES
        .iter()
        .find(|(t, _)| *t == item_type)
        .map_or(EdenText::DropTypeUnknown, |&(_, name)| name)
}

/// `IsWeapon` (`DropTrackerWindow.cpp` 24–42).
#[must_use]
pub const fn is_weapon(ty: u8) -> bool {
    use item_type as t;
    matches!(
        ty,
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

/// GWCA `DamageType`'s `DarkDupe`, named as `Dark`.
const DAMAGE_DARK_DUPE: u8 = 13;

/// `GetDamageTypeName` (`ToolboxUtils.cpp` 773–808) over GWCA
/// `DamageType` (`Blunt` 0 … `Generic` 12, `DarkDupe` 13).
#[must_use]
pub fn damage_type_name(damage_type: u8) -> EdenText {
    use EdenText as T;
    const NAMES: [EdenText; 13] = [
        T::DropDamageBlunt,
        T::DropDamagePiercing,
        T::DropDamageSlashing,
        T::DropDamageCold,
        T::DropDamageLightning,
        T::DropDamageFire,
        T::DropDamageChaos,
        T::DropDamageDark,
        T::DropDamageHoly,
        T::DropDamageNature,
        T::DropDamageSacrifice,
        T::DropDamageEarth,
        T::DropDamageGeneric,
    ];
    let index = if damage_type == DAMAGE_DARK_DUPE {
        7
    } else {
        usize::from(damage_type)
    };
    NAMES.get(index).copied().unwrap_or(T::DropTypeUnknown)
}

/// The item flag bits (GWCA `Item::interaction`) `GetRarity` reads.
mod rarity_flag {
    /// Green.
    pub(super) const GREEN: u32 = 0x10;
    /// Purple.
    pub(super) const PURPLE: u32 = 0x40_0000;
    /// Gold.
    pub(super) const GOLD: u32 = 0x2_0000;
}

/// GWCA `GW::Constants::Rarity`, as `GetRarity` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rarity {
    /// No bit, no enhanced colour.
    White,
    /// The single name in `<c=@ItemEnhance>`.
    Blue,
    /// `0x40_0000`.
    Purple,
    /// `0x2_0000`.
    Gold,
    /// `0x10`.
    Green,
    /// No item.
    Unknown,
}

impl Rarity {
    /// `GW::Items::GetRarity` (`ToolboxUtils.cpp` 571–579): green, purple,
    /// gold by the flag bits in that order, then blue when the single
    /// name's first unit is `0xA3F` (`<c=@ItemEnhance>`: the colour
    /// the client's coded item name wraps it in, `naming::enhanced`), else white.
    #[must_use]
    pub fn of(item: &Item) -> Self {
        let flags = item.data.flags;
        if flags & rarity_flag::GREEN != 0 {
            Self::Green
        } else if flags & rarity_flag::PURPLE != 0 {
            Self::Purple
        } else if flags & rarity_flag::GOLD != 0 {
            Self::Gold
        } else if item
            .high
            .as_ref()
            .is_some_and(|h| naming::enhanced(item.data.item_type, flags, &h.codes))
        {
            Self::Blue
        } else {
            Self::White
        }
    }

    /// `GetRarityName` (`ToolboxUtils.cpp` 810–826).
    #[must_use]
    pub const fn name(self) -> EdenText {
        match self {
            Self::White => EdenText::DropRarityWhite,
            Self::Blue => EdenText::DropRarityBlue,
            Self::Purple => EdenText::DropRarityPurple,
            Self::Gold => EdenText::DropRarityGold,
            Self::Green => EdenText::DropRarityGreen,
            Self::Unknown => EdenText::DropTypeUnknown,
        }
    }

    /// `GetRarityColor` (`ToolboxUtils.cpp` 581–596): GWCA's chat colours
    /// `ColorItemCommon` `0xFFFFFFFF`, `ColorItemEnhance` `0xFFA0F5F8`,
    /// `ColorItemUncommon` `0xFFB38AEC`, `ColorItemRare` `0xFFFFD24F`,
    /// `ColorItemUnique` `0xFF00FF00`, `ColorItemDull` `0xFFA0A0A0`
    /// (RGBA here).
    #[must_use]
    pub const fn colour(self) -> [u8; 4] {
        match self {
            Self::White => [0xff, 0xff, 0xff, 0xff],
            Self::Blue => [0xa0, 0xf5, 0xf8, 0xff],
            Self::Purple => [0xb3, 0x8a, 0xec, 0xff],
            Self::Gold => [0xff, 0xd2, 0x4f, 0xff],
            Self::Green => [0x00, 0xff, 0x00, 0xff],
            Self::Unknown => [0xa0, 0xa0, 0xa0, 0xff],
        }
    }
}

/// `GetModifier`'s identifier (`mod >> 16`).
const MOD_IDENTIFIER_SHIFT: u32 = 16;
/// `ItemModifier::arg1` (`mod >> 8 & 0xff`).
const MOD_ARG1_SHIFT: u32 = 8;
/// A byte.
const BYTE: u32 = 0xff;
/// The requirement (`0x2798`).
const MOD_REQUIREMENT: u32 = 0x2798;
/// The damage range (`0xa7a8`).
const MOD_DAMAGE: u32 = 0xa7a8;
/// The damage type (`0x24b8`).
const MOD_DAMAGE_TYPE: u32 = 0x24b8;
/// `requirement_value`'s four bits (`arg2 & 0xf`).
const REQUIREMENT_MASK: u32 = 0xf;
/// `quantity = item->quantity & 0xff`.
const QUANTITY_MASK: u16 = 0xff;

/// `item->GetModifier(identifier)`'s `(arg1, arg2)`: the first code with
/// that identifier.
fn modifier(codes: &[u32], identifier: u32) -> Option<(u8, u8)> {
    let code = *codes
        .iter()
        .find(|&&c| c >> MOD_IDENTIFIER_SHIFT == identifier)?;
    let byte = |v: u32| u8::try_from(v & BYTE).unwrap_or(0);
    Some((byte(code >> MOD_ARG1_SHIFT), byte(code)))
}

/// One logged drop (`ItemDrops::PendingDrop`). The name is the item's
/// coded name, sealed (a customised item's names a character).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drop {
    /// The item id (to name it once its detail arrives).
    pub item: u32,
    /// The local time of day logged, `(h, m, s)` (`localtime_s` of
    /// `system_time`).
    pub at: (u64, u64, u64),
    /// `GW::Map::GetMapID`; `None` before the session names one.
    pub map: Option<u32>,
    /// The single name in its colour (`single_item_name`, else
    /// `name_enc`): the client's coded item name `(item, COLOUR, 1)`.
    pub name: Option<WireText>,
    /// `type`.
    pub item_type: u8,
    /// `rarity`.
    pub rarity: Rarity,
    /// `quantity`.
    pub quantity: u8,
    /// `value`.
    pub value: u32,
    /// `(min_damage, max_damage)`.
    pub damage: Option<(u8, u8)>,
    /// `damage_type`.
    pub damage_type: Option<u8>,
    /// `(requirement_attribute, requirement_value)`.
    pub requirement: Option<(u8, u8)>,
    /// `GetIcon`'s inputs (`model_file_id`, its dye); `None` without a
    /// model file (`ItemDrops.cpp` 989-995).
    pub icon: Option<DropIcon>,
}

/// A drop's icon: its model file and the inputs its dye is read from (the
/// item's flags, colour word and material, as an inventory slot's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropIcon {
    /// `model_file_id`.
    pub file_id: u32,
    /// The item's flags.
    pub flags: u32,
    /// Its dye colour word.
    pub color: u16,
    /// Its material.
    pub material: u8,
}

/// The name a log entry shows: one, in its rarity colour.
fn drop_name(item: &Item) -> Option<WireText> {
    naming::coded_name(item, flag::COLOUR, 1)
}

impl Drop {
    /// `PendingDrop::PendingDrop(item)` (`ItemDrops.cpp` 800–848), logged
    /// at local time `at` on `map`.
    #[must_use]
    pub fn of(item_id: u32, item: &Item, map: Option<u32>, at: (u64, u64, u64)) -> Self {
        let codes = item.high.as_ref().map_or(&[][..], |h| h.codes.as_slice());
        Self {
            item: item_id,
            at,
            map,
            name: drop_name(item),
            item_type: item.data.item_type,
            rarity: Rarity::of(item),
            quantity: u8::try_from(item.quantity & QUANTITY_MASK).unwrap_or(0),
            value: item.data.value,
            damage: modifier(codes, MOD_DAMAGE).map(|(max, min)| (min, max)),
            damage_type: modifier(codes, MOD_DAMAGE_TYPE).map(|(t, _)| t),
            requirement: modifier(codes, MOD_REQUIREMENT).map(|(attribute, v)| {
                (
                    attribute,
                    u8::try_from(u32::from(v) & REQUIREMENT_MASK).unwrap_or(0),
                )
            }),
            icon: (item.data.file_id != 0).then_some(DropIcon {
                file_id: item.data.file_id,
                flags: item.data.flags,
                color: item.data.color,
                material: item.data.material,
            }),
        }
    }

    /// `GetWeaponCategory`'s key: `None` for "Non-Weapon", else the type
    /// and the damage type when it has one.
    #[must_use]
    pub fn weapon(&self) -> Option<(u8, Option<u8>)> {
        is_weapon(self.item_type).then_some((self.item_type, self.damage_type))
    }
}

/// The window's `Group By` modes (`GroupMode`), in its combo's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GroupMode {
    /// The table of every drop.
    #[default]
    None,
    /// By item name.
    ItemName,
    /// By map.
    Map,
    /// By rarity.
    Rarity,
    /// By type.
    Type,
    /// By weapon type and damage type.
    Weapon,
}

impl GroupMode {
    /// Every mode, in the combo's order (`group_mode_names`).
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::ItemName,
        Self::Map,
        Self::Rarity,
        Self::Type,
        Self::Weapon,
    ];

    /// The next mode, wrapping (**OURS**: Eden's button steps through the
    /// combo's entries).
    #[must_use]
    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|&m| m == self).unwrap_or(0);
        Self::ALL
            .get(at.wrapping_add(1))
            .copied()
            .unwrap_or(Self::None)
    }

    /// `group_mode_names[mode]`.
    #[must_use]
    pub const fn name(self) -> EdenText {
        match self {
            Self::None => EdenText::DropGroupNone,
            Self::ItemName => EdenText::DropGroupItemName,
            Self::Map => EdenText::DropGroupMap,
            Self::Rarity => EdenText::DropGroupRarity,
            Self::Type => EdenText::DropGroupType,
            Self::Weapon => EdenText::DropGroupWeapon,
        }
    }
}

/// A group's key, in GWToolbox's terms.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupKey {
    /// The item name's units (`None`: not named yet, "(Unknown)").
    Name(Option<Vec<u16>>),
    /// The map.
    Map(Option<u32>),
    /// The rarity (ordered by its English name).
    Rarity(String, Rarity),
    /// The type (ordered by its English name).
    Type(String, u8),
    /// `GetWeaponCategory`: "Non-Weapon" or the type with its damage type
    /// (ordered by the English text).
    Weapon(String, Option<(u8, Option<u8>)>),
}

/// One group row (`DrawDefaultGroupTable`, `DrawWeaponsTable`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The key.
    pub key: GroupKey,
    /// Its drops' indices in the log, in log order.
    pub drops: Vec<usize>,
    /// `items.size`.
    pub count: u32,
    /// `total_qty`.
    pub total_quantity: u32,
    /// The weapon table's `(min_damage_overall, max_damage_overall)`, when
    /// any drop has damage (`min > 0`, `max > 0`).
    pub damage: Option<(u8, u8)>,
    /// The weapon table's `requirements`: every drop's, in order.
    pub requirements: Vec<(u8, u8)>,
    /// `total_value / items.size`.
    pub average_value: u32,
}

/// The English text a key is ordered by (GWToolbox's names are English).
fn english(text: EdenText) -> String {
    crate::eden_text::resolve(text, None, crate::ui_strings::Language::ENGLISH)
}

/// Eden's bound on the drops the log keeps (a long farming session's worth).
pub const MAX_DROPS: usize = 10_000;

/// The log: GWToolbox's `drop_history` and `already_seen_items`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DropLog {
    drops: Vec<Drop>,
    seen: BTreeSet<(u32, u32)>,
}

impl DropLog {
    /// `OnAgentAdd` for item agent `agent` holding `item_id` (its record
    /// `item`, if the store knows it): logged once per map while `track`
    /// is on and it is not a bundle. `true` when logged now.
    pub fn observe(
        &mut self,
        track: bool,
        agent: u32,
        item_id: u32,
        item: Option<&Item>,
        map: Option<u32>,
        at: (u64, u64, u64),
    ) -> bool {
        let Some(item) = item else {
            return false;
        };
        if !track || item.data.item_type == item_type::BUNDLE {
            return false;
        }
        if !self.seen.insert((agent, item_id)) {
            return false;
        }
        // A full log drops its oldest entry (OURS: GWToolbox's grows for the
        // session, and every frame scans its unnamed drops).
        if self.drops.len() >= MAX_DROPS {
            self.drops.remove(0);
        }
        self.drops.push(Drop::of(item_id, item, map, at));
        true
    }

    /// Names the logged drops still unnamed whose item `lookup` now knows
    /// at high detail (Eden's: see the module docs). `true` when one was.
    pub fn fill_names<'a>(&mut self, lookup: impl Fn(u32) -> Option<&'a Item>) -> bool {
        let mut named = false;
        for d in self.drops.iter_mut().filter(|d| d.name.is_none()) {
            if let Some(name) = lookup(d.item).and_then(drop_name) {
                d.name = Some(name);
                named = true;
            }
        }
        named
    }

    /// `OnMapLoad`: every agent may be logged again.
    pub fn map_loaded(&mut self) {
        self.seen.clear();
    }

    /// `ClearDropHistory`.
    pub fn clear(&mut self) {
        self.drops.clear();
    }

    /// `GetDropHistory`, in log order.
    #[must_use]
    pub fn drops(&self) -> &[Drop] {
        &self.drops
    }

    /// `GetTotalGoldValue`: a coin's value, any other drop's value times
    /// its quantity.
    #[must_use]
    pub fn total_gold_value(&self) -> u64 {
        self.drops
            .iter()
            .map(|d| {
                let value = u64::from(d.value);
                if d.item_type == item_type::GOLD_COIN {
                    value
                } else {
                    value.saturating_mul(u64::from(d.quantity))
                }
            })
            .fold(0, u64::saturating_add)
    }

    /// The groups for `mode` (`Draw`'s `grouped` map), in key order; none
    /// for [`GroupMode::None`].
    #[must_use]
    pub fn groups(&self, mode: GroupMode) -> Vec<Group> {
        let mut by: BTreeMap<GroupKey, Vec<usize>> = BTreeMap::new();
        for (i, d) in self.drops.iter().enumerate() {
            let key = match mode {
                GroupMode::None => return Vec::new(),
                GroupMode::ItemName => GroupKey::Name(d.name.as_ref().map(|n| n.units().to_vec())),
                GroupMode::Map => GroupKey::Map(d.map),
                GroupMode::Rarity => GroupKey::Rarity(english(d.rarity.name()), d.rarity),
                GroupMode::Type => GroupKey::Type(english(type_name(d.item_type)), d.item_type),
                GroupMode::Weapon => {
                    let weapon = d.weapon();
                    let text = match weapon {
                        None => english(EdenText::DropNonWeapon),
                        Some((t, None)) => english(type_name(t)),
                        Some((t, Some(damage))) => format!(
                            "{} ({})",
                            english(type_name(t)),
                            english(damage_type_name(damage))
                        ),
                    };
                    GroupKey::Weapon(text, weapon)
                }
            };
            by.entry(key).or_default().push(i);
        }
        by.into_iter()
            .map(|(key, drops)| self.group(key, drops))
            .collect()
    }

    /// One group's sums (`DrawDefaultGroupTable` 118–121, `DrawWeaponsTable`
    /// 186–204, 236).
    fn group(&self, key: GroupKey, drops: Vec<usize>) -> Group {
        let items: Vec<&Drop> = drops.iter().filter_map(|&i| self.drops.get(i)).collect();
        let count = u32::try_from(items.len()).unwrap_or(u32::MAX);
        let total_quantity = items
            .iter()
            .map(|d| u32::from(d.quantity))
            .fold(0, u32::saturating_add);
        let total_value = items.iter().map(|d| d.value).fold(0, u32::saturating_add);
        let mut min = u8::MAX;
        let mut max = 0;
        for (lo, hi) in items.iter().filter_map(|d| d.damage) {
            if lo > 0 && lo < min {
                min = lo;
            }
            max = max.max(hi);
        }
        Group {
            key,
            count,
            total_quantity,
            damage: (min != u8::MAX && max > 0).then_some((min, max)),
            requirements: items.iter().filter_map(|d| d.requirement).collect(),
            average_value: total_value.checked_div(count).unwrap_or(0),
            drops,
        }
    }
}

#[cfg(test)]
mod tests;
