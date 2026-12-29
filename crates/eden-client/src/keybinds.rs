//! Key bindings: the client's 117 key slots (UI key ids), what each is bound
//! to, where the table comes from, and how a bound key drives the walk.
//!
//! Covered: the default table, the action ids and the `'K'` record.
//!
//! ```text
//! UI key slot 0x00.0x74 the platform's physical key
//!   -> KeyBinds::action(slot) remap[slot]: self or 0x74 = no action
//!   -> GameKeys::on_key the game frame's key down: Ctrl+Shift+F, else the walk
//!   -> WalkInput::on_key the game frame's walk key down / up
//!   -> WalkKeys crate::walk's Walker, unchanged
//! ```
//!
//! # Where the table comes from, each later source patching the earlier
//!
//! 1. The client's defaults ([`DEFAULT_KEYS`], [`KeyBinds::defaults`]),
//!    always the base, as the login's account-defaults load does.
//! 2. The account blob's `'K'` record (`crate::prefs::load_blob`), live from
//!    `AtoC 22`.
//! 3. Eden's own rebinds ([`KeyBindsFile`]): local, never
//!    uploaded, never turned into a `'K'` record.
//!
//! **Eden reads and replays, it never authors**: nothing
//! here writes a `'K'` record.
//!
//! # Binary parsing
//!
//! The record readers ([`read_key_record`]) are bounded: the minimum input is a
//! 5-byte `'K'` header (4 for `'k'`); they allocate nothing (a fixed `[u16;
//! 117]`); truncation or a slot past `0x74` stops the walk with the earlier
//! pairs applied, as the client does.
//!
//! The slot space, the record layout and the movement action ids are the client's.
//! Source: action names are GWCA's, used as identifiers only.

use std::fmt::Write as _;

pub mod game_keys;
// The pad's bindings.
pub mod gamepad;
pub mod names;
pub mod root_keys;
pub mod walk_input;

pub use game_keys::{GameKey, GameKeys};
pub use root_keys::{HIDE_UI, HideUiKey, HotKey};
pub use walk_input::WalkInput;

/// How many key slots there are: UI keys `0x00..=0x74`.
pub const SLOT_COUNT: usize = 0x75;

/// The "Unidentified" key (UI key `0x74`): what an unmapped OS key becomes,
/// and a slot value that dispatches nothing.
pub const UNIDENTIFIED: u16 = 0x74;

/// The client's default key table: per slot, the key word it is bound to
/// (an action id, itself, or [`UNIDENTIFIED`]).
#[rustfmt::skip]
pub const DEFAULT_KEYS: [u16; SLOT_COUNT] = [
    0x0089, 0x0094, 0x00d0, 0x00a0, 0x0093, 0x0005, 0x0006, 0x0007,
    0x0008, 0x00af, 0x009e, 0x000b, 0x000c, 0x0095, 0x00c3, 0x00c0,
    0x00ae, 0x00a1, 0x00be, 0x0013, 0x0088, 0x0080, 0x0095, 0x0017,
    0x0018, 0x0019, 0x001a, 0x001b, 0x00ac, 0x00a2, 0x00a3, 0x00ad,
    0x0081, 0x0082, 0x0083, 0x0084, 0x00b2, 0x00b3, 0x00b4, 0x00b5,
    0x00b8, 0x00e4, 0x008d, 0x0087, 0x0074, 0x0074, 0x0074, 0x0074,
    0x0030, 0x00a4, 0x00a5, 0x00a6, 0x00a7, 0x00a8, 0x00a9, 0x00aa,
    0x00ab, 0x0039, 0x0074, 0x0074, 0x0074, 0x0074, 0x0074, 0x0074,
    0x0074, 0x00a2, 0x00c2, 0x0093, 0x00a3, 0x0092, 0x00a0, 0x00ba,
    0x008a, 0x008b, 0x00da, 0x008f, 0x008e, 0x008c, 0x00b9, 0x00bd,
    0x00bf, 0x0091, 0x00b7, 0x00ac, 0x009f, 0x00b6, 0x00bc, 0x00ad,
    0x00b1, 0x00fd, 0x0090, 0x005b, 0x005c, 0x005d, 0x005e, 0x005f,
    0x0060, 0x0061, 0x0062, 0x0063, 0x0064, 0x0065, 0x0066, 0x0067,
    0x0068, 0x0088, 0x006a, 0x0074, 0x0074, 0x0074, 0x006e, 0x006f,
    0x0074, 0x00bb, 0x0074, 0x00bb, 0x0074,
];

