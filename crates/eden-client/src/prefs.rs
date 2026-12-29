//! The preference blob's records, as far as
//! Eden reads them: the key-bind records ([`load_blob`]) and the flag and value
//! records ([`read_records`], the Options window's import).
//!
//!
//! ```text
//! u16 version 8 for the account blob, 5 for a character's
//! record := u8 tag; u16 len; … to the end of the buffer
//!   'K' / 'k' key binds applied to the account location only;
//!                                 the walk advances by the record's COUNT
//!   'f' / 'v' flags / values by serial id (read_records)
//!   any other skipped by its len ('s' 'w' are not ported here)
//! a record that overruns: the walk stops, what was applied stays
//! ```
//!
//! Read only: nothing here builds a blob (no sends).
//!
//! # Binary parsing
//!
//! - **Minimum valid input:** two bytes (the version); a blob shorter than
//!   that, or a version above the location's, is dropped whole, silently.
//! - **Maximum allocation:** none for the binds (a fixed table);
//!   [`read_records`] keeps at most `MAX_RECORD_ENTRIES` entries per kind.
//! - **Truncation, unknown version, invalid offset:** a record that does not
//!   fit stops the walk (`Walked { complete: false }`) keeping what was
//!   applied; an unknown tag is skipped by its length.
//!
//! # What is not here
//!
//! - **An older version** (`version < target`) needs upgrade steps, which are
//!   not ported: such a blob is dropped ([`BlobLoad::Older`]) and the binds
//!   stay as they were.
//! - The `'s'` and `'w'` bodies are skipped by length (and [`load_blob`]
//!   skips `'f'`/`'v'` too).

use crate::keybinds::{KeyBinds, KeyRecord, read_key_record};

/// `PREF_LOCATION_ACCT`'s blob version.
pub const ACCOUNT_VERSION: u16 = 8;

/// `PREF_LOCATION_CHAR`'s blob version.
pub const CHARACTER_VERSION: u16 = 5;

/// `'K'`: the current key-bind record.
pub const TAG_KEY_BINDS: u8 = b'K';

/// `'k'`: the legacy key-bind record (read, never written).
pub const TAG_KEY_BINDS_LEGACY: u8 = b'k';

pub mod windows;

/// The version field's width.
const VERSION_LEN: usize = 2;
/// A record header's width: `tag`, `u16 len`.
pub const RECORD_HEADER_LEN: usize = 3;

/// Whose blob it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefLocation {
    /// The account's (`AtoC 22`): its key binds apply.
    Account,
    /// A character's (`StoC 181`): a key-bind record is parsed and discarded.
    Character,
}

impl PrefLocation {
    /// The version this location's walk expects.
    #[must_use]
    pub const fn version(self) -> u16 {
        match self {
            Self::Account => ACCOUNT_VERSION,
            Self::Character => CHARACTER_VERSION,
        }
    }
}

/// What [`load_blob`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobLoad {
    /// Fewer than two bytes, or a version above the location's: dropped.
    Dropped,
    /// An older version, which needs upgrade steps: dropped (module docs).
    Older(u16),
    /// Walked; `complete` is `false` when a record overran and the rest was
    /// abandoned.
    Walked {
        /// Whether every record read whole.
        complete: bool,
    },
}

/// Patches `binds` with the blob's `'K'`/`'k'` records when `location` is the
/// account's.
pub fn load_blob(location: PrefLocation, blob: &[u8], binds: &mut KeyBinds) -> BlobLoad {
    let Some(&[lo, hi]) = blob.get(..VERSION_LEN) else {
        return BlobLoad::Dropped;
    };
    let version = u16::from_le_bytes([lo, hi]);
    let target = location.version();
    if version > target {
        return BlobLoad::Dropped;
    }
    if version < target {
        return BlobLoad::Older(version);
    }
    // A copy of the current binds, patched by each record; applied for the
    // account even after a failure, discarded otherwise.
    let mut copy = binds.clone();
    let mut p = VERSION_LEN;
    let mut complete = true;
    while p < blob.len() {
        let tag = blob.get(p).copied();
        let kind = match tag {
            Some(TAG_KEY_BINDS) => Some(KeyRecord::Current),
            Some(TAG_KEY_BINDS_LEGACY) => Some(KeyRecord::Legacy),
            _ => None,
        };
        let (next, ok) = match kind {
            Some(kind) => read_key_record(blob, p, kind, copy.table_mut()),
            None => skip_record(blob, p),
        };
        if !ok {
            complete = false;
            break;
        }
        p = next;
    }
    if location == PrefLocation::Account {
        *binds = copy;
    }
    BlobLoad::Walked { complete }
}

