//! The pregame's ten birds, the chapter environments' bird animation.
//!
//! # What the client does
//!
//! **Load** (Chapters 1 to 3): the length of the birds' [`BIRD_SEQUENCE`] in seconds,
//! times `0.01`, is the phase step. Ten birds loop that sequence, each at scale `Rand %
//! 51 / 100 + 0.75` and started `step · (Rand % 50)` into its wing loop
//! ([`bird_scale`], [`bird_phase`]). The rig plays [`RIG_SEQUENCE`], without a
//! cross-fade in Chapters 2 and 3 ([`BirdRule::rig_flags`]).
//!
//! **Per frame**, once: the rig's clock advances by the frame's `dt`; **the rig is
//! never drawn**. Its action points `0x5f84d798` and `0x23edd3` give `BIRD_MODELS`
//! (10) positions and directions. Each direction gets `z = 0` and is normalised (a
//! zero vector stays zero), and bird `i` is placed at point `i` (up `(0, 0, −1)`)
//! and animated.
//!
//! The flight path is therefore the rig's authored animation. Chapter 4 has no
//! birds.
//!
//! # `Rand` — and why Eden's birds are deterministic
//!
//! `Rand` is Marsaglia's multiply-with-carry pair: `z = 36969·(z & 0xffff) +
//! (z >> 16)` (a zero `z` becomes `362436069`), `w = 18000·(w & 0xffff) +
//! (w >> 16)` (a zero `w` becomes `521288629`), result `(z << 16) + w`. The startup
//! state is `z = 362436069`, `w = 521288629`. Assumed: by the time the pregame
//! loads, the client has drawn from it an unknown number of times, so its birds
//! differ run to run. **Eden draws the birds from a fresh generator at that
//! startup state** ([`ClientRand::STARTUP`]): the client's formula, a fixed
//! seed, and a headless shot that is a function of its inputs.

use std::sync::Arc;

use eden_assets::model::{Pose, PoseMatrix, SequencePlayback, Skeleton, action_coords};
use eden_assets::pregame::Chapter;
use eden_compat::pick::geoset::{DEFAULT_UP, prop_world};

use crate::agent_model::blend::{Clips, blended_pose_placed};
use crate::agent_model::crossfade::{Clip, CrossFade};

/// `BIRD_MODELS`: the birds each chapter creates and the count it expects.
pub const BIRD_MODELS: usize = 10;

/// The rig's flight-path sequence.
pub const RIG_SEQUENCE: u32 = 0x3049_478f;

/// The birds' own sequence, the wing loop.
pub const BIRD_SEQUENCE: u32 = 0x9d32_401f;

/// The two action points the rig is read at, in call order: positions and
/// directions append, the first key's matches first.
pub const BIRD_POINTS: [u32; 2] = [0x5f84_d798, 0x0023_edd3];

/// The sequence flags on a bird: `0`, looping.
pub const BIRD_SEQUENCE_FLAGS: u32 = 0;

/// The client's model clock: ticks per second.
const TICKS_PER_SECOND: f32 = 100_000.0;

/// One chapter's birds: which model is both the rig and the ten birds, and
/// the rig's sequence flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BirdRule {
    /// The `.dat` file id of the rig and of every bird (one model, eleven
    /// instances).
    pub file_id: u32,
    /// The flags the rig's sequence is played with.
    pub rig_flags: u32,
}

/// The chapter's birds, or `None` for Chapter 4, which has none.
#[must_use]
pub fn bird_rule(chapter_pref: u32) -> Option<BirdRule> {
    match Chapter::from_pref_value(chapter_pref) {
        Chapter::Prophecies => Some(BirdRule {
            file_id: 386_736,
            rig_flags: 0,
        }),
        Chapter::Factions | Chapter::Nightfall => Some(BirdRule {
            file_id: 164_367,
            rig_flags: eden_assets::model::SEQUENCE_FLAG_NO_CROSSFADE,
        }),
        Chapter::EyeOfTheNorth => None,
    }
}

/// The client's `Rand` (module docs): two multiply-with-carry halves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientRand {
    /// The `z` half.
    z: u32,
    /// The `w` half.
    w: u32,
}

impl ClientRand {
    /// The startup state.
    pub const STARTUP: Self = Self {
        z: 362_436_069,
        w: 521_288_629,
    };

    /// One `Rand`.
    pub fn next_u32(&mut self) -> u32 {
        let z = 36_969_u32
            .wrapping_mul(self.z & 0xffff)
            .wrapping_add(self.z >> 16);
        self.z = if z == 0 { 362_436_069 } else { z };
        let w = 18_000_u32
            .wrapping_mul(self.w & 0xffff)
            .wrapping_add(self.w >> 16);
        self.w = if w == 0 { 521_288_629 } else { w };
        (self.z << 16).wrapping_add(self.w)
    }
}

