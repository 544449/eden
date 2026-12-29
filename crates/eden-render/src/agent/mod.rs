//! Agents in the world scene: each model uploaded once, each agent an
//! instance of it, each part posed every frame by a palette.
//!
//! The mechanism is [`Scene`]'s own, the one map props use: [`Scene::load`] uploads a part, [`Scene::load_instance`] draws the same
//! device buffers again under its own handle, and [`Scene::set_posed`] gives a
//! part its world-space palette and moves its box so it culls where it
//! stands. This module is the bookkeeping over it: which parts are whose, and
//! agents coming and going.
//!
//! # Renderer-neutral in, and nothing asset-shaped
//!
//! A part arrives as [`PartGeometry`] and [`PartAppearance`], whose only
//! `eden-assets` type is `MeshDesc`. A pose arrives as
//! one [`PaletteMatrix`] list per part and a box: a skinned agent has one
//! matrix per vertex group, a rigid one a single matrix (`mesh.vert` clamps
//! every vertex to the last group). Animation, placement and model choice are
//! `eden-client`'s (`agent_model`); nothing here knows what an agent is.
//!
//! # Hidden, not removed
//!
//! [`Scene`] removes parts only a whole subject at a time, so a template and a
//! despawned agent's instances are **hidden**: posed to a zero-scale matrix
//! with a box far outside any frustum, which the scene culls. A despawned
//! agent's instances go to a per-model pool and the next spawn of that model
//! takes them, so a map with churn does not grow the part list without bound.
//!
//! **The bound, stated:** a model's instance sets (drawn plus pooled) never
//! exceed the most agents **of that model** alive at once, because a spawn
//! takes from that model's pool before it makes a set. The pool is per model,
//! so the scene's total is the **sum of the per-model peaks**, not the peak
//! of all agents together: 100 agents of model A despawned, then 100 of model
//! B spawned, holds 200 sets (A's 100 pooled, B's 100 drawn). Each model's
//! peak is bounded by `eden_client::world::MAX_AGENTS` (65,536), the world
//! table's cap, and the map's `clear_map` frees them all. There
//! is no separate pool cap: a set cannot be freed short of that clear, so a
//! cap could only leak the sets it refused to keep.
//!
//! Agents load as [`Subject::Agents`]: [`Scene::clear_map`] on a map change
//! takes them with the map (the layer goes with the map's content, or the
//! caller calls [`AgentLayer::clear`]), and a `clear_subject(Props)` alone, the
//! shown map's scenery uploaded again, leaves them drawn. The props' cloth
//! pieces ride a layer of their own as [`Subject::Props`].

use std::collections::BTreeMap;

use crate::mesh::PaletteMatrix;
use crate::{PartAppearance, PartGeometry, PartId, RenderError, Scene, Subject, Transform};

/// Where a hidden part is put: past any far plane the map camera uses.
const HIDDEN_AT: f32 = 1.0e7;

/// The palette a hidden part is posed with: every vertex collapsed onto one
/// point far outside the view.
const HIDDEN: PaletteMatrix = [
    [0.0, 0.0, 0.0, HIDDEN_AT],
    [0.0, 0.0, 0.0, HIDDEN_AT],
    [0.0, 0.0, 0.0, HIDDEN_AT],
];

/// One part of an agent model, as [`AgentLayer::add_model`] takes it.
#[derive(Debug, Clone, Copy)]
pub struct AgentPart<'a> {
    /// The part's geometry in **model space**; its box is the model-space
    /// box, replaced by the first pose.
    pub geometry: PartGeometry<'a>,
    /// How it looks.
    pub appearance: PartAppearance,
}

/// What [`AgentLayer`] holds, for a log line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgentLayerStats {
    /// Models uploaded.
    pub models: usize,
    /// Agents drawn.
    pub agents: usize,
    /// Hidden instance sets waiting in the pools.
    pub pooled: usize,
    /// Instance sets ever made: drawn plus pooled — the sum over models of
    /// each model's peak concurrent agent count, not the peak of all agents
    /// together (module docs).
    pub sets: usize,
}

/// The agents' parts in one [`Scene`].
#[derive(Debug, Default)]
pub struct AgentLayer {
    /// Model key -> its uploaded (hidden) template parts.
    templates: BTreeMap<usize, Vec<PartId>>,
    /// Agent id -> (model key, its instance parts).
    agents: BTreeMap<u32, (usize, Vec<PartId>)>,
    /// Model key -> hidden instance sets a despawn returned.
    pool: BTreeMap<usize, Vec<Vec<PartId>>>,
    /// Some agent part may draw a reduced LOD ([`AgentLayer::set_lod`]).
    reduced: bool,
}

impl AgentLayer {
    /// Whether `model` is uploaded.
    #[must_use]
    pub fn has_model(&self, model: usize) -> bool {
        self.templates.contains_key(&model)
    }

