//! The client's character shadows (`eden_client::agent_shadow`)
//! in Eden's world, when its dynamic sun
//! shadow is off (`EDEN_SHADOWS=baked|off`, the map list's shadow row): each
//! frame the drawn livings near the camera, under the imported Shadow quality
//! (`enum_pref::SHADOW_QUALITY`), become blobs and accurate silhouettes for
//! `eden_render::agent_shadow`.
//!
//! **Which agents** cast a shadow: every
//! living (a character; never a gadget, an item or a ghost) whose model is
//! not geometry class `0x20` and whose status word lacks `0x1000`.
//! Eden shadows the drawn livings.
//!
//! The quality: the Options window's (`apply_shadow_quality`) in a window;
//! `EDEN_SHADOW_QUALITY=0..4` for a headless shot, else Eden's pref default.

use std::collections::BTreeSet;
use std::time::Instant;

use eden_client::agent_model::{AgentFrame, AgentKind};
use eden_client::agent_shadow::{
    AgentShadows, BLOB_TEXTURE_FILE, ShadowAgent, ShadowQuality, ShadowShape, SunSlant,
    accurate_eligible, blob_radius,
};
use eden_render::agent_shadow::{AgentShadow, AgentShadowShape, Silhouette};

use super::inner_of;
use super::{GHOST_ID_BASE, Inner, LINK_COUNT, Live, link_agent_id};

/// A headless shot's quality, `0..=4` (the Options combo's values).
const QUALITY_ENV: &str = "EDEN_SHADOW_QUALITY";
/// The model's geometry class flags `& 0x20`: the shadow render skips the model.
const GEOMETRY_NO_SHADOW: u32 = 0x20;
/// Status bit `0x1000`: no shadow.
const STATUS_NO_SHADOW: u32 = 0x1000;

/// The shadows' per-session state.
#[derive(Debug, Default)]
pub(super) struct ShadowFeed {
    shadows: AgentShadows,
    /// This frame's drawn livings ([`Live::note_shadow_livings`]).
    livings: BTreeSet<u32>,
    /// The Options window's quality, once a window has handed it over.
    quality: Option<u32>,
    /// The blob image went to the surface.
    image: bool,
    last: Option<Instant>,
    /// The quality, most shadows drawn and their accurate share last
    /// reported: a line on a new quality or a new most.
    reported: Option<(ShadowQuality, usize, usize)>,
}

/// The Options window's Shadow quality (enum pref 4), each frame.
pub fn apply_shadow_quality(content: Option<&crate::map_load::content::MapContent>, quality: u32) {
    let Some(inner) = inner_of(content) else {
        return;
    };
    inner.live.borrow_mut().shadow_feed.quality = Some(quality);
}

/// The quality in force: the window's, else [`QUALITY_ENV`], else Eden's
/// pref default.
fn quality(feed: &ShadowFeed) -> ShadowQuality {
    let value = feed.quality.unwrap_or_else(|| {
        eden_render::switches::var(QUALITY_ENV)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or_else(|| {
                eden_client::options::OptionsPrefs::new().get(eden_client::options::PrefId::Enum(
                    eden_client::options::enum_pref::SHADOW_QUALITY,
                ))
            })
    });
    ShadowQuality::from_pref(value).unwrap_or(ShadowQuality::Ultra)
}

impl Live {
    /// The drawn livings of this frame's `frames`: not a ground item, not a
    /// gadget (`drawn_gadgets`).
    pub(super) fn note_shadow_livings(&mut self, frames: &[AgentFrame]) {
        let gadgets: BTreeSet<u32> = self.gadgets.iter().map(|&(id, _)| id).collect();
        self.shadow_feed.livings = frames
            .iter()
            .filter(|f| !matches!(f.kind, AgentKind::GroundItem(_)))
            .map(|f| f.agent_id)
            .filter(|id| *id < GHOST_ID_BASE && !gadgets.contains(id))
            .collect();
    }

