//! The pad's bindings — what the client's gamepad turns a
//! button into. Pure: no device, no UI.
//!
//! | Client | Here |
//! |---|---|
//! | The action mapping: A → 1, B → 2, D-left / right / up / down → 3 / 4 / 5 / 6, offered to the UI first | [`ui_action`] |
//! | The gamepad mappings `(set, 21, …)` set up with the UI (three tables) | [`DEFAULT_SETS`] |
//! | The gamepad modifier key bindings `(3, {0, 0x133, 0x134})` | [`MODIFIER_KEYS`] |
//! | The button down: a button whose set-0 key is a modifier key sends it whatever set is active; else the active set's: a key alone → its key down now; a tap/hold pair → pending | [`GamepadBinds::down`] |
//! | The gamepad's update: a pending press held past 249 ms → key down `hold` | [`GamepadBinds::advance`] |
//! | The button up: the active key's up; a pending press released before 251 ms → key down and up of `tap` | [`GamepadBinds::up`] |
//! | The key-down / key-up consume check: `0x133` → modifier 1, `0x134` → 2: pushed on down, popped on up; in toggle mode (pref flag `0x5d`) not popped on up | [`GamepadBinds::modifier`] |
//!
//! In toggle mode the consume check takes the stack's
//! top, clears the modifier stack, and pushes the key's set unless it was
//! that top: a second press of the active modifier turns it off, and any
//! modifier press leaves at most one set on. **Not modelled:** a frame's local button overrides (
//! the cursor's hover) and the mapping-set flag that suppresses the UI
//! action.

use super::KeyAction;

/// The bindings per set (bits 0..=20).
pub const BUTTONS: usize = 21;
/// The modifier sets.
pub const SETS: usize = 3;
/// A press held this long or more is a hold (the gamepad's update: `> 249`).
pub const HOLD_MS: u32 = 250;
/// The modifier key of each set (`0`: none).
pub const MODIFIER_KEYS: [u16; SETS] = [0, 0x133, 0x134];

/// One button's binding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Binding {
    /// The action sent while the button is down (when `tap` and `hold` are both
    /// 0).
    pub key: u16,
    /// The action a short press sends.
    pub tap: u16,
    /// The action a long press holds.
    pub hold: u16,
}

const fn one(key: u16) -> Binding {
    Binding {
        key,
        tap: 0,
        hold: 0,
    }
}

const fn tap_hold(tap: u16, hold: u16) -> Binding {
    Binding { key: 0, tap, hold }
}

const NONE: Binding = one(0);

/// A set with `rows` bound and every other button [`NONE`].
#[allow(
    clippy::indexing_slicing,
    reason = "only evaluated at compile time: a button past the set fails the build"
)]
const fn set(rows: &[(usize, Binding)]) -> [Binding; BUTTONS] {
    let mut out = [NONE; BUTTONS];
    let mut rest = rows;
    while let [(button, binding), tail @ ..] = rest {
        out[*button] = *binding;
        rest = tail;
    }
    out
}

/// The three tables, by set then button bit.
pub type PadSets = [[Binding; BUTTONS]; SETS];

/// The client's three default tables, by button bit (`eden_platform`'s
/// `gamepad::button`: 1 A, 2 B, 3 X, 4 Y, 5 Start, 6 Back, 7 LB, 8 RB, 9 LT,
/// 10 RT, 11 LS, 12 RS, 13 D-down, 14 D-left, 15 D-up, 16 D-right).
pub const DEFAULT_SETS: PadSets = [
    set(&[
        (1, one(0x80)),
        (2, one(0x12e)),
        (3, one(0x137)),
        (4, one(0x135)),
        (5, one(0x12f)),
        (6, one(0x8c)),
        (7, tap_hold(0x132, 0x93)),
        (8, tap_hold(0x131, 0x93)),
        (9, one(0x133)),
        (10, one(0x134)),
        (11, one(0xb7)),
        (12, one(0x138)),
        (13, tap_hold(0xca, 0xbc)),
        (14, one(0x130)),
        (15, tap_hold(0xcb, 0xa0)),
        (16, one(0x13d)),
    ]),
    set(&[
        (1, one(0xa4)),
        (2, one(0xa5)),
        (3, one(0xa6)),
        (4, one(0xa7)),
        (5, one(0x88)),
        (6, one(0xa1)),
        (11, one(0xb7)),
        (12, one(0xcf)),
        (13, tap_hold(0x9f, 0)),
        (14, one(0x13c)),
        (15, tap_hold(0xa0, 0xfd)),
        (16, one(0x13b)),
    ]),
    set(&[
        (1, one(0xa8)),
        (2, one(0xa9)),
        (3, one(0xaa)),
        (4, one(0xab)),
        (11, one(0xb7)),
        (12, one(0xce)),
        (13, one(0x136)),
        (14, one(0xb6)),
        (15, one(0x8e)),
        (16, one(0x8f)),
    ]),
];

