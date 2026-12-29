//! The file id table (which text files each language opens), and an **open question**.
//!
//! The table is in **writable `.data`**. Eden reads a *file*, so it gets the table's starting
//! bytes; whether a running client ever rewrites them is **not known**, so
//! [`crate::REQUIRED_TABLES`] stays empty. The ids resolve in the retail archive, each populated
//! row naming text files in its own language.
//!
//! These tests run on the executables alone (`super::retail`), on every one that holds the table.
//! A row holds `stride / 4` files. They fail when:
//!
//! 1. rows 0–10 and 17 (the twelve languages) are not fully non-null, or rows 11–16 not all zero;
//! 2. a populated slot is not a relocated pointer to an 8-byte `wchar_t[4]` of the shape
//!    `{w0, w1, 0, 0}`;
//! 3. an id repeats within a row or is shared between two languages;
//! 4. two builds with the same files per row decode to different ids.
//!
//! The interpretation of the bytes (`rows()`, `file_id()`) is in this test file and not in the
//! crate, which never interprets a `u32` as a file id.

use crate::idiom::{self, FindOptions, IdiomError, Outcome};
use crate::pe::PeImage;

use super::retail;

/// `[18][files]` string pointers.
const LANGUAGE_ROWS: usize = 18;
/// The rows of the twelve languages.
const POPULATED_ROWS: [usize; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 17];
/// A plausible file count per language.
const FILES_PER_LANGUAGE: std::ops::RangeInclusive<usize> = 90..=120;

/// Each retail executable's label and bytes (`super::retail`); `None` when
/// they are not configured (the run skips).
fn executables() -> Option<Vec<(String, Vec<u8>)>> {
    let paths = retail::executables()?;
    Some(
        paths
            .iter()
            .map(|p| (p.display().to_string(), retail::read(p)))
            .collect(),
    )
}

/// The file id table in `image`, or `None` for a build without it (printed);
/// any other failure fails the test.
fn located<'a>(label: &str, image: &PeImage<'a>) -> Option<idiom::ConstTable<'a>> {
    match extract(image) {
        Ok(table) => Some(table),
        Err(IdiomError::NotFound { .. }) => {
            println!("{label}: no s_fileId");
            None
        }
        Err(e) => panic!("s_fileId did not locate in {label}: {e}"),
    }
}

/// The table's files per language row.
fn files_per_row(table: &idiom::ConstTable<'_>) -> usize {
    usize::try_from(table.stride)
        .expect("a u32 fits")
        .div_euclid(4)
}

/// Every check of the table on every executable, each parsed once. Then
/// **reading 4: the content is the same between builds while the addresses in
/// it move** -- two builds with the same files per row decode to the same ids.
#[test]
fn s_field_id_reads_as_the_per_language_file_table_on_every_build() {
    let Some(exes) = executables() else {
        return;
    };
    let mut decoded: Vec<(String, u64, usize, Vec<u32>)> = Vec::new();
    for (label, bytes) in &exes {
        let image = PeImage::parse(bytes).expect("a retail Gw.exe is a PE32 image");
        let Some(table) = located(label, &image) else {
            continue;
        };
        assert_located_by_name(label, &table);
        assert_report_is_honest(label, &table);
        assert_refused_by_default(label, &image);
        let ids = assert_complete_file_set(label, &image, &table);
        decoded.push((label.clone(), table.base_va, files_per_row(&table), ids));
    }
    assert!(!decoded.is_empty(), "no executable holds s_fileId");
    for (i, (a, a_base, a_files, a_ids)) in decoded.iter().enumerate() {
        for (b, b_base, b_files, b_ids) in decoded.iter().skip(i + 1) {
            if a_files != b_files {
                continue;
            }
            println!("{a} ({a_base:#x}) vs {b} ({b_base:#x}): {a_files} files per row");
            assert_eq!(a_ids, b_ids, "{a} and {b} must decode to the same file ids");
        }
    }
}

fn assert_located_by_name(label: &str, table: &idiom::ConstTable<'_>) {
    let files = files_per_row(table);

    assert_eq!(table.name, "s_fileId");
    assert_eq!(table.count, 18, "18 language id rows, in {label}");
    assert_eq!(
        table.stride % 4,
        0,
        "the stride is `files` `wchar_t const*`, not one record, in {label}"
    );
    assert!(
        FILES_PER_LANGUAGE.contains(&files),
        "{files} files, in {label}"
    );
    assert_eq!(table.bytes.len(), LANGUAGE_ROWS * files * 4, "in {label}");
    assert_eq!(
        table.assert_expr,
        Some("index < arrsize(s_fileId)"),
        "the key is the client's own assertion text, in {label}"
    );
    assert!(
        table.assert_line.is_some(),
        "the PE passes the bare source line to the assertion, in {label}"
    );
}

/// The report must say what it actually established, including the two things
/// it could not.
fn assert_report_is_honest(label: &str, table: &idiom::ConstTable<'_>) {
    assert_eq!(table.checks.failed_required(), 0, "in {label}");

    // .data is MEM_WRITE, so page permissions establish nothing.
    let writable = table
        .checks
        .check("section-is-not-writable")
        .unwrap_or_else(|| panic!("the writability check ran, in {label}"));
    assert_eq!(
        writable.outcome,
        Outcome::Fail,
        "s_fileId is in writable .data; a Pass here would mean the section \
         lookup found the wrong section, in {label}"
    );

    // The source file name kept by the program is not next to this table, so it bounds
    // nothing. This is a named per-table exception, not a waiver.
    let extent = table
        .checks
        .check("extent-vs-assert-string")
        .unwrap_or_else(|| panic!("the extent check ran, in {label}"));
    assert_eq!(
        extent.outcome,
        Outcome::NotApplicable,
        "in {label}: {}",
        extent.detail
    );
    assert!(
        !table.checks.extent_self_validating(),
        "s_fileId's extent is not self-validating, and the report \
         must not claim otherwise, in {label}"
    );
}

