//! What the Control page calls a key and an action, from the two tables
//! [`ACTION_TEXT_IDS`] and [`KEY_NAME_IDS`].
//!
//! **An action** is `0x80..0x12a`; its row is `{name id, description id}`.
//! Families of numbered actions pass their number as `%num1%` (and a hero's
//! skill its hero as `%num2%`):
//!
//! | Actions | `%num1%` | `%num2%` |
//! |---|---|---|
//! | `0x81..=0x84` | `code − 0x80` (weapon set 1–4) | |
//! | `0x96..=0x9d` | `code − 0x95` | |
//! | `0xa4..=0xab` | `code − 0xa3` (skill 1–8) | |
//! | `0xb4..=0xb5` | `code − 0xb3` (bag 1–2) | |
//! | `0xc6..=0xc9` | `code − 0xbd` | |
//! | `0xe5..=0xec`, `0xed..`, `0xf5..`, `0x106..`, `0x10e..`, `0x116..`, `0x11e..=0x125` | the skill, 1–8 | the hero, 1–7 |
//!
//! **A key** (a UI key) with a printable character is
//! that character: the client asks the OS for the character of the key's
//! US-layout scan code in the user's layout; Eden shows the US character
//! (assumed equal for the letters and digits of every Latin layout; the
//! punctuation may differ). Numpad keys never take that path. Otherwise the key
//! table's id, numbered for F1–F12 (`code − 0x1f`), the numpad digits (`code −
//! 0x5f`) and the mouse buttons (`code − 0x6a`).

use crate::ui_strings::StringKey;

use super::KeySlot;

/// The first action code.
pub const ACTION_FIRST: u16 = 0x80;
/// One past the last action code.
pub const ACTION_END: u16 = 0x12a;

/// How a key is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyLabel {
    /// A printable key: its character.
    Char(char),
    /// A client string.
    Text(StringKey),
}

/// The two tables, decoded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyNames {
    /// `{name, description}` per action from [`ACTION_FIRST`].
    actions: Vec<(u32, u32)>,
    /// One text id per key.
    keys: Vec<u32>,
}

/// How many actions there are.
const ACTION_COUNT: usize = (ACTION_END - ACTION_FIRST) as usize;

/// The client's key name text ids, one per key code.
#[rustfmt::skip]
pub const KEY_NAME_IDS: [u32; super::SLOT_COUNT] = [
    0x5f1, 0x5f2, 0x5f3, 0x5f4, 0x5f5, 0x5f6, 0x5f7, 0x5f8, 0x5f9, 0x5fa,
    0x5fb, 0x5fc, 0x5fd, 0x5fe, 0x5ff, 0x600, 0x601, 0x602, 0x603, 0x604,
    0x605, 0x606, 0x607, 0x608, 0x609, 0x60a, 0x60b, 0x60c, 0x60d, 0x60e,
    0x60f, 0x610, 0x611, 0x611, 0x611, 0x611, 0x611, 0x611, 0x611, 0x611,
    0x611, 0x611, 0x611, 0x611, 0x1, 0x1, 0x1, 0x1, 0x4, 0x4,
    0x4, 0x4, 0x4, 0x4, 0x4, 0x4, 0x4, 0x4, 0x1, 0x1,
    0x1, 0x1, 0x1, 0x1, 0x1, 0x612, 0x613, 0x614, 0x615, 0x616,
    0x617, 0x618, 0x619, 0x61a, 0x61b, 0x61c, 0x61d, 0x61e, 0x61f, 0x620,
    0x621, 0x622, 0x623, 0x624, 0x625, 0x626, 0x627, 0x628, 0x629, 0x62a,
    0x62b, 0x62c, 0x62d, 0x62e, 0x62f, 0x630, 0x630, 0x630, 0x630, 0x630,
    0x630, 0x630, 0x630, 0x630, 0x630, 0x631, 0x632, 0x633, 0x633, 0x633,
    0x633, 0x633, 0x634, 0x635, 0x636, 0x637, 0x1,
];

