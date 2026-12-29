//! A Linux pad's kernel state as an [`RawPad`] (the
//! `XINPUT_GAMEPAD` shape the client reads), so one [`super::PadState`] rule
//! serves both OSes. Pure: built on every OS so its tests run anywhere.
//!
//! The codes are the kernel's gamepad layout (`input-event-codes.h`,
//! `Documentation/input/gamepad.rst`): the four face buttons by position
//! (`BTN_SOUTH` bottom = A, `BTN_EAST` right = B, `BTN_WEST` left = X,
//! `BTN_NORTH` top = Y), shoulders `BTN_TL` / `BTN_TR`, triggers `ABS_Z` /
//! `ABS_RZ` (or the digital `BTN_TL2` / `BTN_TR2`), sticks `ABS_X/Y` and
//! `ABS_RX/RY` (y grows downward: flipped to `XInput`'s up), the D-pad as
//! `ABS_HAT0X/Y` or `BTN_DPAD_*`. Assumed: pads whose driver reports
//! `BTN_NORTH` / `BTN_WEST` by label rather than position (older `xpad`
//! kernels) show X and Y swapped; nothing in Eden can tell them apart.
//!
//! Eden-original; no reference-project provenance.

use super::{RawPad, xinput};

/// `input-event-codes.h` key codes Eden reads.
pub mod key {
    /// `BTN_SOUTH` (`BTN_A`).
    pub const SOUTH: u16 = 0x130;
    /// `BTN_EAST` (`BTN_B`).
    pub const EAST: u16 = 0x131;
    /// `BTN_NORTH` (`BTN_X` by name, the top button by position).
    pub const NORTH: u16 = 0x133;
    /// `BTN_WEST` (`BTN_Y` by name, the left button by position).
    pub const WEST: u16 = 0x134;
    /// `BTN_TL`.
    pub const TL: u16 = 0x136;
    /// `BTN_TR`.
    pub const TR: u16 = 0x137;
    /// `BTN_TL2`.
    pub const TL2: u16 = 0x138;
    /// `BTN_TR2`.
    pub const TR2: u16 = 0x139;
    /// `BTN_SELECT`.
    pub const SELECT: u16 = 0x13a;
    /// `BTN_START`.
    pub const START: u16 = 0x13b;
    /// `BTN_THUMBL`.
    pub const THUMBL: u16 = 0x13d;
    /// `BTN_THUMBR`.
    pub const THUMBR: u16 = 0x13e;
    /// `BTN_DPAD_UP`.
    pub const DPAD_UP: u16 = 0x220;
    /// `BTN_DPAD_DOWN`.
    pub const DPAD_DOWN: u16 = 0x221;
    /// `BTN_DPAD_LEFT`.
    pub const DPAD_LEFT: u16 = 0x222;
    /// `BTN_DPAD_RIGHT`.
    pub const DPAD_RIGHT: u16 = 0x223;
}

/// `input-event-codes.h` absolute axes Eden reads.
pub mod abs {
    /// `ABS_X`.
    pub const X: u16 = 0x00;
    /// `ABS_Y`.
    pub const Y: u16 = 0x01;
    /// `ABS_Z` (the left trigger on game pads).
    pub const Z: u16 = 0x02;
    /// `ABS_RX`.
    pub const RX: u16 = 0x03;
    /// `ABS_RY`.
    pub const RY: u16 = 0x04;
    /// `ABS_RZ` (the right trigger).
    pub const RZ: u16 = 0x05;
    /// `ABS_HAT0X`.
    pub const HAT0X: u16 = 0x10;
    /// `ABS_HAT0Y`.
    pub const HAT0Y: u16 = 0x11;
}

/// One absolute axis: its value and range (`input_absinfo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbsAxis {
    /// `value`.
    pub value: i32,
    /// `minimum`.
    pub min: i32,
    /// `maximum`.
    pub max: i32,
}

/// Whether a device is a game pad: it has the south face button
/// (`BTN_GAMEPAD`) and both stick axes.
#[must_use]
pub fn is_gamepad(has_key: &dyn Fn(u16) -> bool, has_abs: &dyn Fn(u16) -> bool) -> bool {
    has_key(key::SOUTH) && has_abs(abs::X) && has_abs(abs::Y)
}

/// `axis` in `[−32768, 32767]` over its range; `flip` negates (the kernel's
/// y grows downward).
#[expect(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "i32 bounds in i64: span in 1..=2^32, v * 65_535 < 2^48; truncating scale"
)]
fn to_i16(axis: AbsAxis, flip: bool) -> i16 {
    let span = i64::from(axis.max) - i64::from(axis.min);
    if span <= 0 {
        return 0;
    }
    let v = (i64::from(axis.value) - i64::from(axis.min)).clamp(0, span);
    let scaled = v * 65_535 / span - 32_768;
    let scaled = if flip { -scaled - 1 } else { scaled };
    i16::try_from(scaled.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or(0)
}

/// `axis` in `[0, 255]` over its range.
#[expect(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "i32 bounds in i64: span in 1..=2^32, v * 255 < 2^40; truncating scale"
)]
fn to_u8(axis: AbsAxis) -> u8 {
    let span = i64::from(axis.max) - i64::from(axis.min);
    if span <= 0 {
        return 0;
    }
    let v = (i64::from(axis.value) - i64::from(axis.min)).clamp(0, span);
    u8::try_from(v * 255 / span).unwrap_or(u8::MAX)
}

