//! A skill's composite on the stage (`eden_client::effect_index::compose`):
//! its effects fire on the viewer's clock, each on its stand-in: the
//! caster dummy, the target dummy (facing the caster at the composite's
//! distance) or a projectile flown from the caster's launch point to the
//! target. The client plays these from the server's notifications.
//!
//! An effect on a dummy stands at the role's point (overhead or body), or
//! on the ground when its model is drawn upright; a model whose skeleton
//! turns it faces the dummy's way. A projectile flies the client's
//! parabola (`agent_model::projectile`) over the composite's flight and is
//! gone at its end, as a played missile.
//!
//! **The line**: the caster turns to the flattest of [`HEADINGS`] headings
//! ([`flattest_heading`]: the least height change along the line to the
//! target's distance), so a target is not stood on a hill or behind one.
//! A skill with an area draws its ring ([`ring_triangles`]) on the ground at
//! the impact: the target's foot, else the area's point out at the distance
//! (a skill that takes a target), else around the caster.

use eden_client::agent_model::ghost::DURATION_SEQUENCE;
use eden_client::agent_model::projectile::{ALTITUDE_RADIUS, Projectile, TARGET_LIFT};
use eden_client::effect_index::SkillRole;
use eden_client::effect_index::compose::{Composite, Holder};
use eden_pathing::MapPoint;
use eden_render::scene::particles::ParticleVertex;

use super::{
    AttachPoint, DUMMY_FACING, Inner, Live, PlayStatus, SKELETON_TURNED, SKELETON_UPRIGHT,
};

/// The headings [`flattest_heading`] tries, evenly around from `+x`.
pub const HEADINGS: u16 = 16;
/// The line's probe spacing, world units.
const PROBE_STEP: f32 = 40.0;
/// A heading must be flatter by this much to win over an earlier one.
const FLATTER_BY: f32 = 1.0;
/// The area ring's half width, world units.
const RING_HALF_WIDTH: f32 = 5.0;
/// The ring's lift off the ground (up is `-z`).
const RING_LIFT: f32 = 2.0;
/// The ring's segments around.
const RING_SEGMENTS: u16 = 64;
/// The ring's colour, RGBA (an amber band).
const RING_COLOUR: [u8; 4] = [255, 170, 60, 170];

/// The heading whose line from `foot` out to `distance` changes height the
/// least (`height(x, y)`: the ground there); `+x` on a tie or flat ground.
pub fn flattest_heading(
    foot: [f32; 3],
    distance: f32,
    height: impl Fn(f32, f32) -> f32,
) -> [f32; 2] {
    let steps = (distance / PROBE_STEP).ceil().max(1.0);
    let mut best = (f32::INFINITY, DUMMY_FACING);
    for k in 0..HEADINGS {
        let angle = f32::from(k) * std::f32::consts::TAU / f32::from(HEADINGS);
        let dir = [angle.cos(), angle.sin()];
        let mut worst = 0.0_f32;
        let mut s = 1.0;
        while s <= steps {
            let t = distance * s / steps;
            let z = height(foot[0] + dir[0] * t, foot[1] + dir[1] * t);
            worst = worst.max((z - foot[2]).abs());
            s += 1.0;
        }
        if worst < best.0 - FLATTER_BY || best.0.is_infinite() {
            best = (worst, dir);
        }
    }
    best.1
}

/// The area ring around `centre` of `radius`, draped on `height(x, y)`, as
/// a triangle list (empty for no radius).
#[allow(clippy::arithmetic_side_effects, reason = "small segment index")]
pub fn ring_triangles(
    centre: [f32; 3],
    radius: f32,
    height: impl Fn(f32, f32) -> f32,
) -> Vec<ParticleVertex> {
    if radius.is_nan() || radius <= RING_HALF_WIDTH {
        return Vec::new();
    }
    super::stage::band(
        (centre, radius, RING_HALF_WIDTH),
        RING_COLOUR,
        RING_SEGMENTS,
        |x, y| height(x, y) - RING_LIFT,
    )
}
use crate::agent_view::effects::EffectLoad;

