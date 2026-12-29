#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    reason = "test fixtures: small literal indices and counts; one straight-line Vulkan setup"
)]

//! `dx9s.vert` run on a device: each key arm and each lighting mode written
//! into one `R32G32B32A32_SFLOAT` texel by a fragment stage that copies one
//! varying out FLAT (the provoking vertex's value, so no interpolation), and
//! compared with the generator's formulas computed here from the client's
//! formulas, not from the shader. With no device the test is
//! a loud skip (`EDEN_REQUIRE_VULKAN=1` makes it a failure).

use std::sync::Arc;

use eden_math::v3::{dot, normalize, sub};
use rspirv::{
    binary::Assemble,
    dr::{Builder, Operand},
    spirv::{
        AddressingModel, Capability, Decoration, ExecutionMode, ExecutionModel, FunctionControl,
        MemoryModel, StorageClass,
    },
};
use vulkano::{
    buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage},
    command_buffer::{AutoCommandBufferBuilder, CommandBufferUsage},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    memory::allocator::{AllocationCreateInfo, MemoryTypeFilter},
    pipeline::{
        PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::vertex_input::{
            VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
            VertexInputState,
        },
        layout::PipelineDescriptorSetLayoutCreateInfo,
    },
    shader::{ShaderModule, ShaderModuleCreateInfo},
};

use super::draw::{mask_to_fragment, palette_set_with};
use super::gpu_tests::{one_texel, picture_device};
use super::record::{DrawRecord, PassRecord};
use super::tests::{FULL, dst, ins, options, ps20, src, validate};
use super::vertex::{KEY_NONE, VertexInputs, VertexUniform, entry_point};
use super::{Dialect, File, Op, Options, translate};
use crate::map_light::map_light_table as map_light_buffer;
use crate::{
    device::RenderDevice, fog::volume::AirVolume, light::LightRig, light::RIG_OMNI_SLOTS,
    map_light::DrawLights, shadow::receiver::ShadowReceiver,
};

/// Relative tolerance: unit vectors and a few products in `f32`.
const CLOSE: f32 = 1e-5;
/// Words per vertex: position 3, normal 3, uv0 2, group 1, uv1..3 2 each,
/// tangent 3, bitangent 3.
const VERTEX_WORDS: usize = 21;
/// `config.w`'s normal bit (`dx9s.vert` `CONFIG_HAS_NORMAL`).
const HAS_NORMAL: bool = true;

/// The provoking vertex (vertex 0) and the scene.
#[derive(Clone)]
struct Scene {
    /// Vertex 0's world position (= its NDC position: identity transforms).
    position: [f32; 3],
    normal: [f32; 3],
    uv: [[f32; 2]; 4],
    /// The look-at's three rows (`Camera::view_rows`).
    view_rows: [[f32; 4]; 3],
    rig: LightRig,
    /// The authored tangent frame (raw, as the file stores it).
    tangent: [f32; 3],
    bitangent: [f32; 3],
    /// The push-constant model matrix, column-major (identity but in the
    /// tangent test, whose expectations apply it).
    model: [f32; 16],
    /// Bind `ShadowReceiver::shadowed_for_test` (the sun's shadow 0 at the
    /// pixel) instead of production's inactive placeholder.
    shadowed: bool,
    /// The draw's flag word (`base_and_flag.w`, `GpuMesh::flag_word`).
    flag_word: f32,
}

fn scene() -> Scene {
    // A rotation about z by 90 degrees, then a translation: orthonormal rows.
    let view_rows = [
        [0.0, 1.0, 0.0, 0.5],
        [-1.0, 0.0, 0.0, -0.25],
        [0.0, 0.0, 1.0, 3.0],
    ];
    let n = normalize([0.3, -0.5, 0.8]);
    let key = normalize([0.2, -0.4, 0.9]);
    let fill = normalize([-0.6, 0.1, 0.3]);
    let mut omni_pos_far = [[0.0; 4]; RIG_OMNI_SLOTS];
    let mut omni_colour_ref = [[0.0; 4]; RIG_OMNI_SLOTS];
    omni_pos_far[0] = [0.5, -2.0, 2.0, 10.0];
    omni_colour_ref[0] = [0.2, 0.1, 0.05, 10.0 / 32.0];
    // Out of range: the hard gate.
    omni_pos_far[1] = [40.0, 0.0, 0.0, 5.0];
    omni_colour_ref[1] = [1.0, 1.0, 1.0, 5.0 / 32.0];
    Scene {
        position: [-1.0, -1.0, 0.5],
        normal: n,
        uv: [[0.25, 0.75], [0.5, -1.5], [2.0, 3.0], [0.125, 0.375]],
        view_rows,
        rig: LightRig {
            key_dir_intensity: [key[0], key[1], key[2], 0.8],
            key_colour: [0.9, 0.7, 0.5, 0.0],
            fill_dir_intensity: [fill[0], fill[1], fill[2], 0.5],
            fill_colour: [0.2, 0.3, 0.4, 0.0],
            ambient_colour: [0.1, 0.12, 0.14, 0.0],
            omni_count: [2.0, 0.0, 0.0, 0.0],
            omni_pos_far,
            omni_colour_ref,
            zone_key_dir: [0.0; 4],
            zone_key_colour: [0.0; 4],
            zone_fill_dir: [0.0; 4],
            zone_fill_colour: [0.0; 4],
            zone_ambient: [0.0; 4],
            constant_sun: [0.0; 4],
            painted_light: [0.0; 4],
        },
        // Unnormalised and not orthogonal: the client dots with them as they
        // are.
        tangent: [1.1, 0.3, -0.2],
        bitangent: [-0.1, 0.8, 0.5],
        model: IDENTITY,
        shadowed: false,
        flag_word: 0.0,
    }
}

