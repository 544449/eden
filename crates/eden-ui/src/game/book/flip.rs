//! A page book's turn: the sheet's fold sweeping across the spread on a
//! critically damped spring, one page at a time, with its sound.
//!
//! | here | the client |
//! |---|---|
//! | [`Flip::advance`] | the flip's advance: `w = 2 / T`, `d = x - target`, `k = dt (v + w d)`, `e = 1 / (1 + wdt + (wdt)² / 2 + (wdt)³ / 6)`, `v = (v - w k) e`, `x = target + (d + k) e`; settled inside one unit. [`SPRING_T`] `0.1` s |
//! | [`Flip::turn`] | the flip to a page: more than three pages away it starts three short of the page; on runs the fold from the right edge (`512`) to the left (`0`), back the other way; a turn of one or two pages plays [`SOUND_TURN`] at its start and at every page after, three pages [`SOUND_RIFFLE`] once |
//! | [`Flip::fold`] | the sheet's set flip `{pos, moving, side}` in the `512 × 450` spread: on turns the right sheet (`x0 = pos`, `a = (512 − pos) / 2`), back the left (`x0 = 0`, `a = pos / 2`); the fold at `x0 + a`; the turning sheet carries the spread turned to, the other the spread turned from; its left-page face at `x0` (`a` across, from its page's left), its right-page face at the fold (`a` across, its page's last `a`); both hidden while `a ≤ 8` ([`FACE_MIN`]) |
//! | [`Shadows`] | while it moves: two strips `min(a, 128)` across ([`SHADOW_W`]) meeting at the fold, the lift art ([`SHADOW_LIFT_ART`]) and the reveal art ([`SHADOW_REVEAL_ART`]) each over its whole rect, mirrored for the right sheet; opacity [`shadow_opacity`] |
//!
//! **Not built**: the drag of a corner (Eden turns on a click) with its
//! spring back ([`SOUND_SLOW`]).

use super::super::{UiSound, Unit};
use super::SPREAD;

/// The spring's time (seconds).
pub const SPRING_T: f32 = 0.1;
/// A turn of one or two pages, at each page.
pub const SOUND_TURN: UiSound = UiSound { file_id: 332_789 };
/// A turn of three pages or more, once.
pub const SOUND_RIFFLE: UiSound = UiSound { file_id: 332_791 };
/// A corner let go slowly or sprung back (not built).
pub const SOUND_SLOW: UiSound = UiSound { file_id: 332_785 };
/// The most pages a turn shows.
pub const MOST_STEPS: u32 = 3;

/// One turn in flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flip {
    /// The fold, `0 ..= 512` across the spread.
    x: f32,
    target: f32,
    v: f32,
    forward: bool,
    /// Pages still to turn after this one.
    steps: u32,
    /// Each page plays [`SOUND_TURN`].
    each: bool,
    /// Held still mid-turn ([`Flip::hold`]).
    held: bool,
}

impl Flip {
    /// The turn from page `from` to `to` and its first sound; `None` for
    /// none.
    #[must_use]
    pub fn turn(from: u32, to: u32) -> Option<(Self, UiSound)> {
        let steps = from.abs_diff(to).min(MOST_STEPS);
        if steps == 0 {
            return None;
        }
        let forward = to > from;
        let each = steps < MOST_STEPS;
        let (x, target) = Self::edges(forward);
        let flip = Self {
            x,
            target,
            v: 0.0,
            forward,
            steps: steps.saturating_sub(1),
            each,
            held: false,
        };
        Some((flip, if each { SOUND_TURN } else { SOUND_RIFFLE }))
    }

    /// The fold's start and end: on from the right edge to the left.
    fn edges(forward: bool) -> (f32, f32) {
        let w = SPREAD[0];
        if forward { (w, 0.0) } else { (0.0, w) }
    }

