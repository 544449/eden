//! The instance-load payload [`super::session`] keeps: `405 LoadMap`, decoded.
//!
//! Split out of `session.rs` for size and re-exported from
//! [`super::session`]. One field meaning is OpenTyria's.

use crate::game::decode::Field;

/// `405`, decoded — the payload that makes "game context"
/// real.
///
/// Assumed from OpenTyria: the first field is an archive file id, as its
/// `GameSrv_SpawnPoint.map_file_id` is set from
/// `srv->map_static_config->map_file_id`. Carried as [`Self::map_file_id`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[non_exhaustive]
pub struct MapLoad {
    /// Assumed: an archive file id — see the type docs.
    pub map_file_id: u32,
    /// The first component of the one 2-slot descriptor.
    ///
    /// **Raw bits, not an `f32` yet.** The
    /// float reading is the codec's one Headquarter-only claim: the codec
    /// treats these as opaque 4-byte units. Use [`Self::spawn`] where a
    /// position is genuinely wanted.
    pub spawn_x_bits: u32,
    /// See [`Self::spawn_x_bits`].
    pub spawn_y_bits: u32,
    /// The plane / storey.
    pub plane: u16,
    /// Meaning unknown; OpenTyria zeroes it.
    pub unknown0: u8,
    /// OpenTyria names it `is_cinematic` and zeroes it — a derived source, so
    /// the name is carried in prose and not in the field.
    pub unknown1: u8,
    /// Eight bytes: the server time ([`Self::server_time`]).
    pub trailer: [u8; 8],
}

impl MapLoad {
    /// Reads `405`'s six descriptors: `{u32, 2-slot, u16, u8, u8, blob(8)}`
    /// (and [`super::table`] row 405 —
    /// `0x404, 0x12, 0x204, 0x104, 0x104, 0x805`). `None` for any other
    /// shape.
    #[must_use]
    pub fn from_fields(fields: &[Field<'_>]) -> Option<Self> {
        let [
            Field::Int(map_file_id),
            Field::Vector(spawn),
            Field::Int(plane),
            Field::Int(unknown0),
            Field::Int(unknown1),
            Field::Blob(trailer),
        ] = fields
        else {
            return None;
        };
        let word = |at: usize| {
            spawn
                .get(at..at.saturating_add(4))
                .and_then(|s| <[u8; 4]>::try_from(s).ok())
                .map(u32::from_le_bytes)
        };
        Some(Self {
            map_file_id: *map_file_id,
            spawn_x_bits: word(0)?,
            spawn_y_bits: word(4)?,
            plane: u16::try_from(*plane).ok()?,
            unknown0: u8::try_from(*unknown0).ok()?,
            unknown1: u8::try_from(*unknown1).ok()?,
            trailer: <[u8; 8]>::try_from(*trailer).ok()?,
        })
    }

    /// The spawn point as a coordinate pair.
    ///
    /// The `f32` reading is applied **here, by a caller that has a reason**,
    /// which is the split [`Field::Vector`] exists to preserve.
    #[must_use]
    pub fn spawn(self) -> (f32, f32) {
        (
            f32::from_bits(self.spawn_x_bits),
            f32::from_bits(self.spawn_y_bits),
        )
    }

    /// The trailer read as the client reads it: a `u64` server time, a
    /// `FILETIME` (100 ns since 1601) that seeds the client's server time. UTC.
    #[must_use]
    pub fn server_time(self) -> u64 {
        u64::from_le_bytes(self.trailer)
    }
}
