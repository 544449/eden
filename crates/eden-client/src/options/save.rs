//! Saving the Options model's prefs back to the account, as the client does:
//! the whole ACCT blob (`CtoA 33`/`32`), and
//! the current character's CHAR blob (`CtoS 0x45`, [`build_char_upload`]),
//! each rebuilt from the last one the server gave (or Eden sent), with the
//! model's own values patched in **only where the client's own range admits
//! them**.
//!
//! ```text
//! base (AtoC 22, or the last upload) ──decode──▶ AccountBlob { f K s v w }
//! OptionsPrefs::set_values (ACCT rows) ──filter(RANGES)──▶ sent / withheld
//! AccountBlob, patched ──encode (f K s v w)──▶ the upload
//! ```
//!
//! - **What is sent** is the client's ACCT prefs save's blob
//!   — version 8, then `'f'`
//!   (every ACCT flag), `'K'`, `'s'`, `'v'` (every ACCT value) and `'w'`, in
//!   that order. `'K'`, `'s'` and `'w'` are the base's bodies, copied: Eden
//!   authors none of them.
//! - **The range table** is [`RANGES`]. A
//!   set value with no row, or outside its row, is [`Withheld`]: the base's
//!   value goes out instead, and the caller logs the pref by name.
//! - **A base Eden does not fully understand is not sent from**: it must walk
//!   clean, be version 8, carry `f K s v w` once each, carry exactly the ACCT
//!   presence sets, and its `'f'` and `'v'` must re-encode byte-identical
//!   ([`BaseError`]).
//! - **When** ([`SaveSchedule`]): 3 s after the first change, the deadline only
//!   shrinking; a flush that cannot send leaves the dirty bit, and the next
//!   change flushes at once. There is no off switch: every change goes to the
//!   server, as the client's.
//!
//! # Binary parsing
//!
//! - **Minimum valid input:** the version and the five records; anything
//!   less is [`BaseError`].
//! - **Maximum allocation:** the base's length, which is refused past
//!   [`MAX_BLOB`] (the client's own bound on its auth data).
//! - **Truncation, unknown version, invalid offset:** every record is
//!   bounds-checked against the buffer; a version other than 8, a record
//!   that overruns, a duplicate or unknown tag is [`BaseError`].

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::wire::{Location, flags, values};
use super::{OptionsPrefs, PrefId, flag, value};
use crate::prefs::{
    ACCOUNT_VERSION, CHARACTER_VERSION, RECORD_HEADER_LEN, TAG_FLAGS, TAG_KEY_BINDS, TAG_VALUES,
};

/// `'s'`: the location's strings (`SlotOrder` for the account).
pub const TAG_STRINGS: u8 = b's';
/// `'w'`: the location's windows off their defaults.
pub const TAG_WINDOWS: u8 = b'w';

/// The largest blob the client sends.
pub const MAX_BLOB: usize = 0x800;

/// The first volatility delay: a pref change flushes 3 s after the first one.
pub const FLUSH_DELAY: Duration = Duration::from_secs(3);

/// The second volatility delay: a window placed flushes 30 s after the
/// location's first change.
pub const WINDOW_FLUSH_DELAY: Duration = Duration::from_secs(30);

/// What the client lets a pref hold before it saves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientRange {
    /// A flag: one bit in the `'f'` record.
    Bool,
    /// `min..=max`.
    Range(u32, u32),
    /// One of these.
    Set(&'static [u32]),
}

impl ClientRange {
    /// Whether the client could hold `value`.
    #[must_use]
    pub const fn admits(self, value: u32) -> bool {
        match self {
            Self::Bool => value <= 1,
            Self::Range(min, max) => value >= min && value <= max,
            Self::Set(set) => {
                let mut rest = set;
                while let [first, tail @ ..] = rest {
                    if *first == value {
                        return true;
                    }
                    rest = tail;
                }
                false
            }
        }
    }
}

/// One range-table row: an ACCT pref Eden's model may change, its
/// client range, and what enforces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveRange {
    /// The pref.
    pub id: PrefId,
    /// The client's range.
    pub range: ClientRange,
    /// The routine that enforces it (the citation).
    pub enforced_by: &'static str,
}

/// Every flag is one bit in the `'f'` record.
const FLAG_BIT: &str = "the prefs save's 'f' writer";

