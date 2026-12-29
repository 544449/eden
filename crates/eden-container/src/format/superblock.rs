//! The dual superblock: two 512-byte slots, and the commit point.
//!
//! The writer **always overwrites the slot holding the older generation**. A
//! reader reads both, discards any slot failing its checksum, and takes the
//! higher generation of what remains.
//!
//! Correctness does **not** depend on a 512-byte write being atomic at the
//! device level. It depends only on *"at least one slot is intact"*, which
//! holds because the writer never overwrites the slot that is currently
//! authoritative. A torn write fails its checksum and the other slot wins.
//!
//! This is chosen over write-temp-then-`rename` for a specific reason:
//! **`rename` over an open file is not reliable on Windows.**
//! `std::fs::rename` maps to `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING`,
//! which fails with a sharing violation if the target is open in another
//! process without `FILE_SHARE_DELETE` — and this design's whole point is
//! concurrent reader processes.
//!
//! # Layout, little-endian; one slot is 512 bytes
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | `0x00` | 8 | `magic` = [`SUPERBLOCK_MAGIC`] |
//! | `0x08` | 4 | `format_version` |
//! | `0x0c` | 4 | `segment_bytes_log2` |
//! | `0x10` | 8 | `generation` — monotonic; the higher slot wins |
//! | `0x18` | 8 | `index_generation` |
//! | `0x20` | 4 | `open_segment` |
//! | `0x24` | 4 | `live_segment_count` |
//! | `0x28` | 8 | `high_water` — [`ContainerOffset`] into the open segment |
//! | `0x30` | 8 | `record_count` |
//! | `0x38` | 1 | `clean_shutdown` |
//! | `0x39` | 1 | `op` ([`OpKind`]) |
//! | `0x3a` | 2 | `_reserved`, zero |
//! | `0x3c` | 4 | `writer_pid` |
//! | `0x40` | 8 | `session` |
//! | `0x48` | 8 | `wall_clock_nanos` |
//! | `0x50` | 8 | `monotonic_nanos` |
//! | `0x58` | 384 | `live_segments`: 96 x `u32` |
//! | `0x1d8` | 32 | `_reserved`, zero |
//! | `0x1f8` | 8 | `checksum` — XXH3-64 over `0x00..0x1f8` |
//!
//! `clean_shutdown` is set on graceful close, cleared on open, so `false` at
//! open means the previous run crashed.
//!
//! # What is deliberately absent, and why
//!
//! A `writer_start_time` would belong beside `writer_pid`, because **pids are
//! recycled** and only the pair distinguishes "the writer crashed" from "a stale
//! lock from a process that no longer exists". Reading a process's start time is a
//! platform query (`GetProcessTimes`, `/proc/<pid>/stat`, `proc_pidinfo`) with no
//! admitted dependency, so the field is **not written and not reserved**: an
//! always-zero field that reads as populated is worse than an absent one.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input:** 1024 bytes — both slots. A shorter file is a
//!    truncated container and is refused; there is no one-slot mode.
//! 2. **Maximum allocation:** none. Parsing is entirely over fixed-size stack
//!    reads; `live_segments` is a fixed 96-entry array, not a count-driven
//!    `Vec`.
//! 3. **Truncation:** the slot is rejected as
//!    [`SlotRejection::Truncated`]; if both are, the container will not open.
//! 4. **Unknown version:** [`SlotRejection::UnsupportedVersion`], and if that
//!    is why both slots were rejected the container is refused **in full,
//!    before anything else is read**.
//! 5. **Invalid offset:** `high_water` and the segment ids are checked against
//!    the real files by the reader; a superblock cannot check itself.

use crate::error::{FormatError, SlotRejection};
use crate::format::{FORMAT_VERSION, Writer, hash64};
use crate::offset::ContainerOffset;
use eden_core::Cursor;

/// Bytes one superblock slot occupies.
pub const SLOT_BYTES: usize = 512;

/// Bytes the whole `SUPERBLOCK` file occupies: two slots.
pub const SUPERBLOCK_BYTES: usize = SLOT_BYTES * 2;

/// `"EDENSBLK"`.
pub const SUPERBLOCK_MAGIC: [u8; 8] = *b"EDENSBLK";

/// How many live segments one slot can name.
///
/// At the current 1 GiB segment size that is 96 GiB of container, which is
/// twenty-three times the retail dataset. Exceeding it is
/// [`FormatError::TooManySegments`] — an error, never a truncated list, because
/// a silently dropped segment is unreachable data that `verify` would then
/// report as an index pointing nowhere.
pub const MAX_LIVE_SEGMENTS: usize = 96;

