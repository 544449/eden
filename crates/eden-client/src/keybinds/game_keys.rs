//! Where a key goes in the world: a key goes to the
//! debug camera's toggle, or to the walk ([`WalkInput`]) — never both, and
//! never to the walk while the debug camera is on.
//!
//! - **Ctrl+Shift+F** (UI key `0x46` with the meta state exactly `6`)
//!   toggles the debug camera. The meta state is `1 << key` over the held keys
//!   `0..=2` (Alt, Control, Shift), so right Control (`0x73`) is not one.
//! - The client allows the toggle only to a game master (a right the server
//!   grants). **Eden never emulates that right**: the
//!   caller passes its own local unlock, and nothing here is ever sent.
//! - While the debug camera is on it takes the keys and the walk
//!   takes none (the keys down are still recorded).
//! - **Eden's vertical keys are Space and Ctrl** ([`DEBUG_UP_KEY`], OURS),
//!   not the client's Page Up/Down. Ctrl is still a meta
//!   key: Ctrl+Shift+F turning the camera off sets the down bit for the
//!   moment before F, and the toggle drops it.
//!
//! Assumed: every toggle stops the walk ([`WalkInput::release`]), and only a
//! first press toggles.

use super::{KeyAction, KeyBinds, KeySlot, WalkInput};
use crate::walk::WalkKeys;

/// UI key `0x46`, F: with [`META_CTRL_SHIFT`], the debug camera's toggle.
pub const DEBUG_CAMERA_KEY: u8 = 0x46;

/// The meta keys, UI keys `0..=2` (Alt, Control, Shift), each bit
/// `1 << key`.
const META_KEYS: [u8; 3] = [0x00, 0x01, 0x02];

/// The meta state a GM hotkey requires: Control and Shift
/// (`2 | 4`) and not Alt.
pub const META_CTRL_SHIFT: u8 = 6;
/// Control's bit of the meta state.
const META_CTRL: u8 = 2;

/// The debug camera's key bits, read by `crate::walk::camera`.
pub mod debug_bits {
    /// W: forward along the 3-D view vector.
    pub const FORWARD: u32 = 0x1;
    /// S: back.
    pub const BACK: u32 = 0x2;
    /// A: strafe left.
    pub const LEFT: u32 = 0x4;
    /// D: strafe right.
    pub const RIGHT: u32 = 0x8;
    /// Up (`z −=`, the game is `−Z` up): the client's Page Up, Eden's Space
    /// ([`super::DEBUG_UP_KEY`]).
    pub const UP: u32 = 0x10;
    /// Down: the client's Page Down, Eden's Ctrl ([`super::DEBUG_DOWN_KEYS`]).
    pub const DOWN: u32 = 0x20;
    /// Alt: post the camera's chat line (not done).
    pub const REPORT: u32 = 0x40;
    /// Q: yaw counter-clockwise.
    pub const YAW_LEFT: u32 = 0x80;
    /// E: yaw clockwise.
    pub const YAW_RIGHT: u32 = 0x100;
    /// 2: pitch up.
    pub const PITCH_UP: u32 = 0x200;
    /// Z: pitch down.
    pub const PITCH_DOWN: u32 = 0x400;
    /// Any of the six moves (the linear speed rule).
    pub const MOVES: u32 = 0x3f;
    /// Any of the four turns (the angular speed rule).
    pub const TURNS: u32 = 0x780;
}

/// Eden's up key in the debug camera: Space (UI key `0x15`). **OURS**
/// (with the free camera active, Ctrl / Space go
/// up / down instead of Page Up / Down). The client's debug camera
/// rises on Page Up (`0x1b`) and sinks on Page Down
/// (`0x1a`), and does nothing with Space and Ctrl; in Eden Page Up/Down
/// do nothing there.
pub const DEBUG_UP_KEY: u8 = 0x15;
/// Eden's down keys in the debug camera (OURS, [`DEBUG_UP_KEY`]): left and
/// right Control (UI key `0x01` / `0x73`). Either release clears the bit
/// (Eden's choice).
pub const DEBUG_DOWN_KEYS: [u8; 2] = [0x01, 0x73];

/// Whether `code` is one of Eden's vertical keys in the debug camera
/// ([`DEBUG_UP_KEY`], [`DEBUG_DOWN_KEYS`]).
#[must_use]
pub fn is_debug_vertical_key(code: u8) -> bool {
    code == DEBUG_UP_KEY || DEBUG_DOWN_KEYS.contains(&code)
}