/// `Rand % 51 / 100 + 0.75`: a bird's model scale, `0.75 ..= 1.25`.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "a value below 51, exact in f32")]
pub fn bird_scale(rand: u32) -> f32 {
    (rand % 51) as f32 / 100.0 + 0.75
}

/// `step · (Rand % 50)`: a bird's load-time phase, in seconds.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "a value below 50, exact in f32")]
pub fn bird_phase(step: f32, rand: u32) -> f32 {
    step * (rand % 50) as f32
}

/// The phase step: the length of the first [`BIRD_SEQUENCE`] on the rig, `(end
/// − start) · 1e−5` seconds, times `0.01`. `0.0` when the rig has no such
/// sequence.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "a tick span, rounded to f32 as the client rounds it"
)]
pub fn phase_step(skeleton: &Skeleton<'_>) -> f32 {
    crate::agent_model::deformer::sequence_by_id(skeleton, BIRD_SEQUENCE)
        .and_then(|index| skeleton.sequence(index))
        .map_or(0.0, |s| {
            let span = s.end().wrapping_sub(s.start());
            (span as f32 * 1e-5) * 0.01
        })
}

/// `seconds · 100000` ticks, truncated and saturated.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client's saturating truncation"
)]
pub fn seconds_to_ticks(seconds: f32) -> i32 {
    (seconds * TICKS_PER_SECOND) as i32
}

/// `z = 0`, then normalised: a zero vector stays zero (and placement then falls
/// back to its default basis).
#[must_use]
pub fn flatten(direction: [f32; 3]) -> [f32; 3] {
    let [x, y, _] = direction;
    let z = 0.0_f32;
    if x == 0.0 && y == 0.0 {
        return [0.0; 3];
    }
    let length = ((z * z + x * x) + y * y).sqrt();
    [x / length, y / length, z / length]
}

/// A bird's world matrix: `position` and `direction` with the default up, under
/// the bird's scale (`prop_world`).
#[must_use]
pub fn bird_root(position: [f32; 3], direction: [f32; 3], scale: f32) -> PoseMatrix {
    PoseMatrix {
        rows: prop_world(position, direction, DEFAULT_UP, scale),
    }
}

/// The rig and the ten birds it places: the per-frame half of the birds'
/// animation, held by [`crate::props::animation::PropAnimation`].
#[derive(Debug, Clone)]
pub struct BirdFlock {
    /// The rig model's `0x0FA1` skeleton.
    rig: Arc<[u8]>,
    /// The rig's [`RIG_SEQUENCE`] clip.
    clip: Option<Clip>,
    fade: CrossFade,
    /// The outgoing clip's weight at the last advance.
    blend: f32,
    /// `(PropAnimation instance, model scale)` per bird, in creation order.
    birds: Vec<(usize, f32)>,
}

/// A bird's two placed points, as [`BirdFlock::points`] returns them.
pub type BirdPoint = ([f32; 3], [f32; 3]);

impl BirdFlock {
    /// Plays [`RIG_SEQUENCE`] with `flags` on the rig whose skeleton is `rig`.
    /// `None` when the bytes do not parse; a rig with no such sequence plays
    /// its table's first.
    #[must_use]
    pub fn new(rig: Arc<[u8]>, flags: u32) -> Option<Self> {
        let skeleton = Skeleton::parse(&rig).ok()?;
        let index =
            crate::agent_model::deformer::sequence_by_id(&skeleton, RIG_SEQUENCE).unwrap_or(0);
        let clip = skeleton.sequence(index).and_then(|s| {
            let play = SequencePlayback::start(s, flags).or_else(|| SequencePlayback::hold(s))?;
            Some(Clip {
                sequence: index,
                flags,
                play,
            })
        });
        let mut flock = Self {
            rig,
            clip: None,
            fade: CrossFade::default(),
            blend: 0.0,
            birds: Vec::with_capacity(BIRD_MODELS),
        };
        if let Some(clip) = clip {
            flock.fade.set_sequence(&mut flock.clip, clip);
            flock.blend = flock.fade.weight_now();
        }
        Some(flock)
    }

    /// Registers bird `instance` at `scale`, the next in creation order.
    pub fn add_bird(&mut self, instance: usize, scale: f32) {
        self.birds.push((instance, scale));
    }

    /// The birds, `(instance, scale)`, in creation order.
    #[must_use]
    pub fn birds(&self) -> &[(usize, f32)] {
        &self.birds
    }

    /// Advances the rig's clock by `ticks`.
    pub fn advance(&mut self, ticks: i32) {
        let Ok(skeleton) = Skeleton::parse(&self.rig) else {
            return;
        };
        self.blend = self.fade.animate_time(&mut self.clip, &skeleton, ticks);
    }

