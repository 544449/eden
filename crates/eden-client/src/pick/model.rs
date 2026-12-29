//! An agent's drawn parts posed for the model fallback (the intersect model): model-space
//! positions, each vertex's group and the frame's palette, read off the part blocks Eden draws,
//! then `eden_compat::pick::cone`'s client routines over them. Eden skins on the GPU;
//! here the palette is applied on the CPU, only when a click asks.

use eden_compat::Mat3x4;
use eden_compat::pick::cone::{
    AGENT_MODEL_CONE_RADIUS, ConeScratch, ConeSubmodel, SkinnedGeoset, model_cone_hit, sphere_cone,
};
use eden_compat::pick::geoset::transform_point;
use eden_compat::pick::{PickRay, Vec3};

use crate::agent_model::{AgentModel, AgentPose};

/// How much the bound sphere is grown past its posed vertices: the client's
/// broad phase measures with the table square root (about 0.2 % off), and a
/// sphere that is too small would prune a part that hits. OURS (only prunes).
const SPHERE_SLACK: f32 = 1.01;

/// The bytes one `f32` coordinate and one `u32` group take.
const FLOAT_BYTES: usize = 4;
const GROUP_BYTES: usize = 4;
/// The bytes one index takes: `u16`, the only width a geoset has
/// (`MeshDesc::index_width`); a part with another is left out.
const INDEX_BYTES: usize = 2;

/// One drawn part, posed.
#[derive(Debug, Clone, Default)]
struct PosedPart {
    vertices: Vec<Vec3>,
    groups: Vec<u32>,
    indices: Vec<u16>,
    palette: Vec<Mat3x4>,
    centre: Vec3,
    radius: f32,
}

/// One agent's [`PosedModel`] for one frame, posed only when the pick's cone
/// touches the agent: the cone reaches a submodel's geometry only past a test
/// against its bound.
///
/// The sphere holds the pose's world box, for the whole agent (OURS; the
/// client's bound is per submodel). The box is the one the draw's own cull
/// trusts ([`crate::agent_model::AgentModel::world_bounds`]).
#[derive(Debug)]
pub struct LazyPosed {
    centre: Vec3,
    radius: f32,
    built: std::cell::OnceCell<Option<PosedModel>>,
}

impl LazyPosed {
    /// An agent whose pose's world box is `(min, max)`.
    #[must_use]
    pub fn new((min, max): (Vec3, Vec3)) -> Self {
        let centre = [
            f32::midpoint(min[0], max[0]),
            f32::midpoint(min[1], max[1]),
            f32::midpoint(min[2], max[2]),
        ];
        let d = [max[0] - centre[0], max[1] - centre[1], max[2] - centre[2]];
        let radius = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() * SPHERE_SLACK;
        Self {
            centre,
            radius,
            built: std::cell::OnceCell::new(),
        }
    }

    /// The model's hit along `ray` closer than `t_max` ([`PosedModel::cone_hit`]);
    /// `build` runs at most once per frame, and only if the cone touches
    /// the agent's sphere.
    pub fn cone_hit(
        &self,
        ray: PickRay,
        t_max: f32,
        build: impl FnOnce() -> Option<PosedModel>,
    ) -> Option<f32> {
        let touched = sphere_cone(
            self.centre,
            self.radius,
            ray.origin,
            ray.dir,
            AGENT_MODEL_CONE_RADIUS,
        );
        if !touched {
            return None;
        }
        self.built
            .get_or_init(build)
            .as_ref()?
            .cone_hit(ray.origin, ray.dir, t_max)
    }

    /// Whether this frame's model was posed.
    #[must_use]
    pub fn is_built(&self) -> bool {
        self.built.get().is_some()
    }
}

/// One agent's drawn parts under one frame's pose.
#[derive(Debug, Clone, Default)]
pub struct PosedModel {
    parts: Vec<PosedPart>,
}

impl PosedModel {
    /// `model`'s parts under `pose` (one palette per part, world space). A
    /// part whose blocks will not read, or with no palette, is left out.
    #[must_use]
    pub fn new(model: &AgentModel, pose: &AgentPose) -> Self {
        let parts = (0..model.len())
            .filter_map(|i| {
                let (desc, vertices, indices, ..) = model.part(i)?;
                let palette = pose.palettes.get(i)?.clone();
                posed_part(desc, vertices, indices, palette)
            })
            .collect();
        Self { parts }
    }