/// `'f'`: flags.
pub const TAG_FLAGS: u8 = b'f';

/// `'v'`: values, bit-packed.
pub const TAG_VALUES: u8 = b'v';

/// What a blob's `'f'` and `'v'` records carry, by **serial id**,
/// in record order. The location check
/// (`info.location == location`) and the serial → pref mapping are the
/// caller's (`crate::options::wire`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrefRecords {
    /// `(serial, on)` per set presence bit of each `'f'` record.
    pub flags: Vec<(u32, bool)>,
    /// `(serial, value)` per set presence bit of each `'v'` record.
    pub values: Vec<(u32, u32)>,
}

/// The most entries [`read_records`] keeps: one per presence bit of a full
/// 2048-byte blob is far below this; **Eden's bound**.
const MAX_RECORD_ENTRIES: usize = 0x1000;

/// Reads the blob's `'f'` and `'v'` records over the same walk
/// as [`load_blob`] (version check, unknown tags skipped by length). A
/// record that does not fit stops the walk, keeping what was read.
///
/// - `'f'`: `u8 n; u8 presence[n]; u8 values[n]` — bit `i` (byte `i >> 3`,
///   bit `i & 7`) is serial id `i`.
/// - `'v'`: `u8 n; u8 presence[n];` then a bit stream (LSB first) over the rest
///   of the record: per set presence bit, ascending, `k = Read(2)`,
///   `value = Read(4 << k)`; a read past the record's end stops it and that
///   value is dropped.
/// - Assumed: the walk moves past an `'f'`/`'v'` record by its `len`.
#[must_use]
pub fn read_records(location: PrefLocation, blob: &[u8]) -> (BlobLoad, PrefRecords) {
    let mut out = PrefRecords::default();
    let Some(&[lo, hi]) = blob.get(..VERSION_LEN) else {
        return (BlobLoad::Dropped, out);
    };
    let version = u16::from_le_bytes([lo, hi]);
    let target = location.version();
    if version > target {
        return (BlobLoad::Dropped, out);
    }
    if version < target {
        return (BlobLoad::Older(version), out);
    }
    let mut p = VERSION_LEN;
    let mut complete = true;
    while p < blob.len() {
        let (next, ok) = skip_record(blob, p);
        if !ok {
            complete = false;
            break;
        }
        let body = blob
            .get(p.saturating_add(RECORD_HEADER_LEN)..next)
            .unwrap_or_default();
        let read = match blob.get(p).copied() {
            Some(TAG_FLAGS) => read_flags(body, &mut out.flags),
            Some(TAG_VALUES) => read_values(body, &mut out.values),
            _ => true,
        };
        if !read {
            complete = false;
            break;
        }
        p = next;
    }
    (BlobLoad::Walked { complete }, out)
}

/// One `'f'` body; `false` when it is shorter than its arrays.
fn read_flags(body: &[u8], out: &mut Vec<(u32, bool)>) -> bool {
    let Some((&n, rest)) = body.split_first() else {
        return false;
    };
    let n = usize::from(n);
    let (Some(presence), Some(values)) = (rest.get(..n), rest.get(n..n.saturating_mul(2))) else {
        return false;
    };
    for (byte, (&set, &on)) in presence.iter().zip(values).enumerate() {
        for bit in 0..8u32 {
            if set & (1 << bit) != 0 && out.len() < MAX_RECORD_ENTRIES {
                let serial = u32::try_from(byte)
                    .unwrap_or(u32::MAX)
                    .saturating_mul(8)
                    .saturating_add(bit);
                out.push((serial, on & (1 << bit) != 0));
            }
        }
    }
    true
}

/// One `'v'` body; `false` when the presence array does not fit or a value
/// ran past the end (the values before it stay).
fn read_values(body: &[u8], out: &mut Vec<(u32, u32)>) -> bool {
    let Some((&n, rest)) = body.split_first() else {
        return false;
    };
    let n = usize::from(n);
    let Some(presence) = rest.get(..n) else {
        return false;
    };
    let mut bits = BitInput::new(rest.get(n..).unwrap_or_default());
    for (byte, &set) in presence.iter().enumerate() {
        for bit in 0..8u32 {
            if set & (1 << bit) == 0 {
                continue;
            }
            let k = bits.read(2);
            let width = 4u32 << k;
            let value = bits.read(width);
            if bits.beyond_eof {
                return false;
            }
            if out.len() < MAX_RECORD_ENTRIES {
                let serial = u32::try_from(byte)
                    .unwrap_or(u32::MAX)
                    .saturating_mul(8)
                    .saturating_add(bit);
                out.push((serial, value));
            }
        }
    }
    true
}

