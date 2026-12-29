//! Gamepads: the client's own gamepad layer: four pads polled each frame, each
//! pad's state in the client's form, and the client's input events for what
//! changed.
//!
//! | Here | The client |
//! |---|---|
//! | [`PadState`], [`buttons`], [`stick`] | pad index 0..=3: `XInputGetState`; the sticks through [`stick`]; the triggers as `byte / 255`; the button word remapped to the client's bits, a trigger's non-zero byte as a button |
//! | [`stick`] | `(v + 0.5) / 32767.5` per axis; inside a 0.24 radius both are 0; else the direction times `(min(len, 1) − 0.24) / 0.76`, each clamped to `[−1, 1]` |
//! | [`Pads::update`] | per pad, a failed read zeroes the state (its changes posted) then posts "disconnected" once; a read after none posts "connected" once, then the changes: left stick (axis 0), right stick (1), left trigger (2), right trigger (3), then each changed button lowest bit first, down or up (input events `0xd`, `0xe` / `0xf`, `0xb`, `0xc`) |
//!
//! GWToolbox's one gamepad rule (`GamepadModule.cpp` 28–37, "Qol Fix:
//! Disable gamepad state when gw isn't in focus"): no pad reads while the
//! window is not the active one: [`Pads::update`]'s `focused`.
//!
//! | OS | Backend |
//! |---|---|
//! | Windows | `XInputGetState` (`xinput1_4.dll`; the client also tries `xinput9_1_0`, `xinput1_3`, `xinput1_1`: not here) |
//! | Linux | `evdev` 0.13.2 over `/dev/input/event*` (`linux.rs`), mapped to the `XInput` shape (`evdev_map`) |
//! | other | none: every read fails (no pad) |
//!
//! The app loop
//! polls [`Pads`] each frame and hands the events to
//! `SurfaceHandler::gamepad`.

#[cfg(windows)]
mod windows;

// The Linux reader and its kernel-code mapping (the
// mapping is pure and built everywhere, for its tests).
#[cfg(target_os = "android")]
pub mod android;
pub mod evdev_map;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// GWToolbox's Gamepad module on (its default): the focus rule holds.
static FOCUS_RULE: AtomicBool = AtomicBool::new(true);

/// Sets whether GWToolbox's focus rule holds (its Gamepad module on); off,
/// the pads are read whether or not the window has the focus, as the client
/// reads them.
pub fn set_focus_rule(on: bool) {
    FOCUS_RULE.store(on, Ordering::Relaxed);
}

/// Whether the pads may be read now: always without the focus rule, else
/// only while `focused`.
#[must_use]
pub fn may_read(focused: bool) -> bool {
    focused || !FOCUS_RULE.load(Ordering::Relaxed)
}

/// The most pads read.
pub const MAX_PADS: usize = 4;
/// Two sticks (x, y each) and two triggers.
pub const AXIS_COUNT: usize = 6;
/// The stick's dead radius.
pub const DEAD_RADIUS: f32 = 0.24;

/// The client's button bits (its remap of `XINPUT_GAMEPAD`).
pub mod button {
    /// `A`.
    pub const A: u32 = 1 << 1;
    /// `B`.
    pub const B: u32 = 1 << 2;
    /// `X`.
    pub const X: u32 = 1 << 3;
    /// `Y`.
    pub const Y: u32 = 1 << 4;
    /// Start.
    pub const START: u32 = 1 << 5;
    /// Back.
    pub const BACK: u32 = 1 << 6;
    /// Left shoulder.
    pub const LEFT_SHOULDER: u32 = 1 << 7;
    /// Right shoulder.
    pub const RIGHT_SHOULDER: u32 = 1 << 8;
    /// Left trigger pressed at all.
    pub const LEFT_TRIGGER: u32 = 1 << 9;
    /// Right trigger pressed at all.
    pub const RIGHT_TRIGGER: u32 = 1 << 10;
    /// Left stick pressed.
    pub const LEFT_THUMB: u32 = 1 << 11;
    /// Right stick pressed.
    pub const RIGHT_THUMB: u32 = 1 << 12;
    /// D-pad down.
    pub const DPAD_DOWN: u32 = 1 << 13;
    /// D-pad left.
    pub const DPAD_LEFT: u32 = 1 << 14;
    /// D-pad up.
    pub const DPAD_UP: u32 = 1 << 15;
    /// D-pad right.
    pub const DPAD_RIGHT: u32 = 1 << 16;
}

