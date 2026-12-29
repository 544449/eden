//! GWToolbox's friend aliases (`Windows/FriendListWindow.cpp`): a
//! friend's alias (the friend-list name the account was added by) shown on
//! a whisper from one of their characters, and GWToolbox's store of each
//! friend's alias and the characters seen on them. **OURS** in Eden; it
//! sends nothing.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`mode`] | `FriendAliasType` `FriendListWindow.h:128` (`NONE`, `APPEND`, `REPLACE`); `Settings::show_alias_on_whisper = NONE` `:144` |
//! | [`apply`] | `AddFriendAliasToMessage` `FriendListWindow.cpp:925`–`:952`: the name is the first literal (`0x107` … `0x1`); nothing when the alias is the name; append `" (alias)"` after it, or replace the name's first occurrence |
//! | [`alias_for`] | `GetFriend(player_name)` (`uuid_by_name`: every alias and every known character name of a friend) |
//! | [`AliasStore`] | `friends.json`: per account `Guid` its type, alias and character names (`FriendRecord` `FriendListWindow.h:134`; `LoadFromFile` `:1338`, `SaveToFile` `:1390`) |
//!
//! Where GWToolbox shows aliases and Eden does: the incoming whisper
//! (`INCOMING_WHISPER`, string `0x66d`, Eden's `friends::whisper::LINE_TEXT`)
//! **done**; the outgoing whisper's echo (`OUTGOING_WHISPER`, `0x66e`,
//! `crate::chat::system_text`) **done**; GWToolbox's own friend list window (its alias column, hover) is
//! not built: Eden draws the client's Friends window, which shows the
//! friend name itself.
//!
//! The file is Eden's line format (the store keeps the profession of each
//! character in GWToolbox; Eden's friend table has none, so it is not
//! kept). Names are never logged.
//!
//! # Parsing (untrusted: a file on disk)
//!
//! - Minimum valid input: the [`HEADER`] line.
//! - Most it can allocate: [`MAX_FRIENDS`] friends × [`MAX_CHARACTERS`]
//!   names of at most [`MAX_NAME_UNITS`] units.
//! - A line that does not parse is skipped; a bad header is an error.
//!
//! Source: behaviour from GWToolbox++ `FriendListWindow.{h,cpp}`
//! (`origin/dev` `090f4ef59`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::friends::FriendTable;
use crate::hex_units;

#[cfg(test)]
mod tests;

/// `FriendAliasType`, the pref's values.
pub mod mode {
    /// `NONE` (GWToolbox's default).
    pub const NONE: u32 = 0;
    /// `APPEND`: `"name (alias)"`.
    pub const APPEND: u32 = 1;
    /// `REPLACE`: the alias for the name.
    pub const REPLACE: u32 = 2;
}

/// The file's first line.
pub const HEADER: &str = "eden-friend-aliases 1";
/// The most bytes a caller reads of a file.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// The most friends kept.
pub const MAX_FRIENDS: usize = 1_000;
/// The most character names kept per friend.
pub const MAX_CHARACTERS: usize = 64;
/// The most units in a name (the client's are 20).
pub const MAX_NAME_UNITS: usize = 64;
/// A literal's opening units (`0x107`, after the `0x108` lead).
const LITERAL: u16 = 0x107;

/// `AddFriendAliasToMessage`: `line` with `alias` shown by `m`; `None` when
/// nothing changes (mode none, no literal, the alias is the name, or the
/// name is not found again for a replace).
#[must_use]
pub fn apply(line: &[u16], alias: &[u16], m: u32) -> Option<Vec<u16>> {
    if m == mode::NONE {
        return None;
    }
    // Positions inside `line`: the sums stay at most its length.
    let start = line.iter().position(|&u| u == LITERAL)?.saturating_add(1);
    let end = start.saturating_add(
        line.get(start..)?
            .iter()
            .position(|&u| u == eden_text::TERM_INTERMEDIATE)?,
    );
    let name = line.get(start..end)?;
    if alias == name || alias.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(line.len().saturating_add(alias.len()).saturating_add(3));
    match m {
        mode::APPEND => {
            out.extend_from_slice(line.get(..end)?);
            out.extend(" (".encode_utf16());
            out.extend_from_slice(alias);
            out.push(u16::from(b')'));
            out.extend_from_slice(line.get(end..)?);
        }
        mode::REPLACE => {
            let at = line.windows(name.len()).position(|w| w == name)?;
            out.extend_from_slice(line.get(..at)?);
            out.extend_from_slice(alias);
            out.extend_from_slice(line.get(at.saturating_add(name.len())..)?);
        }
        _ => return None,
    }
    Some(out)
}

