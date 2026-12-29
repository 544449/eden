//! The pass's buffer and descriptor allocations: uniforms, the palette and
//! stage tables, set 1, and the white texel.

use std::sync::Arc;

use vulkano::{
    buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::view::ImageView,
    memory::allocator::{AllocationCreateInfo, MemoryTypeFilter},
    pipeline::PipelineLayout,
};

use super::{RECORD_WORDS, StageClamp, StageMaterial, StageProgram};
use crate::{
    device::RenderDevice,
    error::RenderError,
    shadow::receiver::ShadowReceiver,
    texture::{MipChain, upload_rgba8},
};

/// Allocates a host-writable uniform buffer holding one `T`.
///
/// Both of this pass's uniforms — the light rig and the camera — want exactly
/// the same allocation: `UNIFORM_BUFFER`, device-preferred, host sequential
/// write, so [`MeshPass::set_rig`] and [`MeshPass::record`] can rewrite them
/// between frames. Written once here rather than twice in
/// [`MeshPass::with_rig`]: two copies of an allocation policy drift, and the
/// symptom of a buffer that is device-local only is a write that fails at
/// runtime on somebody else's card.
///
/// `what` names the buffer in the error and nowhere else.
pub(super) fn uniform_buffer<T: BufferContents>(
    device: &RenderDevice,
    value: T,
    what: &'static str,
) -> Result<Subbuffer<T>, RenderError> {
    Buffer::from_data(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::UNIFORM_BUFFER,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        value,
    )
    .map_err(|source| RenderError::Vulkan {
        context: "allocate a uniform buffer",
        source: format!("{what}: {source}").into(),
    })
}

/// The three `uvec4` rows of one stage record.
pub(super) const fn words_rows(words: [u32; RECORD_WORDS]) -> [[u32; 4]; 3] {
    let [w0, w1, w2, w3, w4, w5, w6, w7, w8, w9, w10, w11] = words;
    [[w0, w1, w2, w3], [w4, w5, w6, w7], [w8, w9, w10, w11]]
}

/// Stage-table records 0 and 1: [`StageProgram::LEGACY`] with and without a
/// slot-0 texture.
pub(super) fn legacy_record(clamp: StageClamp) -> [[u32; 4]; 6] {
    let [t0, t1, t2] = words_rows(StageProgram::LEGACY.words(1, StageMaterial::WHITE, clamp));
    let [u0, u1, u2] = words_rows(StageProgram::LEGACY.words(0, StageMaterial::WHITE, clamp));
    [t0, t1, t2, u0, u1, u2]
}

/// Allocates the pass's palette storage buffer holding `rows`.
///
/// Free rather than a method because [`MeshPass::with_rig`] needs it before a
/// `MeshPass` exists. **`rows` must not be empty**: `Buffer::from_iter` reaches
/// `new_unsized`, whose own docs say *"Panics if `len` is zero"* — which is why
/// [`palette::pack`] always yields at least one row.
pub(super) fn palette_buffer(
    device: &RenderDevice,
    rows: &[[f32; 4]],
) -> Result<Subbuffer<[[f32; 4]]>, RenderError> {
    crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::STORAGE_BUFFER,
        rows.iter().copied(),
        "allocate the mesh palette buffer",
    )
}

/// Allocates the classic stage table holding `rows` (never empty: record 0
/// is always written).
pub(super) fn stage_buffer(
    device: &RenderDevice,
    rows: &[[u32; 4]],
) -> Result<Subbuffer<[[u32; 4]]>, RenderError> {
    crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::STORAGE_BUFFER,
        rows.iter().copied(),
        "allocate the mesh stage table",
    )
}

/// Builds the set 1 descriptor naming `buffer` at binding 0, the stage table
/// at binding 1, and the sun shadow's uniform and map at 2 and 3 (
/// `shadow_sample.glsl`).
pub(super) fn palette_descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    (buffer, stages): (&PaletteRows, &WordRows),
    (lights, words): (&MapLightRows, &WordRows),
    (shadow, cluster, air): (
        &ShadowReceiver,
        &ClusterLight,
        &crate::fog::volume::AirVolume,
    ),
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().get(1).ok_or(RenderError::Vulkan {
        context: "take the mesh pipeline's palette descriptor set layout",
        source: "the mesh pipeline layout has no set 1; `mesh_bindless.vert` must \
                 declare the palette storage buffer at set 1 binding 0, and \
                 the layout is derived from the shaders"
            .into(),
    })?;
    // The transmittance pair (`GAME_SHADOW_TRANS_BINDING`).
    let transmit = shadow.transmit_writes(set_layout, SHADOW_TRANS_BINDING);
    // The weather block and occlusion map (`GAME_SURFACE_BINDING`).
    let surface = shadow.surface_writes(set_layout, SURFACE_BINDING);
    // The grass's cluster light texture, where the layout declares it.
    let cluster_writes = [CLUSTER_PLATE_BINDING, CLUSTER_TEXGEN_BINDING]
        .iter()
        .all(|binding| set_layout.bindings().contains_key(binding))
        .then(|| {
            [
                WriteDescriptorSet::image_view_sampler(
                    CLUSTER_PLATE_BINDING,
                    Arc::clone(&cluster.plate),
                    Arc::clone(&cluster.sampler),
                ),
                WriteDescriptorSet::buffer(CLUSTER_TEXGEN_BINDING, cluster.texgen.clone()),
            ]
        })
        .into_iter()
        .flatten();
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::buffer(0, buffer.clone()),
            WriteDescriptorSet::buffer(1, stages.clone()),
            WriteDescriptorSet::buffer(2, shadow.uniform.clone()),
            WriteDescriptorSet::image_view_sampler(
                3,
                Arc::clone(&shadow.view),
                Arc::clone(&shadow.sampler),
            ),
            // The contact mask, `shadow_sample.glsl`'s map binding + 1.
            WriteDescriptorSet::image_view_sampler(
                4,
                Arc::clone(&shadow.contact.0),
                Arc::clone(&shadow.contact.1),
            ),
            // The map's lamps and each draw's selection of them
            // (`map_light.glsl`, `MeshPass::set_map_lights`).
            WriteDescriptorSet::buffer(MAP_LIGHTS_BINDING, lights.clone()),
            WriteDescriptorSet::buffer(LIGHT_WORDS_BINDING, words.clone()),
            WriteDescriptorSet::image_view_sampler(
                AIR_VOLUME_BINDING,
                Arc::clone(&air.view),
                Arc::clone(&air.sampler),
            ),
        ]
        .into_iter()
        .chain(transmit)
        .chain(cluster_writes)
        .chain(surface)
        .chain(shadow.depth_write(set_layout, SHADOW_DEPTH_BINDING))
        .chain(shadow.light_write(set_layout, POINT_LIGHT_BINDING)),
        [],
    )
    .map_err(RenderError::vulkan("create the palette descriptor set"))
}

