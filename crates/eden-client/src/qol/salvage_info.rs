//! GWToolbox's salvage materials on the item
//! tip (`Modules/ItemTooltipModule.cpp` `AppendSalvageInfo` 137–175; switch
//! `show_salvage_info` 49, on; called from `OnGetItemDescription` 357).
//!
//! | GWToolbox / GWCA | Eden |
//! |---|---|
//! | `item->IsSalvagable(false)` with a name (`*item->name_enc`) | [`salvage_info`]: `inventory::tools::is_salvageable`, the base name |
//! | `GetItemFormula(item)`, `material_cost_count`, `material_cost_buffer[i].material` | `vendor::craft::formula_of` + `formula_def`: the item's formula's def row (Assumed: GWCA's `ItemFormula` `{h0000, gold, skill points, count, buffer}` is the formula row's first 20 bytes) |
//! | `GetMaterialInfo(material)->enc_name` | [`ElementTable::name`]: the element def (the client's element table), the id in the element's coded name |
//! | `material_id > MaterialSlot::Feather`: rare, else common | [`is_rare`] |
//! | a material without a name is left out; nothing named, no section | [`salvage_info`] |
//!
//! The element table is the client's 42 element rows, committed: each row's
//! name id, by element (row 0: `0x9df`). The rows' other two words (flags and
//! a sort order) are not used here.
//!
//! Not built here: `show_trader_value_for_mats` (off; the trader price
//! fetch). The ground item's name tag: [`super::item_tag`].
//!
//! Source: behaviour transcribed from GWToolbox++ `ItemTooltipModule.cpp` (`origin/dev`) and GWCA
//! `Item.h` / `Constants.h`; the table is the client's. GWCA values remain: [`FEATHER`] (GWCA
//! `MaterialSlot`) and the `ItemFormula` layout (assumed).

use std::sync::LazyLock;

use crate::inventory::Item;
use crate::inventory::tools::is_salvageable;
use crate::vendor::craft::{self, FormulaDef};

/// GWCA's `MaterialSlot::Feather`: the last common material
/// (`AppendSalvageInfo` 149).
pub const FEATHER: u32 = 11;

/// The client's element names, by element.
const ELEMENT_NAMES: [u32; 42] = [
    0x9df,
    0x9fa,
    0x9f2,
    0x9ff,
    0xa00,
    0x9e3,
    0x9f7,
    0x9f8,
    0xa01,
    0x9e7,
    0x9ec,
    0x9eb,
    0x9f3,
    0x9e4,
    0x9e5,
    0x9e6,
    0x9e8,
    0x9fb,
    0x9fc,
    0x9e1,
    0x9e9,
    0x9ea,
    0x9ef,
    0x9f0,
    0x9ed,
    0x9ee,
    0x9e0,
    0x9f9,
    0x9e2,
    0x9f1,
    0x9f4,
    0x9f5,
    0x9f6,
    0x9fd,
    0x9fe,
    0xa02,
    0x6be8,
    0x6be9,
    0x0001_4f22,
    0x0001_4f28,
    0x0001_4f25,
    0x0001_3b6b,
];

/// Material names by element id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementTable {
    names: Vec<u32>,
}

impl ElementTable {
    /// The client's table.
    #[must_use]
    pub fn client() -> &'static Self {
        static CLIENT: LazyLock<ElementTable> =
            LazyLock::new(|| ElementTable::from_names(ELEMENT_NAMES.to_vec()));
        &CLIENT
    }

    /// The table from names (tests).
    #[must_use]
    pub const fn from_names(names: Vec<u32>) -> Self {
        Self { names }
    }

    /// `element`'s name id (of its coded name), `None` past the table.
    #[must_use]
    pub fn name(&self, element: u32) -> Option<u32> {
        self.names.get(usize::try_from(element).ok()?).copied()
    }

    /// How many rows.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.names.len()
    }

    /// No rows.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// `element`'s name id from the client's table.
#[must_use]
pub fn element_name(element: u32) -> Option<u32> {
    ElementTable::client().name(element)
}

/// `AppendSalvageInfo`'s two lists: the materials' name ids, in the
/// formula's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SalvageInfo {
    /// "Common Materials: …".
    pub common: Vec<u32>,
    /// "Rare Materials: …".
    pub rare: Vec<u32>,
}

/// `material_id > MaterialSlot::Feather` (`AppendSalvageInfo` 149).
#[must_use]
pub const fn is_rare(element: u32) -> bool {
    element > FEATHER
}

/// `AppendSalvageInfo` for `item` with its formula row `def` and the
/// material names `name`: `None` when the item is not salvageable or has
/// no name, its formula has no materials, or none of them is named.
#[must_use]
pub fn salvage_info(
    item: &Item,
    def: Option<&FormulaDef>,
    name: impl Fn(u32) -> Option<u32>,
) -> Option<SalvageInfo> {
    let named = item
        .high
        .as_ref()
        .and_then(|h| h.name.as_ref())
        .is_some_and(|n| {
            n.units()
                .first()
                .is_some_and(|&u| u != eden_text::TERM_FINAL)
        });
    if !(named && is_salvageable(item)) {
        return None;
    }
    let def = def.filter(|d| !d.materials.is_empty())?;
    let mut info = SalvageInfo::default();
    for m in &def.materials {
        let Some(id) = name(m.element) else {
            continue;
        };
        if is_rare(m.element) {
            info.rare.push(id);
        } else {
            info.common.push(id);
        }
    }
    (!(info.common.is_empty() && info.rare.is_empty())).then_some(info)
}

/// [`salvage_info`] from the loaded formula and element tables.
#[must_use]
pub fn of_item(item: &Item) -> Option<SalvageInfo> {
    let def = craft::formula_of(item).and_then(craft::formula_def);
    salvage_info(item, def, element_name)
}

#[cfg(test)]
mod tests;
