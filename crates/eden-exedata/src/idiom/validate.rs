//! Validation is not optional, and every outcome is recorded.
//!
//! **The summary is not the deliverable.** Each check below records `Pass`,
//! `Fail` or `NotApplicable` with the numbers that produced it, so a caller
//! logs what was actually checked rather than a green tick.
//!
//! # The load-bearing one
//!
//! > `base + count * stride` must land exactly on the source file name the program keeps beside
//! > the table, right after it.
//!
//! When it holds, base, count and stride confirm each other. **Where it does not apply the
//! exception is named per table, never waived globally** — for the file id table that name is not
//! next to the table, so it bounds nothing. That is `NotApplicable`, and the extent is assumed
//! rather than self-validating.
//!
//! # `MEM_WRITE` is per-table and is deliberately not a requirement
//!
//! Requiring no `MEM_WRITE` would be wrong for the arrays in `.data`. Only
//! `READ | INITIALIZED_DATA` is required here; writability is **recorded** as
//! its own check whose failure means *page permissions establish nothing about
//! this table*, not *this table is bad*.

use crate::pe::{Fixup, PeImage};

use super::FindOptions;
use super::accessor::Accessor;

/// How much a failed check costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// A failure means nothing is emitted.
    Required,
    /// A failure lowers confidence and is recorded; extraction continues.
    Corroborating,
}

/// What a check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The check ran and held.
    Pass,
    /// The check ran and did not hold.
    Fail,
    /// The check does not apply to this table in this image, with the reason
    /// in the detail. **Not** a pass: nothing was established.
    NotApplicable,
}

/// One check's outcome, with the numbers that produced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// Stable identifier.
    pub name: &'static str,
    /// Whether a failure is fatal.
    pub severity: Severity,
    /// What the check found.
    pub outcome: Outcome,
    /// The reading, in enough detail to reproduce it by hand.
    pub detail: String,
}

impl Check {
    /// Did this check fail in a way that stops an extraction?
    #[must_use]
    pub fn is_fatal(&self) -> bool {
        self.severity == Severity::Required && self.outcome == Outcome::Fail
    }
}

/// Every check's outcome for one located table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationReport {
    checks: Vec<Check>,
}

impl ValidationReport {
    /// Every check, in the order it ran.
    #[must_use]
    pub fn checks(&self) -> &[Check] {
        &self.checks
    }

    /// How many **required** checks failed. Zero is the only acceptable value
    /// on an extraction path.
    #[must_use]
    pub fn failed_required(&self) -> usize {
        self.checks.iter().filter(|c| c.is_fatal()).count()
    }

    /// Did the extent land on a boundary the image itself defines?
    ///
    /// `false` means the extent is assumed. One clean case must not set the
    /// confidence level for every table.
    #[must_use]
    pub fn extent_self_validating(&self) -> bool {
        self.checks
            .iter()
            .any(|c| c.name == "extent-lands-on-a-boundary" && c.outcome == Outcome::Pass)
    }

    /// The named check, if it ran.
    #[must_use]
    pub fn check(&self, name: &str) -> Option<&Check> {
        self.checks.iter().find(|c| c.name == name)
    }

    fn add(&mut self, name: &'static str, severity: Severity, outcome: Outcome, detail: String) {
        self.checks.push(Check {
            name,
            severity,
            outcome,
            detail,
        });
    }
}

impl core::fmt::Display for ValidationReport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for c in &self.checks {
            let mark = match (c.outcome, c.severity) {
                (Outcome::Pass, _) => "PASS",
                (Outcome::Fail, Severity::Required) => "FAIL",
                (Outcome::Fail, Severity::Corroborating) => "warn",
                (Outcome::NotApplicable, _) => "n/a ",
            };
            writeln!(f, "  [{mark}] {:<34} {}", c.name, c.detail)?;
        }
        Ok(())
    }
}

/// Does `base + count * stride` land on a boundary the image itself defines?
///
/// Two boundaries count, and both come from the program rather than from any expectation of ours:
/// the source file name kept beside the table, and the start of another table found, allowing up
/// to 8 bytes of padding.
///
/// `None` is not a failure — it means the extent is assumed rather than
/// self-validating, and the report says which.
pub(super) fn extent_boundary(acc: &Accessor<'_>, others: &[Accessor<'_>]) -> Option<String> {
    let end = acc.end_va();
    if acc.assert_file_va == Some(end) {
        return Some(format!(
            "ends exactly on its own file-name text at {end:#010x}"
        ));
    }
    for other in others {
        if other.base_va == acc.base_va {
            continue;
        }
        let Some(gap) = other.base_va.checked_sub(end) else {
            continue;
        };
        if gap <= 8 {
            let named = other.symbol().map_or(String::new(), |s| format!(" ({s})"));
            return Some(format!(
                "ends {gap} B before the next located array at {:#010x}{named}",
                other.base_va
            ));
        }
    }
    None
}

