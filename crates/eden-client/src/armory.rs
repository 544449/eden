//! The Armory (a GWToolbox++ tool): preview any armour, costume or weapon, with
//! any dyes, on the controlled character, locally. Nothing here builds or sends
//! a packet.
//!
//! This module is the data — the named enums, the piece catalog and the
//! client's costume tables — and the preview ([`Preview`]): a per-slot
//! override over the real equipment that the dresser draws
//! (`agent_model::dress`), with GWToolbox's clearing rules.
//!
//! - **Labelled pieces** ([`Catalog::labelled`]): GWToolbox's hand-collected
//!   lists, carried as `armory/pieces.tsv` (its header has the columns) — the
//!   only source of names, of the Core campaign, of each piece's dye material
//!   and of the weapons.
//! - **Derived pieces** ([`Catalog::with_derived`]): every worn-armour
//!   composite item in the archive file 13290 (`CompositeData`) that the
//!   labels do not name. Its flags word carries the composite type (= slot,
//!   [`kind_of_composite_type`]) and the profession; its race list is its
//!   campaign ([`campaign_of_race`]).
//! - **Costume tables** ([`CostumeSets`]): the client's costume override, over
//!   the committed tables ([`costume_tables`]).
//!
//! Source: the slot / item-type mapping, the dye palette and the label table are transcribed from
//! GWToolbox++ `ArmoryWindow.cpp` / `ArmoryWindow_Constants.h`. GWCA names are labels only.

mod catalog;
mod command;
mod costume;
pub mod costume_tables;
mod preview;
pub mod reverse_dye;
pub mod style;

#[cfg(test)]
mod tests;

pub use catalog::{
    Catalog, CatalogError, campaign_of_race, composite_type_of_flags, kind_of_composite_type,
    profession_of_flags,
};
pub use command::{
    ARMORY_COMMAND, ArmoryAction, ArmoryCommand, ArmoryCommandError, SYNTAX, parse as parse_command,
};
pub use costume::CostumeSets;
#[cfg(test)]
pub(crate) use costume::fixture as costume_fixture;
pub use preview::{Preview, Slots, piece_data, preview_worn};

use crate::eden_text::EdenText;
use crate::inventory::tools::item_type;
use crate::ui_strings::StringKey;

/// Professions 1..=10's TSV names (`armory/pieces.tsv`); index + 1 is
/// the profession, `none` is 0.
pub const PROFESSION_NAMES: [&str; 10] = [
    "warrior",
    "ranger",
    "monk",
    "necromancer",
    "mesmer",
    "elementalist",
    "assassin",
    "ritualist",
    "paragon",
    "dervish",
];

/// The highest profession id with armour (Dervish).
pub const MAX_PROFESSION: u8 = 10;

/// `ItemData.flags` GWToolbox gives every armour piece and costume
/// (`Armor::interaction`'s default): dye mode, composite, and `0x2`.
pub const ARMOR_FLAGS: u32 = 0x2000_0006;

/// Item type 44, a costume body (slot 7).
pub const ITEM_TYPE_COSTUME: u8 = 44;
/// Item type 45, a costume headpiece (slot 8).
pub const ITEM_TYPE_COSTUME_HEAD: u8 = 45;

/// The character's item equip slots: the equipment record's item
/// index, the composite's slot (GWToolbox `ItemSlot`). **Not** the slot of
/// `110 EquipInitPlayer` / `111 EquipUpdate`, which is the character equip
/// slot ([`Self::from_char_slot`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EquipSlot {
    /// 0: the weapon.
    RightHand,
    /// 1: the off-hand or shield.
    LeftHand,
    /// 2.
    Chest,
    /// 3.
    Legs,
    /// 4.
    Head,
    /// 5.
    Boots,
    /// 6.
    Gloves,
    /// 7: a costume body (overrides the four body slots, [`CostumeSets`]).
    CostumeBody,
    /// 8: a costume headpiece (a festival hat overrides the head).
    CostumeHead,
}

