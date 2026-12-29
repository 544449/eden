//! The salvage window's routing and choices:
//! what a `355 SalvageBegin` opens, and what the window's buttons send. The
//! session itself is `crate::inventory`'s (`355`–`358`).
//!
//! | Here | Client |
//! |---|---|
//! | [`route`] | What a salvage begin opens |
//! | [`salvage_click`] | The window's salvage button |
//! | [`confirm_answer`] | A confirm box's answer |
//! | [`discard_answer`] | The discard confirm's answer |

/// `ItemData.flags & 0x1100`: no upgrades to offer either.
pub const FLAG_NO_UPGRADES: u32 = 0x1100;
/// `ItemData.flags & 0x4110000`: the item is worth the window (assumed a rarity
/// / customization mask).
pub const FLAG_WINDOW: u32 = 0x411_0000;
/// The kit's tool type that salvages at once (assumed: the basic Salvage Kit).
pub const TOOL_BASIC: u32 = 3;
/// With [`TOOL_BASIC`], `ItemData.flags & 0x420000` asks first.
pub const FLAG_BASIC_CONFIRM: u32 = 0x42_0000;
/// With another kit, `ItemData.flags & 0xc20000` keeps a plain item from
/// salvaging at once.
pub const FLAG_KIT_HOLD: u32 = 0xc2_0000;
/// With another kit, `ItemData.flags & 0x800000` asks first.
pub const FLAG_KIT_CONFIRM: u32 = 0x80_0000;
/// The selection value for the materials; 0–2 are the upgrade slots (the
/// upgrade-slot ids).
pub const SELECTION_MATERIALS: u32 = 3;
/// The confirm boxes' yes button.
pub const CONFIRM_YES: u32 = 0x19;
/// Their no button.
pub const CONFIRM_NO: u32 = 0x1a;

/// The client strings.
pub mod text {
    /// The chat line for an item with nothing to salvage (chat channel 7).
    pub const NOTHING: u32 = 0x9d4;
    /// The basic kit's confirm, with the item's name.
    pub const BASIC_CONFIRM: u32 = 0x7b82;
    /// Another kit's confirm, with the item's name.
    pub const KIT_CONFIRM: u32 = 0xac92;
    /// The window's confirm before materials when upgrades are present.
    pub const DISCARD_UPGRADES: u32 = 0xac91;
}

/// What a `355` opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SalvageRoute {
    /// [`text::NOTHING`] to the chat, then `CtoS 120` (cancel).
    Nothing,
    /// `CtoS 122` (materials) at once.
    Materials,
    /// A confirm box with this text (and the item's name); yes salvages.
    Confirm(u32),
    /// The salvage window.
    Window,
}

/// What a `355` opens, from the item's `flags` and `formula`
/// (`crate::inventory::use_tool::formula`) and the kit's tool type.
#[must_use]
pub fn route(flags: u32, formula: Option<u32>, tool: u32) -> SalvageRoute {
    // An item without a formula has no upgrades to offer.
    let upgradeable = formula.is_some() && flags & FLAG_NO_UPGRADES == 0;
    let window = flags & FLAG_WINDOW != 0;
    if !upgradeable && !window {
        return SalvageRoute::Nothing;
    }
    if tool == TOOL_BASIC {
        return if flags & FLAG_BASIC_CONFIRM == 0 {
            SalvageRoute::Materials
        } else {
            SalvageRoute::Confirm(text::BASIC_CONFIRM)
        };
    }
    if upgradeable && !window && flags & FLAG_KIT_HOLD == 0 {
        return SalvageRoute::Materials;
    }
    if flags & FLAG_KIT_CONFIRM != 0 {
        return SalvageRoute::Confirm(text::KIT_CONFIRM);
    }
    SalvageRoute::Window
}

/// What the window's salvage button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SalvageClick {
    /// `CtoS 123 SalvageRemove(slot)`; the window closes.
    Remove(u8),
    /// [`text::DISCARD_UPGRADES`] first.
    ConfirmMaterials,
    /// `CtoS 122`; the window closes unless a stack remains (`count > 1`).
    Materials {
        /// The window stays open.
        stays: bool,
    },
}

