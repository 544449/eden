//! The weapon spell skin: status bit `0x8000` swaps the lead weapon for a
//! spell model, and the `BlockWeaponSkin` switch that keeps your own weapons.
//!
//! The client, on a new status word or a class override:
//! - a weapon summon (status `& 0x7fff0000`) owns the weapons: nothing;
//! - else the weapon links go, and with no lead item nothing more;
//! - the lead a bundle, or bit [`STATUS_WEAPON_SKIN`] clear: the lead item back
//!   in composite slot 0;
//! - else, for a type of [`skin_of`]'s table: composite slot 0 emptied (the
//!   lead weapon hidden) and the skin's model linked at the char link's point
//!   (`7` both hands `0x0932b878` / `0x5f19ea9b`, `8` `0x0932b878`, `9`
//!   `0x5f19ea9b`); any other type: nothing (the links went, the composite
//!   stays).
//!
//! Eden draws the lead weapon as composite links ([`super::link`]) whose
//! points are those same two (`LINK_POINTS[0]`/`[1]`), so the skin is the
//! lead's links with the skin's file ([`skinned`]). It then scales and clocks
//! as a linked item; the client scales it by the agent model's scale.
//!
//! GWToolbox (`GameSettings.cpp:2265-2267`, origin/dev `090f4ef59`; default
//! off, `GameSettings.h:142`): "Prevent weapon spell skin showing on player
//! weapons" clears [`STATUS_WEAPON_SKIN`] in `241` (`AgentState`) for your
//! controlled agent ([`strip_own`]). Source: the switch is GWToolbox's.

use super::link::{LINK_0, LINK_1, LinkedItem, Links};
use super::wield::item_type as t;

/// Status bit `0x8000`: the weapon spell skin.
pub const STATUS_WEAPON_SKIN: u32 = 0x8000;

/// Status `& 0x7fff0000`: a weapon summon, which the skin leaves alone.
pub const STATUS_WEAPON_SUMMON: u32 = 0x7fff_0000;

/// The composite slot the skin empties: the lead item's.
pub const LEAD_SLOT: usize = 0;

/// Link type 7: one model per hand.
pub const CHAR_LINK_BOTH: u8 = 7;
/// Link type8: at `0x0932b878` (Eden's [`LINK_0`]).
pub const CHAR_LINK_8: u8 = 8;
/// Link type9: at `0x5f19ea9b` (Eden's [`LINK_1`]).
pub const CHAR_LINK_9: u8 = 9;

/// The skin for lead type `lead_type`: the char link type and the model file.
/// `None` for any other type.
#[must_use]
pub const fn skin_of(lead_type: u8) -> Option<(u8, u32)> {
    Some(match lead_type {
        t::AXE => (CHAR_LINK_9, 153_621),
        t::BOW => (CHAR_LINK_8, 153_624),
        t::HAMMER => (CHAR_LINK_8, 153_627),
        t::WAND => (CHAR_LINK_9, 153_630),
        t::STAFF => (CHAR_LINK_9, 153_633),
        t::SWORD => (CHAR_LINK_9, 153_636),
        t::DAGGERS => (CHAR_LINK_BOTH, 164_529),
        t::SCYTHE => (CHAR_LINK_8, 265_607),
        t::SPEAR => (CHAR_LINK_9, 265_608),
        _ => return None,
    })
}

/// The Eden links a char link type hangs at.
#[must_use]
pub const fn char_link_points(link_type: u8) -> &'static [usize] {
    match link_type {
        CHAR_LINK_BOTH => &[LINK_0, LINK_1],
        CHAR_LINK_8 => &[LINK_0],
        CHAR_LINK_9 => &[LINK_1],
        _ => &[],
    }
}