/// The number of equip slots.
pub const EQUIP_SLOTS: usize = 9;

impl EquipSlot {
    /// Every slot, in index order.
    pub const ALL: [Self; EQUIP_SLOTS] = [
        Self::RightHand,
        Self::LeftHand,
        Self::Chest,
        Self::Legs,
        Self::Head,
        Self::Boots,
        Self::Gloves,
        Self::CostumeBody,
        Self::CostumeHead,
    ];

    /// The four body slots a costume body covers.
    pub const BODY: [Self; 4] = [Self::Chest, Self::Legs, Self::Boots, Self::Gloves];

    /// The slot's index.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The slot at `index`.
    #[must_use]
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// Each character equip slot's item slot, in character equip-slot order. As
    /// the client orders them: 3 boots, 4 legs, 5 gloves, 6 head; the rest keep
    /// their number.
    pub const BY_CHAR_SLOT: [Self; EQUIP_SLOTS] = [
        Self::RightHand,
        Self::LeftHand,
        Self::Chest,
        Self::Boots,
        Self::Legs,
        Self::Gloves,
        Self::Head,
        Self::CostumeBody,
        Self::CostumeHead,
    ];

    /// The slot of character equip slot `slot` (`110`'s array index, `111`'s
    /// slot), [`Self::BY_CHAR_SLOT`].
    #[must_use]
    pub fn from_char_slot(slot: usize) -> Option<Self> {
        Self::BY_CHAR_SLOT.get(slot).copied()
    }

    /// The `/armory` name that empties this slot (GWToolbox
    /// `unequipped_armors` / `empty_slot_names`).
    #[must_use]
    pub const fn empty_label(self) -> &'static str {
        match self {
            Self::RightHand => "NoRightHand",
            Self::LeftHand => "NoLeftHand",
            Self::Chest => "NoChest",
            Self::Legs => "NoLegs",
            Self::Head => "NoHead",
            Self::Boots => "NoBoots",
            Self::Gloves => "NoGloves",
            Self::CostumeBody => "NoCostume",
            Self::CostumeHead => "NoCostumeHead",
        }
    }
}

/// What a piece is: its item type, its slot and its window section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PieceKind {
    /// Headpiece.
    Head,
    /// Chest piece.
    Chest,
    /// Gloves.
    Gloves,
    /// Leggings.
    Legs,
    /// Boots.
    Boots,
    /// A costume body.
    Costume,
    /// A costume headpiece (festival hat).
    CostumeHead,
    /// Axe.
    Axe,
    /// Bow.
    Bow,
    /// Daggers.
    Daggers,
    /// Hammer.
    Hammer,
    /// Off-hand focus.
    Offhand,
    /// Scythe.
    Scythe,
    /// Shield.
    Shield,
    /// Spear.
    Spear,
    /// Staff.
    Staff,
    /// Sword.
    Sword,
    /// Wand.
    Wand,
}

impl PieceKind {
    /// Every kind, armour first, then GWToolbox's weapon order
    /// (`weapon_order`: Axes … Shields).
    pub const ALL: [Self; 18] = [
        Self::Head,
        Self::Chest,
        Self::Gloves,
        Self::Legs,
        Self::Boots,
        Self::CostumeHead,
        Self::Costume,
        Self::Axe,
        Self::Bow,
        Self::Daggers,
        Self::Hammer,
        Self::Scythe,
        Self::Spear,
        Self::Staff,
        Self::Sword,
        Self::Wand,
        Self::Offhand,
        Self::Shield,
    ];

