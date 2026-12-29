//! Which movement animation a moving agent plays.
//!
//! Eight 45° sectors with `cos 22.5°`/`cos 67.5°` thresholds, a cross-product
//! side test, two squared-speed thresholds and five tables.
//!
//! Assumed: the velocity the selector reads is this model's velocity in units per
//! second. At 288 u/s the squared speed, 82 944, falls in the middle band.
//!
//! **The stationary arm is not here**: it rolls a random number and reads the
//! character's class, both the view's business. A still agent returns `None`.

/// The character animation: an index in `0..63`.
pub type CharAnimation = u8;

/// Posture bits the selector reads besides movement. They default to clear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent client flag bits, read by the selector one by one"
)]
pub struct Posture {
    /// The swim table.
    pub swimming: bool,
    /// Allows the fastest table.
    pub fast_allowed: bool,
    /// Picks between the two middle tables.
    pub mode_bit: bool,
    /// Forces state `0x3d` over everything.
    pub forced: bool,
}

/// Squared speed at and above which the fastest table may be used (315²).
pub const FAST_SPEED_SQ: f32 = 99_225.0;

/// Squared speed below which the slow table is used (150²).
pub const SLOW_SPEED_SQ: f32 = 22_500.0;

/// The forced state.
pub const FORCED_STATE: CharAnimation = 0x3d;

const T_SWIM: [CharAnimation; 8] = [29, 29, 29, 20, 18, 19, 29, 29];
const T_FAST: [CharAnimation; 8] = [30, 30, 26, 20, 18, 19, 25, 30];
const T_MID_B: [CharAnimation; 8] = [24, 28, 26, 20, 18, 19, 25, 27];
const T_MID_A: [CharAnimation; 8] = [21, 23, 26, 20, 18, 19, 25, 22];
const T_SLOW: [CharAnimation; 8] = [17, 17, 17, 20, 18, 19, 17, 17];

const COS_22_5: f32 = 0.923_88;
const COS_67_5: f32 = 0.382_683;

/// The sector of `velocity` relative to `facing`: `0` straight ahead, `4`
/// straight behind, `1..=3` and `5..=7` the sides the cross product picks.
/// `None` for zero velocity.
#[must_use]
pub fn sector(facing: [f32; 2], velocity: [f32; 2]) -> Option<usize> {
    let mag2 = velocity[0] * velocity[0] + velocity[1] * velocity[1];
    if mag2 == 0.0 || !mag2.is_finite() {
        return None;
    }
    let len = mag2.sqrt();
    let (vx, vy) = (velocity[0] / len, velocity[1] / len);
    let dot = facing[0] * vx + facing[1] * vy;
    if dot > COS_22_5 {
        return Some(0);
    }
    if dot < -COS_22_5 {
        return Some(4);
    }
    let cross = facing[0] * vy - facing[1] * vx;
    let right = cross < 0.0;
    Some(if dot > COS_67_5 {
        if right { 1 } else { 7 }
    } else if dot > -COS_67_5 {
        if right { 2 } else { 6 }
    } else if right {
        3
    } else {
        5
    })
}

/// The movement state for an agent facing `facing` and moving at `velocity`,
/// or `None` when it is not moving (and not forced).
#[must_use]
pub fn movement_animation(
    facing: [f32; 2],
    velocity: [f32; 2],
    posture: Posture,
) -> Option<CharAnimation> {
    if posture.forced {
        return Some(FORCED_STATE);
    }
    let dir = sector(facing, velocity)?;
    let mag2 = velocity[0] * velocity[0] + velocity[1] * velocity[1];
    let table = if posture.swimming {
        &T_SWIM
    } else if mag2 >= FAST_SPEED_SQ && posture.fast_allowed {
        &T_FAST
    } else if mag2 < SLOW_SPEED_SQ {
        &T_SLOW
    } else if posture.mode_bit {
        &T_MID_A
    } else {
        &T_MID_B
    };
    table.get(dir).copied()
}

#[cfg(test)]
mod tests {
    use super::{Posture, movement_animation, sector};

    const EAST: [f32; 2] = [1.0, 0.0];

    #[test]
    fn eight_sectors_round_the_facing() {
        let at = |deg: f32| {
            let r = deg.to_radians();
            sector(EAST, [r.cos(), r.sin()])
        };
        assert_eq!(at(0.0), Some(0));
        assert_eq!(at(180.0), Some(4));
        // The cross product is negative for a clockwise offset: sectors 1..3.
        assert_eq!(at(-45.0), Some(1));
        assert_eq!(at(-90.0), Some(2));
        assert_eq!(at(-135.0), Some(3));
        assert_eq!(at(135.0), Some(5));
        assert_eq!(at(90.0), Some(6));
        assert_eq!(at(45.0), Some(7));
        assert_eq!(sector(EAST, [0.0, 0.0]), None);
    }

    #[test]
    fn run_speed_forward_is_the_middle_table_and_backing_up_is_eighteen() {
        let still = Posture::default();
        assert_eq!(movement_animation(EAST, [288.0, 0.0], still), Some(24));
        assert_eq!(movement_animation(EAST, [100.0, 0.0], still), Some(17));
        // The three rear sectors are 20/18/19 in every table.
        assert_eq!(movement_animation(EAST, [-288.0, 0.0], still), Some(18));
        let fast = Posture {
            fast_allowed: true,
            ..Posture::default()
        };
        assert_eq!(movement_animation(EAST, [400.0, 0.0], fast), Some(30));
        // 400 u/s without the fast flag stays in the middle band.
        assert_eq!(movement_animation(EAST, [400.0, 0.0], still), Some(24));
        assert_eq!(movement_animation(EAST, [0.0, 0.0], still), None);
    }
}