/// Run every check. Returns the report, the table's bytes (empty if a required
/// check stopped the read) and the fixups inside the extent.
pub(super) fn run<'a>(
    image: &PeImage<'a>,
    acc: &Accessor<'a>,
    all: &[Accessor<'a>],
    options: FindOptions,
) -> (ValidationReport, &'a [u8], Vec<Fixup>) {
    let mut report = ValidationReport::default();
    let total = acc.total_bytes();
    let end_va = acc.end_va();

    // -- the extent is a size, so bound it before it sizes anything ---------
    let Ok(len) = u32::try_from(total) else {
        report.add(
            "extent-fits-a-u32",
            Severity::Required,
            Outcome::Fail,
            format!(
                "count {} * stride {} = {total} B, which no section can hold",
                acc.count, acc.stride
            ),
        );
        return (report, &[], Vec::new());
    };

    let Some(section) = residency(&mut report, image, acc) else {
        return (report, &[], Vec::new());
    };

    // -- extent -------------------------------------------------------------
    let Some(rva) = acc.base_va.checked_sub(image.image_base()) else {
        report.add(
            "extent-within-section",
            Severity::Required,
            Outcome::Fail,
            format!("base {:#010x} is below the image base", acc.base_va),
        );
        return (report, &[], Vec::new());
    };
    let rva = u32::try_from(rva).unwrap_or(u32::MAX);
    let within = section.contains_rva(rva, len);
    report.add(
        "extent-within-section",
        Severity::Required,
        if within { Outcome::Pass } else { Outcome::Fail },
        format!(
            "[{:#010x}, {end_va:#010x}) = {total} B vs {} rva {:#x}+{:#x}",
            acc.base_va,
            section.name_str().unwrap_or("<unprintable>"),
            section.virtual_address,
            section.virtual_size
        ),
    );
    let backed = section.has_raw_bytes(rva, len);
    report.add(
        "extent-backed-by-file-bytes",
        Severity::Required,
        if backed { Outcome::Pass } else { Outcome::Fail },
        format!("section raw data is {:#x} B", section.raw_size),
    );
    if !(within && backed) {
        return (report, &[], Vec::new());
    }

    assert_string_checks(&mut report, acc, end_va);
    boundary_check(&mut report, acc, all, end_va);

    // -- the bytes themselves -----------------------------------------------
    let bytes = match image.read_va(acc.base_va, len) {
        Ok(bytes) => bytes,
        Err(e) => {
            report.add(
                "extent-readable",
                Severity::Required,
                Outcome::Fail,
                e.to_string(),
            );
            return (report, &[], Vec::new());
        }
    };

    // A count that overran the array walks into the string pool that follows.
    let tail_len = usize::try_from(acc.stride).unwrap_or(usize::MAX);
    let tail = bytes
        .get(bytes.len().saturating_sub(tail_len)..)
        .unwrap_or(&[]);
    let printable = tail.iter().filter(|&&b| (0x20..=0x7E).contains(&b)).count();
    let looks_textual = printable.saturating_mul(4) >= tail.len().saturating_mul(3);
    report.add(
        "last-entry-is-not-text",
        Severity::Required,
        if looks_textual {
            Outcome::Fail
        } else {
            Outcome::Pass
        },
        format!(
            "{printable}/{} printable bytes in the final entry",
            tail.len()
        ),
    );

    let Some(fixups) = relocation_check(&mut report, image, acc, len, options) else {
        return (report, &[], Vec::new());
    };

    (report, bytes, fixups)
}