fn rows3(rows: &[[f32; 4]; 3], v: [f32; 3], w: f32) -> [f32; 3] {
    rows.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + r[3] * w)
}

/// The generator's shared vectors for vertex 0.
struct Vectors {
    n_world: [f32; 3],
    n_view: [f32; 3],
    eye_world: [f32; 3],
    eye_view: [f32; 3],
}

fn vectors(s: &Scene) -> Vectors {
    let p_view = rows3(&s.view_rows, s.position, 1.0);
    // The camera position is `-R^T t`.
    let r = &s.view_rows;
    let eye = [0, 1, 2].map(|c| -(r[0][3] * r[0][c] + r[1][3] * r[1][c] + r[2][3] * r[2][c]));
    Vectors {
        n_world: normalize(s.normal),
        n_view: normalize(rows3(&s.view_rows, s.normal, 0.0)),
        eye_world: normalize(sub(eye, s.position)),
        eye_view: normalize(p_view).map(|x| -x),
    }
}

/// `R = 2(N.V)N - V`.
fn reflect(v: [f32; 3], n: [f32; 3]) -> [f32; 3] {
    let d = 2.0 * dot(v, n);
    [d * n[0] - v[0], d * n[1] - v[1], d * n[2] - v[2]]
}

/// A fragment module copying input `location` (flat) to output 0.
fn copy_module(location: u32) -> Vec<u32> {
    let mut b = Builder::new();
    b.set_version(1, 0);
    b.capability(Capability::Shader);
    b.memory_model(AddressingModel::Logical, MemoryModel::GLSL450);
    let void = b.type_void();
    let f32t = b.type_float(32, None);
    let vec4 = b.type_vector(f32t, 4);
    let in_vec4 = b.type_pointer(None, StorageClass::Input, vec4);
    let out_vec4 = b.type_pointer(None, StorageClass::Output, vec4);
    let input = b.variable(in_vec4, None, StorageClass::Input, None);
    b.decorate(
        input,
        Decoration::Location,
        [Operand::LiteralBit32(location)],
    );
    b.decorate(input, Decoration::Flat, []);
    let output = b.variable(out_vec4, None, StorageClass::Output, None);
    b.decorate(output, Decoration::Location, [Operand::LiteralBit32(0)]);
    let fn_t = b.type_function(void, []);
    let main = b
        .begin_function(void, None, FunctionControl::NONE, fn_t)
        .expect("function");
    b.begin_block(None).expect("block");
    let v = b.load(vec4, None, input, None, []).expect("load");
    b.store(output, v, None, []).expect("store");
    b.ret().expect("ret");
    b.end_function().expect("end");
    b.entry_point(ExecutionModel::Fragment, main, "main", [input, output]);
    b.execution_mode(main, ExecutionMode::OriginUpperLeft, []);
    b.module().assemble()
}

/// `mesh.vert`'s camera block.
#[derive(Clone, Copy, BufferContents)]
#[repr(C)]
struct CameraBlock {
    view_proj: [f32; 16],
    fog_params: [f32; 4],
    fog_colour: [f32; 4],
    view_rows: [[f32; 4]; 3],
    /// The time, the air's fog and its volume: off.
    air: [[f32; 4]; 8],
}

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// `dx9s.vert` over the scene with `block`, varying `location` read back;
/// `None` = skipped.
fn run(s: &Scene, block: &VertexUniform, location: u32) -> Option<[f32; 4]> {
    run_with(s, block, &copy_module(location))
}

/// `dx9s.vert` over the scene with `block` and a fragment stage of its own.
fn run_with(s: &Scene, block: &VertexUniform, fragment: &[u32]) -> Option<[f32; 4]> {
    match validate(fragment, "dx9s-vert-copy")? {
        Ok(()) => {}
        Err(report) => panic!("the fragment module fails spirv-val:\n{report}"),
    }
    let device = picture_device("dx9s.vert")?;
    Some(render(device, s, block, fragment))
}

/// The translated pixel program `mov r0, register`, as a map's pass has it, and
/// the scene drawn with it. Every constant is 1; `c0` is the sun's colour.
fn run_translated(s: &Scene, block: &VertexUniform, file: File, index: u16) -> Option<[f32; 4]> {
    let program = ps20(vec![ins(
        Op::Mov,
        dst(File::Temp, 0, FULL),
        &[src(file, index)],
    )]);
    let options = Options {
        ao: true,
        sun: u32::from(file == File::Const),
        ..options(Dialect::D3d9)
    };
    let translated = translate(&program, &options).expect("translates");
    run_with(s, block, translated.words())
}

