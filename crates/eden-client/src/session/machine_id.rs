//! The persisted system `Guid` — `CtoA 2`'s machine id ([`MachineId`]) —
//! kept the way the client keeps it, in Eden's own file.
//!
//! # What the client does
//!
//! Once per process, it hashes the computer name (a case-insensitive string hash) and opens local
//! file id 2. A record of exactly `0x18` bytes — `{Guid, u32 generations, u32 name hash}` — is
//! **reused** when its hash is the current name's **or** its count is above 2. Otherwise the
//! client draws a new `Guid` (version 4), and writes `{new Guid, old count + 1, hash}` (the old
//! count only from a record of the right size, else 0). A failed draw sends 16 zero bytes and
//! writes nothing.
//!
//! # What Eden does
//!
//! The client's value is a random draw stored locally, so it **cannot be
//! reproduced**, only re-made: [`load_or_create_machine_id`] runs the same
//! rule over Eden's own file (`%LOCALAPPDATA%\Eden\system-guid.dat`, chosen
//! by `eden-cli`) with [`eden_account::crypto::random_v4_guid`] for the draw,
//! the same string hash ([`eden_text::fixup::hash_any_case`]) and the same 24-byte
//! layout. Two deliberate differences: the file is **never** the archive entry 2
//! (an install's Guid would tie this machine's retail accounts to Eden's),
//! and a failed draw is an error rather than a zero Guid, which retail sends
//! only on an OS failure.
//!
//! The `Guid` is never logged: [`MachineId`] redacts, no error here carries a
//! byte or the file's path (the path holds the Windows user name).

use std::io::Read;
use std::path::Path;

use eden_account::crypto::{EntropyError, random_v4_guid};
use eden_account::msg::{ComputerName, Guid, MachineId};

/// `0x18`: the record's size; any other size is not a record.
pub const SYSTEM_GUID_RECORD_LEN: usize = 0x18;

/// A record whose count is above this keeps its `Guid` even when the
/// computer name changed (`2 < count`).
const STICKY_AFTER: u32 = 2;

/// The most bytes read: a record and one more, which tells a longer file
/// from a record.
const READ_LIMIT: u64 = 0x19;

/// The client's 24-byte record.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SystemGuidRecord {
    /// `+0x00`: the `Guid` sent as `CtoA 2`'s machine id.
    guid: Guid,
    /// `+0x10`: how many times a `Guid` was generated for this file.
    generations: u32,
    /// `+0x14`: the string hash of the computer name it was generated under.
    name_hash: u32,
}

impl SystemGuidRecord {
    /// A record from exactly [`SYSTEM_GUID_RECORD_LEN`] bytes.
    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != SYSTEM_GUID_RECORD_LEN {
            return None;
        }
        let (guid, rest) = bytes.split_first_chunk::<{ Guid::LEN }>()?;
        let (count, rest) = rest.split_first_chunk::<4>()?;
        let (hash, _) = rest.split_first_chunk::<4>()?;
        Some(Self {
            guid: Guid::new(*guid),
            generations: u32::from_le_bytes(*count),
            name_hash: u32::from_le_bytes(*hash),
        })
    }

    fn encode(&self) -> [u8; SYSTEM_GUID_RECORD_LEN] {
        let mut out = [0u8; SYSTEM_GUID_RECORD_LEN];
        let (guid, rest) = out.split_at_mut(Guid::LEN);
        guid.copy_from_slice(self.guid.as_bytes());
        let (count, hash) = rest.split_at_mut(4);
        count.copy_from_slice(&self.generations.to_le_bytes());
        hash.copy_from_slice(&self.name_hash.to_le_bytes());
        out
    }
}

/// The system GUID's decision for one stored file.
#[derive(PartialEq, Eq)]
enum Outcome {
    /// The stored `Guid` stands; nothing is written.
    Reuse(Guid),
    /// A new record to write; its `Guid` is sent.
    Write(SystemGuidRecord),
}

/// The client's rule over `stored` (the file's bytes, `None` without one),
/// drawing only when the record does not stand.
fn resolve(
    stored: Option<&[u8]>,
    name_hash: u32,
    draw: impl FnOnce() -> Result<Guid, EntropyError>,
) -> Result<Outcome, EntropyError> {
    let record = stored.and_then(SystemGuidRecord::decode);
    if let Some(record) = record
        && (record.name_hash == name_hash || record.generations > STICKY_AFTER)
    {
        return Ok(Outcome::Reuse(record.guid));
    }
    Ok(Outcome::Write(SystemGuidRecord {
        guid: draw()?,
        generations: record.map_or(0, |r| r.generations).wrapping_add(1),
        name_hash,
    }))
}

/// The case-insensitive string hash over the computer name's UTF-16 units.
fn name_hash(computer_name: &ComputerName) -> u32 {
    let units: Vec<u16> = computer_name.as_str_on_wire().encode_utf16().collect();
    eden_text::fixup::hash_any_case(&units)
}

/// Why the machine id could not be read or made. No variant carries a byte
/// of the `Guid` or the file's path.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MachineIdError {
    /// The record exists and would not read.
    #[error("the system Guid record could not be read ({0})")]
    Read(std::io::ErrorKind),
    /// A new record would not write; nothing is sent rather than an id the
    /// next run would not repeat.
    #[error("the system Guid record could not be written ({0})")]
    Write(std::io::ErrorKind),
    /// The draw for a new `Guid` failed.
    #[error(transparent)]
    Entropy(#[from] EntropyError),
}

/// The machine id for this computer name: the record at `path` when it
/// stands, else a new one written there first (module docs).
///
/// # Errors
///
/// [`MachineIdError`]. Reads at most one byte past a record.
pub fn load_or_create_machine_id(
    path: &Path,
    computer_name: &ComputerName,
) -> Result<MachineId, MachineIdError> {
    let stored = read_record(path)?;
    match resolve(stored.as_deref(), name_hash(computer_name), random_v4_guid)? {
        Outcome::Reuse(guid) => Ok(MachineId::new(guid)),
        Outcome::Write(record) => {
            // Atomic: a write that fails must not lose the record it replaces.
            crate::setup::settings::write_atomic(path, &record.encode())
                .map_err(|e| MachineIdError::Write(e.kind()))?;
            Ok(MachineId::new(record.guid))
        }
    }
}

/// The file's first [`READ_LIMIT`] bytes, `None` when there is no file.
fn read_record(path: &Path) -> Result<Option<Vec<u8>>, MachineIdError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(MachineIdError::Read(error.kind())),
    };
    let mut bytes = Vec::new();
    file.take(READ_LIMIT)
        .read_to_end(&mut bytes)
        .map_err(|e| MachineIdError::Read(e.kind()))?;
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests;
