//! A kit used on an item: a double click on
//! a kit starts a tool drag from its bag slot, the slot
//! under the pointer says whether it takes the tool,
//! and a click on it applies the tool.
//!
//! - [`tool`]: the item's tool, the value of code `0x25e`, default 10.
//! - [`formula`]: the item's formula.
//! - [`on_use`]: what a double click does.
//! - [`salvage_effect`], [`target_effect`]: a slot's answer to a held tool.
//! - [`apply`]: the click on an accepting slot.
//! - [`ToolMode::cursor`]: the drag's cursor.
//!
//! An upgrade component (item type 8) starts its own drag:
//!
//! - [`upgrade_effect`]: a slot's answer to the component.
//! - [`validate_upgrade`], [`upgrade_compatible`], [`target_type_accepts`]: whether the
//!   component goes on the item.
//! - [`item_type_word`]: an item type's flag word ([`ITEM_TYPES`]).
//! - [`apply_component`]: dropping the component.

use super::tools::BAG_TYPE;
use super::{InventoryStore, Item, ItemOrder};

/// The item's tool default: no tool (a double click then treats the kit as a
/// generic tool).
pub const TOOL_NONE: u32 = 10;
/// The identification kit's tool (its own cursor overlay).
pub const TOOL_IDENTIFY: u32 = 1;
/// The salvage kits' tools (the use: drag kind `0xe`).
pub const SALVAGE_TOOLS: [u32; 3] = [2, 3, 6];
/// The tool a double click uses at once.
pub const TOOL_USE: u32 = 7;
/// The tool without upgrade removal (it takes no upgrades off).
pub const TOOL_NO_UPGRADES: u32 = 6;
/// The basic Salvage Kit's tool (`crate::salvage::TOOL_BASIC`).
pub const TOOL_BASIC: u32 = crate::salvage::TOOL_BASIC;

/// The tool's code (bits 20..30 of a code word).
const TOOL_CODE: u32 = 0x25e;
/// The upgrade's target type code.
const COMPONENT_TARGET_CODE: u32 = 0x25b;
/// The component target type's "none" (its default, and the answer for
/// any item that is not an upgrade component).
pub const COMPONENT_TARGET_NONE: u32 = 0x2e;
/// Item type 8, an upgrade component (rune, insignia).
const COMPONENT_TYPE: u8 = 8;
/// The code stream's end.
const CODE_END: u32 = 0xc000_0000;

/// Item type rows (type 0..45; `0x2e` is the component target type's
/// "none").
pub const ITEM_TYPE_ROWS: usize = 0x2e;

/// The client's "no string" id, the name of four types.
const NS: u32 = crate::ui_strings::NO_STRING;