/// Offset of the checksum field, and so the length of the bytes it covers.
const CHECKSUM_AT: usize = 0x1f8;

/// Which operation produced a generation. Post-mortem context.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[non_exhaustive]
pub enum OpKind {
    /// The container was created and has never been committed to.
    #[default]
    Create,
    /// Bulk import of a retail archive.
    Ingest,
    /// Assets arriving from the file service while the client runs.
    Stream,
    /// Rewriting a segment to reclaim tombstoned space.
    Compact,
    /// Publishing a new index snapshot and dropping the log.
    Checkpoint,
    /// Recovery after an unclean shutdown.
    Recover,
}

impl OpKind {
    const fn to_u8(self) -> u8 {
        match self {
            Self::Create => 0,
            Self::Ingest => 1,
            Self::Stream => 2,
            Self::Compact => 3,
            Self::Checkpoint => 4,
            Self::Recover => 5,
        }
    }

    /// An unknown discriminant reads as [`OpKind::Create`] rather than failing
    /// the slot. This field is **commentary**, not state: refusing to open a
    /// container because a post-mortem label is unrecognised would trade a
    /// readable container for a diagnostic nicety.
    const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Ingest,
            2 => Self::Stream,
            3 => Self::Compact,
            4 => Self::Checkpoint,
            5 => Self::Recover,
            _ => Self::Create,
        }
    }
}

/// One superblock slot's contents.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Superblock {
    /// Monotonic; the higher of two valid slots is authoritative.
    pub generation: u64,
    /// Which `.idx` snapshot the index is built from.
    pub index_generation: u64,
    /// The segment currently being appended to.
    pub open_segment: u32,
    /// How far the open segment is committed to. Bytes past this are
    /// unreferenced garbage and are truncated at next open.
    pub high_water: ContainerOffset,
    /// Live records across the whole container.
    pub record_count: u64,
    /// Cleared on open, set on graceful close.
    pub clean_shutdown: bool,
    /// What produced this generation.
    pub op: OpKind,
    /// The writer's pid. See the module docs on the absent start time.
    pub writer_pid: u32,
    /// Joins this container to the log stream of the process that wrote it.
    pub session: u64,
    /// Wall clock at the commit, nanoseconds since the Unix epoch. Goes
    /// backwards across NTP steps, which is why the monotonic reading sits
    /// beside it rather than replacing it.
    pub wall_clock_nanos: u64,
    /// A monotonic reading at the commit, nanoseconds, on an unspecified
    /// origin. Only differences between two slots mean anything.
    pub monotonic_nanos: u64,
    /// Segment size this container was created with, as a power of two.
    /// Carried so a reader never has to be told; the value is a tuning
    /// parameter and `u64` offsets make changing it free.
    pub segment_bytes_log2: u32,
    /// Every segment file that must exist.
    pub live_segments: Vec<u32>,
}

impl Superblock {
    /// A superblock for a container that has just been created.
    #[must_use]
    pub fn initial(segment_bytes_log2: u32, session: u64) -> Self {
        Self {
            generation: 1,
            index_generation: 0,
            open_segment: 1,
            high_water: ContainerOffset::new(crate::format::segment::SEGMENT_HEADER_BYTES_U64),
            record_count: 0,
            clean_shutdown: true,
            op: OpKind::Create,
            writer_pid: std::process::id(),
            session,
            wall_clock_nanos: 0,
            monotonic_nanos: 0,
            segment_bytes_log2,
            live_segments: vec![1],
        }
    }

    /// Serialises one 512-byte slot, checksum included.
    ///
    /// # Errors
    ///
    /// [`FormatError::TooManySegments`] if the live set exceeds
    /// [`MAX_LIVE_SEGMENTS`].
    pub fn to_slot(&self) -> Result<[u8; SLOT_BYTES], FormatError> {
        if self.live_segments.len() > MAX_LIVE_SEGMENTS {
            return Err(FormatError::TooManySegments {
                count: self.live_segments.len(),
                limit: MAX_LIVE_SEGMENTS,
            });
        }
        let mut out = [0u8; SLOT_BYTES];
        {
            let mut w = Writer::new(&mut out);
            w.bytes(&SUPERBLOCK_MAGIC);
            w.u32(FORMAT_VERSION);
            w.u32(self.segment_bytes_log2);
            w.u64(self.generation);
            w.u64(self.index_generation);
            w.u32(self.open_segment);
            w.u32(u32::try_from(self.live_segments.len()).unwrap_or(u32::MAX));
            w.u64(self.high_water.get());
            w.u64(self.record_count);
            w.u8(u8::from(self.clean_shutdown));
            w.u8(self.op.to_u8());
            w.u16(0);
            w.u32(self.writer_pid);
            w.u64(self.session);
            w.u64(self.wall_clock_nanos);
            w.u64(self.monotonic_nanos);
            for i in 0..MAX_LIVE_SEGMENTS {
                w.u32(self.live_segments.get(i).copied().unwrap_or(0));
            }
            // `_reserved` up to the checksum: `out` is already zeroed, so
            // stepping the writer forward is enough.
            while w.position() < CHECKSUM_AT {
                w.u8(0);
            }
        }
        let checksum = {
            let (covered, _) = out.split_at(CHECKSUM_AT);
            hash64(covered)
        };
        let (_, tail) = out.split_at_mut(CHECKSUM_AT);
        tail.copy_from_slice(&checksum.to_le_bytes());
        Ok(out)
    }

