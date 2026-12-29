//! OURS, beyond the client: the disc that knows its depth
//! (`water_depth.frag.spv`, and `water_day_depth.frag.spv` for Day and Night's
//! disc: `water.frag` under `GAME_WATER_DEPTH`).
//!
//! The water's colour closes over the bed with the ground's depth under it and
//! comes in softly at the shore; what comes through differs by colour, so the
//! blend takes its share from a second output ([`DEPTH_BLEND`]). The light the
//! water throws on that bed is the ground's own (`water_caustics.glsl`,
//! [`crate::terrain::pass::Sea`]).
//!
//! The depth is the terrain's alone: a prop under the surface does not make
//! the water shallower. The ground's heights are a set of their own after the
//! others, so the client's sets stay as they are; nothing here exists while the
//! option is off, and a device that cannot blend two outputs never has it.
//!
//! Source: wobble-fx `realistic-water/docs/pond.mjs` (MIT, (c) 2026 dxu), the
//! water's absorption and its caustics.

use std::sync::Arc;

use eden_assets::model::MeshDesc;
use vulkano::{
    buffer::BufferUsage,
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::sampler::{Sampler, SamplerCreateInfo},
    pipeline::{
        GraphicsPipeline, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::color_blend::{AttachmentBlend, BlendFactor},
    },
    render_pass::Subpass,
};

use super::{LEGACY_BLEND, Look, vertex_input_state, water_info};
use crate::{
    device::RenderDevice,
    error::RenderError,
    lazy_pipelines::LazyPipelines,
    mesh::registry::BuildSite,
    terrain::pool::{Grid, POOL_TEXEL},
};

/// The option's box: on when `1`.
const DEPTH_SWITCH: &str = "EDEN_WATER_DEPTH";

/// Each colour lets its own share of what is behind it through: the shader's
/// second output. Its first has its cover multiplied in already.
const DEPTH_BLEND: AttachmentBlend = AttachmentBlend {
    src_color_blend_factor: BlendFactor::One,
    dst_color_blend_factor: BlendFactor::Src1Color,
    ..LEGACY_BLEND
};

/// Whether the water is to know its depth: the option, on a `device` that can
/// blend two outputs.
pub(crate) fn wanted(device: &RenderDevice) -> bool {
    device.device().enabled_features().dual_src_blend
        && crate::switches::var(DEPTH_SWITCH).is_some_and(|value| value.trim() == "1")
}

/// The block `WaterGround` of `water_depth.glsl`.
type Place = [[f32; 4]; 2];

/// The block for `grid`.
fn place(grid: &Grid) -> Place {
    #[allow(clippy::cast_precision_loss, reason = "a side of at most 4096")]
    let last = |side: usize| side.saturating_sub(1) as f32;
    let [x, y] = grid.origin;
    [
        [x, y, 1.0 / POOL_TEXEL, 0.0],
        [last(grid.columns), last(grid.rows), 0.0, 0.0],
    ]
}

/// One disc's stages, its layout and the ground's set in it.
#[derive(Debug)]
struct Form {
    stages: [PipelineShaderStageCreateInfo; 2],
    layout: Arc<PipelineLayout>,
    ground: Arc<DescriptorSet>,
}

/// The two discs, the client's and the day's, over one ground.
#[derive(Debug)]
pub(super) struct DepthDisc {
    device: RenderDevice,
    desc: MeshDesc,
    grid: Arc<Grid>,
    client: Form,
    day: Form,
    /// By whether it is the day's.
    pipelines: LazyPipelines<bool>,
}

