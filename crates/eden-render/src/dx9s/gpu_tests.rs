#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test fixtures: small literal indices, arrays sized by the module's constants"
)]

//! The translator's pictures: each instruction, run on a device into one
//! `R32G32B32A32_SFLOAT` texel, compared with what Direct3D 9 (or, for a
//! dialect pin, the GLSL form) computes. Values come in through the constants
//! block (exact), the coordinate sets and colours (a flat triangle, so
//! interpolation returns them to within an ulp), and 1x1 / 2x1 nearest
//! textures.
//!
//! A program's module is validated by `spirv-val` before the device sees it;
//! with no validator or no device the test is a loud skip (`EDEN_REQUIRE_*`
//! turn either into a failure).

use std::sync::{Arc, OnceLock};

use rspirv::{
    binary::Assemble,
    dr::{Builder, Operand},
    spirv::{
        AddressingModel, BuiltIn, Capability, Decoration, ExecutionModel, FunctionControl,
        MemoryModel, StorageClass,
    },
};
use vulkano::{
    buffer::{Buffer, BufferCreateInfo, BufferUsage},
    command_buffer::{
        AutoCommandBufferBuilder, CommandBufferUsage, CopyImageToBufferInfo,
        PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo, SubpassContents,
        SubpassEndInfo,
    },
    descriptor_set::{DescriptorSet, WriteDescriptorSet, layout::DescriptorBindingFlags},
    format::{ClearValue, Format},
    image::{
        Image, ImageCreateInfo, ImageType, ImageUsage,
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::ImageView,
    },
    memory::allocator::{AllocationCreateInfo, MemoryTypeFilter},
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{ColorBlendAttachmentState, ColorBlendState},
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            rasterization::RasterizationState,
            vertex_input::VertexInputState,
            viewport::{Viewport, ViewportState},
        },
        layout::PipelineDescriptorSetLayoutCreateInfo,
    },
    render_pass::{Framebuffer, FramebufferCreateInfo, Subpass},
    shader::{ShaderModule, ShaderModuleCreateInfo},
    sync::GpuFuture,
};

use super::record::{
    PASSES_BINDING, PassRecord, RECORD_SET, RENDER_STATE_BINDING, SAMPLERS_BINDING,
    TEXTURES_BINDING,
};
use super::tests::{
    FULL, PS_1_1, PS_1_4, WWWW, XYZ, dst, ins, modified, options, ps1, ps20, src, swizzled,
    validate,
};
use super::vertex::VertexUniform;
use super::{
    COLOUR_LOCATION, Dialect, Epilogue, FOG_LOCATION, File, LIGHT_LOCATION, MAX_COLOURS,
    MAX_CONSTANTS, MAX_SAMPLERS, MAX_TEXCOORDS, Modifier, Op, Options, PASS_LOCATION, Program,
    SamplerKind, TexForm, Translated, translate,
};
use crate::{
    device::RenderDevice,
    gpu_tests::device_or_skip,
    mesh::{AlphaTest, FogTarget},
    texture::{MipChain, upload_rgba8},
};

/// What the clear leaves in the texel: a value no instruction here writes,
/// so a discarded fragment is visible.
const CLEARED: [f32; 4] = [-7.0; 4];
/// The flat triangle's three corners, covering the 1x1 target.
const CORNERS: [[f32; 4]; 3] = [
    [-1.0, -1.0, 0.0, 1.0],
    [3.0, -1.0, 0.0, 1.0],
    [-1.0, 3.0, 0.0, 1.0],
];
/// Interpolated inputs and transcendental results: within this of the
/// expectation.
const CLOSE: f32 = 1e-5;
/// A quiet NaN.
const NAN: f32 = f32::NAN;
/// RGBA8 red, green.
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

/// What a picture feeds the program.
#[derive(Clone)]
struct Feed {
    texcoords: [[f32; 4]; MAX_TEXCOORDS as usize],
    colours: [[f32; 4]; MAX_COLOURS as usize],
    constants: [[f32; 4]; MAX_CONSTANTS as usize],
    /// `(sampler, [width, height], RGBA8)`.
    textures: Vec<(u16, [u32; 2], Vec<u8>)>,
    /// The fog factor at [`FOG_LOCATION`].
    fog: f32,
    /// The render-state block's haze colour.
    haze: [f32; 4],
    /// Its far haze and the depth terms it is reached by.
    haze_far: [[f32; 4]; 2],
    /// The painted light at [`LIGHT_LOCATION`].
    painted: [f32; 4],
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            texcoords: [[0.0; 4]; MAX_TEXCOORDS as usize],
            colours: [[0.0; 4]; MAX_COLOURS as usize],
            constants: [[0.0; 4]; MAX_CONSTANTS as usize],
            textures: Vec::new(),
            fog: 1.0,
            haze: [0.0; 4],
            haze_far: [[0.0; 4], [0.0, 1.0, 0.0, 0.0]],
            painted: [1.0; 4],
        }
    }
}

/// `c#` = `v` for each `(#, v)`.
fn constants(values: &[(usize, [f32; 4])]) -> Feed {
    let mut feed = Feed::default();
    for &(c, v) in values {
        feed.constants[c] = v;
    }
    feed
}

