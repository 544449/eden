//! GWToolbox's `EquipItem` hotkey kind
//! (`Windows/Hotkeys/HotkeyEquipItem.cpp` `Execute` 278–366), by bag slot;
//! or by item ([`EquipMatch`],
//! `HotkeyEquipItemAttributes::check`).
//! Its `IsEquippable` (231–261) is replaced by the client's own type test,
//! the client's can-equip test ([`equippable`]).
//!
//! `Execute` as written, one call per frame while `ongoing`:
//! 1. Not ongoing: the item at `bag` (1 Backpack … 5 Equipment Pack) slot
//!    `slot` (1–25), which must be an equippable type; it starts the 5 s
//!    clock, `last_try = 0`.
//! 2. `ongoing = false`; past 5000 ms: failed. The item gone or not
//!    equippable: failed. In an equipped bag: done.
//! 3. The player dead: failed. Knocked down or casting: wait (`ongoing`).
//!    No `model_state`: wait.
//! 4. 500 ms since the last try: idle or moving → `EquipItem`, else
//!    `Move(p->pos)` to clear the action. Either way the hotkey stops
//!    (`ongoing` is not set again), as written.
//!
//! **What Eden's agent feed carries**: dead (the status word), casting
//! (`casting::CastFeed::current`) and `model_state`: the agent flag word
//! (GWCA's `AgentLiving::model_state`), which Eden's animator keeps
//! (`agent_model::AgentAnimator::agent_flags`). GWCA's tests over it:
//! [`KNOCKED_DOWN`], [`IDLE`], [`MOVING`]. Without an animator for the player
//! (no drawn world) the word is unknown and the model-state checks are skipped
//! (OURS): the equip goes as before. `EquipBy::ITEM` finds the first item
//! [`EquipMatch::check`] accepts, in the equipped bag first, then Backpack …
//! Equipment Pack (`FindMatchingItem`); then step 1 as above. **OURS**: the
//! name is matched by its hash ([`crate::ui_strings::WireText::enc_name_hash`]
//! of the item's base name), never written out: a name can carry a character's.
//!
//! Source: behaviour transcribed from GWToolbox++. The `model_state` bits are
//! GWCA's.

use crate::eden_text::EdenText;
use crate::inventory::tools::type_can_equip;

/// `Execute`'s timeout, ms.
pub const TIMEOUT_MS: u64 = 5000;
/// Its retry spacing, ms.
pub const RETRY_MS: u64 = 500;
/// `Bag::Backpack` … `Bag::Equipment_Pack`.
pub const BAGS: std::ops::RangeInclusive<u8> = 1..=5;
/// A bag slot's range.
pub const SLOTS: std::ops::RangeInclusive<u8> = 1..=25;

/// `IsEquippable(item)` by its type, as the client decides it:
/// The client's can-equip test refuses type 0 and any type whose
/// equip mask is zero ([`type_can_equip`]).
/// The client's set, not GWToolbox's list (which left out 1, 6,
/// 25, 28 and 42); Eden never sends an equip the client would not.
#[must_use]
pub fn equippable(item_type: u8) -> bool {
    type_can_equip(item_type)
}

/// The most mod words a hotkey keeps (**OURS**;
/// the client's mod streams are far shorter).
pub const MAX_MODS: usize = 64;

/// `HotkeyEquipItemAttributes`' match: the
/// item's model id, its encoded name (by hash) and its mod struct.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EquipMatch {
    /// `model_id`.
    pub model_id: u32,
    /// The encoded name's hash (`enc_name`; 0: none).
    pub name_hash: u64,
    /// `mod_struct`, `mod_struct_size` words.
    pub mods: Vec<u32>,
}

impl EquipMatch {
    /// `check(item)`: the same model id, mod struct size and words, and
    /// encoded name.
    #[must_use]
    pub fn check(&self, model_id: u32, name_hash: u64, mods: &[u32]) -> bool {
        model_id == self.model_id && mods == self.mods.as_slice() && name_hash == self.name_hash
    }
}

/// GWCA `GetIsKnockedDown`: `model_state & 0x10`.
pub const KNOCKED_DOWN: u32 = 0x10;
/// GWCA `GetIsIdle`: `model_state & 0x4`.
pub const IDLE: u32 = 0x4;
/// GWCA `GetIsMoving`: `model_state & 0x8`.
pub const MOVING: u32 = 0x8;

/// What the frame knows of the item and the player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct Facts {
    /// The item is still known and of an equippable type.
    pub item_ok: bool,
    /// It sits in an equipped bag.
    pub equipped: bool,
    /// The controlled character is alive.
    pub alive: bool,
    /// It is casting.
    pub casting: bool,
    /// Its `model_state` (the animator's agent flags); `None`
    /// unknown.
    pub model_state: Option<u32>,
}