/// The first action id.
pub const ACTION_FIRST: u16 = 0x80;

/// One key slot, validated `0..SLOT_COUNT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeySlot(u8);

impl KeySlot {
    /// `slot`, if it is a key slot.
    #[must_use]
    pub fn new(slot: u8) -> Option<Self> {
        (usize::from(slot) < SLOT_COUNT).then_some(Self(slot))
    }

    /// The UI key code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }

    const fn index(self) -> usize {
        self.0 as usize
    }
}

/// The first action of `UseSkill1..8`: slot `i` uses `USE_SKILL_FIRST + i`.
pub const USE_SKILL_FIRST: u16 = 0xa4;

/// The keyboard key badge sheet's cell for UI key `code`: the digits `1`-`9`
/// and the numpad's `1`-`9` are cells 0-8; `0` and numpad `0` are cell 9;
/// F1-F12 are cells 10-21. Any other key has no badge.
#[must_use]
pub const fn badge_cell(code: u8) -> Option<u32> {
    let cell = match code {
        0x31..=0x39 => code.wrapping_sub(0x31),
        0x60..=0x68 => code.wrapping_sub(0x60),
        0x30 | 0x5f => 9,
        0x20..=0x2b => code.wrapping_sub(0x16),
        _ => return None,
    };
    Some(cell as u32)
}

/// An action id a slot can be bound to (`0x80.0x12a`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyAction(pub u16);

/// The movement actions the walk key down consumes (GWCA names), and
/// the view actions Eden handles outside the walk.
pub mod action {
    use super::KeyAction;

    /// `0x87`: the logout dialog (name text `0x59f` "Log Out").
    pub const LOGOUT_DIALOG: KeyAction = KeyAction(0x87);

    /// `0xad`.
    pub const MOVE_FORWARD: KeyAction = KeyAction(0xad);
    /// `0xac`.
    pub const MOVE_BACKWARD: KeyAction = KeyAction(0xac);
    /// `0xa2`.
    pub const TURN_LEFT: KeyAction = KeyAction(0xa2);
    /// `0xa3`.
    pub const TURN_RIGHT: KeyAction = KeyAction(0xa3);
    /// `0x91`.
    pub const STRAFE_LEFT: KeyAction = KeyAction(0x91);
    /// `0x92`.
    pub const STRAFE_RIGHT: KeyAction = KeyAction(0x92);
    /// `0xb7`.
    pub const AUTORUN: KeyAction = KeyAction(0xb7);
    /// `0xb1`: stamps the reverse-direction time (not done, `walk_input`).
    pub const REVERSE_DIRECTION: KeyAction = KeyAction(0xb1);
    /// `0xaf` "Cancel Action" (Escape by default): a key down cancels the
    /// action for it alone, after the frames above the game frame (the top
    /// dialog's cancel button, a popup) left the key
    /// ([`super::GameKey::CancelAction`]).
    pub const CANCEL_ACTION: KeyAction = KeyAction(0xaf);
}

/// The key-bind table (the key-bind and remap tables): one value per slot.
/// Indexed by UI key; a value equal to its index, or [`UNIDENTIFIED`],
/// binds no action. With it, the interface toggle's chord
/// ([`root_keys`]: the client's fixed registration, Eden's to rebind), and
/// the pad's three tables ([`gamepad::DEFAULT_SETS`]; the client cannot
/// rebind them, Eden can, OURS).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBinds {
    table: [u16; SLOT_COUNT],
    hide_ui: HotKey,
    pad: gamepad::PadSets,
}

impl KeyBinds {
    /// Every slot bound to itself: no key dispatches an action.
    #[must_use]
    pub fn unbound() -> Self {
        let mut table = [UNIDENTIFIED; SLOT_COUNT];
        for (value, slot) in table.iter_mut().zip(0u16..) {
            *value = slot;
        }
        Self::with_table(table)
    }

    /// `table` with the client's interface chord and pad tables.
    const fn with_table(table: [u16; SLOT_COUNT]) -> Self {
        Self {
            table,
            hide_ui: HIDE_UI,
            pad: gamepad::DEFAULT_SETS,
        }
    }

