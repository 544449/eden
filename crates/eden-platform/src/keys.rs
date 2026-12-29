//! The client's key code space: a
//! physical key → its 117-slot code, the code key bindings are indexed by.
//!
//! The client translates **by position**, through the US layout. So a binding names a key position:
//! on AZERTY the key under the US "W" is still `0x57`. winit's [`KeyCode`] is that position, which
//! is why this maps from the physical key and never from the logical one.
//!
//! - Shift has one code; right Alt and right Control are the extended forms,
//!   `0x72` and `0x73`.
//! - Numpad keys are their own codes whatever Num Lock says (the client
//!   reads the Num-Lock-off virtual key for the same scan code).
//! - Anything unmapped is [`UNIDENTIFIED`], `0x74`, as in the client.
//! - Mouse buttons past the third are keys, `0x6b` and the button's number
//!   from 0 ([`mouse_ui_key`]): the client sends them nowhere else, so the
//!   frame under the pointer never sees them. The first three never are.
//!
//! [`ui_key_from_egui`] is the fallback for a key winit cannot place (no
//! physical code): egui's logical name, for the keys that have one.

use winit::keyboard::{KeyCode, PhysicalKey};

/// key code 0x74, "Unidentified": an unmapped key.
pub const UNIDENTIFIED: u8 = 0x74;

/// The client key code of `key`, or [`UNIDENTIFIED`].
#[must_use]
pub fn ui_key(key: PhysicalKey) -> u8 {
    match key {
        PhysicalKey::Code(code) => code_ui_key(code),
        PhysicalKey::Unidentified(_) => UNIDENTIFIED,
    }
}

/// The client key code of a mouse button; `None` for the left, the right and
/// the middle one, which are the pointer's, and for one past the fifth, which
/// has no code.
pub(crate) const fn mouse_ui_key(button: winit::event::MouseButton) -> Option<u8> {
    use winit::event::MouseButton;
    match button {
        MouseButton::Back => Some(0x6e),
        MouseButton::Forward => Some(0x6f),
        MouseButton::Left | MouseButton::Right | MouseButton::Middle | MouseButton::Other(_) => {
            None
        }
    }
}

/// The code [`crate::GameKeyboard::Key`] carries: by position, and from
/// egui's name for the key (`logical`) only when winit has no position.
pub(crate) fn ui_key_of(physical: PhysicalKey, logical: Option<egui::Key>) -> u8 {
    match physical {
        PhysicalKey::Code(code) => code_ui_key(code),
        PhysicalKey::Unidentified(_) => logical.map_or(UNIDENTIFIED, ui_key_from_egui),
    }
}