/// The pad's state in the `XInput` shape: `key_down(code)` the held keys,
/// `axis(code)` an absolute axis if the device has it.
#[must_use]
pub fn raw_pad(key_down: &dyn Fn(u16) -> bool, axis: &dyn Fn(u16) -> Option<AbsAxis>) -> RawPad {
    const BUTTONS: [(u16, u16); 14] = [
        (key::SOUTH, xinput::A),
        (key::EAST, xinput::B),
        (key::WEST, xinput::X),
        (key::NORTH, xinput::Y),
        (key::TL, xinput::LEFT_SHOULDER),
        (key::TR, xinput::RIGHT_SHOULDER),
        (key::SELECT, xinput::BACK),
        (key::START, xinput::START),
        (key::THUMBL, xinput::LEFT_THUMB),
        (key::THUMBR, xinput::RIGHT_THUMB),
        (key::DPAD_UP, xinput::DPAD_UP),
        (key::DPAD_DOWN, xinput::DPAD_DOWN),
        (key::DPAD_LEFT, xinput::DPAD_LEFT),
        (key::DPAD_RIGHT, xinput::DPAD_RIGHT),
    ];
    let mut buttons = BUTTONS
        .iter()
        .filter(|(code, _)| key_down(*code))
        .fold(0, |acc, (_, bit)| acc | bit);
    if let Some(hat) = axis(abs::HAT0X) {
        if hat.value < 0 {
            buttons |= xinput::DPAD_LEFT;
        } else if hat.value > 0 {
            buttons |= xinput::DPAD_RIGHT;
        }
    }
    if let Some(hat) = axis(abs::HAT0Y) {
        if hat.value < 0 {
            buttons |= xinput::DPAD_UP;
        } else if hat.value > 0 {
            buttons |= xinput::DPAD_DOWN;
        }
    }
    let trigger = |code: u16, digital: u16| {
        axis(code)
            .map_or(0, to_u8)
            .max(if key_down(digital) { u8::MAX } else { 0 })
    };
    let stick = |x: u16, y: u16| {
        [
            axis(x).map_or(0, |a| to_i16(a, false)),
            axis(y).map_or(0, |a| to_i16(a, true)),
        ]
    };
    RawPad {
        buttons,
        left_trigger: trigger(abs::Z, key::TL2),
        right_trigger: trigger(abs::RZ, key::TR2),
        left: stick(abs::X, abs::Y),
        right: stick(abs::RX, abs::RY),
    }
}

#[cfg(test)]
mod tests {
    use super::{AbsAxis, abs, is_gamepad, key, raw_pad};
    use crate::gamepad::{PadState, button, xinput};

    fn axis(value: i32, min: i32, max: i32) -> AbsAxis {
        AbsAxis { value, min, max }
    }

    /// An `xpad`-ranged pad (sticks `±32768`, triggers
    /// `0..1023`, a hat) at rest is all zero; pushed up-left with the south
    /// button, the left trigger full and the hat right it reads as `XInput`
    /// would: A, D-right, left stick up (y > 0) and left, trigger 255; a
    /// digital-only trigger reads 255; a keyboard is no pad. Catches Y not
    /// flipped, a hat ignored, or a trigger off its range.
    #[test]
    fn a_kernel_pad_reads_in_the_xinput_shape() {
        let rest = raw_pad(&|_| false, &|code| match code {
            abs::X | abs::Y | abs::RX | abs::RY => Some(axis(0, -32768, 32767)),
            abs::Z | abs::RZ => Some(axis(0, 0, 1023)),
            abs::HAT0X | abs::HAT0Y => Some(axis(0, -1, 1)),
            _ => None,
        });
        assert_eq!(rest.buttons, 0);
        assert_eq!((rest.left_trigger, rest.right_trigger), (0, 0));
        assert!(
            rest.left[0].abs() <= 1 && rest.left[1].abs() <= 1,
            "{rest:?}"
        );
        let pushed = raw_pad(&|code| code == key::SOUTH, &|code| match code {
            abs::X | abs::Y => Some(axis(-32768, -32768, 32767)),
            abs::Z => Some(axis(1023, 0, 1023)),
            abs::HAT0X => Some(axis(1, -1, 1)),
            _ => None,
        });
        assert_eq!(pushed.buttons, xinput::A | xinput::DPAD_RIGHT);
        assert_eq!(pushed.left, [i16::MIN, i16::MAX]);
        assert_eq!(pushed.left_trigger, 255);
        let state = PadState::from_raw(&pushed);
        assert_eq!(
            state.buttons,
            button::A | button::DPAD_RIGHT | button::LEFT_TRIGGER
        );
        // [`crate::gamepad::stick`] scales the direction by the clamped
        // length: a full diagonal is (−√½, √½), not (−1, 1).
        let [x, y] = [state.axes[0], state.axes[1]];
        assert!(x < 0.0 && y > 0.0, "{state:?}");
        assert!(
            (x.hypot(y) - 1.0).abs() < 1e-3 && (x + y).abs() < 1e-3,
            "{state:?}"
        );
        let digital = raw_pad(&|code| code == key::TR2, &|_| None);
        assert_eq!(digital.right_trigger, 255);
        assert!(!is_gamepad(&|c| c == 0x1e, &|_| false), "a keyboard");
        assert!(is_gamepad(&|c| c == key::SOUTH, &|a| a == abs::X || a == abs::Y));
    }
}