/// A vertex module that covers the target with one triangle and writes
/// every coordinate set and colour as a constant (rspirv, like the program).
fn vertex_module(feed: &Feed) -> Vec<u32> {
    let mut b = Builder::new();
    b.set_version(1, 0);
    b.capability(Capability::Shader);
    b.memory_model(AddressingModel::Logical, MemoryModel::GLSL450);
    let (void, f32t, i32t, u32t) = (
        b.type_void(),
        b.type_float(32, None),
        b.type_int(32, 1),
        b.type_int(32, 0),
    );
    let vec4 = b.type_vector(f32t, 4);
    let three = b.constant_bit32(u32t, 3);
    let corners_t = b.type_array(vec4, three);
    let fn_corners = b.type_pointer(None, StorageClass::Function, corners_t);
    let fn_vec4 = b.type_pointer(None, StorageClass::Function, vec4);
    let in_i32 = b.type_pointer(None, StorageClass::Input, i32t);
    let out_vec4 = b.type_pointer(None, StorageClass::Output, vec4);
    let constant = |b: &mut Builder, v: [f32; 4]| {
        let parts = v.map(|x| b.constant_bit32(f32t, x.to_bits()));
        b.constant_composite(vec4, parts)
    };
    let corners: Vec<u32> = CORNERS.iter().map(|&c| constant(&mut b, c)).collect();
    let corners = b.constant_composite(corners_t, corners);
    let index = b.variable(in_i32, None, StorageClass::Input, None);
    b.decorate(
        index,
        Decoration::BuiltIn,
        [Operand::BuiltIn(BuiltIn::VertexIndex)],
    );
    let position = b.variable(out_vec4, None, StorageClass::Output, None);
    b.decorate(
        position,
        Decoration::BuiltIn,
        [Operand::BuiltIn(BuiltIn::Position)],
    );
    let mut outputs = Vec::new();
    let values = feed.texcoords.iter().chain(&feed.colours);
    for (location, &v) in (0..).zip(values) {
        let var = b.variable(out_vec4, None, StorageClass::Output, None);
        let location = if location < u32::from(MAX_TEXCOORDS) {
            location
        } else {
            COLOUR_LOCATION + location - u32::from(MAX_TEXCOORDS)
        };
        b.decorate(var, Decoration::Location, [Operand::LiteralBit32(location)]);
        let value = constant(&mut b, v);
        outputs.push((var, value));
    }
    let fog_ptr = b.type_pointer(None, StorageClass::Output, f32t);
    let fog = b.variable(fog_ptr, None, StorageClass::Output, None);
    b.decorate(
        fog,
        Decoration::Location,
        [Operand::LiteralBit32(FOG_LOCATION)],
    );
    let fog_value = b.constant_bit32(f32t, feed.fog.to_bits());
    outputs.push((fog, fog_value));
    let painted = b.variable(out_vec4, None, StorageClass::Output, None);
    b.decorate(
        painted,
        Decoration::Location,
        [Operand::LiteralBit32(LIGHT_LOCATION)],
    );
    let painted_value = constant(&mut b, feed.painted);
    outputs.push((painted, painted_value));
    // The draw's pass index (row 0 of the pass table), flat.
    let pass_ptr = b.type_pointer(None, StorageClass::Output, u32t);
    let pass = b.variable(pass_ptr, None, StorageClass::Output, None);
    b.decorate(
        pass,
        Decoration::Location,
        [Operand::LiteralBit32(PASS_LOCATION)],
    );
    b.decorate(pass, Decoration::Flat, []);
    let row = b.constant_bit32(u32t, 0);
    outputs.push((pass, row));
    let fn_t = b.type_function(void, []);
    let main = b
        .begin_function(void, None, FunctionControl::NONE, fn_t)
        .expect("function");
    b.begin_block(None).expect("block");
    let table = b.variable(fn_corners, None, StorageClass::Function, Some(corners));
    let i = b.load(i32t, None, index, None, []).expect("load");
    let corner = b.access_chain(fn_vec4, None, table, [i]).expect("chain");
    let corner = b.load(vec4, None, corner, None, []).expect("load");
    b.store(position, corner, None, []).expect("store");
    for &(var, value) in &outputs {
        b.store(var, value, None, []).expect("store");
    }
    b.ret().expect("ret");
    b.end_function().expect("end");
    let mut interface = vec![index, position];
    interface.extend(outputs.iter().map(|&(var, _)| var));
    b.entry_point(ExecutionModel::Vertex, main, "main", interface);
    b.module().assemble()
}

/// Runs `program` over one texel; `None` = skipped (no validator or device).
fn run(program: &Program, options: &Options, feed: &Feed) -> Option<[f32; 4]> {
    let translated = translate(program, options).expect("translates");
    let vertex = vertex_module(feed);
    for (words, name) in [(translated.words(), "picture"), (&vertex, "picture-vs")] {
        match validate(words, name)? {
            Ok(()) => {}
            Err(report) => panic!("{name} fails spirv-val:\n{report}"),
        }
    }
    let device = picture_device("the DX9S translator's pictures")?;
    Some(render(device, &translated, &vertex, feed))
}

/// The one device of the translator's and `dx9s.vert`'s pictures, or `None`
/// after announcing a skip. Each picture builds its own pipeline and resources
/// and records its own commands, so pictures running side by side do not meet.
pub(super) fn picture_device(what: &str) -> Option<&'static RenderDevice> {
    static DEVICE: OnceLock<Option<RenderDevice>> = OnceLock::new();
    let device = DEVICE.get_or_init(|| device_or_skip(what)).as_ref();
    if device.is_none() {
        println!("SKIPPED -- NOT A PASS: {what} needs a Vulkan device");
    }
    device
}

/// The harness's own vertex module (the fragment goes through
/// [`Translated::entry_point`], the production path).
fn vertex_entry(device: &RenderDevice, words: &[u32]) -> vulkano::shader::EntryPoint {
    // SAFETY: `ShaderModule::new` needs SPIR-V valid for the device. These
    // words are runtime-made by `vertex_module`, so the invariant is
    // established at run time: `run` passes them through
    // `spirv-val --target-env vulkan1.0` and stops before this call unless
    // they validate. Vulkan 1.0 is at or below every device Eden creates.
    let module = unsafe {
        ShaderModule::new(
            Arc::clone(device.device()),
            ShaderModuleCreateInfo::new(words),
        )
    }
    .expect("shader module");
    module.entry_point("main").expect("main")
}