/// The client's item type table, type 0 first: `{_, name id, _,
/// flags}`. Flags bits 0..=5 are the component target type; bit 6 takes an
/// inscription, bit 7 a prefix, bit 8 a suffix.
#[rustfmt::skip]
pub const ITEM_TYPES: [[u32; 4]; ITEM_TYPE_ROWS] = [
    [0x2, 0x91a4, 0x2, 0x0],
    [0x0, NS, 0x0, 0x400],
    [0x0, 0x91a5, 0x200_0000, 0x1e9],
    [0x0, 0x0, 0x0, 0x0],
    [0x5, 0x91a7, 0x2, 0x182],
    [0x0, 0x91a8, 0x220_0000, 0x1e9],
    [0x0, NS, 0x800, 0x400],
    [0x2, 0x91a9, 0x2, 0x182],
    [0x9, 0x91aa, 0x100_0000, 0x0],
    [0x9, 0x91ab, 0x108_0000, 0x0],
    [0x9, 0x91ac, 0x108_0000, 0x0],
    [0x9, 0x91ad, 0x8_0000, 0x0],
    [0x1, 0x91ae, 0x0, 0x351],
    [0x6, 0x91af, 0x2, 0x182],
    [0x0, 0x0, 0x0, 0x0],
    [0x0, 0x91b1, 0x220_0000, 0x1e9],
    [0x4, 0x91bc, 0x2, 0x182],
    [0x9, 0x91bd, 0x0, 0x0],
    [0x9, 0x91be, 0x108_0000, 0x0],
    [0x3, 0x91bf, 0x2, 0x182],
    [0x9, 0x91c0, 0x8_0000, 0x0],
    [0x9, 0x91c1, 0x0, 0x0],
    [0x0, 0x91c2, 0x200_0000, 0x365],
    [0x0, 0x0, 0x0, 0x0],
    [0x1, 0x91c4, 0x0, 0x351],
    [0x2, NS, 0x0, 0x400],
    [0x0, 0x91c5, 0x220_0000, 0x1e5],
    [0x0, 0x91c6, 0x200_0000, 0x1e9],
    [0x0, 0x91c7, 0x0, 0x400],
    [0x9, 0x91c8, 0x100_0000, 0x0],
    [0x9, 0x91ca, 0x8_0000, 0x0],
    [0x9, 0x9203, 0x108_0000, 0x0],
    [0x0, 0x9204, 0x220_0000, 0x1e9],
    [0x9, NS, 0x100_0000, 0x0],
    [0x9, 0x9205, 0x100_0000, 0x0],
    [0x0, 0x9206, 0x220_0000, 0x1e9],
    [0x0, 0x9207, 0x200_0000, 0x1e9],
    [0x9, 0x9213, 0x0, 0x400],
    [0x9, 0x9208, 0x0, 0x400],
    [0x9, 0x921b, 0x0, 0x400],
    [0x9, 0x9215, 0x0, 0x400],
    [0x9, 0xdafd, 0x0, 0x400],
    [0x0, 0xe234, 0x0, 0x400],
    [0x9, 0x1_0f26, 0x100_0000, 0x0],
    [0x7, 0x1_5bc7, 0x2, 0x2],
    [0x8, 0x1_5bc8, 0x2, 0x2],
];

/// Item type `t`'s flag word ([`ITEM_TYPES`]); 0 past the table.
#[must_use]
pub fn item_type_word(t: u8) -> u32 {
    ITEM_TYPES
        .get(usize::from(t))
        .map_or(0, |&[.., flags]| flags)
}

/// `ItemData.flags` bits the salvage effect reads.
pub mod flag {
    /// Never salvaged.
    pub const NO_SALVAGE: u32 = 0x1000_0000;
    /// No upgrades to offer (`crate::salvage::FLAG_NO_UPGRADES`).
    pub const NO_UPGRADES: u32 = crate::salvage::FLAG_NO_UPGRADES;
    /// Worth the window (`crate::salvage::FLAG_WINDOW`).
    pub const WINDOW: u32 = crate::salvage::FLAG_WINDOW;
    /// Asks first (`crate::salvage::FLAG_KIT_CONFIRM`).
    pub const CONFIRM: u32 = crate::salvage::FLAG_KIT_CONFIRM;
    /// The basic kit asks first (`crate::salvage::FLAG_BASIC_CONFIRM`).
    pub const BASIC_CONFIRM: u32 = crate::salvage::FLAG_BASIC_CONFIRM;
}

/// The item types no kit salvages
/// (bag, usable, key, kit, scroll).
const UNSALVAGEABLE_TYPES: u32 = 0xa004_0208;
/// Item type `0x1d`, a kit.
pub const KIT_TYPE: u8 = 29;