const fn bit(index: u8) -> SaveRange {
    SaveRange {
        id: PrefId::Flag(index),
        range: ClientRange::Bool,
        enforced_by: FLAG_BIT,
    }
}

/// The client's generic value clamp: values 7..=39 each have a `min..=max`,
/// and a value outside it becomes `min`.
const VALUE_CLAMP: &str = "the client's value clamp";

/// The model's own domain, where the client does not clamp the pref.
const MODEL_DOMAIN: &str = "the model's domain (the client does not clamp it)";

/// A value row under the client's clamp.
const fn clamped(index: u8, min: u32, max: u32) -> SaveRange {
    SaveRange {
        id: PrefId::Value(index),
        range: ClientRange::Range(min, max),
        enforced_by: VALUE_CLAMP,
    }
}

/// The ACCT and CHAR prefs the model owns, each with
/// the client's range. Nothing else at either location is ever changed by
/// Eden.
pub const RANGES: &[SaveRange] = &[
    // ACCT.
    SaveRange {
        id: PrefId::ChatFilter,
        range: ClientRange::Range(0, 2),
        enforced_by: MODEL_DOMAIN,
    },
    clamped(value::CLOCK_MODE, 0, 2),
    // The territory choice: what the district picker stores.
    SaveRange {
        id: PrefId::Value(value::DISTRICT_LAST_TERRITORY),
        range: ClientRange::Set(&super::DISTRICT_TERRITORIES),
        enforced_by: MODEL_DOMAIN,
    },
    SaveRange {
        id: PrefId::Value(value::DISTRICT_LAST_LANGUAGE),
        range: ClientRange::Set(&crate::maps::world_map::district::EUROPE_LANGUAGES),
        enforced_by: MODEL_DOMAIN,
    },
    bit(flag::SKILL_FLOATER_TEXT),
    bit(flag::SHOW_KRGB),
    bit(flag::DOUBLE_CLICK_DISABLED),
    bit(flag::INVERT_CAMERA),
    bit(flag::MOUSE_WALKING),
    bit(flag::CONCISE_SKILL_TEXT),
    bit(flag::NO_EFFECT_TIPS),
    bit(flag::NO_SKILLBAR_TIPS),
    bit(flag::AUTO_TARGET_FOES),
    bit(flag::AUTO_TARGET_OTHERS),
    bit(flag::NEARBY_NAMES_PVP),
    bit(flag::NO_NAME_FADE),
    bit(flag::DOUBLE_TAP_WALK),
    bit(flag::KEEP_WINDOWS_ON_ESCAPE),
    bit(flag::MISSION_MAP_INSET),
    bit(flag::WHISPERS_FRIENDS_ONLY),
    bit(flag::CHAT_TIMESTAMPS),
    bit(flag::COLLAPSED_BAGS),
    bit(flag::ITEM_RARITY_BORDER),
    bit(flag::ALLY_NAMES),
    bit(flag::FOE_NAMES),
    bit(flag::LOCK_COMPASS),
    bit(flag::LEGACY_MISSION_BUTTON),
    bit(flag::PARTY_SEARCH_SHUT[0]),
    bit(flag::PARTY_SEARCH_SHUT[1]),
    bit(flag::PARTY_SEARCH_SHUT[2]),
    bit(flag::PARTY_SEARCH_SHUT[3]),
    bit(flag::PARTY_SEARCH_SHUT[4]),
    bit(flag::PARTY_SEARCH_ALL_LANGUAGES),
    // CHAR (`CtoS 0x45`, the current character only).
    bit(flag::WEAPON_SET_1),
    bit(flag::WEAPON_SET_1 + 1),
    bit(flag::WEAPON_SET_1 + 2),
    bit(flag::WEAPON_SET_1 + 3),
    bit(flag::SHOW_SPEND_ATTRIBUTES),
];

/// `id`'s row, if Eden may save it.
#[must_use]
pub fn range(id: PrefId) -> Option<&'static SaveRange> {
    RANGES.iter().find(|r| r.id == id)
}