#[allow(
    clippy::too_many_lines,
    reason = "one straight-line Vulkan setup, read top to bottom"
)]
fn render(device: &RenderDevice, fragment: &Translated, vertex: &[u32], feed: &Feed) -> [f32; 4] {
    let vk = device.device();
    let stages = [
        PipelineShaderStageCreateInfo::new(vertex_entry(device, vertex)),
        PipelineShaderStageCreateInfo::new(fragment.entry_point(device).expect("fragment module")),
    ];
    // The record set's arrays sized to what this picture binds (the
    // production layout's are the registries' capacities).
    let mut info = PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages);
    let set_at = usize::try_from(RECORD_SET).expect("small");
    if let Some(set) = info.set_layouts.get_mut(set_at) {
        let textures = u32::try_from(feed.textures.len().max(1)).expect("small");
        for (binding, layout) in &mut set.bindings {
            if [SAMPLERS_BINDING, TEXTURES_BINDING].contains(binding)
                || layout.descriptor_count == 0
            {
                layout.descriptor_count = if *binding == TEXTURES_BINDING {
                    textures
                } else {
                    1
                };
                layout.binding_flags |= DescriptorBindingFlags::PARTIALLY_BOUND;
            }
        }
    }
    let layout = PipelineLayout::new(
        Arc::clone(vk),
        info.into_pipeline_layout_create_info(Arc::clone(vk))
            .expect("layout info"),
    )
    .expect("layout");
    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("command buffer");
    let set_layout = layout.set_layouts().get(set_at);
    let declares =
        |binding: u32| set_layout.is_some_and(|set| set.bindings().contains_key(&binding));
    let host = || AllocationCreateInfo {
        memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
            | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
        ..AllocationCreateInfo::default()
    };
    let buffer_info = |usage| BufferCreateInfo {
        usage,
        ..BufferCreateInfo::default()
    };
    let mut writes = Vec::new();
    // The pass table's row 0: the feed's constants, sampler `s#` at the
    // `#`-th fed texture and the one sampler state.
    let mut images = [0_u32; MAX_SAMPLERS as usize];
    for (k, (s, _, _)) in feed.textures.iter().enumerate() {
        images[usize::from(*s)] = u32::try_from(k).expect("small");
    }
    if declares(PASSES_BINDING) {
        let row = PassRecord {
            constants: feed.constants,
            images,
            samplers: [0; MAX_SAMPLERS as usize],
            vertex: VertexUniform {
                keys: [[0; 4]; 2],
                config: [0; 4],
                tex_trans: [[0.0; 4]; 16],
                vs_constants: [[0.0; 4]; 32],
            },
        };
        let table = Buffer::from_iter(
            device.memory_allocator(),
            buffer_info(BufferUsage::STORAGE_BUFFER),
            host(),
            [row],
        )
        .expect("pass table");
        writes.push(WriteDescriptorSet::buffer(PASSES_BINDING, table));
    }
    if declares(RENDER_STATE_BINDING) {
        let block = Buffer::from_iter(
            device.memory_allocator(),
            buffer_info(BufferUsage::UNIFORM_BUFFER),
            host(),
            [
                feed.haze,
                [0.0; 4],
                [0.0; 4],
                feed.haze_far[0],
                feed.haze_far[1],
                [0.0; 4],
            ],
        )
        .expect("render state");
        writes.push(WriteDescriptorSet::buffer(RENDER_STATE_BINDING, block));
    }
    let nearest = Sampler::new(
        Arc::clone(vk),
        SamplerCreateInfo {
            mag_filter: Filter::Nearest,
            min_filter: Filter::Nearest,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..SamplerCreateInfo::default()
        },
    )
    .expect("sampler");
    if declares(SAMPLERS_BINDING) {
        writes.push(WriteDescriptorSet::sampler_array(
            SAMPLERS_BINDING,
            0,
            [nearest],
        ));
    }
    let views: Vec<_> = feed
        .textures
        .iter()
        .map(|(_, extent, rgba)| {
            upload_rgba8(
                device,
                &mut builder,
                extent[0],
                extent[1],
                rgba,
                MipChain::Single,
            )
            .expect("texture")
        })
        .collect();
    if declares(TEXTURES_BINDING) && !views.is_empty() {
        writes.push(WriteDescriptorSet::image_view_array(
            TEXTURES_BINDING,
            0,
            views,
        ));
    }
    let set = set_layout.filter(|_| !writes.is_empty()).map(|set_layout| {
        DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(set_layout),
            writes,
            [],
        )
        .expect("descriptor set")
    });
    // SAFETY: the draw needs every resource the pipeline's shaders use bound
    // and valid. The vertex stage reads only `gl_VertexIndex` (no vertex
    // buffers; 3 vertices index the 3-element corner table); the fragment
    // stage's record set is built just above from the pipeline's own layout:
    // the pass table's one row (the vertex stage's flat pass index is 0), the
    // render state, the one sampler and the fed textures, each picture
    // feeding the textures its program samples (`Translated` names them);
    // the arrays are partially bound and sized to the feed.
    unsafe {
        one_texel(
            device,
            stages,
            VertexInputState::default(),
            Arc::clone(&layout),
            builder,
            |builder| {
                if let Some(set) = set {
                    builder
                        .bind_descriptor_sets(
                            PipelineBindPoint::Graphics,
                            Arc::clone(&layout),
                            RECORD_SET,
                            set,
                        )
                        .expect("bind set");
                }
            },
        )
    }
}

