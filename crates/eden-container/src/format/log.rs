//! The index delta log, and the commit journal that rides inside it.
//!
//! Between index generations a commit appends here rather than rewriting the
//! whole 4.8 MB snapshot. Rewriting per commit would `fsync` 4.8 MB to record one
//! 28 KB asset — a **170x write amplification**, sustained, on the user's SSD
//! while they play. The log makes a commit a ~48-byte append plus one `fsync`.
//!
//! # The commit journal is not a second file
//!
//! The `CommitIntent` / `CommitDone` pair are **typed records in this same log**,
//! so post-mortem durability costs **zero extra `fsync`s**: the intent goes in
//! before the index records and the done record after, and the commit's one `fsync`
//! covers all three. An intent with no matching done names the generation, segment
//! and byte count that were in flight.
//!
//! Logs cannot do this job. Nothing `fsync`s a log line, the log truncates
//! under exactly the load that produces the interesting crash, recovery may
//! run days later in a different process, and a container copied to another
//! machine for support brings no logs with it. **Anything needed to explain a
//! crash is written durably into the container by the same `fsync` that
//! commits the operation.**
//!
//! # Framing
//!
//! Every record is `[ kind u8 ][ _pad u8 ][ body_len u16 ][ body ][ xxh3_64 ]`,
//! the hash covering the kind, the length and the body. A trailing record with
//! a bad hash is an in-flight tail and is truncated away at open; a record
//! whose framing does not parse ends the log at the same place. **A partial
//! tail is the expected state after a crash, not an error.**
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input:** the empty file. A log with no records is a
//!    container with nothing committed since its snapshot.
//! 2. **Maximum allocation:** `body_len` is a `u16`, so one record can name at
//!    most 64 KiB, and it is checked against the bytes actually remaining
//!    before the body is taken. Replay allocates one `IndexEntry` per record
//!    and nothing sized from the file's own claims.
//! 3. **Truncation:** replay stops at the last complete, checksum-valid
//!    record and reports how many bytes to truncate to. It never errors on a
//!    short tail.
//! 4. **Unknown version:** the log carries none; the superblock's version gate
//!    covers it. An **unknown record kind** ends replay rather than being
//!    skipped — a kind this build cannot interpret may bind an id, and
//!    skipping it would silently serve a stale binding.
//! 5. **Invalid offset:** entries' offsets are validated against real segment
//!    files by the reader, not here.

use crate::format::index::{INDEX_ENTRY_BYTES, IndexEntry};
use crate::format::{Writer, hash64};
use eden_core::Cursor;

/// Bytes of framing around each record body.
const FRAME_BYTES: usize = 4 + 8;

const KIND_COMMIT_INTENT: u8 = 1;
const KIND_INDEX_ENTRY: u8 = 2;
const KIND_COMMIT_DONE: u8 = 3;

const COMMIT_INTENT_BODY: usize = 8 * 8 + 4 + 1 + 3;
const COMMIT_DONE_BODY: usize = 8 + 8 + 1 + 7;

/// A commit is about to happen.
///
/// An intent with no matching [`CommitDone`] **is** the diagnosis: it names
/// the generation, the segment, the byte count and — via `session`/`request` —
/// the fetch that caused it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CommitIntent {
    /// Monotonic within one container, so records order without a clock.
    pub seq: u64,
    /// Joins to the log stream of the process that wrote it.
    pub session: u64,
    /// The `RequestId` that caused this commit, or `0`.
    pub request: u64,
    /// The `JobId` this commit belongs to, or `0`.
    pub job: u64,
    /// Generation before the commit.
    pub gen_before: u64,
    /// Generation this commit publishes.
    pub gen_after: u64,
    /// Blobs in this commit.
    pub blobs: u64,
    /// Payload bytes appended by this commit.
    pub bytes: u64,
    /// The segment they were appended to.
    pub segment: u32,
    /// What produced this generation, as [`super::superblock::OpKind`].
    pub op: u8,
}