    /// The kind's name in `armory/pieces.tsv`.
    #[must_use]
    pub const fn tsv_name(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Chest => "chest",
            Self::Gloves => "gloves",
            Self::Legs => "legs",
            Self::Boots => "boots",
            Self::Costume => "costume",
            Self::CostumeHead => "costume_head",
            Self::Axe => "axe",
            Self::Bow => "bow",
            Self::Daggers => "daggers",
            Self::Hammer => "hammer",
            Self::Offhand => "offhand",
            Self::Scythe => "scythe",
            Self::Shield => "shield",
            Self::Spear => "spear",
            Self::Staff => "staff",
            Self::Sword => "sword",
            Self::Wand => "wand",
        }
    }

    /// The kind named `name` in the TSV.
    #[must_use]
    pub fn from_tsv_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.tsv_name() == name)
    }

    /// The item-type byte.
    #[must_use]
    pub const fn item_type(self) -> u8 {
        match self {
            Self::Head => item_type::HEADPIECE,
            Self::Chest => item_type::CHESTPIECE,
            Self::Gloves => item_type::GLOVES,
            Self::Legs => item_type::LEGGINGS,
            Self::Boots => item_type::BOOTS,
            Self::Costume => ITEM_TYPE_COSTUME,
            Self::CostumeHead => ITEM_TYPE_COSTUME_HEAD,
            Self::Axe => item_type::AXE,
            Self::Bow => item_type::BOW,
            Self::Daggers => item_type::DAGGERS,
            Self::Hammer => item_type::HAMMER,
            Self::Offhand => item_type::OFFHAND,
            Self::Scythe => item_type::SCYTHE,
            Self::Shield => item_type::SHIELD,
            Self::Spear => item_type::SPEAR,
            Self::Staff => item_type::STAFF,
            Self::Sword => item_type::SWORD,
            Self::Wand => item_type::WAND,
        }
    }

    /// The kind of an item-type byte, if the Armory handles it.
    #[must_use]
    pub fn from_item_type(item_type: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.item_type() == item_type)
    }

    /// The slot it is worn in (GWToolbox `GetSlotFromItemType`): off-hand
    /// and shield the left hand, every other weapon the right.
    #[must_use]
    pub const fn slot(self) -> EquipSlot {
        match self {
            Self::Head => EquipSlot::Head,
            Self::Chest => EquipSlot::Chest,
            Self::Gloves => EquipSlot::Gloves,
            Self::Legs => EquipSlot::Legs,
            Self::Boots => EquipSlot::Boots,
            Self::Costume => EquipSlot::CostumeBody,
            Self::CostumeHead => EquipSlot::CostumeHead,
            Self::Offhand | Self::Shield => EquipSlot::LeftHand,
            Self::Axe
            | Self::Bow
            | Self::Daggers
            | Self::Hammer
            | Self::Scythe
            | Self::Spear
            | Self::Staff
            | Self::Sword
            | Self::Wand => EquipSlot::RightHand,
        }
    }

    /// A weapon or off-hand (GWToolbox `IsWeapon`).
    #[must_use]
    pub const fn is_weapon(self) -> bool {
        matches!(self.slot(), EquipSlot::RightHand | EquipSlot::LeftHand)
    }

    /// Held in both hands (GWToolbox `IsBothHands`): wearing one empties
    /// the off-hand.
    #[must_use]
    pub const fn is_two_handed(self) -> bool {
        matches!(self, Self::Staff | Self::Bow | Self::Scythe | Self::Hammer)
    }

    /// The window's section caption: GWToolbox's slot name for armour
    /// (`GetSlotName`) and plural for weapons (`GetWeaponTypeName`), as the
    /// client's string where it has the same word ([`caption_text`]), else
    /// Eden's.
    #[must_use]
    pub const fn caption(self) -> Caption {
        use EdenText as E;
        const fn eden(caption: EdenText, counted: EdenText) -> Caption {
            Caption::Eden { caption, counted }
        }
        match self {
            Self::Head => Caption::Client(caption_text::HEAD),
            Self::Chest => Caption::Client(caption_text::CHEST),
            Self::Legs => Caption::Client(caption_text::LEGS),
            Self::Boots => Caption::Client(caption_text::BOOTS),
            Self::Gloves => Caption::Client(caption_text::GLOVES),
            Self::Daggers => Caption::Client(caption_text::DAGGERS),
            Self::Offhand => Caption::Client(caption_text::OFF_HAND),
            Self::Costume => eden(E::ArmoryCostume, E::ArmoryCostumeCount),
            Self::CostumeHead => eden(E::ArmoryCostumeHead, E::ArmoryCostumeHeadCount),
            Self::Axe => eden(E::ArmoryAxes, E::ArmoryAxesCount),
            Self::Bow => eden(E::ArmoryBows, E::ArmoryBowsCount),
            Self::Hammer => eden(E::ArmoryHammers, E::ArmoryHammersCount),
            Self::Scythe => eden(E::ArmoryScythes, E::ArmoryScythesCount),
            Self::Shield => eden(E::ArmoryShields, E::ArmoryShieldsCount),
            Self::Spear => eden(E::ArmorySpears, E::ArmorySpearsCount),
            Self::Staff => eden(E::ArmoryStaves, E::ArmoryStavesCount),
            Self::Sword => eden(E::ArmorySwords, E::ArmorySwordsCount),
            Self::Wand => eden(E::ArmoryWands, E::ArmoryWandsCount),
        }
    }
}