/// One stored friend.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Stored {
    /// The friend category.
    pub category: u8,
    /// The alias (the friend name).
    pub alias: Vec<u16>,
    /// The character names seen on them.
    pub characters: BTreeSet<Vec<u16>>,
}

impl std::fmt::Debug for Stored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Stored(category {}, [{} units], {} characters)",
            self.category,
            self.alias.len(),
            self.characters.len()
        )
    }
}

/// GWToolbox's friend store: by account `Guid`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AliasStore {
    friends: BTreeMap<[u8; 16], Stored>,
}

impl std::fmt::Debug for AliasStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AliasStore({} friends)", self.friends.len())
    }
}

/// Why a file was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The first line is not [`HEADER`].
    #[error("not an Eden friend alias file (or another version)")]
    Header,
}

/// A `Guid` from 32 hex digits.
fn guid(s: &str) -> Option<[u8; 16]> {
    /// Hex digits per byte.
    const DIGITS: usize = 2;
    let mut out = [0u8; 16];
    if s.len() != out.len().saturating_mul(DIGITS) {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(
            s.get(i.saturating_mul(DIGITS)..i.saturating_add(1).saturating_mul(DIGITS))?,
            16,
        )
        .ok()?;
    }
    Some(out)
}

impl AliasStore {
    /// The live friend table into the store (`SetFriend`): each entry with
    /// a `Guid` and an alias, its category and current character kept;
    /// `true` when the store changed.
    pub fn observe(&mut self, table: &FriendTable) -> bool {
        let mut changed = false;
        for f in table.entries() {
            if f.guid == [0; 16] || f.friend_name.is_empty() || f.friend_name.len() > MAX_NAME_UNITS
            {
                continue;
            }
            if !self.friends.contains_key(&f.guid) && self.friends.len() >= MAX_FRIENDS {
                continue;
            }
            let s = self.friends.entry(f.guid).or_default();
            if s.category != f.category || s.alias != f.friend_name {
                s.category = f.category;
                s.alias.clone_from(&f.friend_name);
                changed = true;
            }
            // An offline friend's character name mirrors the friend name
            // (the friend table's add): not a character.
            let c = &f.character_name;
            if !c.is_empty()
                && *c != f.friend_name
                && c.len() <= MAX_NAME_UNITS
                && s.characters.len() < MAX_CHARACTERS
                && s.characters.insert(c.clone())
            {
                changed = true;
            }
        }
        changed
    }

    /// The stored friend with character `name`.
    #[must_use]
    pub fn by_character(&self, name: &[u16]) -> Option<&Stored> {
        self.friends.values().find(|s| s.characters.contains(name))
    }

    /// The file's text.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for (g, s) in &self.friends {
            let mut id = String::with_capacity(32);
            for b in g {
                let _ = write!(id, "{b:02x}");
            }
            let _ = write!(out, "{id} {} {}", s.category, hex_units::encode(&s.alias));
            for c in &s.characters {
                let _ = write!(out, " {}", hex_units::encode(c));
            }
            out.push('\n');
        }
        out
    }

    /// A file's text back (module docs: the bounds).
    ///
    /// # Errors
    ///
    /// [`DecodeError::Header`] when the first line is not [`HEADER`].
    pub fn decode(text: &str) -> Result<Self, DecodeError> {
        let mut lines = text.lines();
        if lines.next().map(str::trim_end) != Some(HEADER) {
            return Err(DecodeError::Header);
        }
        let mut out = Self::default();
        for line in lines {
            if out.friends.len() >= MAX_FRIENDS {
                break;
            }
            let mut words = line.split_ascii_whitespace();
            let (Some(g), Some(category), Some(alias)) = (
                words.next().and_then(guid),
                words.next().and_then(|w| w.parse::<u8>().ok()),
                words
                    .next()
                    .and_then(|w| hex_units::decode_name(w, MAX_NAME_UNITS)),
            ) else {
                continue;
            };
            let characters = words
                .filter_map(|w| hex_units::decode_name(w, MAX_NAME_UNITS))
                .take(MAX_CHARACTERS)
                .collect();
            out.friends.insert(
                g,
                Stored {
                    category,
                    alias,
                    characters,
                },
            );
        }
        Ok(out)
    }
}

/// `GetFriend(name)`'s alias: the live table's entry with that character
/// (any category, as GWToolbox's list holds them all), else the stored
/// friend who was seen on it.
#[must_use]
pub fn alias_for<'a>(
    table: &'a FriendTable,
    store: &'a AliasStore,
    name: &[u16],
) -> Option<&'a [u16]> {
    table
        .find_by_character(name)
        .map(|f| f.friend_name.as_slice())
        .filter(|a| !a.is_empty())
        .or_else(|| store.by_character(name).map(|s| s.alias.as_slice()))
}
