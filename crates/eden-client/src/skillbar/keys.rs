//! The keyboard path: the bound actions
//! `UseSkill1..8` and the seven heroes' skill keys, the alert (Ctrl) and
//! suppress-actions modifiers, and the key badge.
//!
//! - **A key casts directly**, unlike a press on the slot: it never opens the
//!   skills window, never sends the outpost alert, and in an outpost does
//!   nothing (the order path's map gate).
//! - **A held key does not re-fire**: a key-down repeat is dropped
//!   ([`key_down`]).
//! - The modifiers are **bound actions** read through the key table, not raw
//!   keys: Ctrl is whatever is bound to `0x94`.
//!
//! Binds come from the config ([`crate::keybinds::KeyBinds`]), never authored.

use super::press::style;
use super::{HOT_KEYS_U8, MapKind};
use crate::keybinds::{KeyAction, KeyBinds, KeySlot};

/// The alert key (GWCA `ShowTargets`; Ctrl by default).
pub const ALERT: KeyAction = KeyAction(0x94);
/// "Suppress actions".
pub const SUPPRESS_ACTIONS: KeyAction = KeyAction(0xD0);
/// `UseSkill1`; `UseSkill1 + i` is slot `i`.
pub const USE_SKILL_FIRST: u16 = 0xA4;
/// The first action of each hero's eight skill keys (heroes 0..=6).
pub const HERO_SKILL_FIRST: [u16; 7] = [0xE5, 0xED, 0xF5, 0x106, 0x10E, 0x116, 0x11E];

/// A skill key's meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillKey {
    /// `UseSkill{hot_key + 1}`: casts the controlled agent's slot.
    Player {
        /// The slot.
        hot_key: u8,
    },
    /// A hero's skill key.
    Hero {
        /// The active hero's index, 0..=6.
        hero: u8,
        /// The slot.
        hot_key: u8,
    },
}

/// The slot `action` names within a run of eight starting at `first`.
fn in_run(action: KeyAction, first: u16) -> Option<u8> {
    let offset = action.0.checked_sub(first)?;
    u8::try_from(offset).ok().filter(|&i| i < HOT_KEYS_U8)
}

/// What a bound action means to the skillbar, if anything.
#[must_use]
pub fn skill_key(action: KeyAction) -> Option<SkillKey> {
    if let Some(hot_key) = in_run(action, USE_SKILL_FIRST) {
        return Some(SkillKey::Player { hot_key });
    }
    HERO_SKILL_FIRST
        .iter()
        .zip(0u8..)
        .find_map(|(&first, hero)| {
            in_run(action, first).map(|hot_key| SkillKey::Hero { hero, hot_key })
        })
}

/// A key-down: a repeat is dropped.
#[must_use]
pub fn key_down(action: KeyAction, repeat: bool) -> Option<SkillKey> {
    if repeat { None } else { skill_key(action) }
}

/// Whether any key bound to `action` is down.
pub fn action_held(binds: &KeyBinds, action: KeyAction, is_down: impl Fn(KeySlot) -> bool) -> bool {
    binds.keys_for(action).any(is_down)
}

/// Whether an alert may be sent: not an observer, and a key bound to [`ALERT`]
/// is down.
pub fn alert_held(binds: &KeyBinds, observer: bool, is_down: impl Fn(KeySlot) -> bool) -> bool {
    !observer && action_held(binds, ALERT, is_down)
}

/// What a hero skill key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroKey {
    /// Suppress-actions held: `CommandHotKeyDisableAi`.
    DisableAi,
    /// Explorable: unprioritize if this slot is prioritised, else prioritize it
    /// on the current target.
    TogglePriority,
}

/// A hero skill key, once the hero is found: requires a skill in the slot.
#[must_use]
pub const fn hero_key(has_skill: bool, suppress_held: bool, map: MapKind) -> Option<HeroKey> {
    if !has_skill {
        None
    } else if suppress_held {
        Some(HeroKey::DisableAi)
    } else if matches!(map, MapKind::Explorable) {
        Some(HeroKey::TogglePriority)
    } else {
        None
    }
}

/// The key badge's action: `UseSkill` for the slot when the slot may cast and is the
/// controlled agent's; hero bars and the skills window get none.
#[must_use]
pub fn key_badge(slot_style: u32, controlled: bool, hot_key: u8) -> Option<KeyAction> {
    (slot_style & style::CAST != 0
        && slot_style & style::BACKGROUND == 0
        && controlled
        && hot_key < HOT_KEYS_U8)
        .then(|| KeyAction(USE_SKILL_FIRST.saturating_add(u16::from(hot_key))))
}
