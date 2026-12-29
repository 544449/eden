//! The Armory's preview: a per-slot override over the controlled
//! character's real equipment, drawn and never sent.
//!
//! GWToolbox writes the previewed pieces into the client's `NPCEquipment`
//! and hooks `EquipItem` / `RemoveItem` to keep a copy of the originals
//! (`ArmoryWindow.cpp` `SetArmorItem`, `OnEquipItem`, `Reset`). Eden keeps
//! the real equipment untouched and holds the preview beside it, so:
//!
//! - **Reset** is dropping every override ([`Preview::reset`]);
//! - **"originals follow real equips"** is a real change to a slot dropping
//!   that slot's override ([`Preview::real_changed`]; GWToolbox's
//!   `OnEquipItem` draws the real item in that slot too);
//! - the **costume expansion** and GWToolbox's `RevertCostumePieces` are not
//!   here at all: the dresser applies the client's own override from the
//!   effective slots 7 and 8 every time (`agent_model::dress`), so taking a
//!   costume off shows the body underneath, real or previewed.
//!
//! What [`Preview::apply`] does keep is GWToolbox's clearing rules: a
//! two-handed weapon empties the off-hand, any weapon over a two-handed one
//! empties the weapon hand, a headpiece empties the costume head, and a body
//! piece that is no costume's empties the costume body.
//!
//! **Nothing here can send**: it holds item data and answers questions about
//! it; no type in this module names a connection or a command.

use eden_assets::composite::{ITEM_COLOR_IDENTITY, WornPiece};

use super::{
    ARMOR_FLAGS, Catalog, CostumeSets, DyeColor, EQUIP_SLOTS, EquipSlot, Piece, PieceKind,
    piece_color,
};
use crate::agent_model::dress::dressed_pieces;
use crate::inventory::ItemData;

/// The effective equipment: per slot, the item data drawn (`None` empty).
pub type Slots = [Option<ItemData>; EQUIP_SLOTS];

/// The item data a piece is previewed with: its model, type, material and
/// flags, and `dyes` as its colour word ([`piece_color`]). A piece without a
/// material (a derived one) takes the packed identity colour, undyed: with
/// material 0 the client reads the word as a packed `ColorShift`
/// (`eden_assets::composite::dye`), not as dyes.
#[must_use]
pub fn piece_data(piece: &Piece, dyes: [DyeColor; 4]) -> ItemData {
    ItemData {
        file_id: piece.model,
        item_type: piece.kind.item_type(),
        material: piece.material,
        color: if piece.material == 0 {
            ITEM_COLOR_IDENTITY
        } else {
            piece_color(piece.kind, dyes)
        },
        value: 0,
        flags: piece.flags,
    }
}

/// The override (module docs). `Some` with file id 0 is a slot emptied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    slots: [Option<ItemData>; EQUIP_SLOTS],
    /// The restyled appearance word (`super::style`); `None` the server's.
    appearance: Option<u32>,
}

/// An emptied slot.
const EMPTIED: ItemData = ItemData {
    file_id: 0,
    item_type: 0,
    material: 0,
    color: 0,
    value: 0,
    flags: 0,
};

