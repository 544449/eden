//! The client's reconnect record, as it keeps it on disk (the archive file
//! `0xb`, or Eden's own record file: `eden_store::LocalRecord`).
//!
//! Written while in a mission, `0x49` bytes, little-endian:
//!
//! | Off | Size | Field |
//! |---|---|---|
//! | `+0x00` | 1 | version, `1` |
//! | `+0x01` | 4 | `BuildId` |
//! | `+0x05` | 4 | the join's token (`map_token`) |
//! | `+0x09` | 4 | the mission (`map_id`) |
//! | `+0x0d` | 4 | mission map; `0` = no record (deleted) |
//! | `+0x11` | 24 | `NetAddress` |
//! | `+0x29` | 4 | the player token |
//! | `+0x2d` | 4 | the connect header's `unknown1` |
//! | `+0x31` | 16 | the character's `Guid` |
//! | `+0x41` | 4 | minutes since 2001 UTC at the write |
//! | `+0x45` | 4 | CRC-32 `(0, record, 0x45)` |
//!
//! The reconnect-data read accepts it when
//! the length is `0x49`, the version `1`, the build id this executable's,
//! the CRC right and `0 <= now - written < 0xb` minutes; the prompt's test
//! also wants the `Guid` the login's.
//! The write deletes the file instead when the mission map is `0`
//! or the leave flag is set.
//!
//! The `NetAddress`'s 16 padding bytes are written as zero (Eden's
//! `NetAddress` keeps none).
//!
//! # Parser questions
//!
//! - **Minimum valid input:** exactly [`RECORD_LEN`] bytes.
//! - **Maximum allocation:** none; the record is read in place.
//! - **Truncation, trailing bytes, unknown version, other build, bad CRC,
//!   stale or future time, other character:** each its own
//!   [`ReconnectDataError`].

use std::net::Ipv4Addr;

use eden_account::msg::atoc::RedirectClientResponse;
use eden_account::msg::{Guid, NetAddress};

use super::motd::crc32;

/// The record's two stores, for the composition root (which names no
/// `eden-store`).
pub use eden_store::{FileRecord, GameDatRecord, LocalRecord};

/// The record's length (a `0x49`-byte write).
pub const RECORD_LEN: usize = 0x49;
/// The version byte the write writes.
pub const RECORD_VERSION: u8 = 1;
/// The bytes the CRC covers.
const CRC_SPAN: usize = 0x45;
/// A record is accepted while `now - written` is below this, in minutes.
pub const MAX_AGE_MINUTES: u32 = 0xb;
/// The archive's file id for the record (`0xb`).
pub const GAME_DAT_FILE_ID: u32 = 0xb;

/// What the record carries (the fields a reconnect joins with).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReconnectData {
    /// The kept instance: token, mission, address, player token. Its
    /// `trans` is not in the record (`0` when read back).
    pub redirect: RedirectClientResponse,
    /// The mission map (never `0` in a written record).
    pub mission_map: u32,
    /// The connect header's `unknown1` (`GameJoin` arg 7).
    pub unknown1: u32,
    /// The character's `Guid`.
    pub character: Guid,
    /// Minutes since 2001 UTC at the write.
    pub written: u32,
}

/// Why a record was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ReconnectDataError {
    /// Not exactly [`RECORD_LEN`] bytes.
    #[error("reconnect record: {0} bytes, not 0x49")]
    Length(usize),
    /// The version byte is not [`RECORD_VERSION`].
    #[error("reconnect record: version {0}")]
    Version(u8),
    /// Written by another executable.
    #[error("reconnect record: another build")]
    Build,
    /// The CRC does not match.
    #[error("reconnect record: bad checksum")]
    Checksum,
    /// Older than [`MAX_AGE_MINUTES`], or written in the future.
    #[error("reconnect record: out of date")]
    Stale,
    /// For another character.
    #[error("reconnect record: another character")]
    Character,
}

/// `u32` at `at` (the caller checked the length).
fn word(bytes: &[u8], at: usize) -> u32 {
    let mut w = [0_u8; 4];
    if let Some(src) = at.checked_add(4).and_then(|e| bytes.get(at..e)) {
        w.copy_from_slice(src);
    }
    u32::from_le_bytes(w)
}

