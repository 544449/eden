//! **GTAO** on the camera prepass, into the contact
//! mask's `.z` (`gtao.frag`, then `gtao_blur.frag`'s two depth-aware
//! halves). Eden's ambient occlusion.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, Subbuffer},
    command_buffer::{
        AutoCommandBufferBuilder, PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo,
        SubpassContents, SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{Image, ImageCreateInfo, ImageType, ImageUsage, sampler::Sampler, view::ImageView},
    memory::allocator::AllocationCreateInfo,
    pipeline::graphics::{color_blend::ColorComponents, viewport::Viewport},
    pipeline::{GraphicsPipeline, Pipeline, PipelineBindPoint},
    render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass, Subpass},
};

use super::super::math::{dot, narrow, normalize};
use super::super::transmit::TexelRect;
use super::{CONTACT_SIDE, MASK_FORMAT, full_screen_pipeline};
use crate::{device::RenderDevice, error::RenderError, terrain::pass::CameraRelative};

/// The AO fades to open as the radius's screen size shrinks from this many
/// frame pixels ...
pub(super) const FADE_FULL_PX: f32 = 24.0;
/// ... to this many. Measured (218847, a 1-px camera turn): below
/// ~24 px a few prepass texels decide the AO and it re-rolls with every
/// sub-pixel move, the distant wiggle.
pub(super) const FADE_OPEN_PX: f32 = 6.0;

/// What [`Gtao::record`] is told about the frame, besides the camera.
#[derive(Debug, Clone, Copy)]
pub(super) struct FrameInputs {
    /// The prepass's clip to camera-relative world.
    pub inv_view_proj: [[f32; 4]; 4],
    /// The prepass extent drawn, texels.
    pub size: [u32; 2],
    /// Prepass pixels per frame pixel (the render scale).
    pub px_scale: f32,
}

/// The sampling radius, world units.
const AO_RADIUS: f32 = 60.0;
/// The visibility's exponent, the UI "intensity".
const AO_POWER: f32 = 0.45;
/// Directions per pixel.
const AO_SLICES: f32 = 3.0;
/// Horizon steps per side.
const AO_STEPS: f32 = 4.0;
/// The screen radius cap near the camera, px.
const AO_MAX_PX: f32 = 64.0;
/// Below this screen radius a pixel is open, px.
const AO_MIN_PX: f32 = 1.0;
/// The occluder slab depth, world units.
const AO_THICKNESS: f32 = 40.0;
/// The blur's relative view-depth threshold.
const AO_BLUR_REL: f32 = 0.02;
/// The intermediates' format: (ao, view depth).
const AO_FORMAT: Format = Format::R16G16_SFLOAT;
/// The least vertex . depth normal agreement
/// a prepass normal keeps (0.8 = 37 degrees); below it the depth's normal
/// stands in (the client authors some props with shading normals: a stair's ramp).
const AO_NORMAL_AGREE: f32 = 0.8;

/// `XeGTAO`'s `pixelTooCloseThreshold`: every GTAO tap starts this many px from
/// the centre, so none reads the centre texel, whose zero offset marked flat
/// ground occluded (measured: the distant flat-terrain darkening and its
/// crawl).
const AO_MIN_STEP_PX: f32 = 1.3;

/// The targets' side at downscale `scale`: [`CONTACT_SIDE`] over it.
const fn ao_side(scale: u32) -> u32 {
    match CONTACT_SIDE.checked_div(scale) {
        Some(side) => side,
        None => CONTACT_SIDE,
    }
}

/// `Gtao` in `gtao.frag` / `gtao_blur.frag`, std140: a `mat4` and eight
/// `vec4`s (`gtao_blur.frag` declares the first six).
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct GtaoUniform {
    inv_view_proj: [[f32; 4]; 4],
    right: [f32; 4],
    up: [f32; 4],
    fwd: [f32; 4],
    size: [f32; 4],
    p: [f32; 4],
    q: [f32; 4],
    /// x: read the prepass normals (always 1), y: the
    /// least vertex . depth normal agreement kept, z/w: the
    /// far fade's full / open screen radius, px.
    n: [f32; 4],
    /// x: the least tap offset, px (0 = off); y: the targets' downscale.
    m: [f32; 4],
}

/// `BlurPush` in `gtao_blur.frag`: the tap step, texels.
#[derive(Debug, Clone, Copy, BufferContents)]
#[repr(C)]
struct BlurPush {
    dir: [f32; 4],
}