/// The client's `{name, description}` text ids per action from
/// [`ACTION_FIRST`].
#[rustfmt::skip]
pub const ACTION_TEXT_IDS: [(u32, u32); ACTION_COUNT] = [
    (0x589, 0x58a), (0x58d, 0x58e), (0x58d, 0x58e), (0x58d, 0x58e),
    (0x58d, 0x58e), (0x59b, 0x59c), (0x59d, 0x59e), (0x59f, 0x5a0),
    (0x5a1, 0x5a2), (0x5c3, 0x5c4), (0x5a9, 0x5aa), (0x5ab, 0x5ac),
    (0x5ad, 0x5ae), (0x5b3, 0x5b4), (0x5b7, 0x5b8), (0xc578, 0xc579),
    (0x5bf, 0x5c0), (0x5c7, 0x5c8), (0x5c9, 0x5ca), (0x5cb, 0x5cc),
    (0x5c5, 0x5c6), (0x5d5, 0x5d6), (0x5d7, 0x5d8), (0x5d7, 0x5d8),
    (0x5d7, 0x5d8), (0x5d7, 0x5d8), (0x5d7, 0x5d8), (0x5d7, 0x5d8),
    (0x5d7, 0x5d8), (0x5d7, 0x5d8), (0x5d9, 0x5da), (0x5db, 0x5dc),
    (0x5dd, 0x5de), (0x5e1, 0x5e2), (0x5e5, 0x5e6), (0x5e7, 0x5e8),
    (0x5e9, 0x5ea), (0x5e9, 0x5ea), (0x5e9, 0x5ea), (0x5e9, 0x5ea),
    (0x5e9, 0x5ea), (0x5e9, 0x5ea), (0x5e9, 0x5ea), (0x5e9, 0x5ea),
    (0x5eb, 0x5ec), (0x5ef, 0x5f0), (0x5c1, 0x5c2), (0x58b, 0x58c),
    (0x597, 0x598), (0x5ed, 0x5ee), (0x591, 0x592), (0x593, 0x594),
    (0x595, 0x596), (0x595, 0x596), (0x5af, 0x5b0), (0x58f, 0x590),
    (0x5df, 0x5e0), (0x5a5, 0x5a6), (0x5a7, 0x5a8), (0x5e3, 0x5e4),
    (0x5cd, 0x5ce), (0x5b9, 0x5ba), (0x5bd, 0x5be), (0x5b5, 0x5b6),
    (0x599, 0x59a), (0x5a3, 0x5a4), (0x5b1, 0x5b2), (0x5cf, 0x5d0),
    (0x5d1, 0x5d2), (0x5d3, 0x5d4), (0x5d7, 0x5d8), (0x5d7, 0x5d8),
    (0x5d7, 0x5d8), (0x5d7, 0x5d8), (0x7978, 0x7ac0), (0x7ac1, 0x7ac2),
    (0x8f5e, 0x8f5f), (0x8f1a, 0x8f1b), (0x8f1c, 0x8f1d), (0x8f1e, 0x8f1f),
    (0x7976, 0x7977), (0xc57c, 0xc57d), (0xc57e, 0xc57f), (0xc580, 0xc581),
    (0xc582, 0xc583), (0xc584, 0xc585), (0xc570, 0xc571), (0xc572, 0xc573),
    (0xc574, 0xc575), (0xc576, 0xc577), (0xc57a, 0xc57b), (0xcc32, 0xcc33),
    (0xdba1, 0xdba2), (0xdba3, 0xdba4), (0xdba5, 0xdba6), (0xe599, 0xe59a),
    (0xf0e5, 0xf0e6), (0xf0e7, 0xf0e8), (0xf0e9, 0xf0ea), (0xe9e9, 0xe9ea),
    (0x10dec, 0x10ded), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x157f7, 0x157f8), (0x16e19, 0x16e1a), (0x16e1b, 0x16e1c),
    (0x16e1d, 0x16e1e), (0x16e1f, 0x16e20), (0x187c0, 0x187c1), (0x187c2, 0x187c3),
    (0x187c4, 0x187c5), (0x187c6, 0x187c7), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c),
    (0x13c3b, 0x13c3c), (0x13c3b, 0x13c3c), (0x16e11, 0x16e12), (0x16e13, 0x16e14),
    (0x16e15, 0x16e16), (0x16e17, 0x16e18),
];

/// The `u32`s of `bytes`, little-endian.
fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes
        .as_chunks::<{ size_of::<u32>() }>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
}

/// The US character of a printable key, if any.
fn key_char(code: u8) -> Option<char> {
    Some(match code {
        0x03 => '\'',
        0x04 => '\\',
        0x06 => ',',
        0x07 => '-',
        0x08 => '=',
        0x0a => '[',
        0x0c => '.',
        0x0d => ']',
        0x0e => ';',
        0x0f => '/',
        0x11 => '`',
        0x30..=0x39 | 0x41..=0x5a => char::from(code),
        _ => return None,
    })
}

impl KeyNames {
    /// The client's tables ([`ACTION_TEXT_IDS`], [`KEY_NAME_IDS`]).
    #[must_use]
    pub fn client() -> Self {
        Self {
            actions: ACTION_TEXT_IDS.to_vec(),
            keys: KEY_NAME_IDS.to_vec(),
        }
    }