/// `XINPUT_GAMEPAD`'s button bits, as the OS reports them.
pub mod xinput {
    /// `XINPUT_GAMEPAD_DPAD_UP`.
    pub const DPAD_UP: u16 = 0x0001;
    /// `XINPUT_GAMEPAD_DPAD_DOWN`.
    pub const DPAD_DOWN: u16 = 0x0002;
    /// `XINPUT_GAMEPAD_DPAD_LEFT`.
    pub const DPAD_LEFT: u16 = 0x0004;
    /// `XINPUT_GAMEPAD_DPAD_RIGHT`.
    pub const DPAD_RIGHT: u16 = 0x0008;
    /// `XINPUT_GAMEPAD_START`.
    pub const START: u16 = 0x0010;
    /// `XINPUT_GAMEPAD_BACK`.
    pub const BACK: u16 = 0x0020;
    /// `XINPUT_GAMEPAD_LEFT_THUMB`.
    pub const LEFT_THUMB: u16 = 0x0040;
    /// `XINPUT_GAMEPAD_RIGHT_THUMB`.
    pub const RIGHT_THUMB: u16 = 0x0080;
    /// `XINPUT_GAMEPAD_LEFT_SHOULDER`.
    pub const LEFT_SHOULDER: u16 = 0x0100;
    /// `XINPUT_GAMEPAD_RIGHT_SHOULDER`.
    pub const RIGHT_SHOULDER: u16 = 0x0200;
    /// `XINPUT_GAMEPAD_A`.
    pub const A: u16 = 0x1000;
    /// `XINPUT_GAMEPAD_B`.
    pub const B: u16 = 0x2000;
    /// `XINPUT_GAMEPAD_X`.
    pub const X: u16 = 0x4000;
    /// `XINPUT_GAMEPAD_Y`.
    pub const Y: u16 = 0x8000;
}

/// One pad as the OS reports it (`XINPUT_GAMEPAD`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawPad {
    /// `wButtons`.
    pub buttons: u16,
    /// `bLeftTrigger`.
    pub left_trigger: u8,
    /// `bRightTrigger`.
    pub right_trigger: u8,
    /// `sThumbLX`, `sThumbLY`.
    pub left: [i16; 2],
    /// `sThumbRX`, `sThumbRY`.
    pub right: [i16; 2],
}

/// One pad in the client's form (seven words).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadState {
    /// Left stick, right stick, left trigger, right trigger.
    pub axes: [f32; AXIS_COUNT],
    /// The [`button`] bits.
    pub buttons: u32,
}

/// The `XInput` button word and triggers as the client's bits.
#[must_use]
pub fn buttons(raw: &RawPad) -> u32 {
    const MAP: [(u16, u32); 14] = [
        (xinput::DPAD_UP, button::DPAD_UP),
        (xinput::DPAD_DOWN, button::DPAD_DOWN),
        (xinput::DPAD_LEFT, button::DPAD_LEFT),
        (xinput::DPAD_RIGHT, button::DPAD_RIGHT),
        (xinput::START, button::START),
        (xinput::BACK, button::BACK),
        (xinput::LEFT_THUMB, button::LEFT_THUMB),
        (xinput::RIGHT_THUMB, button::RIGHT_THUMB),
        (xinput::LEFT_SHOULDER, button::LEFT_SHOULDER),
        (xinput::RIGHT_SHOULDER, button::RIGHT_SHOULDER),
        (xinput::A, button::A),
        (xinput::B, button::B),
        (xinput::X, button::X),
        (xinput::Y, button::Y),
    ];
    let mut out = MAP
        .iter()
        .filter(|(x, _)| raw.buttons & x != 0)
        .fold(0, |acc, (_, b)| acc | b);
    if raw.left_trigger != 0 {
        out |= button::LEFT_TRIGGER;
    }
    if raw.right_trigger != 0 {
        out |= button::RIGHT_TRIGGER;
    }
    out
}

/// One stick in `[−1, 1]²` with the dead radius.
#[must_use]
pub fn stick([x, y]: [i16; 2]) -> [f32; 2] {
    /// Half the `i16` span.
    const HALF: f32 = 32_767.5;
    let x = (f32::from(x) + 0.5) / HALF;
    let y = (f32::from(y) + 0.5) / HALF;
    let len2 = x * x + y * y;
    if len2 < DEAD_RADIUS * DEAD_RADIUS {
        return [0.0, 0.0];
    }
    let len = len2.sqrt();
    let scale = (len.min(1.0) - DEAD_RADIUS) / (1.0 - DEAD_RADIUS);
    [
        (x / len * scale).clamp(-1.0, 1.0),
        (y / len * scale).clamp(-1.0, 1.0),
    ]
}

impl PadState {
    /// The client's state of `raw`.
    #[must_use]
    pub fn from_raw(raw: &RawPad) -> Self {
        let [lx, ly] = stick(raw.left);
        let [rx, ry] = stick(raw.right);
        Self {
            axes: [
                lx,
                ly,
                rx,
                ry,
                f32::from(raw.left_trigger) / 255.0,
                f32::from(raw.right_trigger) / 255.0,
            ],
            buttons: buttons(raw),
        }
    }
}

/// Which axis pair moved (the client's axis event's index).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// 0: the left stick.
    LeftStick,
    /// 1: the right stick.
    RightStick,
    /// 2: the left trigger.
    LeftTrigger,
    /// 3: the right trigger.
    RightTrigger,
}