    /// The pad's tables.
    #[must_use]
    pub const fn pad(&self) -> &gamepad::PadSets {
        &self.pad
    }

    /// Binds pad button `button` in set `set` (out of range: nothing).
    pub fn set_pad(&mut self, set: usize, button: usize, binding: gamepad::Binding) {
        if let Some(b) = self.pad.get_mut(set).and_then(|s| s.get_mut(button)) {
            *b = binding;
        }
    }

    /// Replaces the pad's tables.
    pub const fn set_pad_sets(&mut self, sets: gamepad::PadSets) {
        self.pad = sets;
    }

    /// Whether the keys (the table and the interface chord) are `other`'s,
    /// whatever the pad's tables.
    #[must_use]
    pub fn same_keys(&self, other: &Self) -> bool {
        self.table == other.table && self.hide_ui == other.hide_ui
    }

    /// The interface toggle's chord ([`root_keys`]).
    #[must_use]
    pub const fn hide_ui(&self) -> HotKey {
        self.hide_ui
    }

    /// Rebinds the interface toggle (Eden's, OURS: the client cannot).
    pub const fn set_hide_ui(&mut self, chord: HotKey) {
        self.hide_ui = chord;
    }

    /// The client's defaults ([`DEFAULT_KEYS`], source 1).
    #[must_use]
    pub const fn defaults() -> Self {
        Self::with_table(DEFAULT_KEYS)
    }

    /// Slot `slot`'s raw value.
    #[must_use]
    pub fn value(&self, slot: KeySlot) -> u16 {
        self.table
            .get(slot.index())
            .copied()
            .unwrap_or(UNIDENTIFIED)
    }

    /// Binds `slot` to `value` (any value: the loader does not validate).
    pub fn set(&mut self, slot: KeySlot, value: u16) {
        if let Some(held) = self.table.get_mut(slot.index()) {
            *held = value;
        }
    }

    /// The action `slot` dispatches: none when it is bound to itself or to
    /// [`UNIDENTIFIED`].
    #[must_use]
    pub fn action(&self, slot: KeySlot) -> Option<KeyAction> {
        let value = self.value(slot);
        (value != u16::from(slot.code()) && value != UNIDENTIFIED).then_some(KeyAction(value))
    }

    /// Every slot bound to `action`, lowest first.
    pub fn keys_for(&self, action: KeyAction) -> impl Iterator<Item = KeySlot> + '_ {
        (0..SLOT_COUNT).filter_map(move |i| {
            let slot = KeySlot::new(u8::try_from(i).ok()?)?;
            (self.value(slot) == action.0).then_some(slot)
        })
    }

    /// The keyboard badge of `action`: the [`badge_cell`] of the first key
    /// bound to it. Only that first key counts, so a later badgeable key
    /// never stands in for it.
    #[must_use]
    pub fn badge_cell(&self, action: KeyAction) -> Option<u32> {
        badge_cell(self.keys_for(action).next()?.code())
    }

    /// Applies an Eden-local rebind file over this table (source 3).
    pub fn apply_file(&mut self, file: &KeyBindsFile) {
        for (&slot, &value) in &file.rebinds {
            self.set(slot, value);
        }
        if let Some(chord) = file.hide_ui {
            self.hide_ui = chord;
        }
        for (&(set, button), &binding) in &file.pad {
            self.set_pad(usize::from(set), usize::from(button), binding);
        }
    }
}

/// Which key-bind record a reader walks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRecord {
    /// `'K'`: `u16 len; u16 count; {u16 slot; u16 value}[count]`.
    Current,
    /// `'k'` (legacy, read only): `u16 len; u8 count; {u8 slot; u8 value}[count]`.
    Legacy,
}

