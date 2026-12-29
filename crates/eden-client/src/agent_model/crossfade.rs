//! The model instance's cross-fade: an outgoing clip blended out over 0.2 s
//! when a drawn agent's sequence changes, and a looping clip blended with its
//! own other end across the loop seam.
//!
//! [`CrossFade::set_sequence`], [`CrossFade::ramp`] and
//! [`CrossFade::animate_time`] port the model's sequence set, merge-ratio
//! ramp and time advance.
//!
//! The weight [`CrossFade::animate_time`] returns is the geometry animate's:
//! zero draws the current clip alone; otherwise every
//! node is the double animate `(current at its time, outgoing at its time, w)`,
//! the outgoing clip weighted `w`. That evaluation is
//! the pose evaluator's (`eden_assets::model::pose`), not this module's.
//!
//! The "merge" mode is [`CrossFade::blend_sequence`]: its writer is the model's
//! sequence blend, the hit flinch the contact hit blends over the victim's
//! animation (`super::sequences::AgentAnimator::flinch`).
//!
//! # Precision
//!
//! Every step is `f32`, as the client's. Times are `int` ticks, compared
//! signed.

use eden_assets::model::{
    SEQUENCE_FLAG_NO_CROSSFADE, SEQUENCE_FLAG_ONE_SHOT, SEQUENCE_FLAG_START_AT_END,
    SequencePlayback, Skeleton,
};

/// A cross-fade's length, ticks (`0x4e20`: 0.2 s).
pub const CROSSFADE_TICKS: i32 = 20_000;
/// The sequence set starts a new fade only when the one in progress weighs less
/// than this (`float`; NaN keeps the fade).
pub const CROSSFADE_RESTART_BELOW: f32 = 0.5;
/// The sequence set's flag `0x10`: the same clip again only takes the new flags.
pub const SEQUENCE_FLAG_SAME_CLIP: u32 = 0x10;
/// A looping clip longer than this, ticks, blends across its seam.
pub const SEAM_MIN_TICKS: i32 = 20_000;
/// The seam window at each end, ticks (open: the bound itself is outside).
pub const SEAM_WINDOW_TICKS: i32 = 10_000;
/// The seam ramp's divisor.
pub const SEAM_SCALE: f32 = 20_000.0;
/// The seam weight at the seam itself.
pub const SEAM_BIAS: f32 = 0.5;

/// One installed clip: current or outgoing: the flags the sequence set was
/// given, the clock, and the sequence index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    /// The sequence index in the model's table.
    pub sequence: u32,
    /// The sequence set's flags (`SEQUENCE_FLAG_*`, the state's behaviour).
    pub flags: u32,
    /// The clock.
    pub play: SequencePlayback,
}

/// The fade fields of one model instance and its outgoing clip.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CrossFade {
    elapsed: i32,
    weight: f32,
    duration: i32,
    rise: i32,
    fall: i32,
    old: Option<Clip>,
    /// A [`CrossFade::blend_sequence`] runs.
    merging: bool,
}

/// The sequence blend's times as it stores them: ticks (`s · 100000`,
/// truncated) of the blend, its rise and fall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlendTicks {
    /// The blend's length.
    pub duration: i32,
    /// Its rise.
    pub rise: i32,
    /// Its fall.
    pub fall: i32,
}

/// The model clock's ticks per second (`100000.0`).
const TICKS_PER_SECOND: f32 = 100_000.0;

/// The sequence set's merge-mode fade: `r · 0.2 · 100000` ticks, truncated.
const MERGE_FADE_SECONDS: f32 = 0.2;

impl BlendTicks {
    /// `seconds · 100000` of each, in `f32`, truncated.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the client truncates this small product to int"
    )]
    pub fn from_seconds(duration: f32, rise: f32, fall: f32) -> Self {
        let t = |s: f32| (s * TICKS_PER_SECOND) as i32;
        Self {
            duration: t(duration),
            rise: t(rise),
            fall: t(fall),
        }
    }
}

/// An `int` difference as the client loads it: converted, then stored as
/// `float`.
#[allow(
    clippy::cast_precision_loss,
    reason = "the client's int -> float store"
)]
const fn ticks_f32(t: i32) -> f32 {
    t as f32
}

impl CrossFade {
    /// The outgoing clip, if one was ever kept.
    #[must_use]
    pub const fn old(&self) -> Option<&Clip> {
        self.old.as_ref()
    }

    /// The merge-ratio ramp: rising over `rise`, falling over the last `fall`
    /// of `duration`, else `1.0`.
    #[must_use]
    pub fn ramp(&self) -> f32 {
        // Signed compare.
        if self.elapsed < self.rise {
            let left = ticks_f32(self.rise.wrapping_sub(self.elapsed));
            return 1.0 - left / ticks_f32(self.rise);
        }
        let fall_from = self.duration.wrapping_sub(self.fall);
        // Signed compare.
        if self.elapsed > fall_from {
            let gone = ticks_f32(self.elapsed.wrapping_sub(fall_from));
            return 1.0 - gone / ticks_f32(self.fall);
        }
        1.0
    }

    /// The fade's weight as the sequence set reads it: `weight · ramp` while
    /// `elapsed < duration`, else `0`.
    #[must_use]
    pub fn weight_now(&self) -> f32 {
        // Signed compare against the duration.
        if self.elapsed < self.duration {
            self.weight * self.ramp()
        } else {
            0.0
        }
    }