impl ReconnectData {
    /// The record's bytes, as the write lays them out for
    /// executable `build_id`.
    #[must_use]
    pub fn encode(&self, build_id: u32) -> [u8; RECORD_LEN] {
        let mut b = [0_u8; RECORD_LEN];
        let r = &self.redirect;
        let mut put = |at: usize, src: &[u8]| {
            if let Some(dst) = at.checked_add(src.len()).and_then(|e| b.get_mut(at..e)) {
                dst.copy_from_slice(src);
            }
        };
        put(0, &[RECORD_VERSION]);
        put(0x01, &build_id.to_le_bytes());
        put(0x05, &r.map_token.to_le_bytes());
        put(0x09, &r.map_id.to_le_bytes());
        put(0x0d, &self.mission_map.to_le_bytes());
        put(0x11, &r.address.family.to_le_bytes());
        put(0x13, &r.address.port.to_be_bytes());
        put(0x15, &r.address.addr.octets());
        put(0x29, &r.player_token.to_le_bytes());
        put(0x2d, &self.unknown1.to_le_bytes());
        put(0x31, self.character.as_bytes());
        put(0x41, &self.written.to_le_bytes());
        let crc = crc32(b.get(..CRC_SPAN).unwrap_or_default());
        if let Some(dst) = b.get_mut(CRC_SPAN..RECORD_LEN) {
            dst.copy_from_slice(&crc.to_le_bytes());
        }
        b
    }

    /// The read's checks over `bytes` for executable `build_id`
    /// at minute `now`.
    ///
    /// # Errors
    ///
    /// The first check that fails, in the client's order.
    pub fn decode(bytes: &[u8], build_id: u32, now: u32) -> Result<Self, ReconnectDataError> {
        if bytes.len() != RECORD_LEN {
            return Err(ReconnectDataError::Length(bytes.len()));
        }
        let version = bytes.first().copied().unwrap_or_default();
        if version != RECORD_VERSION {
            return Err(ReconnectDataError::Version(version));
        }
        if word(bytes, 0x01) != build_id {
            return Err(ReconnectDataError::Build);
        }
        if crc32(bytes.get(..CRC_SPAN).unwrap_or_default()) != word(bytes, CRC_SPAN) {
            return Err(ReconnectDataError::Checksum);
        }
        let written = word(bytes, 0x41);
        if now
            .checked_sub(written)
            .is_none_or(|age| age >= MAX_AGE_MINUTES)
        {
            return Err(ReconnectDataError::Stale);
        }
        let mut quad = [0_u8; 4];
        quad.copy_from_slice(bytes.get(0x15..0x19).unwrap_or(&[0; 4]));
        let mut guid = [0_u8; Guid::LEN];
        guid.copy_from_slice(bytes.get(0x31..0x41).unwrap_or(&[0; Guid::LEN]));
        let half = |at: usize| {
            [
                bytes.get(at).copied().unwrap_or(0),
                at.checked_add(1)
                    .and_then(|n| bytes.get(n))
                    .copied()
                    .unwrap_or(0),
            ]
        };
        Ok(Self {
            redirect: RedirectClientResponse {
                trans: 0,
                map_token: word(bytes, 0x05),
                map_id: word(bytes, 0x09),
                address: NetAddress {
                    family: u16::from_le_bytes(half(0x11)),
                    port: u16::from_be_bytes(half(0x13)),
                    addr: Ipv4Addr::from(quad),
                },
                player_token: word(bytes, 0x29),
            },
            mission_map: word(bytes, 0x0d),
            unknown1: word(bytes, 0x2d),
            character: Guid::new(guid),
            written,
        })
    }

    /// [`Self::decode`], then the prompt's character test
    /// against the login's `Guid`).
    ///
    /// # Errors
    ///
    /// As [`Self::decode`]; [`ReconnectDataError::Character`] for another
    /// character.
    pub fn decode_for(
        bytes: &[u8],
        build_id: u32,
        now: u32,
        character: Guid,
    ) -> Result<Self, ReconnectDataError> {
        let data = Self::decode(bytes, build_id, now)?;
        if data.character == character {
            Ok(data)
        } else {
            Err(ReconnectDataError::Character)
        }
    }
}

/// Minutes since 2001 UTC at the system clock (`0` before 2001).
#[must_use]
pub fn minutes_since_2001_now() -> u32 {
    /// Seconds from the Unix epoch to 2001-01-01 00:00 UTC.
    const UNIX_2001: u64 = 978_307_200;
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    u32::try_from(unix.saturating_sub(UNIX_2001).checked_div(60).unwrap_or(0)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