fn render(device: &RenderDevice, s: &Scene, block: &VertexUniform, fragment: &[u32]) -> [f32; 4] {
    let vk = device.device();
    // SAFETY: `ShaderModule::new` needs SPIR-V valid for the device; these
    // words are the harness's own copy module or the translator's, which `run_with` passes through
    // `spirv-val --target-env vulkan1.0` and stops before this call unless it
    // validates. Vulkan 1.0 is at or below every device Eden creates.
    let copy = unsafe { ShaderModule::new(Arc::clone(vk), ShaderModuleCreateInfo::new(fragment)) }
        .expect("copy module")
        .entry_point("main")
        .expect("main");
    let stages = [
        PipelineShaderStageCreateInfo::new(entry_point(device).expect("dx9s.vert")),
        PipelineShaderStageCreateInfo::new(copy),
    ];
    // Production's layout (`draw::mask_to_fragment`): set 1 carries the whole
    // weather surface group, which `palette_set` writes only when complete.
    let mut info = PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages);
    mask_to_fragment(&mut info);
    let layout = PipelineLayout::new(
        Arc::clone(vk),
        info.into_pipeline_layout_create_info(Arc::clone(vk))
            .expect("layout info"),
    )
    .expect("layout");
    let attribute = |offset: usize, format: Format| VertexInputAttributeDescription {
        binding: 0,
        format,
        offset: u32::try_from(offset * 4).expect("small"),
        ..Default::default()
    };
    let vertex_input = VertexInputState::new()
        .binding(
            0,
            VertexInputBindingDescription {
                stride: u32::try_from(VERTEX_WORDS * 4).expect("small"),
                input_rate: VertexInputRate::Vertex,
                ..Default::default()
            },
        )
        .attribute(0, attribute(0, Format::R32G32B32_SFLOAT))
        .attribute(1, attribute(3, Format::R32G32B32_SFLOAT))
        .attribute(2, attribute(6, Format::R32G32_SFLOAT))
        .attribute(3, attribute(8, Format::R32_UINT))
        .attribute(4, attribute(9, Format::R32G32_SFLOAT))
        .attribute(5, attribute(11, Format::R32G32_SFLOAT))
        .attribute(6, attribute(13, Format::R32G32_SFLOAT))
        .attribute(7, attribute(15, Format::R32G32B32_SFLOAT))
        .attribute(8, attribute(18, Format::R32G32B32_SFLOAT));
    let host = || AllocationCreateInfo {
        memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
            | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
        ..AllocationCreateInfo::default()
    };
    let buffer_info = |usage| BufferCreateInfo {
        usage,
        ..BufferCreateInfo::default()
    };
    // Three vertices covering the texel; vertex 0 provokes.
    let corners = [s.position, [3.0, -1.0, 0.5], [-1.0, 3.0, 0.5]];
    let words: Vec<u32> = corners
        .iter()
        .flat_map(|p| {
            let mut v: Vec<u32> = p.iter().chain(&s.normal).map(|x| x.to_bits()).collect();
            v.extend(s.uv[0].map(f32::to_bits));
            v.push(0);
            for set in &s.uv[1..] {
                v.extend(set.map(f32::to_bits));
            }
            v.extend(s.tangent.iter().chain(&s.bitangent).map(|x| x.to_bits()));
            v
        })
        .collect();
    let vertices = Buffer::from_iter(
        device.memory_allocator(),
        buffer_info(BufferUsage::VERTEX_BUFFER),
        host(),
        words,
    )
    .expect("vertices");
    let rig = Buffer::from_data(
        device.memory_allocator(),
        buffer_info(BufferUsage::UNIFORM_BUFFER),
        host(),
        s.rig,
    )
    .expect("rig");
    let camera = Buffer::from_data(
        device.memory_allocator(),
        buffer_info(BufferUsage::UNIFORM_BUFFER),
        host(),
        CameraBlock {
            view_proj: IDENTITY,
            fog_params: [0.0, 1.0, 0.0, 0.0],
            fog_colour: [0.0; 4],
            view_rows: s.view_rows,
            air: [[0.0; 4]; 8],
        },
    )
    .expect("camera");
    let palette = Buffer::from_iter(
        device.memory_allocator(),
        buffer_info(BufferUsage::STORAGE_BUFFER),
        host(),
        [[0.0_f32; 4]; 3],
    )
    .expect("palette");
    // Production's placeholders: the inactive baked shadow, no lamps (or,
    // for the sunless test, a receiver in full shadow).
    let shadow = if s.shadowed {
        ShadowReceiver::shadowed_for_test(device, [0.0; 2]).expect("shadowed receiver")
    } else {
        ShadowReceiver::placeholder(device).expect("shadow placeholder")
    };
    let map_lights = map_light_buffer(device, &[]).expect("map lights");
    // The record form, as `Dx9sPass` draws: the pass
    // table's row 0 holds `block`, draw record 0 the draw (instance 0).
    let pass = Buffer::from_iter(
        device.memory_allocator(),
        buffer_info(BufferUsage::STORAGE_BUFFER),
        host(),
        [PassRecord {
            constants: [[1.0; 4]; 32],
            images: [0; 16],
            samplers: [0; 16],
            vertex: *block,
        }],
    )
    .expect("pass table");
    let model: [[f32; 4]; 4] = std::array::from_fn(|c| std::array::from_fn(|r| s.model[c * 4 + r]));
    let draws = Buffer::from_iter(
        device.memory_allocator(),
        buffer_info(BufferUsage::STORAGE_BUFFER),
        host(),
        [DrawRecord {
            model,
            base_and_flag: [0.0, 0.0, 0.0, s.flag_word],
            texture_flag: [0.0; 4],
            pal: [0; 4],
            lights: DrawLights::default().pack(),
            pass: [0; 4],
        }],
    )
    .expect("draw records");
    let sets = layout.set_layouts();
    let set = |index: usize, writes: Vec<WriteDescriptorSet>| {
        DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(&sets[index]),
            writes,
            [],
        )
        .expect("descriptor set")
    };
    let set0 = set(
        0,
        vec![
            WriteDescriptorSet::buffer(0, rig),
            WriteDescriptorSet::buffer(2, camera),
        ],
    );
    // Set 1 as `Dx9sDraw` writes it: every binding `dx9s.vert` declares
    // (palette, shadow params and maps, `FrameTexTrans`, transmittance, lamps,
    // the draw records).
    let set1 = palette_set_with(
        device,
        &sets[1],
        (&palette, &palette, &map_lights),
        (&shadow, &AirVolume::none(device).expect("no volume")),
        draws,
    )
    .expect("set 1");
    let set2 = set(2, vec![WriteDescriptorSet::buffer(0, pass)]);
    let builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("command buffer");
    // SAFETY: the draw needs every resource the pipeline's shaders use bound and
    // valid: the vertex buffer holds 3 complete vertices of the declared
    // stride with every attribute in range, sets 0..2 carry each binding the
    // layout reflects (rig, camera; set 1 by `palette_set`, production's own
    // writes, over the placeholder shadow and an empty lamp table, and the
    // one draw record instance 0 reads; the pass table, whose row 0 that
    // record names).
    unsafe {
        one_texel(
            device,
            stages,
            vertex_input,
            Arc::clone(&layout),
            builder,
            |builder| {
                builder
                    .bind_descriptor_sets(
                        PipelineBindPoint::Graphics,
                        Arc::clone(&layout),
                        0,
                        vec![set0, set1, set2],
                    )
                    .expect("bind sets")
                    .bind_vertex_buffers(0, vertices)
                    .expect("vertices");
            },
        )
    }
}