/// The targets and passes: GTAO into `a`, the horizontal blur into `b`,
/// the vertical blur into the mask's `.z`.
pub(super) struct Gtao {
    /// The device's frame gate, for the uniform's write.
    gate: Arc<crate::frame_gate::FrameGate>,
    uniform: Subbuffer<GtaoUniform>,
    into_a: Arc<Framebuffer>,
    into_b: Arc<Framebuffer>,
    /// The mask, loaded, for the vertical blur's `.z`.
    into_mask: Arc<Framebuffer>,
    ao: Arc<GraphicsPipeline>,
    blur_h: Arc<GraphicsPipeline>,
    blur_v: Arc<GraphicsPipeline>,
    ao_set: Arc<DescriptorSet>,
    h_set: Arc<DescriptorSet>,
    v_set: Arc<DescriptorSet>,
    /// The targets' downscale, 1 or 2 (`EDEN_AO_HALF`).
    scale: u32,
}

impl Gtao {
    /// The targets at downscale `scale` and the three pipelines.
    pub(super) fn new(
        device: &RenderDevice,
        (depth, normals): (&Arc<ImageView>, &Arc<ImageView>),
        mask: &Arc<ImageView>,
        sampler: &Arc<Sampler>,
        scale: u32,
    ) -> Result<Self, RenderError> {
        let side = ao_side(scale);
        let a = sized_image(device, AO_FORMAT, side, "allocate the GTAO target")?;
        let b = sized_image(device, AO_FORMAT, side, "allocate the GTAO blur target")?;
        let rg_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                ao: { format: AO_FORMAT, samples: 1, load_op: DontCare, store_op: Store },
            },
            pass: { color: [ao], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the GTAO pass"))?;
        let mask_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
            Arc::clone(device.device()),
            attachments: {
                mask: { format: MASK_FORMAT, samples: 1, load_op: Load, store_op: Store },
            },
            pass: { color: [mask], depth_stencil: {} },
        )
        .map_err(RenderError::vulkan("create the GTAO mask pass"))?;
        let framebuffer = |pass: &Arc<RenderPass>, view: &Arc<ImageView>| {
            Framebuffer::new(
                Arc::clone(pass),
                FramebufferCreateInfo {
                    attachments: vec![Arc::clone(view)],
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan("create a GTAO framebuffer"))
        };
        let subpass = |pass: &Arc<RenderPass>| {
            Subpass::from(Arc::clone(pass), 0).ok_or(RenderError::Vulkan {
                context: "take a GTAO subpass",
                source: "a GTAO render pass has no subpass 0".into(),
            })
        };
        let rg = subpass(&rg_pass)?;
        let ao = full_screen_pipeline(
            device,
            rg.clone(),
            (
                "gtao.frag",
                include_bytes!("../../../shaders/gtao.frag.spv"),
            ),
            ColorComponents::all(),
        )?;
        let blur = (
            "gtao_blur.frag",
            &include_bytes!("../../../shaders/gtao_blur.frag.spv")[..],
        );
        let blur_h = full_screen_pipeline(device, rg, blur, ColorComponents::all())?;
        // The vertical half writes the AO alone into the march's mask.
        let blur_v = full_screen_pipeline(device, subpass(&mask_pass)?, blur, ColorComponents::B)?;
        let uniform = super::super::resources::host_uniform(device, gtao_inactive())?;
        let set = |pipeline: &Arc<GraphicsPipeline>,
                   input: &Arc<ImageView>,
                   second: &Arc<ImageView>| {
            let layout = pipeline
                .layout()
                .set_layouts()
                .first()
                .ok_or(RenderError::Vulkan {
                    context: "take the GTAO set layout",
                    source: "a GTAO shader declares no set 0".into(),
                })?;
            DescriptorSet::new(
                device.descriptor_set_allocator(),
                Arc::clone(layout),
                [
                    WriteDescriptorSet::buffer(0, uniform.clone()),
                    WriteDescriptorSet::image_view_sampler(
                        1,
                        Arc::clone(input),
                        Arc::clone(sampler),
                    ),
                    WriteDescriptorSet::image_view_sampler(
                        2,
                        Arc::clone(second),
                        Arc::clone(sampler),
                    ),
                ],
                [],
            )
            .map_err(RenderError::vulkan("create a GTAO set"))
        };
        Ok(Self {
            gate: Arc::clone(device.frame_gate()),
            ao_set: set(&ao, depth, normals)?,
            // The vertical half alone reads the depth, from a half-size blur.
            h_set: set(&blur_h, &a, depth)?,
            v_set: set(&blur_v, &b, depth)?,
            into_a: framebuffer(&rg_pass, &a)?,
            into_b: framebuffer(&rg_pass, &b)?,
            into_mask: framebuffer(&mask_pass, mask)?,
            uniform,
            ao,
            blur_h,
            blur_v,
            scale,
        })
    }