/// Draws three vertices into one `R32G32B32A32_SFLOAT` texel cleared to
/// [`CLEARED`] and reads it back. `builder` may hold uploads already; `bind`
/// binds what the draw reads.
///
/// # Safety
///
/// `bind` binds every descriptor set and vertex buffer the `stages` use, each
/// valid for three vertices.
#[allow(
    clippy::too_many_lines,
    reason = "one straight-line Vulkan setup, read top to bottom"
)]
pub(super) unsafe fn one_texel(
    device: &RenderDevice,
    stages: [PipelineShaderStageCreateInfo; 2],
    vertex_input: VertexInputState,
    layout: Arc<PipelineLayout>,
    mut builder: AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    bind: impl FnOnce(&mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>),
) -> [f32; 4] {
    const FORMAT: Format = Format::R32G32B32A32_SFLOAT;
    let vk = device.device();
    let render_pass = vulkano::single_pass_renderpass!(
        Arc::clone(vk),
        attachments: {
            color: { format: FORMAT, samples: 1, load_op: Clear, store_op: Store },
        },
        pass: { color: [color], depth_stencil: {} },
    )
    .expect("render pass");
    let subpass = Subpass::from(Arc::clone(&render_pass), 0).expect("subpass");
    let pipeline = GraphicsPipeline::new(
        Arc::clone(vk),
        None,
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(vertex_input),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState {
                viewports: [Viewport {
                    offset: [0.0, 0.0],
                    extent: [1.0, 1.0],
                    depth_range: 0.0..=1.0,
                }]
                .into_iter()
                .collect(),
                ..ViewportState::default()
            }),
            rasterization_state: Some(RasterizationState::default()),
            multisample_state: Some(MultisampleState::default()),
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                1,
                ColorBlendAttachmentState::default(),
            )),
            subpass: Some(subpass.into()),
            ..GraphicsPipelineCreateInfo::layout(layout)
        },
    )
    .expect("pipeline");
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: FORMAT,
            extent: [1, 1, 1],
            usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::TRANSFER_SRC,
            ..ImageCreateInfo::default()
        },
        AllocationCreateInfo::default(),
    )
    .expect("target");
    let framebuffer = Framebuffer::new(
        Arc::clone(&render_pass),
        FramebufferCreateInfo {
            attachments: vec![ImageView::new_default(Arc::clone(&image)).expect("view")],
            ..FramebufferCreateInfo::default()
        },
    )
    .expect("framebuffer");
    let readback = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_DST,
            ..BufferCreateInfo::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_RANDOM_ACCESS,
            ..AllocationCreateInfo::default()
        },
        [0.0_f32; 4],
    )
    .expect("readback");
    builder
        .begin_render_pass(
            RenderPassBeginInfo {
                clear_values: vec![Some(ClearValue::Float(CLEARED))],
                ..RenderPassBeginInfo::framebuffer(framebuffer)
            },
            SubpassBeginInfo {
                contents: SubpassContents::Inline,
                ..SubpassBeginInfo::default()
            },
        )
        .expect("begin")
        .bind_pipeline_graphics(pipeline)
        .expect("bind pipeline");
    bind(&mut builder);
    // SAFETY: the caller's `bind` bound what the shaders use (above).
    unsafe { builder.draw(3, 1, 0, 0) }.expect("draw");
    builder
        .end_render_pass(SubpassEndInfo::default())
        .expect("end")
        .copy_image_to_buffer(CopyImageToBufferInfo::image_buffer(image, readback.clone()))
        .expect("readback copy");
    let commands = builder.build().expect("build");
    vulkano::sync::now(Arc::clone(vk))
        .then_execute(Arc::clone(device.queue()), commands)
        .expect("execute")
        .then_signal_fence_and_flush()
        .expect("flush")
        .wait(None)
        .expect("wait");
    let texel = readback.read().expect("map");
    [texel[0], texel[1], texel[2], texel[3]]
}

/// Exact, NaN equal to NaN.
fn assert_exact(got: [f32; 4], want: [f32; 4], what: &str) {
    let same = got
        .iter()
        .zip(&want)
        .all(|(g, w)| g.to_bits() == w.to_bits() || (g.is_nan() && w.is_nan()));
    assert!(same, "{what}: got {got:?}, want {want:?}");
}

fn assert_close(got: [f32; 4], want: [f32; 4], what: &str) {
    let near = got
        .iter()
        .zip(&want)
        .all(|(g, w)| (g.is_nan() && w.is_nan()) || (g - w).abs() <= CLOSE * w.abs().max(1.0));
    assert!(near, "{what}: got {got:?}, want {want:?}");
}

/// `op r0, c0[, c1[, c2]]` in `ps_2_0` under `dialect`.
fn op_picture(op: Op, sources: usize, feed: &Feed, dialect: Dialect) -> Option<[f32; 4]> {
    let all = [
        src(File::Const, 0),
        src(File::Const, 1),
        src(File::Const, 2),
    ];
    let program = ps20(vec![ins(op, dst(File::Temp, 0, FULL), &all[..sources])]);
    run(&program, &options(dialect), feed)
}

/// **The arithmetic** — `add sub mul mad rcp dp3 dp4 min max frc` on exact
/// constants. Fails on: an operand order swapped (`sub`, `mad`'s addend), `dp3`
/// reading `.w`, `dp4` not, a scalar result not replicated, `min`/`max`
/// crossed.
#[test]
fn the_arithmetic_computes_d3d9s_values() {
    let feed = constants(&[
        (0, [1.0, 2.0, 3.0, 4.0]),
        (1, [0.5, 4.0, -1.0, 2.0]),
        (2, [10.0, 20.0, 30.0, 40.0]),
    ]);
    let cases: [(Op, usize, [f32; 4]); 9] = [
        (Op::Add, 2, [1.5, 6.0, 2.0, 6.0]),
        (Op::Sub, 2, [0.5, -2.0, 4.0, 2.0]),
        (Op::Mul, 2, [0.5, 8.0, -3.0, 8.0]),
        (Op::Mad, 3, [10.5, 28.0, 27.0, 48.0]),
        (Op::Dp3, 2, [5.5; 4]),
        (Op::Dp4, 2, [13.5; 4]),
        (Op::Min, 2, [0.5, 2.0, -1.0, 2.0]),
        (Op::Max, 2, [1.0, 4.0, 3.0, 4.0]),
        (Op::Slt, 2, [0.0, 1.0, 0.0, 0.0]),
    ];
    for (op, n, want) in cases {
        let Some(got) = op_picture(op, n, &feed, Dialect::D3d9) else {
            return;
        };
        assert_exact(got, want, &format!("{op:?}"));
    }
    let Some(sge) = op_picture(Op::Sge, 2, &feed, Dialect::D3d9) else {
        return;
    };
    assert_exact(sge, [1.0, 0.0, 1.0, 1.0], "sge");
    let fractions = constants(&[(0, [-1.25, 2.75, 0.5, 4.0])]);
    let Some(rcp) = op_picture(Op::Rcp, 1, &fractions, Dialect::D3d9) else {
        return;
    };
    assert_close(rcp, [-0.8, 1.0 / 2.75, 2.0, 0.25], "rcp");
    let Some(frc) = op_picture(Op::Frc, 1, &fractions, Dialect::D3d9) else {
        return;
    };
    assert_exact(frc, [0.75, 0.75, 0.5, 0.0], "frc");
}