fn assert_close(got: [f32; 4], want: [f32; 4], what: &str) {
    let near = got
        .iter()
        .zip(&want)
        .all(|(g, w)| (g - w).abs() <= CLOSE * w.abs().max(1.0));
    assert!(near, "{what}: got {got:?}, want {want:?}");
}

fn inputs(uv_sets: u32, directional: u32, tex_trans: [[[f32; 4]; 2]; 8]) -> VertexInputs {
    VertexInputs {
        uv_sets,
        has_normal: HAS_NORMAL,
        has_frame: true,
        directional,
        tex_trans,
    }
}

fn xy(v: [f32; 2]) -> [f32; 4] {
    [v[0], v[1], 0.0, 0.0]
}

fn xyz(v: [f32; 3]) -> [f32; 4] {
    [v[0], v[1], v[2], 0.0]
}

/// **Every supported key arm writes what the generator writes**: a UV set; a UV
/// set through its texture transform (2 rows on `(u, v, 1, 1)`); a set the mesh
/// lacks (zero); view and world normals; world eye reflected about the world
/// normal; view eye reflected and sphere-mapped (`0.5x + 0.5`, `-0.5y + 0.5`);
/// the world half-angle; `-1`. Fails on: an arm in the wrong space, the
/// reflect's sign, the bias's V flip, the transform's rows swapped, a missing
/// set read, `.xyz` where `.xy` is stored.
#[test]
fn each_key_arm_writes_what_the_generator_writes() {
    let s = scene();
    let v = vectors(&s);
    let mut tex_trans = [[[0.0; 4]; 2]; 8];
    tex_trans[1] = [[0.5, 0.25, 0.1, 0.2], [-0.25, 2.0, 0.3, 0.4]];
    let keys = [0, 0x8001, 0x3, 0x22B, 0x2238, 0x2428, 0x239];
    let block = VertexUniform::new(&keys, 0, 0, &inputs(2, 2, tex_trans)).expect("accepted");
    let (u1, half) = (
        s.uv[1],
        normalize([
            v.eye_world[0] + s.rig.key_dir_intensity[0],
            v.eye_world[1] + s.rig.key_dir_intensity[1],
            v.eye_world[2] + s.rig.key_dir_intensity[2],
        ]),
    );
    let p = [u1[0], u1[1], 1.0, 1.0];
    let row = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3] * p[3];
    let reflected_view = reflect(v.eye_view, v.n_view);
    let expected = [
        xy(s.uv[0]),
        xy([row(tex_trans[1][0]), row(tex_trans[1][1])]),
        [0.0; 4],
        xyz(v.n_view),
        xyz(reflect(v.eye_world, v.n_world)),
        xy([
            reflected_view[0] * 0.5 + 0.5,
            -reflected_view[1] * 0.5 + 0.5,
        ]),
        xyz(half),
        [0.0; 4],
    ];
    for (k, want) in expected.iter().enumerate() {
        let location = u32::try_from(k).expect("small");
        let Some(got) = run(&s, &block, location) else {
            return;
        };
        assert_close(got, *want, &format!("t{k}"));
    }
    // `0x39`: the world half-angle WITHOUT `0x200` still stores `.xyz`
    // (the generator forces it).
    let world = VertexUniform::new(
        &[0x23B, KEY_NONE, 0x42B, 0x39],
        0,
        0,
        &inputs(4, 2, tex_trans),
    )
    .expect("accepted");
    let bias = |n: [f32; 3]| xy([n[0] * 0.5 + 0.5, -n[1] * 0.5 + 0.5]);
    for (k, want) in [xyz(v.n_world), [0.0; 4], bias(v.n_view), xyz(half)]
        .iter()
        .enumerate()
    {
        let location = u32::try_from(k).expect("small");
        let Some(got) = run(&s, &world, location) else {
            return;
        };
        assert_close(got, *want, &format!("world t{k}"));
    }
}