/// Observing, Ctrl sinks the free camera once it was held alone this long,
/// seconds: a chord or a click comes sooner (OURS).
pub const CTRL_ALONE_S: f32 = 0.25;

/// Observing, a bound movement action's debug bit and its opposite's (OURS:
/// the free camera follows the binds there); Autorun moves nothing.
const fn observer_motion(action: KeyAction) -> Option<(u32, u32)> {
    use super::action as a;
    use debug_bits as b;
    Some(match action {
        a::MOVE_FORWARD => (b::FORWARD, b::BACK),
        a::MOVE_BACKWARD => (b::BACK, b::FORWARD),
        a::STRAFE_LEFT => (b::LEFT, b::RIGHT),
        a::STRAFE_RIGHT => (b::RIGHT, b::LEFT),
        a::TURN_LEFT => (b::YAW_LEFT, b::YAW_RIGHT),
        a::TURN_RIGHT => (b::YAW_RIGHT, b::YAW_LEFT),
        a::AUTORUN => (0, 0),
        _ => return None,
    })
}

/// One motion key: `(raw UI key, its bit, the pair mask a press clears
/// first)`. The pair mask is the key's bit and its opposite's, so the last
/// pressed of a pair wins.
const fn motion(key: u8, bit: u32, opposite: u32) -> (u8, u32, u32) {
    (key, bit, bit | opposite)
}

/// The debug camera's motion keys. The vertical pair is Eden's
/// ([`DEBUG_UP_KEY`], [`DEBUG_DOWN_KEYS`]), the rest the client's.
const DEBUG_KEYS: [(u8, u32, u32); 11] = {
    use debug_bits::{
        BACK, DOWN, FORWARD, LEFT, PITCH_DOWN, PITCH_UP, RIGHT, UP, YAW_LEFT, YAW_RIGHT,
    };
    let [ctrl_left, ctrl_right] = DEBUG_DOWN_KEYS;
    [
        motion(0x57, FORWARD, BACK),        // W
        motion(0x53, BACK, FORWARD),        // S
        motion(0x41, LEFT, RIGHT),          // A
        motion(0x44, RIGHT, LEFT),          // D
        motion(0x51, YAW_LEFT, YAW_RIGHT),  // Q
        motion(0x45, YAW_RIGHT, YAW_LEFT),  // E
        motion(0x32, PITCH_UP, PITCH_DOWN), // 2
        motion(0x5a, PITCH_DOWN, PITCH_UP), // Z
        motion(DEBUG_UP_KEY, UP, DOWN),
        motion(ctrl_left, DOWN, UP),
        motion(ctrl_right, DOWN, UP),
    ]
};

/// UI key `0x00`, Alt: [`debug_bits::REPORT`], set but not reported used.
const DEBUG_REPORT_KEY: u8 = 0x00;
/// UI key `0x07` (`-`): the speed scale `× 0.75`.
const DEBUG_SLOWER_KEY: u8 = 0x07;
/// UI key `0x08` (`=`): the speed scale `÷ 0.75`.
const DEBUG_FASTER_KEY: u8 = 0x08;
/// The speed scale's step: `-` multiplies by it, `=` divides by it.
pub const DEBUG_SCALE_STEP: f32 = 0.75;
/// The speed scale `k` at start.
pub const DEBUG_SCALE_START: f32 = 1.0;

/// What a key did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKey {
    /// The walk consumed it.
    Walk,
    /// It toggled the debug camera; `true` = now on.
    DebugCamera(bool),
    /// The debug camera consumed it (a move, a turn, the speed scale).
    Debug,
    /// [`super::action::CANCEL_ACTION`]'s press: the action cancel
    /// (`CtoS 40` for a player that can be cancelled, then `CtoS 71`), autorun
    /// off (done here) and the held left button parked until its next
    /// press (the caller's mouse walk). The caller runs the rest.
    CancelAction,
    /// Nothing here took it.
    Unused,
}

/// The world's keys: the walk, the debug camera's mode flag and its keys.
#[derive(Debug, Clone, PartialEq)]
pub struct GameKeys {
    walk: WalkInput,
    debug_camera: bool,
    debug_bits: u32,
    debug_scale: f32,
    /// Observing: the walk takes no key ([`Self::set_observing`]).
    observing: bool,
    /// Observing, how long Ctrl has been held with no chord or click.
    ctrl: Option<f32>,
    /// This hold of Ctrl started the free camera.
    by_ctrl: bool,
}