/// The client strings the Armory's captions take: the same word as
/// GWToolbox's in the retail table (every language).
pub mod caption_text {
    /// "Head": the item colour group's label (Armour colours).
    pub const HEAD: u32 = 0x181;
    /// "Chest", the same group.
    pub const CHEST: u32 = 0x182;
    /// "Legs", the same group.
    pub const LEGS: u32 = 0x183;
    /// "Boots": the client's item-type name.
    pub const BOOTS: u32 = 0x91a7;
    /// "Gloves": the client's item-type name.
    pub const GLOVES: u32 = 0x91af;
    /// "Daggers".
    pub const DAGGERS: u32 = 0x7a08;
    /// "Off-Hand": the `PvP` item window's category, beside `0xc54b` "Martial
    /// Weapons" and `0xc54c` "Spellcaster Weapons" (GWToolbox writes
    /// "Off-hand").
    pub const OFF_HAND: u32 = 0xc54d;
    /// The chapter's base name, by `EChapter`: "Core Set" (GWToolbox's "Core"), Prophecies,
    /// Factions, Nightfall, Eye of the North, Bonus Mission Pack.
    pub const CHAPTERS: [u32; 6] = [0xa374, 0xa375, 0xa376, 0xa377, 0xe228, 0x11b81];
    /// `"%str1%: %str2%"`: the profession line, "Profession: Warrior".
    pub const LABEL_VALUE: u32 = 0x98a;
    /// "Profession" (the profession state's title).
    pub const PROFESSION: u32 = 0x15d;
    /// "(none)": profession 0's name (`crate::profession_string_id`).
    pub const NO_PROFESSION: u32 = 0x7f8;
}

/// A section's caption: a client string, or Eden's with its counted form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caption {
    /// A client string id.
    Client(u32),
    /// Eden's caption and its tree header, `"Kind (%num1%)"`.
    Eden {
        /// The caption.
        caption: EdenText,
        /// The header.
        counted: EdenText,
    },
}

/// Nothing: client string 0 is absent from every table, so it draws nothing
/// (`eden_ui::game::strings`).
impl Default for Caption {
    fn default() -> Self {
        Self::Client(0)
    }
}

impl Caption {
    /// The caption.
    #[must_use]
    pub const fn key(self) -> StringKey {
        match self {
            Self::Client(id) => StringKey::Id(id),
            Self::Eden { caption, .. } => StringKey::Eden {
                text: caption,
                num: None,
            },
        }
    }

    /// The section's tree header with `count` pieces, "Kind (n)": a client
    /// caption in the guild window's category header (the encoding `(0x839c, 10
    /// caption, 1 count)`, [`crate::guild_window::HEADER_COUNT`]), an Eden
    /// one in its counted row.
    #[must_use]
    pub fn counted(self, count: u32) -> StringKey {
        match self {
            Self::Client(id) => {
                StringKey::nested_numbered(crate::guild_window::HEADER_COUNT, &[id], count)
                    .unwrap_or(StringKey::Id(id))
            }
            Self::Eden { counted, .. } => StringKey::Eden {
                text: counted,
                num: Some(count),
            },
        }
    }
}

