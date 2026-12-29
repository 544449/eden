#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test fixtures: one quad, a 1 x 1 texel, a 32 x 32 picture"
)]

//! The translated draw on a device: the pass state reaches the pipeline
//! (blend, cull), the texture and the vertex block reach the module, and
//! what the draw cannot draw yet is refused by name. The retail comparison
//! with the hand-written path is `eden-cli`'s (`dx9s_map::picture_tests`,
//! it needs the archive). With no device each test is a loud skip
//! (`EDEN_REQUIRE_VULKAN=1` makes it a failure).

use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;

use super::super::pass_state::{AddressMode, Filter, PassState, SamplerState};
use super::super::tests::{FULL, PS_1_1, PS_2_0, dst, ins, options, ps1, src};
use super::super::vertex::{VertexInputs, VertexUniform};
use super::super::{
    Dialect, Epilogue, File, Op, Options, Program, SamplerKind, Translated, translate,
};
use super::{Constants, DrawError, Dx9sMaterial, Dx9sPass};
use crate::{
    AlphaTest, Blend, BlendFactor, DepthRule, FaceCull, MeshPass, OffscreenTarget, RenderDevice,
    Transform, gpu_tests::device_or_skip, light::rig_uniform,
};

const EXTENT: [u32; 2] = [32, 32];
/// The clear: a grey the texel is added to under `ONE / ONE`.
const GREY: [f32; 4] = [0.25, 0.25, 0.25, 1.0];
const TEXEL: [u8; 4] = [200, 100, 50, 255];
/// Position then UV set 0; no normal (the draw is unlit).
const STRIDE: u16 = 20;

/// A 100 x 100 quad facing an eye on `-y`, ONE winding.
pub(crate) fn quad() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (x, z, u, v) in [
        (-50.0_f32, 50.0_f32, 0.0_f32, 0.0_f32),
        (50.0, 50.0, 1.0, 0.0),
        (-50.0, -50.0, 0.0, 1.0),
        (50.0, -50.0, 1.0, 1.0),
    ] {
        for value in [x, 0.0, z, u, v] {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 3] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    let desc = MeshDesc {
        texcoord0_offset: NonZeroU16::new(12),
        ..MeshDesc::bare(4, NonZeroU16::new(STRIDE).expect("20 is not zero"), 6)
    };
    (desc, vertices, indices)
}

/// `tex t0; mov r0, t0`.
fn texel_program() -> Program {
    ps1(
        PS_1_1,
        vec![
            ins(Op::TexLd, dst(File::Texture, 0, FULL), &[]),
            ins(Op::Mov, dst(File::Temp, 0, FULL), &[src(File::Texture, 0)]),
        ],
    )
}

/// The texel program over `texture`, opaque.
pub(crate) fn texel_material(texture: crate::AtlasId) -> Dx9sMaterial {
    material(&texel_program(), Some(texture), None, FaceCull::None)
}

/// `texld r0, t0, s0; mov oC0, r0` with `s0` a cube, over `cube`, opaque.
pub(crate) fn cube_material(cube: crate::dx9s::cube::CubeId) -> Dx9sMaterial {
    let mut program = ps1(
        PS_2_0,
        vec![
            ins(
                Op::TexLd,
                dst(File::Temp, 0, FULL),
                &[src(File::Texture, 0), src(File::Sampler, 0)],
            ),
            ins(Op::Mov, dst(File::ColorOut, 0, FULL), &[src(File::Temp, 0)]),
        ],
    );
    program.samplers = vec![(0, SamplerKind::Cube)];
    let mut made = material(&program, None, None, FaceCull::None);
    made.cubes = vec![Some(cube)];
    made
}

fn translated(program: &Program, epilogue: Epilogue) -> Translated {
    translate(
        program,
        &Options {
            epilogue,
            ..options(Dialect::D3d9)
        },
    )
    .expect("translates")
}

fn linear() -> SamplerState {
    SamplerState {
        address: [AddressMode::Wrap; 2],
        mag: Filter::Linear,
        min: Filter::Linear,
        mip: Some(Filter::Linear),
        anisotropic: true,
    }
}