    /// The sequence set `(seq, flags)` installing `new` as
    /// `current`: the same clip under [`SEQUENCE_FLAG_SAME_CLIP`] takes only
    /// the flags; [`SEQUENCE_FLAG_NO_CROSSFADE`] cuts; otherwise the
    /// current clip becomes the outgoing one with a fresh 0.2 s fall, unless
    /// the fade in progress still weighs at least
    /// [`CROSSFADE_RESTART_BELOW`] (then only the current clip changes).
    pub fn set_sequence(&mut self, current: &mut Option<Clip>, new: Clip) {
        if new.flags & SEQUENCE_FLAG_SAME_CLIP != 0
            && let Some(cur) = current.as_mut()
            && cur.sequence == new.sequence
        {
            cur.flags = new.flags;
            return;
        }
        if new.flags & SEQUENCE_FLAG_NO_CROSSFADE != 0 {
            self.weight = 0.0;
            self.duration = 0;
            self.elapsed = 0;
            self.merging = false;
        } else if self.merging {
            // Merge mode: the blend in progress yields
            // to the current clip over `r · 0.2` s, `elapsed` kept.
            let r = self.ramp() * self.weight;
            if r < CROSSFADE_RESTART_BELOW {
                self.rise = 0;
                self.old = *current;
                self.weight = 1.0 - r;
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "the client truncates r · 0.2 · 100000 to int"
                )]
                let ticks = (r * MERGE_FADE_SECONDS * TICKS_PER_SECOND) as i32;
                self.fall = ticks;
                self.duration = ticks;
            }
        } else if CROSSFADE_RESTART_BELOW > self.weight_now() {
            self.old = *current;
            self.duration = CROSSFADE_TICKS;
            self.rise = 0;
            self.fall = CROSSFADE_TICKS;
            self.weight = 1.0;
            self.elapsed = 0;
        }
        *current = Some(new);
    }

    /// The sequence blend `(model, seq, start, blend, rise, fall, ratio)`:
    /// `blended` drawn over the current clip with
    /// weight `ratio · ramp` for `times.duration` ticks — its
    /// clock from its start, `flags 0`, the merge flag on. Refused (`false`)
    /// while a blend runs or for a ratio outside `(0, 1]` or ramps longer than
    /// the blend (the client refuses these).
    pub fn blend_sequence(&mut self, blended: Clip, times: BlendTicks, ratio: f32) -> bool {
        if self.merging
            || !(ratio > 0.0 && ratio <= 1.0)
            || times.duration < times.rise.saturating_add(times.fall)
        {
            return false;
        }
        self.old = Some(blended);
        self.elapsed = 0;
        self.duration = times.duration;
        self.weight = ratio;
        self.rise = times.rise;
        self.fall = times.fall;
        self.merging = true;
        true
    }

    /// Whether a [`CrossFade::blend_sequence`] runs.
    #[must_use]
    pub const fn is_merging(&self) -> bool {
        self.merging
    }

    /// The time advance `(dt)` for `ticks`: the current
    /// clip's clock moves, then the weight the outgoing clip is drawn with —
    /// the fade's (`ramp · weight`, the outgoing clock moving too) while one
    /// runs, else the loop seam's: a looping clip longer than
    /// [`SEAM_MIN_TICKS`] with no intro (`loop_offset` 0) within
    /// [`SEAM_WINDOW_TICKS`] of either end is blended with its other end, `0.5
    /// − d / 20000`. `0.0` draws the current clip alone.
    pub fn animate_time(
        &mut self,
        current: &mut Option<Clip>,
        skeleton: &Skeleton<'_>,
        ticks: i32,
    ) -> f32 {
        let Some(cur) = current.as_mut() else {
            return 0.0;
        };
        cur.play.advance(ticks, cur.flags);
        // The merge mode's branch runs on its flag (a zero-length merge
        // fade ends it at once); a plain fade's on its duration.
        if self.duration != 0 || self.merging {
            self.elapsed = self.elapsed.wrapping_add(ticks);
            if self.elapsed < self.duration && 0 < self.elapsed {
                let w = self.ramp() * self.weight;
                if let Some(old) = self.old.as_mut() {
                    old.play.advance(ticks, old.flags);
                }
                return w;
            }
            self.duration = 0;
            self.elapsed = 0;
            self.merging = false;
            return 0.0;
        }
        // Install flags `0x6`: an instant or one-shot install has no
        // seam. A non-local sequence never plays here (`SequencePlayback`).
        if cur.flags & (SEQUENCE_FLAG_NO_CROSSFADE | SEQUENCE_FLAG_ONE_SHOT) != 0 {
            return 0.0;
        }
        let Some(seq) = skeleton.sequence(cur.sequence) else {
            return 0.0;
        };
        // The seam blends only a clip without an intro (`Sequence::loop_offset`
        // 0). A clip that loops from its loop point would blend its end with
        // its intro's first pose.
        if seq.loop_offset() != 0 {
            return 0.0;
        }
        let (start, end, time) = (seq.start(), seq.end(), cur.play.tick());
        if end.wrapping_sub(start) <= SEAM_MIN_TICKS {
            return 0.0;
        }
        let since_start = time.wrapping_sub(start);
        let to_end = end.wrapping_sub(time);
        let (d, from_end) = if since_start < SEAM_WINDOW_TICKS {
            (since_start, true)
        } else if to_end < SEAM_WINDOW_TICKS {
            (to_end, false)
        } else {
            return 0.0;
        };
        let at = if from_end {
            SEQUENCE_FLAG_START_AT_END
        } else {
            0
        };
        let Some(play) = SequencePlayback::start(seq, at) else {
            return 0.0;
        };
        self.old = Some(Clip { play, ..*cur });
        self.weight = 0.0;
        SEAM_BIAS - ticks_f32(d) / SEAM_SCALE
    }
}

#[cfg(test)]
mod tests;