/// A piece's campaign (GWCA `Constants::Campaign`; the filter's choices).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Campaign {
    /// Core.
    Core,
    /// Prophecies.
    Prophecies,
    /// Factions.
    Factions,
    /// Nightfall.
    Nightfall,
    /// Eye of the North.
    EyeOfTheNorth,
    /// GWToolbox's "no campaign" for costumes and weapons: shown only under
    /// "All".
    BonusMissionPack,
}

impl Campaign {
    /// Every campaign.
    pub const ALL: [Self; 6] = [
        Self::Core,
        Self::Prophecies,
        Self::Factions,
        Self::Nightfall,
        Self::EyeOfTheNorth,
        Self::BonusMissionPack,
    ];

    /// The name in `armory/pieces.tsv`.
    #[must_use]
    pub const fn tsv_name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Prophecies => "prophecies",
            Self::Factions => "factions",
            Self::Nightfall => "nightfall",
            Self::EyeOfTheNorth => "eotn",
            Self::BonusMissionPack => "bonus",
        }
    }

    /// The campaign named `name` in the TSV.
    #[must_use]
    pub fn from_tsv_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.tsv_name() == name)
    }

    /// The filter's caption (GWToolbox `armor_filter_array_getter`): the
    /// client's chapter name ([`caption_text::CHAPTERS`]).
    #[must_use]
    pub const fn caption(self) -> u32 {
        let [core, prophecies, factions, nightfall, eotn, bonus] = caption_text::CHAPTERS;
        match self {
            Self::Core => core,
            Self::Prophecies => prophecies,
            Self::Factions => factions,
            Self::Nightfall => nightfall,
            Self::EyeOfTheNorth => eotn,
            Self::BonusMissionPack => bonus,
        }
    }
}

/// The dye colour id (GWCA `DyeColor`; `0` the client's "Identity", no
/// dye; `1` its "Mixed", unused here; `client_ids`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum DyeColor {
    /// No dye.
    #[default]
    None = 0,
    /// Blue.
    Blue = 2,
    /// Green.
    Green = 3,
    /// Purple.
    Purple = 4,
    /// Red.
    Red = 5,
    /// Yellow.
    Yellow = 6,
    /// Brown.
    Brown = 7,
    /// Orange.
    Orange = 8,
    /// Silver.
    Silver = 9,
    /// Black.
    Black = 10,
    /// Gray.
    Gray = 11,
    /// White.
    White = 12,
    /// Pink.
    Pink = 13,
}

impl DyeColor {
    /// The twelve dyes, GWToolbox's palette order.
    pub const DYES: [Self; 12] = [
        Self::Blue,
        Self::Green,
        Self::Purple,
        Self::Red,
        Self::Yellow,
        Self::Brown,
        Self::Orange,
        Self::Silver,
        Self::Black,
        Self::Gray,
        Self::White,
        Self::Pink,
    ];

    /// The dye colour id.
    #[must_use]
    pub const fn value(self) -> u8 {
        self as u8
    }

    /// The dye with colour id `value`; `None` past Pink and for the
    /// unused 1 (GWToolbox `DyeColorFromInt` maps those to none; `/armory`
    /// refuses them).
    #[must_use]
    pub fn from_value(value: u8) -> Option<Self> {
        if value == Self::None.value() {
            return Some(Self::None);
        }
        Self::DYES.into_iter().find(|d| d.value() == value)
    }