/// Seconds between a looped composite's end and its next start.
pub const SKILL_LOOP_PAUSE: f32 = 1.0;

/// The composite the next skill play plays, and its progress.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkillPlay {
    /// The plan.
    pub composite: Composite,
    /// Each event fired (or given up: no model).
    fired: Vec<bool>,
    /// Each event's length once fired: its sequence, or a projectile's
    /// flight (the sequencer's bars).
    lengths: Vec<Option<f32>>,
}

impl SkillPlay {
    /// `composite`, nothing fired.
    pub fn new(composite: Composite) -> Self {
        let fired = vec![false; composite.events.len()];
        let lengths = vec![None; composite.events.len()];
        Self {
            composite,
            fired,
            lengths,
        }
    }

    /// From the start again.
    pub fn rewind(&mut self) {
        self.fired.iter_mut().for_each(|f| *f = false);
    }

    /// Each event's length, once it fired.
    pub fn lengths(&self) -> &[Option<f32>] {
        &self.lengths
    }

    /// Every event fired.
    pub fn all_fired(&self) -> bool {
        self.fired.iter().all(|f| *f)
    }

    /// The events due at `elapsed` and not fired: their indices.
    pub fn due(&self, elapsed: f32) -> Vec<usize> {
        self.composite
            .events
            .iter()
            .enumerate()
            .filter(|(i, e)| !self.fired.get(*i).copied().unwrap_or(true) && e.start <= elapsed)
            .map(|(i, _)| i)
            .collect()
    }
}

/// The dummy point a role's effect stands at.
pub const fn role_point(role: SkillRole) -> AttachPoint {
    match role {
        SkillRole::CasterOverhead | SkillRole::TargetOverhead => AttachPoint::Overhead,
        SkillRole::CasterBody
        | SkillRole::TargetBody
        | SkillRole::Projectile1
        | SkillRole::Projectile2 => AttachPoint::Body,
    }
}

/// The target's foot for a caster at `foot` facing `facing`, `distance`
/// along it.
pub fn target_xy(foot: [f32; 3], facing: [f32; 2], distance: f32) -> [f32; 2] {
    [
        foot[0] + facing[0] * distance,
        foot[1] + facing[1] * distance,
    ]
}

impl Live {
    /// The skill play's status: playing while an event is due or a ghost of
    /// it lives.
    pub(super) fn skill_status(&self) -> PlayStatus {
        let Some(current) = self.viewer.current.as_ref() else {
            return PlayStatus::Idle;
        };
        let live = current
            .ghosts
            .iter()
            .any(|&id| self.ghosts.get(id).is_some());
        let pending = self.viewer.skill.as_ref().is_some_and(|s| !s.all_fired());
        if live || pending {
            PlayStatus::Playing
        } else {
            PlayStatus::Ended
        }
    }

    /// Stands the target for the skill play (none without a target side).
    pub(super) fn skill_stage(&mut self, inner: &Inner) {
        let (Some(foot), Some(plan)) = (self.viewer.foot, self.viewer.skill.as_ref()) else {
            return;
        };
        let height = |x: f32, y: f32| {
            inner.pick.as_deref().map_or(foot[2], |pick| {
                pick.altitude(MapPoint::new(x, y, 0), ALTITUDE_RADIUS)
            })
        };
        let composite = &plan.composite;
        let facing = if composite.target || composite.area_point {
            flattest_heading(foot, composite.distance, height)
        } else {
            self.viewer.facing()
        };
        self.viewer.heading = Some(facing);
        self.viewer.target_foot = composite.target.then(|| {
            let [x, y] = target_xy(foot, facing, composite.distance);
            [x, y, height(x, y)]
        });
        let point = composite.area_point.then(|| {
            let [x, y] = target_xy(foot, facing, composite.distance);
            [x, y, height(x, y)]
        });
        self.viewer.area_point = point;
        let centre = self.viewer.target_foot.or(point).unwrap_or(foot);
        self.viewer.ring = ring_triangles(centre, composite.aoe_range, height);
    }