/// **`exp`, `log`, `pow`, `rsq` take `|x|` where D3D9 says so** — `log` and
/// `pow` in both dialects, `rsq` in D3D9 only. The GLSL `inversesqrt(x)` of
/// a negative is undefined (SPIR-V `InverseSqrt`), so it is pinned on a
/// positive value only. Fails on: the `abs` dropped from `log` / `pow` / D3D9
/// `rsq`.
#[test]
fn the_transcendentals_take_the_absolute_value_d3d9_names() {
    let feed = constants(&[(0, [3.0, -8.0, -4.0, 0.25]), (1, [3.0, 2.0, 0.5, 2.0])]);
    let Some(exp) = op_picture(Op::Exp, 1, &feed, Dialect::D3d9) else {
        return;
    };
    assert_close(
        exp,
        [8.0, 1.0 / 256.0, 1.0 / 16.0, 2.0_f32.powf(0.25)],
        "exp",
    );
    let Some(log) = op_picture(Op::Log, 1, &feed, Dialect::D3d9) else {
        return;
    };
    assert_close(log, [3.0_f32.log2(), 3.0, 2.0, -2.0], "log |x|");
    let Some(pow) = op_picture(Op::Pow, 2, &feed, Dialect::D3d9) else {
        return;
    };
    assert_close(pow, [27.0, 64.0, 2.0, 0.0625], "pow |a|");
    let Some(rsq) = op_picture(Op::Rsq, 1, &feed, Dialect::D3d9) else {
        return;
    };
    assert_close(
        rsq,
        [1.0 / 3.0_f32.sqrt(), 1.0 / 8.0_f32.sqrt(), 0.5, 2.0],
        "rsq |x| (D3D9)",
    );
    let Some(client) = op_picture(Op::Rsq, 1, &feed, Dialect::ClientGlsl) else {
        return;
    };
    assert_close(
        [client[0], client[3], 0.0, 0.0],
        [1.0 / 3.0_f32.sqrt(), 2.0, 0.0, 0.0],
        "rsq x (client)",
    );
}

/// **`cmp` on a NaN `a`** — D3D9 `a >= 0 ? b : c` takes `c`, the GLSL
/// `mix(b, c, a < 0)` takes `b`; on ordinary values both pick by sign, `-0`
/// counting as `>= 0`. Fails on: the dialects' forms swapped, or `b` and `c`
/// crossed.
#[test]
fn cmp_picks_by_sign_and_each_dialect_its_nan() {
    let feed = constants(&[(0, [-1.0, -0.0, 2.0, NAN]), (1, [10.0; 4]), (2, [20.0; 4])]);
    let Some(d3d9) = op_picture(Op::Cmp, 3, &feed, Dialect::D3d9) else {
        return;
    };
    assert_exact(d3d9, [20.0, 10.0, 10.0, 20.0], "cmp (D3D9)");
    let Some(client) = op_picture(Op::Cmp, 3, &feed, Dialect::ClientGlsl) else {
        return;
    };
    assert_exact(client, [20.0, 10.0, 10.0, 10.0], "cmp (client)");
}

/// **`lrp a, b, c` = `a * (b - c) + c`**, and `cnd` — per component from
/// `ps_1_4`, on `a.w` below it, strictly `> 0.5`. Fails on: `lrp`'s ends
/// crossed; `cnd` taking `>=`, or per component in `ps_1_1`.
#[test]
fn lrp_and_cnd_choose_d3d9s_way() {
    let feed = constants(&[(0, [0.25, 0.5, 0.75, 1.0]), (1, [4.0; 4]), (2, [8.0; 4])]);
    let Some(lrp) = op_picture(Op::Lrp, 3, &feed, Dialect::D3d9) else {
        return;
    };
    assert_exact(lrp, [7.0, 6.0, 5.0, 4.0], "lrp");
    let cnd = |version, a| {
        ps1(
            version,
            vec![
                ins(Op::Mov, dst(File::Temp, 1, FULL), &[src(File::Const, 0)]),
                ins(
                    Op::Cnd,
                    dst(File::Temp, 0, FULL),
                    &[a, src(File::Const, 1), src(File::Const, 2)],
                ),
            ],
        )
    };
    let per_component = constants(&[(0, [0.5, 0.6, 0.4, 0.75]), (1, [1.0; 4]), (2, [2.0; 4])]);
    let Some(ps14) = run(
        &cnd(PS_1_4, src(File::Temp, 1)),
        &options(Dialect::D3d9),
        &per_component,
    ) else {
        return;
    };
    assert_exact(ps14, [2.0, 1.0, 2.0, 1.0], "cnd ps_1_4");
    let Some(ps11) = run(
        &cnd(PS_1_1, swizzled(src(File::Temp, 1), WWWW)),
        &options(Dialect::D3d9),
        &per_component,
    ) else {
        return;
    };
    assert_exact(ps11, [1.0; 4], "cnd ps_1_1 on a.w");
    // An unreplicated source still decides on `.w` below `ps_1_4` (D3D9 admits
    // only `r0.a`).
    let Some(unreplicated) = run(
        &cnd(PS_1_1, src(File::Temp, 1)),
        &options(Dialect::D3d9),
        &per_component,
    ) else {
        return;
    };
    assert_exact(unreplicated, [1.0; 4], "cnd ps_1_1 on a.xyzw takes a.w");
}

