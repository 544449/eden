//! The walk's key down / key up: bound keys going down and up write
//! the walk's six flags, which [`crate::walk`]'s `Walker` reads every frame
//! as [`WalkKeys`].
//!
//! It does **not** poll keys. A press of an action sets its flag and clears
//! the opposite one; a release clears its flag and **re-asserts the opposite
//! one if any key bound to the opposite action is still down**.
//! Three consequences are kept:
//!
//! 1. the last press wins for turn and strafe — both held is never "cancel";
//! 2. releasing one of two keys bound to the same action stops it, though
//!    the other is still down (the release re-checks only the opposite);
//! 3. forward or backward cancels autorun; autorun cancels both.
//!
//! A release reaches the action its press reached, even if the binds changed
//! in between.
//!
//! **Double tap** (pref flag `0x42`, "Double tap forward to auto run,
//! backward to flip"): while it is on, a first forward or backward press arms a
//! 0.2 s timer (turning it off drops the pending taps). A second forward press
//! inside it is autorun = 1, forward = 0, backward = 0; a second backward press
//! is the reverse-direction stamp with the flags left as they are. A first
//! press is the plain press.
//!
//! # What is not here
//!
//! - Reverse direction (`0xb1`, and the double-tapped backward) stamps a
//!   time `WalkKeys` has no field for: consumed, nothing else.
//! - OS auto-repeat presses are dropped for the walk actions (this matters for
//!   autorun's toggle).

use std::time::{Duration, Instant};

use super::{KeyAction, KeyBinds, KeySlot, SLOT_COUNT, action};
use crate::walk::WalkKeys;

/// The double-tap window, 0.2 s.
pub const DOUBLE_TAP_WINDOW: Duration = Duration::from_millis(200);

/// The walk's key state: the keys held, the action each press reached, and
/// the six flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkInput {
    /// The action each held key's press reached; `None` for a key not held
    /// or held without an action.
    pressed: [Option<KeyAction>; SLOT_COUNT],
    /// Keys physically down.
    down: [bool; SLOT_COUNT],
    keys: WalkKeys,
    /// Whether double tap is on.
    double_tap: bool,
    /// The pending first taps (forward, backward): when each one's timer fires.
    taps: [Option<Instant>; 2],
}

impl Default for WalkInput {
    fn default() -> Self {
        Self {
            pressed: [None; SLOT_COUNT],
            down: [false; SLOT_COUNT],
            keys: WalkKeys::default(),
            double_tap: false,
            taps: [None; 2],
        }
    }
}

/// The pending-tap slot of a forward or backward press.
const TAP_FORWARD: usize = 0;
/// See [`TAP_FORWARD`].
const TAP_BACKWARD: usize = 1;

/// A walk action and its opposite (the key up's re-assert).
const OPPOSITES: [(KeyAction, KeyAction); 6] = [
    (action::MOVE_FORWARD, action::MOVE_BACKWARD),
    (action::MOVE_BACKWARD, action::MOVE_FORWARD),
    (action::TURN_LEFT, action::TURN_RIGHT),
    (action::TURN_RIGHT, action::TURN_LEFT),
    (action::STRAFE_LEFT, action::STRAFE_RIGHT),
    (action::STRAFE_RIGHT, action::STRAFE_LEFT),
];

impl WalkInput {
    /// The walk keys now.
    #[must_use]
    pub const fn keys(&self) -> WalkKeys {
        self.keys
    }

    /// Whether `slot` is down, as this input saw it.
    #[must_use]
    pub fn is_down(&self, slot: KeySlot) -> bool {
        self.down
            .get(usize::from(slot.code()))
            .copied()
            .unwrap_or(false)
    }

    /// Records `slot` down or up and nothing else: a key the walk does not
    /// get (`GameKeys`' debug camera) is still a key that is down.
    pub fn key_state(&mut self, slot: KeySlot, pressed: bool) {
        if let Some(down) = self.down.get_mut(usize::from(slot.code())) {
            *down = pressed;
        }
    }

    /// Turns double tap on or off (pref flag `0x42`): off also drops the
    /// pending taps.
    pub fn set_double_tap(&mut self, on: bool) {
        self.double_tap = on;
        if !on {
            self.taps = [None; 2];
        }
    }

    /// Takes the pending tap `slot` if its timer has not fired yet, else
    /// arms it: `true` = this press is the second tap.
    fn second_tap(&mut self, slot: usize) -> bool {
        let now = Instant::now();
        let Some(tap) = self.taps.get_mut(slot) else {
            return false;
        };
        if tap.is_some_and(|fires| now < fires) {
            *tap = None;
            true
        } else {
            *tap = now.checked_add(DOUBLE_TAP_WINDOW);
            false
        }
    }

    /// Autorun off and nothing else, as a ground click's walk and the removal
    /// of client control do.
    pub const fn stop_auto(&mut self) {
        self.keys.autorun = false;
    }