/// Whether `id` lives at the account: a change to it dirties the account blob.
#[must_use]
pub fn is_account_pref(id: PrefId) -> bool {
    match id {
        PrefId::ChatFilter => true,
        PrefId::Flag(i) => flags()
            .get(usize::from(i))
            .is_some_and(|w| w.1 == Location::Acct),
        PrefId::Value(i) => values()
            .get(usize::from(i))
            .is_some_and(|w| w.1 == Location::Acct),
        _ => false,
    }
}

/// Whether `id` lives with the character: a change to it dirties the current
/// character's blob.
#[must_use]
pub fn is_char_pref(id: PrefId) -> bool {
    match id {
        PrefId::Flag(i) => flags()
            .get(usize::from(i))
            .is_some_and(|w| w.1 == Location::Char),
        PrefId::Value(i) => values()
            .get(usize::from(i))
            .is_some_and(|w| w.1 == Location::Char),
        _ => false,
    }
}

/// Why a set value stayed out of the upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Withheld {
    /// Outside the client's range for it.
    OutOfRange,
    /// No range known for it (no [`RANGES`] row).
    UnknownRange,
}

/// [`filter`]'s answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filtered {
    /// In range: these go out.
    pub sent: Vec<(PrefId, u32)>,
    /// Kept out, each with its reason.
    pub withheld: Vec<(PrefId, u32, Withheld)>,
}

/// `changes` through [`RANGES`]: in range is sent; out of range or with no
/// row is withheld.
#[must_use]
pub fn filter(changes: &[(PrefId, u32)]) -> Filtered {
    let mut out = Filtered::default();
    for &(id, v) in changes {
        match range(id) {
            Some(row) if row.range.admits(v) => out.sent.push((id, v)),
            Some(_) => out.withheld.push((id, v, Withheld::OutOfRange)),
            None => out.withheld.push((id, v, Withheld::UnknownRange)),
        }
    }
    out
}

/// The model's own values (the file's and the window's, not the imported
/// ones) for prefs that live at the account.
#[must_use]
pub fn account_changes(prefs: &OptionsPrefs) -> Vec<(PrefId, u32)> {
    prefs
        .set_values()
        .filter(|&(id, _)| is_account_pref(id))
        .collect()
}

/// Why a base blob is not sent from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BaseError {
    /// Past [`MAX_BLOB`].
    #[error("the account prefs blob is {0} bytes, past the client's 0x800")]
    TooLong(usize),
    /// Shorter than its version, or not version 8.
    #[error("the account prefs blob is not version 8")]
    Version,
    /// A record overruns the buffer or its own fields.
    #[error("the account prefs blob's '{}' record is malformed", char::from(*.0))]
    Malformed(u8),
    /// A tag the account writer does not write, or one twice.
    #[error("the account prefs blob has an unexpected '{}' record", char::from(*.0))]
    Unexpected(u8),
    /// One of `f K s v w` is missing.
    #[error("the account prefs blob has no '{}' record", char::from(*.0))]
    Missing(u8),
    /// The presence set is not exactly the account's.
    #[error("the account prefs blob's '{}' presence is not the account set", char::from(*.0))]
    Presence(u8),
    /// The record does not re-encode byte-identical: Eden does not read it
    /// as the client wrote it.
    #[error("the account prefs blob's '{}' record does not re-encode as read", char::from(*.0))]
    Reencode(u8),
}

/// A location's blob (ACCT or CHAR), as far as the writer needs it: the
/// flags and values by serial id, the other records as their bodies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrefBlob {
    /// The account or the character.
    location: Location,
    /// `'f'`: serial → on.
    pub flags: BTreeMap<u32, bool>,
    /// `'K'`'s body (the account's only; empty for a character).
    pub key_binds: Vec<u8>,
    /// `'s'`'s body.
    pub strings: Vec<u8>,
    /// `'v'`: serial → disk value.
    pub values: BTreeMap<u32, u32>,
    /// `'w'`'s body.
    pub windows: Vec<u8>,
}

/// The account's [`PrefBlob`].
pub type AccountBlob = PrefBlob;

/// The largest character blob the client stores.
pub const MAX_CHAR_BLOB: usize = 0x100;

/// The serials of `table` at `location`.
fn serials_at(table: &[super::wire::Wire], location: Location) -> impl Iterator<Item = u32> + '_ {
    table
        .iter()
        .filter(move |w| w.1 == location)
        .map(|&(serial, _)| u32::from(serial))
}

