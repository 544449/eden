//! The model half of an attack: the state and timing of an attack warmup,
//! played by [`super::AgentAnimator::attack_warmup`].
//!
//! **The client's road**:
//!
//! - Character notify `0x04` queues the warmup. The state is `0x2a` after a dual-strike notify (`0x13`), else `0x2b` with the second latch, else `0x2c` under agent flag `0x20`, else `0x29`.
//! - `d = modifier · interval` (`53 AttackInterval` writes both), ×1.25 on a dual strike.
//! - The hit is at `(d · (dual ? 0.4 : 0.5) − 0.1) + 0.1`. `off` is the sequence's trigger-1 offset (none: 0.001). When `hit <= off + 0.05` the sequence plays over `duration · hit / off`; else state `0x23` pads until `hit − off`, then the attack plays.
//! - A fizzle drops the pending triggers; a state 41–44 or 35 returns to the default animation.
//! - An attack skill (type 14) takes its own two animation ids first, else state `0x2a` / `0x29`; `d` is its activation time, else the interval, times the modifier, ×1.25 on a dual strike; the state is `0x2d`.
//!
//! **Not here**: the streaks (drawing, and their class from the status word and
//! the lead type), the bow's launch trigger `0x13` and the sounds of triggers 2
//! / 7 / 8, the alert, and the end-of-pad trigger's re-resolve. Trigger `0x12` at
//! `d · share − 0.1` (the execute-pre) plays the contact hit of a damage already
//! linked to the attack (`crate::casting::CastView::Contact`).

use crate::world::CharAnimation;

/// `0x29`: a plain attack.
pub const ATTACK_STATE: CharAnimation = 0x29;
/// `0x2a`: the attack after a dual-strike notify.
pub const DUAL_ATTACK_STATE: CharAnimation = 0x2a;
/// `0x2b`: the attack with the second latch set (`0x04` passes 0).
pub const ATTACK_STATE_38: CharAnimation = 0x2b;
/// `0x2c`: the attack while the agent flags hold [`AGENT_FLAG_ALT_ATTACK`].
pub const ALT_ATTACK_STATE: CharAnimation = 0x2c;
/// `0x23`: the pad that waits out a hit later than the sequence's own.
pub const PAD_STATE: CharAnimation = 0x23;
/// Agent flag `0x20`: state [`ALT_ATTACK_STATE`] over [`ATTACK_STATE`].
pub const AGENT_FLAG_ALT_ATTACK: u32 = 0x20;
/// Model trigger 1: the sequence's hit (the trigger offset `(seq, 1)`).
pub const HIT_TRIGGER: u8 = 1;
/// A sequence without the hit trigger hits at once.
const NO_HIT_OFFSET: f32 = 0.001;
/// The share of `d` before the hit: `0.5`, `0.4` for a dual strike.
const PLAIN_SHARE: f32 = 0.5;
const DUAL_SHARE: f32 = 0.4;
/// `d·share − 0.1` then `+ 0.1` (the trigger-`0x12` lead, stored as a float).
const HIT_LEAD: f32 = 0.1;
/// A dual strike's `d` is stretched by this.
const DUAL_STRETCH: f32 = 1.25;
/// The sequence's hit may be this late before a pad plays instead.
const PAD_SLACK: f32 = 0.05;

/// What an attack warmup hands the attacker's animator
/// (`crate::casting::CastView::Attack`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attack {
    /// `d`, seconds ([`attack_duration`] / [`skill_duration`]).
    pub duration: f32,
    /// The dual-strike latch was set.
    pub dual: bool,
    /// An attack skill's two animation ids (the can-animate lookup first; state
    /// `0x2d`); `None` for an auto-attack.
    pub skill: Option<[u32; 2]>,
}

/// The attack warmup action's `d`: `modifier · interval`, ×1.25 for a
/// dual strike.
#[must_use]
pub fn attack_duration(interval: f32, modifier: f32, dual: bool) -> f32 {
    let d = modifier * interval;
    if dual { d * DUAL_STRETCH } else { d }
}

/// The skill warmup action's `d` for an attack skill: the activation, or
/// the interval when it is `0`, times the modifier; ×1.25 for a dual strike.
#[must_use]
pub fn skill_duration(activation: f32, interval: f32, modifier: f32, dual: bool) -> f32 {
    let base = if activation == 0.0 {
        interval
    } else {
        activation
    };
    attack_duration(base, modifier, dual)
}