/// Refusing a relocation-bearing table is the default, and taking the exception
/// is a per-table act with a reason beside it.
fn assert_refused_by_default(label: &str, image: &PeImage<'_>) {
    let err = idiom::find(image, "s_fileId")
        .expect_err("a table with a fixup per populated slot is not byte-copyable");
    assert!(
        matches!(err, idiom::IdiomError::CheckFailed { failed: 1, .. }),
        "in {label}: {err}"
    );
}

/// **Readings 1-3.** Fails on a wrong start, count or row length: the rows, the
/// pointers, what they point at and the ids are all read out of the table
/// itself. Returns the ids, row by row.
fn assert_complete_file_set(
    label: &str,
    image: &PeImage<'_>,
    table: &idiom::ConstTable<'_>,
) -> Vec<u32> {
    let files = files_per_row(table);
    let rows = rows(table.bytes, files);

    // 1. The populated set is exactly the twelve languages.
    let populated: Vec<usize> = (0..LANGUAGE_ROWS)
        .filter(|&r| rows[r].iter().any(|&p| p != 0))
        .collect();
    assert_eq!(
        populated, POPULATED_ROWS,
        "in {label}: the populated rows must be exactly the client's \
         twelve languages"
    );
    for &r in &POPULATED_ROWS {
        assert!(
            rows[r].iter().all(|&p| p != 0),
            "in {label}: row {r} is partly populated, which no reading of \
             'compiled in' or 'filled at run time' predicts"
        );
    }
    for r in (0..LANGUAGE_ROWS).filter(|r| !POPULATED_ROWS.contains(r)) {
        assert!(
            rows[r].iter().all(|&p| p == 0),
            "in {label}: row {r} is not the all-zero shape an unsupported \
             language has"
        );
    }

    // 2. Every populated slot is a relocated pointer to a two-code-unit path.
    assert_eq!(
        table.fixups.len(),
        POPULATED_ROWS.len() * files,
        "in {label}: one base relocation per populated slot, and none for a \
         NULL. This is an independent reading of the geometry: a wrong count \
         or stride changes which fixups fall inside the extent"
    );

    // 3. The ids partition: distinct per row, disjoint between rows.
    let mut all_ids = Vec::new();
    for &r in &POPULATED_ROWS {
        let mut ids: Vec<u32> = rows[r]
            .iter()
            .map(|&p| {
                let path = image
                    .read_va(u64::from(p), 8)
                    .unwrap_or_else(|e| panic!("in {label}: row {r} pointer {p:#x}: {e}"));
                file_id(path).unwrap_or_else(|| {
                    panic!("in {label}: row {r} pointer {p:#x} is not a wchar_t[4] path")
                })
            })
            .collect();
        all_ids.extend(ids.iter().copied());
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(
            ids.len(),
            files,
            "in {label}: row {r} must hold {files} distinct file ids -- \
             row 0's resolve through Gw.dat to distinct MFT slots, so this \
             is a set and not a multiset"
        );
    }
    let total = all_ids.len();
    let mut unique = all_ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        total,
        "in {label}: two languages share a file id, which a complete \
         per-language partition does not do"
    );
    all_ids
}

/// The file id table, extracted **on demand** — it is not in [`crate::REQUIRED_TABLES`] and it
/// must not be.
///
/// The relocation exception is stated here, at the call site, with its reason: every populated
/// slot of the table is a pointer to a string in the program and carries a base relocation, so
/// refusing the table for carrying them would refuse it outright. The fixups are recorded as blob
/// offset plus target RVA rather than discarded.
fn extract<'a>(image: &PeImage<'a>) -> Result<idiom::ConstTable<'a>, idiom::IdiomError> {
    idiom::find_with(
        image,
        "s_fileId",
        FindOptions {
            allow_relocations: true,
        },
    )
}

/// The blob as 18 rows of `files` little-endian `u32` pointers.
fn rows(blob: &[u8], files: usize) -> Vec<Vec<u32>> {
    (0..LANGUAGE_ROWS)
        .map(|r| {
            (0..files)
                .map(|c| {
                    let at = (r * files + c) * 4;
                    let raw: [u8; 4] = blob[at..at + 4].try_into().expect("four bytes");
                    u32::from_le_bytes(raw)
                })
                .collect()
        })
        .collect()
}

/// `fileId = (w0 - 0x100) + (w1 - 0x100) * 0xFF00 + 1` over a `wchar_t[4]` of
/// the shape `{w0, w1, 0, 0}`.
///
/// This lives in a **test**, not in the crate: `eden-exedata` never
/// interprets a `u32` as a file id.
fn file_id(path: &[u8]) -> Option<u32> {
    let w = |at: usize| -> Option<u32> {
        Some(u32::from(u16::from_le_bytes([
            *path.get(at)?,
            *path.get(at + 1)?,
        ])))
    };
    let (w0, w1, w2, w3) = (w(0)?, w(2)?, w(4)?, w(6)?);
    if w2 != 0 || w3 != 0 || w0 < 0x100 || w1 < 0x100 {
        return None;
    }
    Some((w0 - 0x100) + (w1 - 0x100) * 0xFF00 + 1)
}
