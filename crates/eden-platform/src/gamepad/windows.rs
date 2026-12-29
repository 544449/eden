//! Windows: `XInputGetState` (the client loads the first of
//! `xinput1_4`, `xinput9_1_0`, `xinput1_3`, `xinput1_1`; `windows-sys` links
//! `xinput1_4`, which every Windows since 8 has).

use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};

use super::{PadSource, RawPad};

/// `ERROR_SUCCESS`.
const SUCCESS: u32 = 0;

/// The `XInput` reader.
#[derive(Debug, Default)]
pub(super) struct XInput;

impl PadSource for XInput {
    fn read(&mut self, index: u8) -> Option<RawPad> {
        let mut state = XINPUT_STATE::default();
        // SAFETY: `state` is a writable `XINPUT_STATE`; the index is 0..=3.
        let r = unsafe { XInputGetState(u32::from(index), &raw mut state) };
        if r != SUCCESS {
            return None;
        }
        let g = state.Gamepad;
        Some(RawPad {
            buttons: g.wButtons,
            left_trigger: g.bLeftTrigger,
            right_trigger: g.bRightTrigger,
            left: [g.sThumbLX, g.sThumbLY],
            right: [g.sThumbRX, g.sThumbRY],
        })
    }
}