/// A record's body, as the client appends it.
fn push_record(out: &mut Vec<u8>, tag: u8, body: &[u8]) {
    out.push(tag);
    let len = u16::try_from(body.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(body);
}

/// A bit array over `serials` as `u32` words, grown to the highest serial
/// (`serial >> 5 + 1` words), little-endian.
fn bit_words(serials: impl Iterator<Item = u32>) -> Vec<u8> {
    let serials: Vec<u32> = serials.collect();
    let words = serials
        .iter()
        .max()
        .map_or(0, |&s| (s >> 5).saturating_add(1));
    let mut bytes = vec![0u8; usize::try_from(words).unwrap_or(0).saturating_mul(4)];
    for s in serials {
        if let Some(byte) = usize::try_from(s >> 3).ok().and_then(|i| bytes.get_mut(i)) {
            *byte |= 1 << (s & 7);
        }
    }
    bytes
}

/// The serials set in `bits`.
fn set_bits(bits: &[u8]) -> Vec<u32> {
    let mut out = Vec::new();
    for (byte, &b) in bits.iter().enumerate() {
        for bit in 0..8u32 {
            if b & (1 << bit) != 0 {
                let base = u32::try_from(byte).unwrap_or(u32::MAX).saturating_mul(8);
                out.push(base.saturating_add(bit));
            }
        }
    }
    out
}

/// `'f'`'s body: `u8 n; presence[n]; values[n]`, presence = every flag at
/// `location`, `n` = the words × 4.
fn encode_flags(location: Location, flags: &BTreeMap<u32, bool>) -> Vec<u8> {
    let presence = bit_words(serials_at(super::wire::flags(), location));
    let on = bit_words(flags.iter().filter(|&(_, &v)| v).map(|(&s, _)| s));
    let n = presence.len();
    let mut body = vec![u8::try_from(n).unwrap_or(u8::MAX)];
    body.extend_from_slice(&presence);
    body.extend((0..n).map(|i| on.get(i).copied().unwrap_or(0)));
    body
}

/// The client's bit output: LSB first; the flush pads.
#[derive(Default)]
struct BitOutput {
    out: Vec<u8>,
    rack: u64,
    count: u32,
}

impl BitOutput {
    /// `Write(n, value)`, `n <= 32`, `value` fitting in `n` bits.
    fn write(&mut self, n: u32, value: u32) {
        let mask = if n >= 32 {
            u64::from(u32::MAX)
        } else {
            (1u64 << n).saturating_sub(1)
        };
        self.rack |= (u64::from(value) & mask) << self.count;
        self.count = self.count.saturating_add(n);
        while self.count >= 8 {
            self.out.push(u8::try_from(self.rack & 0xff).unwrap_or(0));
            self.rack >>= 8;
            self.count = self.count.saturating_sub(8);
        }
    }

    /// The flush: the last partial byte, zero-padded.
    fn flush(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.out.push(u8::try_from(self.rack & 0xff).unwrap_or(0));
        }
        self.out
    }
}

/// The writer's width code: `h = high bit position(v) + 1` (`high bit position(0)
/// == 0`), then `3` from 16 bits, `2` from 8, `1` from 4, else `0`
/// — so 8.=15 take 8 bits.
#[must_use]
pub const fn width_code(value: u32) -> u32 {
    let h = if value == 0 {
        1
    } else {
        u32::BITS.saturating_sub(value.leading_zeros())
    };
    if h >= 16 {
        3
    } else if h >= 8 {
        2
    } else if h >= 4 {
        1
    } else {
        0
    }
}

/// `'v'`'s body: `u8 n; presence[n]`, then per value at `location`
/// ascending `Write(2, k); Write(4 << k, v)`, flushed (CHAR has none: `00`).
fn encode_values(location: Location, values: &BTreeMap<u32, u32>) -> Vec<u8> {
    let presence = bit_words(serials_at(super::wire::values(), location));
    let mut body = vec![u8::try_from(presence.len()).unwrap_or(u8::MAX)];
    body.extend_from_slice(&presence);
    let mut bits = BitOutput::default();
    for serial in set_bits(&presence) {
        let v = values.get(&serial).copied().unwrap_or(0);
        let k = width_code(v);
        bits.write(2, k);
        bits.write(4 << k, v);
    }
    body.extend(bits.flush());
    body
}