    /// Autorun turned over with no key (the mobile interface's button): what
    /// the Autorun key's press does.
    pub fn toggle_auto(&mut self) {
        self.walk_down(action::AUTORUN);
    }

    /// Stops the walk: every flag clears and no held key's release reaches
    /// an action. The keys down stay recorded.
    pub fn release(&mut self) {
        self.pressed = [None; SLOT_COUNT];
        self.keys = WalkKeys::default();
    }

    /// One key event: `slot` went down (`pressed`) or up, `repeat` an OS
    /// auto-repeat. Returns whether the walk consumed it.
    pub fn on_key(&mut self, slot: KeySlot, pressed: bool, repeat: bool, binds: &KeyBinds) -> bool {
        let i = usize::from(slot.code());
        self.key_state(slot, pressed);
        if pressed {
            let reached = binds.action(slot);
            if !repeat && let Some(held) = self.pressed.get_mut(i) {
                *held = reached;
            }
            match reached {
                Some(action) if !repeat => self.walk_down(action),
                Some(action) => is_walk(action),
                None => false,
            }
        } else {
            let reached = self.pressed.get_mut(i).and_then(Option::take);
            reached.is_some_and(|action| self.walk_up(action, binds))
        }
    }

    /// A key-down (`pressed`) or key-up of `action` itself, with no key
    /// (the pad's actions, OURS): the walk's key down / up for it. Returns
    /// whether the walk consumed it.
    pub fn on_action(&mut self, action: KeyAction, pressed: bool, binds: &KeyBinds) -> bool {
        if pressed {
            self.walk_down(action)
        } else {
            self.walk_up(action, binds)
        }
    }

    /// The walk's key down for `action`.
    fn walk_down(&mut self, action: KeyAction) -> bool {
        let second = match action {
            action::MOVE_FORWARD if self.double_tap => self.second_tap(TAP_FORWARD),
            action::MOVE_BACKWARD if self.double_tap => self.second_tap(TAP_BACKWARD),
            // Reverse direction kills a pending backward tap.
            action::REVERSE_DIRECTION => {
                if let Some(tap) = self.taps.get_mut(TAP_BACKWARD) {
                    *tap = None;
                }
                false
            }
            _ => false,
        };
        let k = &mut self.keys;
        match action {
            action::MOVE_FORWARD if second => {
                (k.autorun, k.forward, k.backward) = (true, false, false);
            }
            // The second backward tap is the reverse-direction stamp only.
            action::MOVE_BACKWARD if second => {}
            action::MOVE_FORWARD => (k.forward, k.backward, k.autorun) = (true, false, false),
            action::MOVE_BACKWARD => (k.backward, k.forward, k.autorun) = (true, false, false),
            action::TURN_LEFT => (k.turn_left, k.turn_right) = (true, false),
            action::TURN_RIGHT => (k.turn_right, k.turn_left) = (true, false),
            action::STRAFE_LEFT => (k.strafe_left, k.strafe_right) = (true, false),
            action::STRAFE_RIGHT => (k.strafe_right, k.strafe_left) = (true, false),
            action::AUTORUN => (k.autorun, k.forward, k.backward) = (!k.autorun, false, false),
            action::REVERSE_DIRECTION => {}
            _ => return false,
        }
        true
    }

    /// The walk's key up for `action`: its flag clears; the opposite is re-asserted
    /// when a key bound to it is down.
    fn walk_up(&mut self, released: KeyAction, binds: &KeyBinds) -> bool {
        let Some(&(_, opposite)) = OPPOSITES.iter().find(|(a, _)| *a == released) else {
            return is_walk(released);
        };
        let held = binds.keys_for(opposite).any(|slot| self.is_down(slot));
        let k = &mut self.keys;
        let (this, other) = match released {
            action::MOVE_FORWARD => (&mut k.forward, &mut k.backward),
            action::MOVE_BACKWARD => (&mut k.backward, &mut k.forward),
            action::TURN_LEFT => (&mut k.turn_left, &mut k.turn_right),
            action::TURN_RIGHT => (&mut k.turn_right, &mut k.turn_left),
            action::STRAFE_LEFT => (&mut k.strafe_left, &mut k.strafe_right),
            _ => (&mut k.strafe_right, &mut k.strafe_left),
        };
        *this = false;
        *other = held;
        true
    }
}

/// The eight ids the walk's key down consumes.
fn is_walk(action: KeyAction) -> bool {
    matches!(
        action,
        action::MOVE_FORWARD
            | action::MOVE_BACKWARD
            | action::TURN_LEFT
            | action::TURN_RIGHT
            | action::STRAFE_LEFT
            | action::STRAFE_RIGHT
            | action::AUTORUN
            | action::REVERSE_DIRECTION
    )
}