/// Set 1's palette rows (binding 0).
type PaletteRows = Subbuffer<[[f32; 4]]>;
/// A `uvec4` table: the stage records (binding 1) or the light words (6).
type WordRows = Subbuffer<[[u32; 4]]>;
/// The map-light table (binding 5).
type MapLightRows = Subbuffer<[crate::map_light::MapLightGpu]>;

/// Set 1's map-light table binding (`GAME_MAP_LIGHTS_BINDING`).
const MAP_LIGHTS_BINDING: u32 = 5;
/// Set 1's per-draw light words binding.
const LIGHT_WORDS_BINDING: u32 = 6;
/// Set 1's transmittance map (`GAME_SHADOW_TRANS_BINDING`); its depth at
/// + 1.
const SHADOW_TRANS_BINDING: u32 = 7;
/// Set 1's cluster light plate (`mesh.frag` `game_cluster_plate`).
const CLUSTER_PLATE_BINDING: u32 = 9;
/// Set 1's cluster light texgen (`mesh.frag` `ClusterTexgen`).
const CLUSTER_TEXGEN_BINDING: u32 = 10;
/// Set 1's weather block (`mesh.frag` `GAME_SURFACE_BINDING`); its
/// occlusion map at + 1.
const SURFACE_BINDING: u32 = 11;
/// Set 1's fires' light (`mesh_bindless.frag` `GAME_POINT_LIGHT_BINDING`),
/// after the weather's five images.
const POINT_LIGHT_BINDING: u32 = 17;
/// Set 1's shadow map as plain depth (`GAME_SHADOW_DEPTH_BINDING`).
const SHADOW_DEPTH_BINDING: u32 = 18;
/// Set 1's froxel fog (`mesh_bindless.frag` `game_air_volume`).
const AIR_VOLUME_BINDING: u32 = 19;

/// `mesh.frag`'s `ClusterTexgen`: the bake's placement and grid, as
/// `TerrainEnv::lightmap_placement` / `lightmap_grid`.
#[derive(BufferContents, Clone, Copy, Debug)]
#[repr(C)]
pub(crate) struct ClusterTexgen {
    placement: [f32; 4],
    grid: [f32; 4],
}

/// The grass's cluster light texture: the terrain bake's plate array, its
/// sampler and its texgen (`MeshPass::set_cluster_light`).
#[derive(Clone, Debug)]
pub(crate) struct ClusterLight {
    pub(crate) plate: Arc<ImageView>,
    pub(crate) sampler: Arc<vulkano::image::sampler::Sampler>,
    pub(crate) texgen: Subbuffer<ClusterTexgen>,
}

impl ClusterLight {
    /// `plate` under `placement` / `grid`.
    pub(crate) fn new(
        device: &RenderDevice,
        (plate, sampler): (Arc<ImageView>, Arc<vulkano::image::sampler::Sampler>),
        (placement, grid): ([f32; 4], [f32; 4]),
    ) -> Result<Self, RenderError> {
        let texgen = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            ClusterTexgen { placement, grid },
            "allocate the cluster light texgen",
        )?;
        Ok(Self {
            plate,
            sampler,
            texgen,
        })
    }

    /// The fully-lit 1x1 plate (intensity 1 everywhere): no map bound yet.
    pub(crate) fn fully_lit(device: &RenderDevice) -> Result<Self, RenderError> {
        let plate = crate::terrain::pass::upload_lightmap(
            device,
            &crate::terrain::lightmap::LightmapArray::fully_lit(),
        )?;
        Self::new(device, plate, ([0.0; 4], [1.0, 1.0, 0.0, 0.0]))
    }
}

/// The untextured draw's atlas: one opaque white texel, uploaded with its own
/// one-shot submit, because a `MeshPass` must be able to record a draw the
/// moment it exists and Vulkan will not let an undefined descriptor be bound.
pub(super) fn white_texel(device: &RenderDevice) -> Result<Arc<ImageView>, RenderError> {
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the white-texel upload"),
        |builder| {
            // `Generated` on a 1x1 image is one level by arithmetic, so this
            // costs nothing and needs no special case; it is written the same
            // way as the atlas path so the two cannot drift.
            upload_rgba8(
                device,
                builder,
                1,
                1,
                &[255, 255, 255, 255],
                MipChain::Generated,
            )
        },
    )
}