/// A slot's answer to a tool held over it. Zero
/// refuses.
pub mod effect {
    /// Refused: the item takes no tool.
    pub const NONE: u32 = 0;
    /// An equipped bag: lit, but the click does nothing.
    pub const BAG: u32 = 8;
    /// Salvage: something on it is worth a question (rarity, upgrades; the
    /// route asks or opens the window). Assumed meaning.
    pub const SALVAGE_ASK: u32 = 0xb;
    /// Salvage: plain materials. Assumed meaning.
    pub const SALVAGE_PLAIN: u32 = 0xc;
    /// A generic tool (identify) takes it.
    pub const GENERIC: u32 = 0xd;
    /// An upgrade component takes it (kind `0xb`).
    pub const UPGRADE: u32 = 2;
}

/// `ItemData.flags` bits the upgrade rules read.
pub mod upgrade_flag {
    /// The component is an inscription.
    pub const INSCRIPTION: u32 = 0x400_0000;
    /// The component is a prefix.
    pub const PREFIX: u32 = 0x1_0000;
    /// The component is a suffix.
    pub const SUFFIX: u32 = 0x10_0000;
    /// The base takes an inscription.
    pub const INSCRIBABLE: u32 = 0x800_0000;
    /// The base refuses a prefix.
    pub const NO_PREFIX: u32 = 0x4000;
    /// The base refuses a suffix.
    pub const NO_SUFFIX: u32 = 0x8000;
    /// Strict: the base refuses a prefix when these bits are exactly
    /// [`STRICT_PREFIX_REFUSED`].
    pub const STRICT_PREFIX_MASK: u32 = 0x442;
    /// …this.
    pub const STRICT_PREFIX_REFUSED: u32 = 0x42;
    /// Strict: a type with [`super::type_bit::SUFFIX_NEEDS_BASE`] takes a
    /// suffix only on a base with this bit.
    pub const SUFFIX_BASE: u32 = 0x400;
}

/// Bits of an item type's flag word ([`item_type_word`]).
pub mod type_bit {
    /// Target type value `0x28`.
    pub const TARGET_28: u32 = 0;
    /// Target type value 0.
    pub const TARGET_0: u32 = 1;
    /// Target type value `0x29`.
    pub const TARGET_29: u32 = 2;
    /// Target type value `0x26`.
    pub const TARGET_26: u32 = 3;
    /// Target type value `0x27`.
    pub const TARGET_27: u32 = 4;
    /// Target type value `0x25`.
    pub const TARGET_25: u32 = 5;
    /// Takes an inscription.
    pub const INSCRIPTION: u32 = 6;
    /// Takes a prefix.
    pub const PREFIX: u32 = 7;
    /// Takes a suffix.
    pub const SUFFIX: u32 = 8;
    /// Strict: a suffix needs [`super::upgrade_flag::SUFFIX_BASE`] on the base.
    pub const SUFFIX_NEEDS_BASE: u32 = 9;
}

/// The upgrade-slot id.
pub mod upgrade_slot {
    /// A prefix's.
    pub const PREFIX: u8 = 0;
    /// A suffix's.
    pub const SUFFIX: u8 = 1;
    /// An inscription's.
    pub const INSCRIPTION: u8 = 2;
    /// Any other component's.
    pub const OTHER: u8 = 3;
}

/// The sound an upgrade apply plays when the target type has no sounds of
/// its own, or the component is neither a prefix nor a suffix.
pub const UPGRADE_SOUND: u32 = 144_762;

/// A target type's own apply sounds (the archive file ids).
struct TypeSounds {
    /// The target item type.
    target: u32,
    /// A prefix component's sound.
    prefix: u32,
    /// A suffix component's sound.
    suffix: u32,
}

/// The target types with their own sounds.
const UPGRADE_SOUNDS: [TypeSounds; 8] = {
    const fn row(target: u32, prefix: u32, suffix: u32) -> TypeSounds {
        TypeSounds {
            target,
            prefix,
            suffix,
        }
    }
    [
        row(0x02, 144_763, 144_764),
        row(0x05, 144_765, 144_766),
        row(0x0f, 144_767, 144_768),
        row(0x1a, 144_769, 144_770),
        row(0x1b, 144_771, 144_772),
        row(0x20, 144_771, 144_772),
        row(0x23, 144_770, 144_770),
        row(0x24, 144_770, 144_770),
    ]
};

