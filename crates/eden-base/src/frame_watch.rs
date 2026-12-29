//! The frame thread's stall watchdog: the frame says where it is
//! ([`begin`], [`mark`], [`end`]) and a thread of its own reports when it
//! stops moving — `frame thread stalled N s in the stage after "<mark>"` once
//! a frame has spent [`STALL`] past its last mark, or `no frame for N s` once
//! the loop is [`STALL`] past the repaint the last frame asked for — at
//! [`STALL`], then each time the stall doubles, and `frame thread moving
//! again` when it ends. The next stall names its own stage without a dump.
//!
//! The marks are [`crate::frame_timing::FrameSplit`]'s names plus the
//! shell's own around them; a mark is one short lock, never a wait.
//!
//! The `session-flow` worker has a beat of its own ([`flow_busy`],
//! [`flow_idle`]): `session-flow worker stalled N s in "<mark>"`, the mark
//! naming the work it is in (the command by name, or a pump stage). Its idle
//! wait on the command channel is never a stall.
//!
//! Eden-original.

// A build for another crate's tests starts no watchdog; its reporting is then unused.
#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(dead_code, reason = "no watchdog thread in a test build")
)]

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// How long the frame may stand still before it is reported.
pub const STALL: Duration = Duration::from_secs(5);
/// How often the watchdog looks.
#[cfg(not(any(test, feature = "test-support")))]
const LOOK: Duration = Duration::from_millis(500);
/// The mark [`begin`] sets: the frame has started, no stage has ended.
const FRAME_BEGUN: &str = "frame begin";
/// The frame thread's name in the lines.
const FRAME_THREAD: &str = "frame thread";
/// The flow worker's name in the lines.
const FLOW_THREAD: &str = "session-flow worker";
/// A beat that never stalls: between frames with no repaint asked for, or
/// the flow worker waiting for a command.
const IDLE: Beat = Beat {
    at_ms: 0,
    mark: "idle",
    place: Place::Between { due_ms: None },
};

/// Where the frame thread was last seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Beat {
    /// When, in milliseconds since the watch started.
    at_ms: u64,
    /// The last stage ended ([`mark`]); [`FRAME_BEGUN`] at a frame's start.
    mark: &'static str,
    /// Inside a frame, or between two.
    place: Place,
}

/// Where the frame thread is: inside a frame, or after one with the next
/// due at `due_ms` (`None`: the frame asked for no repaint).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    InFrame,
    Between { due_ms: Option<u64> },
}

/// A stall found by [`stall_of`]: how long, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stall {
    /// Inside a frame, past its last mark.
    InFrame { ms: u64, after: &'static str },
    /// No frame since the repaint the last one asked for.
    NoFrame { ms: u64 },
}

impl Stall {
    const fn ms(self) -> u64 {
        match self {
            Self::InFrame { ms, .. } | Self::NoFrame { ms } => ms,
        }
    }
}

/// The stall `beat` shows at `now_ms`, if it is past [`STALL`].
fn stall_of(beat: Beat, now_ms: u64) -> Option<Stall> {
    let limit = u64::try_from(STALL.as_millis()).unwrap_or(u64::MAX);
    let stall = match beat.place {
        Place::InFrame => Stall::InFrame {
            ms: now_ms.saturating_sub(beat.at_ms),
            after: beat.mark,
        },
        Place::Between {
            due_ms: Some(due_ms),
        } => Stall::NoFrame {
            ms: now_ms.saturating_sub(due_ms),
        },
        Place::Between { due_ms: None } => return None,
    };
    (stall.ms() > limit).then_some(stall)
}

/// What the watchdog has said about the stall under way.
#[derive(Debug)]
struct Reporter {
    /// The watched thread's name in the lines.
    thread: &'static str,
    /// The stall's length at its next line; `None` with no stall reported.
    next_ms: Option<u64>,
}

impl Reporter {
    const fn new(thread: &'static str) -> Self {
        Self {
            thread,
            next_ms: None,
        }
    }

