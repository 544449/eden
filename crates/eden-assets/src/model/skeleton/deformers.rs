//! The skeleton's sequence deformers, the `hdr+0x52` table.
//!
//! A record is a 16-byte head `{u32 a, u32 sequence, u32 b, u32 k}` and `k`
//! `u32` transform ids, 1-based. The client binary-searches them by `(sequence,
//! b)` and adds one deformer per listed transform (`id − 1`). The meanings of
//! `a` and `b` are not known; Eden builds nothing from them.
//!
//! When files are combined the client remaps each id; a single file's ids are
//! taken as they stand.

use crate::animation::sounds::{DEFORMER_HEAD_LEN, DEFORMER_KEY_COUNT_AT, DEFORMER_KEY_LEN};

use super::Skeleton;

/// One deformer record.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeformerRecord {
    /// `+0x00`, meaning not known.
    pub head: u32,
    /// `+0x04`: the deformer sequence's id ([`super::Sequence::id`]).
    pub sequence: u32,
    /// `+0x08`: the second search key (`0` from every caller), meaning not
    /// known.
    pub key: u32,
    /// The transforms it moves, 1-based as stored.
    pub transforms: Vec<u32>,
}

/// A little-endian `u32` at `at`, `None` past the end.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at.checked_add(4)?)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
}

impl Skeleton<'_> {
    /// The `hdr+0x52` deformer records, in table order (empty when the walk
    /// could not reach the table, or it is empty).
    #[must_use]
    pub fn deformers(&self) -> Vec<DeformerRecord> {
        let mut out = Vec::new();
        let mut rest = self.deformers;
        while rest.len() >= DEFORMER_HEAD_LEN {
            let (Some(head), Some(sequence), Some(key), Some(k)) = (
                word(rest, 0),
                word(rest, 4),
                word(rest, 8),
                word(rest, DEFORMER_KEY_COUNT_AT),
            ) else {
                break;
            };
            let Ok(k) = usize::try_from(k) else {
                break;
            };
            let Some(len) = k
                .checked_mul(DEFORMER_KEY_LEN)
                .and_then(|n| n.checked_add(DEFORMER_HEAD_LEN))
            else {
                break;
            };
            let Some(record) = rest.get(..len) else {
                break;
            };
            let transforms = (0..k)
                .filter_map(|i| word(record, DEFORMER_HEAD_LEN.checked_add(i.checked_mul(4)?)?))
                .collect();
            out.push(DeformerRecord {
                head,
                sequence,
                key,
                transforms,
            });
            rest = rest.get(len..).unwrap_or_default();
        }
        out
    }

    /// The search made when adding a deformer: the record for sequence id
    /// `sequence` with the lowest key not below `key` (the client's lower bound
    /// on `(sequence, key)`, then its id check).
    #[must_use]
    pub fn deformer(&self, sequence: u32, key: u32) -> Option<DeformerRecord> {
        self.deformers()
            .into_iter()
            .filter(|r| r.sequence == sequence && r.key >= key)
            .min_by_key(|r| r.key)
    }
}