/// Reads a `'K'`/`'k'` record from the blob `data`, the record's tag at `at`,
/// into `binds`. Returns where the next record starts — **the end of the pairs,
/// not `at + 3 + len`**: the length field is not used — and whether the record
/// read whole.
///
/// The `count` drives the loop: more than 117 pairs is legal (a repeated slot,
/// last wins); a slot past `0x74` or a truncated pair stops it with the
/// earlier pairs applied, and `false` tells the caller to abandon the blob.
/// Values are not range-checked. Allocates nothing.
pub fn read_key_record(
    data: &[u8],
    at: usize,
    kind: KeyRecord,
    binds: &mut [u16; SLOT_COUNT],
) -> (usize, bool) {
    // Field widths: the count and each half-pair.
    let (count_width, field) = match kind {
        KeyRecord::Current => (size_of::<u16>(), size_of::<u16>()),
        KeyRecord::Legacy => (size_of::<u8>(), size_of::<u8>()),
    };
    // tag(1) + len(2), then the count.
    let header = at.saturating_add(crate::prefs::RECORD_HEADER_LEN);
    let mut q = header.saturating_add(count_width);
    if q > data.len() {
        return (q, false);
    }
    let read = |p: usize| -> Option<u16> {
        let bytes = data.get(p..p.checked_add(field)?)?;
        Some(match bytes {
            [b] => u16::from(*b),
            [lo, hi] => u16::from_le_bytes([*lo, *hi]),
            _ => return None,
        })
    };
    let mut n = read_count(data, header, count_width);
    while n != 0 {
        let Some(slot) = read(q).filter(|&s| usize::from(s) < SLOT_COUNT) else {
            break;
        };
        let Some(value) = read(q.saturating_add(field)) else {
            break;
        };
        if let Some(held) = binds.get_mut(usize::from(slot)) {
            *held = value;
        }
        q = q.saturating_add(field.saturating_mul(2));
        n = n.saturating_sub(1);
    }
    (q, n == 0)
}

/// The record's count field, `u16` or `u8`.
fn read_count(data: &[u8], at: usize, width: usize) -> u32 {
    match data.get(at..at.saturating_add(width)) {
        Some([b]) => u32::from(*b),
        Some([lo, hi]) => u32::from(u16::from_le_bytes([*lo, *hi])),
        _ => 0,
    }
}

/// Eden's local rebinds (source 3): one `slot value` line
/// (hex) per slot Eden binds differently from the defaults and the account,
/// and a `hide-ui key meta` line (hex) when the interface toggle is not the
/// client's chord, and a `pad set button key tap hold` line (hex) per pad
/// button bound differently from [`gamepad::DEFAULT_SETS`]. Read and written
/// by Eden only; never uploaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyBindsFile {
    /// Slot → value.
    pub rebinds: std::collections::BTreeMap<KeySlot, u16>,
    /// The interface toggle's chord, when rebound ([`root_keys`]; OURS).
    pub hide_ui: Option<HotKey>,
    /// `(set, button)` → the pad binding, when rebound (OURS).
    pub pad: std::collections::BTreeMap<(u8, u8), gamepad::Binding>,
}

/// Why a rebind file was refused: a 1-based line number, never file text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyBindsFileError {
    /// Not `<slot hex> <value hex>`, a repeated slot, or a bad header.
    #[error("line {0}: malformed")]
    Malformed(usize),
    /// A slot past `0x74`.
    #[error("line {0}: not a key slot")]
    Slot(usize),
}

/// The file's first non-blank line.
const FILE_HEADER: &str = "eden-keybinds 1";

/// The interface toggle's line tag ([`KeyBindsFile::hide_ui`]).
const HIDE_UI_TAG: &str = "hide-ui";

/// A pad binding's line tag ([`KeyBindsFile::pad`]).
const PAD_TAG: &str = "pad";

/// A `pad` line's fields after the tag: `set button key tap hold` (hex).
fn pad_line(
    fields: &mut std::str::SplitAsciiWhitespace<'_>,
    n: usize,
) -> Result<((u8, u8), gamepad::Binding), KeyBindsFileError> {
    let bad = KeyBindsFileError::Malformed(n);
    let mut next = || fields.next().ok_or(bad);
    let set = u8::from_str_radix(next()?, 16).map_err(|_| bad)?;
    let button = u8::from_str_radix(next()?, 16).map_err(|_| bad)?;
    let mut word = || next().and_then(|f| u16::from_str_radix(f, 16).map_err(|_| bad));
    let (key, tap, hold) = (word()?, word()?, word()?);
    if fields.next().is_some()
        || usize::from(set) >= gamepad::SETS
        || usize::from(button) >= gamepad::BUTTONS
    {
        return Err(bad);
    }
    Ok(((set, button), gamepad::Binding { key, tap, hold }))
}