    /// The tables from their raw bytes (`{u32, u32}` rows, `u32` keys).
    #[must_use]
    pub fn from_tables(actions: &[u8], keys: &[u8]) -> Self {
        let a: Vec<u32> = words(actions).collect();
        Self {
            actions: a
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[name, description]| (name, description))
                .collect(),
            keys: words(keys).collect(),
        }
    }

    /// Whether the tables were read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    /// The action codes, in order.
    pub fn actions(&self) -> impl Iterator<Item = u16> + '_ {
        (ACTION_FIRST..).zip(&self.actions).map(|(code, _)| code)
    }

    fn row(&self, action: u16) -> Option<(u32, u32)> {
        let at = usize::from(action.checked_sub(ACTION_FIRST)?);
        self.actions.get(at).copied()
    }

    /// `action`'s name.
    #[must_use]
    pub fn action_name(&self, action: u16) -> Option<StringKey> {
        let (id, _) = self.row(action)?;
        let one = |base: u16| u32::from(action.saturating_sub(base));
        let nums: Option<[u32; 2]> = match action {
            0x81..=0x84 => Some([one(0x80), 0]),
            0x96..=0x9d => Some([one(0x95), 0]),
            0xa4..=0xab => Some([one(0xa3), 0]),
            0xb4..=0xb5 => Some([one(0xb3), 0]),
            0xc6..=0xc9 => Some([one(0xbd), 0]),
            _ => None,
        };
        if let Some([n, _]) = nums {
            return StringKey::numbered(id, &[n]);
        }
        // A hero's skill: eight per hero, seven heroes.
        let heroes: [u16; 7] = [0xe5, 0xed, 0xf5, 0x106, 0x10e, 0x116, 0x11e];
        for (hero, &first) in (1u32..).zip(&heroes) {
            if (first..first.saturating_add(8)).contains(&action) {
                let skill = u32::from(action.saturating_sub(first)).saturating_add(1);
                return StringKey::numbered(id, &[skill, hero]);
            }
        }
        Some(StringKey::Id(id))
    }

    /// `action`'s description.
    #[must_use]
    pub fn action_description(&self, action: u16) -> Option<StringKey> {
        self.row(action).map(|(_, id)| StringKey::Id(id))
    }

    /// What the key in `slot` is called.
    #[must_use]
    pub fn key_name(&self, slot: KeySlot) -> Option<KeyLabel> {
        let code = slot.code();
        if let Some(c) = key_char(code) {
            return Some(KeyLabel::Char(c));
        }
        let id = *self.keys.get(usize::from(code))?;
        let n = |base: u8| u32::from(code.saturating_sub(base));
        let key = match code {
            0x20..=0x2b => StringKey::numbered(id, &[n(0x1f)])?,
            0x5f..=0x68 => StringKey::numbered(id, &[n(0x5f)])?,
            0x6b..=0x6f => StringKey::numbered(id, &[n(0x6a)])?,
            _ => StringKey::Id(id),
        };
        Some(KeyLabel::Text(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The client's tables: every action from `0x80` has a row, F2's name
    /// carries its number, a hero skill its skill and hero.
    #[test]
    fn the_client_tables_name_keys_and_actions() {
        let names = KeyNames::client();
        assert_eq!(names.actions().count(), ACTION_COUNT);
        assert_eq!(names.actions().last(), Some(ACTION_END - 1));
        assert_eq!(names.action_name(0x80), Some(StringKey::Id(0x589)));
        assert_eq!(names.action_description(0x80), Some(StringKey::Id(0x58a)));
        assert_eq!(names.action_name(0x82), StringKey::numbered(0x58d, &[2]));
        assert_eq!(
            names.action_name(0xee),
            StringKey::numbered(0x13c3b, &[2, 2])
        );
        let slot = |c| KeySlot::new(c).expect("a slot");
        assert_eq!(
            names.key_name(slot(0x21)),
            StringKey::numbered(0x611, &[2]).map(KeyLabel::Text)
        );
        assert_eq!(
            names.key_name(slot(0x15)),
            Some(KeyLabel::Text(StringKey::Id(0x606)))
        );
    }

    #[test]
    fn numbered_families_carry_their_numbers() {
        let actions: Vec<u8> = (0..0xaau32)
            .flat_map(|i| [0x1000 + i, 0x2000 + i])
            .flat_map(u32::to_le_bytes)
            .collect();
        let keys: Vec<u8> = (0..0x75u32)
            .flat_map(|i| (0x3000 + i).to_le_bytes())
            .collect();
        let names = KeyNames::from_tables(&actions, &keys);
        assert_eq!(names.actions().count(), 0xaa);
        assert_eq!(names.action_name(0x80), Some(StringKey::Id(0x1000)));
        assert_eq!(names.action_name(0x82), StringKey::numbered(0x1002, &[2]));
        assert_eq!(names.action_name(0xab), StringKey::numbered(0x102b, &[8]));
        assert_eq!(
            names.action_name(0xee),
            StringKey::numbered(0x106e, &[2, 2])
        );
        assert_eq!(names.action_name(0x12a), None);
        let slot = |c| KeySlot::new(c).expect("a slot");
        assert_eq!(names.key_name(slot(0x57)), Some(KeyLabel::Char('W')));
        assert_eq!(
            names.key_name(slot(0x2a)),
            StringKey::numbered(0x302a, &[11]).map(KeyLabel::Text)
        );
        assert_eq!(
            names.key_name(slot(0x15)),
            Some(KeyLabel::Text(StringKey::Id(0x3015)))
        );
    }
}
