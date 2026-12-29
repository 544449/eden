//! GWToolbox's merchant filters (`Modules/InventoryManager.cpp`
//! `OnAddItemToWindow` 892–906, `InventoryItem::IsHiddenFromMerchants`
//! 2742–2757, settings 2013–2015): on the merchant's Sell list
//! a row is not added
//! when a switch hides its item.
//!
//! `IsHiddenFromMerchants`, in its order:
//! - `hide_unsellable_items`: the item's value is 0;
//! - `hide_weapon_sets_and_customized_items`: GWCA's
//!   `customized` (written only by `314` (customize); cleared by the item's
//!   free, which a re-detail runs: `Item::customized`) or `equipped` (non-zero
//!   exactly while the item is in a weapon set;
//!   [`MerchantItem::in_weapon_set`]);
//! - the per-item list `hide_from_merchant_items`, by model id
//!   ([`HiddenItems`]), flagged from the item menu's "Hide this when
//!   selling" (`DrawItemContextMenu` 2531–2544: an item with a model id and
//!   a value);
//! - `hide_golds_from_merchant`: the rarity is gold (GWCA's `GetRarity`
//!   reads the name's colour, the item name's `<c=@ItemRare>`,
//!   [`crate::inventory::naming::rarity_colour`]).
//!
//! Eden differs: it reads "in a weapon set" from the set pairs (`327`), which
//! the low-detail add does not touch (Eden keeps the bit as it keeps the item's
//! place); the list keeps model ids only (GWToolbox stores each with its
//! decoded name for its settings list, which Eden does not draw: "Show this
//! when selling" on the item removes it).
//!
//! Source: behaviour transcribed from GWToolbox++ `InventoryManager.cpp` (`origin/dev` `090f4ef59`,
//! MIT). GWCA names are labels only.

use std::collections::BTreeSet;

use crate::inventory::Item;
use crate::inventory::naming::{colour, rarity_colour};

/// The merchant filter switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MerchantPrefs {
    /// `hide_unsellable_items` (off).
    pub unsellable: bool,
    /// `hide_weapon_sets_and_customized_items` (off).
    pub weapon_sets: bool,
    /// `hide_golds_from_merchant` (off).
    pub golds: bool,
}

/// What `IsHiddenFromMerchants` reads of one item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MerchantItem {
    /// The item's value.
    pub value: u32,
    /// `ItemData.flags` (GWCA's `interaction`).
    pub flags: u32,
    /// GWCA's `model_id`; 0 without high detail.
    pub model_id: u32,
    /// The item is customised.
    pub customized: bool,
    /// The item is a weapon set's.
    pub in_weapon_set: bool,
}

impl MerchantItem {
    /// `item`'s fields; `in_weapon_set` from the set pairs.
    #[must_use]
    pub fn of(item: &Item, in_weapon_set: bool) -> Self {
        Self {
            value: item.data.value,
            flags: item.data.flags,
            model_id: item.high.as_ref().map_or(0, |h| h.model_id),
            customized: item.customized,
            in_weapon_set,
        }
    }
}

impl MerchantPrefs {
    /// `IsHiddenFromMerchants`.
    #[must_use]
    pub fn hides(&self, item: &MerchantItem, hidden: &HiddenItems) -> bool {
        (self.unsellable && item.value == 0)
            || (self.weapon_sets && (item.customized || item.in_weapon_set))
            || hidden.contains(item.model_id)
            || (self.golds && is_gold(item.flags))
    }
}

/// GWCA `GetRarity == Gold`: the name's colour is `<c=@ItemRare>`.
#[must_use]
pub const fn is_gold(flags: u32) -> bool {
    rarity_colour(flags) == colour::ITEM_RARE
}

/// The most model ids the list keeps (a bound on the file).
pub const MAX_HIDDEN: usize = 4096;

/// `hide_from_merchant_items`: the model ids hidden from the Sell list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HiddenItems {
    models: BTreeSet<u32>,
}

impl HiddenItems {
    /// `hide_from_merchant_items.contains(model_id)`; model 0 never.
    #[must_use]
    pub fn contains(&self, model_id: u32) -> bool {
        model_id != 0 && self.models.contains(&model_id)
    }

    /// `DrawItemContextMenu`'s test for the row: a model id and a value.
    #[must_use]
    pub const fn can_flag(item: &MerchantItem) -> bool {
        item.model_id != 0 && item.value != 0
    }

    /// The row's press: "Hide this when selling" adds, "Show this when
    /// selling" removes. Returns whether the model is hidden now; a full
    /// list adds nothing.
    pub fn toggle(&mut self, model_id: u32) -> bool {
        if model_id == 0 {
            return false;
        }
        if !self.models.remove(&model_id) && self.models.len() < MAX_HIDDEN {
            self.models.insert(model_id);
        }
        self.models.contains(&model_id)
    }

    /// The list file's text: one decimal model id per line. A line that is
    /// not one (or 0) is skipped; at most [`MAX_HIDDEN`] are kept.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let models = text
            .lines()
            .filter_map(|l| l.trim().parse::<u32>().ok())
            .filter(|&m| m != 0)
            .take(MAX_HIDDEN)
            .collect();
        Self { models }
    }

    /// The list file's text.
    #[must_use]
    pub fn to_text(&self) -> String {
        self.models.iter().fold(String::new(), |mut out, m| {
            use std::fmt::Write as _;
            let _ = writeln!(out, "{m}");
            out
        })
    }
}
