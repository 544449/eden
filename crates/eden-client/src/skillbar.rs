//! The skillbar's client state and logic: the eight hotkey slots of every
//! agent's bar, their recharge, adrenaline and pending marks, what a press of
//! a slot or a key does, what the client refuses locally, and what it sends.
//!
//! The contract: state, `StoC` → state, `CtoS` out, over the bar's state,
//! recharge, adrenaline and icon, and its clicks, keys, target choice, refusal
//! set and edits. **Names are Eden's; behaviour is retail's.**
//!
//! Sans-IO, like [`crate::world`]: [`HotKeyState::apply`] takes one
//! [`SkillbarEvent`] — a decoded game-server message in neutral form, because
//! this crate has no `eden-network` edge — and reports what the client would
//! broadcast as [`UiEvent`]s. A press goes through [`press`] (the slot's
//! decision tree, a pure function) and [`order`] (target choice and the
//! client's whole refusal set), and comes out as a [`SkillbarCommand`]: a
//! neutral `CtoS` value the composition root encodes. **Nothing here sends**.
//!
//! # What is the client's and what is not
//!
//! - **Recharge is client-predicted from a server-seeded deadline**:
//!   the server sends seconds, the client stores an
//!   absolute local-clock deadline, and [`Slot::remaining_ms`] holds the last
//!   millisecond open until `230 SkillRechargeComplete` arrives.
//! - **Adrenaline is server-driven**; the one client rule is the display
//!   latch at the agent view's sequence point ([`HotKeyState::sequence_point`]).
//! - **The refusal set is exactly the client's**: map, dead, empty, recharging, campaign, skill
//!   type. No energy, range, knockdown or adrenaline check — retail sends those and the server
//!   refuses.
//! - **Fire on press, no repeat, no queue, no right-click**: a key-down
//!   repeat is dropped ([`keys`]), and every press runs the gates and sends.
//!
//! # Input bounds
//!
//! The input is already decoded. **Minimum input**: none; an empty state has no
//! bars. **Maximum allocation**: [`MAX_BARS`] bars (Eden's bound), each with at
//! most [`MAX_PENDING`] pending keys, and [`MAX_LATCHES`] queued adrenaline
//! latches. **Invalid input**: a value the client refuses (a hotkey past 7, a
//! zero skill where one is required, a negative or NaN recharge) is refused as
//! [`SkillbarError::Malformed`] and changes nothing.

mod command;
pub mod data;
pub mod edit;
mod event;
pub mod keys;
pub mod order;
pub mod press;
mod rows;
pub mod sealed;
pub mod state;
pub mod view;

pub use command::SkillbarCommand;
pub use data::{SkillId, SkillRow, SkillRows};
pub use event::{SkillbarEvent, UiEvent};
pub use rows::slot_tip_description;
pub use state::{ApplyContext, HotKeyBar, HotKeyState, Slot};

/// The slots of one bar; one copy, in `eden-orders`.
pub use eden_orders::HOT_KEYS;

/// `HOT_KEYS` as the index type the wire carries.
pub const HOT_KEYS_U8: u8 = 8;

/// The prioritised slot when no slot is prioritised.
pub const NO_PRIORITY: u8 = 8;

/// Eden's bound on bars kept at once.
pub const MAX_BARS: usize = 256;

/// Eden's bound on one bar's pending keys.
pub const MAX_PENDING: usize = 64;

/// Eden's bound on queued adrenaline latches.
pub const MAX_LATCHES: usize = 1024;

/// The map's instance type. Every skill path compares with 0 and 1 only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapKind {
    /// `0`: an outpost or town.
    Outpost,
    /// `1`: an explorable instance.
    Explorable,
    /// Any other value, as sent.
    Other(u32),
}

impl MapKind {
    /// From the message's value.
    #[must_use]
    pub const fn from_wire(value: u32) -> Self {
        match value {
            0 => Self::Outpost,
            1 => Self::Explorable,
            other => Self::Other(other),
        }
    }
}

/// What an event is refused for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SkillbarError {
    /// A value the client refuses; nothing changed.
    #[error("malformed {0} message")]
    Malformed(&'static str),
    /// Past an Eden bound ([`MAX_BARS`], [`MAX_PENDING`], [`MAX_LATCHES`]).
    #[error("skillbar capacity reached: {0}")]
    Capacity(&'static str),
}

#[cfg(test)]
mod tests;
