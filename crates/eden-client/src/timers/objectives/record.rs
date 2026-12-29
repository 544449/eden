//! **Draft**: a finished run as GWToolbox keeps it on disk
//! (`ObjectiveTimerWindow.cpp` `ObjectiveSet::ToJson` / `FromJson`
//! 1739–1790, `Objective::ToJson` / `FromJson`, `e5189c58c`): its UTC start,
//! the map, its length, and per objective the name, status, start, end and
//! indent. Not wired yet: saving these per day and listing
//! them.
//!
//! **Eden's file is a line format** (no JSON crate in `eden-client`), one
//! file per UTC day as GWToolbox's `ObjectiveTimerRuns_YYYY-MM-DD.json`:
//! `run <utc_start> <mission> <duration|-> <failed 0/1>`, then
//! `o <status> <start|-> <done|-> <indent> <name…>` per objective.
//!
//! # Parsing (untrusted: a file on disk)
//!
//! - Minimum valid input: the [`HEADER`] line.
//! - Most it can allocate: [`MAX_RUNS`] runs of [`MAX_OBJECTIVES`]
//!   objectives, names cut at [`MAX_NAME`] characters.
//! - A line that does not parse, or an objective before any run, is
//!   skipped; another header is an error.
//!
//! Source: the record's fields transcribed from GWToolbox++
//! `ObjectiveTimerWindow.cpp`.

use std::fmt::Write as _;

use super::{Name, ObjectiveSet, Status};

/// The file's first line.
pub const HEADER: &str = "eden-objective-runs 1";
/// GWToolbox's `max_objectives_in_memory` (runs read).
pub const MAX_RUNS: usize = 200;
/// The most objectives a run keeps (Eden's bound).
pub const MAX_OBJECTIVES: usize = 64;
/// The most characters a name keeps (Eden's bound).
pub const MAX_NAME: usize = 128;
/// A missing time.
const NONE: &str = "-";

/// One objective as kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectiveRecord {
    /// Its label (a level is `"Level n"`, GWToolbox's English name).
    pub name: String,
    /// Its state.
    pub status: Status,
    /// Ms since the run's start it started.
    pub start: Option<u32>,
    /// Ms since the run's start it ended.
    pub done: Option<u32>,
    /// Its depth.
    pub indent: u8,
}

/// One run as kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRecord {
    /// `system_time`: Unix seconds, UTC.
    pub utc_start: u64,
    /// The map the run was made for.
    pub mission: u32,
    /// Its length, ms (`None`: unknown).
    pub duration: Option<u32>,
    /// Stopped with an objective running.
    pub failed: bool,
    /// The objectives.
    pub objectives: Vec<ObjectiveRecord>,
}

impl RunRecord {
    /// `ToJson` of `set`, which started at `utc_start` (Unix seconds).
    #[must_use]
    pub fn of(set: &ObjectiveSet, utc_start: u64) -> Self {
        Self {
            utc_start,
            mission: set.mission,
            duration: set.duration,
            failed: set.failed,
            objectives: set
                .objectives
                .iter()
                .take(MAX_OBJECTIVES)
                .map(|o| ObjectiveRecord {
                    name: match o.name {
                        // `"Level %d"`, 1-based as GWToolbox's names.
                        Name::Level(n) => format!("Level {}", n.saturating_add(1)),
                        Name::Label(l) => l.to_owned(),
                    },
                    status: o.status,
                    start: o.start,
                    done: o.done,
                    indent: o.indent,
                })
                .collect(),
        }
    }
}

const fn status_code(s: Status) -> u8 {
    match s {
        Status::NotStarted => 0,
        Status::Started => 1,
        Status::Completed => 2,
        Status::Failed => 3,
    }
}

const fn status_of(code: u8) -> Option<Status> {
    match code {
        0 => Some(Status::NotStarted),
        1 => Some(Status::Started),
        2 => Some(Status::Completed),
        3 => Some(Status::Failed),
        _ => None,
    }
}

fn time(t: Option<u32>) -> String {
    t.map_or_else(|| NONE.to_owned(), |t| t.to_string())
}

/// `None`: the word is [`NONE`]; `Err`: it does not read.
fn read_time(word: &str) -> Result<Option<u32>, ()> {
    if word == NONE {
        Ok(None)
    } else {
        word.parse().map(Some).map_err(|_| ())
    }
}

/// The file's text for `runs`.
#[must_use]
pub fn encode(runs: &[RunRecord]) -> String {
    let mut out = format!("{HEADER}\n");
    for r in runs {
        let _ = writeln!(
            out,
            "run {} {} {} {}",
            r.utc_start,
            r.mission,
            time(r.duration),
            u8::from(r.failed)
        );
        for o in &r.objectives {
            let name: String = o
                .name
                .chars()
                .filter(|c| *c != '\n' && *c != '\r')
                .collect();
            let _ = writeln!(
                out,
                "o {} {} {} {} {name}",
                status_code(o.status),
                time(o.start),
                time(o.done),
                o.indent
            );
        }
    }
    out
}

