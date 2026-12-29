//! The marker tests: `5108`, `5112`, `5115`, the orderly exit, and
//! the recycled pid. Every file is under a temp folder.

use super::{HEADER, Held, MARKER_FILE, MarkerText, Previous, Step, decode, previous};
use crate::setup::test_dir::TempDir;

fn text(step: Step) -> MarkerText {
    MarkerText {
        pid: 4242,
        started: 1_762_250_000,
        step,
    }
}

/// A marker left behind with no holder is `5108`; one whose step was the
/// GPU probe or device creation is `5112`.
///
/// Fixture: the file written plainly (as a dead process's handle leaves
/// it), one per step.
/// Fails when `Previous::code` ignores the step (always 5108).
#[test]
fn a_left_marker_is_5108_and_a_graphics_step_5112() {
    let dir = TempDir::new("marker-left");
    let path = dir.path().join(MARKER_FILE);
    for (step, code) in [
        (Step::Start, 5108),
        (Step::GpuProbe, 5112),
        (Step::Device, 5112),
    ] {
        std::fs::write(&path, text(step).encode()).expect("write");
        let found = previous(&path).expect("read");
        assert!(matches!(found, Previous::Ended(_)), "{found:?}");
        assert_eq!(found.code(), Some(code), "{step:?}");
    }
}

/// A marker left at the away step is no crash: the system ended a
/// background app (Android), so the next start is clean; held, it is still
/// a live Eden.
///
/// Fails when `previous` ignores the away step.
#[test]
fn a_marker_left_while_away_is_clean() {
    let dir = TempDir::new("marker-away");
    let path = dir.path().join(MARKER_FILE);
    std::fs::write(&path, text(Step::Away).encode()).expect("write");
    assert_eq!(previous(&path).expect("read"), Previous::Clean);
    let held = Held::acquire(&path, text(Step::Away)).expect("acquire");
    assert!(matches!(previous(&path).expect("read"), Previous::Live(_)));
    held.release().expect("release");
}

/// A marker held by a live process is `5115`, not a crash; once released,
/// nothing is left and the next start is clean.
///
/// Fixture: the hold taken in this process (a second handle conflicts with
/// it on both platforms, as another process's would).
/// Fails when `previous` skips the hold probe (any marker is `Ended`), or when
/// `release` keeps the file.
#[test]
fn a_held_marker_is_live_and_an_orderly_exit_removes_it() {
    let dir = TempDir::new("marker-held");
    let path = dir.path().join("logs").join(MARKER_FILE);
    let held = Held::acquire(&path, text(Step::Start)).expect("acquire");
    let found = previous(&path).expect("read");
    assert!(matches!(found, Previous::Live(_)), "{found:?}");
    assert_eq!(found.code(), Some(5115));
    assert!(
        Held::acquire(&path, text(Step::Start)).is_err(),
        "a second holder is refused"
    );
    held.release().expect("release");
    assert!(!path.exists(), "an orderly exit removes the marker");
    assert_eq!(previous(&path).expect("read"), Previous::Clean);
}

/// Pids are recycled: a marker naming a pid that is running right now (this
/// test's own) but held by nobody is a crash, not a live Eden.
///
/// Fixture: the marker's pid is `std::process::id`, so a pid-based
/// liveness check would call it live.
/// Fails when liveness is decided from the pid alone (`found.pid ==
/// Some(std::process::id)` → `Live`).
#[test]
fn a_recycled_pid_is_not_live() {
    let dir = TempDir::new("marker-pid");
    let path = dir.path().join(MARKER_FILE);
    let mine = MarkerText {
        pid: std::process::id(),
        ..text(Step::Start)
    };
    std::fs::write(&path, mine.encode()).expect("write");
    let found = previous(&path).expect("read");
    assert!(matches!(found, Previous::Ended(_)), "{found:?}");
    assert_eq!(found.code(), Some(5108));
}

/// The step is rewritten in place while held, and the text round-trips;
/// a damaged file is still a marker, with no step (`5108`).
///
/// Fails when `set_step` does not truncate (`set_len` removed): a shorter text
/// leaves the old tail and the decode differs.
#[test]
fn the_step_is_rewritten_and_a_damaged_marker_is_still_one() {
    let dir = TempDir::new("marker-step");
    let path = dir.path().join(MARKER_FILE);
    let mut held = Held::acquire(&path, text(Step::GpuProbe)).expect("acquire");
    held.set_step(Step::Start).expect("step");
    let read = std::fs::read_to_string(&path).expect("read");
    assert_eq!(read, text(Step::Start).encode());
    let found = decode(&read);
    assert_eq!(found.pid, Some(4242));
    assert_eq!(found.started, Some(1_762_250_000));
    assert_eq!(found.step, Some(Step::Start));
    held.release().expect("release");

    std::fs::write(&path, "\u{0}garbage").expect("write");
    let found = previous(&path).expect("read");
    assert_eq!(found, Previous::Ended(super::Found::default()));
    assert_eq!(found.code(), Some(5108));
    assert!(decode(&format!("{HEADER}\nstep warp\n")).step.is_none());
}