impl Default for GameKeys {
    fn default() -> Self {
        Self {
            walk: WalkInput::default(),
            debug_camera: false,
            debug_bits: 0,
            debug_scale: DEBUG_SCALE_START,
            observing: false,
            ctrl: None,
            by_ctrl: false,
        }
    }
}

impl GameKeys {
    /// Whether the debug camera is on.
    #[must_use]
    pub const fn debug_camera(&self) -> bool {
        self.debug_camera
    }

    /// The walk keys now (none while the debug camera is on: the toggle
    /// released them).
    #[must_use]
    pub const fn walk_keys(&self) -> WalkKeys {
        self.walk.keys()
    }

    /// Autorun off ([`WalkInput::stop_auto`]): a ground click's walk.
    pub const fn stop_auto(&mut self) {
        self.walk.stop_auto();
    }

    /// Autorun turned over with no key ([`WalkInput::toggle_auto`]); `false`,
    /// and nothing done, where the walk takes no key (observing, the debug
    /// camera).
    pub fn toggle_auto(&mut self) -> bool {
        let takes = !self.observing && !self.debug_camera;
        if takes {
            self.walk.toggle_auto();
        }
        takes
    }

    /// The double-tap preference on the walk ([`WalkInput::set_double_tap`]).
    pub fn set_double_tap(&mut self, on: bool) {
        self.walk.set_double_tap(on);
    }

    /// Sets the debug camera on or off (a menu's checkbox, or the toggle
    /// seen where these keys were not); a change stops the walk and drops the
    /// debug keys (Eden's choice).
    pub fn set_debug_camera(&mut self, on: bool) {
        if on != self.debug_camera {
            self.debug_camera = on;
            self.walk.release();
            self.debug_bits = 0;
            self.by_ctrl = false;
        }
    }

    /// Observing or not. While observing the walk
    /// takes no key, on press or release. The other actions still
    /// run. Starting to observe stops a walk under way (Eden's choice, as
    /// [`Self::set_debug_camera`]). The free camera does not outlive either
    /// change.
    pub fn set_observing(&mut self, on: bool) {
        if on != self.observing {
            self.observing = on;
            self.ctrl = None;
            self.set_debug_camera(false);
            if on {
                self.walk.release();
            }
        }
    }

    /// A key while observing (OURS): a movement key as bound, or Space,
    /// starts the free camera and moves it at once; Ctrl does once it was held
    /// alone ([`Self::hold_ctrl`]). The free camera's other keys are the
    /// client's.
    fn observer_key(
        &mut self,
        slot: KeySlot,
        pressed: bool,
        repeat: bool,
        binds: &KeyBinds,
    ) -> GameKey {
        self.walk.key_state(slot, pressed);
        if repeat {
            return GameKey::Unused;
        }
        let code = slot.code();
        let action = binds.action(slot);
        let motion = action
            .and_then(observer_motion)
            .or_else(|| (code == DEBUG_UP_KEY).then_some((debug_bits::UP, debug_bits::DOWN)));
        if let Some((bit, opposite)) = motion {
            if !pressed {
                self.debug_bits &= !bit;
                return GameKey::Unused;
            }
            self.set_debug_camera(true);
            self.by_ctrl = false;
            self.debug_bits = (self.debug_bits & !(bit | opposite)) | bit;
            return GameKey::Debug;
        }
        if DEBUG_DOWN_KEYS.contains(&code) {
            self.debug_bits &= !debug_bits::DOWN;
            self.by_ctrl = false;
            // Alt or Shift down: a chord's Ctrl.
            self.ctrl = (pressed && self.meta() & !META_CTRL == 0).then_some(0.0);
            return if pressed {
                GameKey::Debug
            } else {
                GameKey::Unused
            };
        }
        if pressed {
            self.chord();
        }
        if self.debug_camera {
            // The letters of the moves and the turns are the binds' here.
            let bound = debug_bits::MOVES | debug_bits::YAW_LEFT | debug_bits::YAW_RIGHT;
            let letter = DEBUG_KEYS
                .iter()
                .any(|&(key, bit, _)| key == code && bit & bound != 0);
            if !letter && self.debug_key(code, pressed) {
                return GameKey::Debug;
            }
        }
        if pressed && action == Some(super::action::CANCEL_ACTION) {
            self.walk.stop_auto();
            return GameKey::CancelAction;
        }
        GameKey::Unused
    }

