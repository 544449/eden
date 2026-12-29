//! The dependency table: the file that says which files exist.
//!
//! # What this is for
//!
//! `-image` cannot enumerate from a manifest — the service refuses
//! `manifestId`. What it does instead: the file service hands over a
//! **dependency-table file id** in the same record as the executable id, that
//! file is fetched like any other, and the ids inside it are the work.
//!
//! That is why ordinary play can never converge on a complete archive. Ordinary
//! play never enumerates, so a normally-played client fetches only what it
//! happens to need. Not slower — **unreachable**. `-image` exists for that
//! reason and no other.
//!
//! # The format
//!
//! The records are **variable length**:
//!
//! ```text
//! u32  0                     header, always zero
//! record, repeated:
//!   u32  a       non-zero    the first id
//!   u32  b       non-zero    the second id -- unique, and ASCENDING
//!   u32  ...     non-zero    zero or more further ids
//!   u32  0                   terminator
//! ```
//!
//! **Every record has at least two ids.** The second `u32` is unique and
//! ascending; the first is unique but *not* sorted.
//!
//! # Which ids `-image` should ask for
//!
//! **Every distinct id in the table** — first fields and later fields alike. The
//! executable's seed ids (`manifest_sel0`) are a subset of the table's, so
//! **`-image` gains nothing from the seed** — enumerating the table already
//! covers it. The seed still matters for *ordering* (fetch the load-bearing
//! files first) and for the prefetch paths that are not `-image`, so it is kept
//! as a parameter rather than dropped. **Field0 is the `fileId` and field1 the
//! `baseId`**: an id is looked up by `baseId` and requested by `fileId`. For
//! most ids the base id *is* the file id, and the conversion is the identity.
//!
//! **Later fields count too:** taking only the first fields would be silently
//! short by up to 38,409 ids. An id the service does not know closes the
//! connection, and [`crate::NetworkSource`] turns it into `NotFound` and
//! carries on.
//!
//! # The parser questions
//!
//! - **Minimum valid input.** Four bytes: the zero header alone is a
//!   well-formed empty table.
//! - **Maximum allocation.** One `Vec<AssetId>` of at most `len / 4` entries,
//!   bounded by the input — there is no length field to lie about, so a
//!   hostile table cannot induce an allocation larger than itself.
//!   [`MAX_TABLE_BYTES`] caps the input before that.
//! - **Truncation.** A record with no terminator before the end is
//!   [`DependError::Unterminated`]. Bytes that do not divide into `u32`s are
//!   [`DependError::Ragged`]. Neither is silently accepted: a truncated table
//!   would produce a short id set, and a short id set produces an incomplete
//!   archive that looks like a successful run.
//! - **Unknown version.** There is no version field. A non-zero first dword
//!   is [`DependError::BadHeader`] rather than a record, because every
//!   real table starts with zero and a table that does not is not one
//!   this parser understands.
//! - **Invalid offset.** No input-derived offsets exist in this format.
//!
//! **Take the table's id from the service's announcement, never as a constant** — it advances with
//! every build.

use eden_core::AssetId;

/// The largest dependency table this parser will accept, decompressed.
///
/// 64 MiB against a table of 2.5 MiB — room for the table to grow by an order
/// of magnitude, and still a bound. The format states no limit, so this is
/// Eden's own refusal to allocate without one.
pub const MAX_TABLE_BYTES: usize = 64 * 1024 * 1024;

/// Why a dependency table could not be read.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DependError {
    /// Longer than [`MAX_TABLE_BYTES`].
    #[error("the dependency table is {len} bytes, over the {max} limit")]
    TooLarge {
        /// What arrived.
        len: usize,
        /// The cap.
        max: usize,
    },

    /// Not a whole number of `u32`s.
    #[error("the dependency table is {len} bytes, which is not a whole number of ids")]
    Ragged {
        /// What arrived.
        len: usize,
    },

    /// Empty, or the first dword is not the expected zero.
    #[error("the dependency table does not start with a zero header")]
    BadHeader,

    /// The last record has no terminator, so the table was cut short.
    #[error("the dependency table ends mid-record, {ids} ids into it")]
    Unterminated {
        /// How many ids the unterminated record already held.
        ids: usize,
    },

    /// A record held fewer than the two ids every real record has.
    #[error("a dependency record holds {found} ids, and every record holds at least two")]
    ShortRecord {
        /// How many were found before the terminator.
        found: usize,
    },

    /// Two records name one baseId, so a lookup by baseId is ambiguous.
    #[error("two dependency records name base id {base_id}")]
    DuplicateBase {
        /// The repeated baseId.
        base_id: u32,
    },
}