/// The apply sound for a component in `slot` ([`upgrade_slot`]) on a target
/// of type `target`.
#[must_use]
pub fn upgrade_sound(target: u32, slot: u8) -> u32 {
    let own = UPGRADE_SOUNDS.iter().find(|s| s.target == target);
    match (own, slot) {
        (Some(s), upgrade_slot::PREFIX) => s.prefix,
        (Some(s), upgrade_slot::SUFFIX) => s.suffix,
        _ => UPGRADE_SOUND,
    }
}

/// The tool drag a double click on a kit or a component starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolMode {
    /// Kind `0xd`: a generic tool; its cursor overlay is this file.
    Generic {
        /// The overlay's archive file id.
        overlay: u32,
    },
    /// Kind `0xe`: a salvage kit (no overlay).
    Salvage,
    /// Kind `0xb`: an upgrade component (overlay
    /// [`TOOL_ART`]).
    Upgrade,
}

/// The identification kit's cursor overlay.
pub const IDENTIFY_OVERLAY: u32 = 152_353;
/// Any other generic tool's, also the salvage cursor.
pub const TOOL_ART: u32 = 111_825;
/// The generic tool cursor's base, under the overlay.
pub const GENERIC_CURSOR: u32 = 9085;
/// The salvage cursor over a [`effect::SALVAGE_ASK`] item.
pub const SALVAGE_ASK_CURSOR: u32 = 200_254;
/// The refusal overlay drawn over a refusing target.
pub const REFUSE_OVERLAY: u32 = 89_820;
/// The sound when the tool drag starts.
pub const START_SOUND: u32 = 91_621;
/// The tool apply's sound.
pub const APPLY_SOUND: u32 = 91_622;

impl ToolMode {
    /// The drag kind.
    #[must_use]
    pub const fn kind(self) -> u32 {
        match self {
            Self::Generic { .. } => 0xd,
            Self::Salvage => 0xe,
            Self::Upgrade => 0xb,
        }
    }

    /// The cursor for the target's `effect`, its files bottom first
    /// (0: none): a generic tool and an upgrade component show
    /// [`GENERIC_CURSOR`] under their overlay; a salvage kit shows
    /// [`SALVAGE_ASK_CURSOR`] over [`effect::SALVAGE_ASK`], else
    /// [`TOOL_ART`]. Where the tool does nothing [`REFUSE_OVERLAY`] is on top.
    #[must_use]
    pub const fn cursor(self, effect: u32) -> [u32; 3] {
        let refuse = if effect == effect::NONE {
            REFUSE_OVERLAY
        } else {
            0
        };
        match self {
            Self::Generic { overlay } => [GENERIC_CURSOR, overlay, refuse],
            Self::Upgrade => [GENERIC_CURSOR, TOOL_ART, refuse],
            Self::Salvage if effect == effect::SALVAGE_ASK => [SALVAGE_ASK_CURSOR, refuse, 0],
            Self::Salvage => [TOOL_ART, refuse, 0],
        }
    }
}

/// What a double click on a usable item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "ItemOrder carries the guild MOTD's fixed buffer (GameOrder::GuildSetMotd)"
)]
pub enum UseAction {
    /// Send this.
    Order(ItemOrder),
    /// The item's slot starts this tool drag ([`START_SOUND`]).
    Tool(ToolMode),
}

/// The first code whose bits 20..30 are `id` gives its bits 8..18, else
/// `default`; the stream ends at `0xc0000000`.
fn code_value(codes: &[u32], id: u32, default: u32) -> u32 {
    codes
        .iter()
        .take_while(|&&c| c != CODE_END)
        .find(|&&c| (c >> 20) & 0x3ff == id)
        .map_or(default, |&c| (c >> 8) & 0x3ff)
}