    /// Observing, `dt` seconds pass on a held Ctrl: alone for
    /// [`CTRL_ALONE_S`], it starts the free camera and sinks it.
    pub fn hold_ctrl(&mut self, dt: f32) {
        let Some(held) = self.ctrl.as_mut().filter(|held| **held < CTRL_ALONE_S) else {
            return;
        };
        *held += dt;
        if *held >= CTRL_ALONE_S {
            if !self.debug_camera {
                self.set_debug_camera(true);
                self.by_ctrl = true;
            }
            self.debug_bits = (self.debug_bits & !debug_bits::UP) | debug_bits::DOWN;
        }
    }

    /// Observing, another key or a click came while Ctrl is held: that Ctrl
    /// is no longer the camera's, and a free camera it started ends.
    pub fn chord(&mut self) {
        if self.ctrl.take().is_some() {
            self.debug_bits &= !debug_bits::DOWN;
            if self.by_ctrl {
                self.set_debug_camera(false);
            }
        }
    }

    /// The debug camera's key bits ([`debug_bits`]).
    #[must_use]
    pub const fn debug_bits(&self) -> u32 {
        self.debug_bits
    }

    /// The debug camera's speed scale `k`.
    #[must_use]
    pub const fn debug_scale(&self) -> f32 {
        self.debug_scale
    }

    /// One press or release of a raw UI key on the debug camera; whether the
    /// camera used it.
    fn debug_key(&mut self, code: u8, pressed: bool) -> bool {
        if let Some(&(_, bit, pair)) = DEBUG_KEYS.iter().find(|&&(key, ..)| key == code) {
            self.debug_bits = if pressed {
                (self.debug_bits & !pair) | bit
            } else {
                self.debug_bits & !bit
            };
            return pressed;
        }
        match code {
            DEBUG_REPORT_KEY => {
                if pressed {
                    self.debug_bits |= debug_bits::REPORT;
                } else {
                    self.debug_bits &= !debug_bits::REPORT;
                }
                false
            }
            DEBUG_SLOWER_KEY if pressed => {
                self.debug_scale *= DEBUG_SCALE_STEP;
                true
            }
            DEBUG_FASTER_KEY if pressed => {
                self.debug_scale /= DEBUG_SCALE_STEP;
                true
            }
            _ => false,
        }
    }

    /// The meta state: `1 << key` for each of Alt, Control, Shift down.
    #[must_use]
    pub fn meta(&self) -> u8 {
        META_KEYS
            .iter()
            .zip(0u8..)
            .filter(|&(&key, _)| KeySlot::new(key).is_some_and(|slot| self.walk.is_down(slot)))
            .fold(0, |meta, (_, bit)| meta | (1 << bit))
    }

    /// A key-down (`pressed`) or key-up of `action` with no key (the pad's
    /// actions, OURS): the walk's, or Cancel Action's press; nothing while
    /// the debug camera or the observer holds the keys.
    pub fn on_action(&mut self, action: KeyAction, pressed: bool, binds: &KeyBinds) -> GameKey {
        if self.debug_camera || self.observing {
            GameKey::Unused
        } else if self.walk.on_action(action, pressed, binds) {
            GameKey::Walk
        } else if pressed && action == super::action::CANCEL_ACTION {
            self.walk.stop_auto();
            GameKey::CancelAction
        } else {
            GameKey::Unused
        }
    }

    /// One key event (`slot` down when `pressed`, `repeat` an OS repeat).
    /// `unlocked` is Eden's local gate for the debug camera's toggle.
    pub fn on_key(
        &mut self,
        slot: KeySlot,
        pressed: bool,
        repeat: bool,
        binds: &KeyBinds,
        unlocked: bool,
    ) -> GameKey {
        let toggle = unlocked
            && pressed
            && !repeat
            && slot.code() == DEBUG_CAMERA_KEY
            && self.meta() == META_CTRL_SHIFT;
        if self.observing && !toggle {
            return self.observer_key(slot, pressed, repeat, binds);
        }
        if toggle || self.debug_camera {
            self.walk.key_state(slot, pressed);
        }
        if toggle {
            self.set_debug_camera(!self.debug_camera);
            GameKey::DebugCamera(self.debug_camera)
        } else if self.debug_camera {
            // An auto-repeat never reaches it.
            if repeat {
                GameKey::Unused
            } else if self.debug_key(slot.code(), pressed) {
                GameKey::Debug
            } else {
                GameKey::Unused
            }
        } else if self.walk.on_key(slot, pressed, repeat, binds) {
            GameKey::Walk
        } else if pressed && !repeat && binds.action(slot) == Some(super::action::CANCEL_ACTION) {
            // Cancel turns autorun off first. Eden takes the first press only.
            self.walk.stop_auto();
            GameKey::CancelAction
        } else {
            GameKey::Unused
        }
    }
}
