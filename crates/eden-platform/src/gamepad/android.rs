//! Android: the first pad, assembled from winit's events (an app cannot
//! read `/dev/input`). Sticks, triggers and the hat arrive as
//! `DeviceEvent::Motion` (the vendored winit's Android patch: axis id =
//! `AMOTION_EVENT_AXIS_*`); buttons as key events whose physical key is
//! `Unidentified(Android(KEYCODE_BUTTON_*))`. Mapped to the `XInput` shape, as
//! `evdev_map` does for Linux.

use std::sync::Mutex;

use super::{PadSource, RawPad, xinput};

/// `AMOTION_EVENT_AXIS_*`.
mod axis {
    pub(super) const X: u32 = 0;
    pub(super) const Y: u32 = 1;
    pub(super) const Z: u32 = 11;
    pub(super) const RZ: u32 = 14;
    pub(super) const HAT_X: u32 = 15;
    pub(super) const HAT_Y: u32 = 16;
    pub(super) const LTRIGGER: u32 = 17;
    pub(super) const RTRIGGER: u32 = 18;
    pub(super) const GAS: u32 = 22;
    pub(super) const BRAKE: u32 = 23;
}

/// The pad as last reported; `None` until any pad event arrives.
static PAD: Mutex<Option<Pad>> = Mutex::new(None);

#[derive(Clone, Copy, Default)]
struct Pad {
    axes: [f32; 24],
    buttons: u16,
}

/// The on-screen stick: its finger and where it came down.
static STICK: Mutex<Option<(u64, [f32; 2])>> = Mutex::new(None);

/// A full stick deflection, as a share of the window height.
pub const STICK_RADIUS: f32 = 0.12;

/// The on-screen stick while a finger holds it: where it came down and the
/// deflection `[x, y]` in `-1..=1` (y down), for drawing it.
#[must_use]
pub fn stick_shown() -> Option<([f32; 2], [f32; 2])> {
    let origin = STICK.lock().ok()?.map(|(_, origin)| origin)?;
    let pad = PAD.lock().ok()?;
    let axes = pad.as_ref()?.axes;
    let at = |id: u32| axes.get(id as usize).copied().unwrap_or(0.0);
    Some((origin, [at(axis::X), at(axis::Y)]))
}

/// A touch for the on-screen stick: `claim` = a new finger the handler gave
/// it ([`crate::SurfaceHandler::touch_stick_at`]). `true` when the stick
/// took the event (not a press for the UI).
pub(crate) fn stick_touch(
    id: u64,
    phase: winit::event::TouchPhase,
    pos: [f32; 2],
    height: u32,
    claim: bool,
) -> bool {
    use winit::event::TouchPhase;
    let Ok(mut stick) = STICK.lock() else {
        return false;
    };
    let origin = match (*stick, phase) {
        (None, TouchPhase::Started) if claim => {
            *stick = Some((id, pos));
            pos
        }
        (Some((held, origin)), _) if held == id => origin,
        _ => return false,
    };
    #[allow(clippy::cast_precision_loss, reason = "window pixels")]
    let radius = (height as f32 * STICK_RADIUS).max(1.0);
    let (mut x, mut y) = ((pos[0] - origin[0]) / radius, (pos[1] - origin[1]) / radius);
    if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        *stick = None;
        (x, y) = (0.0, 0.0);
    }
    let len = x.hypot(y);
    if len > 1.0 {
        (x, y) = (x / len, y / len);
    }
    axis(axis::X, f64::from(x));
    axis(axis::Y, f64::from(y));
    true
}

/// One axis value from `DeviceEvent::Motion`.
pub(crate) fn axis(id: u32, value: f64) {
    let Ok(mut pad) = PAD.lock() else { return };
    let pad = pad.get_or_insert_with(Pad::default);
    if let Some(slot) = usize::try_from(id).ok().and_then(|i| pad.axes.get_mut(i)) {
        #[allow(clippy::cast_possible_truncation)]
        {
            *slot = value as f32;
        }
    }
}

/// A key event with Android key `code`: `true` when it was a pad button
/// (taken here, not a keyboard key).
pub(crate) fn key(code: u32, pressed: bool) -> bool {
    let bit = match code {
        96 => xinput::A,               // KEYCODE_BUTTON_A
        97 => xinput::B,               // KEYCODE_BUTTON_B
        99 => xinput::X,               // KEYCODE_BUTTON_X
        100 => xinput::Y,              // KEYCODE_BUTTON_Y
        102 => xinput::LEFT_SHOULDER,  // KEYCODE_BUTTON_L1
        103 => xinput::RIGHT_SHOULDER, // KEYCODE_BUTTON_R1
        106 => xinput::LEFT_THUMB,     // KEYCODE_BUTTON_THUMBL
        107 => xinput::RIGHT_THUMB,    // KEYCODE_BUTTON_THUMBR
        108 => xinput::START,          // KEYCODE_BUTTON_START
        109 => xinput::BACK,           // KEYCODE_BUTTON_SELECT
        104 | 105 => 0,                // L2 / R2: the trigger axes carry them
        _ => return false,
    };
    let Ok(mut pad) = PAD.lock() else { return true };
    let pad = pad.get_or_insert_with(Pad::default);
    if pressed {
        pad.buttons |= bit;
    } else {
        pad.buttons &= !bit;
    }
    true
}

/// `v` in `[-1, 1]` as an `XInput` thumb value.
#[allow(clippy::cast_possible_truncation)]
fn thumb(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0) as i16
}

/// `v` in `[0, 1]` as an `XInput` trigger byte.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn trigger(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0) as u8
}

impl Pad {
    fn raw(&self) -> RawPad {
        let a = |id: u32| self.axes.get(id as usize).copied().unwrap_or(0.0);
        let mut buttons = self.buttons;
        // The hat as the D-pad (y grows downward on Android).
        if a(axis::HAT_X) < -0.5 {
            buttons |= xinput::DPAD_LEFT;
        }
        if a(axis::HAT_X) > 0.5 {
            buttons |= xinput::DPAD_RIGHT;
        }
        if a(axis::HAT_Y) < -0.5 {
            buttons |= xinput::DPAD_UP;
        }
        if a(axis::HAT_Y) > 0.5 {
            buttons |= xinput::DPAD_DOWN;
        }
        RawPad {
            buttons,
            left_trigger: trigger(a(axis::LTRIGGER).max(a(axis::BRAKE))),
            right_trigger: trigger(a(axis::RTRIGGER).max(a(axis::GAS))),
            // XInput's y is up.
            left: [thumb(a(axis::X)), thumb(-a(axis::Y))],
            right: [thumb(a(axis::Z)), thumb(-a(axis::RZ))],
        }
    }
}

/// The Android reader: pad 0 once any pad event arrived.
#[derive(Debug, Default)]
pub(crate) struct AndroidPads;

impl PadSource for AndroidPads {
    fn read(&mut self, index: u8) -> Option<RawPad> {
        if index != 0 {
            return None;
        }
        PAD.lock().ok()?.as_ref().map(Pad::raw)
    }
}