    /// The line to report for `beat` at `now_ms`, if any: the first past
    /// [`STALL`], one each time the stall doubles, one when it ends.
    fn look(&mut self, beat: Beat, now_ms: u64) -> Option<String> {
        let Some(stall) = stall_of(beat, now_ms) else {
            return self.next_ms.take().map(|_| {
                format!(
                    "{} moving again (last seen at \"{}\")",
                    self.thread, beat.mark
                )
            });
        };
        let ms = stall.ms();
        if self.next_ms.is_some_and(|next| ms < next) {
            return None;
        }
        self.next_ms = Some(ms.saturating_mul(2));
        let secs = Duration::from_millis(ms).as_secs();
        Some(match stall {
            // The worker's mark is the work it is in (a command by name, a pump pass).
            Stall::InFrame { after, .. } if self.thread == FLOW_THREAD => {
                format!("{} stalled {secs} s in \"{after}\"", self.thread)
            }
            Stall::InFrame { after, .. } => {
                format!(
                    "{} stalled {secs} s in the stage after \"{after}\"",
                    self.thread
                )
            }
            Stall::NoFrame { .. } => format!(
                "no frame for {secs} s past the repaint asked for, after \"{}\" (the event \
                 loop: a minimized window draws none)",
                beat.mark
            ),
        })
    }
}

/// The watch: its clock and the frame thread's and flow worker's last beats.
struct Watch {
    epoch: Instant,
    beat: Mutex<Beat>,
    flow: Mutex<Beat>,
}

static WATCH: OnceLock<Watch> = OnceLock::new();

impl Watch {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn set(&self, f: impl FnOnce(&mut Beat, u64)) {
        let now = self.now_ms();
        f(
            &mut self.beat.lock().unwrap_or_else(PoisonError::into_inner),
            now,
        );
    }

    fn set_flow(&self, beat: Beat) {
        *self.flow.lock().unwrap_or_else(PoisonError::into_inner) = beat;
    }
}

/// The watch; the first call starts the watchdog (not in tests).
fn watch() -> &'static Watch {
    WATCH.get_or_init(|| {
        let watch = Watch {
            epoch: Instant::now(),
            beat: Mutex::new(IDLE),
            flow: Mutex::new(IDLE),
        };
        #[cfg(not(any(test, feature = "test-support")))]
        spawn_watchdog();
        watch
    })
}

/// The flow worker started `mark` (a command, a pump pass).
pub fn flow_busy(mark: &'static str) {
    let watch = watch();
    watch.set_flow(Beat {
        at_ms: watch.now_ms(),
        mark,
        place: Place::InFrame,
    });
}

/// The flow worker is back on its command channel.
pub fn flow_idle() {
    if let Some(watch) = WATCH.get() {
        watch.set_flow(IDLE);
    }
}

/// A frame starts: the first call starts the watchdog (not in tests).
pub fn begin() {
    watch().set(|beat, now| {
        *beat = Beat {
            at_ms: now,
            mark: FRAME_BEGUN,
            place: Place::InFrame,
        };
    });
}

/// The stage `name` ended now (no-op before the first [`begin`]).
pub fn mark(name: &'static str) {
    if let Some(watch) = WATCH.get() {
        watch.set(|beat, now| {
            beat.at_ms = now;
            beat.mark = name;
        });
    }
}

/// The frame ended, asking for the next within `repaint_after`
/// (`Duration::MAX`: none asked for).
pub fn end(repaint_after: Duration) {
    if let Some(watch) = WATCH.get() {
        watch.set(|beat, now| {
            let due = u64::try_from(repaint_after.as_millis())
                .ok()
                .filter(|_| repaint_after != Duration::MAX)
                .map(|ms| now.saturating_add(ms));
            beat.at_ms = now;
            beat.place = Place::Between { due_ms: due };
        });
    }
}

