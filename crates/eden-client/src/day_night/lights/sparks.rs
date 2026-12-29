//! The light of an effect's sparks: one for the whole burst, in the middle of
//! what glows.
//!
//! OURS: the source takes no light from the particles of an effect.

use std::collections::BTreeMap;
use std::time::Duration;

use eden_math::v3::{add, dot, length, scale, sub};

use super::effects::LISTED;
use super::flames::FlameDraw;
use super::{DRAW_DISTANCE, Emitter, MIN_STRENGTH, Origin, Rgb, fade, mul, peak};
use crate::lerp::{lerp, lerp3};

/// Sparks that glow this much in all are as bright as their texture, as those of
/// a firework are; fewer or smaller ones less. Far more than a torch's: sparks
/// that fly about a character's feet light the ground from close by, and a
/// handful of them would leave a patch brighter than a lamp's.
const BURST_GLOW: f32 = 1000.0;
/// A burst is as large as this many times how far its glow lies from its
/// middle on average (the root of the mean square): about the ball around it,
/// but one stray spark does not blow it up as it would the ball.
const SPREAD: f32 = 2.5;
/// A burst this large, as those of fireworks are, has its whole strength, a
/// smaller one its share: that flies about a character, and would blot out the
/// ground at the feet.
const WHOLE_SIZE: f32 = 200.0;
/// The strength follows the sparks over this time: many die, or are born, in
/// one frame.
const STRENGTH_TIME: Duration = Duration::from_millis(200);
/// The place, the size and the colour follow over this one: short, so that the
/// light of a rocket does not trail behind it.
const PLACE_TIME: Duration = Duration::from_millis(50);
/// Sparks no stronger than the first give no light, from the second on their
/// whole: the faint shimmer of a cast would take a lamp's place unseen.
const FAINT: [f32; 2] = [0.1, 0.2];

/// What glows of one effect's sparks in one frame, added up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sparks {
    /// [`FlameDraw::particle_glow`] of all.
    glow: f32,
    /// Their middle, by glow.
    middle: [f32; 3],
    /// Their squared distances from it, by glow.
    apart: f32,
    /// Their sizes, by glow.
    size: f32,
    /// Their colours, by glow.
    colour: Rgb,
    /// How strongly their texture shines, by glow.
    strength: f32,
}

impl Sparks {
    /// Adds a particle `size` large at `centre`, its texture tinted by `tint`
    /// and faded by `alpha`.
    pub fn see(
        &mut self,
        draw: &FlameDraw,
        (centre, size): ([f32; 3], f32),
        (tint, alpha): ([u8; 3], u8),
    ) {
        let glow = draw.particle_glow(size, tint, alpha);
        let tint = tint.map(|c| f32::from(c) / 255.0);
        let drawn = mul(draw.sample.mean, tint);
        let top = peak(drawn);
        if glow <= 0.0 || top <= 0.0 {
            return;
        }
        self.glow += glow;
        // Not from the sum of the squares: far from the map's middle they
        // would swallow the difference.
        let from_old = sub(centre, self.middle);
        self.middle = add(self.middle, scale(from_old, glow / self.glow));
        self.apart += glow * dot(from_old, sub(centre, self.middle));
        self.size += glow * size;
        self.colour = add(self.colour, scale(drawn, glow / top));
        self.strength += glow * draw.sample.lit_strength * peak(tint);
    }

    /// Together, as one light; `None`: nothing glows. Its share of
    /// [`BURST_GLOW`] is its light and its area, as a carried fire's is of a
    /// torch's glow.
    fn burst(&self) -> Option<Burst> {
        if self.glow <= 0.0 {
            return None;
        }
        let of_one = 1.0 / self.glow;
        let share = (self.glow / BURST_GLOW).min(1.0);
        let spread = (self.apart * of_one).max(0.0).sqrt();
        let strength = self.strength * of_one * share;
        let [none, whole] = FAINT;
        let counts = ((strength - none) / (whole - none)).clamp(0.0, 1.0);
        let size = SPREAD.mul_add(spread, 0.5 * self.size * of_one) * share.sqrt();
        Some(Burst {
            position: self.middle,
            size,
            colour: self.colour,
            strength: strength * counts * (size / WHOLE_SIZE).min(1.0),
            seen: true,
        })
    }
}

/// The light of one effect's sparks.
#[derive(Clone, Copy, Debug)]
struct Burst {
    position: [f32; 3],
    size: f32,
    /// Its hue; how bright it is says nothing.
    colour: Rgb,
    strength: f32,
    /// Sparks glowed in this frame.
    seen: bool,
}

/// How far something that follows over `time` goes in `passed`.
fn follows(passed: Duration, time: Duration) -> f32 {
    1.0 - (-passed.as_secs_f32() / time.as_secs_f32()).exp()
}

/// The effects whose sparks give light, by their number.
#[derive(Clone, Debug, Default)]
pub(super) struct Bursts(BTreeMap<u64, Burst>);

impl Bursts {
    /// Another map.
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// A new frame, `passed` after the last one: those without a spark in that
    /// one go out by and by, or at once while the time stands.
    pub(super) fn begin(&mut self, passed: Duration) {
        let left = 1.0 - follows(passed, STRENGTH_TIME);
        self.0.retain(|_, burst| {
            let stays = std::mem::take(&mut burst.seen);
            if !stays {
                burst.strength *= left;
            }
            stays || (burst.strength >= MIN_STRENGTH && !passed.is_zero())
        });
    }

    /// The `sparks` of `effect` in this frame, `passed` after the last one;
    /// `None`: what is new is in at once.
    pub(super) fn see(&mut self, effect: u64, sparks: &Sparks, passed: Option<Duration>) {
        let Some(now) = sparks.burst() else {
            return;
        };
        // Its hue alone, so that no bright moment outweighs the others.
        let now = Burst {
            colour: scale(now.colour, 1.0 / peak(now.colour)),
            ..now
        };
        let known = self.0.entry(effect).or_insert(Burst {
            strength: if passed.is_none() { now.strength } else { 0.0 },
            ..now
        });
        let passed = passed.unwrap_or_default();
        let place = follows(passed, PLACE_TIME);
        *known = Burst {
            position: lerp3(known.position, now.position, place),
            size: lerp(known.size, now.size, place),
            colour: lerp3(known.colour, now.colour, place),
            strength: lerp(known.strength, now.strength, follows(passed, STRENGTH_TIME)),
            seen: true,
        };
    }

    /// Those that `eye` is near enough to.
    pub(super) fn emitters(&self, eye: [f32; 3]) -> impl Iterator<Item = Emitter> {
        self.0.iter().filter_map(move |(&effect, burst)| {
            let far = length(sub(burst.position, eye));
            (far < DRAW_DISTANCE).then(|| Emitter {
                position: burst.position,
                size: burst.size,
                colour: burst.colour,
                strength: LISTED * burst.strength * fade(far),
                // Many fly about a character, close over the ground.
                attached: true,
                level: LISTED,
                origin: Origin::Sparks(effect),
                ..Emitter::default()
            })
        })
    }
}