/// The generator's lighting for vertex 0: `(oD0, oD1)`, unsaturated, halved for
/// `0x10`.
fn lit(s: &Scene, request: u32, directional: u32) -> ([f32; 3], [f32; 3]) {
    let v = vectors(s);
    let (want0, dual, ndv_mode) = (request & 1 != 0, request & 2 != 0, request & 4 != 0);
    let (wrap, halve) = (request & 8 != 0, request & 0x10 != 0);
    let ndv = dot(v.eye_world, v.n_world);
    let shade = |ndl: f32| if ndv_mode { ndl * ndv } else { ndl.max(0.0) };
    // The wrap, `(0.5 t + 0.5)²`: directionals only.
    let wrapped = |ndl: f32| {
        if wrap {
            (ndl * 0.5 + 0.5) * (ndl * 0.5 + 0.5)
        } else {
            ndl
        }
    };
    let ambient = [0, 1, 2].map(|c| s.rig.ambient_colour[c]);
    let mut acc0 = if dual { [0.0; 3] } else { ambient };
    let mut acc1 = ambient;
    let lights = [
        (s.rig.key_dir_intensity, s.rig.key_colour),
        (s.rig.fill_dir_intensity, s.rig.fill_colour),
    ];
    let start = usize::from(!want0);
    for (i, (dir, colour)) in lights
        .iter()
        .enumerate()
        .take(directional as usize)
        .skip(start)
    {
        let ndl = shade(wrapped(dot(v.n_world, [dir[0], dir[1], dir[2]])));
        let acc = if dual && i != 0 { &mut acc1 } else { &mut acc0 };
        for c in 0..3 {
            acc[c] += colour[c] * dir[3] * ndl;
        }
    }
    let points = (s.rig.omni_count[0] as usize).min(7);
    for i in 0..points {
        let pf = s.rig.omni_pos_far[i];
        let to = sub([pf[0], pf[1], pf[2]], s.position);
        let d = dot(to, to).sqrt();
        if d <= 0.0 || d >= pf[3] {
            continue;
        }
        let ndl = shade(dot(v.n_world, to.map(|x| x / d)));
        let cr = s.rig.omni_colour_ref[i];
        let acc = if dual { &mut acc1 } else { &mut acc0 };
        for c in 0..3 {
            acc[c] += cr[c] * (ndl * (cr[3] / d));
        }
    }
    // Halved, the fold does not reach `oD0`.
    if dual && directional as usize + points != 1 && !halve {
        for c in 0..3 {
            acc0[c] += acc1[c].min(0.0);
        }
    }
    let scale = if halve { 0.5 } else { 1.0 };
    (acc0.map(|x| x * scale), acc1.map(|x| x * scale))
}

fn saturate(v: [f32; 3], w: f32) -> [f32; 4] {
    [
        v[0].clamp(0.0, 1.0),
        v[1].clamp(0.0, 1.0),
        v[2].clamp(0.0, 1.0),
        w,
    ]
}

/// **The lighting outputs are the generator's**: single (`oD0` = ambient +
/// every light, `.w` 1), dual (`oD0` = directional 0 + oD1's negative
/// excess, `.w` 0; `oD1` = ambient + the rest, `.w` 1), dual without `oD0`
/// (directional 0 skipped), N·V mode, and the hard point-light gate. A
/// negative fill drives the dual fold. The mod2x pair: wrap (`8`,
/// directional `N·L` → `(0.5 N·L + 0.5)²`, so the key behind the surface
/// still lights) and halve (`0x10`, every output `× 0.5` and the dual fold
/// dropped). Fails on: directional 0 summed into `oD1`, the fold dropped (or
/// kept when halved), `max` kept in N·V mode, the gate ignored, an output not
/// saturated, the wrap on the point lights or after the `max`, the halving
/// missing from one output.
#[test]
fn the_lighting_outputs_are_the_generators() {
    let mut behind = scene();
    // A negative light: the client has them, and they exercise the dual fold.
    behind.rig.fill_colour = [-0.9, -0.2, 0.1, 0.0];
    // A key BEHIND the surface: max(N.L, 0) drops it, N.V mode does not.
    let back = normalize([-0.2, 0.4, -0.9]);
    behind.rig.key_dir_intensity = [back[0], back[1], back[2], 0.8];
    // The key in front and the negative fill head-on: `oD0` positive and
    // `oD1` negative, so the fold shows (and its drop when halved).
    let mut front = scene();
    front.rig.fill_colour = [-0.9, -0.2, 0.1, 0.0];
    let n = front.normal;
    front.rig.fill_dir_intensity = [n[0], n[1], n[2], 0.5];
    let requests = [1, 3, 2, 5, 7, 9, 0xB, 0xD, 0x11, 0x13, 0x12, 0x17, 0x1B];
    for (s, request) in [behind, front]
        .iter()
        .flat_map(|s| requests.iter().map(move |&r| (s, r)))
    {
        let colours = u16::try_from(request & 3).expect("small");
        let block = VertexUniform::new(&[], request, colours, &inputs(1, 2, [[[0.0; 4]; 2]; 8]))
            .expect("accepted");
        let (acc0, acc1) = lit(s, request, 2);
        let dual = request & 2 != 0;
        if request & 1 != 0 {
            let Some(got) = run(s, &block, 8) else {
                return;
            };
            assert_close(
                got,
                saturate(acc0, if dual { 0.0 } else { 1.0 }),
                &format!("oD0 {request}"),
            );
        }
        if dual {
            let Some(got) = run(s, &block, 9) else {
                return;
            };
            assert_close(got, saturate(acc1, 1.0), &format!("oD1 {request}"));
        }
    }
}

/// **A part marked by `Scene::set_character_zone`
/// (flag bit 256) is lit by the pregame character's zone alone**: its two
/// directionals and its ambient, none of the scene's key, fill, ambient or
/// omni lights, with the program's own wrap. Unmarked, the same scene lights it
/// as before. Fails when the flag is ignored: the scene's lights, the night's
/// dim ambient, light the armour.
#[test]
fn a_zone_marked_part_is_lit_by_the_character_zone_alone() {
    let mut s = scene();
    let key = normalize([-0.1, 0.6, 0.7]);
    let fill = normalize([0.7, -0.2, 0.4]);
    s.rig.zone_key_dir = [key[0], key[1], key[2], 0.0];
    s.rig.zone_key_colour = [0.8, 0.75, 0.7, 0.0];
    s.rig.zone_fill_dir = [fill[0], fill[1], fill[2], 0.0];
    s.rig.zone_fill_colour = [0.3, 0.35, 0.45, 0.0];
    s.rig.zone_ambient = [0.05, 0.06, 0.07, 1.0];
    // What the zone alone gives: the zone's lights in the rig's slots, at
    // full intensity, no omni.
    let mut zone_only = s.clone();
    zone_only.rig.key_dir_intensity = [key[0], key[1], key[2], 1.0];
    zone_only.rig.key_colour = s.rig.zone_key_colour;
    zone_only.rig.fill_dir_intensity = [fill[0], fill[1], fill[2], 1.0];
    zone_only.rig.fill_colour = s.rig.zone_fill_colour;
    zone_only.rig.ambient_colour = s.rig.zone_ambient;
    zone_only.rig.omni_count = [0.0; 4];
    for request in [1, 9] {
        let block = VertexUniform::new(&[], request, 1, &inputs(1, 2, [[[0.0; 4]; 2]; 8]))
            .expect("accepted");
        s.flag_word = 1.0 + 256.0;
        let Some(zoned) = run(&s, &block, 8) else {
            return;
        };
        assert_close(zoned, saturate(lit(&zone_only, request, 2).0, 1.0), "zone");
        s.flag_word = 1.0;
        let Some(scene_lit) = run(&s, &block, 8) else {
            return;
        };
        assert_close(scene_lit, saturate(lit(&s, request, 2).0, 1.0), "scene");
    }
}