/// The client's bit input over a `'v'` tail (as `crate::prefs` reads it).
struct BitInput<'a> {
    bytes: std::slice::Iter<'a, u8>,
    rack: u64,
    count: u32,
}

impl BitInput<'_> {
    fn read(&mut self, n: u32) -> Option<u32> {
        while self.count < n {
            let &byte = self.bytes.next()?;
            self.rack |= u64::from(byte) << self.count;
            self.count = self.count.saturating_add(8);
        }
        let mask = if n >= 32 {
            u64::from(u32::MAX)
        } else {
            (1u64 << n).saturating_sub(1)
        };
        let v = u32::try_from(self.rack & mask).ok()?;
        self.rack >>= n;
        self.count = self.count.saturating_sub(n);
        Some(v)
    }
}

impl PrefBlob {
    /// An account base blob, refused unless Eden reads it exactly as the
    /// client wrote it (module docs).
    ///
    /// # Errors
    ///
    /// [`BaseError`].
    pub fn decode(blob: &[u8]) -> Result<Self, BaseError> {
        Self::decode_at(Location::Acct, blob)
    }

    /// A character base blob (`StoC 181`): version 5, `f s v w`.
    ///
    /// # Errors
    ///
    /// [`BaseError`].
    pub fn decode_char(blob: &[u8]) -> Result<Self, BaseError> {
        Self::decode_at(Location::Char, blob)
    }

    fn empty(location: Location) -> Self {
        Self {
            location,
            flags: BTreeMap::new(),
            key_binds: Vec::new(),
            strings: Vec::new(),
            values: BTreeMap::new(),
            windows: Vec::new(),
        }
    }

    fn decode_at(location: Location, blob: &[u8]) -> Result<Self, BaseError> {
        let account = location == Location::Acct;
        let (max, target) = if account {
            (MAX_BLOB, ACCOUNT_VERSION)
        } else {
            (MAX_CHAR_BLOB, CHARACTER_VERSION)
        };
        if blob.len() > max {
            return Err(BaseError::TooLong(blob.len()));
        }
        let version = blob
            .get(..2)
            .and_then(|v| <[u8; 2]>::try_from(v).ok())
            .map(u16::from_le_bytes);
        if version != Some(target) {
            return Err(BaseError::Version);
        }
        let mut out = Self::empty(location);
        let mut seen: Vec<u8> = Vec::new();
        let mut p = 2usize;
        while p < blob.len() {
            let tag = blob.get(p).copied().unwrap_or(0);
            let len = blob
                .get(p.saturating_add(1)..p.saturating_add(RECORD_HEADER_LEN))
                .and_then(|l| <[u8; 2]>::try_from(l).ok())
                .map(|l| usize::from(u16::from_le_bytes(l)))
                .ok_or(BaseError::Malformed(tag))?;
            let start = p.saturating_add(RECORD_HEADER_LEN);
            let end = start.saturating_add(len);
            let body = blob.get(start..end).ok_or(BaseError::Malformed(tag))?;
            if seen.contains(&tag) {
                return Err(BaseError::Unexpected(tag));
            }
            seen.push(tag);
            match tag {
                TAG_FLAGS => out.flags = decode_flags(location, body)?,
                TAG_KEY_BINDS if account => {
                    check_key_binds(body)?;
                    out.key_binds = body.to_vec();
                }
                TAG_STRINGS => {
                    check_strings(location, body)?;
                    out.strings = body.to_vec();
                }
                TAG_VALUES => out.values = decode_values(location, body)?,
                TAG_WINDOWS => {
                    if body.first().is_none_or(|&n| body.len() <= usize::from(n)) {
                        return Err(BaseError::Malformed(tag));
                    }
                    out.windows = body.to_vec();
                }
                _ => return Err(BaseError::Unexpected(tag)),
            }
            p = end;
        }
        for tag in [
            TAG_FLAGS,
            TAG_KEY_BINDS,
            TAG_STRINGS,
            TAG_VALUES,
            TAG_WINDOWS,
        ] {
            if !seen.contains(&tag) && (account || tag != TAG_KEY_BINDS) {
                return Err(BaseError::Missing(tag));
            }
        }
        Ok(out)
    }

