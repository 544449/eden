//! The root frame's own key: **Ctrl+Shift+H, the interface toggle**.
//!
//! **Not an action.** The root takes the raw key before the focused frame: the
//! modifiers must match exactly and an auto-repeat is dropped. No slot of the
//! 117-slot table and no action id carries it, so the client's Control page
//! cannot rebind it. **Eden's local file can**
//! ([`super::KeyBindsFile::hide_ui`], OURS).
//!
//! The key flips the UI-hidden flag and shows or hides the UI frames to match.
//! It sends nothing and writes no pref; the cursor stays (no cursor show).
//!
//! **It beats the focused frame**: the toggle fires while the chat's edit has
//! the focus. Assumed: not while a modal frame is up (the root lies outside
//! it).

use super::SLOT_COUNT;
use super::game_keys::META_CTRL_SHIFT;

/// UI key `0x48`, H.
pub const HIDE_UI_KEY: u8 = 0x48;

/// The meta state's bits, `1 << key` of the held meta key.
pub mod meta {
    /// Alt (UI key `0`).
    pub const ALT: u8 = 1;
    /// Control (UI key `1`).
    pub const CTRL: u8 = 2;
    /// Shift (UI key `2`).
    pub const SHIFT: u8 = 4;
    /// Every meta bit.
    pub const ALL: u8 = ALT | CTRL | SHIFT;
}

/// The meta state of Alt, Control and Shift held.
#[must_use]
pub const fn meta_of(alt: bool, ctrl: bool, shift: bool) -> u8 {
    let mut m = 0;
    if alt {
        m |= meta::ALT;
    }
    if ctrl {
        m |= meta::CTRL;
    }
    if shift {
        m |= meta::SHIFT;
    }
    m
}

/// A raw key with an exact meta state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HotKey {
    key: u8,
    meta: u8,
}

impl HotKey {
    /// `key` (a slot, `0..SLOT_COUNT`) with `meta` ([`meta`] bits only).
    #[must_use]
    pub const fn new(key: u8, meta: u8) -> Option<Self> {
        if (key as usize) < SLOT_COUNT && meta & !meta::ALL == 0 {
            Some(Self { key, meta })
        } else {
            None
        }
    }

    /// The UI key.
    #[must_use]
    pub const fn key(self) -> u8 {
        self.key
    }

    /// The meta state it needs, exactly.
    #[must_use]
    pub const fn meta(self) -> u8 {
        self.meta
    }
}

/// The client's chord: H with exactly Control and Shift.
pub const HIDE_UI: HotKey = HotKey {
    key: HIDE_UI_KEY,
    meta: META_CTRL_SHIFT,
};

/// What a key event does to the interface toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HideUiKey {
    /// A first press: the interface hides, or shows again.
    Toggle,
    /// An auto-repeat of the chord: nobody gets it.
    Dropped,
}

/// The root's registration for a key down (`pressed`) of `key` with `meta`
/// held: `None` when the chord is not it, or a modal frame is up (`modal`;
/// the key then goes the usual way).
#[must_use]
pub const fn hide_ui_key(
    chord: HotKey,
    key: u8,
    meta: u8,
    pressed: bool,
    repeat: bool,
    modal: bool,
) -> Option<HideUiKey> {
    if !pressed || modal || key != chord.key || meta != chord.meta {
        None
    } else if repeat {
        Some(HideUiKey::Dropped)
    } else {
        Some(HideUiKey::Toggle)
    }
}