/// `links` under status word `status`: with the skin bit set, no summon, and a
/// lead of [`skin_of`]'s table, the lead's links go and the skin's model fills
/// its char link's points; otherwise unchanged.
#[must_use]
pub fn skinned(links: Links, status: u32) -> Links {
    if status & STATUS_WEAPON_SUMMON != 0 || status & STATUS_WEAPON_SKIN == 0 {
        return links;
    }
    let Some(lead) = links
        .iter()
        .flatten()
        .find(|l| l.slot == LEAD_SLOT)
        .copied()
    else {
        return links;
    };
    if lead.item_type == t::BUNDLE {
        return links;
    }
    let Some((link_type, file_id)) = skin_of(lead.item_type) else {
        return links;
    };
    let mut out = links.map(|l| l.filter(|l| l.slot != LEAD_SLOT));
    for &point in char_link_points(link_type) {
        if let Some(held) = out.get_mut(point) {
            *held = Some(LinkedItem {
                slot: LEAD_SLOT,
                file_id,
                item_type: lead.item_type,
                // The skin is a model of its own (assumed undyed).
                dye: super::ground_item::ItemDye::NONE,
            });
        }
    }
    out
}

/// `BlockWeaponSkin` (`GameSettings.cpp:2265-2267`): a `241` status word for `agent`,
/// [`STATUS_WEAPON_SKIN`] cleared when the switch is on and `agent` is the
/// controlled one.
#[must_use]
pub fn strip_own(status: u32, agent: u32, controlled: Option<u32>, on: bool) -> u32 {
    if on && controlled == Some(agent) {
        status & !STATUS_WEAPON_SKIN
    } else {
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_model::link::{LINK_3, links_of};
    use crate::inventory::ItemData;

    #[allow(clippy::unnecessary_wraps, reason = "the fixture's slot is an Option")]
    fn item(item_type: u8, file_id: u32) -> Option<ItemData> {
        Some(ItemData {
            file_id,
            item_type,
            ..ItemData::default()
        })
    }

    #[allow(clippy::unnecessary_wraps, reason = "the fixture's slot is an Option")]
    fn linked(slot: usize, file_id: u32, item_type: u8) -> Option<LinkedItem> {
        Some(LinkedItem {
            slot,
            file_id,
            item_type,
            dye: crate::agent_model::ground_item::ItemDye::NONE,
        })
    }

    /// Bit `0x8000` swaps a sword lead for its skin at link 1 and leaves the
    /// shield; daggers fill both hands; a summon, a clear bit, no lead, or
    /// an unlisted lead leave the links. **Fails if** the bit, the summon
    /// guard or the lead slot is ignored, or the offhand is hidden.
    #[test]
    fn the_skin_replaces_only_the_lead_weapon() {
        let mut slots = [None; 9];
        slots[0] = item(t::SWORD, 0x2_4ecd);
        slots[1] = item(t::SHIELD, 0x3c59);
        let links = links_of(&slots);
        let skin = skinned(links, STATUS_WEAPON_SKIN);
        assert_eq!(skin[LINK_1], linked(0, 153_636, t::SWORD));
        assert_eq!(skin[LINK_3], links[LINK_3], "the shield stays");
        assert_eq!(skinned(links, 0), links, "bit clear");
        assert_eq!(
            skinned(links, STATUS_WEAPON_SKIN | 0x0009_0000),
            links,
            "a weapon summon owns the weapons"
        );
        let mut daggers = [None; 9];
        daggers[0] = item(t::DAGGERS, 0x77);
        let both = skinned(links_of(&daggers), STATUS_WEAPON_SKIN | 0x8);
        assert_eq!(both[LINK_0], linked(0, 164_529, t::DAGGERS));
        assert_eq!(both[LINK_1], linked(0, 164_529, t::DAGGERS));
        let mut offhand_only = [None; 9];
        offhand_only[1] = item(t::SHIELD, 0x3c59);
        let shield = links_of(&offhand_only);
        assert_eq!(skinned(shield, STATUS_WEAPON_SKIN), shield, "no lead");
        let mut headpiece = [None; 9];
        headpiece[0] = item(t::HEADPIECE, 0x55);
        let head = links_of(&headpiece);
        assert_eq!(skinned(head, STATUS_WEAPON_SKIN), head, "not listed");
    }

    /// Only on, only your own agent's word, only the bit.
    /// **Fails if** another agent's word or other bits are touched.
    #[test]
    fn the_bit_clears_on_your_own_word_only() {
        let word = STATUS_WEAPON_SKIN | 0x10 | 0x8;
        assert_eq!(strip_own(word, 7, Some(7), true), 0x18);
        assert_eq!(strip_own(word, 8, Some(7), true), word, "another");
        assert_eq!(strip_own(word, 7, Some(7), false), word, "off");
        assert_eq!(strip_own(word, 7, None, true), word);
    }
}
