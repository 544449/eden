//! GWToolbox's "Toggle Pcons per character"
//! (`pcons_by_character`, on; `PconsWindow.cpp` 866, `Pcons.cpp` 47,
//! 108–117, 613–619, `e5189c58c`): each pcon's enabled flag is kept per
//! character name, plus a `"default"` slot used while the switch is off; a
//! character seen for the first time starts from the default slot. GWToolbox
//! picks the slot on every map change (`Pcon::Update` → `SetPlayerName`).
//!
//! Eden keeps the live mask in `EdenPref::PconsEnabled` (one bit per pcon,
//! [`super::Pcon::bit`]); here are the slots and the switch-over, and the
//! slots' file (local data, never shared).
//!
//! # Parsing (untrusted: a file on disk)
//!
//! - Minimum valid input: the [`HEADER`] line.
//! - Most it can allocate: [`MAX_SLOTS`] slots, names of at most
//!   [`MAX_NAME_UNITS`] units.
//! - A line that does not parse is skipped; a missing header is no slots.
//!
//! Source: behaviour transcribed from GWToolbox++ `Pcons.cpp`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The file's first line.
pub const HEADER: &str = "eden-pcons-by-character 1";
/// The most slots kept (characters plus the default).
pub const MAX_SLOTS: usize = 128;
/// The most units in a name.
pub const MAX_NAME_UNITS: usize = 64;
/// The default slot's tag in the file.
const DEFAULT_TAG: &str = "-";

/// The slots (`settings_by_charname`, one mask for every pcon).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ByCharacter {
    /// By character name; the empty name is `"default"`.
    slots: BTreeMap<Vec<u16>, u32>,
    /// The slot the live mask belongs to.
    current: Option<Vec<u16>>,
}

impl ByCharacter {
    /// `SetPlayerName` at a map change: the slot for `character` (`by_char`
    /// on) or the default; `live` is the mask in use. The live mask goes
    /// into the slot it belonged to; the new slot's mask is returned when it
    /// differs (a new character takes the default slot's). `None`: keep
    /// `live`.
    pub fn enter(&mut self, character: &[u16], by_char: bool, live: u32) -> Option<u32> {
        let key = if by_char && character.len() <= MAX_NAME_UNITS {
            character.to_vec()
        } else {
            Vec::new()
        };
        if self.current.as_ref() == Some(&key) {
            return None;
        }
        // The live mask goes back into its slot. The first slot taken: the
        // live mask (Eden's global pref) is the default's only when the file
        // has no default (it may be the last session's character's).
        match self.current.take() {
            Some(old) => {
                self.store(old, live);
            }
            None if !self.slots.contains_key(&Vec::new()) => {
                self.store(Vec::new(), live);
            }
            None => {}
        }
        let default = self.slots.get(&Vec::new()).copied().unwrap_or(live);
        let mask = if let Some(&m) = self.slots.get(&key) {
            m
        } else {
            self.store(key.clone(), default);
            default
        };
        self.current = Some(key);
        (mask != live).then_some(mask)
    }

    /// The live mask changed: its slot follows. `true` when a slot moved
    /// (the file wants writing).
    pub fn changed(&mut self, live: u32) -> bool {
        let Some(key) = self.current.clone() else {
            return false;
        };
        if self.slots.get(&key) == Some(&live) {
            return false;
        }
        // A slot past `MAX_SLOTS` is not kept: nothing to write.
        self.store(key, live)
    }

    /// Stores `mask` in slot `key`; `false` when the slots are full and `key`
    /// is new.
    fn store(&mut self, key: Vec<u16>, mask: u32) -> bool {
        if self.slots.contains_key(&key) || self.slots.len() < MAX_SLOTS {
            self.slots.insert(key, mask);
            true
        } else {
            false
        }
    }