/// The commit finished.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CommitDone {
    /// Matches the [`CommitIntent`] it closes.
    pub seq: u64,
    /// How long the commit took.
    pub elapsed_us: u64,
    /// `0` for success. Non-zero values are unassigned; a commit that fails
    /// writes no done record at all, which is what makes the gap the signal.
    pub outcome: u8,
}

/// One record in the delta log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum LogRecord {
    /// A commit is beginning.
    Intent(CommitIntent),
    /// One id is bound to one location.
    Entry(IndexEntry),
    /// The commit completed.
    Done(CommitDone),
}

impl LogRecord {
    /// Serialises this record, framing and checksum included.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let (kind, body) = match self {
            Self::Intent(i) => (KIND_COMMIT_INTENT, intent_body(i)),
            Self::Entry(e) => (KIND_INDEX_ENTRY, e.to_bytes().to_vec()),
            Self::Done(d) => (KIND_COMMIT_DONE, done_body(d)),
        };
        let mut out = Vec::with_capacity(body.len().saturating_add(FRAME_BYTES));
        out.push(kind);
        out.push(0);
        out.extend_from_slice(&u16::try_from(body.len()).unwrap_or(u16::MAX).to_le_bytes());
        out.extend_from_slice(&body);
        let checksum = hash64(&out);
        out.extend_from_slice(&checksum.to_le_bytes());
        out
    }
}

fn intent_body(i: &CommitIntent) -> Vec<u8> {
    let mut buf = [0u8; COMMIT_INTENT_BODY];
    let mut w = Writer::new(&mut buf);
    w.u64(i.seq);
    w.u64(i.session);
    w.u64(i.request);
    w.u64(i.job);
    w.u64(i.gen_before);
    w.u64(i.gen_after);
    w.u64(i.blobs);
    w.u64(i.bytes);
    w.u32(i.segment);
    w.u8(i.op);
    w.bytes(&[0u8; 3]);
    buf.to_vec()
}

fn done_body(d: &CommitDone) -> Vec<u8> {
    let mut buf = [0u8; COMMIT_DONE_BODY];
    let mut w = Writer::new(&mut buf);
    w.u64(d.seq);
    w.u64(d.elapsed_us);
    w.u8(d.outcome);
    w.bytes(&[0u8; 7]);
    buf.to_vec()
}

/// What a replay found. Exactly the four things recovery needs, and no raw
/// record list: a caller that could re-derive "which entries are committed"
/// for itself could get it wrong, and this is the recovery table.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Replay {
    /// Entries from commits that are **closed by a `CommitDone`** *and* whose
    /// generation the superblock has actually published.
    ///
    /// Two exclusions, and they are different failures. Entries after a
    /// trailing intent with no done record are **in flight**: the
    /// commit was interrupted. Entries in a *complete* commit whose
    /// `gen_after` is beyond the superblock's generation are **unpublished**:
    /// the log `fsync` landed and the superblock write did not, so a
    /// generation exists in the log that the commit point never published.
    /// Applying either would publish a generation the superblock never named.
    pub entries: Vec<IndexEntry>,
    /// Log length through the last accepted commit. Everything past this is
    /// discarded, and the log is truncated here.
    pub committed_bytes: u64,
    /// Bytes that parsed and checksummed, committed or not. `> committed_bytes`
    /// means a whole generation was rolled back; `< len` means a torn tail.
    pub good_bytes: u64,
    /// The `seq` of a trailing intent with no matching done record — exactly
    /// what an interrupted commit looks like from the outside, and what
    /// `Recovery` carries as `intent_without_done`.
    pub intent_without_done: Option<u64>,
}