    /// GTAO over the prepass at `frame.size`, then the two blur halves, the
    /// second into the mask's `.z`. False when the camera has no usable view
    /// frame. `gpu` stamps the three passes as one.
    #[allow(
        clippy::too_many_lines,
        reason = "one uniform, then the three passes in order (the half-resolution extents)"
    )]
    pub(super) fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        camera: &CameraRelative,
        frame: FrameInputs,
        gpu: Option<&crate::gpu_timing::GpuTimer>,
    ) -> Result<bool, RenderError> {
        let inv = frame.inv_view_proj;
        let px = frame.px_scale;
        let wh = [
            super::super::resources::extent_f32(frame.size[0]),
            super::super::resources::extent_f32(frame.size[1]),
        ];
        // The downscale, as the shaders read it (1 or 2).
        let scale = f32::from(u16::try_from(self.scale).unwrap_or(1));
        let Some([right, up, fwd]) = view_frame(&camera.view_proj, wh[1]) else {
            return Ok(false);
        };
        {
            // Behind the frame gate.
            let value = GtaoUniform {
                inv_view_proj: inv,
                right,
                up,
                fwd,
                size: [wh[0], wh[1], 1.0 / wh[0], 1.0 / wh[1]],
                p: [AO_RADIUS, AO_POWER, AO_SLICES, AO_STEPS],
                // The cap and the far fade in frame pixels (`px`
                // prepass pixels each); the least radius and step stay texels.
                q: [AO_MAX_PX * px, AO_MIN_PX, AO_THICKNESS, AO_BLUR_REL],
                n: [1.0, AO_NORMAL_AGREE, FADE_FULL_PX * px, FADE_OPEN_PX * px],
                // y: the half-resolution downscale, which `gtao.frag` steps by.
                m: [AO_MIN_STEP_PX, scale, 0.0, 0.0],
            };
            self.gate
                .write_value(&self.uniform, value, "write the GTAO uniform")?;
        }
        // GTAO and the horizontal blur at the targets' extent,
        // the vertical blur back at the frame's; its push says how to read.
        let viewport = |extent: [f32; 2]| Viewport {
            offset: [0.0, 0.0],
            extent,
            depth_range: 0.0..=1.0,
        };
        let small = viewport([(wh[0] / scale).ceil(), (wh[1] / scale).ceil()]);
        let full = viewport(wh);
        let passes = [
            (&self.into_a, &self.ao, &self.ao_set, None, &small),
            (
                &self.into_b,
                &self.blur_h,
                &self.h_set,
                Some([1.0, 0.0, 1.0, scale]),
                &small,
            ),
            (
                &self.into_mask,
                &self.blur_v,
                &self.v_set,
                Some([0.0, 1.0, scale, scale]),
                &full,
            ),
        ];
        for (framebuffer, pipeline, set, dir, viewport) in passes {
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![None],
                        render_area_extent: TexelRect::of_viewport(viewport)
                            .map_or(framebuffer.extent(), TexelRect::extent),
                        ..RenderPassBeginInfo::framebuffer(Arc::clone(framebuffer))
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..SubpassBeginInfo::default()
                    },
                )
                .map_err(RenderError::vulkan("begin a GTAO pass"))?
                .set_viewport(0, [viewport.clone()].into_iter().collect())
                .map_err(RenderError::vulkan("set the GTAO viewport"))?
                .bind_pipeline_graphics(Arc::clone(pipeline))
                .map_err(RenderError::vulkan("bind a GTAO pipeline"))?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    Arc::clone(pipeline.layout()),
                    0,
                    Arc::clone(set),
                )
                .map_err(RenderError::vulkan("bind a GTAO set"))?;
            if let Some(dir) = dir {
                builder
                    .push_constants(Arc::clone(pipeline.layout()), 0, BlurPush { dir })
                    .map_err(RenderError::vulkan("push the GTAO blur step"))?;
            }
            // SAFETY: a full-screen triangle from `gl_VertexIndex`
            // (`post.vert`): no vertex buffer is read.
            unsafe { builder.draw(3, 1, 0, 0) }
                .map_err(RenderError::vulkan("record a GTAO pass"))?;
            builder
                .end_render_pass(SubpassEndInfo::default())
                .map_err(RenderError::vulkan("end a GTAO pass"))?;
        }
        crate::gpu_timing::stamp(gpu, builder, "shadow AO (GTAO)")?;
        Ok(true)
    }
}