/// The client's key-table slot names, by position.
#[allow(clippy::too_many_lines, reason = "one arm per key of the table")]
fn code_ui_key(code: KeyCode) -> u8 {
    use KeyCode as K;
    match code {
        K::AltLeft => 0x00,
        K::ControlLeft => 0x01,
        K::ShiftLeft | K::ShiftRight => 0x02,
        K::Quote => 0x03,
        K::Backslash | K::IntlBackslash => 0x04,
        K::CapsLock => 0x05,
        K::Comma => 0x06,
        K::Minus => 0x07,
        K::Equal => 0x08,
        K::Escape => 0x09,
        K::BracketLeft => 0x0a,
        K::NumLock => 0x0b,
        K::Period => 0x0c,
        K::BracketRight => 0x0d,
        K::Semicolon => 0x0e,
        K::Slash => 0x0f,
        K::PrintScreen => 0x10,
        K::Backquote => 0x11,
        K::Backspace => 0x12,
        K::Delete => 0x13,
        K::Enter => 0x14,
        K::Space => 0x15,
        K::Tab => 0x16,
        K::End => 0x17,
        K::Home => 0x18,
        K::Insert => 0x19,
        K::PageDown => 0x1a,
        K::PageUp => 0x1b,
        K::ArrowDown => 0x1c,
        K::ArrowLeft => 0x1d,
        K::ArrowRight => 0x1e,
        K::ArrowUp => 0x1f,
        K::F1 => 0x20,
        K::F2 => 0x21,
        K::F3 => 0x22,
        K::F4 => 0x23,
        K::F5 => 0x24,
        K::F6 => 0x25,
        K::F7 => 0x26,
        K::F8 => 0x27,
        K::F9 => 0x28,
        K::F10 => 0x29,
        K::F11 => 0x2a,
        K::F12 => 0x2b,
        K::Digit0 => 0x30,
        K::Digit1 => 0x31,
        K::Digit2 => 0x32,
        K::Digit3 => 0x33,
        K::Digit4 => 0x34,
        K::Digit5 => 0x35,
        K::Digit6 => 0x36,
        K::Digit7 => 0x37,
        K::Digit8 => 0x38,
        K::Digit9 => 0x39,
        K::KeyA => 0x41,
        K::KeyB => 0x42,
        K::KeyC => 0x43,
        K::KeyD => 0x44,
        K::KeyE => 0x45,
        K::KeyF => 0x46,
        K::KeyG => 0x47,
        K::KeyH => 0x48,
        K::KeyI => 0x49,
        K::KeyJ => 0x4a,
        K::KeyK => 0x4b,
        K::KeyL => 0x4c,
        K::KeyM => 0x4d,
        K::KeyN => 0x4e,
        K::KeyO => 0x4f,
        K::KeyP => 0x50,
        K::KeyQ => 0x51,
        K::KeyR => 0x52,
        K::KeyS => 0x53,
        K::KeyT => 0x54,
        K::KeyU => 0x55,
        K::KeyV => 0x56,
        K::KeyW => 0x57,
        K::KeyX => 0x58,
        K::KeyY => 0x59,
        K::KeyZ => 0x5a,
        K::NumpadAdd => 0x5b,
        K::NumpadDecimal => 0x5c,
        K::NumpadDivide => 0x5d,
        K::NumpadMultiply => 0x5e,
        K::Numpad0 => 0x5f,
        K::Numpad1 => 0x60,
        K::Numpad2 => 0x61,
        K::Numpad3 => 0x62,
        K::Numpad4 => 0x63,
        K::Numpad5 => 0x64,
        K::Numpad6 => 0x65,
        K::Numpad7 => 0x66,
        K::Numpad8 => 0x67,
        K::Numpad9 => 0x68,
        K::NumpadEnter => 0x69,
        K::NumpadSubtract => 0x6a,
        K::Lang1 => 0x70,
        K::Lang2 => 0x71,
        K::AltRight => 0x72,
        K::ControlRight => 0x73,
        _ => UNIDENTIFIED,
    }
}

/// The fallback: egui's logical key, for a key winit gave no physical code.
/// Only names that are one key on the US layout map; the rest are
/// [`UNIDENTIFIED`].
#[must_use]
pub fn ui_key_from_egui(key: egui::Key) -> u8 {
    use KeyCode as K;
    use egui::Key as E;
    let code = match key {
        E::Escape => K::Escape,
        E::Tab => K::Tab,
        E::Backspace => K::Backspace,
        E::Enter => K::Enter,
        E::Space => K::Space,
        E::Insert => K::Insert,
        E::Delete => K::Delete,
        E::Home => K::Home,
        E::End => K::End,
        E::PageUp => K::PageUp,
        E::PageDown => K::PageDown,
        E::ArrowDown => K::ArrowDown,
        E::ArrowLeft => K::ArrowLeft,
        E::ArrowRight => K::ArrowRight,
        E::ArrowUp => K::ArrowUp,
        E::Minus => K::Minus,
        E::Equals => K::Equal,
        E::Comma => K::Comma,
        E::Period => K::Period,
        E::Semicolon => K::Semicolon,
        E::Slash => K::Slash,
        E::Backslash => K::Backslash,
        E::Quote => K::Quote,
        E::Backtick => K::Backquote,
        E::OpenBracket => K::BracketLeft,
        E::CloseBracket => K::BracketRight,
        E::Num0 => K::Digit0,
        E::Num1 => K::Digit1,
        E::Num2 => K::Digit2,
        E::Num3 => K::Digit3,
        E::Num4 => K::Digit4,
        E::Num5 => K::Digit5,
        E::Num6 => K::Digit6,
        E::Num7 => K::Digit7,
        E::Num8 => K::Digit8,
        E::Num9 => K::Digit9,
        E::A => K::KeyA,
        E::B => K::KeyB,
        E::C => K::KeyC,
        E::D => K::KeyD,
        E::E => K::KeyE,
        E::F => K::KeyF,
        E::G => K::KeyG,
        E::H => K::KeyH,
        E::I => K::KeyI,
        E::J => K::KeyJ,
        E::K => K::KeyK,
        E::L => K::KeyL,
        E::M => K::KeyM,
        E::N => K::KeyN,
        E::O => K::KeyO,
        E::P => K::KeyP,
        E::Q => K::KeyQ,
        E::R => K::KeyR,
        E::S => K::KeyS,
        E::T => K::KeyT,
        E::U => K::KeyU,
        E::V => K::KeyV,
        E::W => K::KeyW,
        E::X => K::KeyX,
        E::Y => K::KeyY,
        E::Z => K::KeyZ,
        E::F1 => K::F1,
        E::F2 => K::F2,
        E::F3 => K::F3,
        E::F4 => K::F4,
        E::F5 => K::F5,
        E::F6 => K::F6,
        E::F7 => K::F7,
        E::F8 => K::F8,
        E::F9 => K::F9,
        E::F10 => K::F10,
        E::F11 => K::F11,
        E::F12 => K::F12,
        _ => return UNIDENTIFIED,
    };
    code_ui_key(code)
}