/// Replays a delta-log file, keeping only what the superblock has published.
///
/// `published_generation` is the superblock's own generation. A commit whose
/// `gen_after` exceeds it landed in the log but never reached the commit
/// point, so it is rolled back.
///
/// Never fails on a short or damaged tail: that is the *expected* state after
/// a crash, not an error. Replay stops at the first record that does not
/// parse, does not checksum, or carries a kind this build cannot interpret.
#[must_use]
pub fn replay(bytes: &[u8], published_generation: u64) -> Replay {
    let mut entries = Vec::new();
    let mut pending: Vec<IndexEntry> = Vec::new();
    let mut open_intent: Option<CommitIntent> = None;
    let mut good = 0usize;
    let mut committed = 0usize;
    let mut cursor = Cursor::new(bytes);

    while let Some(record) = next_record(&mut cursor) {
        good = cursor.position();
        match record {
            LogRecord::Intent(i) => {
                pending.clear();
                open_intent = Some(i);
            }
            LogRecord::Entry(e) => {
                if open_intent.is_some() {
                    pending.push(e);
                }
            }
            LogRecord::Done(_) => {
                let published = open_intent.is_some_and(|i| i.gen_after <= published_generation);
                if published {
                    entries.append(&mut pending);
                    committed = good;
                } else {
                    // A complete commit the superblock never published, or a
                    // done record with no intent. Stop here: nothing after it
                    // can be published either, and continuing would apply a
                    // later commit over a rolled-back one.
                    pending.clear();
                    open_intent = None;
                    break;
                }
                open_intent = None;
            }
        }
    }

    Replay {
        entries,
        committed_bytes: u64::try_from(committed).unwrap_or(u64::MAX),
        good_bytes: u64::try_from(good).unwrap_or(u64::MAX),
        intent_without_done: open_intent.map(|i| i.seq),
    }
}

/// `None` = the log ends here: truncated, damaged, or a record kind this
/// build does not interpret. Each of those means the same thing to the caller
/// — everything from this point on is discarded — so they are one return.
fn next_record(cursor: &mut Cursor<'_>) -> Option<LogRecord> {
    if cursor.is_empty() {
        return None;
    }
    let framed_start = cursor.clone();
    let kind = cursor.u8().ok()?;
    let _pad = cursor.u8().ok()?;
    let body_len = usize::from(cursor.u16_le().ok()?);
    let body = cursor.take(body_len).ok()?;
    let stored = cursor.u64_le().ok()?;

    let covered_len = body_len.checked_add(4)?;
    let covered = framed_start.clone().take(covered_len).ok()?;
    if hash64(covered) != stored {
        return None;
    }

    let mut body_cursor = Cursor::new(body);
    let record = match kind {
        KIND_COMMIT_INTENT => LogRecord::Intent(parse_intent(&mut body_cursor)?),
        KIND_INDEX_ENTRY => {
            if body_len != INDEX_ENTRY_BYTES {
                return None;
            }
            LogRecord::Entry(IndexEntry::parse(&mut body_cursor, 0).ok()?)
        }
        KIND_COMMIT_DONE => LogRecord::Done(parse_done(&mut body_cursor)?),
        // An unknown kind ends replay. It is not skipped: a record this build
        // cannot interpret may bind an id, and skipping it would serve a stale
        // binding as though it were current.
        _ => return None,
    };
    Some(record)
}

fn parse_intent(c: &mut Cursor<'_>) -> Option<CommitIntent> {
    Some(CommitIntent {
        seq: c.u64_le().ok()?,
        session: c.u64_le().ok()?,
        request: c.u64_le().ok()?,
        job: c.u64_le().ok()?,
        gen_before: c.u64_le().ok()?,
        gen_after: c.u64_le().ok()?,
        blobs: c.u64_le().ok()?,
        bytes: c.u64_le().ok()?,
        segment: c.u32_le().ok()?,
        op: c.u8().ok()?,
    })
}

fn parse_done(c: &mut Cursor<'_>) -> Option<CommitDone> {
    Some(CommitDone {
        seq: c.u64_le().ok()?,
        elapsed_us: c.u64_le().ok()?,
        outcome: c.u8().ok()?,
    })
}

