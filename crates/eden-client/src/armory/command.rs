//! `/armory` (GWToolbox++ `ArmoryWindow.cpp` `CmdArmory`): a chat line that
//! previews a piece by its label, or resets the preview. It is a local command
//! — `chat::compose` keeps it off the wire.
//!
//! ```text
//! /armory "<label>" [d1] [d2] [d3] [d4] the piece, dye colour ids 0..=13; an omitted dye keeps the slot's
//! /armory No<Slot> the slot shown empty (NoHead … NoRightHand)
//! /armory reset back to the real equipment
//! ```
//!
//! Arguments split at spaces outside double quotes (GWToolbox's chat
//! commands take `CommandLineToArgvW`'s argv). `reset` is matched exactly, a
//! label case-insensitively (`TextUtils::Stricmp`), in
//! [`Catalog::find`]'s order. One difference: GWToolbox accepts dye `1`,
//! which is no dye colour id; Eden refuses it with the syntax line.

use eden_assets::composite::ITEM_COLOR_IDENTITY;

use super::{Catalog, DyeColor, EquipSlot, Slots};
use crate::inventory::ItemData;

/// The command's name.
pub const ARMORY_COMMAND: &str = "armory";
/// The argument that resets.
const RESET: &str = "reset";
/// GWToolbox's syntax warning, word for word.
pub const SYNTAX: &str = "Syntax: '/armory [armor_item_name] [dye1] [dye2] [dye3] [dye4]' \
                          (e.g. '/armory \"Elite Sunspear Raiment\"  2 1 10 4')";
/// The dyes a command can name.
const DYES: usize = 4;
/// Bits per dye in the colour word.
const DYE_BITS: u32 = 4;
/// One dye's nibble.
const NIBBLE: u16 = 0xF;

/// A parsed `/armory` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArmoryCommand {
    /// `/armory reset`.
    Reset,
    /// `/armory <label> [dyes]`: each `Some` replaces that dye.
    Preview {
        /// The label (or a `No…` slot name).
        label: String,
        /// The dyes given, in order.
        dyes: [Option<DyeColor>; DYES],
    },
}

/// What a command does to the preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmoryAction {
    /// Preview this item data (`Preview::apply`).
    Apply(ItemData),
    /// Show this slot empty.
    Clear(EquipSlot),
    /// Back to the real equipment.
    Reset,
}

/// Why a command does nothing (GWToolbox's two warnings).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ArmoryCommandError {
    /// No argument, or a dye that is not `0`, `2..=13`.
    #[error("{SYNTAX}")]
    Syntax,
    /// No piece by that label for this character.
    #[error("Failed to find armor item: {0}")]
    NotFound(String),
}

/// The arguments of a chat line: split at spaces outside double quotes,
/// the quotes dropped.
fn arguments(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            ' ' if !quoted => {
                if started {
                    out.push(std::mem::take(&mut current));
                }
                started = false;
            }
            _ => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

/// The command `typed` is, if it is `/armory` (`None` for any other line).
#[must_use]
pub fn parse(typed: &str) -> Option<Result<ArmoryCommand, ArmoryCommandError>> {
    let rest = typed.strip_prefix('/')?;
    let mut args = arguments(rest).into_iter();
    if args.next()? != ARMORY_COMMAND {
        return None;
    }
    let Some(label) = args.next() else {
        return Some(Err(ArmoryCommandError::Syntax));
    };
    if label == RESET {
        return Some(Ok(ArmoryCommand::Reset));
    }
    let mut dyes = [None; DYES];
    for (slot, arg) in dyes.iter_mut().zip(args) {
        let Some(dye) = arg.parse().ok().and_then(DyeColor::from_value) else {
            return Some(Err(ArmoryCommandError::Syntax));
        };
        *slot = Some(dye);
    }
    Some(Ok(ArmoryCommand::Preview { label, dyes }))
}

impl ArmoryCommand {
    /// What the command does for a character of `profession` whose
    /// effective slots are `drawn`: the piece starts from the dyes its slot
    /// shows now (GWToolbox copies the slot's `DyeInfo`), each given dye
    /// replacing one; a piece with no material is undyed
    /// (`armory::piece_data`).
    ///
    /// # Errors
    ///
    /// [`ArmoryCommandError::NotFound`] for an unknown label.
    pub fn resolve(
        &self,
        catalog: &Catalog,
        profession: u8,
        drawn: &Slots,
    ) -> Result<ArmoryAction, ArmoryCommandError> {
        let (label, dyes) = match self {
            Self::Reset => return Ok(ArmoryAction::Reset),
            Self::Preview { label, dyes } => (label, dyes),
        };
        if let Some(slot) = EquipSlot::ALL
            .into_iter()
            .find(|s| s.empty_label().eq_ignore_ascii_case(label))
        {
            return Ok(ArmoryAction::Clear(slot));
        }
        let piece = catalog
            .find(profession, label)
            .ok_or_else(|| ArmoryCommandError::NotFound(label.clone()))?;
        let worn = drawn.get(piece.kind.slot().index()).copied().flatten();
        let mut color = worn.filter(|d| d.material != 0).map_or(0, |d| d.color);
        for (dye, shift) in dyes.iter().zip((0..).step_by(DYE_BITS as usize)) {
            if let Some(dye) = dye {
                let mask = NIBBLE.checked_shl(shift).unwrap_or(0);
                let value = u16::from(dye.value()).checked_shl(shift).unwrap_or(0);
                color = (color & !mask) | value;
            }
        }
        Ok(ArmoryAction::Apply(ItemData {
            file_id: piece.model,
            item_type: piece.kind.item_type(),
            material: piece.material,
            color: if piece.material == 0 {
                ITEM_COLOR_IDENTITY
            } else {
                color
            },
            value: 0,
            flags: piece.flags,
        }))
    }
}