    /// The location's blob: version 8 then `f K s v w` for the account, version 5
    /// then `f s v w` for a character.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let account = self.location == Location::Acct;
        let version = if account {
            ACCOUNT_VERSION
        } else {
            CHARACTER_VERSION
        };
        let mut out = version.to_le_bytes().to_vec();
        push_record(
            &mut out,
            TAG_FLAGS,
            &encode_flags(self.location, &self.flags),
        );
        if account {
            push_record(&mut out, TAG_KEY_BINDS, &self.key_binds);
        }
        push_record(&mut out, TAG_STRINGS, &self.strings);
        push_record(
            &mut out,
            TAG_VALUES,
            &encode_values(self.location, &self.values),
        );
        push_record(&mut out, TAG_WINDOWS, &self.windows);
        out
    }

    /// A character's blob, **invented** (the mock game server's): each CHAR
    /// flag at the model's default (off where the model has none), no
    /// strings, no values, no windows.
    #[must_use]
    pub fn invented_char() -> Self {
        Self {
            flags: model_default_flags(Location::Char),
            windows: vec![0],
            values: BTreeMap::new(),
            ..Self::empty(Location::Char)
        }
    }

    /// A fresh account's blob, **invented** (the mock server's): each ACCT
    /// flag at the model's default (off where the model has none), both
    /// chat-filter flags on, every ACCT value 0,
    /// no key rebinds, an empty `SlotOrder`, no windows — so importing it
    /// changes nothing the model shows.
    #[must_use]
    pub fn invented() -> Self {
        Self {
            location: Location::Acct,
            flags: model_default_flags(Location::Acct),
            // `u16 count = 0`.
            key_binds: vec![0, 0],
            // `u8 1`, then the terminator.
            strings: vec![1, 0, 0],
            values: serials_at(values(), Location::Acct)
                .map(|s| (s, 0))
                .collect(),
            // `u8 n = 0`: no presence.
            windows: vec![0],
        }
    }

    /// `changes` (already [`filter`]ed) into the flags and values.
    pub fn apply(&mut self, changes: &[(PrefId, u32)]) {
        for &(id, v) in changes {
            match id {
                PrefId::ChatFilter => {
                    // The level filter: flag 2 = level 2, flag 3 = level 0.
                    self.set_flag(flag::CHAT_FILTER_MAX, v == 2);
                    self.set_flag(flag::CHAT_FILTER_NONE, v == 0);
                }
                PrefId::Flag(i) => self.set_flag(i, v != 0),
                PrefId::Value(i) => {
                    if let Some(&(serial, at)) = values().get(usize::from(i))
                        && at == self.location
                    {
                        self.values.insert(u32::from(serial), v);
                    }
                }
                _ => {}
            }
        }
    }

    fn set_flag(&mut self, index: u8, on: bool) {
        if let Some(&(serial, at)) = flags().get(usize::from(index))
            && at == self.location
        {
            self.flags.insert(u32::from(serial), on);
        }
    }
}

/// Every flag at `location`, at the model's default (off where the model
/// has none; both chat-filter flags on).
fn model_default_flags(location: Location) -> BTreeMap<u32, bool> {
    let on = |index: usize| {
        let id = PrefId::Flag(u8::try_from(index).unwrap_or(u8::MAX));
        let filter = matches!(
            id,
            PrefId::Flag(flag::CHAT_FILTER_MAX | flag::CHAT_FILTER_NONE)
        );
        filter || super::spec(id).is_some_and(|s| s.default != 0)
    };
    flags()
        .iter()
        .enumerate()
        .filter(|(_, w)| w.1 == location)
        .map(|(i, &(serial, _))| (u32::from(serial), on(i)))
        .collect()
}

fn decode_flags(location: Location, body: &[u8]) -> Result<BTreeMap<u32, bool>, BaseError> {
    let bad = BaseError::Malformed(TAG_FLAGS);
    let (&n, rest) = body.split_first().ok_or(bad)?;
    let n = usize::from(n);
    if rest.len() != n.saturating_mul(2) {
        return Err(bad);
    }
    let (presence, on) = rest.split_at(n);
    let present = set_bits(presence);
    if !present
        .iter()
        .copied()
        .eq(serials_sorted_at(flags(), location))
    {
        return Err(BaseError::Presence(TAG_FLAGS));
    }
    let on = set_bits(on);
    let flags: BTreeMap<u32, bool> = present.iter().map(|&s| (s, on.contains(&s))).collect();
    if encode_flags(location, &flags) != body {
        return Err(BaseError::Reencode(TAG_FLAGS));
    }
    Ok(flags)
}