/// Nearest, no mips: a 2 x 1 texture splits the quad at its middle.
fn point() -> SamplerState {
    SamplerState {
        address: [AddressMode::Clamp; 2],
        mag: Filter::Point,
        min: Filter::Point,
        mip: None,
        anisotropic: false,
    }
}

/// `program` (one sampler, stage key `[0]`, unlit, fog toward the haze) as a
/// material over `texture`, blended by `blend` and culled by `cull`.
fn material(
    program: &Program,
    texture: Option<crate::AtlasId>,
    blend: Option<Blend>,
    cull: FaceCull,
) -> Dx9sMaterial {
    let state = PassState {
        blend,
        alpha_test: None,
        fog: crate::FogTarget::Haze,
        samplers: vec![linear()],
    };
    let mut made = material_with(program, texture, state);
    made.cull = cull;
    made
}

/// `program` (one sampler, stage key `[0]`, unlit) as a material over
/// `texture` under `state`, translated with the state's epilogue.
fn material_with(
    program: &Program,
    texture: Option<crate::AtlasId>,
    state: PassState,
) -> Dx9sMaterial {
    let translated = translated(program, state.epilogue());
    let vertex = VertexUniform::new(
        &[0],
        0,
        translated.colours,
        &VertexInputs {
            uv_sets: 1,
            has_normal: false,
            has_frame: false,
            directional: 2,
            tex_trans: [[[0.0; 4]; 2]; 8],
        },
    )
    .expect("the key is supported");
    let constants: Constants = [[0.0; 4]; 32];
    Dx9sMaterial {
        translated,
        vertex,
        authored: None,
        post: false,
        constants,
        model_colour: 0,
        state,
        textures: vec![texture],
        cubes: vec![None],
        cull: FaceCull::None,
        depth: DepthRule::OPAQUE,
        air: true,
        pass_flags: 0,
        output_alpha: Err(crate::dx9s::caster::AlphaRefusal::Unresolved),
    }
}