    /// The rig's current tick, `None` with no clip.
    #[must_use]
    pub fn tick(&self) -> Option<i32> {
        self.clip.map(|clip| clip.play.tick())
    }

    /// Both action points read at the rig's current pose, appended in order:
    /// `(position, direction)` per point, the direction unnormalised.
    ///
    /// # Errors
    ///
    /// A message when the rig will not parse, pose or place its points.
    pub fn points(&self) -> Result<Vec<BirdPoint>, String> {
        let skeleton = Skeleton::parse(&self.rig).map_err(|e| e.to_string())?;
        let outgoing = self
            .fade
            .old()
            .filter(|_| self.blend != 0.0)
            .map(|old| old.play.tick());
        let pose = match (self.clip, outgoing) {
            (Some(clip), Some(old)) => blended_pose_placed(
                &Clips {
                    current: (&skeleton, clip.play.tick()),
                    outgoing: (&skeleton, old),
                    weight: self.blend,
                },
                PoseMatrix::IDENTITY,
            ),
            (Some(clip), None) => Pose::at_sequence(&skeleton, &clip.play),
            (None, _) => Pose::rest(&skeleton),
        }
        .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for key in BIRD_POINTS {
            let placed = action_coords(&skeleton, &pose, key).map_err(|e| e.to_string())?;
            out.extend(placed.into_iter().map(|p| (p.position, p.direction)));
        }
        Ok(out)
    }

    /// Each bird's world matrix at the rig's current pose, `(instance,
    /// root)`: point `i` places bird `i`. Fewer points than birds places the
    /// first ones only (there are ten).
    ///
    /// # Errors
    ///
    /// As [`BirdFlock::points`].
    pub fn placements(&self) -> Result<Vec<(usize, PoseMatrix)>, String> {
        let points = self.points()?;
        Ok(self
            .birds
            .iter()
            .zip(points)
            .map(|(&(instance, scale), (position, direction))| {
                (instance, bird_root(position, flatten(direction), scale))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BIRD_MODELS, ClientRand, bird_phase, bird_root, bird_rule, bird_scale, flatten,
        seconds_to_ticks,
    };
    use crate::scene::CHAPTER_PREFS;

    /// The ten birds' load-time draws, scale then phase per bird, as
    /// the scene's load makes them.
    #[test]
    fn ten_birds_draw_a_scale_and_a_phase_each() {
        let mut rand = ClientRand::STARTUP;
        let mut draws = Vec::new();
        for _ in 0..BIRD_MODELS {
            let scale = bird_scale(rand.next_u32());
            let phase = rand.next_u32() % 50;
            draws.push((scale, phase));
        }
        let scales: Vec<f32> = draws.iter().map(|d| d.0).collect();
        let phases: Vec<u32> = draws.iter().map(|d| d.1).collect();
        assert!(scales.iter().all(|s| (0.75..=1.25).contains(s)));
        assert!((scales[0] - 0.81).abs() < 1e-6, "{scales:?}");
        assert_eq!(phases, vec![48, 13, 18, 29, 40, 17, 31, 33, 38, 30]);
        assert_eq!(bird_phase(0.5, 2_331_188_998), 24.0);
        assert_eq!(seconds_to_ticks(0.25), 25_000);
    }

    #[test]
    fn chapters_one_to_three_have_birds_and_four_has_none() {
        let ids: Vec<Option<u32>> = CHAPTER_PREFS
            .iter()
            .map(|&p| bird_rule(p).map(|r| r.file_id))
            .collect();
        assert_eq!(ids, vec![Some(386_736), Some(164_367), Some(164_367), None]);
    }

    /// The direction loses its `z` and keeps its heading; a vertical one
    /// becomes zero, which placement replaces with its default basis (`+Y`
    /// forward, the identity rotation).
    #[test]
    fn a_direction_is_flattened_and_a_vertical_one_falls_back() {
        let d = flatten([3.0, 4.0, 7.0]);
        assert!((d[0] - 0.6).abs() < 1e-6 && (d[1] - 0.8).abs() < 1e-6 && d[2] == 0.0);
        assert_eq!(flatten([0.0, 0.0, -1.0]), [0.0; 3]);
        let root = bird_root([1.0, 2.0, 3.0], [0.0; 3], 1.0);
        assert_eq!(root.rows.map(|r| r[3]), [1.0, 2.0, 3.0]);
        let straight = bird_root([0.0; 3], [0.0, 1.0, 0.0], 1.0);
        assert_eq!(
            root.rows.map(|r| [r[0], r[1], r[2]]),
            straight.rows.map(|r| [r[0], r[1], r[2]])
        );
    }
}