    /// The file's text.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for (name, mask) in &self.slots {
            if name.is_empty() {
                out.push_str(DEFAULT_TAG);
            } else {
                for u in name {
                    let _ = write!(out, "{u:04x}");
                }
            }
            let _ = writeln!(out, " {mask:x}");
        }
        out
    }

    /// A file's text back; no slots without the header.
    #[must_use]
    pub fn decode(text: &str) -> Self {
        let mut out = Self::default();
        let mut lines = text.lines();
        if lines.next().map(str::trim_end) != Some(HEADER) {
            return out;
        }
        for line in lines {
            let mut words = line.split_ascii_whitespace();
            let (Some(name), Some(mask)) = (words.next(), words.next()) else {
                continue;
            };
            let Ok(mask) = u32::from_str_radix(mask, 16) else {
                continue;
            };
            let key = if name == DEFAULT_TAG {
                Some(Vec::new())
            } else {
                unhex(name)
            };
            if let Some(key) = key {
                out.store(key, mask);
            }
        }
        out
    }
}

/// 4-hex units back; `None` for a bad length or digit, or past the bound.
fn unhex(s: &str) -> Option<Vec<u16>> {
    if s.is_empty()
        || !s.len().is_multiple_of(4)
        || s.len().checked_div(4).unwrap_or(0) > MAX_NAME_UNITS
    {
        return None;
    }
    (0..s.len())
        .step_by(4)
        .map(|i| u16::from_str_radix(s.get(i..i.saturating_add(4))?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{ByCharacter, HEADER, MAX_SLOTS};

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// Per character: each keeps its own mask; a new one starts from the
    /// default slot; switching the option off goes back to the default.
    /// Fails when the live mask is not stored into its old slot.
    #[test]
    fn each_character_keeps_its_own_pcons() {
        let mut b = ByCharacter::default();
        assert_eq!(
            b.enter(&u("Qz A"), true, 0b1),
            None,
            "a new one: the default (live)"
        );
        assert!(b.changed(0b11));
        assert_eq!(
            b.enter(&u("Qz B"), true, 0b11),
            Some(0b1),
            "B starts from the default"
        );
        assert!(b.changed(0b100));
        assert_eq!(b.enter(&u("Qz A"), true, 0b100), Some(0b11), "A's own");
        assert_eq!(
            b.enter(&u("Qz A"), false, 0b11),
            Some(0b1),
            "off: the default"
        );
        assert!(!b.changed(0b1), "unchanged");
    }

    /// The first map entry after a start keeps the file's default slot: a new
    /// character starts from it, not from the live mask (the last session's
    /// character's), which must not overwrite the default.
    #[test]
    fn the_first_entry_keeps_the_files_default() {
        let mut b = ByCharacter::decode(&format!("{HEADER}\n- 1\n"));
        assert_eq!(b.enter(&u("Qz C"), true, 0b100), Some(0b1));
        assert_eq!(
            b.enter(&u("Qz C"), false, 0b1),
            None,
            "the default is still 1"
        );
    }

    /// With every slot taken, a new character's mask is not kept, and a change
    /// to it asks for no file write (`changed` is not yes every frame).
    #[test]
    fn a_character_past_the_slots_asks_for_no_write() {
        let mut b = ByCharacter::default();
        let names: Vec<Vec<u16>> = (0..MAX_SLOTS).map(|k| u(&format!("Qz {k}"))).collect();
        for name in &names {
            b.enter(name, true, 1);
        }
        b.enter(&u("Qz new"), true, 1);
        assert!(!b.changed(2));
        assert!(!b.changed(2));
    }

    /// The slots round-trip; junk lines are skipped; no header, no slots.
    #[test]
    fn the_slots_round_trip() {
        let mut b = ByCharacter::default();
        b.enter(&u("Qz A"), true, 5);
        b.changed(7);
        let text = b.encode();
        assert!(text.starts_with(HEADER));
        let back = ByCharacter::decode(&format!("{text}zz 1\n0041 xyz\n"));
        let mut again = back.clone();
        assert_eq!(again.enter(&u("Qz A"), true, 0), Some(7));
        assert_eq!(ByCharacter::decode("nope\n- 1\n"), ByCharacter::default());
    }
}
