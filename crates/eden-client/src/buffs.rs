//! Buffs: who maintains which buff, and the `SkillUpkeep` list — maintained enchantments, their
//! icons, and what a click on one does.
//!
//! ```text
//! StoC 63/64 ──BuffEvent──> BuffStore::apply ──BuffBroadcast──> UpkeepList
//! press (time, position) ──DoubleClick (the OS)──> UpkeepList::mouse_down ──> UpkeepAction
//! ```
//!
//! | Module | What it is |
//! |---|---|
//! | [`store`] | the buffs each agent maintains, `StoC` 63/64 |
//! | [`upkeep`] | the upkeep window and its icons |
//! | [`input`] | the press on an upkeep icon and the OS double click |
//!
//! **Nothing is sent here**: a click returns [`UpkeepAction`]s and the composition root sends
//! them; each names the `CtoS` it maps to.
//!
//! The store keeps one entry per agent so the target side (the buff targets, `StoC` 65–68, the
//! `Effects` list) can be added beside `sources` later; it is not built here.

pub mod input;
pub mod store;
pub mod upkeep;

#[cfg(test)]
mod tests;

pub use crate::skill::SkillId;
pub use crate::world::AgentId;
pub use input::{DoubleClick, Press, UpkeepAction, UpkeepInput};
pub use store::{BuffBroadcast, BuffEvent, BuffSource, BuffStore};
pub use upkeep::{MouseDown, UpkeepIcon, UpkeepList};

/// A buff's id: the store's sort key and the handle every removal and the
/// drop (`CtoS 41`) name. Server-assigned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BuffId(pub u32);