    /// `self` and one more rigid part already in world space (its palette
    /// the identity): the character bar's arrow, which the character view's render appends
    /// after the body, so the fallback tests it with the agent's own parts
    /// (the bar is a dynaset and never tested). A part
    /// with no vertices is left out.
    #[must_use]
    pub fn with_world_part(mut self, vertices: &[Vec3], indices: &[u16]) -> Self {
        /// The identity: the part is posed already.
        const IDENTITY: Mat3x4 = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let groups = vec![0; vertices.len()];
        let palette = vec![IDENTITY];
        if let Some((centre, radius)) = bound_sphere(vertices, &groups, &palette) {
            self.parts.push(PosedPart {
                vertices: vertices.to_vec(),
                groups,
                indices: indices.to_vec(),
                palette,
                centre,
                radius,
            });
        }
        self
    }

    /// One part read from its blocks, as [`Self::new`] reads each.
    #[cfg(test)]
    pub(crate) fn from_part(
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
        palette: Vec<Mat3x4>,
    ) -> Option<Self> {
        Some(Self {
            parts: vec![posed_part(desc, vertices, indices, palette)?],
        })
    }

    /// The intersect cone along `dir` from `near`: the nearest hit closer
    /// than `t_max` (the terrain-clipped agent ray), if any.
    #[must_use]
    pub fn cone_hit(&self, near: Vec3, dir: Vec3, t_max: f32) -> Option<f32> {
        let submodels: Vec<ConeSubmodel<'_>> = self
            .parts
            .iter()
            .map(|p| ConeSubmodel {
                centre: p.centre,
                radius: p.radius,
                geoset: SkinnedGeoset {
                    vertices: &p.vertices,
                    groups: &p.groups,
                    indices: &p.indices,
                },
                palette: &p.palette,
            })
            .collect();
        model_cone_hit(&submodels, near, dir, t_max, &mut ConeScratch::default())
    }
}

/// One part's blocks read: positions at `position_offset`, the group at
/// `group_offset` (none: group 0), `u16` little-endian indices (any other
/// `index_width`: no part).
fn posed_part(
    desc: eden_assets::model::MeshDesc,
    vertex_bytes: &[u8],
    index_bytes: &[u8],
    palette: Vec<Mat3x4>,
) -> Option<PosedPart> {
    if palette.is_empty() || usize::from(desc.index_width) != INDEX_BYTES {
        return None;
    }
    let stride = usize::from(desc.stride.get());
    let position = usize::from(desc.position_offset);
    let group = desc.group_offset.map(|g| usize::from(g.get()));
    let count = usize::try_from(desc.vertex_count).ok()?;
    let f32_at = |b: &[u8], at: usize| -> Option<f32> {
        Some(f32::from_le_bytes(
            b.get(at..at.checked_add(FLOAT_BYTES)?)?.try_into().ok()?,
        ))
    };
    let mut vertices = Vec::with_capacity(count);
    let mut groups = Vec::with_capacity(count);
    for vertex in vertex_bytes.chunks_exact(stride).take(count) {
        vertices.push([
            f32_at(vertex, position)?,
            f32_at(vertex, position.checked_add(FLOAT_BYTES)?)?,
            f32_at(vertex, position.checked_add(2 * FLOAT_BYTES)?)?,
        ]);
        let g = match group {
            Some(at) => u32::from_le_bytes(
                vertex
                    .get(at..at.checked_add(GROUP_BYTES)?)?
                    .try_into()
                    .ok()?,
            ),
            None => 0,
        };
        groups.push(g);
    }
    let indices: Vec<u16> = index_bytes
        .as_chunks::<INDEX_BYTES>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    let (centre, radius) = bound_sphere(&vertices, &groups, &palette)?;
    Some(PosedPart {
        vertices,
        groups,
        indices,
        palette,
        centre,
        radius,
    })
}

/// A sphere holding every posed vertex: the box's centre, the farthest
/// vertex, grown by [`SPHERE_SLACK`].
fn bound_sphere(vertices: &[Vec3], groups: &[u32], palette: &[Mat3x4]) -> Option<(Vec3, f32)> {
    let last = palette.len().checked_sub(1)?;
    let posed: Vec<Vec3> = vertices
        .iter()
        .zip(groups)
        .filter_map(|(&v, &g)| {
            let g = usize::try_from(g).map_or(last, |g| g.min(last));
            palette.get(g).map(|m| transform_point(m, v))
        })
        .collect();
    let first = *posed.first()?;
    let (lo, hi) = posed.iter().fold((first, first), |(lo, hi), p| {
        (
            [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
            [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
        )
    });
    let centre = [
        f32::midpoint(lo[0], hi[0]),
        f32::midpoint(lo[1], hi[1]),
        f32::midpoint(lo[2], hi[2]),
    ];
    let far = posed
        .iter()
        .map(|p| {
            let d = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        })
        .fold(0.0_f32, f32::max);
    Some((centre, far * SPHERE_SLACK))
}