    /// GWToolbox's swatch (`palette[]`), sRGB bytes; `None` has none.
    #[must_use]
    pub const fn swatch(self) -> Option<[u8; 3]> {
        Some(match self {
            Self::None => return None,
            Self::Blue => [0, 0, 255],
            Self::Green => [0, 191, 0],
            Self::Purple => [128, 0, 128],
            Self::Red => [255, 0, 0],
            Self::Yellow => [255, 255, 0],
            Self::Brown => [128, 64, 0],
            Self::Orange => [255, 166, 0],
            Self::Silver => [191, 191, 191],
            Self::Black => [0, 0, 0],
            Self::Gray => [128, 128, 128],
            Self::White => [255, 255, 255],
            Self::Pink => [242, 128, 242],
        })
    }
}

/// Bits per dye in the colour word.
const DYE_BITS: u32 = 4;

/// The colour word of four dyes, `dye1` in the low nibble (GWToolbox
/// `CreateColor`, the item data's word `dress` hands on). Four `None` pack as
/// Gray alone, as GWToolbox does.
#[must_use]
pub fn dye_word(dyes: [DyeColor; 4]) -> u16 {
    let dyes = if dyes.iter().all(|&d| d == DyeColor::None) {
        [
            DyeColor::Gray,
            DyeColor::None,
            DyeColor::None,
            DyeColor::None,
        ]
    } else {
        dyes
    };
    dyes.iter()
        .zip((0..).step_by(DYE_BITS as usize))
        .fold(0u16, |word, (d, shift)| {
            word | u16::from(d.value()).checked_shl(shift).unwrap_or(0)
        })
}

/// The colour word a piece of `kind` is shown with in `dyes`: a held item with
/// no dye picked is undyed (word 0), as one that drops is; armour takes
/// [`dye_word`]'s Gray.
#[must_use]
pub fn piece_color(kind: PieceKind, dyes: [DyeColor; 4]) -> u16 {
    if kind.is_weapon() && dyes == [DyeColor::None; 4] {
        0
    } else {
        dye_word(dyes)
    }
}

/// The four dyes of a colour word (the inverse of [`dye_word`]; a nibble
/// that is not a dye reads as none).
#[must_use]
pub fn dyes_of_word(word: u16) -> [DyeColor; 4] {
    let mut out = [DyeColor::None; 4];
    for (slot, shift) in out.iter_mut().zip((0..).step_by(DYE_BITS as usize)) {
        let nibble = word.checked_shr(shift).unwrap_or(0) & 0xF;
        *slot = u8::try_from(nibble)
            .ok()
            .and_then(DyeColor::from_value)
            .unwrap_or_default();
    }
    out
}

/// The primary profession in an appearance word
/// (4 bits at 20): the profession whose pieces and costume rows the character
/// wears.
#[must_use]
pub fn appearance_profession(appearance: u32) -> u8 {
    use eden_assets::composite::appearance::{AppearanceSlot, unpack};
    u8::try_from(unpack(AppearanceSlot::Profession, appearance)).unwrap_or_default()
}

/// One previewable piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// GWToolbox's label (the `/armory` name); `None` for a piece derived
    /// from the archive that nobody named.
    pub label: Option<String>,
    /// What it is.
    pub kind: PieceKind,
    /// The profession id, 0 for none (costumes, weapons).
    pub profession: u8,
    /// Its campaign.
    pub campaign: Campaign,
    /// The material id (GWToolbox `dye_tint`); a derived piece's is its
    /// profession and campaign's commonest (`Catalog::with_derived`; 0, undyed,
    /// when none is known).
    pub material: u8,
    /// The composite item id (armour, costumes) or model file id (weapons).
    pub model: u32,
    /// `ItemData.flags` (GWToolbox `interaction`).
    pub flags: u32,
}

impl Piece {
    /// The window's caption: the label, or for an unnamed piece its `/armory`
    /// name `0x<model>` — it sits under the "Unnamed (n)" header, so no word
    /// to translate.
    #[must_use]
    pub fn caption(&self) -> String {
        self.command_name()
    }

    /// The name `/armory` finds it by (`Catalog::find`): the label, or
    /// `0x<model>` for an unnamed piece.
    #[must_use]
    pub fn command_name(&self) -> String {
        self.label
            .clone()
            .unwrap_or_else(|| format!("{:#x}", self.model))
    }
}