/// The salvage button: the `selection` (a slot 0–2 or [`SELECTION_MATERIALS`]),
/// whether any upgrade slot holds an item, and the item's count.
#[must_use]
pub fn salvage_click(selection: u32, upgrades_present: bool, count: u32) -> SalvageClick {
    if selection != SELECTION_MATERIALS {
        return SalvageClick::Remove(u8::try_from(selection).unwrap_or(u8::MAX));
    }
    if upgrades_present {
        return SalvageClick::ConfirmMaterials;
    }
    SalvageClick::Materials { stays: count > 1 }
}

/// What a [`SalvageRoute::Confirm`] box's answer sends: the basic kit's
/// ([`text::BASIC_CONFIRM`]) yes takes the materials, another kit's
/// ([`text::KIT_CONFIRM`]) yes ends the session; either no cancels.
#[must_use]
pub const fn confirm_answer(text: u32, yes: bool) -> crate::inventory::ItemOrder {
    use crate::inventory::ItemOrder as C;
    match (text, yes) {
        (text::BASIC_CONFIRM, true) => C::SalvageMaterial,
        (_, true) => C::SalvageEnd,
        (_, false) => C::SalvageCancel,
    }
}

/// The window's [`text::DISCARD_UPGRADES`] answer: yes takes the materials and
/// the window closes; no enables the window again (`None`).
#[must_use]
pub const fn discard_answer(yes: bool) -> Option<crate::inventory::ItemOrder> {
    if yes {
        Some(crate::inventory::ItemOrder::SalvageMaterial)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The four outcomes of a salvage begin.
    #[test]
    fn a_begin_routes_as_the_client() {
        assert_eq!(
            route(FLAG_NO_UPGRADES, Some(0), TOOL_BASIC),
            SalvageRoute::Nothing
        );
        assert_eq!(route(0, Some(1), TOOL_BASIC), SalvageRoute::Materials);
        assert_eq!(
            route(0x2_0000, Some(1), TOOL_BASIC),
            SalvageRoute::Confirm(text::BASIC_CONFIRM)
        );
        assert_eq!(route(0, Some(1), 4), SalvageRoute::Materials);
        assert_eq!(
            route(0x10_0000 | FLAG_KIT_CONFIRM, Some(1), 4),
            SalvageRoute::Confirm(text::KIT_CONFIRM)
        );
        assert_eq!(route(0x10_0000, Some(1), 4), SalvageRoute::Window);
        // No formula offers nothing; any formula does (`0x333` is a made-up one).
        assert_eq!(route(0, None, 4), SalvageRoute::Nothing);
        assert_eq!(route(0, Some(0x333), 4), SalvageRoute::Materials);
    }

    /// The two route confirms and the window's discard confirm.
    #[test]
    fn the_confirms_answer_as_the_client() {
        use crate::inventory::ItemOrder as C;
        assert_eq!(
            confirm_answer(text::BASIC_CONFIRM, true),
            C::SalvageMaterial
        );
        assert_eq!(confirm_answer(text::KIT_CONFIRM, true), C::SalvageEnd);
        assert_eq!(confirm_answer(text::BASIC_CONFIRM, false), C::SalvageCancel);
        assert_eq!(confirm_answer(text::KIT_CONFIRM, false), C::SalvageCancel);
        assert_eq!(discard_answer(true), Some(C::SalvageMaterial));
        assert_eq!(discard_answer(false), None);
    }

    /// The salvage button: an upgrade, the materials' confirm, a stack.
    #[test]
    fn the_salvage_button_follows_the_selection() {
        assert_eq!(salvage_click(1, true, 1), SalvageClick::Remove(1));
        assert_eq!(
            salvage_click(SELECTION_MATERIALS, true, 1),
            SalvageClick::ConfirmMaterials
        );
        assert_eq!(
            salvage_click(SELECTION_MATERIALS, false, 5),
            SalvageClick::Materials { stays: true }
        );
    }
}