    /// The spring by `dt` seconds; at the end of a page the next starts
    /// (its sound when each page plays one).
    pub fn advance(&mut self, dt: f32) -> Option<UiSound> {
        if self.held {
            return None;
        }
        if !self.settled() {
            // The doc table's `w`, `d`, `k`, `wdt` and `e`.
            let omega = 2.0 / SPRING_T;
            let offset = self.x - self.target;
            let kick = dt * (self.v + omega * offset);
            let wdt = dt * omega;
            let decay = 1.0 / (wdt * (wdt * (wdt * (1.0 / 6.0) + 0.5) + 1.0) + 1.0);
            self.v = (self.v - omega * kick) * decay;
            self.x = self.target + (offset + kick) * decay;
            if (self.x - self.target).abs() < 1.0 {
                self.x = self.target;
            }
            return None;
        }
        if self.steps == 0 {
            return None;
        }
        self.steps = self.steps.saturating_sub(1);
        (self.x, self.target) = Self::edges(self.forward);
        self.v = 0.0;
        self.each.then_some(SOUND_TURN)
    }

    /// The fold is at its target (snapped there inside one unit).
    #[allow(clippy::float_cmp, reason = "the fold is set to its target exactly")]
    fn settled(&self) -> bool {
        self.x == self.target
    }

    /// The turn is over.
    #[must_use]
    pub fn done(&self) -> bool {
        !self.held && self.settled() && self.steps == 0
    }

    /// The turn held still with its fold at `x` (a still picture of it).
    pub fn hold(&mut self, x: f32) {
        self.x = x.clamp(0.0, SPREAD[0]);
        self.held = true;
    }

    /// The fold.
    #[must_use]
    pub const fn x(&self) -> f32 {
        self.x
    }

    /// A turn on (the right sheet), else back.
    #[must_use]
    pub const fn forward(&self) -> bool {
        self.forward
    }

    /// The turning sheet at this fold ([`Fold`]).
    #[must_use]
    pub fn fold(&self) -> Fold {
        let pos = self.x;
        // On turns the right sheet (its corner at `pos`), back the left.
        let (x0, a) = if self.forward {
            (pos, (SPREAD[0] - pos) * 0.5)
        } else {
            (0.0, pos * 0.5)
        };
        let fold = x0 + a;
        let shown = a > FACE_MIN;
        Fold {
            still: match (shown, self.forward) {
                (false, _) => [0.0, SPREAD[0]],
                (true, true) => [0.0, pos],
                (true, false) => [pos, SPREAD[0]],
            },
            faces: shown.then_some([x0, fold, a]),
            shadows: (shown && !self.done()).then(|| Shadows {
                fold,
                w: a.min(SHADOW_W),
                opacity: shadow_opacity(pos),
                mirrored: self.forward,
            }),
        }
    }
}

/// A face narrower than this is hidden.
pub const FACE_MIN: Unit = 8.0;
/// The widest a shading strip runs from the fold.
pub const SHADOW_W: Unit = 128.0;
/// The strip after the fold: dark at its left edge, fading right.
pub const SHADOW_LIFT_ART: u32 = 332_766;
/// The strip before the fold: dark at its right edge, fading left.
pub const SHADOW_REVEAL_ART: u32 = 332_768;

/// One frame of a turn, in spread units across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fold {
    /// The span still showing the spread turned from (the other sheet):
    /// on, left of the corner; back, right of it; all of it while the
    /// faces are hidden.
    pub still: [Unit; 2],
    /// The turning sheet's faces `[x0, fold, a]`, both showing the spread
    /// turned to: its left page's first `a` across at `x0`, its right
    /// page's last `a` at the fold. `None`: too narrow to show.
    pub faces: Option<[Unit; 3]>,
    /// The shading at the fold while the sheet moves.
    pub shadows: Option<Shadows>,
}

/// The two shading strips meeting at the fold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadows {
    /// Where they meet.
    pub fold: Unit,
    /// Each strip's width.
    pub w: Unit,
    /// Both strips' opacity.
    pub opacity: f32,
    /// The right sheet's turn: the strips' art mirrored, the reveal strip
    /// after the fold and the lift strip before it.
    pub mirrored: bool,
}

/// The strips fade in over the first 64 units from 20 in from an edge and
/// out over the last 64 before 20 from the other.
#[must_use]
pub fn shadow_opacity(pos: Unit) -> f32 {
    let p = pos + 20.0;
    let o = if p > SPREAD[0] - 64.0 {
        (SPREAD[0] - p) / 64.0
    } else {
        ((pos - 20.0) / 64.0).min(1.0)
    };
    o.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
