//! The title messages (`StoC` 243–246): the title tiers, the players' titles
//! and their displayed tiers. Carried with
//! the inventory feed ([`super::ItemMessage::Title`]). Field order is the recv
//! table's:
//!
//! - `243` `(tier, title tier, name)`: title tier `tier` `= {flags, rank, name}`.
//! - `244` `(player, tier)`: `player`'s displayed tier.
//! - `245` `(title, points)`: a known title's points.
//! - `246` `(title, title inventory, progress, name)`: the whole row (nine
//!   words, two strings).
//!
//! Text fields are encoded strings, as the wire has them.

use super::wire::{Value, text, u};
use super::{EncodedText, Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// The title inventory row: the nine words `246` carries, by what
/// the title window shows of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TitleInv {
    /// Bit 0 a per-mille track (progress max 1000), `& 3 == 2` an "x of y"
    /// count.
    pub flags: u32,
    /// The points (the title list shows titles with any).
    pub points: u32,
    /// The current tier (a `243` row).
    pub tier: u32,
    /// The current tier's points.
    pub tier_points: u32,
    /// The row's list flags.
    pub list_flags: u32,
    /// Not shown by the row.
    pub field_14: u32,
    /// The next tier's points; `u32::MAX` at the top.
    pub next_points: u32,
    /// Not shown by the row.
    pub field_1c: u32,
    /// The lowest tier that may be displayed (the check shows when this ≤
    /// [`Self::tier`]).
    pub display_tier: u32,
}

/// One title message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TitleMessage {
    /// `243 TitleTier`: one tier row.
    Tier {
        /// The tier id.
        tier: u32,
        /// Bit 0 a tenths rank (`x.y`).
        flags: u32,
        /// The rank; 0 shows the title's own name.
        rank: u32,
        /// The tier's name.
        name: EncodedText,
    },
    /// `244 TitleTierSelected`: `player`'s displayed tier (0: none).
    TierSelected {
        /// The player number.
        player: u16,
        /// The tier.
        tier: u32,
    },
    /// `245 TitleUpdateFast`: a known title's points.
    UpdateFast {
        /// The title id.
        title: u32,
        /// The points.
        points: u32,
    },
    /// `246 TitleUpdateFull`: a title's whole row.
    UpdateFull {
        /// The title id.
        title: u32,
        /// The nine words.
        inv: TitleInv,
        /// The progress text.
        progress: EncodedText,
        /// The name (its length marks the title known, `UpdateFast`).
        name: EncodedText,
    },
}

impl TitleMessage {
    /// The message `named` is, if it is one of these.
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        let t = |r: &mut Reader<'_, '_>| r.units().map(EncodedText);
        Ok(Some(match named {
            S::TitleTier => Self::Tier {
                tier: r.u32()?,
                flags: r.u32()?,
                rank: r.u32()?,
                name: t(r)?,
            },
            S::TitleTierSelected => Self::TierSelected {
                player: r.u16()?,
                tier: r.u32()?,
            },
            S::TitleUpdateFast => Self::UpdateFast {
                title: r.u32()?,
                points: r.u32()?,
            },
            S::TitleUpdateFull => Self::UpdateFull {
                title: r.u32()?,
                inv: TitleInv {
                    flags: r.u32()?,
                    points: r.u32()?,
                    tier: r.u32()?,
                    tier_points: r.u32()?,
                    list_flags: r.u32()?,
                    field_14: r.u32()?,
                    next_points: r.u32()?,
                    field_1c: r.u32()?,
                    display_tier: r.u32()?,
                },
                progress: t(r)?,
                name: t(r)?,
            },
            _ => return Ok(None),
        }))
    }

    /// The opcode and field values ([`super::GameMessage::to_wire`]).
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        match self {
            Self::Tier {
                tier,
                flags,
                rank,
                name,
            } => (
                S::TitleTier,
                vec![u(*tier), u(*flags), u(*rank), text(&name.0)],
            ),
            Self::TierSelected { player, tier } => {
                (S::TitleTierSelected, vec![u(*player), u(*tier)])
            }
            Self::UpdateFast { title, points } => (S::TitleUpdateFast, vec![u(*title), u(*points)]),
            Self::UpdateFull {
                title,
                inv,
                progress,
                name,
            } => (
                S::TitleUpdateFull,
                vec![
                    u(*title),
                    u(inv.flags),
                    u(inv.points),
                    u(inv.tier),
                    u(inv.tier_points),
                    u(inv.list_flags),
                    u(inv.field_14),
                    u(inv.next_points),
                    u(inv.field_1c),
                    u(inv.display_tier),
                    text(&progress.0),
                    text(&name.0),
                ],
            ),
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