/// The item's tool: the kit's tool, [`TOOL_NONE`] for none. It needs
/// high detail; without it Eden answers [`TOOL_NONE`].
#[must_use]
pub fn tool(item: &Item) -> u32 {
    item.high
        .as_ref()
        .map_or(TOOL_NONE, |h| code_value(&h.codes, TOOL_CODE, TOOL_NONE))
}

/// The item's formula: the wire's formula minus one (`Item::formula` is the
/// wire's), or `None` when the wire's is 0 (no formula).
#[must_use]
pub fn formula(item: &Item) -> Option<u32> {
    item.formula.checked_sub(1).map(u32::from)
}

/// The component target type: an upgrade
/// component's target type, else [`COMPONENT_TARGET_NONE`]. It needs high
/// detail; Eden answers `None` without it.
fn component_target(item: &Item) -> Option<u32> {
    let high = item.high.as_ref()?;
    Some(if item.data.item_type == COMPONENT_TYPE {
        code_value(&high.codes, COMPONENT_TARGET_CODE, COMPONENT_TARGET_NONE)
    } else {
        COMPONENT_TARGET_NONE
    })
}

/// The item is an equipped bag: a bag in a bag slot.
fn is_equipped_bag(store: &InventoryStore, id: u32) -> bool {
    store.item(id).is_some_and(|i| i.data.item_type == BAG_TYPE)
        && store
            .player()
            .is_some_and(|inv| inv.bags.iter().any(|b| b.item == id && b.slot.is_some()))
}

/// What a double click does, for the kinds Eden builds: an item of a usable
/// type is used (`None` is also the answer for an item that is not usable); a
/// kit starts its tool drag — the identification kit (tool 1) and any other
/// non-salvage tool as [`ToolMode::Generic`], the salvage tools as
/// [`ToolMode::Salvage`], tool 7 is used at once; an upgrade component starts
/// [`ToolMode::Upgrade`]. **Pending**: dyes (`0xc`) and quest items (`0xf`)
/// start drags Eden does not build.
#[must_use]
pub fn on_use(item: &Item, id: u32, use_types: &[u8]) -> Option<UseAction> {
    let t = item.data.item_type;
    if use_types.contains(&t) {
        return Some(UseAction::Order(ItemOrder::Use { item: id }));
    }
    if t == COMPONENT_TYPE {
        return Some(UseAction::Tool(ToolMode::Upgrade));
    }
    if t != KIT_TYPE {
        return None;
    }
    let mode = match tool(item) {
        TOOL_IDENTIFY => ToolMode::Generic {
            overlay: IDENTIFY_OVERLAY,
        },
        TOOL_USE => return Some(UseAction::Order(ItemOrder::Use { item: id })),
        t if SALVAGE_TOOLS.contains(&t) => ToolMode::Salvage,
        _ => ToolMode::Generic { overlay: TOOL_ART },
    };
    Some(UseAction::Tool(mode))
}

/// What salvage kit `kit` held over `target` would do.
#[must_use]
pub fn salvage_effect(store: &InventoryStore, target: u32, kit: u32) -> u32 {
    let Some(item) = store.item(target) else {
        return effect::NONE;
    };
    if is_equipped_bag(store, target) {
        return effect::BAG;
    }
    if kit == target {
        return effect::NONE;
    }
    let Some(kit_tool) = store.item(kit).map(tool) else {
        return effect::NONE;
    };
    let flags = item.data.flags;
    let t = item.data.item_type;
    if flags & flag::NO_SALVAGE != 0 || (t < 32 && UNSALVAGEABLE_TYPES & (1 << t) != 0) {
        return effect::NONE;
    }
    if component_target(item) != Some(COMPONENT_TARGET_NONE) {
        return effect::NONE;
    }
    let upgradeable =
        kit_tool != TOOL_NO_UPGRADES && item.formula != 0 && flags & flag::NO_UPGRADES == 0;
    let window = flags & flag::WINDOW != 0;
    // Refused unless upgradeable, or worth the window without asking first.
    if !(upgradeable || (window && flags & flag::CONFIRM == 0)) {
        return effect::NONE;
    }
    if kit_tool == TOOL_BASIC {
        return effect::SALVAGE_PLAIN;
    }
    if upgradeable && !window {
        return if flags & flag::BASIC_CONFIRM != 0 {
            effect::SALVAGE_ASK
        } else {
            effect::SALVAGE_PLAIN
        };
    }
    effect::SALVAGE_ASK
}