/// `AttackWarmup`'s hit time after the warmup, seconds: trigger 6 (the
/// execute).
#[must_use]
pub fn hit_time(duration: f32, dual: bool) -> f32 {
    let share = if dual { DUAL_SHARE } else { PLAIN_SHARE };
    (duration * share - HIT_LEAD) + HIT_LEAD
}

/// The execute-pre trigger's time after the warmup, seconds: `d · share −
/// 0.1`, the hit's lead before it is added back.
#[must_use]
pub fn execute_pre_time(duration: f32, dual: bool) -> f32 {
    let share = if dual { DUAL_SHARE } else { PLAIN_SHARE };
    duration * share - HIT_LEAD
}

/// How `AttackWarmup` plays the attack sequence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AttackPlay {
    /// The animation set `(state, code, seq, duration)`: the sequence stretched so
    /// its hit lands on the hit time.
    Scaled {
        /// The requested duration, seconds.
        duration: f32,
    },
    /// The pad state now; the attack at the authored rate `after` seconds.
    Padded {
        /// Seconds until the end-of-pad trigger.
        after: f32,
    },
}

/// One swing as the animator played it (the swing's debug line).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swing {
    /// The attack sequence's own length, seconds (`0` without one).
    pub natural: f32,
    /// Its hit trigger, seconds in; `None`: it has none.
    pub offset: Option<f32>,
    /// Stretched or padded.
    pub play: AttackPlay,
}

/// `AttackWarmup`'s choice for a warmup of `duration` seconds, a sequence
/// `natural` seconds long whose hit trigger is `offset` seconds in.
#[must_use]
pub fn attack_play(duration: f32, dual: bool, offset: Option<f32>, natural: f32) -> AttackPlay {
    let off = offset
        .filter(|o| *o != f32::INFINITY)
        .unwrap_or(NO_HIT_OFFSET);
    let hit = hit_time(duration, dual);
    // Compared in `f64`.
    if f64::from(hit) <= f64::from(off) + f64::from(PAD_SLACK) {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the client stores the quotient and the product as f32"
        )]
        let duration = {
            let ratio = (f64::from(hit) / f64::from(off)) as f32;
            (f64::from(natural) * f64::from(ratio)) as f32
        };
        AttackPlay::Scaled { duration }
    } else {
        AttackPlay::Padded { after: hit - off }
    }
}

#[cfg(test)]
mod tests {
    use super::{AttackPlay, attack_duration, attack_play, hit_time, skill_duration};

    /// **THE HIT LANDS AT HALF THE INTERVAL, 40 % ON A DUAL STRIKE**, and the
    /// dual strike is 25 % longer. Fails when the share is swapped, the stretch
    /// lost or the modifier ignored.
    #[test]
    fn the_hit_is_a_share_of_the_attack_duration() {
        assert_eq!(attack_duration(1.33, 1.0, false), 1.33);
        assert_eq!(attack_duration(2.0, 0.5, true), 1.25);
        assert!((hit_time(2.0, false) - 1.0).abs() < 1e-6);
        assert!((hit_time(2.0, true) - 0.8).abs() < 1e-6);
        assert_eq!(skill_duration(0.0, 2.0, 1.0, false), 2.0);
        assert_eq!(skill_duration(0.75, 2.0, 1.0, false), 0.75);
    }

    /// **A SEQUENCE WHOSE HIT IS EARLY ENOUGH IS STRETCHED; A LATE HIT GETS
    /// THE PAD FIRST**: hit 1.0 s against an offset of 0.5 s pads for 0.5 s;
    /// against 0.98 s (inside the 0.05 slack) the 2 s sequence plays over
    /// `2 · 1.0 / 0.98` s; no trigger counts as 0.001 s in. Fails when the
    /// slack's side is swapped or the ratio inverted.
    #[test]
    fn a_late_hit_pads_and_an_early_one_stretches() {
        assert_eq!(
            attack_play(2.0, false, Some(0.5), 2.0),
            AttackPlay::Padded { after: 0.5 }
        );
        let AttackPlay::Scaled { duration } = attack_play(2.0, false, Some(0.98), 2.0) else {
            panic!("inside the slack: scaled");
        };
        assert!((duration - 2.0 / 0.98).abs() < 1e-4, "{duration}");
        assert!(matches!(
            attack_play(2.0, false, None, 2.0),
            AttackPlay::Padded { .. }
        ));
        assert!(matches!(
            attack_play(0.05, false, None, 2.0),
            AttackPlay::Scaled { .. }
        ));
    }
}
