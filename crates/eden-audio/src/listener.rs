//! The listener and the 3-D distance model.
//!
//! The rolloff params `(1.5, 0.3, 40.0, 480.0)` are set at init, so a 3-D voice
//! has reference distance `480·0.3 = 144`, maximum `480·40 = 19200` (or `r·0.3`
//! / `r·40` with flag `0x1000`), rolloff 1.5, and OpenAL's
//! inverse-distance-clamped gain `g = ref / (ref + 1.5·(clamp(d, ref, max) −
//! ref))`. The engine culls a voice at `d² ≥ 19200²` (`r²·19200²` with
//! `0x1000`). The listener sits at the camera target pulled back toward the eye
//! by at most 360 units.
//!
//! **Eden's, not the client's** (not rodio's spatial player): the client
//! hands the position to OpenAL and lets it pan; Eden
//! computes the gain itself and pans by the source's direction projected on
//! the listener's right vector, and the mixer applies both as per-voice
//! left/right gains. The right vector is OpenAL's `at × up` with the client's
//! own `AL_ORIENTATION` (the client's OpenAL listener update:
//! `at = dir`, `up = (0, 0, +1)`). In the game's left-handed world (−Z up) that is
//! `up_gw × at`, the view `+X` of `eden_math::look_at`: the visual right
//! (`dir × −Z` played mirrored).
//!
//! Vector maths: `eden_math::Vec3`'s general operations.

use eden_math::Vec3;

use crate::flags;

/// The rolloff factor.
pub const ROLLOFF: f32 = 1.5;
/// Reference distance as a fraction of the scale.
pub const REFERENCE_SCALE: f32 = 0.3;
/// Maximum distance as a multiple of the scale.
pub const MAX_SCALE: f32 = 40.0;
/// The default distance scale (40 ft × 12).
pub const DEFAULT_SCALE: f32 = 480.0;
/// The listener's pull-back limit (360.0).
pub const LISTENER_PULLBACK: f32 = 360.0;

/// The client's `AL_ORIENTATION` up, not the game's world up (−Z).
const AL_UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);

/// Where the listener is and which way it faces.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Listener {
    /// World position.
    pub position: Vec3,
    /// Unit facing direction (camera eye → target).
    pub direction: Vec3,
}

impl Listener {
    /// The listener position: `target − dir·min(dist, 360)`, facing
    /// `normalize(target − eye)`.
    #[must_use]
    #[allow(clippy::arithmetic_side_effects, reason = "f32 vector maths")]
    pub fn from_camera(eye: Vec3, target: Vec3) -> Self {
        let d = target - eye;
        let dir = d.normalize().unwrap_or(Vec3::new(1.0, 0.0, 0.0));
        Self {
            position: target - dir * d.length().min(LISTENER_PULLBACK),
            direction: dir,
        }
    }
}

/// The `(reference, max)` distances a voice with these flags and radius uses.
#[must_use]
pub fn distances(voice_flags: u32, radius: f32) -> (f32, f32) {
    let s = if voice_flags & flags::RADIUS != 0 && radius > 0.0 {
        radius
    } else {
        DEFAULT_SCALE
    };
    (s * REFERENCE_SCALE, s * MAX_SCALE)
}

/// The engine's cull: audible while `d² < 19200²` (× `r²` with `0x1000` and `r
/// != 0`, including the multiply the device does not share). The client's 3-D
/// sound update takes the default for `r == 0`: every 3-D sound play carries
/// `0x1000`, and a footstep's `r` is `0.0`.
#[must_use]
pub fn audible(voice_flags: u32, radius: f32, d_sq: f32) -> bool {
    let max = DEFAULT_SCALE * MAX_SCALE;
    let limit = if voice_flags & flags::RADIUS != 0 && radius != 0.0 {
        radius * radius * max * max
    } else {
        max * max
    };
    d_sq < limit
}

/// OpenAL's `AL_INVERSE_DISTANCE_CLAMPED` gain.
#[must_use]
pub fn gain(distance: f32, reference: f32, max: f32) -> f32 {
    if reference <= 0.0 {
        return 1.0;
    }
    let d = distance.clamp(reference, max.max(reference));
    reference / (reference + ROLLOFF * (d - reference))
}

