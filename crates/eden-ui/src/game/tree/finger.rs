//! A finger on a scrolling view: the tree holds its press back until it is
//! known what the finger does.
//!
//! - It moves [`Tree::set_touch_slop`]'s distance, mostly along the axis of a
//!   view that has something to scroll there: a swipe. That view follows it
//!   and glides on after the lift; the press is never sent.
//! - It moves that far another way, or rests for [`FINGER_REST`]: the control
//!   gets the press where the finger came down, and everything after it (a
//!   slider's thumb, a row's drag, a button's repeat).
//! - It lifts before either: a tap, the press and its release.
//!
//! The distance, the direction judged once, the glide's speed and its
//! friction are the client's. **OURS**: the held press (the client sends it at
//! once and takes it back when a swipe begins, by which time a slider has
//! moved), the rest, the direction taken from the whole way rather than the
//! last step, the search past a view with nothing to scroll that way, and a
//! touch that stops a glide pressing nothing.

use std::collections::VecDeque;

use super::{
    FrameId, ROOT, Tree, Unit,
    input::{Notify, Swipe, Swipes},
};

/// How long a finger rests on a scrolling view before what lies under it gets
/// the press, seconds.
pub const FINGER_REST: f32 = 0.3;
/// The share of the way that must lie along a view's axis for a swipe.
const ALONG: f32 = 0.7;
/// The time between two samples of the finger's speed, seconds.
const SAMPLE: f32 = 0.006_25;
/// The samples a lift reads.
const SAMPLES: usize = 16;
/// The most of one tick the sampling catches up on, seconds.
const SAMPLE_CATCH_UP: f32 = 0.1;
/// A newer sample's share of the speed.
const NEWER: f32 = 0.2;

/// The finger whose press is held back, or that scrolls.
#[derive(Debug)]
pub(super) struct Finger {
    /// What it came down on.
    hit: FrameId,
    /// Where it came down, and where it is.
    start: [Unit; 2],
    at: [Unit; 2],
    /// Its press is the second of a double click.
    double: bool,
    /// It stopped a glide: it presses nothing.
    caught: bool,
    /// Seconds it has been down; `None` before the first tick, whose time is
    /// mostly from before the touch (a sleeping screen).
    down: Option<f32>,
    speed: Speed,
    /// The view that follows it, and whether that one scrolls sideways.
    swipe: Option<(FrameId, bool)>,
}

impl Finger {
    /// The frame it depends on.
    pub(super) fn frame(&self) -> FrameId {
        self.swipe.map_or(self.hit, |(view, _)| view)
    }
}

/// The finger's speed, sampled at a fixed rate.
#[derive(Debug, Default)]
struct Speed {
    samples: VecDeque<[f32; 2]>,
    last: Option<[Unit; 2]>,
    wait: f32,
}

impl Speed {
    fn tick(&mut self, dt: f32, at: [Unit; 2]) {
        self.wait -= dt.min(SAMPLE_CATCH_UP);
        while self.wait <= 0.0 {
            self.wait += SAMPLE;
            let last = self.last.replace(at).unwrap_or(at);
            self.samples
                .push_back([(at[0] - last[0]) / SAMPLE, (at[1] - last[1]) / SAMPLE]);
            if self.samples.len() > SAMPLES {
                self.samples.pop_front();
            }
        }
    }

    /// Units per second, the newer samples counting more.
    fn value(&self) -> [f32; 2] {
        let mix = |old: f32, new: f32| old * (1.0 - NEWER) + new * NEWER;
        self.samples
            .iter()
            .copied()
            .reduce(|v, s| [mix(v[0], s[0]), mix(v[1], s[1])])
            .unwrap_or_default()
    }
}

/// `v` along a view's axis.
const fn along(v: [f32; 2], across: bool) -> f32 {
    if across { v[0] } else { v[1] }
}

impl Tree {
    /// A press is a finger's, and it is judged once it has moved this many
    /// device pixels; `None` (the default): a mouse's, sent at once.
    pub fn set_touch_slop(&mut self, px: Option<f32>) {
        self.touch_slop = px;
    }

    /// Whether a finger scrolls a view now: no other finger starts anything.
    pub fn swiping(&self) -> bool {
        self.finger.as_ref().is_some_and(|f| f.swipe.is_some())
    }