impl DepthDisc {
    /// For discs of `desc` through the client's `vertex` stage, over `grid`.
    pub(super) fn new(
        device: &RenderDevice,
        (desc, vertex): (MeshDesc, &PipelineShaderStageCreateInfo),
        grid: &Arc<Grid>,
    ) -> Result<Self, RenderError> {
        // A height's four bytes are a texel: exact, and no float format to ask
        // the device for.
        let texels: Vec<u8> = grid.heights.iter().flat_map(|z| z.to_le_bytes()).collect();
        let [columns, rows] =
            [grid.columns, grid.rows].map(|side| u32::try_from(side).unwrap_or(0));
        let map = crate::terrain::shiny::upload_2d(device, columns, rows, &texels)?;
        let sampler = Sampler::new(Arc::clone(device.device()), SamplerCreateInfo::default())
            .map_err(RenderError::vulkan("create the water ground sampler"))?;
        let block = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            place(grid),
            "allocate the water ground block",
        )?;
        let form = |day: bool| {
            let (stages, layout) = stages(device, vertex, day)?;
            // After the client's set, and the day's.
            let at = if day { 2 } else { 1 };
            let set_layout = layout.set_layouts().get(at).ok_or(RenderError::Vulkan {
                context: "take the water ground set layout",
                source: "the water's shader declares no ground".into(),
            })?;
            let ground = DescriptorSet::new(
                device.descriptor_set_allocator(),
                Arc::clone(set_layout),
                [
                    WriteDescriptorSet::image_view_sampler(
                        0,
                        Arc::clone(&map),
                        Arc::clone(&sampler),
                    ),
                    WriteDescriptorSet::buffer(1, block.clone()),
                ],
                [],
            )
            .map_err(RenderError::vulkan("create the water ground set"))?;
            Ok::<_, RenderError>(Form {
                stages,
                layout,
                ground,
            })
        };
        Ok(Self {
            device: device.clone(),
            desc,
            grid: Arc::clone(grid),
            client: form(false)?,
            day: form(true)?,
            pipelines: LazyPipelines::named("water depth"),
        })
    }

    /// Whether it lies over this very `grid`.
    pub(super) fn is_over(&self, grid: &Arc<Grid>) -> bool {
        Arc::ptr_eq(&self.grid, grid)
    }

    const fn form(&self, day: bool) -> &Form {
        if day { &self.day } else { &self.client }
    }

    /// Asks for the pipeline of the `day`'s disc or the client's in `subpass`.
    /// While a worker builds it the disc is drawn without its depth.
    pub(super) fn ask(&self, subpass: &Subpass, day: bool) -> Result<(), RenderError> {
        let Form { stages, layout, .. } = self.form(day);
        if self.pipelines.get(&day).is_some() {
            return Ok(());
        }
        let input = (stages.clone(), vertex_input_state(self.desc)?);
        let info = water_info(subpass, input, layout, DEPTH_BLEND);
        let device = Arc::clone(self.device.device());
        let build = move || {
            let cache = crate::pipeline_cache::of(&device);
            GraphicsPipeline::new(device, cache, info)
                .map_err(RenderError::vulkan("create the water depth pipeline"))
        };
        let site = (self.device.mesh_pipelines_shared(), BuildSite::Record);
        self.pipelines
            .get_or_build(day, site, Box::new(build))
            .map(drop)
    }

    /// Forgets the pipelines: they are for another subpass.
    pub(super) fn leave_subpass(&mut self) {
        self.pipelines = self.pipelines.emptied();
    }

    /// What draws the disc of the `day`'s set, or the client's without one,
    /// once it is built.
    pub(super) fn look<'a>(&'a self, day: Option<&'a Arc<DescriptorSet>>) -> Option<Look<'a>> {
        let Form { layout, ground, .. } = self.form(day.is_some());
        Some(Look {
            pipeline: self.pipelines.get(&day.is_some())?,
            layout,
            more: match day {
                Some(day) => [Some(day), Some(ground)],
                None => [Some(ground), None],
            },
        })
    }
}

/// The two stages of the `day`'s disc or the client's, the first the client's
/// `vertex`, and their pipeline layout.
fn stages(
    device: &RenderDevice,
    vertex: &PipelineShaderStageCreateInfo,
    day: bool,
) -> Result<([PipelineShaderStageCreateInfo; 2], Arc<PipelineLayout>), RenderError> {
    let vk = device.device();
    let (name, code): (_, &[u8]) = if day {
        (
            "water_day_depth.frag",
            include_bytes!("../../shaders/water_day_depth.frag.spv"),
        )
    } else {
        (
            "water_depth.frag",
            include_bytes!("../../shaders/water_depth.frag.spv"),
        )
    };
    let fragment = crate::shaders::entry_point(vk, name, code)?;
    let stages = [vertex.clone(), PipelineShaderStageCreateInfo::new(fragment)];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the water depth layout",
            "create the water depth layout",
        ],
    )?;
    Ok((stages, layout))
}

#[cfg(test)]
mod tests {
    use super::{Grid, place};

    /// The last node of the grid is the last texel, and a node's place comes
    /// back whole. Fails when the sides themselves are the last node (a read
    /// past the map at its far edge).
    #[test]
    #[allow(clippy::float_cmp, reason = "exact values")]
    fn the_block_places_the_grids_ends() {
        let grid = Grid {
            columns: 3,
            rows: 2,
            origin: [-96.0, 192.0],
            heights: vec![0.0; 6],
        };
        let [[x, y, scale, _], [column, row, ..]] = place(&grid);
        assert_eq!((column, row), (2.0, 1.0));
        let node = |world: f32, origin: f32| ((world - origin) * scale).round();
        assert_eq!((node(96.0, x), node(288.0, y)), (column, row));
    }
}