/// Every distinct file id the table names, in first-seen order.
///
/// Order is kept rather than sorted, so the fetch order follows the table's
/// own — which is sorted by the second field and therefore already close to
/// the order the service laid the files out in. Sorting by the *first* field
/// instead would be Eden inventing an order the client does not use.
///
/// # Errors
///
/// Any [`DependError`]; see the module docs' parser questions.
pub fn parse(bytes: &[u8]) -> Result<Vec<AssetId>, DependError> {
    // At most one id per dword, so this cannot grow past the input.
    let mut ids: Vec<AssetId> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    walk(bytes, |_, value| {
        if seen.insert(value) {
            ids.push(AssetId::from_raw(u64::from(value)));
        }
        Ok(())
    })?;
    Ok(ids)
}

/// What `-image` asks the service for: [`parse`]'s ids, in its order,
/// **without a baseId whose record names another file** (unless some record
/// names it as a file). The service answers such a baseId with its old
/// revision. The converted file is asked for and kept under the baseId;
/// Eden's readers convert the same way ([`crate::DependConvertingSource`]).
///
/// # Errors
///
/// Any [`DependError`] [`parse`] reports.
pub fn fetch_ids(bytes: &[u8]) -> Result<Vec<AssetId>, DependError> {
    let mut files = std::collections::HashSet::new();
    let mut moved = std::collections::HashSet::new();
    let mut file_id = 0u32;
    walk(bytes, |position, value| {
        match position {
            0 => {
                file_id = value;
                files.insert(value);
            }
            1 if value != file_id => {
                moved.insert(value);
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(parse(bytes)?
        .into_iter()
        .filter(|id| {
            u32::try_from(id.raw())
                .map_or(true, |raw| !moved.contains(&raw) || files.contains(&raw))
        })
        .collect())
}

/// Every record's `(baseId, fileId)` pair where the two differ, sorted by
/// baseId: the table a requested id is looked up in.
///
/// Field 0 is the fileId and field 1 the baseId, looked up by baseId, one
/// lookup and no chaining. A record whose two fields agree converts to itself
/// and is left out.
///
/// # Errors
///
/// Any [`DependError`] [`parse`] reports, and
/// [`DependError::DuplicateBase`] if two records name one baseId, since the
/// lookup would then depend on which one a search found.
pub fn conversions(bytes: &[u8]) -> Result<Vec<(u32, u32)>, DependError> {
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let mut file_id = 0u32;
    walk(bytes, |position, value| {
        match position {
            0 => file_id = value,
            1 if value != file_id => pairs.push((value, file_id)),
            _ => {}
        }
        Ok(())
    })?;
    pairs.sort_unstable();
    if let Some(&[(base_id, _), _]) = pairs
        .windows(2)
        .find(|w| matches!(w, [(a, _), (b, _)] if a == b))
    {
        return Err(DependError::DuplicateBase { base_id });
    }
    Ok(pairs)
}

/// Walks every id of every record, validated, handing `on_id` its position
/// within its record and its value.
///
/// The one place the format's rules are applied, so [`parse`] and
/// [`conversions`] cannot disagree about what a well-formed table is.
fn walk(
    bytes: &[u8],
    mut on_id: impl FnMut(usize, u32) -> Result<(), DependError>,
) -> Result<(), DependError> {
    if bytes.len() > MAX_TABLE_BYTES {
        return Err(DependError::TooLarge {
            len: bytes.len(),
            max: MAX_TABLE_BYTES,
        });
    }
    if !bytes.len().is_multiple_of(4) {
        return Err(DependError::Ragged { len: bytes.len() });
    }

    let mut dwords = bytes.as_chunks::<4>().0.iter().map(|c| {
        let mut word = [0u8; 4];
        word.copy_from_slice(c);
        u32::from_le_bytes(word)
    });

    match dwords.next() {
        Some(0) => {}
        _ => return Err(DependError::BadHeader),
    }

    let mut in_record = 0usize;
    for value in dwords {
        if value == 0 {
            if in_record < 2 {
                return Err(DependError::ShortRecord { found: in_record });
            }
            in_record = 0;
            continue;
        }
        on_id(in_record, value)?;
        in_record = in_record.saturating_add(1);
    }

    if in_record != 0 {
        return Err(DependError::Unterminated { ids: in_record });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DependError, MAX_TABLE_BYTES, fetch_ids, parse};
    use eden_core::AssetId;

    /// Builds a table: a zero header, then each record terminated by a zero.
    fn table(records: &[&[u32]]) -> Vec<u8> {
        let mut out = 0u32.to_le_bytes().to_vec();
        for record in records {
            for id in *record {
                out.extend_from_slice(&id.to_le_bytes());
            }
            out.extend_from_slice(&0u32.to_le_bytes());
        }
        out
    }

    fn ids(raw: &[u64]) -> Vec<AssetId> {
        raw.iter().copied().map(AssetId::from_raw).collect()
    }

    /// **The conversion map: baseId -> fileId, sorted by baseId, identity
    /// records left out.**
    ///
    /// Fails on reading the pair the wrong way round (13290 -> 375811 is field1
    /// -> field0), keeping identity records, or not sorting (the lookup is a
    /// binary search).
    #[test]
    fn conversions_map_field1_to_field0_sorted_and_skip_identities() {
        use super::conversions;
        let bytes = table(&[
            &[375_811, 13_290, 13_167],
            &[0x2005, 0x2005],
            &[223_445, 8_292],
        ]);
        assert_eq!(
            conversions(&bytes).expect("well formed"),
            vec![(8_292, 223_445), (13_290, 375_811)]
        );
    }

    /// **Two records naming one baseId are refused.**
    ///
    /// Fails on a map that keeps whichever record a sort happened to put first.
    #[test]
    fn a_duplicate_base_id_is_refused() {
        use super::conversions;
        let bytes = table(&[&[375_811, 13_290], &[999_999, 13_290]]);
        assert_eq!(
            conversions(&bytes),
            Err(DependError::DuplicateBase { base_id: 13_290 })
        );
        // And the shared validation still applies to this reader.
        assert_eq!(conversions(&[1, 0, 0, 0]), Err(DependError::BadHeader));
    }

    #[test]
    fn the_shape_of_a_real_table_round_trips() {
        // The first six records of table 0x5f0a4, verbatim -- including the
        // two that repeat an id and the two that carry a third.
        let bytes = table(&[
            &[0x2005, 0x2005],
            &[0x2006, 0x2006],
            &[0x368d5, 0x2064],
            &[0x3696e, 0x206f, 0x1abdd],
            &[0x3696f, 0x2074],
            &[0x36970, 0x2079, 0x1abdd],
        ]);
        assert_eq!(
            parse(&bytes).expect("a real table shape"),
            ids(&[
                0x2005, 0x2006, 0x368d5, 0x2064, 0x3696e, 0x206f, 0x1abdd, 0x3696f, 0x2074,
                0x36970, 0x2079,
            ]),
            "every distinct id, in first-seen order, deduplicated across records"
        );
    }

    #[test]
    fn a_bare_header_is_a_valid_empty_table() {
        assert_eq!(parse(&0u32.to_le_bytes()), Ok(Vec::new()));
    }

    #[test]
    fn a_table_that_is_cut_short_is_refused_rather_than_shortened() {
        // The failure this rejects is the quiet one: a truncated table parses
        // into a smaller id set, and a smaller id set is an incomplete archive
        // that reports success.
        let mut bytes = table(&[&[7, 8]]);
        bytes.truncate(bytes.len().saturating_sub(4));
        assert_eq!(parse(&bytes), Err(DependError::Unterminated { ids: 2 }));
    }

    #[test]
    fn a_record_shorter_than_two_ids_is_refused() {
        // Every record holds at least two ids. A one-id record means the stream
        // is misaligned, not that a file has no dependency.
        let bytes = table(&[&[7]]);
        assert_eq!(parse(&bytes), Err(DependError::ShortRecord { found: 1 }));
    }

    #[test]
    fn a_missing_or_non_zero_header_is_refused() {
        assert_eq!(parse(&[]), Err(DependError::BadHeader));
        assert_eq!(parse(&1u32.to_le_bytes()), Err(DependError::BadHeader));
    }

    #[test]
    fn a_length_that_is_not_a_whole_number_of_ids_is_refused() {
        assert_eq!(parse(&[0, 0, 0]), Err(DependError::Ragged { len: 3 }));
    }

    #[test]
    fn an_oversized_table_is_refused_before_it_is_walked() {
        let len = MAX_TABLE_BYTES.saturating_add(4);
        let err = parse(&vec![0u8; len]).expect_err("over the cap");
        assert_eq!(
            err,
            DependError::TooLarge {
                len,
                max: MAX_TABLE_BYTES
            }
        );
    }

    #[test]
    fn a_hostile_table_cannot_induce_an_allocation_larger_than_itself() {
        // There is no length field to lie about: the id count is bounded by
        // the input's own length, one id per dword at most.
        let bytes = table(&[&[1, 2], &[3, 4], &[5, 6]]);
        let parsed = parse(&bytes).expect("well formed");
        assert!(parsed.len() <= bytes.len().saturating_div(4));
    }

    /// **`-image` asks for files, not for a baseId moved to another
    /// file** (the service's answer to that is the old revision); a baseId
    /// that is some record's file too, and a further id, stay.
    /// Fails when a moved baseId is asked for (94 old maps refused at the
    /// write), or a file is dropped.
    #[test]
    fn fetch_ids_leave_out_a_moved_base() {
        let bytes = table(&[&[10, 20, 30], &[40, 40], &[50, 60], &[60, 70]]);
        let ids: Vec<u64> = fetch_ids(&bytes)
            .expect("parses")
            .iter()
            .map(|id| id.raw())
            .collect();
        // 20 and 70 are moved bases; 60 is a moved base AND a file.
        assert_eq!(ids, [10, 30, 40, 50, 60]);
    }
}