/// **Eight point lights in range light as seven** (the client lights seven; the
/// rig carries 8 slots). Fails when the eighth is summed; it is bright enough
/// to show.
#[test]
fn the_eighth_point_light_is_dropped() {
    let mut s = scene();
    s.rig.omni_count = [8.0, 0.0, 0.0, 0.0];
    for (i, step) in (0..RIG_OMNI_SLOTS).zip((0_u8..).map(f32::from)) {
        let offset = step * 0.1;
        s.rig.omni_pos_far[i] = [0.5 + offset, -2.0, 2.0, 10.0];
        s.rig.omni_colour_ref[i] = [0.02, 0.01, 0.005, 10.0 / 32.0];
    }
    // The eighth alone would add about a third of a unit.
    s.rig.omni_colour_ref[7] = [1.0, 1.0, 1.0, 10.0 / 32.0];
    let block =
        VertexUniform::new(&[], 1, 0b01, &inputs(1, 2, [[[0.0; 4]; 2]; 8])).expect("accepted");
    let (acc0, _) = lit(&s, 1, 2);
    let Some(got) = run(&s, &block, 8) else {
        return;
    };
    assert_close(got, saturate(acc0, 1.0), "seven point lights");
    // The same bright light in a slot the unroll reaches does show.
    let mut reached = s.clone();
    reached.rig.omni_colour_ref[6] = reached.rig.omni_colour_ref[7];
    let (with_it, _) = lit(&reached, 1, 2);
    assert!(
        (with_it[0] - acc0[0]).abs() > 0.05,
        "the bright light shows when reached: {with_it:?} vs {acc0:?}"
    );
}

/// **A program with no directional takes
/// the sun's shadow on its AMBIENT alone; its point lights stay whole.** The
/// pixel sits in full shadow (`shadowed_for_test`), the strength is 1, so the
/// ambient is scaled by `kept = A / (A + K)` (`K` the key it would get there)
/// and the in-range point light adds unscaled, in `v0`, or dual in `v1`.
///
/// Fails on `(A + omni) * kept` (the omni darkened too), or the ambient left
/// whole.
#[test]
fn a_sunless_program_shadows_its_ambient_and_not_its_point_lights() {
    let mut s = scene();
    // Full strength, and a bright point light so the lamp term shows.
    s.rig.omni_count[3] = 1.0;
    s.rig.omni_colour_ref[0] = [1.0, 1.0, 1.0, 10.0 / 32.0];
    let v = vectors(&s);
    let ambient = [0, 1, 2].map(|c| s.rig.ambient_colour[c]);
    let key = s.rig.key_dir_intensity;
    let ndl = dot(v.n_world, [key[0], key[1], key[2]]).max(0.0);
    let kept = [0, 1, 2].map(|c| {
        let k = s.rig.key_colour[c] * key[3] * ndl;
        ambient[c] / (ambient[c] + k)
    });
    for request in [1_u32, 3] {
        let colours = u16::try_from(request & 3).expect("small");
        let block = VertexUniform::new(&[], request, colours, &inputs(1, 0, [[[0.0; 4]; 2]; 8]))
            .expect("accepted");
        let register = u16::from(request & 2 != 0);
        s.shadowed = false;
        let Some(open) = run_translated(&s, &block, File::Input, register) else {
            return;
        };
        let want = [0, 1, 2].map(|c| open[c] - ambient[c] + ambient[c] * kept[c]);
        assert!(
            (0..3).any(|c| (want[c] - open[c] * kept[c]).abs() > 0.02),
            "the fixture must tell the rules apart: {want:?} of {open:?}"
        );
        s.shadowed = true;
        let got = run_translated(&s, &block, File::Input, register).expect("the same device");
        assert_close(got, saturate(want, 1.0), &format!("request {request}"));
    }
}

/// **Where the sun shines the light is the vertex stage's to the last bit, and in
/// its shadow what is left is every other light**, for a sun that alone fills the
/// output's clamp too. The point lights are off.
///
/// Fails when `v_sun`'s rgb is left 0 (the shadow leaves too little), or the
/// light is taken off without `game_less`'s `min` (the lit one is past 1).
#[test]
fn a_shadow_takes_the_sun_alone_from_a_clamped_light() {
    let mut s = scene();
    s.rig.omni_count[0] = 0.0;
    s.normal = [0.0, 0.0, -1.0];
    for sun in [0.5, 3.0] {
        s.rig.key_dir_intensity = [0.0, 0.0, -1.0, sun];
        for (request, register) in [(1, 0), (0x11, 0), (3, 0), (3, 1), (0x13, 0)] {
            let colours = u16::try_from(request & 3).expect("small");
            let block =
                VertexUniform::new(&[], request, colours, &inputs(1, 2, [[[0.0; 4]; 2]; 8]))
                    .expect("accepted");
            let what = format!("sun {sun}, request {request:#x}, v{register}");
            s.shadowed = false;
            let location = super::COLOUR_LOCATION + u32::from(register);
            let Some(vertex) = run(&s, &block, location) else {
                return;
            };
            let open = run_translated(&s, &block, File::Input, register).expect("a device");
            assert_eq!(open.map(f32::to_bits), vertex.map(f32::to_bits), "{what}");
            // The sun gone from the rig is its whole shadow.
            let mut night = s.clone();
            night.rig.key_dir_intensity[3] = 0.0;
            let want = run(&night, &block, location).expect("a device");
            s.shadowed = true;
            let got = run_translated(&s, &block, File::Input, register).expect("a device");
            assert_close(got, want, &what);
        }
    }
}