    /// This frame's character shadows to `renderer`; none while the dynamic
    /// sun shadow draws and shadows the agents itself.
    #[allow(clippy::too_many_lines, reason = "one frame of every agent shadow")]
    pub(super) fn agent_shadows_frame(
        &mut self,
        inner: &Inner,
        content: &crate::map_load::content::MapContent,
        renderer: &mut impl eden_mapdraw::map_surface::MapSurface,
    ) {
        if renderer.agents_cast() {
            renderer.set_agent_shadows(&[], &[], 0);
            return;
        }
        if !self.shadow_feed.image {
            self.shadow_feed.image = true;
            match inner.loader.load_texture(BLOB_TEXTURE_FILE) {
                Some(texture) => {
                    if let Err(error) = renderer.set_agent_shadow_image(
                        texture.width(),
                        texture.height(),
                        texture.pixels(),
                    ) {
                        eden_base::report(&format_args!(
                            "agent shadows: {BLOB_TEXTURE_FILE}: {error}"
                        ));
                    }
                }
                None => eden_base::report(&format_args!(
                    "agent shadows: {BLOB_TEXTURE_FILE} will not decode"
                )),
            }
        }
        let now = Instant::now();
        let dt = self
            .shadow_feed
            .last
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        let quality = quality(&self.shadow_feed);
        let player = self.player_id();
        let at = player
            .and_then(|id| self.world.placement(id))
            .map(|(p, _)| [p.position[0], p.position[1]]);
        let zoned = content
            .light_zones
            .as_ref()
            .zip(at)
            .and_then(|(zones, at)| zones.at(at));
        let Some(light) = zoned.or(content.terrain_light) else {
            renderer.set_agent_shadows(&[], &[], 0);
            return;
        };
        let slant = SunSlant::from_direction(light.sun_direction);
        let eye = self.camera_view.map(|c| c.eye);
        let agents: Vec<ShadowAgent> = self
            .shadow_feed
            .livings
            .iter()
            .filter_map(|&id| {
                let (placement, index) = self.world.placement(id)?;
                let model = self.world.model(index)?;
                if model.geometry_class_flags() & GEOMETRY_NO_SHADOW != 0
                    || self.world.status_word(id) & STATUS_NO_SHADOW != 0
                {
                    return None;
                }
                let position = placement.position;
                let scale = placement.scale;
                let distance = eye.map_or(0.0, |e| {
                    let [x, y, z] = position;
                    ((e[0] - x).powi(2) + (e[1] - y).powi(2) + (e[2] - z).powi(2)).sqrt()
                });
                // The shadow's creation takes the model's bounding cylinder 0.
                let created = model.link_cylinder();
                let extent = self
                    .drawn_poses
                    .get(&id)
                    .map_or((0.0, 0.0), |pose| posed_extent(position, pose.bounds));
                Some(ShadowAgent {
                    id,
                    position,
                    plane: self.planes.get(&id).copied().unwrap_or(0),
                    camera_distance: distance,
                    blob_radius: blob_radius(model.pick_cylinder().radius, scale),
                    eligible: accurate_eligible(
                        created.radius,
                        created.top - created.bottom,
                        scale,
                    ),
                    extent,
                    viewpoint: Some(id) == player,
                })
            })
            .collect();
        let draws = self
            .shadow_feed
            .shadows
            .frame(quality, dt, &agents, (&light, slant));
        let side = quality.pool().map_or(0, |pool| pool.side);
        let mut shadows = Vec::with_capacity(draws.len());
        let mut silhouettes = Vec::new();
        for draw in draws {
            let [x, y, _] = draw.position;
            let shape = match draw.shape {
                ShadowShape::Blob { radius } => AgentShadowShape::Blob { radius },
                ShadowShape::Accurate { rect, slot, .. } => {
                    let Ok(tile) = u32::try_from(slot) else {
                        continue;
                    };
                    silhouettes.push(Silhouette {
                        tile,
                        parts: self.silhouette_parts(draw.agent),
                        feet: draw.position,
                        rect,
                        cot: slant.cot,
                    });
                    AgentShadowShape::Accurate { rect, tile }
                }
            };
            shadows.push(AgentShadow {
                centre: [x, y],
                plane: draw.plane,
                colour: draw.colour,
                shape,
            });
        }
        // A line on a new quality or a new most drawn: bounded by the agents.
        let counts = (quality, shadows.len(), silhouettes.len());
        let new = self
            .shadow_feed
            .reported
            .is_none_or(|(q, most, _)| q != quality || counts.1 > most);
        if new {
            self.shadow_feed.reported = Some(counts);
            eden_base::report(&format_args!(
                "agent shadows: {quality:?}, {} drawn ({} accurate) of {} livings; viewpoint \
                 at {at:?}",
                counts.1,
                counts.2,
                self.shadow_feed.livings.len()
            ));
        }
        renderer.set_agent_shadows(&shadows, &silhouettes, side);
    }

    /// The agent's own parts and its linked items' (the copy walks the links;
    /// auras, which are ghosts here, are left out).
    fn silhouette_parts(&self, agent: u32) -> Vec<eden_render::PartId> {
        let links = (0..LINK_COUNT).filter_map(|link| link_agent_id(agent, link));
        std::iter::once(agent)
            .chain(links)
            .flat_map(|id| self.layer.parts_of(id))
            .map(|(_, part)| part)
            .collect()
    }
}

/// The posed box's reach about the feet: the farthest corner's horizontal
/// distance, and the height of its top over them (up is `−Z`).
/// The accurate size update takes the bones' spheres:
/// Assumed: the box is their hull.
fn posed_extent(feet: [f32; 3], (min, max): ([f32; 3], [f32; 3])) -> (f32, f32) {
    let [x, y, z] = feet;
    let dx = (min[0] - x).abs().max((max[0] - x).abs());
    let dy = (min[1] - y).abs().max((max[1] - y).abs());
    (dx.hypot(dy), (z - min[2]).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::posed_extent;

    #[test]
    fn the_extent_is_the_far_corner_and_the_top() {
        let (r, h) = posed_extent([10.0, 0.0, 0.0], ([0.0, -3.0, -120.0], [14.0, 4.0, 1.0]));
        assert!((r - 10.0_f32.hypot(4.0)).abs() < 1e-5);
        assert_eq!(h, 120.0);
    }
}
