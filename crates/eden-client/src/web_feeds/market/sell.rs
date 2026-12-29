//! The inventory's "Sell Item on GWMarket" (GWToolbox `InventoryManager.cpp`
//! 2463-2468, `GWMarketWindow.cpp` 1634-1680 `CheckPendingAddToSell`,
//! 1727-1738 `CanSellItem` / `AddItemToSell`): the item's facts and its
//! English texts, decoded through the string service, become a new
//! listing in the edit window ([`super::shop::ShopEdit::for_item`]).
//!
//! - [`facts`]: `IsTradable`, `customized`, `type == Rune_Mod` / `Dye`, `IsInscription`,
//!   `IsWeapon`, `IsOldSchool`, `GetIsInscribable`.
//! - [`requirement`]: `GetModifier(0x2798)`, attribute `arg2()`, requirement `arg1() & 0xf`
//!   (the market's reading).
//! - [`SellTexts`]: `PendingAddToSell`, each decoded in English: `name_enc` (the base coded
//!   name), `complete_name_enc` (the coded name `(item, 0xff, 0)`), `info_string` (the cached
//!   description) and the attribute's name.
//!
//! The description's `<c=@ItemBasic>` / `<c=@ItemDull>` lines are told by
//! their colour (the decode keeps colours, not the tag names) and given
//! back that tag, so [`super::shop::item_description`] drops them. A
//! customised item's wire literal (a character's name) is left out.
//!
//! Source: GWToolbox++ `GWMarketWindow.cpp`, `InventoryItem.h` /
//! `InventoryItem.cpp` (`727a07bbb`).

use crate::inventory::Item;
use crate::inventory::naming::{self, ItemTables};
use crate::inventory::tools::{self, item_type};
use crate::inventory::use_tool::upgrade_flag::INSCRIBABLE;
use crate::qol::storage_move::NOT_TRADABLE;
use crate::ui_art::{Break, RunContent};
use crate::ui_strings::{Language, StringKey, StringService, UiText, WireHandle};

use super::WeaponDetails;
use super::shop::{SellItem, ShopEdit, item_description, item_name};

/// `ItemType::Rune_Mod`.
const RUNE_MOD: u8 = 8;
/// `ItemType::Dye`.
const DYE: u8 = 10;
/// `IsInscription`: `(interaction & 0x25000000) == 0x25000000`.
const INSCRIPTION: u32 = 0x2500_0000;
/// `IsPrefixUpgradable` is this interaction bit clear.
const PREFIX_FIXED: u32 = 1 << 14;
/// `IsSuffixUpgradable` is this interaction bit clear.
const SUFFIX_FIXED: u32 = 1 << 15;
/// The requirement modifier.
const MOD_REQUIREMENT: u32 = 0x2798;
/// `@ItemBasic`'s and `@ItemDull`'s colours (`eden_text::markup`).
const DULL_COLOURS: [[u8; 4]; 2] = [[0xff, 0xff, 0xff, 0xff], [0xa0, 0xa0, 0xa0, 0xff]];
/// The tag a dull line is given back.
const DULL_TAG: &str = "<c=@ItemDull>";

/// `CanSellItem`'s item half: tradable and not customised.
#[must_use]
pub const fn sellable(item: &Item) -> bool {
    item.data.flags & NOT_TRADABLE == 0 && !item.customized
}

const fn has(item: &Item, bits: u32) -> bool {
    item.data.flags & bits == bits
}

/// `GetIsInscribable`.
#[must_use]
pub const fn inscribable(item: &Item) -> bool {
    has(item, INSCRIBABLE)
}

/// `IsOldSchool`: not inscribable and salvageable; a wand or an off-hand
/// with no upgrade slot; any other weapon whose prefix is not upgradable.
#[must_use]
pub const fn old_school(item: &Item) -> bool {
    if inscribable(item) || !tools::is_salvageable(item) {
        return false;
    }
    let prefix_fixed = has(item, PREFIX_FIXED);
    match item.data.item_type {
        item_type::WAND | item_type::OFFHAND => prefix_fixed && has(item, SUFFIX_FIXED),
        _ => tools::is_weapon(item) && prefix_fixed,
    }
}

/// The listing's item facts.
#[must_use]
pub const fn facts(item: &Item) -> SellItem {
    SellItem {
        rune_mod: item.data.item_type == RUNE_MOD,
        inscription: has(item, INSCRIPTION),
        dye: item.data.item_type == DYE,
        weapon: tools::is_weapon(item),
        old_school: old_school(item),
        inscribable: inscribable(item),
    }
}

/// `GetModifier(0x2798)` as the market reads it: `(attribute, requirement)`
/// = `(arg2, arg1 & 0xf)`.
#[must_use]
pub fn requirement(item: &Item) -> Option<(u8, u8)> {
    let codes = item.high.as_ref()?.codes.as_slice();
    let code = *codes.iter().find(|&&c| c >> 16 == MOD_REQUIREMENT)?;
    let byte = |v: u32| u8::try_from(v & 0xff).unwrap_or(0);
    Some((byte(code), byte(code >> 8) & 0xf))
}