/// A bit reader: bytes enter a 64-bit rack at the top,
/// reads take the low bits; a read past the end sets `beyond_eof`.
struct BitInput<'a> {
    bytes: std::slice::Iter<'a, u8>,
    rack: u64,
    count: u32,
    beyond_eof: bool,
}

impl<'a> BitInput<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes: bytes.iter(),
            rack: 0,
            count: 0,
            beyond_eof: false,
        }
    }

    /// `Read(n)`, `n <= 32`.
    fn read(&mut self, n: u32) -> u32 {
        let n = n.min(32);
        while self.count < n {
            let Some(&byte) = self.bytes.next() else {
                self.beyond_eof = true;
                return 0;
            };
            self.rack |= u64::from(byte) << self.count;
            self.count = self.count.saturating_add(8);
        }
        let mask = if n == 32 {
            u64::from(u32::MAX)
        } else {
            (1u64 << n).saturating_sub(1)
        };
        let value = u32::try_from(self.rack & mask).unwrap_or(u32::MAX);
        self.rack >>= n;
        // `count ≥ n` after the loop.
        self.count = self.count.saturating_sub(n);
        value
    }
}

/// The `'s'` tag (the
/// account location holds one string, the slot order).
const TAG_STRINGS: u8 = b's';

/// The account blob's slot order, the order "None" sorts
/// the character cards by: the first `'s'` record's string, `u8 units` (terminator counted) then
/// the UTF-16 units, as bytes up to the terminator. `None` when the blob is not
/// a current account blob or holds no well-formed string.
/// Assumed: a unit is read as its low byte (a written unit is `slot + 1`, so
/// every one fits); a unit above `0xff` becomes `0x80`, which the reader
/// rejects as out of range.
#[must_use]
pub fn slot_order(blob: &[u8]) -> Option<Vec<u8>> {
    let version = u16::from_le_bytes([*blob.first()?, *blob.get(1)?]);
    if version != PrefLocation::Account.version() {
        return None;
    }
    let mut p = VERSION_LEN;
    while p < blob.len() {
        let (next, ok) = skip_record(blob, p);
        if !ok {
            return None;
        }
        if blob.get(p) == Some(&TAG_STRINGS) {
            let body = blob.get(p.saturating_add(RECORD_HEADER_LEN)..next)?;
            let (&units, text) = body.split_first()?;
            let text = text.get(..usize::from(units).saturating_mul(2))?;
            return Some(
                text.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&u| u16::from_le_bytes(u))
                    .take_while(|&u| u != 0)
                    .map(|u| u8::try_from(u).unwrap_or(0x80))
                    .collect(),
            );
        }
        p = next;
    }
    None
}

/// An unread record: `p += 3 + len`; `false` when the header or the body does
/// not fit.
fn skip_record(blob: &[u8], p: usize) -> (usize, bool) {
    let Some(&[lo, hi]) = blob.get(p.saturating_add(1)..p.saturating_add(RECORD_HEADER_LEN)) else {
        return (p, false);
    };
    let len = usize::from(u16::from_le_bytes([lo, hi]));
    let next = p.saturating_add(RECORD_HEADER_LEN).saturating_add(len);
    (next, next <= blob.len())
}

#[cfg(test)]
mod slot_order_tests {
    use super::*;

    /// The account blob's `'s'` record is the
    /// slot order "None" sorts by; a
    /// character blob or a cut record gives none. **Fails if** the string is
    /// not read.
    #[test]
    fn the_account_blob_carries_the_slot_order() {
        let mut blob = ACCOUNT_VERSION.to_le_bytes().to_vec();
        // An unrelated record first, then `'s'`: 4 units, 3 and the terminator.
        blob.extend([b'v', 1, 0, 0]);
        blob.extend([TAG_STRINGS, 9, 0, 4, 2, 0, 1, 0, 3, 0, 0, 0]);
        assert_eq!(slot_order(&blob), Some(vec![2, 1, 3]));
        let mut character = blob.clone();
        character[..2].copy_from_slice(&CHARACTER_VERSION.to_le_bytes());
        assert_eq!(slot_order(&character), None);
        assert_eq!(slot_order(&blob[..blob.len() - 1]), None, "cut");
    }
}
