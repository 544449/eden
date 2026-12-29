//! GWToolbox's Skill Range Rings on the
//! ground. While a skill's tip shows (`WorldUi::ring_skill`, GWCA
//! `GetHoveredSkill`), each of its rings (`eden_client::skill_rings::specs`)
//! is a band around the player, or around the current target for a targeted
//! spell's AoE with "Show AoE ring at your current target", draped on the
//! ground: each vertex on the walkable surface nearest the anchor's height
//! (`ribbon::surface`, GWToolbox's `TerrainDrape::SurfaceZ` preferring the
//! anchor's plane), the anchor's height where none answers, lifted by
//! `z_lift` (game up is −z). The bands are re-draped only when the skill, the
//! settings or an anchor (by more than [`ANCHOR_EPSILON`]) change
//! (`DrawInWorld`'s rebuild test); each frame they fade with the distance
//! from the camera's look-at target past `fog_factor` of the render distance
//! (`drape::fade`) and are handed to the agent view beside the quest ribbon,
//! always depth tested (`agent_view::overlays::overlay_batches`; GWToolbox `SetupPipeline(
//! device, true, ...)`: "Static depth keeps walls/props occluding overlays",
//! though its settings text still says the In-game rendering setting rules).
//!
//! Source: GWToolbox++
//! `GWToolboxdll/Modules/SkillRangeRingsModule.cpp` (d67747b9b, MIT). GWCA
//! names are labels only (the hovered skill is Eden's own tip sources).

use eden_client::pick::MapPick;
use eden_client::quest_path::drape::{self, LineStyle, LineView};
use eden_client::skill::SkillRecord;
use eden_client::skill_rings::{self, FOG_FACTOR, RingKind, SkillRingPrefs};
use eden_pathing::{MapPoint, PathMap};
use eden_render::scene::particles::ParticleVertex;

/// `kAnchorMoveEpsilon`: an anchor moving less is not re-draped.
const ANCHOR_EPSILON: f32 = 1.0;

/// What the bands were last draped for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Built {
    skill: u32,
    prefs: SkillRingPrefs,
    me: [f32; 3],
    target: Option<[f32; 3]>,
}

impl Built {
    /// The same skill and settings, and no anchor moved.
    fn holds(&self, other: &Self) -> bool {
        let near = |a: [f32; 3], b: [f32; 3]| {
            (a[0] - b[0]).abs() <= ANCHOR_EPSILON && (a[1] - b[1]).abs() <= ANCHOR_EPSILON
        };
        self.skill == other.skill
            && self.prefs == other.prefs
            && near(self.me, other.me)
            && match (self.target, other.target) {
                (None, None) => true,
                (Some(a), Some(b)) => near(a, b),
                _ => false,
            }
    }
}

/// The draped bands and this frame's vertices.
#[derive(Debug, Default)]
pub struct SkillRings {
    built: Option<Built>,
    /// Triangle-list positions, each with its ring's colour.
    bands: Vec<([f32; 3], RingKind)>,
    vertices: Vec<ParticleVertex>,
}

impl SkillRings {
    /// One frame: the rings of `skill` (the hovered one) around `me` (the
    /// controlled agent's drawn position) and `target` (the current
    /// target's, not the player's), draped on `pick` and `map`, faded for
    /// `view`. Off, without a skill, a player or a pick: nothing.
    pub fn frame(
        &mut self,
        prefs: SkillRingPrefs,
        skill: Option<&SkillRecord>,
        (me, target): (Option<[f32; 3]>, Option<[f32; 3]>),
        (pick, map): (Option<&MapPick>, Option<&PathMap>),
        view: Option<&LineView>,
    ) -> &[ParticleVertex] {
        self.vertices.clear();
        let (Some(skill), Some(me), Some(pick)) = (skill.filter(|_| prefs.enabled), me, pick)
        else {
            self.built = None;
            self.bands.clear();
            return &self.vertices;
        };
        let key = Built {
            skill: skill.id.0,
            prefs,
            me,
            target: target.filter(|_| prefs.at_target),
        };
        if !self.built.is_some_and(|b| b.holds(&key)) {
            self.drape(&key, skill, pick, map);
            self.built = Some(key);
        }
        let Some(view) = view else {
            return &self.vertices;
        };
        #[allow(clippy::cast_precision_loss, reason = "a distance under 2^24")]
        let style = LineStyle {
            thickness_px: 0.0,
            dotted: false,
            max_distance: prefs.max_distance as f32,
            fog_factor: FOG_FACTOR,
        };
        let dist = |p: [f32; 3]| {
            let t = view.target;
            ((p[0] - t[0]).powi(2) + (p[1] - t[1]).powi(2) + (p[2] - t[2]).powi(2)).sqrt()
        };
        for tri in self.bands.as_chunks::<3>().0 {
            // The shader discards at the far limit: a triangle wholly past it is not drawn.
            if tri.iter().all(|(p, _)| dist(*p) >= style.max_distance) {
                continue;
            }
            self.vertices.extend(tri.iter().map(|&(position, kind)| {
                let f = drape::fade(dist(position), &style);
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a byte times a factor in 0..=1"
                )]
                let colour = prefs.rgba(kind).map(|c| (f32::from(c) * f).round() as u8);
                ParticleVertex {
                    position,
                    colour,
                    uv: [0.0, 0.0],
                }
            }));
        }
        &self.vertices
    }

    /// `DrawInWorld`'s rebuild: each ring's band around its anchor.
    fn drape(&mut self, key: &Built, skill: &SkillRecord, pick: &MapPick, map: Option<&PathMap>) {
        self.bands.clear();
        #[allow(clippy::cast_precision_loss, reason = "4..=200 and 0..=200")]
        let (thickness, lift) = (key.prefs.thickness as f32, key.prefs.lift as f32);
        for spec in skill_rings::specs(skill) {
            let anchor = key.target.filter(|_| spec.at_target).unwrap_or(key.me);
            let ground = |p: [f32; 2]| {
                let at = MapPoint::new(p[0], p[1], 0);
                super::ribbon::surface(map, pick, at, Some(anchor[2])).unwrap_or(anchor[2]) - lift
            };
            let band = skill_rings::band([anchor[0], anchor[1]], spec.radius, thickness, ground);
            self.bands.extend(band.into_iter().map(|p| (p, spec.kind)));
        }
    }
}

#[cfg(test)]
mod tests;
