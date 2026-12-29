//! The model half of a knockdown: the stun notify's fall, the lying loop and
//! the get-up, played by [`super::AgentAnimator::stun`].
//!
//! **The client's road**:
//!
//! - Character notify float `0x3F` carries the stun's length `d`. Nothing happens while the current state's priority is above state `0x38`'s.
//! - The fall is state `0x38`, the get-up `0x3a`, of lengths `f` and `r`; both are scaled by `d / (f + r)` when `d < f + r`. With either missing, state `0x3a` is set over `d`.
//! - The fall plays unless the agent is already down, agent flag `0x10` is set and the get-up is timed at `d − r`; it starts when the flag is on and the priority admits it.
//! - An interrupted agent (character notify `0x23`) plays the same over 0.4 s: it drops and is up again at once. An agent that cancels its own cast gets no such notify and only returns to standing.
//! - The fall ends into the lying loop (state `0x39`), which repeats; the get-up ends in the passive animation.
//!
//! Assumed: the flag the stun effect sets is 0x10, the flag the knockdown
//! states hold, and the passive animation is the default one.

use crate::world::CharAnimation;

/// Character notify `0x3F`: the knockdown, a float (the seconds it lasts).
pub const NOTIFY_STUN: u32 = 0x3F;
/// Character notify `0x23`: the agent was interrupted, a dword without a value.
pub const NOTIFY_INTERRUPT: u32 = 0x23;
/// How long an interrupt brings its agent down, seconds.
pub const INTERRUPT_SECONDS: f32 = 0.4;
/// `0x38`: the fall.
pub const FALL_STATE: CharAnimation = 0x38;
/// `0x39`: lying down, after the fall.
pub const DOWN_STATE: CharAnimation = 0x39;
/// `0x3a`: the get-up.
pub const RECOVERY_STATE: CharAnimation = 0x3a;

/// The fall's and the get-up's play lengths for a stun of `duration`
/// seconds: their own lengths `fall` and `recovery`, both shortened by
/// `duration / (fall + recovery)` when the stun is shorter than the two.
#[must_use]
pub fn timing(duration: f32, fall: f32, recovery: f32) -> (f32, f32) {
    let total = fall + recovery;
    if duration < total {
        let k = duration / total;
        (fall * k, recovery * k)
    } else {
        (fall, recovery)
    }
}