    /// The skill play's frame: the due events fire; once all ended, a loop
    /// starts it again after [`SKILL_LOOP_PAUSE`].
    #[allow(clippy::too_many_lines, reason = "one play pass")]
    pub(super) fn skill_frame(&mut self, inner: &Inner, dt: f32) {
        let status = self.skill_status();
        let Some(foot) = self.viewer.foot else {
            return;
        };
        let Some(current) = self.viewer.current.as_mut() else {
            return;
        };
        if status == PlayStatus::Ended {
            current.since_end += dt;
            if current.request.looping && current.since_end >= SKILL_LOOP_PAUSE {
                current.since_end = 0.0;
                current.elapsed = 0.0;
                current.ghosts.clear();
                if let Some(plan) = self.viewer.skill.as_mut() {
                    plan.rewind();
                }
            }
            return;
        }
        let elapsed = current.elapsed;
        let facing = self.viewer.facing();
        let Some(plan) = self.viewer.skill.as_ref() else {
            return;
        };
        let due: Vec<_> = plan
            .due(elapsed)
            .into_iter()
            .filter_map(|i| Some((i, *plan.composite.events.get(i)?)))
            .collect();
        let flight = plan.composite.flight;
        let target = self.viewer.target_foot;
        for (i, event) in due {
            let mut length = None;
            let file = super::super::effects::effect_table()
                .and_then(|t| t.file(event.effect, self.content_tame));
            let fired = match file {
                None => true,
                Some(file) => match self.effect_model(inner, file) {
                    EffectLoad::Loading => false,
                    EffectLoad::Done(None) => true,
                    EffectLoad::Done(Some(model)) => {
                        length = Some(if event.role.holder() == Holder::Flight {
                            flight
                        } else {
                            model.length
                        });
                        let id = match event.role.holder() {
                            Holder::Caster | Holder::Target => {
                                let (at, facing) = match (event.role.holder(), target) {
                                    (Holder::Target, Some(t)) => (t, [-facing[0], -facing[1]]),
                                    _ => (foot, facing),
                                };
                                let point = if model.skeleton_class_flags & SKELETON_UPRIGHT != 0 {
                                    AttachPoint::Ground
                                } else {
                                    role_point(event.role)
                                };
                                let id = self.ghosts.create(
                                    file,
                                    point.at(at, facing),
                                    DURATION_SEQUENCE,
                                    model.sequence.as_ref(),
                                    model.length,
                                );
                                if model.skeleton_class_flags & SKELETON_TURNED != 0 {
                                    self.ghosts.set_direction(id, facing);
                                }
                                Some(id)
                            }
                            Holder::Flight => {
                                let to = target.unwrap_or(foot);
                                let start = AttachPoint::Launch.at(foot, facing);
                                let end = [to[0], to[1], to[2] - TARGET_LIFT];
                                let line = [[start[0], start[1], 0.0], [end[0], end[1], 0.0]];
                                Projectile::launch(start, end, flight, &line).and_then(
                                    |mut projectile| {
                                        if !projectile.advance(elapsed - event.start) {
                                            return None;
                                        }
                                        let id = self.ghosts.create_placed(
                                            file,
                                            projectile.frame(),
                                            model.projectile_sequence.as_ref(),
                                        );
                                        self.projectiles.push((id, projectile));
                                        Some(id)
                                    },
                                )
                            }
                        };
                        if let (Some(id), Some(current)) = (id, self.viewer.current.as_mut()) {
                            current.ghosts.push(id);
                        }
                        true
                    }
                },
            };
            if fired && let Some(plan) = self.viewer.skill.as_mut() {
                if let Some(flag) = plan.fired.get_mut(i) {
                    *flag = true;
                }
                if let (Some(slot), Some(length)) = (plan.lengths.get_mut(i), length) {
                    *slot = Some(length);
                }
            }
        }
    }
}