/// **The sun's shadow is looked up at the pixel, not at the corners.** The
/// corners stand far outside the shadow, the pixel in the middle of it: it has
/// the ambient alone. Interpolated from the corners it would be lit.
///
/// Fails when the lookup is beside the pixel's place.
#[test]
fn a_shadow_inside_a_face_is_seen() {
    let mut s = scene();
    s.shadowed = true;
    s.rig.omni_count[0] = 0.0;
    s.normal = [0.0, 0.0, -1.0];
    s.rig.key_dir_intensity = [0.0, 0.0, -1.0, 0.8];
    // The receiver's box ends 10 units from the middle.
    s.model[0] = 100.0;
    s.model[5] = 100.0;
    let block = VertexUniform::new(&[], 1, 1, &inputs(1, 1, [[[0.0; 4]; 2]; 8])).expect("accepted");
    let Some(got) = run_translated(&s, &block, File::Input, 0) else {
        return;
    };
    let [r, g, b, _] = s.rig.ambient_colour;
    assert_close(got, [r, g, b, 1.0], "the middle of the face");
}

/// **The sun's shadow is looked up only where it is read.** The pixel stands in
/// it and faces away from the sun: a pixel program that lights with the sun's
/// constant gets none of it, and one whose pass does not say so all of it.
///
/// Fails when the lookup is dropped for a pass that reads it, or made for all.
#[test]
fn the_sun_shadow_is_looked_up_only_where_it_is_read() {
    let mut s = scene();
    s.shadowed = true;
    let [x, y, z, _] = s.rig.key_dir_intensity;
    s.normal = [-x, -y, -z];
    for (reads_sun, sun) in [(false, 1.0), (true, 0.0)] {
        let mut block =
            VertexUniform::new(&[], 1, 1, &inputs(1, 1, [[[0.0; 4]; 2]; 8])).expect("accepted");
        block.config = super::vertex::sun_config(block.config, reads_sun);
        let Some(got) = run_translated(&s, &block, File::Const, 0) else {
            return;
        };
        assert_close(got, [sun, sun, sun, 1.0], &format!("reads {reads_sun}"));
    }
}

/// A pixel program that lights with the sun's constant follows the sun: the
/// constant is scaled by the key over the sun it holds, by 1 where that is
/// black. Another program and an unnamed sun keep the shadow alone.
///
/// Fails when the change is left out, or the program test is dropped.
#[test]
fn a_sun_constant_follows_the_sun() {
    let mut s = scene();
    // The key is (0.72, 0.56, 0.4).
    let own = s.rig;
    let named = own.with_constant_sun([1.44, 0.56, 0.0]);
    for (rig, reads_sun, want) in [
        (named, true, [0.5, 1.0, 1.0, 1.0]),
        (named, false, [1.0; 4]),
        (own, true, [1.0; 4]),
    ] {
        s.rig = rig;
        let mut block =
            VertexUniform::new(&[], 1, 1, &inputs(1, 1, [[[0.0; 4]; 2]; 8])).expect("accepted");
        block.config = super::vertex::sun_config(block.config, reads_sun);
        let Some(got) = run_translated(&s, &block, File::Const, 0) else {
            return;
        };
        assert_close(got, want, &format!("reads {reads_sun}"));
    }
}

/// A painted pass is handed the rig's share, exactly 1 where none is set, and
/// another pass nothing (no light is asked for).
///
/// Fails when the share is written whatever the rig says, or for every pass.
#[test]
fn a_painted_pass_is_handed_its_light() {
    let mut s = scene();
    let own = s.rig;
    let named = own.with_painted_light([0.25, 0.3, 0.45]);
    for (rig, painted, want) in [
        (named, true, [0.25, 0.3, 0.45, 0.0]),
        (named, false, [0.0; 4]),
        (own, true, [1.0, 1.0, 1.0, 0.0]),
    ] {
        s.rig = rig;
        let mut block =
            VertexUniform::new(&[], 0, 0, &inputs(1, 1, [[[0.0; 4]; 2]; 8])).expect("accepted");
        block.config = super::vertex::painted_config(block.config, painted);
        let Some(got) = run(&s, &block, super::LIGHT_LOCATION) else {
            return;
        };
        assert_eq!(got.map(f32::to_bits), want.map(f32::to_bits), "{got:?}");
    }
}