fn decode_values(location: Location, body: &[u8]) -> Result<BTreeMap<u32, u32>, BaseError> {
    let bad = BaseError::Malformed(TAG_VALUES);
    let (&n, rest) = body.split_first().ok_or(bad)?;
    let presence = rest.get(..usize::from(n)).ok_or(bad)?;
    let present = set_bits(presence);
    if !present
        .iter()
        .copied()
        .eq(serials_sorted_at(values(), location))
    {
        return Err(BaseError::Presence(TAG_VALUES));
    }
    let mut bits = BitInput {
        bytes: rest.get(usize::from(n)..).unwrap_or_default().iter(),
        rack: 0,
        count: 0,
    };
    let mut values = BTreeMap::new();
    for s in present {
        let k = bits.read(2).ok_or(bad)?;
        let v = bits.read(4 << k).ok_or(bad)?;
        values.insert(s, v);
    }
    if encode_values(location, &values) != body {
        return Err(BaseError::Reencode(TAG_VALUES));
    }
    Ok(values)
}

/// The serials of `table` at `location`, ascending.
fn serials_sorted_at(table: &[super::wire::Wire], location: Location) -> impl Iterator<Item = u32> {
    let mut serials: Vec<u32> = serials_at(table, location).collect();
    serials.sort_unstable();
    serials.into_iter()
}

/// `'K'`: `u16 count; {u16 slot < 0x75; u16 value}[count]`, and nothing
/// after the pairs (the reader walks by the count).
fn check_key_binds(body: &[u8]) -> Result<(), BaseError> {
    let bad = BaseError::Malformed(TAG_KEY_BINDS);
    let count = body
        .get(..2)
        .and_then(|c| <[u8; 2]>::try_from(c).ok())
        .map(|c| usize::from(u16::from_le_bytes(c)))
        .ok_or(bad)?;
    let pairs = body.get(2..).ok_or(bad)?;
    if pairs.len() != count.saturating_mul(4) {
        return Err(bad);
    }
    let slots_ok = pairs.as_chunks::<4>().0.iter().all(|pair| {
        let slot = u16::from_le_bytes([
            pair.first().copied().unwrap_or(0xff),
            pair.get(1).copied().unwrap_or(0xff),
        ]);
        usize::from(slot) < crate::keybinds::SLOT_COUNT
    });
    if slots_ok { Ok(()) } else { Err(bad) }
}

/// `'s'`: the location's strings (ACCT one,
/// `SlotOrder`; CHAR none), each `u8 units` (terminator counted), the units,
/// the last one `0`; nothing after them.
fn check_strings(location: Location, body: &[u8]) -> Result<(), BaseError> {
    let bad = BaseError::Malformed(TAG_STRINGS);
    let count = u8::from(location == Location::Acct);
    let mut rest = body;
    for _ in 0..count {
        let (&units, tail) = rest.split_first().ok_or(bad)?;
        let len = usize::from(units).saturating_mul(2);
        let text = tail.get(..len).ok_or(bad)?;
        if units == 0 || text.get(len.saturating_sub(2)..) != Some(&[0, 0][..]) {
            return Err(bad);
        }
        rest = tail.get(len..).unwrap_or_default();
    }
    if rest.is_empty() { Ok(()) } else { Err(bad) }
}

/// An upload, built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upload {
    /// The blob to send (`CtoA 33` + `CtoA 32`).
    pub blob: Vec<u8>,
    /// The model's values it carries.
    pub sent: Vec<(PrefId, u32)>,
    /// The model's values it does not carry, and why.
    pub withheld: Vec<(PrefId, u32, Withheld)>,
}

/// The upload for `prefs` over `base` (module docs).
///
/// # Errors
///
/// [`BaseError`] when `base` is not one Eden sends from.
pub fn build_upload(base: &[u8], prefs: &OptionsPrefs) -> Result<Upload, BaseError> {
    build_account_upload(base, Some(prefs), None).map(|(upload, _)| upload)
}