/// A decoded text with each line that starts in `@ItemBasic` or `@ItemDull`
/// given back its tag; lines joined with `\n`, slots left out.
#[must_use]
pub fn marked_text(text: &UiText) -> String {
    let mut out = String::new();
    let mut line_start = true;
    for run in &text.rich().runs {
        if !matches!(run.break_before, Break::None) && !out.is_empty() {
            out.push('\n');
            line_start = true;
        }
        let RunContent::Text(chars) = &run.content else {
            continue;
        };
        if chars.is_empty() {
            continue;
        }
        if line_start && run.style.colour.is_some_and(|c| DULL_COLOURS.contains(&c)) {
            out.push_str(DULL_TAG);
        }
        line_start = false;
        out.extend(chars);
    }
    out
}

/// One of the four texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Name,
    Complete,
    Description,
    Attribute,
}

/// `PendingAddToSell`: one item's texts on their way, in English.
#[derive(Debug)]
pub struct SellTexts {
    item: u32,
    asked: Vec<(Part, StringKey, Option<WireHandle>)>,
    landed: Vec<(Part, String)>,
}

impl SellTexts {
    /// Asks for `item`'s (id `id`) base name, complete name and
    /// description, and its requirement's attribute name (`attribute_name`,
    /// the attribute's string id), in English. `None` without a name.
    pub fn ask(
        service: &mut StringService,
        id: u32,
        item: &Item,
        tables: &dyn ItemTables,
        attribute_name: Option<u32>,
    ) -> Option<Self> {
        let name = item.high.as_ref()?.name.clone()?;
        let mut wires = vec![(Part::Name, name)];
        if let Some(c) = naming::coded_name_with(item, naming::flag::ALL, 0, tables) {
            wires.push((Part::Complete, c));
        }
        if let Some(d) = naming::coded_description(item, naming::flag::ALL, 0, 0, tables) {
            wires.push((Part::Description, d));
        }
        let mut asked: Vec<(Part, StringKey, Option<WireHandle>)> = wires
            .into_iter()
            .map(|(part, wire)| {
                let h = service.submit_wire(wire);
                (part, StringKey::Wire(h), Some(h))
            })
            .collect();
        if let Some(id) = attribute_name {
            asked.push((Part::Attribute, StringKey::Id(id), None));
        }
        for &(_, key, _) in &asked {
            if !service.request_in(key, Language::ENGLISH) {
                service.request_in(key, service.language());
            }
        }
        Some(Self {
            item: id,
            asked,
            landed: Vec::new(),
        })
    }

    /// The item asked for.
    #[must_use]
    pub const fn item(&self) -> u32 {
        self.item
    }

    /// Takes what landed (after `StringService::poll`).
    pub fn poll(&mut self, service: &mut StringService) {
        let keys: Vec<(Part, StringKey)> = self.asked.iter().map(|&(p, k, _)| (p, k)).collect();
        let landed = service.poll_in(|_, key| keys.iter().any(|&(_, k)| k == key));
        for (_, l) in landed {
            let Some(&(part, _)) = keys.iter().find(|&&(_, k)| k == l.key) else {
                continue;
            };
            if self.landed.iter().all(|(p, _)| *p != part) {
                let text = l.result.map_or_else(|_| String::new(), |t| marked_text(&t));
                self.landed.push((part, text));
            }
        }
    }

    /// Every text landed.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.asked
            .iter()
            .all(|(p, _, _)| self.landed.iter().any(|(q, _)| q == p))
    }

    fn text(&self, part: Part) -> &str {
        self.landed
            .iter()
            .find(|(p, _)| *p == part)
            .map_or("", |(_, t)| t.as_str())
    }

    /// `CheckPendingAddToSell`'s listing for `item` (`pre`: the map is in
    /// pre-Searing): name, description, weapon details, quantity, 5
    /// Platinum for 1. `None` until [`Self::ready`].
    #[must_use]
    pub fn listing(&self, item: &Item, pre: bool) -> Option<ShopEdit> {
        if !self.ready() {
            return None;
        }
        let f = facts(item);
        let name = item_name(f, self.text(Part::Complete), self.text(Part::Name));
        let description = item_description(f, self.text(Part::Description));
        let weapon = requirement(item).map(|(_, req)| WeaponDetails {
            attribute: self.text(Part::Attribute).to_owned(),
            requirement: req,
            inscribable: f.inscribable,
        });
        Some(ShopEdit::for_item(
            (&name, &description),
            weapon,
            pre,
            i32::from(item.quantity),
        ))
    }

    /// Lets the texts go.
    pub fn release(self, service: &mut StringService) {
        for (_, _, h) in self.asked {
            if let Some(h) = h {
                service.release(h);
            }
        }
    }
}

#[cfg(test)]
mod tests;