/// One running `EquipItem`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Try {
    /// The item.
    pub item: u32,
    started_ms: u64,
    last_try_ms: Option<u64>,
}

/// One frame's outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Call again next frame.
    Wait,
    /// Send `CtoS 48` for the item; the hotkey stops.
    Equip(u32),
    /// `GW::Agents::Move(p->pos)`, a walk to where the player
    /// stands to clear an attack or aftercast; the hotkey stops.
    Move,
    /// Stopped: equipped, or nothing more to do this press.
    Done,
    /// Stopped with GWToolbox's failure (logged, `show_error_on_failure`),
    /// in the UI's language.
    Failed(EdenText),
}

impl Try {
    /// Step 1's start for `item` at `now_ms`.
    #[must_use]
    pub const fn start(item: u32, now_ms: u64) -> Self {
        Self {
            item,
            started_ms: now_ms,
            last_try_ms: None,
        }
    }

    /// Steps 2–4 at `now_ms`.
    pub fn step(&mut self, now_ms: u64, facts: Facts) -> Step {
        if now_ms.saturating_sub(self.started_ms) > TIMEOUT_MS {
            return Step::Failed(EdenText::HotkeysMsgEquipFailed);
        }
        if !facts.item_ok {
            return Step::Failed(EdenText::HotkeysMsgEquipFailed);
        }
        if facts.equipped {
            return Step::Done;
        }
        if !facts.alive {
            return Step::Failed(EdenText::HotkeysMsgEquipSlotFailed);
        }
        let knocked = facts.model_state.is_some_and(|m| m & KNOCKED_DOWN != 0);
        if knocked || facts.casting || facts.model_state == Some(0) {
            return Step::Wait;
        }
        if self
            .last_try_ms
            .is_none_or(|t| now_ms.saturating_sub(t) > RETRY_MS)
        {
            self.last_try_ms = Some(now_ms);
            return match facts.model_state {
                Some(m) if m & (IDLE | MOVING) == 0 => Step::Move,
                _ => Step::Equip(self.item),
            };
        }
        Step::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::tools::item_type as ty;

    fn facts() -> Facts {
        Facts {
            item_ok: true,
            alive: true,
            ..Facts::default()
        }
    }

    /// Equip at once; wait while casting; equipped is done; dead, past 5 s or
    /// an item that cannot be equipped fails. Fails when the casting wait is
    /// dropped, or the hotkey sends an equip the client's can-equip test
    /// refuses.
    #[test]
    fn equip_waits_out_a_cast_and_stops_at_five_seconds() {
        let mut t = Try::start(9, 0);
        assert_eq!(t.step(0, facts()), Step::Equip(9));
        let mut t = Try::start(9, 0);
        let casting = Facts {
            casting: true,
            ..facts()
        };
        assert_eq!(t.step(100, casting), Step::Wait);
        assert_eq!(t.step(4_900, casting), Step::Wait);
        assert!(matches!(t.step(5_001, casting), Step::Failed(_)));
        let mut t = Try::start(9, 0);
        assert_eq!(
            t.step(
                10,
                Facts {
                    equipped: true,
                    ..facts()
                }
            ),
            Step::Done
        );
        assert!(matches!(
            t.step(
                10,
                Facts {
                    alive: false,
                    ..facts()
                }
            ),
            Step::Failed(_)
        ));
        assert!(equippable(ty::SWORD) && !equippable(ty::SALVAGE));
        // A type-0 item: the item check fails it, without an `EquipItem`.
        let mut t = Try::start(7, 0);
        let type_0 = Facts {
            item_ok: equippable(ty::SALVAGE),
            ..facts()
        };
        let step = t.step(0, type_0);
        assert!(matches!(step, Step::Failed(_)), "{step:?}");
    }

    /// Knocked down or a zero state waits; idle or moving
    /// equips; any other state walks in place. Fails without the knockdown
    /// wait.
    #[test]
    fn equip_reads_the_model_state() {
        let with = |m: u32| Facts {
            model_state: Some(m),
            ..facts()
        };
        let mut t = Try::start(9, 0);
        assert_eq!(t.step(0, with(0x450)), Step::Wait);
        assert_eq!(t.step(10, with(0)), Step::Wait);
        assert_eq!(t.step(20, with(IDLE)), Step::Equip(9));
        let mut t = Try::start(9, 0);
        assert_eq!(t.step(0, with(MOVING | 0x40)), Step::Equip(9));
        let mut t = Try::start(9, 0);
        assert_eq!(t.step(0, with(0x60)), Step::Move);
    }
}