/// The watchdog thread: one look every [`LOOK`], its lines through
/// `crate::report`.
#[cfg(not(any(test, feature = "test-support")))]
fn spawn_watchdog() {
    let spawned = std::thread::Builder::new()
        .name("frame-watchdog".to_owned())
        .spawn(|| {
            // `begin` publishes the watch after this spawn returns.
            let watch = loop {
                if let Some(watch) = WATCH.get() {
                    break watch;
                }
                std::thread::sleep(LOOK);
            };
            let mut frame = Reporter::new(FRAME_THREAD);
            let mut flow = Reporter::new(FLOW_THREAD);
            loop {
                std::thread::sleep(LOOK);
                let now = watch.now_ms();
                let beat = *watch.beat.lock().unwrap_or_else(PoisonError::into_inner);
                let flow_beat = *watch.flow.lock().unwrap_or_else(PoisonError::into_inner);
                for line in [frame.look(beat, now), flow.look(flow_beat, now)]
                    .into_iter()
                    .flatten()
                {
                    crate::report(&format_args!("{line}"));
                }
            }
        });
    if let Err(error) = spawned {
        crate::report(&format_args!("frame watchdog: no thread ({error})"));
    }
}

#[cfg(test)]
mod tests {
    use super::{Beat, FLOW_THREAD, FRAME_BEGUN, FRAME_THREAD, IDLE, Place, Reporter};

    const STALL_MS: u64 = 5_000;

    fn in_frame(at_ms: u64, mark: &'static str) -> Beat {
        Beat {
            at_ms,
            mark,
            place: Place::InFrame,
        }
    }

    /// A frame past its last mark by more than the stall is reported with
    /// that mark, then at each doubling, then once when it moves again.
    #[test]
    fn a_frame_stuck_past_a_mark_names_it_then_doubles_then_clears() {
        let mut r = Reporter::new(FRAME_THREAD);
        let beat = in_frame(1_000, "scene (props, agents)");
        assert_eq!(
            r.look(beat, 1_000 + STALL_MS),
            None,
            "at the limit: not yet"
        );
        assert_eq!(
            r.look(beat, 1_000 + STALL_MS + 1_000).as_deref(),
            Some("frame thread stalled 6 s in the stage after \"scene (props, agents)\"")
        );
        assert_eq!(r.look(beat, 1_000 + 11_000), None, "before the doubling");
        assert_eq!(
            r.look(beat, 1_000 + 12_000).as_deref(),
            Some("frame thread stalled 12 s in the stage after \"scene (props, agents)\"")
        );
        let moved = in_frame(13_500, "render");
        assert_eq!(
            r.look(moved, 13_600).as_deref(),
            Some("frame thread moving again (last seen at \"render\")")
        );
        assert_eq!(r.look(moved, 13_700), None, "said once");
    }

    /// Frames that keep coming are never reported, however long the run.
    #[test]
    fn a_moving_frame_is_never_reported() {
        let mut r = Reporter::new(FRAME_THREAD);
        for frame in 0..1_000u64 {
            let at = frame * 50;
            assert_eq!(r.look(in_frame(at, FRAME_BEGUN), at + 40), None);
        }
    }

    /// Between frames: reported only past the repaint the last frame asked
    /// for; a frame that asked for none (an idle login screen) never is.
    #[test]
    fn between_frames_only_a_missed_repaint_counts() {
        let mut r = Reporter::new(FRAME_THREAD);
        let asked = Beat {
            at_ms: 0,
            mark: "world ui follow",
            place: Place::Between { due_ms: Some(50) },
        };
        assert_eq!(r.look(asked, 50 + STALL_MS), None);
        assert!(
            r.look(asked, 50 + STALL_MS + 500)
                .is_some_and(|line| line.starts_with("no frame for 5 s"))
        );
        let idle = Beat {
            place: Place::Between { due_ms: None },
            ..asked
        };
        let mut r = Reporter::new(FRAME_THREAD);
        assert_eq!(r.look(idle, 3_600_000), None);
    }

    /// The flow worker: named in its lines; idle on its channel never counts.
    #[test]
    fn the_flow_worker_is_named_and_its_idle_wait_never_counts() {
        let mut r = Reporter::new(FLOW_THREAD);
        assert_eq!(r.look(IDLE, 3_600_000), None);
        // The command it is in, by name.
        let busy = Beat {
            at_ms: 0,
            mark: "flow: SignIn (the portal sign-in, then the account link)",
            place: Place::InFrame,
        };
        assert_eq!(
            r.look(busy, 6_000).as_deref(),
            Some(
                "session-flow worker stalled 6 s in \"flow: SignIn (the portal sign-in, then \
                 the account link)\""
            )
        );
    }
}
