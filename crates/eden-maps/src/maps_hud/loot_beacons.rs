//! GWToolbox's Loot Beacons in the world.
//! Each ground item (`crate::agent_view::api::loot_drops`) the rules pick
//! (`eden_client::loot_beacons::classify`: the name rules on its decoded
//! name, then its trader price, `eden_session::trader_quotes` `loot_value`, looked
//! up only while a value tier is on, then its rarity) stands in a beam
//! facing the camera (`EmitBeamQuad`) with two rings pulsing on the ground under it, the ring
//! sprite (`kRingTextureFileId`) draped on the highest surface at each
//! point ([`super::ribbon::highest`], `TerrainDrape::SurfaceZ`). A drop's
//! drape is resolved once (items do not move), at most
//! [`MAX_BUILDS_PER_FRAME`] a frame; one not yet draped waits. Beacons
//! farther than the compass range from the camera's look-at target are not
//! drawn. The names decode through the string service, only while a name
//! rule exists (GWToolbox: `AsyncDecodeStr` only with compiled rules).
//! Both batches are depth tested (GWToolbox: "Static depth keeps
//! walls/props occluding overlays").
//!
//! Source: GWToolbox++
//! `GWToolboxdll/Modules/LootBeaconsModule.cpp` (d67747b9b).

use std::collections::HashMap;

#[cfg(test)]
use eden_client::loot_beacons::RING_TEXTURE_FILE_ID;
use eden_client::loot_beacons::{
    self, COMPASS_RANGE, DIMMED, Drape, LootBeaconPrefs, LootDrop, MAX_BUILDS_PER_FRAME, NameRule,
};
use eden_client::pick::MapPick;
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_pathing::{MapPoint, PathMap};
use eden_render::scene::particles::ParticleVertex;
use eden_ui::game::Resources;
use eden_ui::game::strings::{StringState, plain_text};

/// The rings are drawn this far above their drape (game up is −z), in place of
/// GWToolbox's depth bias (`SLOPESCALEDEPTHBIAS` −1.5), which Eden's particle
/// batches do not have.
pub const RING_LIFT: f32 = 2.0;

/// The beacons' drapes, names and this frame's vertices.
#[derive(Debug, Default)]
pub struct LootBeacons {
    /// The name rules' list as last compiled, and the rules.
    rows: Vec<Vec<String>>,
    rules: Vec<NameRule>,
    /// Each drop's drape (`Beacon::field`, `ring_cached`).
    drapes: HashMap<u32, Drape>,
    /// Each drop's coded name submitted for decoding, and its handle.
    names: HashMap<u32, (WireText, WireHandle)>,
    /// …and the decoded text (`OnItemNameDecoded`).
    decoded: HashMap<u32, String>,
    /// This frame's trader prices by drop (`GetPriceByItem`), for the
    /// gold-value rule.
    pub prices: HashMap<u32, u32>,
    beams: Vec<ParticleVertex>,
    rings: Vec<ParticleVertex>,
    /// The pulse's clock (`TIMER_INIT`), from the first frame.
    epoch: Option<std::time::Instant>,
}

