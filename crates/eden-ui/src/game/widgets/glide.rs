//! A finger's scrolling, for whatever scrolls ([`Control::swipe`]): the
//! content follows it by whole steps, a unit or a row, and glides on after
//! the lift, slower by [`FRICTION`], until it stands or an end is reached.
//!
//! **OURS**: what a move leaves of a step is kept for the next one.
//!
//! [`Control::swipe`]: crate::game::Control::swipe

use super::scroll_bar::{round, to_f32};
use crate::game::Unit;
use crate::game::tree::input::{Swipe, Swipes};

/// How fast a glide slows down, units per second per second.
pub const FRICTION: f32 = 1000.0;

/// Whether the content stands at its start and at its end.
pub type Ends = [bool; 2];

/// The state of one control's finger scrolling.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glide {
    /// Units per second, + = towards the end; 0: none.
    speed: f32,
    /// What whole steps left over.
    rest: Unit,
}

impl Glide {
    /// Whether it glides after a lift: the control asks for its next tick.
    pub fn runs(&self) -> bool {
        self.speed != 0.0
    }

    /// Something else moves the content.
    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// The finger did `ev`. `step` is one step's size; `go` moves the content
    /// that many steps on and says where it stands. Returns whether a glide
    /// was running.
    pub fn swipe(&mut self, ev: Swipe, step: Unit, go: impl FnOnce(i32) -> Ends) -> bool {
        let ran = self.runs();
        match ev {
            Swipe::Touch => {
                self.stop();
                go(0);
            }
            Swipe::Move(by) => {
                self.by(-by, step, go);
            }
            Swipe::Lift(speed) => self.speed = if speed.is_finite() { -speed } else { 0.0 },
        }
        ran
    }

    /// `dt` seconds of the glide.
    pub fn advance(&mut self, dt: f32, step: Unit, go: impl FnOnce(i32) -> Ends) {
        if !self.runs() || dt <= 0.0 {
            return;
        }
        let left = (self.speed.abs() - FRICTION * dt).max(0.0);
        self.speed = left.copysign(self.speed);
        if left <= 0.0 || self.by(self.speed * dt, step, go) {
            self.speed = 0.0;
        }
    }

    /// Scrolls by `by` units; whether the end that way is reached.
    fn by(&mut self, by: Unit, step: Unit, go: impl FnOnce(i32) -> Ends) -> bool {
        if step <= 0.0 {
            return true;
        }
        self.rest += by;
        let steps = round(self.rest / step);
        self.rest -= to_f32(steps) * step;
        let [start, end] = go(steps);
        let there = if by > 0.0 { end } else { start };
        if there {
            self.rest = 0.0;
        }
        there
    }
}

/// [`Glide`]'s `go` for a list that shows its rows from `*first` on, `last`
/// the greatest such row.
pub fn go_rows(first: &mut usize, last: usize, steps: i32) -> Ends {
    let by = usize::try_from(steps.unsigned_abs()).unwrap_or(usize::MAX);
    let to = if steps < 0 {
        first.saturating_sub(by)
    } else {
        first.saturating_add(by)
    };
    *first = to.min(last);
    [*first == 0, *first >= last]
}

/// The rows one notch of the wheel moves a [`RowScroll`].
const WHEEL_ROWS: i32 = 3;

/// The scrolling of a list drawn from its first shown row on, by the wheel
/// and by a finger. `last` is the greatest first row, with a full last page;
/// `generation`, the owner's text generation, moves with the rows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RowScroll {
    /// The first row shown.
    pub first: usize,
    glide: Glide,
}

impl RowScroll {
    fn go(first: &mut usize, last: usize, generation: &mut u32, rows: i32) -> Ends {
        let was = *first;
        let ends = go_rows(first, last, rows);
        if *first != was {
            *generation = generation.wrapping_add(1);
        }
        ends
    }

    /// The wheel turned by `delta` (+ = away from the user, up).
    pub fn wheel(&mut self, delta: f32, last: usize, generation: &mut u32) {
        self.glide.stop();
        let rows = if delta < 0.0 { WHEEL_ROWS } else { -WHEEL_ROWS };
        Self::go(&mut self.first, last, generation, rows);
    }

    /// [`Control::swipes`](crate::game::Control::swipes).
    pub fn swipes(last: usize) -> Swipes {
        if last == 0 { Swipes::No } else { Swipes::Down }
    }

    /// [`Control::swipe`](crate::game::Control::swipe) over rows `row_h` high.
    pub fn swipe(&mut self, ev: Swipe, row_h: Unit, last: usize, generation: &mut u32) -> bool {
        self.glide.swipe(ev, row_h, |n| {
            Self::go(&mut self.first, last, generation, n)
        })
    }

    /// [`Control::advance`](crate::game::Control::advance).
    pub fn advance(&mut self, dt: f32, row_h: Unit, last: usize, generation: &mut u32) {
        self.glide.advance(dt, row_h, |n| {
            Self::go(&mut self.first, last, generation, n)
        });
    }

    /// [`Control::next_tick`](crate::game::Control::next_tick).
    pub fn next_tick(&self) -> Option<f32> {
        self.glide.runs().then_some(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows follow a finger by whole rows, the rest kept, and stop at both
    /// ends, where the way back starts at once. Fails when the rest is dropped
    /// (slow moves never make a row).
    #[test]
    fn rows_follow_a_finger() {
        let mut g = Glide::default();
        let mut first = 0;
        let mut go = |g: &mut Glide, by| {
            g.swipe(Swipe::Move(by), 20.0, |n| go_rows(&mut first, 5, n));
            first
        };
        for _ in 0..8 {
            go(&mut g, -5.0);
        }
        assert_eq!(go(&mut g, 0.0), 2);
        assert_eq!(go(&mut g, -500.0), 5);
        assert_eq!(go(&mut g, 20.0), 4);
        assert_eq!(go(&mut g, 500.0), 0);
        assert_eq!(go(&mut g, -20.0), 1);
    }

    /// A lift glides on until it stands or meets the end; a touch stops it.
    #[test]
    fn a_glide_ends() {
        let run = |last| {
            let mut g = Glide::default();
            let mut first = 0;
            g.swipe(Swipe::Lift(-500.0), 20.0, |_| [true, false]);
            let mut ticks = 0;
            while g.runs() {
                g.advance(0.02, 20.0, |n| go_rows(&mut first, last, n));
                ticks += 1;
                assert!(ticks < 100);
            }
            (first, ticks)
        };
        // 500 units a second, slower by 1000: half a second, 120 units.
        assert_eq!(run(1000), (6, 25));
        let (first, ticks) = run(3);
        assert_eq!(first, 3);
        assert!(ticks < 15, "{ticks}");

        let mut g = Glide::default();
        g.swipe(Swipe::Lift(500.0), 1.0, |_| [false; 2]);
        assert!(g.swipe(Swipe::Touch, 1.0, |_| [false; 2]));
        assert!(!g.runs());
    }
}