/// **Every source modifier, and swizzle before it.** Fails on: `_bx2` as `2x +
/// 1`, bias without the half, complement as `x - 1`, the swizzle applied after
/// (it commutes for these — so the swizzle is also checked on its own).
#[test]
fn source_modifiers_and_swizzles_are_d3d9s() {
    let feed = constants(&[(0, [0.25, 1.0, -0.5, 0.0])]);
    let cases = [
        (Modifier::Negate, [-0.25, -1.0, 0.5, -0.0]),
        (Modifier::Bias, [-0.25, 0.5, -1.0, -0.5]),
        (Modifier::BiasNegate, [0.25, -0.5, 1.0, 0.5]),
        (Modifier::Sign, [-0.5, 1.0, -2.0, -1.0]),
        (Modifier::SignNegate, [0.5, -1.0, 2.0, 1.0]),
        (Modifier::Complement, [0.75, 0.0, 1.5, 1.0]),
        (Modifier::X2, [0.5, 2.0, -1.0, 0.0]),
        (Modifier::X2Negate, [-0.5, -2.0, 1.0, -0.0]),
        (Modifier::Abs, [0.25, 1.0, 0.5, 0.0]),
        (Modifier::AbsNegate, [-0.25, -1.0, -0.5, -0.0]),
    ];
    for (modifier, want) in cases {
        let program = ps20(vec![ins(
            Op::Mov,
            dst(File::Temp, 0, FULL),
            &[modified(src(File::Const, 0), modifier)],
        )]);
        let Some(got) = run(&program, &options(Dialect::D3d9), &feed) else {
            return;
        };
        assert_exact(got, want, &format!("{modifier:?}"));
    }
    let program = ps20(vec![
        ins(Op::Mov, dst(File::Temp, 0, FULL), &[src(File::Const, 1)]),
        ins(
            Op::Mov,
            dst(File::Temp, 0, 0b0101),
            &[swizzled(src(File::Const, 0), [3, 2, 1, 0])],
        ),
    ]);
    let feed = constants(&[(0, [1.0, 2.0, 3.0, 4.0]), (1, [9.0; 4])]);
    let Some(got) = run(&program, &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_exact(got, [4.0, 9.0, 2.0, 9.0], "mov r0.xz, c0.wzyx over r0 = 9");
}

/// **The destination: D3D9 scales then saturates; the GLSL form drops `_sat`
/// beside a shift**; `_d2` halves; `nrm` writes `.xyz` normalised. Fails on:
/// saturate before the shift (D3D9 → 1.5), the GLSL form's clamp kept (→ 1.0),
/// the shift's sign read backwards.
#[test]
fn the_destination_shift_and_saturate_follow_each_dialect() {
    let feed = constants(&[(0, [0.75, -0.25, 0.25, 3.0])]);
    let shifted = |shift: i8, saturate: bool| {
        let mut program = ps20(vec![ins(
            Op::Mov,
            dst(File::Temp, 0, FULL),
            &[src(File::Const, 0)],
        )]);
        program.instructions[0].dst.shift = shift;
        program.instructions[0].dst.saturate = saturate;
        program
    };
    let Some(d3d9) = run(&shifted(1, true), &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_exact(d3d9, [1.0, 0.0, 0.5, 1.0], "_x2_sat (D3D9)");
    let Some(client) = run(&shifted(1, true), &options(Dialect::ClientGlsl), &feed) else {
        return;
    };
    assert_exact(client, [1.5, -0.5, 0.5, 6.0], "_x2_sat (client: no clamp)");
    let Some(sat) = run(&shifted(0, true), &options(Dialect::ClientGlsl), &feed) else {
        return;
    };
    assert_exact(sat, [0.75, 0.0, 0.25, 1.0], "_sat alone (client clamps)");
    let Some(halved) = run(&shifted(-1, false), &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_exact(halved, [0.375, -0.125, 0.125, 1.5], "_d2");
    let nrm = ps20(vec![ins(
        Op::Nrm,
        dst(File::Temp, 0, XYZ),
        &[src(File::Const, 1)],
    )]);
    let feed = constants(&[(1, [3.0, 0.0, 4.0, 7.0])]);
    for dialect in [Dialect::D3d9, Dialect::ClientGlsl] {
        let Some(got) = run(&nrm, &options(dialect), &feed) else {
            return;
        };
        assert_close(got, [0.6, 0.0, 0.8, 0.0], &format!("nrm ({dialect:?})"));
    }
}

/// **Co-issued instructions read before either writes (D3D9); the GLSL form
/// runs them in order**, and a `def` is the program's own constant, not the
/// block's. Fails on: the D3D9 group stored as it goes; the `def` read from the
/// block.
#[test]
fn co_issue_and_defs_are_d3d9s() {
    let mut program = ps1(
        PS_1_1,
        vec![
            ins(Op::Mov, dst(File::Temp, 0, XYZ), &[src(File::Const, 0)]),
            ins(
                Op::Mov,
                dst(File::Temp, 0, 0b1000),
                &[swizzled(src(File::Temp, 0), [0; 4])],
            ),
        ],
    );
    program.instructions[1].co_issue = true;
    let feed = constants(&[(0, [0.5, 0.25, 0.125, 0.0])]);
    let Some(d3d9) = run(&program, &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_exact(
        d3d9,
        [0.5, 0.25, 0.125, 0.0],
        "co-issue reads r0.w before the write",
    );
    let Some(client) = run(&program, &options(Dialect::ClientGlsl), &feed) else {
        return;
    };
    assert_exact(client, [0.5, 0.25, 0.125, 0.5], "client: in order");
    let mut def = ps20(vec![ins(
        Op::Add,
        dst(File::Temp, 0, FULL),
        &[src(File::Const, 1), src(File::Const, 2)],
    )]);
    def.defs = vec![(1, [1.0_f32, 2.0, 3.0, 4.0].map(f32::to_bits))];
    let feed = constants(&[(1, [100.0; 4]), (2, [0.5; 4])]);
    let Some(got) = run(&def, &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_exact(got, [1.5, 2.5, 3.5, 4.5], "def c1 + c2");
}

/// **The inputs: `t#` at its set, `v#` at its colour, and `ps_1_1`
/// `texcoord t#` = `saturate(t.xyz), 1`.** Fails on: a set or colour read from
/// the wrong location; `texcoord` unclamped or keeping `w`.
#[test]
fn the_inputs_arrive_where_the_contract_puts_them() {
    let mut feed = Feed::default();
    feed.texcoords[3] = [1.5, -0.5, 0.25, 9.0];
    feed.colours[1] = [0.125, 0.25, 0.5, 1.0];
    let program = ps20(vec![ins(
        Op::Add,
        dst(File::Temp, 0, FULL),
        &[src(File::Texture, 3), src(File::Input, 1)],
    )]);
    let Some(got) = run(&program, &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_close(got, [1.625, -0.25, 0.75, 10.0], "t3 + v1");
    let program = ps1(
        PS_1_1,
        vec![
            ins(Op::TexCoord, dst(File::Texture, 3, FULL), &[]),
            ins(Op::Mov, dst(File::Temp, 0, FULL), &[src(File::Texture, 3)]),
        ],
    );
    let Some(got) = run(&program, &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_close(got, [1.0, 0.0, 0.25, 1.0], "texcoord t3");
}

/// A 2x1 texture, red left and green right, at sampler `s`.
fn red_green(s: u16) -> (u16, [u32; 2], Vec<u8>) {
    (s, [2, 1], [RED, GREEN].concat())
}

fn rgba(texel: [u8; 4]) -> [f32; 4] {
    texel.map(|c| f32::from(c) / 255.0)
}

/// **The texture reads** — `ps_1_1` `tex t#` (sampler and set by the
/// destination, a projected stage dividing by `w`), `ps_1_4` `texld` with
/// `_dw` (D3D9 divides, the GLSL form does not), `ps_2_0` `texld` / `texldp`.
/// At `t = (0.75, 0.5, 0, 2)` a divide lands on red, none on green. Fails on:
/// the sampler taken from the source, the divide dropped (D3D9) or applied
/// (GLSL), `texldp` unprojected.
#[test]
fn the_texture_reads_sample_where_each_form_says() {
    let mut feed = Feed::default();
    feed.texcoords[1] = [0.75, 0.5, 0.0, 2.0];
    feed.textures = vec![red_green(1)];
    let tex = ps1(
        PS_1_1,
        vec![
            ins(Op::TexLd, dst(File::Texture, 1, FULL), &[]),
            ins(Op::Mov, dst(File::Temp, 0, FULL), &[src(File::Texture, 1)]),
        ],
    );
    let Some(plain) = run(&tex, &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_exact(plain, rgba(GREEN), "tex t1");
    let projected = Options {
        projected: 1 << 1,
        ..options(Dialect::D3d9)
    };
    let Some(divided) = run(&tex, &projected, &feed) else {
        return;
    };
    assert_exact(divided, rgba(RED), "tex t1, stage 1 projected");
    let texld = ps1(
        PS_1_4,
        vec![
            ins(
                Op::TexLd,
                dst(File::Temp, 1, FULL),
                &[modified(src(File::Texture, 1), Modifier::DivideW)],
            ),
            ins(Op::Mov, dst(File::Temp, 0, FULL), &[src(File::Temp, 1)]),
        ],
    );
    let Some(d3d9) = run(&texld, &options(Dialect::D3d9), &feed) else {
        return;
    };
    assert_exact(d3d9, rgba(RED), "texld r1, t1_dw (D3D9)");
    let Some(client) = run(&texld, &options(Dialect::ClientGlsl), &feed) else {
        return;
    };
    assert_exact(client, rgba(GREEN), "texld r1, t1_dw (client: no divide)");
    for (form, want) in [(TexForm::Plain, GREEN), (TexForm::Project, RED)] {
        let mut program = ps20(vec![ins(
            Op::TexLd,
            dst(File::Temp, 0, FULL),
            &[src(File::Texture, 1), src(File::Sampler, 1)],
        )]);
        program.samplers = vec![(1, SamplerKind::Dim2)];
        program.instructions[0].tex = form;
        let Some(got) = run(&program, &options(Dialect::D3d9), &feed) else {
            return;
        };
        assert_exact(got, rgba(want), &format!("ps_2_0 texld {form:?}"));
    }
}

/// **`texkill` discards on a negative `.x`, `.y` or `.z` — not `.w`.**
/// Fails on: the test inverted, `.w` included, or nothing discarded. The
/// cleared texel shows a discard.
#[test]
fn texkill_discards_on_a_negative_xyz() {
    let program = ps1(
        PS_1_1,
        vec![
            ins(Op::TexKill, dst(File::Texture, 0, FULL), &[]),
            ins(Op::Mov, dst(File::Temp, 0, FULL), &[src(File::Const, 0)]),
        ],
    );
    let mut feed = constants(&[(0, [1.0; 4])]);
    for (coord, kept) in [
        ([0.5, 0.5, 0.5, -1.0], true),
        ([0.5, -0.1, 0.5, 1.0], false),
        ([0.0, 0.0, -0.0, 0.0], true),
    ] {
        feed.texcoords[0] = coord;
        let Some(got) = run(&program, &options(Dialect::D3d9), &feed) else {
            return;
        };
        let want = if kept { [1.0; 4] } else { CLEARED };
        assert_exact(got, want, &format!("texkill at {coord:?}"));
    }
}

/// **The alpha test cuts on the PROGRAM'S output alpha** (`add r0, c0, c0`
/// doubles it), in both dialects: `GREATEREQUAL` 0.5 keeps `2a >= 0.5` (the
/// equal case kept), `LESSEQUAL` 0.5 keeps `2a <= 0.5`; a NaN alpha is kept
/// either way (`mesh.frag`'s ordered compare). A kept colour is the
/// program's, untouched. Fails on: the test on the input alpha, inverted,
/// strict, a NaN cut. The cleared texel shows a cut.
#[test]
fn the_alpha_test_cuts_on_the_programs_output_alpha() {
    const REFERENCE: f32 = 0.5;
    let program = ps1(
        PS_1_1,
        vec![ins(
            Op::Add,
            dst(File::Temp, 0, FULL),
            &[src(File::Const, 0), src(File::Const, 0)],
        )],
    );
    for dialect in [Dialect::D3d9, Dialect::ClientGlsl] {
        for (greater_equal, alpha, kept) in [
            (true, 0.3, true),
            (true, 0.25, true),
            (true, 0.2, false),
            (true, NAN, true),
            (false, 0.3, false),
            (false, 0.25, true),
            (false, 0.2, true),
            (false, NAN, true),
        ] {
            let options = Options {
                epilogue: Epilogue {
                    alpha_test: Some(AlphaTest {
                        greater_equal,
                        reference: REFERENCE,
                    }),
                    fog: None,
                },
                ..options(dialect)
            };
            let feed = constants(&[(0, [0.1, 0.2, 0.3, alpha])]);
            let Some(got) = run(&program, &options, &feed) else {
                return;
            };
            let want = if kept {
                [0.2, 0.4, 0.6, alpha * 2.0]
            } else {
                CLEARED
            };
            assert_exact(
                got,
                want,
                &format!("{dialect:?} GE {greater_equal}, alpha {alpha}"),
            );
        }
    }
}

/// **The fog mixes the colour's RGB toward its target by the clamped fog
/// factor and leaves the alpha**: `mix(target, rgb, clamp(f, 0, 1))` for
/// the haze (the render-state block, its `.w` unread) and each grey target,
/// at `f` 0.25, above 1 (the colour) and below 0 (the target). Fails on: the
/// mix reversed, the factor unclamped, the alpha fogged, a grey target reading
/// the haze or the wrong grey, the haze's `.w` read.
#[test]
fn the_fog_mixes_rgb_toward_its_target_and_leaves_alpha() {
    const COLOUR: [f32; 4] = [0.8, 0.4, 0.2, 0.6];
    const HAZE: [f32; 4] = [0.1, 0.2, 0.3, 9.0];
    let program = ps1(
        PS_1_1,
        vec![ins(
            Op::Mov,
            dst(File::Temp, 0, FULL),
            &[src(File::Const, 0)],
        )],
    );
    let mut feed = constants(&[(0, COLOUR)]);
    feed.haze = HAZE;
    for (target, toward) in [
        (FogTarget::Haze, [HAZE[0], HAZE[1], HAZE[2]]),
        (FogTarget::Black, [0.0; 3]),
        (FogTarget::White, [1.0; 3]),
        (FogTarget::Grey, [127.0 / 255.0; 3]),
    ] {
        for (fog, kept) in [(0.25, 0.25), (1.5, 1.0), (-0.5, 0.0)] {
            feed.fog = fog;
            let options = Options {
                epilogue: Epilogue {
                    alpha_test: None,
                    fog: Some(target),
                },
                ..options(Dialect::D3d9)
            };
            let Some(got) = run(&program, &options, &feed) else {
                return;
            };
            let mix = |c: usize| toward[c] * (1.0 - kept) + COLOUR[c] * kept;
            assert_close(
                got,
                [mix(0), mix(1), mix(2), COLOUR[3]],
                &format!("{target:?} at fog {fog}"),
            );
            assert_eq!(got[3].to_bits(), COLOUR[3].to_bits(), "{target:?}: alpha");
        }
    }
}

/// The painted light scales the colour before the fog, never the alpha or the
/// haze, and a light of 1 leaves every bit.
///
/// Fails when the alpha is scaled too.
#[test]
fn the_painted_light_scales_the_colour_under_the_fog() {
    const COLOUR: [f32; 4] = [0.8, 0.4, 0.2, 0.6];
    const LIGHT: [f32; 4] = [0.25, 0.5, 0.75, 0.0];
    let program = ps1(
        PS_1_1,
        vec![ins(
            Op::Mov,
            dst(File::Temp, 0, FULL),
            &[src(File::Const, 0)],
        )],
    );
    let mut feed = constants(&[(0, COLOUR)]);
    feed.haze = [0.1, 0.2, 0.3, 9.0];
    feed.fog = 0.25;
    let picture = |painted: bool, feed: &Feed| {
        let options = Options {
            epilogue: Epilogue {
                alpha_test: None,
                fog: Some(FogTarget::Haze),
            },
            painted,
            ..options(Dialect::D3d9)
        };
        run(&program, &options, feed)
    };
    let (Some(plain), Some(whole)) = (picture(false, &feed), picture(true, &feed)) else {
        return;
    };
    assert_eq!(plain.map(f32::to_bits), whole.map(f32::to_bits));
    feed.painted = LIGHT;
    let got = picture(true, &feed).expect("the device is there");
    let want = [0, 1, 2].map(|c| feed.haze[c] * 0.75 + COLOUR[c] * LIGHT[c] * 0.25);
    assert_close(got, [want[0], want[1], want[2], COLOUR[3]], "painted");
}

/// The haze goes over to its far colour by the depth terms, whatever the fog
/// factor; with no fog and one colour near and far it is that colour to the
/// bit. The pixel is at depth 1.
///
/// Fails when the haze's own colour is taken whatever the depth.
#[test]
fn the_haze_goes_over_to_its_far_colour_with_depth() {
    let program = ps1(
        PS_1_1,
        vec![ins(
            Op::Mov,
            dst(File::Temp, 0, FULL),
            &[src(File::Const, 0)],
        )],
    );
    let options = Options {
        epilogue: Epilogue {
            alpha_test: None,
            fog: Some(FogTarget::Haze),
        },
        ..options(Dialect::D3d9)
    };
    let mut feed = constants(&[(0, [0.0, 0.0, 0.0, 1.0])]);
    feed.fog = 0.0;
    feed.haze = [0.1, 0.2, 0.3, 9.0];
    let far = [0.9, 0.7, 0.5, 0.0];
    for (terms, near) in [([0.0, 1.0], 1.0), ([-0.75, 1.0], 0.25), ([-2.0, 1.0], 0.0)] {
        feed.haze_far = [far, [terms[0], terms[1], 0.0, 0.0]];
        let Some(got) = run(&program, &options, &feed) else {
            return;
        };
        let want = [0, 1, 2].map(|c| far[c] * (1.0 - near) + feed.haze[c] * near);
        assert_close(got, [want[0], want[1], want[2], 1.0], &format!("{terms:?}"));
    }
    let one = feed.haze;
    feed.haze_far = [[one[0], one[1], one[2], 0.0], [0.0, 1.0, 0.0, 0.0]];
    let got = run(&program, &options, &feed).expect("the device is there");
    assert_eq!(got[..3], one[..3], "one colour: itself, exactly");
}