impl Preview {
    /// Whether any slot is overridden.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.appearance.is_some() || self.slots.iter().any(Option::is_some)
    }

    /// Draws the character with appearance `word` (`super::style`).
    pub fn restyle(&mut self, word: u32) {
        self.appearance = Some(word);
    }

    /// The appearance drawn: the restyle, else `real`.
    #[must_use]
    pub fn appearance(&self, real: u32) -> u32 {
        self.appearance.unwrap_or(real)
    }

    /// `slot`'s override: `None` shows the real item, `Some` with file id 0
    /// an emptied slot.
    #[must_use]
    pub fn slot(&self, slot: EquipSlot) -> Option<ItemData> {
        self.slots.get(slot.index()).copied().flatten()
    }

    fn set(&mut self, slot: EquipSlot, data: ItemData) {
        if let Some(held) = self.slots.get_mut(slot.index()) {
            *held = Some(data);
        }
    }

    /// Shows `slot` empty (GWToolbox's "None" button, `/armory No…`).
    pub fn clear(&mut self, slot: EquipSlot) {
        self.set(slot, EMPTIED);
    }

    /// Previews `piece` over `drawn`, the effective slots now
    /// ([`Preview::effective`]), with GWToolbox's clearing rules (module
    /// docs). File id 0 empties the piece's slot. `false` (nothing changed)
    /// for an item type the Armory does not handle.
    pub fn apply(&mut self, piece: ItemData, drawn: &Slots, costumes: &CostumeSets) -> bool {
        let Some(kind) = PieceKind::from_item_type(piece.item_type) else {
            return false;
        };
        let slot = kind.slot();
        if piece.file_id == 0 {
            self.clear(slot);
            return true;
        }
        if kind.is_weapon() {
            if kind.is_two_handed() {
                self.clear(EquipSlot::LeftHand);
            }
            let held = drawn
                .get(EquipSlot::RightHand.index())
                .copied()
                .flatten()
                .and_then(|d| PieceKind::from_item_type(d.item_type));
            if held.is_some_and(PieceKind::is_two_handed) {
                self.clear(EquipSlot::RightHand);
            }
        }
        if slot == EquipSlot::Head {
            self.clear(EquipSlot::CostumeHead);
        }
        if EquipSlot::BODY.contains(&slot) && !costumes.contains_body_piece(piece.file_id) {
            self.clear(EquipSlot::CostumeBody);
        }
        self.set(slot, piece);
        true
    }

    /// Every slot back to the real equipment and the server's appearance
    /// (GWToolbox `Reset`; also on a map change).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The real item in `slot` changed: the real one shows from now on.
    pub fn real_changed(&mut self, slot: EquipSlot) {
        if let Some(held) = self.slots.get_mut(slot.index()) {
            *held = None;
        }
    }

    /// The effective slots: `real` with the overrides on top.
    #[must_use]
    pub fn effective(&self, real: &Slots) -> Slots {
        let mut out = *real;
        for (slot, held) in out.iter_mut().zip(&self.slots) {
            if let Some(data) = held {
                *slot = (data.file_id != 0).then_some(*data);
            }
        }
        out
    }
}

/// The pieces a synthetic player (`EDEN_AGENTS`: worn pieces, no equip
/// slots) wears with `pieces` previewed over it, in order: each worn piece
/// `catalog` knows goes in its kind's slot as the real equipment, the rest
/// are kept as they are, after the dressed slots.
#[must_use]
pub fn preview_worn(
    worn: &[WornPiece],
    profession: u8,
    pieces: &[ItemData],
    catalog: &Catalog,
    costumes: &CostumeSets,
) -> Vec<WornPiece> {
    let mut real: Slots = [None; EQUIP_SLOTS];
    let mut kept = Vec::new();
    for w in worn {
        let known = catalog
            .pieces()
            .iter()
            .find(|p| p.model == u32::from(w.item_id));
        let slot = known.and_then(|p| real.get_mut(p.kind.slot().index()));
        match (known, slot) {
            (Some(p), Some(slot)) => {
                // No dye is the packed identity (`piece_data`'s reading).
                let (material, color) = w
                    .dye
                    .map_or((0, ITEM_COLOR_IDENTITY), |d| (d.material, d.color));
                *slot = Some(ItemData {
                    file_id: u32::from(w.item_id),
                    item_type: p.kind.item_type(),
                    material,
                    color,
                    value: 0,
                    flags: ARMOR_FLAGS,
                });
            }
            _ => kept.push(*w),
        }
    }
    let mut preview = Preview::default();
    for &piece in pieces {
        let drawn = preview.effective(&real);
        preview.apply(piece, &drawn, costumes);
    }
    let mut out = dressed_pieces(&preview.effective(&real), profession, costumes);
    out.extend(kept);
    out
}