/// The account upload over `base`: `prefs`' account values (none: the
/// base's stay) and, with `windows`, the `'w'` record re-written from them
/// (every account window Eden holds: `crate::prefs::windows::encode_body`).
/// The windows go only when the base's own `'w'` re-encodes byte for byte
/// (Eden then writes the record as the client does); otherwise the base's
/// record stays and the second value is `false`.
///
/// # Errors
///
/// [`BaseError`] when `base` is not one Eden sends from.
pub fn build_account_upload(
    base: &[u8],
    prefs: Option<&OptionsPrefs>,
    windows: Option<&[crate::prefs::windows::WireWindow]>,
) -> Result<(Upload, bool), BaseError> {
    use crate::prefs::windows::{decode_body, encode_body};
    let mut blob = PrefBlob::decode(base)?;
    let Filtered { sent, withheld } = prefs.map_or_default(|p| filter(&account_changes(p)));
    blob.apply(&sent);
    let mut windows_sent = false;
    if let Some(windows) = windows {
        let reencodes = decode_body(&blob.windows).is_some_and(|w| encode_body(&w) == blob.windows);
        if reencodes {
            blob.windows = encode_body(windows);
            windows_sent = true;
        }
    }
    Ok((
        Upload {
            blob: blob.encode(),
            sent,
            withheld,
        },
        windows_sent,
    ))
}

/// The current character's upload (`CtoS 0x45`) for `prefs` over `base`, its
/// `StoC 181`: only the model's entries for **that** character
/// ([`OptionsPrefs::character_values`]), through the same [`RANGES`].
///
/// # Errors
///
/// [`BaseError`] when `base` is not one Eden sends from.
pub fn build_char_upload(base: &[u8], prefs: &OptionsPrefs) -> Result<Upload, BaseError> {
    let mut blob = PrefBlob::decode_char(base)?;
    let changes: Vec<(PrefId, u32)> = prefs
        .character_values()
        .filter(|&(id, _)| is_char_pref(id))
        .collect();
    let Filtered { sent, withheld } = filter(&changes);
    blob.apply(&sent);
    Ok(Upload {
        blob: blob.encode(),
        sent,
        withheld,
    })
}

/// How many bytes of the digest the key keeps (16 hex characters).
const KEY_BYTES: usize = 8;

/// A character's key in Eden's prefs file and in the model, from
/// `digest` = the SHA-256 of its `AtoC 7` `Guid` (`eden_network::digest::sha256`,
/// computed by the game link at the connect handoff): the first 16 hex
/// characters. One-way — the file never holds the `Guid` (nor the name).
#[must_use]
pub fn character_key(digest: &[u8; 32]) -> String {
    digest
        .iter()
        .take(KEY_BYTES)
        .fold(String::new(), |mut out, b| {
            use std::fmt::Write as _;
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// The client's ACCT dirty flag cleared and its flush timer: due [`FLUSH_DELAY`] after the first
/// change, the deadline only shrinking; a flush that could not send keeps the first change's time,
/// so the next change is due at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SaveSchedule {
    first_dirty: Option<Instant>,
    due: Option<Instant>,
}

impl SaveSchedule {
    /// A change at `now`.
    pub fn mark_dirty(&mut self, now: Instant) {
        self.mark_dirty_after(now, FLUSH_DELAY);
    }

    /// A change at `now` of volatility `delay` ([`FLUSH_DELAY`] or
    /// [`WINDOW_FLUSH_DELAY`]): due `delay` after the first change, never
    /// later than an earlier deadline.
    pub fn mark_dirty_after(&mut self, now: Instant, delay: Duration) {
        let first = *self.first_dirty.get_or_insert(now);
        let at = first.checked_add(delay).unwrap_or(now).max(now);
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// Whether the timer has fired by `now`; it fires once.
    pub fn take_due(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|due| due <= now) {
            self.due = None;
            true
        } else {
            false
        }
    }

    /// The flush sent (or had nothing to send): clean.
    pub fn flushed(&mut self) {
        *self = Self::default();
    }

    /// Whether a change is waiting.
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.first_dirty.is_some()
    }
}

#[cfg(test)]
mod tests;