impl LootBeacons {
    /// The pulse's clock, ms.
    fn now_ms(&mut self) -> u64 {
        let epoch = *self.epoch.get_or_insert_with(std::time::Instant::now);
        u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// `CompileNameBeacons` when the list changed (`name_beacons_dirty`).
    pub fn set_rows(&mut self, rows: &[Vec<String>]) {
        if self.rows != rows {
            self.rows = rows.to_vec();
            self.rules = loot_beacons::name_rules(rows).0;
        }
    }

    /// `ProcessItemAgent`'s `AsyncDecodeStr`: each drop's coded name
    /// submitted once (again when it changes), its text read when it lands;
    /// with the module off or no name rule, every handle is released.
    pub fn decode(
        &mut self,
        on: bool,
        drops: &[(LootDrop, Option<WireText>)],
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let wanted = on && !self.rules.is_empty();
        self.names.retain(|agent, (wire, handle)| {
            let keep = wanted
                && drops
                    .iter()
                    .any(|(d, name)| d.agent == *agent && name.as_ref() == Some(&*wire));
            if !keep {
                service.release(*handle);
            }
            keep
        });
        if wanted {
            for (d, name) in drops {
                let Some(name) = name else {
                    continue;
                };
                self.names
                    .entry(d.agent)
                    .or_insert_with(|| (name.clone(), service.submit_wire(name.clone())));
            }
        }
        let names = &self.names;
        self.decoded.retain(|agent, _| names.contains_key(agent));
        for (agent, (_, handle)) in names {
            if self.decoded.contains_key(agent) {
                continue;
            }
            match res.strings().get(StringKey::Wire(*handle)) {
                StringState::Pending => {}
                StringState::Ready(text) => {
                    self.decoded.insert(*agent, plain_text(&text));
                }
                StringState::Failed(_) => {
                    self.decoded.insert(*agent, String::new());
                }
            }
        }
    }

    /// One frame (`DrawInWorld`): the beams and the rings of `drops` at
    /// `now_ms`, draped on `pick` and `map`, for the camera at `eye` looking
    /// at `target`. Off, without drops or without a pick: nothing, and the
    /// drapes are dropped.
    pub fn frame(
        &mut self,
        prefs: LootBeaconPrefs,
        (drops, now_ms): (&[(LootDrop, Option<WireText>)], u64),
        (pick, map): (Option<&MapPick>, Option<&PathMap>),
        camera: Option<([f32; 3], [f32; 3])>,
    ) -> (&[ParticleVertex], &[ParticleVertex]) {
        self.beams.clear();
        self.rings.clear();
        let Some(pick) = pick.filter(|_| prefs.enabled && !drops.is_empty()) else {
            self.drapes.clear();
            return (&self.beams, &self.rings);
        };
        self.drapes
            .retain(|agent, _| drops.iter().any(|(d, _)| d.agent == *agent));
        let Some((eye, target)) = camera else {
            return (&self.beams, &self.rings);
        };
        let right = loot_beacons::camera_right(eye, target);
        let (r_outer, r_inner) = loot_beacons::ring_radii(now_ms);
        #[allow(clippy::cast_precision_loss, reason = "10..=2000")]
        let height = prefs.beam_height as f32;
        let mut builds = 0;
        for (d, _) in drops {
            let name = self.decoded.get(&d.agent).map(String::as_str);
            let price = self.prices.get(&d.agent).copied();
            let picked = loot_beacons::classify(&prefs, &self.rules, d, (name, price));
            let Some(beacon) = picked else {
                continue;
            };
            if (d.pos[0] - target[0]).hypot(d.pos[1] - target[1]) > COMPASS_RANGE {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = self.drapes.entry(d.agent) {
                if builds >= MAX_BUILDS_PER_FRAME {
                    continue;
                }
                builds = builds.saturating_add(1);
                slot.insert(Drape::build(d.pos, d.z, |p| {
                    super::ribbon::highest(map, pick, MapPoint::new(p[0], p[1], d.plane))
                }));
            }
            let Some(drape) = self.drapes.get(&d.agent) else {
                continue;
            };
            let alpha = if beacon.dimmed { DIMMED } else { 1.0 };
            // The item's own height; Eden's ground height under it, else the drape's.
            let ground = if d.z == 0.0 {
                drape.sample(d.pos[0], d.pos[1])
            } else {
                d.z
            };
            let beam = loot_beacons::beam(d.pos, ground, right, (beacon.argb, alpha), height);
            self.beams
                .extend(beam.into_iter().map(|(position, colour)| ParticleVertex {
                    position,
                    colour,
                    uv: [0.0, 0.0],
                }));
            let colour = loot_beacons::with_alpha(beacon.argb, alpha);
            for r in [r_outer, r_inner] {
                self.rings
                    .extend(drape.ring(r).map(|([x, y, z], uv)| ParticleVertex {
                        position: [x, y, z - RING_LIFT],
                        colour,
                        uv,
                    }));
            }
        }
        (&self.beams, &self.rings)
    }
}

impl super::MapsHud {
    /// The beacons' per-frame feed (`crate::map_view`'s world draw, after
    /// [`Self::feed_ribbon`]): this frame's `drops` (read only with the module
    /// on) named, classified, draped on `pick` and drawn for the camera; the
    /// beams and rings, for the agent view.
    pub fn feed_loot(
        &mut self,
        drops: impl FnOnce() -> Vec<(LootDrop, Option<WireText>)>,
        pick: Option<&MapPick>,
        view: Option<&eden_base::world_types::TagView>,
        res: &mut Resources,
        service: &mut StringService,
    ) -> (&[ParticleVertex], &[ParticleVertex]) {
        let prefs = self.prefs.loot_beacons;
        let drops = if prefs.enabled { drops() } else { Vec::new() };
        self.loot_beacons
            .decode(prefs.enabled, &drops, res, service);
        let switches = self.loot_prices;
        self.loot_beacons.prices = if prefs.prices_wanted() {
            let quotes = eden_session::trader_quotes::service();
            drops
                .iter()
                .filter_map(|(d, _)| Some((d.agent, quotes.loot_value(d.quote?, switches)?)))
                .collect()
        } else {
            HashMap::new()
        };
        let now_ms = self.loot_beacons.now_ms();
        let camera = view.map(|v| (v.camera.eye, v.camera.target));
        self.loot_beacons.frame(
            prefs,
            (&drops, now_ms),
            (pick, self.quest_route.navmesh_map()),
            camera,
        )
    }
}

#[cfg(test)]
mod tests;
