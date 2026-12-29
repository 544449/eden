//! Android: one finger on the open world, until it is a tap, a held left
//! button or the camera's drag. The decision, apart from winit's loop, so it
//! is tested on every platform; `SurfaceApp::touch_camera` carries out each
//! [`Step`].
//!
//! - Lifted before it moved past [`TOUCH_SLOP_DP`]: a tap, the press and the
//!   lift replayed to egui (its left button).
//! - Within the slop for [`TOUCH_HOLD`]: the left button held, as a mouse's
//!   click-and-hold (the press replayed to egui; the finger is egui's after).
//! - Moved past [`TOUCH_SLOP_DP`] first: the right-button look.
//! - A second finger before either: a pinch; the first finger is egui's.
//!
//! Eden-original; no reference-project provenance.

use std::time::{Duration, Instant};
use winit::dpi::PhysicalPosition;
use winit::event::{Touch, TouchPhase};
use winit::event_loop::ControlFlow;

/// How far a finger moves before it is a drag, not a tap or a hold: 8 dp
/// (the system's own touch slop), times the window's scale factor in pixels.
pub(crate) const TOUCH_SLOP_DP: f64 = 8.0;

/// How long a still finger waits before it is the held left button.
pub(crate) const TOUCH_HOLD: Duration = Duration::from_millis(250);

/// What one touch event does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    /// Not the held finger's: the event goes on as before.
    Pass,
    /// Taken, nothing to send.
    Taken,
    /// These touches go to egui, in order; the event is taken.
    Replay(Touch, Option<Touch>),
    /// This touch goes to egui first; then the event goes on as before.
    ReplayThenPass(Touch),
    /// The pointer goes to the finger's start (the look's anchor).
    Anchor(PhysicalPosition<f64>),
    /// The right button goes down.
    LookPress,
    /// The look moves by this many pixels.
    LookMove((f64, f64)),
    /// The right button comes up.
    LookRelease,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Down, not yet moved past [`TOUCH_SLOP`]: a tap if it lifts now.
    Pending,
    /// The pointer was put at the start; the right press follows next move.
    Arming,
    /// The right button is down: moves are the look's motion.
    Looking,
}

#[derive(Clone, Copy, Debug)]
struct Look {
    start: Touch,
    began: Instant,
    last: PhysicalPosition<f64>,
    stage: Stage,
    /// [`TOUCH_SLOP_DP`] in this window's pixels.
    slop: f64,
}

/// The finger the open world holds, if any.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TouchLook {
    look: Option<Look>,
}

impl TouchLook {
    /// Whether a finger is held here.
    pub(crate) const fn holds(&self) -> bool {
        self.look.is_some()
    }

    /// A finger came down on the open world at `now`, in a window of
    /// `scale_factor` pixels per dp.
    pub(crate) fn claim(&mut self, start: Touch, now: Instant, scale_factor: f64) {
        self.look = Some(Look {
            start,
            began: now,
            last: start.location,
            stage: Stage::Pending,
            slop: TOUCH_SLOP_DP * scale_factor,
        });
    }

    /// When a still finger becomes the held left button.
    pub(crate) fn due(&self) -> Option<Instant> {
        let look = self.look.filter(|look| look.stage == Stage::Pending)?;
        look.began.checked_add(TOUCH_HOLD)
    }

    /// The press a still finger owes egui by `now` (it is egui's from now).
    pub(crate) fn poll(&mut self, now: Instant) -> Option<Touch> {
        let due = self.due()?;
        if now < due {
            return None;
        }
        self.look.take().map(|look| look.start)
    }

    /// One touch event at `now`.
    pub(crate) fn feed(&mut self, touch: Touch, now: Instant) -> Step {
        let Some(mut look) = self.look else {
            return Step::Pass;
        };
        // Held past the hold and not yet lifted: the press first, then this
        // event as egui's (a lift after it is a click-and-hold's release).
        if look.start.id == touch.id
            && touch.phase == TouchPhase::Moved
            && let Some(start) = self.poll(now)
        {
            return Step::ReplayThenPass(start);
        }
        if look.start.id != touch.id {
            // A second finger before the drag began: a pinch. The held finger
            // goes to egui after all; this one follows it there.
            if touch.phase == TouchPhase::Started && look.stage == Stage::Pending {
                self.look = None;
                return Step::ReplayThenPass(look.start);
            }
            return Step::Pass;
        }
        let pos = touch.location;
        let step = match touch.phase {
            TouchPhase::Started => Step::Taken,
            TouchPhase::Moved => match look.stage {
                Stage::Pending => {
                    let from = look.start.location;
                    if (pos.x - from.x).hypot(pos.y - from.y) > look.slop {
                        look.stage = Stage::Arming;
                        Step::Anchor(from)
                    } else {
                        Step::Taken
                    }
                }
                Stage::Arming => {
                    look.stage = Stage::Looking;
                    look.last = pos;
                    Step::LookPress
                }
                Stage::Looking => {
                    let delta = (pos.x - look.last.x, pos.y - look.last.y);
                    look.last = pos;
                    Step::LookMove(delta)
                }
            },
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.look = None;
                return match look.stage {
                    // A tap: the touch egui would have had, now.
                    Stage::Pending => Step::Replay(look.start, Some(touch)),
                    Stage::Arming => Step::Taken,
                    Stage::Looking => Step::LookRelease,
                };
            }
        };
        self.look = Some(look);
        step
    }
}

/// The loop's wait with a held finger's [`TouchLook::due`] in it: the sooner
/// of the two. `Poll` stays.
pub(crate) fn sooner(flow: ControlFlow, due: Option<Instant>) -> ControlFlow {
    let Some(due) = due else {
        return flow;
    };
    match flow {
        ControlFlow::Poll => ControlFlow::Poll,
        ControlFlow::Wait => ControlFlow::WaitUntil(due),
        ControlFlow::WaitUntil(at) => ControlFlow::WaitUntil(at.min(due)),
    }
}

#[cfg(test)]
mod tests;