#[cfg(test)]
mod tests {
    use super::{UNIDENTIFIED, code_ui_key, ui_key, ui_key_from_egui, ui_key_of};
    use winit::keyboard::{KeyCode, NativeKeyCode, PhysicalKey};

    /// By position, the distinct right Alt and
    /// numpad Enter, and the unmapped sentinel.
    #[test]
    fn keys_map_by_position_with_the_clients_special_cases() {
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::KeyW)), 0x57);
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::NumpadEnter)), 0x69);
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::Enter)), 0x14);
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::AltRight)), 0x72);
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::AltLeft)), 0x00);
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::ShiftRight)), 0x02);
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::Numpad7)), 0x66);
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::ArrowUp)), 0x1f);
        assert_eq!(ui_key(PhysicalKey::Code(KeyCode::F13)), UNIDENTIFIED);
        assert_eq!(
            ui_key(PhysicalKey::Unidentified(NativeKeyCode::Unidentified)),
            UNIDENTIFIED
        );
    }

    /// No two keys share a code but the two Shifts, and every code is a slot.
    #[test]
    fn the_codes_are_distinct_slots() {
        let codes = [
            KeyCode::KeyA,
            KeyCode::KeyZ,
            KeyCode::Digit0,
            KeyCode::Digit9,
            KeyCode::F1,
            KeyCode::F12,
            KeyCode::Numpad0,
            KeyCode::NumpadSubtract,
            KeyCode::ControlRight,
            KeyCode::Lang1,
        ];
        let mut seen: Vec<u8> = codes.iter().map(|&c| code_ui_key(c)).collect();
        assert!(seen.iter().all(|&c| c < 0x75));
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), codes.len());
    }

    /// The egui fallback agrees with the physical table where it can.
    #[test]
    fn the_egui_fallback_agrees() {
        assert_eq!(ui_key_from_egui(egui::Key::W), 0x57);
        assert_eq!(ui_key_from_egui(egui::Key::ArrowLeft), 0x1d);
        assert_eq!(ui_key_from_egui(egui::Key::F12), 0x2b);
        assert_eq!(ui_key_from_egui(egui::Key::Copy), UNIDENTIFIED);
    }

    /// The position wins; egui's name is used only when there is none.
    #[test]
    fn the_fallback_is_only_for_a_key_with_no_position() {
        let unplaced = PhysicalKey::Unidentified(NativeKeyCode::Unidentified);
        assert_eq!(ui_key_of(unplaced, Some(egui::Key::Q)), 0x51);
        assert_eq!(ui_key_of(unplaced, None), UNIDENTIFIED);
        // AZERTY: the key under the US "Q" types "A"; its code is still Q's.
        assert_eq!(
            ui_key_of(PhysicalKey::Code(KeyCode::KeyQ), Some(egui::Key::A)),
            0x51
        );
    }
}