/// A file's runs back (module docs: the bounds); `None` without the header.
#[must_use]
pub fn decode(text: &str) -> Option<Vec<RunRecord>> {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some(HEADER) {
        return None;
    }
    let mut runs: Vec<RunRecord> = Vec::new();
    // Whether the last `run` line was kept: a skipped run's objectives are
    // skipped with it, not attached to the run before.
    let mut in_run = false;
    for line in lines {
        if line.trim_end() == HEADER {
            return None;
        }
        if let Some(rest) = line.strip_prefix("run ") {
            let w: Vec<&str> = rest.split_ascii_whitespace().collect();
            let parsed = match w[..] {
                [start, mission, duration, failed] => (|| {
                    Some(RunRecord {
                        utc_start: start.parse().ok()?,
                        mission: mission.parse().ok()?,
                        duration: read_time(duration).ok()?,
                        failed: failed == "1",
                        objectives: Vec::new(),
                    })
                })(),
                _ => None,
            };
            in_run = false;
            if let Some(r) = parsed.filter(|_| runs.len() < MAX_RUNS) {
                runs.push(r);
                in_run = true;
            }
        } else if let Some(rest) = line.strip_prefix("o ") {
            if !in_run {
                continue;
            }
            let mut w = rest.splitn(5, ' ');
            let (Some(status), Some(start), Some(done), Some(indent)) =
                (w.next(), w.next(), w.next(), w.next())
            else {
                continue;
            };
            let name: String = w.next().unwrap_or("").chars().take(MAX_NAME).collect();
            let record = (|| {
                Some(ObjectiveRecord {
                    name,
                    status: status_of(status.parse().ok()?)?,
                    start: read_time(start).ok()?,
                    done: read_time(done).ok()?,
                    indent: indent.parse().ok()?,
                })
            })();
            if let (Some(run), Some(o)) = (runs.last_mut(), record)
                && run.objectives.len() < MAX_OBJECTIVES
            {
                run.objectives.push(o);
            }
        }
    }
    Some(runs)
}

/// `runs` with `run` written in
/// (`SaveRuns` rewrites the day's file from the runs it holds): a run of the
/// same `utc_start` replaced, else added; ordered by start, at most
/// [`MAX_RUNS`] (the oldest dropped).
#[must_use]
pub fn merge(mut runs: Vec<RunRecord>, run: RunRecord) -> Vec<RunRecord> {
    runs.retain(|r| r.utc_start != run.utc_start);
    runs.push(run);
    runs.sort_by_key(|r| r.utc_start);
    let extra = runs.len().saturating_sub(MAX_RUNS);
    runs.drain(..extra);
    runs
}

/// GWToolbox's file of a run started at `utc_start` (Unix seconds):
/// `ObjectiveTimerRuns_YYYY-MM-DD` of its UTC day (`.txt` here).
#[must_use]
pub fn file_name(utc_start: u64) -> String {
    /// Seconds from 1970-01-01 to 2001-01-01 (`auto_tourn::ymd`'s epoch).
    const UNIX_TO_2001: u64 = 978_307_200;
    let since_2001 = u32::try_from(utc_start.saturating_sub(UNIX_TO_2001)).unwrap_or(u32::MAX);
    let (y, m, d) = crate::auto_tourn::ymd(since_2001);
    format!("ObjectiveTimerRuns_{y:04}-{m:02}-{d:02}.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run reads back as written; a bad line is skipped, a
    /// foreign header refused; the day file is GWToolbox's name. **Fails if**
    /// a field is lost through the file.
    #[test]
    fn a_run_record_round_trips() {
        let run = RunRecord {
            utc_start: 1_795_611_900,
            mission: 474,
            duration: Some(1_234_567),
            failed: false,
            objectives: vec![
                ObjectiveRecord {
                    name: "Level 1".into(),
                    status: Status::Completed,
                    start: Some(0),
                    done: Some(60_000),
                    indent: 0,
                },
                ObjectiveRecord {
                    name: "Foundry of Failed Creations".into(),
                    status: Status::Failed,
                    start: Some(5),
                    done: None,
                    indent: 1,
                },
            ],
        };
        let text = encode(std::slice::from_ref(&run));
        assert_eq!(decode(&text), Some(vec![run.clone()]));
        let bad = format!("{text}o 9 - - 0 nope\nrun x\n");
        assert_eq!(decode(&bad), Some(vec![run]));
        assert_eq!(decode("other 1\n"), None);
        assert_eq!(
            file_name(1_795_611_900),
            "ObjectiveTimerRuns_2026-11-25.txt"
        );
    }

    /// A run line that does not parse takes its objectives with it, and a
    /// second header refuses the file (the module's rule); the objectives do
    /// not join the previous run.
    #[test]
    fn a_skipped_run_takes_its_objectives_with_it() {
        let text =
            format!("{HEADER}\nrun 10 1 - 0\no 2 0 - 0 first\nrun 20 1 bad 0\no 2 0 - 0 second\n");
        let runs = decode(&text).expect("a file");
        assert_eq!(runs.len(), 1);
        let names: Vec<&str> = runs[0].objectives.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["first"]);
        assert_eq!(decode(&format!("{text}{HEADER}\n")), None);
    }

    /// A run saved again replaces its line, others keep their
    /// start order. **Fails if** a re-save duplicates the run.
    #[test]
    fn a_saved_run_replaces_its_earlier_copy() {
        let run = |utc_start, duration| RunRecord {
            utc_start,
            mission: 1,
            duration: Some(duration),
            failed: false,
            objectives: Vec::new(),
        };
        let runs = merge(vec![run(20, 1), run(10, 1)], run(20, 9));
        let got: Vec<(u64, Option<u32>)> = runs.iter().map(|r| (r.utc_start, r.duration)).collect();
        assert_eq!(got, [(10, Some(1)), (20, Some(9))]);
    }
}