/// One client input event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadEvent {
    /// `0xb`: a pad answered after not answering.
    Connected {
        /// The pad, 0..=3.
        pad: u8,
    },
    /// `0xc`: a pad stopped answering.
    Disconnected {
        /// The pad.
        pad: u8,
    },
    /// `0xd`: an axis pair changed (a trigger's second value is 0).
    Axis {
        /// The pad.
        pad: u8,
        /// Which.
        axis: Axis,
        /// Its value(s).
        value: [f32; 2],
    },
    /// `0xe` (down) / `0xf` (up).
    Button {
        /// The pad.
        pad: u8,
        /// The bit index (a [`button`] bit's).
        button: u8,
        /// Pressed.
        down: bool,
    },
}

/// A pad reader: one pad's raw state, `None` when it does not answer.
pub trait PadSource: std::fmt::Debug {
    /// Pad `index` (0..=3).
    fn read(&mut self, index: u8) -> Option<RawPad>;
}

/// The reader for an OS without one: no pad answers.
#[derive(Debug, Default)]
pub struct NoPads;

impl PadSource for NoPads {
    fn read(&mut self, _: u8) -> Option<RawPad> {
        None
    }
}

/// This OS's reader.
#[must_use]
pub fn system_source() -> Box<dyn PadSource> {
    #[cfg(windows)]
    let source: Box<dyn PadSource> = Box::new(windows::XInput);
    #[cfg(target_os = "linux")]
    let source: Box<dyn PadSource> = Box::new(linux::Evdev::default());
    #[cfg(target_os = "android")]
    let source: Box<dyn PadSource> = Box::new(android::AndroidPads);
    #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
    let source: Box<dyn PadSource> = Box::new(NoPads);
    source
}

/// The four pads' last states and connections.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pads {
    states: [PadState; MAX_PADS],
    connected: [bool; MAX_PADS],
    /// An empty slot is not read again before this time ([`EMPTY_SLOT_RETRY`]).
    empty_until: [Option<Instant>; MAX_PADS],
}

/// How long an empty slot rests before it is read again. A read of an empty
/// slot costs tens of microseconds, every frame for each of the four; a pad
/// plugged in is seen within this time.
pub const EMPTY_SLOT_RETRY: Duration = Duration::from_secs(1);

/// `old → new`'s change events for `pad` (in the client's order).
fn changes(pad: u8, old: &PadState, new: &PadState, out: &mut Vec<PadEvent>) {
    let pairs = [
        (Axis::LeftStick, 0, 2),
        (Axis::RightStick, 2, 4),
        (Axis::LeftTrigger, 4, 5),
        (Axis::RightTrigger, 5, 6),
    ];
    for (axis, from, to) in pairs {
        let (was, now) = (old.axes.get(from..to), new.axes.get(from..to));
        if let Some(now) = now.filter(|&now| was != Some(now)) {
            let mut value = [0.0; 2];
            value.iter_mut().zip(now).for_each(|(v, &a)| *v = a);
            out.push(PadEvent::Axis { pad, axis, value });
        }
    }
    let mut changed = old.buttons ^ new.buttons;
    while changed != 0 {
        let bit = changed.trailing_zeros();
        out.push(PadEvent::Button {
            pad,
            button: u8::try_from(bit).unwrap_or(u8::MAX),
            down: new.buttons & (1 << bit) != 0,
        });
        changed &= !(1 << bit);
    }
}

impl Pads {
    /// One frame: each pad read through `source` (none
    /// while not `focused`, GWToolbox's rule; an empty slot only every
    /// [`EMPTY_SLOT_RETRY`]), the events of what changed.
    pub fn update(&mut self, source: &mut dyn PadSource, focused: bool) -> Vec<PadEvent> {
        let mut out = Vec::new();
        let now = Instant::now();
        for (i, ((state, connected), empty_until)) in self
            .states
            .iter_mut()
            .zip(self.connected.iter_mut())
            .zip(self.empty_until.iter_mut())
            .enumerate()
        {
            let pad = u8::try_from(i).unwrap_or(u8::MAX);
            let resting = !*connected && empty_until.is_some_and(|until| now < until);
            let read = if focused && !resting {
                source.read(pad)
            } else {
                None
            };
            if focused && !resting {
                *empty_until = read
                    .is_none()
                    .then(|| now.checked_add(EMPTY_SLOT_RETRY))
                    .flatten();
            }
            if let Some(raw) = read {
                if !*connected {
                    out.push(PadEvent::Connected { pad });
                    *connected = true;
                }
                let new = PadState::from_raw(&raw);
                changes(pad, state, &new, &mut out);
                *state = new;
            } else {
                let new = PadState::default();
                changes(pad, state, &new, &mut out);
                *state = new;
                if *connected {
                    out.push(PadEvent::Disconnected { pad });
                    *connected = false;
                }
            }
        }
        out
    }

    /// Pad `pad`'s last state.
    #[must_use]
    pub fn state(&self, pad: usize) -> Option<&PadState> {
        self.states.get(pad)
    }
}