    /// Uploads `model`'s parts as `subject`'s, hidden, and returns their handles in part
    /// order so the caller can set each one's draw state, stages and cull:
    /// an instance copies its template's.
    ///
    /// Uploading a key twice replaces nothing and returns the first upload.
    ///
    /// # Errors
    ///
    /// As [`Scene::load`], from the first part that will not upload; the
    /// parts before it stay uploaded and hidden, and the model is not
    /// registered.
    pub fn add_model<'a>(
        &mut self,
        scene: &mut Scene,
        (subject, model): (Subject, usize),
        parts: impl IntoIterator<Item = AgentPart<'a>>,
    ) -> Result<&[PartId], RenderError> {
        if let std::collections::btree_map::Entry::Vacant(slot) = self.templates.entry(model) {
            let mut ids = Vec::new();
            for part in parts {
                let id =
                    scene.load(subject, part.geometry, Transform::IDENTITY, part.appearance)?;
                hide(scene, id);
                // Their class in the water's reflection.
                scene.set_reflect_class(id, crate::ReflectClass::Agents);
                ids.push(id);
            }
            slot.insert(ids);
        }
        Ok(self.templates.get(&model).map_or(&[], Vec::as_slice))
    }

    /// Gives agent `agent` a drawable copy of `model`, hidden until its first
    /// [`AgentLayer::pose`]. `false` when `model` is not uploaded; an agent
    /// already spawned keeps its parts.
    pub fn spawn(&mut self, scene: &mut Scene, agent: u32, model: usize) -> bool {
        if self.agents.contains_key(&agent) {
            return true;
        }
        let Some(templates) = self.templates.get(&model) else {
            return false;
        };
        let parts = if let Some(parts) = self.pool.get_mut(&model).and_then(Vec::pop) {
            parts
        } else {
            let far = [HIDDEN_AT; 3];
            let mut parts = Vec::with_capacity(templates.len());
            for &template in templates {
                if let Some(id) = scene.load_instance(template, Transform::IDENTITY, far, far) {
                    hide(scene, id);
                    parts.push(id);
                }
            }
            parts
        };
        self.agents.insert(agent, (model, parts));
        true
    }

    /// Poses agent `agent`: `palettes[k]` onto its part `k`, the whole agent
    /// boxed by `(min, max)`. Returns how many parts took a palette; `0` for
    /// an unknown agent or a scene that dropped its parts.
    ///
    /// An empty palette leaves that part as it was.
    pub fn pose(
        &mut self,
        scene: &mut Scene,
        agent: u32,
        palettes: &[Vec<PaletteMatrix>],
        (min, max): ([f32; 3], [f32; 3]),
    ) -> usize {
        let Some((_, parts)) = self.agents.get(&agent) else {
            return 0;
        };
        parts
            .iter()
            .zip(palettes)
            .filter(|(_, palette)| !palette.is_empty())
            .filter(|(part, palette)| scene.set_posed(**part, palette, min, max))
            .count()
    }

    /// Marks agent `agent`'s parts as a living agent's (or
    /// not), for the far-shadow cut
    /// ([`Scene::set_agent_caster`]).
    pub fn set_agent_caster(&self, scene: &mut Scene, agent: u32, living: bool) {
        for (_, part) in self.parts_of(agent) {
            let _known = scene.set_agent_caster(part, living);
        }
    }

    /// Draws agent `agent`'s parts at geoset LOD `lod` (`0..=2`) where
    /// they carry LODs ([`Scene::set_lod_windows`]).
    pub fn set_lod(&mut self, scene: &mut Scene, agent: u32, lod: u8) {
        self.reduced |= lod != 0;
        if let Some((_, parts)) = self.agents.get(&agent) {
            for &part in parts {
                let _known = scene.set_part_lod(part, lod);
            }
        }
    }

    /// Whether any part may draw a reduced LOD since the last
    /// [`AgentLayer::clear_reduced`].
    #[must_use]
    pub const fn reduced(&self) -> bool {
        self.reduced
    }

    /// Notes every part back at LOD 0.
    pub const fn clear_reduced(&mut self) {
        self.reduced = false;
    }

    /// Hides agent `agent` and pools its parts for the next spawn of its
    /// model. `false` for an unknown agent.
    pub fn despawn(&mut self, scene: &mut Scene, agent: u32) -> bool {
        let Some((model, parts)) = self.agents.remove(&agent) else {
            return false;
        };
        for &part in &parts {
            hide(scene, part);
            // Pooled at LOD 0, as a fresh copy of its template.
            let _known = scene.set_part_lod(part, 0);
        }
        self.pool.entry(model).or_default().push(parts);
        true
    }

    /// Agent `agent`'s parts with the template each copies, in part order
    /// (empty for an unknown agent).
    #[must_use]
    pub fn parts_of(&self, agent: u32) -> Vec<(PartId, PartId)> {
        let Some((model, parts)) = self.agents.get(&agent) else {
            return Vec::new();
        };
        self.templates.get(model).map_or_default(|templates| {
            templates
                .iter()
                .copied()
                .zip(parts.iter().copied())
                .collect()
        })
    }

    /// Agent `agent`'s parts in part order, borrowed ([`Self::parts_of`]
    /// without the templates or a copy; empty for an unknown agent).
    #[must_use]
    pub fn part_ids(&self, agent: u32) -> &[PartId] {
        self.agents
            .get(&agent)
            .map_or(&[][..], |(_, parts)| parts.as_slice())
    }

    /// Agent ids currently drawn.
    pub fn agents(&self) -> impl Iterator<Item = u32> + '_ {
        self.agents.keys().copied()
    }

    /// Forgets every handle. Call after the scene's
    /// clear that dropped the parts.
    pub fn clear(&mut self) {
        self.templates.clear();
        self.agents.clear();
        self.pool.clear();
    }

    /// Counts, for a log line.
    #[must_use]
    pub fn stats(&self) -> AgentLayerStats {
        let pooled = self.pool.values().map(Vec::len).sum();
        AgentLayerStats {
            models: self.templates.len(),
            agents: self.agents.len(),
            pooled,
            sets: self.agents.len().saturating_add(pooled),
        }
    }
}

/// Collapses `part` to a point far outside the view, boxed there.
fn hide(scene: &mut Scene, part: PartId) {
    let far = [HIDDEN_AT; 3];
    let _live = scene.set_posed(part, &[HIDDEN], far, far);
}

#[cfg(test)]
mod tests;