/// The UI action a button offers first (`None`: none).
#[must_use]
pub const fn ui_action(button: u8) -> Option<u8> {
    match button {
        1 => Some(1),
        2 => Some(2),
        13 => Some(6),
        14 => Some(3),
        15 => Some(5),
        16 => Some(4),
        _ => None,
    }
}

/// What a button did to the action layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadAction {
    /// The key's key down `(action)`.
    Down(KeyAction),
    /// The key's key up `(action)`.
    Up(KeyAction),
}

/// A press waiting to become a tap or a hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    button: u8,
    tap: u16,
    hold: u16,
    ms: u32,
}

/// The binding state: the tables, the modifier stack, the pending presses
/// and each button's held action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GamepadBinds {
    sets: [[Binding; BUTTONS]; SETS],
    /// Pref flag `0x5d`.
    toggle_mode: bool,
    /// The pushed modifier sets, innermost last (the base set 0 is implied).
    modifiers: Vec<usize>,
    pending: Vec<Pending>,
    /// Each button's action held down.
    held: [Option<u16>; BUTTONS],
}

impl Default for GamepadBinds {
    fn default() -> Self {
        Self::new(DEFAULT_SETS, false)
    }
}

impl GamepadBinds {
    /// The tables `sets`, the modifiers in toggle mode or not.
    #[must_use]
    pub const fn new(sets: [[Binding; BUTTONS]; SETS], toggle_mode: bool) -> Self {
        Self {
            sets,
            toggle_mode,
            modifiers: Vec::new(),
            pending: Vec::new(),
            held: [None; BUTTONS],
        }
    }

    /// The tables changed (Eden's pad rebinds, OURS): later presses read
    /// `sets`; a press already held keeps its action until its release.
    pub const fn set_sets(&mut self, sets: PadSets) {
        self.sets = sets;
    }

    /// Pref flag `0x5d` changed (the toggle-mode set).
    pub fn set_toggle_mode(&mut self, on: bool) {
        self.toggle_mode = on;
    }

    /// The set the bindings come from: the innermost pushed modifier.
    #[must_use]
    pub fn active_set(&self) -> usize {
        self.modifiers.last().copied().unwrap_or(0)
    }

    /// Whether modifier `set` (1 or 2) is active (the modifier-active test,
    /// the skill bar's badges).
    #[must_use]
    pub fn is_modifier_active(&self, set: usize) -> bool {
        self.modifiers.contains(&set)
    }

    /// The consume check for `action`: a modifier key pushes or
    /// pops its set; `true` when it was one (the key is then the pad's own).
    pub fn modifier(&mut self, action: u16, down: bool) -> bool {
        let Some(set) = MODIFIER_KEYS
            .iter()
            .skip(1)
            .position(|&k| k == action)
            .map(|i| i.saturating_add(1))
        else {
            return false;
        };
        match (down, self.toggle_mode) {
            // Toggle mode: the stack cleared, then the set pushed unless
            // it was the top (a second press turns it off).
            (true, true) => {
                let top = self.active_set();
                self.modifiers.clear();
                if top != set {
                    self.modifiers.push(set);
                }
            }
            (true, false) => {
                self.modifiers.retain(|&m| m != set);
                self.modifiers.push(set);
            }
            (false, false) => self.modifiers.retain(|&m| m != set),
            (false, true) => {}
        }
        true
    }