/// Base, section and section flags.
fn residency(
    report: &mut ValidationReport,
    image: &PeImage<'_>,
    acc: &Accessor<'_>,
) -> Option<crate::pe::SectionInfo> {
    let Some(section) = image.section_for_va(acc.base_va, 1) else {
        report.add(
            "base-in-a-section",
            Severity::Required,
            Outcome::Fail,
            format!("base {:#010x} is in no section", acc.base_va),
        );
        return None;
    };
    let section_name = section.name_str().unwrap_or("<unprintable>");
    report.add(
        "base-in-a-section",
        Severity::Required,
        Outcome::Pass,
        format!("base {:#010x} -> {section_name}", acc.base_va),
    );

    let flags_ok = section.readable && section.initialized_data;
    report.add(
        "section-is-readable-initialised-data",
        Severity::Required,
        if flags_ok {
            Outcome::Pass
        } else {
            Outcome::Fail
        },
        format!(
            "{section_name}: readable={} initialized_data={}",
            section.readable, section.initialized_data
        ),
    );
    report.add(
        "section-is-not-writable",
        Severity::Corroborating,
        if section.writable {
            Outcome::Fail
        } else {
            Outcome::Pass
        },
        if section.writable {
            format!(
                "{section_name} is MEM_WRITE, so page permissions establish \
                 NOTHING about whether these contents are fixed at build time"
            )
        } else {
            format!("{section_name} has no MEM_WRITE: cannot be assembled at load")
        },
    );

    Some(section)
}

/// The table must not run past the source file name kept after it.
fn assert_string_checks(report: &mut ValidationReport, acc: &Accessor<'_>, end_va: u64) {
    match acc.assert_file_va {
        None => report.add(
            "extent-vs-assert-string",
            Severity::Required,
            Outcome::NotApplicable,
            "the search found no file-name text".to_owned(),
        ),
        Some(string_va) if string_va < acc.base_va => report.add(
            "extent-vs-assert-string",
            Severity::Corroborating,
            Outcome::NotApplicable,
            format!("string {string_va:#x} precedes the array; nothing to bound"),
        ),
        Some(string_va) => {
            let gap = string_va.wrapping_sub(end_va);
            report.add(
                "extent-vs-assert-string",
                Severity::Required,
                if string_va >= end_va {
                    Outcome::Pass
                } else {
                    Outcome::Fail
                },
                format!(
                    "end {end_va:#010x}, file-name text {string_va:#010x}, gap {gap} B{}",
                    if gap == 0 { " -- exact" } else { "" }
                ),
            );
            report.add(
                "extent-ends-at-assert-string",
                Severity::Corroborating,
                if gap == 0 {
                    Outcome::Pass
                } else {
                    Outcome::Fail
                },
                if gap == 0 {
                    "base + count*stride == the file-name text's address".to_owned()
                } else {
                    format!(
                        "base + count*stride != the file-name text's address{}",
                        if gap < u64::from(acc.stride) {
                            " -- off by less than one entry: suspect a base bias \
                             (the value found is not always the array base)"
                        } else {
                            ""
                        }
                    )
                },
            );
        }
    }
}

/// Whether the extent lands on a boundary the image itself defines.
fn boundary_check(
    report: &mut ValidationReport,
    acc: &Accessor<'_>,
    all: &[Accessor<'_>],
    end_va: u64,
) {
    let boundary = extent_boundary(acc, all);
    report.add(
        "extent-lands-on-a-boundary",
        Severity::Corroborating,
        if boundary.is_some() {
            Outcome::Pass
        } else {
            Outcome::Fail
        },
        boundary.unwrap_or_else(|| {
            format!(
                "end {end_va:#010x} is not a boundary this image defines; extent is not established"
            )
        }),
    );
}

/// Relocation-freedom is **checked, never assumed**. Absence of relocations is
/// a positive result, not a missing one.
fn relocation_check(
    report: &mut ValidationReport,
    image: &PeImage<'_>,
    acc: &Accessor<'_>,
    len: u32,
    options: FindOptions,
) -> Option<Vec<Fixup>> {
    let fixups = match image.relocations_in(acc.base_va, len) {
        Ok(fixups) => fixups,
        Err(e) => {
            report.add(
                "relocations-in-extent",
                Severity::Required,
                Outcome::Fail,
                format!("the relocation directory could not be walked: {e}"),
            );
            return None;
        }
    };
    if fixups.is_empty() {
        report.add(
            "relocations-in-extent",
            Severity::Corroborating,
            Outcome::Pass,
            "no base relocation inside the extent; the blob is byte-copyable".to_owned(),
        );
    } else if options.allow_relocations {
        report.add(
            "relocations-in-extent",
            Severity::Corroborating,
            Outcome::Pass,
            format!(
                "{} base relocation(s), emitted as relocatable; each fixup is a blob \
                 offset and a target RVA",
                fixups.len()
            ),
        );
    } else {
        report.add(
            "relocations-in-extent",
            Severity::Required,
            Outcome::Fail,
            format!(
                "{} base relocation(s) inside the extent: these bytes are NOT \
                 byte-copyable. Set FindOptions::allow_relocations to emit them \
                 with their fixups recorded",
                fixups.len()
            ),
        );
        return None;
    }
    Some(fixups)
}