    /// Parses one slot, or says why it is not usable.
    ///
    /// Returns `Err(SlotRejection)` rather than a `FormatError`: one bad slot
    /// is the *expected* state after a torn write, and the dual superblock
    /// exists precisely so it is survivable. Only both slots failing is an
    /// error, and the caller assembles that.
    ///
    /// # Errors
    ///
    /// [`SlotRejection`], naming which of truncation, magic, checksum or
    /// version disqualified the slot.
    pub fn from_slot(slot: &[u8]) -> Result<Self, SlotRejection> {
        if slot.len() < SLOT_BYTES {
            return Err(SlotRejection::Truncated);
        }
        let (covered, rest) = slot.split_at(CHECKSUM_AT);
        let (stored_bytes, _) = rest.split_at(8);
        let mut stored = [0u8; 8];
        stored.copy_from_slice(stored_bytes);
        let stored = u64::from_le_bytes(stored);

        let mut c = Cursor::new(covered);
        let magic = c.array::<8>().map_err(|_| SlotRejection::Truncated)?;
        if magic != SUPERBLOCK_MAGIC {
            return Err(SlotRejection::BadMagic);
        }
        // Checksum before version: a torn write can produce any version byte,
        // and reporting "unsupported version" for a slot that is simply
        // damaged sends the reader after the wrong problem.
        if hash64(covered) != stored {
            return Err(SlotRejection::ChecksumMismatch);
        }
        let version = c.u32_le().map_err(|_| SlotRejection::Truncated)?;
        if version != FORMAT_VERSION {
            return Err(SlotRejection::UnsupportedVersion);
        }

        let read = |c: &mut Cursor<'_>| -> Option<Self> {
            let segment_bytes_log2 = c.u32_le().ok()?;
            let generation = c.u64_le().ok()?;
            let index_generation = c.u64_le().ok()?;
            let open_segment = c.u32_le().ok()?;
            let live_count = c.u32_le().ok()?;
            let high_water = ContainerOffset::new(c.u64_le().ok()?);
            let record_count = c.u64_le().ok()?;
            let clean_shutdown = c.u8().ok()? != 0;
            let op = OpKind::from_u8(c.u8().ok()?);
            let _reserved = c.u16_le().ok()?;
            let writer_pid = c.u32_le().ok()?;
            let session = c.u64_le().ok()?;
            let wall_clock_nanos = c.u64_le().ok()?;
            let monotonic_nanos = c.u64_le().ok()?;

            let live_count = usize::try_from(live_count).ok()?.min(MAX_LIVE_SEGMENTS);
            let mut live_segments = Vec::with_capacity(live_count);
            for i in 0..MAX_LIVE_SEGMENTS {
                let id = c.u32_le().ok()?;
                if i < live_count {
                    live_segments.push(id);
                }
            }
            Some(Self {
                generation,
                index_generation,
                open_segment,
                high_water,
                record_count,
                clean_shutdown,
                op,
                writer_pid,
                session,
                wall_clock_nanos,
                monotonic_nanos,
                segment_bytes_log2,
                live_segments,
            })
        };
        read(&mut c).ok_or(SlotRejection::Truncated)
    }

    /// Chooses the authoritative slot from a whole `SUPERBLOCK` file.
    ///
    /// Returns the winning superblock and **which slot index it came from**,
    /// because the writer must then overwrite the *other* one, and because
    /// "which slot was chosen and why was the other rejected" is the first
    /// question a post-mortem asks.
    ///
    /// # Errors
    ///
    /// [`FormatError::NoValidSuperblock`] when neither slot survives, carrying
    /// both rejection reasons.
    pub fn choose(file: &[u8]) -> Result<(Self, usize), FormatError> {
        let slot = |i: usize| -> Result<Self, SlotRejection> {
            let start = i.saturating_mul(SLOT_BYTES);
            let end = start.saturating_add(SLOT_BYTES);
            if file.len() < end {
                return Err(SlotRejection::Truncated);
            }
            let (_, rest) = file.split_at(start);
            let (bytes, _) = rest.split_at(SLOT_BYTES);
            Self::from_slot(bytes)
        };
        let a = slot(0);
        let b = slot(1);
        match (a, b) {
            (Ok(a), Ok(b)) => {
                if a.generation >= b.generation {
                    Ok((a, 0))
                } else {
                    Ok((b, 1))
                }
            }
            (Ok(a), Err(_)) => Ok((a, 0)),
            (Err(_), Ok(b)) => Ok((b, 1)),
            (Err(slot0), Err(slot1)) => Err(FormatError::NoValidSuperblock { slot0, slot1 }),
        }
    }

    /// **Every** slot that passes its checksum, not just the winner.
    ///
    /// [`Self::choose`] answers *"what does this container hold?"* and there is
    /// exactly one answer. This answers a different question — *"which slots is
    /// a reader still able to fall back to?"* — and the sweep in
    /// [`crate::sweep`] is the one caller that needs it.
    ///
    /// The distinction is load-bearing rather than tidy. A reader takes the
    /// higher generation of the slots that survive their checksum, so **the
    /// older slot is a live recovery path against a bad sector in the newer
    /// one**, and it names an index generation of its own. Immediately after a
    /// [`checkpoint`] the two slots name two *different* index generations —
    /// the commit at `G` still names the previous one, and `G + 1` names `G` —
    /// so anything that reclaims by the published generation alone deletes the
    /// file the fallback slot names, and the dual superblock stops being dual.
    ///
    /// Ordered by slot index, not by generation. Empty if neither slot is
    /// valid, which is [`FormatError::NoValidSuperblock`]'s case and is left to
    /// [`Self::choose`] to report.
    ///
    /// [`checkpoint`]: crate::writer::ContainerWriter::checkpoint
    #[must_use]
    pub fn valid_slots(file: &[u8]) -> Vec<Self> {
        (0..2usize)
            .filter_map(|i| {
                let start = i.saturating_mul(SLOT_BYTES);
                let end = start.saturating_add(SLOT_BYTES);
                if file.len() < end {
                    return None;
                }
                let (_, rest) = file.split_at(start);
                let (bytes, _) = rest.split_at(SLOT_BYTES);
                Self::from_slot(bytes).ok()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_LIVE_SEGMENTS, OpKind, SLOT_BYTES, SUPERBLOCK_BYTES, Superblock};
    use crate::error::{FormatError, SlotRejection};
    use crate::offset::ContainerOffset;

    fn sample(generation: u64) -> Superblock {
        Superblock {
            generation,
            index_generation: 3,
            open_segment: 2,
            high_water: ContainerOffset::new(0x1_0000_1234),
            record_count: 150_000,
            clean_shutdown: false,
            op: OpKind::Ingest,
            writer_pid: 4242,
            session: 0xFEED_FACE,
            wall_clock_nanos: 1_700_000_000_000_000_000,
            monotonic_nanos: 987_654_321,
            segment_bytes_log2: 30,
            live_segments: vec![1, 2],
        }
    }

    #[test]
    fn round_trips_including_a_high_water_past_four_gibibytes() {
        let sb = sample(9);
        let slot = sb.to_slot().expect("fits");
        assert_eq!(Superblock::from_slot(&slot).expect("parse"), sb);
    }

    #[test]
    fn the_higher_generation_wins_whichever_slot_it_is_in() {
        for (older, newer) in [(0usize, 1usize), (1, 0)] {
            let mut file = vec![0u8; SUPERBLOCK_BYTES];
            let low = sample(5).to_slot().expect("fits");
            let high = sample(6).to_slot().expect("fits");
            let (a, b) = file.split_at_mut(SLOT_BYTES);
            if older == 0 {
                a.copy_from_slice(&low);
                b.copy_from_slice(&high);
            } else {
                a.copy_from_slice(&high);
                b.copy_from_slice(&low);
            }
            let (sb, which) = Superblock::choose(&file).expect("one slot is authoritative");
            assert_eq!(sb.generation, 6);
            assert_eq!(which, newer);
        }
    }

    #[test]
    fn a_torn_slot_loses_to_an_intact_older_one() {
        // The property the whole dual-superblock design rests on: correctness
        // needs only "at least one slot is intact", not atomic 512-byte
        // writes.
        let mut file = vec![0u8; SUPERBLOCK_BYTES];
        let intact = sample(5).to_slot().expect("fits");
        let mut torn = sample(6).to_slot().expect("fits");
        let (_, mid) = torn.split_at_mut(200);
        let (damaged, _) = mid.split_at_mut(16);
        damaged.copy_from_slice(&[0xA5; 16]);

        let (a, b) = file.split_at_mut(SLOT_BYTES);
        a.copy_from_slice(&intact);
        b.copy_from_slice(&torn);

        let (sb, which) = Superblock::choose(&file).expect("intact slot wins");
        assert_eq!(sb.generation, 5);
        assert_eq!(which, 0);
        assert_eq!(
            Superblock::from_slot(&torn).unwrap_err(),
            SlotRejection::ChecksumMismatch
        );
    }

    #[test]
    fn both_slots_corrupt_names_both_reasons() {
        let file = vec![0u8; SUPERBLOCK_BYTES];
        assert_eq!(
            Superblock::choose(&file).unwrap_err(),
            FormatError::NoValidSuperblock {
                slot0: SlotRejection::BadMagic,
                slot1: SlotRejection::BadMagic,
            }
        );
    }

    #[test]
    fn a_short_file_is_truncated_not_bad_magic() {
        assert_eq!(
            Superblock::choose(&[]).unwrap_err(),
            FormatError::NoValidSuperblock {
                slot0: SlotRejection::Truncated,
                slot1: SlotRejection::Truncated,
            }
        );
    }

    #[test]
    fn a_wrong_version_is_reported_as_such_and_a_damaged_slot_is_not() {
        let mut slot = sample(1).to_slot().expect("fits");
        // Bump the version, then re-checksum so the slot is *intact* and
        // merely from another format. Without the re-checksum this test would
        // pass for the wrong reason, reporting ChecksumMismatch.
        {
            let (_, rest) = slot.split_at_mut(8);
            let (version, _) = rest.split_at_mut(4);
            version.copy_from_slice(&99u32.to_le_bytes());
        }
        let checksum = {
            let (covered, _) = slot.split_at(0x1f8);
            crate::format::hash64(covered)
        };
        {
            let (_, tail) = slot.split_at_mut(0x1f8);
            tail.copy_from_slice(&checksum.to_le_bytes());
        }
        assert_eq!(
            Superblock::from_slot(&slot).unwrap_err(),
            SlotRejection::UnsupportedVersion
        );
    }

    #[test]
    fn too_many_live_segments_is_an_error_not_a_truncated_list() {
        let mut sb = sample(1);
        sb.live_segments = (0..u32::try_from(MAX_LIVE_SEGMENTS)
            .unwrap_or(0)
            .saturating_add(1))
            .collect();
        assert_eq!(
            sb.to_slot().unwrap_err(),
            FormatError::TooManySegments {
                count: MAX_LIVE_SEGMENTS.saturating_add(1),
                limit: MAX_LIVE_SEGMENTS,
            }
        );
    }

    #[test]
    fn the_full_live_segment_set_round_trips() {
        let mut sb = sample(1);
        sb.live_segments = (1..=u32::try_from(MAX_LIVE_SEGMENTS).unwrap_or(1)).collect();
        let slot = sb.to_slot().expect("exactly at the limit fits");
        assert_eq!(Superblock::from_slot(&slot).expect("parse"), sb);
    }

    #[test]
    fn an_unknown_op_kind_reads_as_create_rather_than_failing_the_slot() {
        let mut slot = sample(1).to_slot().expect("fits");
        {
            let (_, rest) = slot.split_at_mut(0x39);
            let (op, _) = rest.split_at_mut(1);
            op.copy_from_slice(&[200]);
        }
        let checksum = {
            let (covered, _) = slot.split_at(0x1f8);
            crate::format::hash64(covered)
        };
        {
            let (_, tail) = slot.split_at_mut(0x1f8);
            tail.copy_from_slice(&checksum.to_le_bytes());
        }
        assert_eq!(
            Superblock::from_slot(&slot).expect("parse").op,
            OpKind::Create
        );
    }

    #[test]
    fn initial_starts_at_generation_one_with_one_segment() {
        let sb = Superblock::initial(30, 7);
        assert_eq!(sb.generation, 1);
        assert_eq!(sb.live_segments, vec![1]);
        assert_eq!(sb.open_segment, 1);
        assert_eq!(sb.record_count, 0);
    }
}