/// The 2-D `(gain, pan)` a 3-D voice at `position` gets from `listener`.
#[must_use]
#[allow(clippy::arithmetic_side_effects, reason = "f32 vector maths")]
pub fn spatialise(
    listener: &Listener,
    position: Vec3,
    voice_flags: u32,
    radius: f32,
) -> (f32, f32) {
    let to = position - listener.position;
    let (reference, max) = distances(voice_flags, radius);
    let g = gain(to.length(), reference, max);
    let pan = match (to.normalize(), listener.direction.cross(AL_UP).normalize()) {
        (Some(dir), Some(right)) => dir.dot(right).clamp(-1.0, 1.0),
        _ => 0.0,
    };
    (g, pan)
}

/// (OURS, thunder): the pan of a sound heard from the world `direction`
/// (any length): its projection on the listener's right vector, as
/// [`spatialise`] pans a 3-D voice; centred for a zero direction.
#[must_use]
pub fn pan_toward(listener: &Listener, direction: Vec3) -> f32 {
    match (
        direction.normalize(),
        listener.direction.cross(AL_UP).normalize(),
    ) {
        (Some(dir), Some(right)) => dir.dot(right).clamp(-1.0, 1.0),
        _ => 0.0,
    }
}

/// Squared distance from the listener.
#[must_use]
#[allow(clippy::arithmetic_side_effects, reason = "f32 vector maths")]
pub fn distance_sq(listener: &Listener, position: Vec3) -> f32 {
    distance_sq_between(listener.position, position)
}

/// Squared distance between two points.
#[must_use]
#[allow(clippy::arithmetic_side_effects, reason = "f32 vector maths")]
pub fn distance_sq_between(a: Vec3, b: Vec3) -> f32 {
    (b - a).length_sq()
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_SCALE, Listener, MAX_SCALE, audible, pan_toward, spatialise};
    use crate::flags;
    use eden_math::Vec3;

    /// A distant sound's pan is a 3-D voice's at the same bearing: full
    /// right on the listener's right vector, full left opposite, centred
    /// ahead or with no direction.
    ///
    /// Fails when the right vector is taken as `AL_UP × direction`: the sides
    /// swap.
    #[test]
    fn a_distant_sound_pans_as_a_three_d_voice_at_its_bearing() {
        let l = Listener {
            position: Vec3::new(0.0, 0.0, 0.0),
            direction: Vec3::new(1.0, 0.0, 0.0),
        };
        for d in [
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.0, 5.0, 0.0),
            Vec3::new(3.0, -3.0, 0.0),
        ] {
            let (_, three_d) = spatialise(&l, d, flags::POSITIONAL, 0.0);
            assert!((pan_toward(&l, d) - three_d).abs() < 1e-6, "{d:?}");
        }
        assert!((pan_toward(&l, Vec3::new(0.0, -1.0, 0.0)) - 1.0).abs() < 1e-6);
        assert!((pan_toward(&l, Vec3::new(0.0, 1.0, 0.0)) + 1.0).abs() < 1e-6);
        assert!(pan_toward(&l, Vec3::new(2.0, 0.0, 0.0)).abs() < 1e-6);
        assert!(pan_toward(&l, Vec3::new(0.0, 0.0, 0.0)).abs() < 1e-6);
    }

    /// **A 3-D VOICE WITH RADIUS 0 TAKES THE DEFAULT CULL**
    /// (the client multiplies by `r²` only for `0x1000` with `r != 0`). A
    /// footstep (flags `0x41`, radius 0, `0x1400` added) 300 units off is
    /// heard; past 19200 it is not; a radius of 2 doubles the range. Catches
    /// radius 0 culling every footstep.
    #[test]
    fn a_zero_radius_takes_the_default_cull() {
        let three_d = flags::POSITIONAL | flags::RADIUS;
        let max = DEFAULT_SCALE * MAX_SCALE;
        assert!(audible(three_d, 0.0, 300.0 * 300.0));
        assert!(!audible(three_d, 0.0, max * max));
        assert!(audible(three_d, 2.0, (1.5 * max) * (1.5 * max)));
        assert!(!audible(three_d, 2.0, (2.0 * max) * (2.0 * max)));
    }
}