fn camera() -> crate::camera::Camera {
    crate::camera::camera(
        [0.0, -200.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        0.6,
        1.0,
        1.0,
        1000.0,
    )
    .expect("a camera")
}

/// The haze a picture sets: `fog_params` and colour
/// ([`Dx9sPass::set_fog`]).
type Haze = ([f32; 4], [f32; 4]);

/// A target, the quad, a `width` x 1 texture and one translated pass: what
/// the pictures of one texture share.
struct Stage {
    target: OffscreenTarget,
    meshes: MeshPass,
    mesh: crate::GpuMesh,
    atlas: crate::AtlasId,
    pass: Dx9sPass,
}

impl Stage {
    fn new(device: &RenderDevice, (width, texels): (u32, &[u8])) -> Self {
        let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
        let mut meshes = MeshPass::new(device, target.subpass()).expect("a mesh pass");
        let (desc, vertices, indices) = quad();
        let mesh = meshes
            .upload_mesh(desc, &vertices, &indices)
            .expect("the quad uploads");
        let atlas = meshes
            .upload_atlas_now(width, 1, texels)
            .expect("the texture");
        let pass = Dx9sPass::new(device, target.subpass(), rig_uniform()).expect("a dx9s pass");
        Self {
            target,
            meshes,
            mesh,
            atlas,
            pass,
        }
    }

    /// The quad drawn with `make`'s material, the draw `unhazed` or not
    /// ([`super::Dx9sDraw::unhazed`]), after `haze` (if any) is set; a haze
    /// stays set for the pictures after it.
    fn picture(
        &mut self,
        unhazed: bool,
        make: &dyn Fn(crate::AtlasId) -> Dx9sMaterial,
        haze: Option<Haze>,
    ) -> Vec<u8> {
        if let Some((params, colour)) = haze {
            self.pass.set_fog(params, colour).expect("the haze is set");
        }
        let prepared = self
            .pass
            .prepare(&self.meshes, &self.mesh, &make(self.atlas))
            .expect("prepares");
        let mut builder = self
            .target
            .begin_command_buffer()
            .expect("a command buffer");
        self.target.begin(&mut builder, GREY).expect("begin");
        self.pass
            .record(
                &mut builder,
                EXTENT,
                &camera(),
                &[super::Dx9sDraw {
                    unhazed,
                    ..super::Dx9sDraw::placed(&prepared, Transform::IDENTITY)
                }],
            )
            .expect("records");
        self.target.finish(builder).expect("read back")
    }
}

/// Pixel `(x, y)` of a picture.
fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = (y * EXTENT[0] + x) as usize * 4;
    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

/// The quad drawn with `program` under `blend` / `cull`: the centre pixel.
fn centre(
    device: &RenderDevice,
    program: &Program,
    blend: Option<Blend>,
    cull: FaceCull,
) -> [u8; 4] {
    let pixels = Stage::new(device, (1, &TEXEL)).picture(
        false,
        &|atlas| material(program, Some(atlas), blend, cull),
        None,
    );
    pixel(&pixels, EXTENT[0] / 2, EXTENT[1] / 2)
}

/// **A translated pass draws its texture through `dx9s.vert`, and its pass
/// state reaches the pipeline**: unblended, the centre is the texel; under
/// `ONE / ONE` it is the clear plus the texel; one cull keeps the quad and
/// the other removes it (the grey shows). Fails on: the sampler bound at the
/// wrong binding or the texture not the slot's, the blend or the cull not
/// passed to `GpuMesh::pipeline_with`, the vertex block not reaching `t0`.
#[test]
fn a_translated_pass_draws_its_texture_under_its_state() {
    let Some(device) = device_or_skip("the dx9s draw") else {
        return;
    };
    let program = texel_program();
    let one = Blend {
        src: BlendFactor::One,
        dst: BlendFactor::One,
    };
    let grey = (GREY[0] * 255.0).round() as u8;
    let plain = centre(&device, &program, None, FaceCull::None);
    let added = centre(&device, &program, Some(one), FaceCull::None);
    let culled = [FaceCull::Ccw, FaceCull::Cw].map(|cull| centre(&device, &program, None, cull));
    println!("plain {plain:?} added {added:?} culled {culled:?}");
    assert_eq!(plain[..3], TEXEL[..3], "the texel");
    for c in 0..3 {
        assert!(
            added[c].abs_diff(TEXEL[c].saturating_add(grey)) <= 1,
            "ONE / ONE adds the texel to the clear: {added:?}"
        );
    }
    let kept: Vec<bool> = culled.iter().map(|p| p[..3] == TEXEL[..3]).collect();
    let removed: Vec<bool> = culled.iter().map(|p| p[..3] == [grey; 3]).collect();
    assert!(
        kept.iter().filter(|&&k| k).count() == 1 && removed.iter().filter(|&&r| r).count() == 1,
        "one cull keeps the quad, the other removes it: {culled:?}"
    );
}

/// **A translated pass cuts by its alpha test and fogs toward its target**:
/// over a 2 x 1 texture (alpha 64 | 200), `GREATEREQUAL`
/// 128 keeps only the 200 half and `LESSEQUAL` 128 only the 64 half (the
/// clear shows through the cut); under [`Dx9sPass::set_fog`]'s factor 0.25
/// the kept half's RGB is `mix(target, texel, 0.25)` for the haze colour and
/// each grey target, its alpha untouched. Fails on: the test reading the wrong
/// alpha or the wrong way round, the fog factor or haze not reaching the
/// module, the mix reversed, the alpha fogged, a grey target taking the haze.
#[test]
fn a_translated_pass_cuts_and_fogs_under_its_state() {
    /// The two texels, alpha either side of the reference.
    const LOW: [u8; 4] = [200, 100, 50, 64];
    const HIGH: [u8; 4] = [40, 220, 120, 200];
    /// `ALPHAREF` 128.
    const REFERENCE: f32 = 128.0 / 255.0;
    /// `f = z * 0 + 0.25`: a quarter of the texel, three quarters of the fog.
    const FOG: f32 = 0.25;
    const HAZE_COLOUR: [f32; 4] = [0.0, 1.0, 0.0, 0.0];
    /// One pixel left and right of the quad's middle, on its centre row.
    const LEFT: u32 = 10;
    const RIGHT: u32 = 22;
    let Some(device) = device_or_skip("the dx9s epilogue draw") else {
        return;
    };
    let texels = [LOW, HIGH].concat();
    let program = texel_program();
    let mut stage = Stage::new(&device, (2, &texels));
    let mut draw = |alpha_test: Option<AlphaTest>, fog: crate::FogTarget, haze: Option<Haze>| {
        let pass = PassState {
            blend: None,
            alpha_test,
            fog,
            samplers: vec![point()],
        };
        stage.picture(
            false,
            &|atlas| material_with(&program, Some(atlas), pass.clone()),
            haze,
        )
    };
    let row = EXTENT[1] / 2;
    let grey = [(GREY[0] * 255.0).round() as u8; 3];
    let plain = draw(None, crate::FogTarget::Haze, None);
    let (low, high) = if pixel(&plain, LEFT, row)[..3] == LOW[..3] {
        (LEFT, RIGHT)
    } else {
        (RIGHT, LEFT)
    };
    assert_eq!(pixel(&plain, low, row), LOW, "the 64 half");
    assert_eq!(pixel(&plain, high, row), HIGH, "the 200 half");
    for (greater_equal, kept, cut) in [(true, high, low), (false, low, high)] {
        let test = Some(AlphaTest {
            greater_equal,
            reference: REFERENCE,
        });
        let pixels = draw(test, crate::FogTarget::Haze, None);
        let want = if kept == high { HIGH } else { LOW };
        assert_eq!(pixel(&pixels, kept, row), want, "GE {greater_equal}: kept");
        assert_eq!(
            pixel(&pixels, cut, row)[..3],
            grey,
            "GE {greater_equal}: cut to the clear"
        );
    }
    let ge = Some(AlphaTest {
        greater_equal: true,
        reference: REFERENCE,
    });
    for (target, toward) in [
        (crate::FogTarget::Haze, [0.0, 1.0, 0.0]),
        (crate::FogTarget::Black, [0.0; 3]),
        (crate::FogTarget::White, [1.0; 3]),
        (crate::FogTarget::Grey, [127.0 / 255.0; 3]),
    ] {
        let pixels = draw(ge, target, Some(([0.0, FOG, 0.0, 0.0], HAZE_COLOUR)));
        let got = pixel(&pixels, high, row);
        for c in 0..3 {
            let want = (toward[c] * (1.0 - FOG) + f32::from(HIGH[c]) / 255.0 * FOG) * 255.0;
            assert!(
                (f32::from(got[c]) - want).abs() <= 1.0,
                "{target:?}: channel {c} {} vs {want}",
                got[c]
            );
        }
        assert_eq!(got[3], HIGH[3], "{target:?}: the alpha is not fogged");
        assert_eq!(pixel(&pixels, low, row)[..3], grey, "{target:?}: still cut");
    }
}

/// **An unhazed translated draw keeps its colour under a full haze**
/// (`dx9s.vert`, `texture_flag.x`): the client does not haze a material
/// carrying flag `0x100`. With the fog factor 0 everywhere, the hazed draw is
/// the haze colour and the unhazed one the texel. Fails on: `Dx9sDraw::unhazed`
/// not reaching `dx9s.vert`, or the vertex stage fogging regardless.
#[test]
fn an_unhazed_translated_draw_keeps_its_colour_under_full_haze() {
    const HAZE_COLOUR: [f32; 4] = [0.0, 1.0, 0.0, 0.0];
    let Some(device) = device_or_skip("the unhazed dx9s draw") else {
        return;
    };
    let program = texel_program();
    let make = |atlas| material(&program, Some(atlas), None, FaceCull::None);
    let full_haze = Some(([0.0; 4], HAZE_COLOUR));
    let centre = |pixels: &[u8]| pixel(pixels, EXTENT[0] / 2, EXTENT[1] / 2);
    let mut stage = Stage::new(&device, (1, &TEXEL));
    let hazed = stage.picture(false, &make, full_haze);
    assert_eq!(
        centre(&hazed)[..3],
        [0, 255, 0],
        "a hazed draw under f = 0 is the haze"
    );
    let unhazed = stage.picture(true, &make, full_haze);
    assert_eq!(centre(&unhazed), TEXEL, "an unhazed draw keeps its texel");
}

/// A cloth is drawn twice, its solid texels first: both draws fade it to the
/// same haze, half way over to the horizon here.
///
/// Fails when the haze's own colour is taken whatever the depth.
#[test]
fn a_cloths_two_draws_fade_to_one_haze() {
    let Some(device) = device_or_skip("a cloth's two draws") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let mut meshes = MeshPass::new(&device, target.subpass()).expect("a mesh pass");
    let (desc, vertices, indices) = quad();
    let mesh = meshes
        .upload_mesh(desc, &vertices, &indices)
        .expect("the quad uploads");
    let atlas = meshes.upload_atlas_now(1, 1, &TEXEL).expect("the texture");
    let mut pass = Dx9sPass::new(&device, target.subpass(), rig_uniform()).expect("a dx9s pass");
    // The quad is 200 from the eye: the fog and the going over are half there.
    let horizon = crate::light::horizon_word([0.0, 1.0, 0.0]);
    pass.set_fog([-0.0025, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, horizon])
        .expect("the haze is set");
    let blend = Blend {
        src: BlendFactor::SrcAlpha,
        dst: BlendFactor::InvSrcAlpha,
    };
    let cloth = material(&texel_program(), Some(atlas), Some(blend), FaceCull::None);
    let whole = pass.prepare(&meshes, &mesh, &cloth).expect("prepares");
    let solid = whole.solid().expect("a cloth has a solid half");
    let centre = |draw| {
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target.begin(&mut builder, GREY).expect("begin");
        let draws = [super::Dx9sDraw::placed(draw, Transform::IDENTITY)];
        pass.record(&mut builder, EXTENT, &camera(), &draws)
            .expect("records");
        let pixels = target.finish(builder).expect("read back");
        pixel(&pixels, EXTENT[0] / 2, EXTENT[1] / 2)
    };
    let (whole, solid) = (centre(&whole), centre(solid));
    assert_eq!(whole, solid, "the two draws");
    let near = |got: u8, want: u8| got.abs_diff(want) <= 1;
    // Half the texel, a quarter of each haze colour.
    let [r, g, b, _] = whole;
    assert!(near(r, 100) && near(g, 114) && near(b, 89), "{whole:?}");
}

/// **What the draw cannot draw is refused by name, before anything is
/// built**: a module with another alpha test or fog than the pass state's, a sampler with no texture (a volume
/// sampler is the translator's refusal; a cube one binds the client's placeholder). Fails on: any
/// of them drawn as a plausible wrong picture (an alpha-tested pass drawn uncut).
#[test]
fn the_probes_faces_bind_the_placeholder_and_the_main_view_the_probe() {
    // Props mirror the env probe:
    // **the main view's translated draws bind the env probe, a draw into one
    // of the probe's own faces never does**. Fixture: a pass over a receiver
    // that holds a probe view. Set 1 is built over that receiver; while a face
    // is recorded (`set_faces`), over the faces' receiver; the main one comes
    // back after. Fails when one set serves both: a face binds the cube it
    // renders into, or the main view never binds the probe.
    let Some(device) = device_or_skip("the dx9s pass's probe faces") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let mut pass = Dx9sPass::new(&device, target.subpass(), rig_uniform()).expect("a dx9s pass");
    let mut receiver =
        crate::shadow::receiver::ShadowReceiver::placeholder(&device).expect("a receiver");
    receiver.surface.probe = Some(std::sync::Arc::clone(&receiver.surface.placeholder_cube));
    pass.set_shadow(&receiver).expect("the receiver binds");
    assert!(pass.receiver().binds_probe(), "the main view samples it");
    pass.set_faces(true);
    assert!(
        !pass.receiver().binds_probe(),
        "a face binds the placeholder"
    );
    pass.set_faces(false);
    assert!(pass.receiver().binds_probe());
}

#[test]
fn the_draw_refuses_what_it_cannot_draw() {
    let Some(device) = device_or_skip("the dx9s draw refusals") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let mut meshes = MeshPass::new(&device, target.subpass()).expect("a mesh pass");
    let (desc, vertices, indices) = quad();
    let mesh = meshes
        .upload_mesh(desc, &vertices, &indices)
        .expect("the quad uploads");
    let atlas = meshes.upload_atlas_now(1, 1, &TEXEL).expect("the texel");
    let pass = Dx9sPass::new(&device, target.subpass(), rig_uniform()).expect("a dx9s pass");
    let program = texel_program();

    // A module whose epilogue is not the state's: the state's alpha test
    // missing from the module, then the module's fog missing.
    let mut untested = material(&program, Some(atlas), None, FaceCull::None);
    let test = Some(AlphaTest {
        greater_equal: true,
        reference: 0.5,
    });
    untested.state.alpha_test = test;
    assert!(matches!(
        pass.prepare(&meshes, &mesh, &untested),
        Err(DrawError::Epilogue { module, state })
            if module.alpha_test.is_none() && state.alpha_test == test
    ));
    let mut unfogged = material(&program, Some(atlas), None, FaceCull::None);
    unfogged.translated = translated(&program, Epilogue::default());
    assert!(matches!(
        pass.prepare(&meshes, &mesh, &unfogged),
        Err(DrawError::Epilogue { module, .. }) if module.fog.is_none()
    ));

    let untextured = material(&program, None, None, FaceCull::None);
    assert!(matches!(
        pass.prepare(&meshes, &mesh, &untextured),
        Err(DrawError::Sampler(0))
    ));

    let mut cube = Program {
        version: PS_2_0,
        instructions: vec![
            ins(
                Op::TexLd,
                dst(File::Temp, 0, FULL),
                &[src(File::Texture, 0), src(File::Sampler, 0)],
            ),
            ins(Op::Mov, dst(File::ColorOut, 0, FULL), &[src(File::Temp, 0)]),
        ],
        defs: Vec::new(),
        samplers: vec![(0, SamplerKind::Volume)],
    };
    // A volume sampler never reaches the draw: the translator refuses it
    // (the registries have no `texture3D[]`).
    assert!(translate(&cube, &options(Dialect::D3d9)).is_err());
    // A cube sampler with no uploaded cube binds the client's failed-load
    // placeholder and prepares (`super::super::cube`).
    cube.samplers = vec![(0, SamplerKind::Cube)];
    assert!(
        pass.prepare(
            &meshes,
            &mesh,
            &material(&cube, Some(atlas), None, FaceCull::None)
        )
        .is_ok(),
        "a cube sampler prepares on the placeholder"
    );
    // The same program on a 2D sampler prepares: the kind is the refusal.
    cube.samplers = vec![(0, SamplerKind::Dim2)];
    assert!(
        pass.prepare(
            &meshes,
            &mesh,
            &material(&cube, Some(atlas), None, FaceCull::None)
        )
        .is_ok()
    );
}

/// **a held `grTime` is the held seconds, whenever it is
/// read**; unheld, the pass's own clock (and wrapped hourly). Fails when the
/// clock read in place of the hold (two shots of one frame differ, Gadd's heat
/// haze).
#[test]
fn a_held_gr_time_ignores_the_wall_clock() {
    let clock = std::time::Instant::now();
    assert!((super::gr_time(clock, Some(1.0), None) - 1.0).abs() < f64::EPSILON);
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!((super::gr_time(clock, Some(1.0), None) - 1.0).abs() < f64::EPSILON);
    assert!(super::gr_time(clock, None, None) >= 0.02);
    assert!(
        super::gr_time(clock, Some(3601.5), None) < 2.0,
        "wrapped hourly"
    );
    // "Freeze world": stopped at the instant, however late it is read.
    let stopped = std::time::Instant::now();
    let at = super::gr_time(clock, None, Some(stopped));
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!((super::gr_time(clock, None, Some(stopped)) - at).abs() < f64::EPSILON);
}

/// **A draw into the env probe's faces takes no light of a fire**: it binds a
/// block without one, though the picture's is filled. Lights alone ask for the
/// modules that take them, as the weather does.
///
/// Fails when `receiver` has `for_faces` alone.
#[test]
fn the_probes_faces_take_no_fire() {
    let Some(device) = device_or_skip("the lights in the probe's faces") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let mut pass = Dx9sPass::new(&device, target.subpass(), rig_uniform()).expect("a dx9s pass");
    let mut receiver =
        crate::shadow::receiver::ShadowReceiver::placeholder(&device).expect("a receiver");
    assert!(!pass.surfaces_on());
    receiver.lights.on = true;
    pass.set_shadow(&receiver).expect("bound");
    assert!(pass.surfaces_on(), "the lights alone");
    assert_eq!(pass.receiver().lights.props, receiver.lights.props);
    pass.set_faces(true);
    assert_eq!(pass.receiver().lights.props, receiver.lights.none);
}

/// Two half-width quads side by side (west, east), each the texel program
/// over its own 1 x 1 texture, drawn in the record form with at most
/// `capacity` textures a set 2 (`None`: the layout's): the picture and each
/// draw's set 2.
fn two_textures(device: &RenderDevice, capacity: Option<u32>) -> (Vec<u8>, [u32; 2]) {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let mut meshes = MeshPass::new(device, target.subpass()).expect("a mesh pass");
    let (desc, vertices, indices) = quad();
    let mesh = meshes
        .upload_mesh(desc, &vertices, &indices)
        .expect("the quad uploads");
    let west = meshes.upload_atlas_now(1, 1, &TEXEL).expect("a texture");
    let east = meshes
        .upload_atlas_now(1, 1, &[30, 160, 220, 255])
        .expect("a texture");
    let pass = Dx9sPass::new(device, target.subpass(), rig_uniform()).expect("a pass");
    if let Some(capacity) = capacity {
        pass.set_record_texture_capacity(capacity)
            .expect("cap the array");
    }
    let program = texel_program();
    let prepare = |atlas| {
        pass.prepare(
            &meshes,
            &mesh,
            &material(&program, Some(atlas), None, FaceCull::None),
        )
        .expect("prepares")
    };
    let (a, b) = (prepare(west), prepare(east));
    let array = |prepared: &super::Dx9sPrepared| prepared.array;
    let at = |x: f32| {
        Transform::from_rows([
            [0.5, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ])
    };
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, GREY).expect("begin");
    pass.record(
        &mut builder,
        EXTENT,
        &camera(),
        &[
            super::Dx9sDraw::placed(&a, at(-30.0)),
            super::Dx9sDraw::placed(&b, at(30.0)),
        ],
    )
    .expect("records");
    (
        target.finish(builder).expect("read back"),
        [array(&a), array(&b)],
    )
}

/// **A record registry past the texture array's room
/// splits over several set 2s and draws the same picture**: two draws of two
/// textures with room for one texture an array are in arrays 0 and 1 (both
/// at element 0), byte-identical to the uncapped pass (both in array 0), the
/// two textures both on screen. Fails on: the second texture refused (the
/// prepare or the record errors), set 2 not rebound between the two draws (the
/// east quad drawn with the west texture), the element left a global index (1,
/// past the one-texture array). The uncapped pass is the reference.
#[test]
fn a_record_registry_past_the_array_room_splits_into_several_sets() {
    let Some(device) = device_or_skip("the split dx9s record registry") else {
        return;
    };
    let (whole, whole_arrays) = two_textures(&device, None);
    let (split, split_arrays) = two_textures(&device, Some(1));
    assert_eq!(whole_arrays, [0, 0]);
    assert_eq!(split_arrays, [0, 1]);
    let (y, west, east) = (EXTENT[1] / 2, EXTENT[0] / 4, EXTENT[0] * 3 / 4);
    assert_ne!(
        pixel(&whole, west, y),
        pixel(&whole, east, y),
        "both textures on screen"
    );
    let differ = whole
        .as_chunks::<4>()
        .0
        .iter()
        .zip(split.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differ, 0, "the split pass's picture");
}

/// **A translated pass after the fog's apply takes the froxel volume by its
/// blend's rule**: an unblended one its light and transmittance, an adding one
/// (the damage flash) fades to nothing, a twice multiplying one (the hover) to
/// the grey that leaves the picture as it is.
///
/// Fails when every row is given the emitted read's light.
#[test]
fn a_translated_pass_fades_in_the_froxel_fog_by_its_blend() {
    use crate::fog::volume::{AirVolume, air_volume_at};
    const LIGHT: [f32; 3] = [0.3, 0.4, 0.5];
    let Some(device) = device_or_skip("the dx9s pass in the froxel fog") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let mut meshes = MeshPass::new(&device, target.subpass()).expect("a mesh pass");
    let (desc, vertices, indices) = quad();
    let mesh = meshes
        .upload_mesh(desc, &vertices, &indices)
        .expect("the quad uploads");
    let atlas = meshes.upload_atlas_now(1, 1, &TEXEL).expect("the texture");
    let texel = TEXEL.map(|c| f32::from(c) / 255.0);
    let grey = GREY[0];
    let mut pass = Dx9sPass::new(&device, target.subpass(), rig_uniform()).expect("a dx9s pass");
    for (blend, fog) in [
        (None, crate::FogTarget::Haze),
        (
            Some((BlendFactor::One, BlendFactor::One)),
            crate::FogTarget::Black,
        ),
        (
            Some((BlendFactor::DestColour, BlendFactor::SrcColour)),
            crate::FogTarget::Grey,
        ),
    ] {
        let state = PassState {
            blend: blend.map(|(src, dst)| Blend { src, dst }),
            alpha_test: None,
            fog,
            samplers: vec![point()],
        };
        let mut made = material_with(&texel_program(), Some(atlas), state.clone());
        made.translated = translate(
            &texel_program(),
            &Options {
                epilogue: state.epilogue(),
                air: true,
                ..options(Dialect::D3d9)
            },
        )
        .expect("translates");
        let prepared = pass.prepare(&meshes, &mesh, &made).expect("prepares");
        for clear in [0.0_f32, 0.5, 1.0] {
            let [r, g, b] = LIGHT.map(|c| c * (1.0 - clear));
            let air = AirVolume::even(&device, [r, g, b, clear], air_volume_at(EXTENT));
            pass.set_air_fog(None, Some(air.expect("a volume")))
                .expect("the fog");
            let mut builder = target.begin_command_buffer().expect("a command buffer");
            target.begin(&mut builder, GREY).expect("begin");
            let draw = super::Dx9sDraw {
                air: true,
                ..super::Dx9sDraw::placed(&prepared, Transform::IDENTITY)
            };
            pass.record(&mut builder, EXTENT, &camera(), &[draw])
                .expect("records");
            let pixels = target.finish(builder).expect("read back");
            let got = pixel(&pixels, EXTENT[0] / 2, EXTENT[1] / 2);
            for c in 0..3 {
                let kept = texel[c] * clear;
                let want = match fog {
                    crate::FogTarget::Haze => kept + [r, g, b][c],
                    crate::FogTarget::Black => grey + kept,
                    _ => 2.0 * grey * (kept + 127.0 / 255.0 * (1.0 - clear)),
                };
                let off = (f32::from(got[c]) - want.min(1.0) * 255.0).abs();
                assert!(off <= 1.6, "{fog:?} at {clear}: {got:?}, {c} wants {want}");
            }
        }
    }
}
