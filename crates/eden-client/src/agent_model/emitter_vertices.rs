//! Emitter shape 2's vertices ("model vertices"): the model's emitter
//! update hands every shape-2
//! emitter the instance's own model and its submodels `0..count`
//! (the cloud's emitter model); the cloud's emitter advance
//! picks one per frame and pulls its vertices into world space under its
//! combined transforms.
//!
//! Eden's parts are the model's submodels, each converted on first use in a
//! frame under that frame's palettes. Eden's choice: the client's geoset-kind
//! gate is not known, so every part qualifies.

use std::cell::OnceCell;

use eden_particles::{EmitterVertices, ModelVertex};

use super::model::AgentModel;
use crate::props::animation::PaletteRows;

/// One frame's world vertices of `model`'s parts, posed by `palettes`.
#[derive(Debug)]
pub struct PartVertices<'a> {
    model: &'a AgentModel,
    palettes: &'a [Vec<PaletteRows>],
    cache: Vec<OnceCell<Vec<ModelVertex>>>,
}

impl<'a> PartVertices<'a> {
    /// `model`'s parts under `palettes` (one per part, as
    /// [`AgentModel::palettes_at_root`] returns them).
    #[must_use]
    pub fn new(model: &'a AgentModel, palettes: &'a [Vec<PaletteRows>]) -> Self {
        Self {
            model,
            palettes,
            cache: (0..model.len()).map(|_| OnceCell::new()).collect(),
        }
    }

    /// Where part `index`'s vertices stand; none for a part without a
    /// palette.
    pub fn positions(&self, index: usize) -> impl Iterator<Item = [f32; 3]> {
        let palette = self.palettes.get(index).map_or(&[][..], Vec::as_slice);
        world_vertices(self.model, index, palette)
            .into_iter()
            .map(|vertex| vertex.position)
    }
}

impl EmitterVertices for PartVertices<'_> {
    fn submodel_count(&self, _emitter_index: usize) -> u32 {
        u32::try_from(self.cache.len()).unwrap_or(u32::MAX)
    }

    fn submodel_vertices(&self, _emitter_index: usize, submodel: u32) -> &[ModelVertex] {
        let Some(index) = usize::try_from(submodel).ok() else {
            return &[];
        };
        let Some(cell) = self.cache.get(index) else {
            return &[];
        };
        cell.get_or_init(|| {
            let palette = self.palettes.get(index).map_or(&[][..], Vec::as_slice);
            world_vertices(self.model, index, palette)
        })
    }
}

/// `vertices` as `CloudSims::advance` takes them.
#[must_use]
pub fn as_dyn<'s>(vertices: Option<&'s PartVertices<'_>>) -> Option<&'s dyn EmitterVertices> {
    vertices.map(|v| -> &dyn EmitterVertices { v })
}

/// Part `index`'s vertices through their group's matrix (a vertex with no
/// group takes the first), normals rotated and renormalised; empty when the
/// part has no palette.
fn world_vertices(model: &AgentModel, index: usize, palette: &[PaletteRows]) -> Vec<ModelVertex> {
    let Some((desc, bytes, ..)) = model.part(index) else {
        return Vec::new();
    };
    if palette.is_empty() {
        return Vec::new();
    }
    let stride = usize::from(desc.stride.get());
    let position_at = usize::from(desc.position_offset);
    let normal_at = desc.normal_offset.map(|o| usize::from(o.get()));
    let group_at = desc.group_offset.map(|o| usize::from(o.get()));
    bytes
        .chunks_exact(stride)
        .filter_map(|vertex| {
            let p = read_vec3(vertex, position_at)?;
            let group = group_at
                .and_then(|at| vertex.get(at..at.checked_add(4)?))
                .and_then(|b| b.try_into().ok())
                .map_or(0, u32::from_le_bytes);
            let rows = palette
                .get(usize::try_from(group).ok()?)
                .or_else(|| palette.first())?;
            let n = normal_at
                .and_then(|at| read_vec3(vertex, at))
                .unwrap_or_default();
            Some(ModelVertex {
                position: rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]),
                normal: normalise(rows.map(|r| r[0] * n[0] + r[1] * n[1] + r[2] * n[2])),
            })
        })
        .collect()
}

/// Three little-endian `f32` at `at`.
pub(super) fn read_vec3(vertex: &[u8], at: usize) -> Option<[f32; 3]> {
    let mut out = [0.0; 3];
    for (k, slot) in out.iter_mut().enumerate() {
        let start = at.checked_add(k.checked_mul(4)?)?;
        let word: [u8; 4] = vertex.get(start..start.checked_add(4)?)?.try_into().ok()?;
        *slot = f32::from_le_bytes(word);
    }
    Some(out)
}

/// `v` at unit length; zero stays zero.
fn normalise(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 0.0 { v.map(|c| c / len) } else { v }
}