/// Whether target type `value` accepts `base_type`: the value names the type
/// itself, or one of six groups whose bit the type's word carries.
#[must_use]
pub fn target_type_accepts(value: u32, base_type: u8) -> bool {
    if value == u32::from(base_type) {
        return true;
    }
    let bit = match value {
        0 => type_bit::TARGET_0,
        0x25 => type_bit::TARGET_25,
        0x26 => type_bit::TARGET_26,
        0x27 => type_bit::TARGET_27,
        0x28 => type_bit::TARGET_28,
        0x29 => type_bit::TARGET_29,
        _ => return false,
    };
    item_type_word(base_type) >> bit & 1 != 0
}

/// Whether the base takes the component: the component is exactly one of
/// inscription, prefix and suffix, the base does not refuse it, and
/// the base type's word takes it.
#[must_use]
pub fn upgrade_compatible(component: u32, base_type: u8, base: u32, strict: bool) -> bool {
    use upgrade_flag as f;
    if (component & (f::INSCRIPTION | f::PREFIX | f::SUFFIX)).count_ones() != 1 {
        return false;
    }
    let word = item_type_word(base_type);
    let bit = if component & f::INSCRIPTION != 0 {
        if base & f::INSCRIBABLE == 0 {
            return false;
        }
        type_bit::INSCRIPTION
    } else if component & f::PREFIX != 0 {
        if (strict && base & f::STRICT_PREFIX_MASK == f::STRICT_PREFIX_REFUSED)
            || base & f::NO_PREFIX != 0
        {
            return false;
        }
        type_bit::PREFIX
    } else {
        if (strict && word >> type_bit::SUFFIX_NEEDS_BASE & 1 != 0 && base & f::SUFFIX_BASE == 0)
            || base & f::NO_SUFFIX != 0
        {
            return false;
        }
        type_bit::SUFFIX
    };
    word >> bit & 1 != 0
}

/// Whether `component` can go on `base`: it is an upgrade
/// component for any profession or the base's, compatible (strict), and one
/// of its target-type codes (`0x25b`) takes the base's type. Both need high
/// detail; Eden refuses without it.
#[must_use]
pub fn validate_upgrade(base: &Item, component: &Item) -> bool {
    let (Some(_), Some(high)) = (base.high.as_ref(), component.high.as_ref()) else {
        return false;
    };
    component.data.item_type == COMPONENT_TYPE
        && (component.profession == super::NO_PROFESSION || component.profession == base.profession)
        && upgrade_compatible(
            component.data.flags,
            base.data.item_type,
            base.data.flags,
            true,
        )
        && high
            .codes
            .iter()
            .take_while(|&&c| c != CODE_END)
            .filter(|&&c| (c >> 20) & 0x3ff == COMPONENT_TARGET_CODE)
            .any(|&c| target_type_accepts((c >> 8) & 0x3ff, base.data.item_type))
}