/// The fragment stage is told how a pass takes its light: in which output,
/// halved or not, with the sun or not; painted; and nothing of it in the
/// character zone, which keeps to its own lights, or for a pass that asks for
/// no light.
///
/// Fails when a bit or the zone test is left out.
#[test]
fn a_pass_says_how_it_is_lit() {
    // `dx9s_pass_bits.glsl`.
    const LIGHT_0: f32 = 4.0;
    const LIGHT_1: f32 = 8.0;
    const PAINTED: f32 = 16.0;
    const HALVED: f32 = 32.0;
    const SUN: f32 = 64.0;
    const READS_SUN: f32 = 128.0;
    let mut s = scene();
    for (request, directional, zone, want) in [
        (0, 1, false, 0.0),
        (1, 0, false, LIGHT_0),
        (1, 1, false, LIGHT_0 + SUN),
        (1 | super::vertex::LIGHT_HALVE, 0, false, LIGHT_0 + HALVED),
        (3, 1, false, LIGHT_0 + LIGHT_1 + SUN),
        (3, 1, true, 0.0),
    ] {
        s.flag_word = if zone { 1.0 + 256.0 } else { 1.0 };
        let colours = u16::try_from(request & 3).expect("small");
        let block = VertexUniform::new(
            &[],
            request,
            colours,
            &inputs(1, directional, [[[0.0; 4]; 2]; 8]),
        )
        .expect("accepted");
        let what = format!("request {request}, directional {directional}, zone {zone}");
        for (reads_sun, painted) in [(false, false), (true, false), (false, true)] {
            let mut block = block;
            block.config = super::vertex::sun_config(block.config, reads_sun);
            block.config = super::vertex::painted_config(block.config, painted);
            let Some([.., got]) = run(&s, &block, super::SURFACE_LOCATION) else {
                return;
            };
            let own =
                f32::from(u8::from(reads_sun)) * READS_SUN + f32::from(u8::from(painted)) * PAINTED;
            assert_eq!(
                got.to_bits(),
                (want + own).to_bits(),
                "{what}, reads {reads_sun}, painted {painted}: {got}"
            );
        }
    }
}

/// **Without a normal in the declaration the outputs are `1.0`**. Fails when it is
/// lit anyway.
#[test]
fn no_normal_lights_white() {
    let s = scene();
    let flat = VertexInputs {
        has_normal: false,
        ..inputs(1, 2, [[[0.0; 4]; 2]; 8])
    };
    let block = VertexUniform::new(&[], 3, 0b11, &flat).expect("accepted");
    for location in [8, 9] {
        let Some(got) = run(&s, &block, location) else {
            return;
        };
        assert_close(got, [1.0; 4], &format!("location {location}"));
    }
}

/// The tangent test's model: `1.5 * R_z(90)`, as rows, and column-major.
const SCALE: f32 = 1.5;
const ROTATED_ROWS: [[f32; 3]; 3] = [[0.0, -SCALE, 0.0], [SCALE, 0.0, 0.0], [0.0, 0.0, SCALE]];

fn column_major(rows: [[f32; 3]; 3]) -> [f32; 16] {
    let mut m = [0.0; 16];
    for (r, row) in rows.iter().enumerate() {
        for (c, x) in row.iter().enumerate() {
            m[c * 4 + r] = *x;
        }
    }
    m[15] = 1.0;
    m
}

/// The generator's transform by the world rows: the transpose.
fn transposed(rows: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|c| v[0] * rows[0][c] + v[1] * rows[1][c] + v[2] * rows[2][c])
}

/// Dotted with the raw T, B, N, then normalised; `w` is the inverse length.
fn tangent_space(s: &Scene, v: [f32; 3]) -> [f32; 4] {
    let t = [dot(s.tangent, v), dot(s.bitangent, v), dot(s.normal, v)];
    let r = 1.0 / dot(t, t).sqrt();
    [t[0] * r, t[1] * r, t[2] * r, r]
}

/// **The tangent-space arms are the client's, under a rotated and scaled
/// model** (light, half-angle and eye: world vector through the transposed
/// world rows, `dp3` with the raw frame, normalised — and the normal), each
/// forcing `.xyz`; a `0x6021A` stage writes `oD0 =
/// L.wyzx * 0.5 + 0.5` and takes no texcoord slot, so the UV stage after it lands in
/// `t4`. Fails on: the inverse taken as the matrix (not its transpose), T and B
/// swapped, the eye not negated, no renormalise, the `.wyzx` swizzle or bias
/// dropped, the colour stage consuming a texcoord slot.
#[test]
fn the_tangent_space_arms_are_the_clients() {
    let mut s = scene();
    s.model = column_major(ROTATED_ROWS);
    let keys = [0x1A, 0x219, 0x218, 0x21B, 0x6_021A, 0];
    let block =
        VertexUniform::new(&keys, 0, 0b01, &inputs(1, 2, [[[0.0; 4]; 2]; 8])).expect("accepted");
    // The vertex in world space, and the eye (`-R^T t`).
    let wp = ROTATED_ROWS.map(|row| dot(row, s.position));
    let r = &s.view_rows;
    let eye = [0, 1, 2].map(|c| -(r[0][3] * r[0][c] + r[1][3] * r[1][c] + r[2][3] * r[2][c]));
    let eye_world = normalize(sub(eye, wp));
    let key = [0, 1, 2].map(|c| s.rig.key_dir_intensity[c]);
    let light = tangent_space(&s, transposed(ROTATED_ROWS, key));
    let half = tangent_space(
        &s,
        transposed(
            ROTATED_ROWS,
            normalize([0, 1, 2].map(|c| eye_world[c] + key[c])),
        ),
    );
    let eye_ts = tangent_space(&s, transposed(ROTATED_ROWS, eye_world).map(|x| -x));
    let first3 = |v: [f32; 4]| [v[0], v[1], v[2], 0.0];
    let expected = [
        (0, first3(light)),
        (1, first3(half)),
        (2, first3(eye_ts)),
        (3, [0.0, 0.0, 1.0, 0.0]),
        (4, xy(s.uv[0])),
        (5, [0.0; 4]),
        (
            8,
            [light[3], light[1], light[2], light[0]].map(|x| (x * 0.5 + 0.5).clamp(0.0, 1.0)),
        ),
    ];
    for (location, want) in expected {
        let Some(got) = run(&s, &block, location) else {
            return;
        };
        assert_close(got, want, &format!("location {location}"));
    }
}