    /// Button `button` went down. `ui` is offered the button's UI action
    /// first ([`ui_action`]) and returns whether a frame took it; a taken
    /// press binds nothing (its slot is spent until the release).
    pub fn down(&mut self, button: u8, ui: &mut dyn FnMut(u8) -> bool) -> Vec<PadAction> {
        let slot = usize::from(button);
        if slot >= BUTTONS {
            return Vec::new();
        }
        if ui_action(button).is_some_and(&mut *ui) {
            if let Some(held) = self.held.get_mut(slot) {
                *held = None;
            }
            return Vec::new();
        }
        // The button down reads the button's set-0 key first: a modifier key is
        // sent whatever set is active, so LT / RT reach their modifier from
        // inside a set; only otherwise the active set's binding.
        let at = |set: usize| self.sets.get(set).and_then(|s| s.get(slot)).copied();
        let Some(base) = at(0) else {
            return Vec::new();
        };
        let binding = if MODIFIER_KEYS
            .get(1..)
            .unwrap_or_default()
            .contains(&base.key)
        {
            one(base.key)
        } else {
            let Some(binding) = at(self.active_set()) else {
                return Vec::new();
            };
            binding
        };
        if binding.tap == 0 && binding.hold == 0 {
            if binding.key == 0 {
                return Vec::new();
            }
            if let Some(held) = self.held.get_mut(slot) {
                *held = Some(binding.key);
            }
            // The consume check takes a modifier key: no frame sees it.
            if self.modifier(binding.key, true) {
                return Vec::new();
            }
            return vec![PadAction::Down(KeyAction(binding.key))];
        }
        self.pending.retain(|p| p.button != button);
        self.pending.push(Pending {
            button,
            tap: binding.tap,
            hold: binding.hold,
            ms: 0,
        });
        Vec::new()
    }

    /// One frame of `dt_ms`: a pending press held past [`HOLD_MS`] − 1 sends
    /// its hold action down (kept until the release).
    pub fn advance(&mut self, dt_ms: u32) -> Vec<PadAction> {
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(p) = self.pending.get_mut(i) {
            p.ms = p.ms.saturating_add(dt_ms);
            if p.ms >= HOLD_MS {
                let p = self.pending.remove(i);
                if p.hold != 0 {
                    if let Some(h) = self.held.get_mut(usize::from(p.button)) {
                        *h = Some(p.hold);
                    }
                    out.push(PadAction::Down(KeyAction(p.hold)));
                }
            } else {
                i = i.saturating_add(1);
            }
        }
        out
    }

    /// Button `button` went up: a still pending press is a tap (down then
    /// up); else the held action goes up.
    pub fn up(&mut self, button: u8) -> Vec<PadAction> {
        if let Some(i) = self.pending.iter().position(|p| p.button == button) {
            let p = self.pending.remove(i);
            if p.tap == 0 {
                return Vec::new();
            }
            return vec![
                PadAction::Down(KeyAction(p.tap)),
                PadAction::Up(KeyAction(p.tap)),
            ];
        }
        let Some(key) = self
            .held
            .get_mut(usize::from(button))
            .and_then(Option::take)
        else {
            return Vec::new();
        };
        if self.modifier(key, false) {
            return Vec::new();
        }
        vec![PadAction::Up(KeyAction(key))]
    }

    /// The window lost the focus (the pads read as released): every held
    /// action up, every pending press dropped.
    pub fn release_all(&mut self) -> Vec<PadAction> {
        self.pending.clear();
        let mut out = Vec::new();
        for h in &mut self.held {
            if let Some(key) = h.take()
                && !MODIFIER_KEYS.contains(&key)
            {
                out.push(PadAction::Up(KeyAction(key)));
            }
        }
        if !self.toggle_mode {
            self.modifiers.clear();
        }
        out
    }
}

// The virtual cursor's motion, flick and snap.
pub mod cursor;

// The input guide's rows and badges.
pub mod input_guide;

#[cfg(test)]
mod tests;