    /// Whether the press at `p` on `hit` is held back: a finger's, in a view
    /// with something to scroll and not on its bar. The views' glides stop.
    pub(super) fn finger_press(&mut self, hit: FrameId, p: [Unit; 2], double: bool) -> bool {
        if self.touch_slop.is_none() {
            return false;
        }
        let (mut scrolls, mut caught) = (false, false);
        let mut at = Some(hit);
        while let Some(id) = at.filter(|f| *f != ROOT) {
            match self.call(id, |c, v| c.swipes(v, p)) {
                Some(Swipes::Bar) if !scrolls => return false,
                Some(Swipes::Down | Swipes::Across) => {
                    scrolls = true;
                    caught |= self.call(id, |c, v| c.swipe(v, Swipe::Touch)) == Some(true);
                }
                _ => {}
            }
            at = self.parent(id);
        }
        if caught {
            // Nor is it half of a double click.
            self.last_press = None;
        }
        if scrolls {
            self.finger = Some(Finger {
                hit,
                start: p,
                at: p,
                double,
                caught,
                down: None,
                speed: Speed::default(),
                swipe: None,
            });
        }
        scrolls
    }

    /// The nearest view at or above `hit` that scrolls along the way `d`.
    fn swiped_view(
        &mut self,
        hit: FrameId,
        start: [Unit; 2],
        d: [Unit; 2],
    ) -> Option<(FrameId, bool)> {
        let far = d[0].hypot(d[1]);
        for across in [false, true] {
            if along(d, across).abs() <= ALONG * far {
                continue;
            }
            let wanted = if across { Swipes::Across } else { Swipes::Down };
            let mut at = Some(hit);
            while let Some(id) = at.filter(|f| *f != ROOT) {
                if self.call(id, |c, v| c.swipes(v, start)) == Some(wanted) {
                    return Some((id, across));
                }
                at = self.parent(id);
            }
        }
        None
    }

    /// The held or swiping finger moved to `p`.
    pub(super) fn finger_move(&mut self, p: [Unit; 2], out: &mut Vec<Notify>) {
        let Some(mut f) = self.finger.take() else {
            return;
        };
        if f.swipe.is_none() {
            let d = [p[0] - f.start[0], p[1] - f.start[1]];
            let far = d[0].hypot(d[1]) * self.scale.px_per_unit;
            if far < self.touch_slop.unwrap_or(0.0) || far <= 0.0 {
                f.at = p;
                self.finger = Some(f);
                return;
            }
            f.swipe = self.swiped_view(f.hit, f.start, d);
            if f.swipe.is_none() {
                self.finger_sends(&f, p, out);
                return;
            }
            // No half of a double click, and nothing lights while it runs.
            self.last_press = None;
            self.set_hover(None, out);
        }
        if let Some((view, across)) = f.swipe {
            let by = along(p, across) - along(f.at, across);
            f.at = p;
            self.finger = Some(f);
            self.call(view, |c, v| c.swipe(v, Swipe::Move(by)));
        }
    }

    /// What `f` lies on gets its press, where it came down, and the move to `p`.
    fn finger_sends(&mut self, f: &Finger, p: [Unit; 2], out: &mut Vec<Notify>) {
        if f.caught {
            return;
        }
        self.press_on(f.hit, super::Element::Client, f.start, f.double, out);
        self.on_move(p, out);
    }

    /// The finger lifted at `p`. Whether that is all: a swipe's end. `false`:
    /// a tap, whose press is sent now and whose release follows.
    pub(super) fn finger_lift(&mut self, p: [Unit; 2], out: &mut Vec<Notify>) -> bool {
        let Some(f) = self.finger.take() else {
            return false;
        };
        let Some((view, across)) = f.swipe else {
            self.finger_sends(&f, p, out);
            return f.caught;
        };
        let speed = along(f.speed.value(), across);
        self.call(view, |c, v| c.swipe(v, Swipe::Lift(speed)));
        true
    }

    /// The finger's clock: its speed, and the press a resting one is owed.
    pub(super) fn finger_tick(&mut self, dt: f32, out: &mut Vec<Notify>) {
        let Some(mut f) = self.finger.take() else {
            return;
        };
        let down = f.down.map_or(0.0, |down| down + dt);
        if f.down.replace(down).is_some() {
            f.speed.tick(dt, f.at);
        }
        if f.swipe.is_none() && !f.caught && down >= FINGER_REST {
            let at = f.at;
            self.finger_sends(&f, at, out);
        } else {
            self.finger = Some(f);
        }
    }
}