/// The filename for an index generation's snapshot. ASCII, id-derived only.
#[must_use]
pub fn index_snapshot_name(generation: u64) -> String {
    format!("{generation:010}.idx")
}

/// The filename for an index generation's delta log.
#[must_use]
pub fn index_log_name(generation: u64) -> String {
    format!("{generation:010}.log")
}

/// Bytes of delta log past which the writer publishes a fresh snapshot.
///
/// About 8 MB, free to tune against open time.
pub const CHECKPOINT_THRESHOLD_BYTES: u64 = 8 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::{CommitDone, CommitIntent, LogRecord, index_log_name, index_snapshot_name, replay};
    use crate::format::codec::Codec;
    use crate::format::index::IndexEntry;
    use crate::offset::ContainerOffset;
    use eden_core::AssetId;

    /// Every commit in these tests publishes generation `seq`, so
    /// `replay(bytes, N)` means "the superblock got as far as commit N".
    const ALL: u64 = u64::MAX;

    fn entry(id: u64, offset: u64) -> IndexEntry {
        IndexEntry {
            id: AssetId::from_raw(id),
            segment: 1,
            offset: ContainerOffset::new(offset),
            stored_len: 10,
            plain_len: 20,
            codec: Codec::None,
            tombstone: false,
        }
    }

    fn commit(seq: u64, entries: &[IndexEntry]) -> Vec<u8> {
        let mut out = LogRecord::Intent(CommitIntent {
            seq,
            gen_before: seq.saturating_sub(1),
            gen_after: seq,
            blobs: u64::try_from(entries.len()).unwrap_or(0),
            ..CommitIntent::default()
        })
        .to_bytes();
        for e in entries {
            out.extend_from_slice(&LogRecord::Entry(*e).to_bytes());
        }
        out.extend_from_slice(
            &LogRecord::Done(CommitDone {
                seq,
                ..CommitDone::default()
            })
            .to_bytes(),
        );
        out
    }

    fn len_u64(v: &[u8]) -> u64 {
        u64::try_from(v.len()).expect("test buffers are small")
    }

    #[test]
    fn an_empty_log_replays_to_nothing() {
        let r = replay(&[], ALL);
        assert_eq!(r.entries, []);
        assert_eq!(r.good_bytes, 0);
        assert_eq!(r.committed_bytes, 0);
        assert_eq!(r.intent_without_done, None);
    }

    #[test]
    fn a_whole_commit_round_trips() {
        let entries = [entry(1, 4096), entry(2, 0x1_0000_0000)];
        let bytes = commit(1, &entries);
        let r = replay(&bytes, ALL);
        assert_eq!(r.entries, entries.to_vec());
        assert_eq!(r.good_bytes, len_u64(&bytes));
        assert_eq!(r.committed_bytes, len_u64(&bytes));
        assert_eq!(r.intent_without_done, None);
    }

    #[test]
    fn a_truncated_tail_is_dropped_and_reported_rather_than_erroring() {
        let first = commit(1, &[entry(1, 4096)]);
        let mut bytes = first.clone();
        bytes.extend_from_slice(&commit(2, &[entry(2, 8192)]));
        bytes.truncate(first.len().saturating_add(9));

        let r = replay(&bytes, ALL);
        assert_eq!(r.good_bytes, len_u64(&first), "the torn record is dropped");
        assert_eq!(r.committed_bytes, len_u64(&first));
        assert_eq!(r.entries, vec![entry(1, 4096)]);
    }

    #[test]
    fn a_flipped_bit_ends_replay_at_the_last_good_record() {
        let first = commit(1, &[entry(1, 4096)]);
        let mut bytes = first.clone();
        bytes.extend_from_slice(&commit(2, &[entry(2, 8192)]));
        let at = first.len().saturating_add(6);
        if let Some(byte) = bytes.get_mut(at) {
            *byte ^= 0xFF;
        }
        let r = replay(&bytes, ALL);
        assert_eq!(r.good_bytes, len_u64(&first));
        assert_eq!(r.entries, vec![entry(1, 4096)]);
    }

    #[test]
    fn entries_after_an_intent_with_no_done_are_not_committed() {
        // This is the case that decides whether a crash between
        // the log fsync and the superblock write loses data or invents it.
        let first = commit(1, &[entry(1, 4096)]);
        let mut bytes = first.clone();
        bytes.extend_from_slice(
            &LogRecord::Intent(CommitIntent {
                seq: 2,
                gen_after: 2,
                ..CommitIntent::default()
            })
            .to_bytes(),
        );
        bytes.extend_from_slice(&LogRecord::Entry(entry(2, 8192)).to_bytes());

        let r = replay(&bytes, ALL);
        assert_eq!(
            r.good_bytes,
            len_u64(&bytes),
            "every record here is well-formed"
        );
        assert_eq!(
            r.committed_bytes,
            len_u64(&first),
            "the log is truncated back to the last closed commit"
        );
        assert_eq!(r.entries, vec![entry(1, 4096)]);
        assert_eq!(r.intent_without_done, Some(2));
    }

    #[test]
    fn a_complete_commit_the_superblock_never_published_is_rolled_back() {
        // The reason `replay` takes a generation at all. The
        // log fsync landed; the superblock write did not. Every record here is
        // intact, so nothing but the generation comparison can catch it.
        let first = commit(1, &[entry(1, 4096)]);
        let mut bytes = first.clone();
        bytes.extend_from_slice(&commit(2, &[entry(2, 8192)]));

        let published = replay(&bytes, 1);
        assert_eq!(
            published.entries,
            vec![entry(1, 4096)],
            "generation 2 exists in the log and was never committed"
        );
        assert_eq!(published.committed_bytes, len_u64(&first));
        assert_eq!(
            published.good_bytes,
            len_u64(&bytes),
            "and it is intact, which is exactly why only the generation catches it"
        );

        // With the superblock at 2, the same bytes replay in full.
        assert_eq!(
            replay(&bytes, 2).entries,
            vec![entry(1, 4096), entry(2, 8192)]
        );
    }

    #[test]
    fn an_unknown_record_kind_ends_replay_instead_of_being_skipped() {
        let first = commit(1, &[entry(1, 4096)]);
        let mut bytes = first.clone();
        let mut unknown = vec![99u8, 0, 0, 0];
        let checksum = crate::format::hash64(&unknown);
        unknown.extend_from_slice(&checksum.to_le_bytes());
        bytes.extend_from_slice(&unknown);
        bytes.extend_from_slice(&commit(2, &[entry(2, 8192)]));

        let r = replay(&bytes, ALL);
        assert_eq!(
            r.good_bytes,
            len_u64(&first),
            "replay must stop, not skip and keep going"
        );
        assert_eq!(r.entries, vec![entry(1, 4096)]);
    }

    #[test]
    fn a_stray_entry_outside_any_commit_is_not_published() {
        let bytes = LogRecord::Entry(entry(1, 4096)).to_bytes();
        assert_eq!(replay(&bytes, ALL).entries, []);
    }

    #[test]
    fn a_later_commit_rebinding_an_id_wins() {
        let mut bytes = commit(1, &[entry(1, 4096)]);
        bytes.extend_from_slice(&commit(2, &[entry(1, 8192)]));
        let r = replay(&bytes, ALL);
        assert_eq!(
            r.entries,
            vec![entry(1, 4096), entry(1, 8192)],
            "replay preserves order; the snapshot applies them in it"
        );
    }

    #[test]
    fn generated_names_are_ascii_and_id_derived_only() {
        assert_eq!(index_snapshot_name(42), "0000000042.idx");
        assert_eq!(index_log_name(42), "0000000042.log");
        assert!(index_snapshot_name(42).is_ascii());
    }
}
