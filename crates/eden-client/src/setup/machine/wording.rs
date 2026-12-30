//! Counts, sizes and the job result lines as the screens write them.

use super::{CheckedFiles, Line, PROGRESS_FULL, RepairEnd, Tone};

/// `12345` as `12,345`.
pub(super) fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && digits.len().saturating_sub(i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `one` for one file, else the count before `many`.
pub(super) fn counted(n: u64, one: &str, many: &str) -> String {
    if n == 1 {
        one.to_owned()
    } else {
        format!("{} {many}", grouped(n))
    }
}

/// The check's result.
pub(super) fn checked_lines(files: CheckedFiles) -> Vec<Line> {
    let read = if files.stopped {
        format!(
            "{} of {} files checked",
            grouped(files.checked),
            grouped(files.total)
        )
    } else {
        counted(files.checked, "1 file checked", "files checked")
    };
    if files.damaged == 0 {
        let fine = if files.stopped {
            "no damage so far"
        } else {
            "no damage"
        };
        return vec![Line::plain(format!("{read}: {fine}."))];
    }
    let damaged = counted(files.damaged, "1 is damaged", "are damaged");
    vec![Line::warning(format!("{read}: {damaged}."))]
}

/// The repair's count, naming the files it is about: `total` holds the `damaged` ones, the
/// rest are missing.
pub(super) fn repair_count(damaged: u64, done: u64, total: u64) -> String {
    let what = if damaged == 0 {
        "missing"
    } else if total > damaged {
        "damaged or missing"
    } else {
        "damaged"
    };
    format!(
        "{} of {} {what} files downloaded",
        grouped(done),
        grouped(total)
    )
}

/// How the repair ended (`None`: the check was stopped, so there was none).
pub(super) fn repair_lines(end: Option<&RepairEnd>, damaged: u64) -> Vec<Line> {
    let so_far = |done, total| Line::plain(format!("{}.", repair_count(damaged, done, total)));
    let again = "Check again to repair the damaged files.";
    let mut lines = Vec::new();
    match end {
        None => {
            if damaged > 0 {
                lines.push(Line::warning(again));
            }
        }
        Some(RepairEnd::Done(counts)) => {
            if counts.repaired > 0 {
                let fixed = counted(
                    counts.repaired,
                    "1 damaged file was repaired.",
                    "damaged files were repaired.",
                );
                lines.push(Line::plain(fixed));
            }
            if counts.downloaded > 0 {
                let got = counted(
                    counts.downloaded,
                    "1 missing file was downloaded.",
                    "missing files were downloaded.",
                );
                lines.push(Line::plain(got));
            } else if counts.not_served == 0 {
                lines.push(Line::plain("No files are missing."));
            }
            let damage = (counts.still_damaged > 0)
                .then(|| format!("{} damaged", grouped(counts.still_damaged)));
            let gaps =
                (counts.not_served > 0).then(|| format!("{} missing", grouped(counts.not_served)));
            let left: Vec<String> = damage.into_iter().chain(gaps).collect();
            if !left.is_empty() {
                let files = if counts.still_damaged.saturating_add(counts.not_served) == 1 {
                    "file"
                } else {
                    "files"
                };
                lines.push(Line::warning(format!(
                    "{} {files} could not be downloaded. Try again later.",
                    left.join(" and ")
                )));
            }
        }
        Some(RepairEnd::Stopped { done, total }) => {
            if *total == 0 {
                lines.push(Line::plain(
                    "Eden did not finish looking for missing files.",
                ));
            } else {
                lines.push(so_far(*done, *total));
            }
            if damaged > 0 {
                lines.push(Line::warning(again));
            }
        }
        Some(RepairEnd::Failed {
            problem,
            done,
            total,
        }) => {
            if *total > 0 {
                lines.push(so_far(*done, *total));
            }
            lines.push(Line::coded(
                problem.code,
                Tone::Warning,
                problem.message.clone(),
            ));
        }
    }
    lines
}

/// `done / total` of `scale`, `done` clamped; 0 while the total is unknown.
fn share(done: u64, total: u64, scale: u16) -> u128 {
    u128::from(done.min(total))
        .saturating_mul(u128::from(scale))
        .checked_div(u128::from(total))
        .unwrap_or(0)
}

/// The port screen's count line while a port runs: the share of the archive's
/// files copied; before the first count, that it is reading.
pub(super) fn port_count_line(done: u64, total: u64) -> String {
    if total == 0 {
        return "Reading Gw.dat...".to_owned();
    }
    format!("Copied {} %.", share(done, total, 100))
}

/// The download screen's count beside the bar, in bytes, and its speed once known.
pub(super) fn download_count_line(done: u64, total: u64, speed: Option<u64>) -> String {
    let percent = share(done, total, 100);
    let done = done.min(total);
    let speed = speed.map_or_default(|s| format!(", {}/s", human_bytes(s)));
    format!(
        "{} of {} ({percent} %){speed}",
        human_bytes(done),
        human_bytes(total)
    )
}

/// `done / total` on the progress control's scale, clamped.
pub(super) fn progress_of(done: u64, total: u64) -> u16 {
    u16::try_from(share(done, total, PROGRESS_FULL)).unwrap_or(PROGRESS_FULL)
}

/// A size in decimal units with one decimal: `12.3 MB`.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut unit = 0_usize;
    let mut scale: u64 = 1;
    while unit.saturating_add(1) < UNITS.len() && bytes.checked_div(scale).unwrap_or(0) >= 1000 {
        scale = scale.saturating_mul(1000);
        unit = unit.saturating_add(1);
    }
    let name = UNITS.get(unit).copied().unwrap_or("B");
    if unit == 0 {
        return format!("{bytes} {name}");
    }
    let tenths = u128::from(bytes)
        .saturating_mul(10)
        .checked_div(u128::from(scale))
        .unwrap_or(0);
    format!(
        "{}.{} {name}",
        tenths.checked_div(10).unwrap_or(0),
        tenths.checked_rem(10).unwrap_or(0)
    )
}