/// The block's `right`, `up` and `fwd` for a prepass `height` px tall. The
/// camera matrix's rows: x and y orthogonalised against the view axis give
/// screen right and (pixel y runs down) screen up; their lengths are the
/// projection's scales, whose reciprocals turn clip x and y at view depth 1
/// into view x and y. `None` when the matrix has no usable view frame.
#[allow(clippy::indexing_slicing, reason = "r < 4 into a 4 × 4 matrix")]
fn view_frame(m: &[[f32; 4]; 4], height: f32) -> Option<[[f32; 4]; 3]> {
    let row = |r: usize| [f64::from(m[0][r]), f64::from(m[1][r]), f64::from(m[2][r])];
    let fwd = normalize(row(3))?;
    let flat = |v: [f64; 3]| {
        let k = dot(v, fwd);
        [v[0] - k * fwd[0], v[1] - k * fwd[1], v[2] - k * fwd[2]]
    };
    let (x, y) = (flat(row(0)), flat(row(1)));
    let (right, down) = (normalize(x)?, normalize(y)?);
    let (p11, p22) = (dot(x, x).sqrt(), dot(y, y).sqrt());
    let with = |v: [f64; 3], w: f64| [narrow(v[0]), narrow(v[1]), narrow(v[2]), narrow(w)];
    Some([
        with(right, p22 * f64::from(height) * 0.5),
        with(down.map(|d| -d), p11.recip()),
        with(fwd, p22.recip()),
    ])
}

/// A `side`² colour target of `format`, sampled.
fn sized_image(
    device: &RenderDevice,
    format: Format,
    side: u32,
    what: &'static str,
) -> Result<Arc<ImageView>, RenderError> {
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format,
            extent: [side, side, 1],
            usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan(what))?;
    ImageView::new_default(image).map_err(RenderError::vulkan(what))
}

/// The GTAO block before the first frame: nothing drawn reads it.
const fn gtao_inactive() -> GtaoUniform {
    GtaoUniform {
        inv_view_proj: [[0.0; 4]; 4],
        right: [0.0; 4],
        up: [0.0; 4],
        fwd: [0.0; 4],
        size: [1.0; 4],
        p: [0.0; 4],
        q: [0.0; 4],
        n: [0.0; 4],
        m: [0.0; 4],
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "test fixtures: fixed cameras and 4 x 4 matrices"
)]
mod tests {
    use super::super::super::math::{dot, invert, mul_point, narrow, widen_matrix};
    use super::view_frame;

    /// `gtao.frag`'s `view_pos` (x and y from the depth and the projection's
    /// scales) gives the point the full inverse matrix gives, **the sign of y
    /// included**, over four cameras, the screen and the depth range.
    #[test]
    fn the_view_position_from_the_depth_alone_is_the_inverse_matrixs() {
        let source = include_str!("../../../shaders/gtao.frag");
        for line in [
            "float z = 1.0 / (ao.inv_view_proj[2][3] * d + ao.inv_view_proj[3][3]);",
            "return vec3(ndc.x * z * ao.up.w, -ndc.y * z * ao.fwd.w, -z);",
        ] {
            assert!(source.contains(line), "gtao.frag: {line}");
        }
        for target in [
            [1.0, 0.0, 0.0],
            [0.3, -0.8, 0.4],
            [-0.6, 0.2, -0.7],
            [-0.1, -1.0, 0.05],
        ] {
            let camera = crate::camera::camera(
                [0.0; 3],
                target,
                [0.0, 0.0, -1.0],
                0.86,
                1.6,
                10.0,
                12_000.0,
            )
            .expect("a camera");
            let m = camera.view_projection().cols;
            let inverse = invert(widen_matrix(m)).expect("invertible");
            let [right, up, fwd] = view_frame(&m, 768.0).expect("a view frame");
            for (x, y) in [(-0.9_f32, -0.7_f32), (0.4, -0.2), (0.0, 0.8), (0.95, 0.5)] {
                for d in [0.1_f32, 0.9, 0.99, 0.998] {
                    let clip = [x, y, d, 1.0].map(f64::from);
                    let w = mul_point(&inverse, clip);
                    let world = [w[0] / w[3], w[1] / w[3], w[2] / w[3]];
                    let along = |v: [f32; 4]| dot(world, [v[0], v[1], v[2]].map(f64::from));
                    let old = [along(right), along(up), -along(fwd)];
                    let z = 1.0 / (narrow(inverse[2][3]) * d + narrow(inverse[3][3]));
                    let new = [x * z * up[3], -y * z * fwd[3], -z];
                    for (o, n) in old.into_iter().zip(new) {
                        let off = (o - f64::from(n)).abs();
                        assert!(
                            off < 1e-3 * f64::from(z),
                            "{target:?} {x} {y} {d}: {old:?} {new:?}"
                        );
                    }
                }
            }
        }
    }
}