/// The slot's answer to an upgrade component held over `target`:
/// an equipped bag [`effect::BAG`]; an item
/// that is not the component and takes it ([`validate_upgrade`], and an
/// inscription only onto an inscribable item) [`effect::UPGRADE`].
#[must_use]
pub fn upgrade_effect(store: &InventoryStore, target: u32, component: u32) -> u32 {
    if is_equipped_bag(store, target) {
        return effect::BAG;
    }
    let (Some(base), Some(c)) = (store.item(target), store.item(component)) else {
        return effect::NONE;
    };
    let inscription_ok = c.data.flags & upgrade_flag::INSCRIPTION == 0
        || base.data.flags & upgrade_flag::INSCRIBABLE != 0;
    if target != component && validate_upgrade(base, c) && inscription_ok {
        effect::UPGRADE
    } else {
        effect::NONE
    }
}

/// What dropping a component on an item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComponentApply {
    /// The item upgraded.
    pub target: u32,
    /// The component.
    pub component: u32,
    /// The upgrade-slot id ([`upgrade_slot`]).
    pub slot: u8,
    /// The sound it plays (to the local player).
    pub sound: u32,
}

/// Dropping `component` on `target`: the upgrade slot from the
/// component's flags, the sound from its target type
/// and prefix / suffix. `crate::upgrade` handles what follows.
/// `None` without the component's high detail.
#[must_use]
pub fn apply_component(
    store: &InventoryStore,
    component: u32,
    target: u32,
) -> Option<ComponentApply> {
    use upgrade_flag as f;
    let c = store.item(component)?;
    let t = component_target(c)?;
    let flags = c.data.flags;
    let slot = if flags & f::PREFIX != 0 {
        upgrade_slot::PREFIX
    } else if flags & f::SUFFIX != 0 {
        upgrade_slot::SUFFIX
    } else if flags & f::INSCRIPTION != 0 {
        upgrade_slot::INSCRIPTION
    } else {
        upgrade_slot::OTHER
    };
    let sound = upgrade_sound(t, slot);
    Some(ComponentApply {
        target,
        component,
        slot,
        sound,
    })
}

/// The slot's answer to `mode` held over `target`: a
/// salvage kit asks [`salvage_effect`], an upgrade component
/// [`upgrade_effect`]; a generic tool takes any other item
/// ([`effect::GENERIC`], over an equipped bag too).
#[must_use]
pub fn target_effect(store: &InventoryStore, mode: ToolMode, target: u32, kit: u32) -> u32 {
    match mode {
        ToolMode::Salvage => salvage_effect(store, target, kit),
        ToolMode::Upgrade => upgrade_effect(store, target, kit),
        ToolMode::Generic { .. } if target != kit && store.item(target).is_some() => {
            effect::GENERIC
        }
        ToolMode::Generic { .. } if is_equipped_bag(store, target) => effect::BAG,
        ToolMode::Generic { .. } => effect::NONE,
    }
}

/// What a click on an accepting slot sends: nothing over
/// [`effect::BAG`]; a salvage kit's salvage begin `(kit,
/// the target's inventory, target)` (`CtoS 119`), a generic tool's
/// interact `(kit, target)` (`CtoS 108`), each with
/// [`APPLY_SOUND`]. Refused for the kit itself, a missing item, or a
/// refusing target (Assumed: a drag ends only on a target that took it).
/// **Pending**: the client asks about the market cost first (Eden has none).
/// An upgrade component sends nothing here: its drop is [`apply_component`].
#[must_use]
pub fn apply(
    store: &InventoryStore,
    mode: ToolMode,
    target: u32,
    kit: u32,
    effect: u32,
) -> Option<ItemOrder> {
    if effect == effect::NONE || effect == effect::BAG || target == kit || store.item(kit).is_none()
    {
        return None;
    }
    store.item(target)?;
    Some(match mode {
        ToolMode::Salvage => ItemOrder::SalvageBegin {
            inventory: store.inventory_of(target)?,
            kit,
            item: target,
        },
        ToolMode::Generic { .. } => ItemOrder::Interact {
            tool: kit,
            item: target,
        },
        ToolMode::Upgrade => return None,
    })
}

#[cfg(test)]
pub(crate) mod tests;
