//! GWToolbox's Danger Rings on the ground.
//! Each active AoE effect (`crate::world_ui` `danger_effects`: the tracker's,
//! in its side's colour) is a filled disc (`eden_client::danger_rings::disc`)
//! draped on the highest surface at each point ([`super::ribbon::highest`],
//! GWToolbox's `TerrainDrape::SurfaceZ`), lifted by `z_lift` (game up is −z).
//! A disc is draped once per effect and again only when its range or the
//! thickness / lift change (`meshes_dirty`), at most
//! [`MAX_BUILDS_PER_FRAME`] per frame; a disc not yet draped waits. Each
//! frame its colour takes the effect's envelope (fade in, fade out, pulse:
//! `AlphaEnvelope`) and fades with the distance from the camera's look-at
//! target over the render distance (`fog_factor` 1.0, `drape::fade`), and
//! the triangles go to the agent view beside the quest ribbon, always depth
//! tested (`agent_view::overlays::overlay_batches`; GWToolbox `SetupPipeline(device, true,
//! ...)`: "Static depth keeps walls/props occluding overlays", though its
//! settings text still says the In-game rendering setting rules).
//!
//! Source: GWToolbox++
//! `GWToolboxdll/Modules/DangerRingsModule.cpp` (d67747b9b).

use std::collections::HashMap;

use eden_client::danger_rings::{
    self, DangerEffect, DangerRingPrefs, FOG_FACTOR, MAX_BUILDS_PER_FRAME,
};
use eden_client::pick::MapPick;
use eden_client::quest_path::drape::{self, LineStyle, LineView};
use eden_pathing::{MapPoint, PathMap};
use eden_render::scene::particles::ParticleVertex;

/// One effect's draped disc (`RingMesh`).
#[derive(Debug)]
struct Mesh {
    /// The range it was draped for (`built_range`).
    range: f32,
    /// …and the thickness and lift.
    shape: (u32, u32),
    /// Triangle-list positions, `true` on the rim.
    tris: Vec<([f32; 3], bool)>,
}

/// The draped discs and this frame's vertices.
#[derive(Debug, Default)]
pub struct DangerRings {
    meshes: HashMap<u64, Mesh>,
    vertices: Vec<ParticleVertex>,
}

impl DangerRings {
    /// One frame (`DrawInWorld`): the discs of `effects` read at `now` (ms),
    /// draped on `pick` and `map`, faded for `view`. Off, without effects or
    /// without a pick: nothing, and the discs are dropped.
    pub fn frame(
        &mut self,
        prefs: DangerRingPrefs,
        (effects, now): (&[DangerEffect], u64),
        (pick, map): (Option<&MapPick>, Option<&PathMap>),
        view: Option<&LineView>,
    ) -> &[ParticleVertex] {
        self.vertices.clear();
        let Some(pick) = pick.filter(|_| prefs.enabled && !effects.is_empty()) else {
            self.meshes.clear();
            return &self.vertices;
        };
        self.meshes
            .retain(|uid, _| effects.iter().any(|e| e.uid == *uid));
        let shape = (prefs.thickness, prefs.lift);
        #[allow(clippy::cast_precision_loss, reason = "under an hour of ms")]
        let t_seconds = (now % 3_600_000) as f32 / 1000.0;
        #[allow(clippy::cast_precision_loss, reason = "a distance under 2^24")]
        let style = LineStyle {
            thickness_px: 0.0,
            dotted: false,
            max_distance: prefs.max_distance as f32,
            fog_factor: FOG_FACTOR,
        };
        let mut builds = 0;
        for effect in effects {
            let needs_mesh = self
                .meshes
                .get(&effect.uid)
                .is_none_or(|m| m.range.to_bits() != effect.range.to_bits() || m.shape != shape);
            if needs_mesh {
                if builds >= MAX_BUILDS_PER_FRAME {
                    continue;
                }
                let tris = drape_disc(effect, prefs, pick, map);
                self.meshes.insert(
                    effect.uid,
                    Mesh {
                        range: effect.range,
                        shape,
                        tris,
                    },
                );
                builds = builds.saturating_add(1);
            }
            let env = danger_rings::envelope(
                effect.elapsed_ms,
                effect.duration_ms,
                t_seconds,
                prefs.pulse_centihz,
            );
            let (Some(view), Some(mesh)) = (view, self.meshes.get(&effect.uid)) else {
                continue;
            };
            if env <= 0.0 {
                continue;
            }
            let dist = |p: [f32; 3]| {
                let t = view.target;
                ((p[0] - t[0]).powi(2) + (p[1] - t[1]).powi(2) + (p[2] - t[2]).powi(2)).sqrt()
            };
            let [rim, fill] = [true, false].map(|r| prefs.rgba(effect.argb, r));
            for tri in mesh.tris.as_chunks::<3>().0 {
                // The shader discards at the far limit: a triangle wholly past it is not drawn.
                if tri.iter().all(|(p, _)| dist(*p) >= style.max_distance) {
                    continue;
                }
                self.vertices.extend(tri.iter().map(|&(position, is_rim)| {
                    let f = env * drape::fade(dist(position), &style);
                    let base = if is_rim { rim } else { fill };
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "a byte times a factor in 0..=1"
                    )]
                    let colour = base.map(|c| (f32::from(c) * f).round() as u8);
                    ParticleVertex {
                        position,
                        colour,
                        uv: [0.0, 0.0],
                    }
                }));
            }
        }
        &self.vertices
    }
}

/// `BuildRingMesh`: `effect`'s disc, each point on the highest surface there
/// (the centre's where none answers, 0 without that: `SurfaceZ`'s "no
/// data"), lifted by `z_lift`.
fn drape_disc(
    effect: &DangerEffect,
    prefs: DangerRingPrefs,
    pick: &MapPick,
    map: Option<&PathMap>,
) -> Vec<([f32; 3], bool)> {
    #[allow(clippy::cast_precision_loss, reason = "5..=500 and 0..=200")]
    let (thickness, lift) = (prefs.thickness as f32, prefs.lift as f32);
    let at = |p: [f32; 2]| MapPoint::new(p[0], p[1], effect.plane);
    let centre = super::ribbon::highest(map, pick, at(effect.pos)).unwrap_or(0.0);
    let ground = |p: [f32; 2]| super::ribbon::highest(map, pick, at(p)).unwrap_or(centre) - lift;
    danger_rings::disc(effect.pos, effect.range, thickness, ground)
}

#[cfg(test)]
mod tests;