impl KeyBindsFile {
    /// The header, then one `ss vvvv` line per rebind, in slot order, then
    /// `hide-ui kk m` when the chord is rebound, then one
    /// `pad s bb kkkk tttt hhhh` line per pad rebind, in set and button order.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut text = String::from(FILE_HEADER);
        text.push('\n');
        for (slot, value) in &self.rebinds {
            // Writing to a String cannot fail.
            let _ = writeln!(text, "{:02x} {value:04x}", slot.code());
        }
        if let Some(chord) = self.hide_ui {
            let _ = writeln!(text, "{HIDE_UI_TAG} {:02x} {:x}", chord.key(), chord.meta());
        }
        for ((set, button), b) in &self.pad {
            let _ = writeln!(
                text,
                "{PAD_TAG} {set:x} {button:02x} {:04x} {:04x} {:04x}",
                b.key, b.tap, b.hold
            );
        }
        text
    }

    /// The pad rebinds of `binds`: each button bound otherwise than
    /// [`gamepad::DEFAULT_SETS`] (the account has no pad record, so the
    /// client's tables are always the base).
    #[must_use]
    pub fn pad_rebinds(binds: &KeyBinds) -> std::collections::BTreeMap<(u8, u8), gamepad::Binding> {
        let mut out = std::collections::BTreeMap::new();
        for ((set, now), base) in (0u8..).zip(binds.pad()).zip(&gamepad::DEFAULT_SETS) {
            for ((button, b), d) in (0u8..).zip(now).zip(base) {
                if b != d {
                    out.insert((set, button), *b);
                }
            }
        }
        out
    }

    /// Parses [`Self::encode`]'s output. Blank lines and `#` comments are
    /// skipped; an empty file is no rebinds.
    ///
    /// # Errors
    ///
    /// [`KeyBindsFileError`] with the 1-based line number.
    pub fn decode(text: &str) -> Result<Self, KeyBindsFileError> {
        let mut out = Self::default();
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i.saturating_add(1), l.trim()));
        let Some((first_n, first)) = lines.by_ref().find(|(_, l)| !l.is_empty()) else {
            return Ok(out);
        };
        if first != FILE_HEADER {
            return Err(KeyBindsFileError::Malformed(first_n));
        }
        for (n, line) in lines {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut fields = line.split_ascii_whitespace();
            if fields.clone().next() == Some(PAD_TAG) {
                let _tag = fields.next();
                let (at, binding) = pad_line(&mut fields, n)?;
                if out.pad.insert(at, binding).is_some() {
                    return Err(KeyBindsFileError::Malformed(n));
                }
                continue;
            }
            if line.starts_with(HIDE_UI_TAG) {
                let _tag = fields.next();
                let (Some(key), Some(meta), None) = (fields.next(), fields.next(), fields.next())
                else {
                    return Err(KeyBindsFileError::Malformed(n));
                };
                let key = u8::from_str_radix(key, 16).map_err(|_| KeyBindsFileError::Slot(n))?;
                let meta =
                    u8::from_str_radix(meta, 16).map_err(|_| KeyBindsFileError::Malformed(n))?;
                let chord = HotKey::new(key, meta).ok_or(KeyBindsFileError::Malformed(n))?;
                if out.hide_ui.replace(chord).is_some() {
                    return Err(KeyBindsFileError::Malformed(n));
                }
                continue;
            }
            let (Some(slot), Some(value), None) = (fields.next(), fields.next(), fields.next())
            else {
                return Err(KeyBindsFileError::Malformed(n));
            };
            let slot = u8::from_str_radix(slot, 16).map_err(|_| KeyBindsFileError::Slot(n))?;
            let slot = KeySlot::new(slot).ok_or(KeyBindsFileError::Slot(n))?;
            let value =
                u16::from_str_radix(value, 16).map_err(|_| KeyBindsFileError::Malformed(n))?;
            if out.rebinds.insert(slot, value).is_some() {
                return Err(KeyBindsFileError::Malformed(n));
            }
        }
        Ok(out)
    }
}

impl KeyBinds {
    /// The raw table, for [`read_key_record`].
    pub(crate) fn table_mut(&mut self) -> &mut [u16; SLOT_COUNT] {
        &mut self.table
    }
}

#[cfg(test)]
mod tests;
