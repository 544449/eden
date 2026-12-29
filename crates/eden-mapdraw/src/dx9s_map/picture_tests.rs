#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::integer_division,
    reason = "test fixtures: a 64 x 64 picture, an 8 x 8 texture, one quad"
)]

//! ONE retail material drawn by
//! its translated program (`dx9s.vert` + the module, `eden_render::dx9s::
//! draw`) and by the hand-written path (`mesh.vert` / `mesh.frag` running the
//! same material's `GRSN` stages, `crate::stage_map::material`), on one
//! device, the same mesh, the same texture and the same rig, and the two
//! pictures compared.
//!
//! The material is chosen by FORM, not by file id (ids differ per install):
//! the retail form `tex t0; mul_x2_sat r0.rgb, t0, v0; mov r0.a, …` — a
//! `ps_1_1` pass with one sampler, stage key `[0]` (UV set 0), lighting
//! request `oD0`, no blend / alpha test / named constant — whose `GRSN`
//! fallback is one `MODULATE2X(TEXTURE, DIFFUSE)` stage on the same texture
//! slot. Each one found in the retail archive is drawn both ways.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;
use eden_client::cull_mode;
use eden_client::dx9s_material::{DEFAULT_QUALITY, DEVICE_CAPS, Dx9sPass, picked_passes};
use eden_client::part_stages::{PartArg, PartStages, PartTexCoord};
use eden_render::dx9s::Dialect;
use eden_render::dx9s::draw::Dx9sDraw as Placed;
use eden_render::dx9s::draw::Dx9sPass as Dx9sDraw;
use eden_render::dx9s::vertex::{LIGHT_OD0, VertexInputs};
use eden_render::light::{LightRig, RIG_OMNI_SLOTS};
use eden_render::{
    AtlasId, DepthRule, DrawBand, FaceCull, MeshDraw, MeshPass, OffscreenTarget, RenderDevice,
    StageClamp, Transform,
};

use super::tests::retail_amats;
use super::{DrawFacts, EngineConstants};

const EXTENT: [u32; 2] = [64, 64];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// The largest per-channel difference the two paths may show: one step of
/// rounding each side of an `R8G8B8A8_UNORM` write.
const TOLERANCE: u8 = 2;
/// The fake `.dat` file id texture slot `s` resolves to (`BASE + s`): both
/// paths look a slot up through it, so a slot crossed on one side samples a
/// different texture.
const BASE: u32 = 1000;
/// `D3DTOP_MODULATE2X`.
const MODULATE2X: u32 = 5;
/// The texture's side: magnified over ~50 pixels, so both paths read mip 0.
const SIDE: u32 = 8;
/// Position, normal, UV set 0.
const STRIDE: u16 = 32;
/// The UVs stay a whole texel inside the edges, so no filter tap reaches the
/// border: `WRAP` (the hand-written sampler) and `CLAMP` agree there.
const UV_LO: f32 = 1.0 / 8.0;
const UV_HI: f32 = 7.0 / 8.0;

/// Whether `pass` and its `GRSN` fallback are the form (module docs).
fn is_the_form(pass: &Dx9sPass, stages: &PartStages) -> bool {
    let dx9s = pass.pixel.version == (1, 1)
        && pass.pass.vertex_shader.is_none()
        && pass.pass.stage_keys == [0]
        && pass.pass.flags == LIGHT_OD0
        && pass.state.blend.is_none()
        && pass.state.alpha_test.is_none()
        && pass.constants.is_empty()
        && pass.samplers.len() == 1
        && pass.pixel.texcoord_mask == 1
        && pass.pixel.input_mask == 1;
    let [stage] = stages.stages.as_slice() else {
        return false;
    };
    dx9s && stage.colour.d3d_op == MODULATE2X
        && stage.colour.arg1.source == PartArg::Texture
        && stage.colour.arg2.source == PartArg::Diffuse
        && stage.slot == Some(0)
        && stage.tex_coord == PartTexCoord::Uv(0)
        && stages.textures.first().copied().flatten()
            == pass.state.samplers.first().map(|s| BASE + s.slot)
}

/// A 100 x 100 quad in the x / z plane facing an eye on `-y`, both windings
/// (so either cull keeps one face), UVs `UV_LO..UV_HI`.
fn quad() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (x, z, u, v) in [
        (-50.0_f32, 50.0_f32, UV_LO, UV_LO),
        (50.0, 50.0, UV_HI, UV_LO),
        (-50.0, -50.0, UV_LO, UV_HI),
        (50.0, -50.0, UV_HI, UV_HI),
    ] {
        for value in [x, 0.0, z, 0.0, -1.0, 0.0, u, v] {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 3, 0, 2, 1, 2, 3, 1] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    let desc = MeshDesc {
        normal_offset: NonZeroU16::new(12),
        texcoord0_offset: NonZeroU16::new(24),
        ..MeshDesc::bare(4, NonZeroU16::new(STRIDE).expect("32 is not zero"), 12)
    };
    (desc, vertices, indices)
}

/// An 8 x 8 texture, every texel a different colour and alpha.
fn texture() -> Vec<u8> {
    let mut texels = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            texels.extend_from_slice(&[
                (32 * x + 16) as u8,
                (32 * y + 16) as u8,
                (128 + 8 * (x + y)) as u8,
                (255 - 16 * x) as u8,
            ]);
        }
    }
    texels
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / len)
}

/// Two directionals under an ambient, the map light on (`omni_count.y`:
/// `mesh.frag`'s `max(N.L, 0)` and saturated sum, which is the client's
/// `oD0`), no point light; the sum stays below 1 so the `x2` shows.
fn rig() -> LightRig {
    let key = unit([0.3, -0.8, 0.5]);
    let fill = unit([-0.5, -0.5, 0.2]);
    LightRig {
        key_dir_intensity: [key[0], key[1], key[2], 0.5],
        key_colour: [1.0, 0.9, 0.8, 0.0],
        fill_dir_intensity: [fill[0], fill[1], fill[2], 0.25],
        fill_colour: [0.6, 0.7, 1.0, 0.0],
        ambient_colour: [0.15, 0.15, 0.2, 0.0],
        omni_count: [0.0, 1.0, 0.0, 0.0],
        omni_pos_far: [[0.0; 4]; RIG_OMNI_SLOTS],
        omni_colour_ref: [[0.0; 4]; RIG_OMNI_SLOTS],
        zone_key_dir: [0.0; 4],
        zone_key_colour: [0.0; 4],
        zone_fill_dir: [0.0; 4],
        zone_fill_colour: [0.0; 4],
        zone_ambient: [0.0; 4],
        constant_sun: [0.0; 4],
        painted_light: [0.0; 4],
    }
}

fn camera() -> eden_render::camera::Camera {
    eden_render::camera::camera(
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

/// The epilogue both paths draw under: `ALPHATESTENABLE` with
/// `GREATEREQUAL` and this `ALPHAREF`, and this haze set on both passes.
#[derive(Clone, Copy)]
struct Epilogue {
    alpha_ref: u32,
    fog_params: [f32; 4],
    fog_colour: [f32; 4],
}

/// The two pictures of `pass` / `stages`, under `epilogue` if any:
/// `grLightDirDiffuse0`: the rig's key colour times its intensity.
fn key_diffuse0(rig: &LightRig) -> [f32; 4] {
    let k = rig.key_dir_intensity[3];
    [
        rig.key_colour[0] * k,
        rig.key_colour[1] * k,
        rig.key_colour[2] * k,
        0.0,
    ]
}

/// `(hand-written, translated)`.
fn both_pictures(
    device: &RenderDevice,
    pass: &Dx9sPass,
    stages: &PartStages,
    epilogue: Option<Epilogue>,
) -> (Vec<u8>, Vec<u8>) {
    let mut pass = pass.clone();
    if let Some(e) = epilogue {
        pass.state.alpha_test = Some((super::CMP_GREATER_EQUAL, e.alpha_ref));
    }
    let classic = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let mut mesh_pass = MeshPass::with_rig(device, classic.subpass(), rig()).expect("a mesh pass");
    if let Some(e) = epilogue {
        // D3D9 saturates each stage (the reference); the program's `_sat` does.
        mesh_pass.set_stage_clamp(StageClamp::D3d9);
        mesh_pass
            .set_fog(e.fog_params, e.fog_colour)
            .expect("the classic haze");
    }
    let (desc, vertices, indices) = quad();
    let mesh = mesh_pass
        .upload_mesh(desc, &vertices, &indices)
        .expect("the quad uploads");
    let atlas = mesh_pass
        .upload_atlas_now(SIDE, SIDE, &texture())
        .expect("the texture uploads");
    let slot = pass.state.samplers[0].slot;
    let uploaded: BTreeMap<u32, AtlasId> = [(BASE + slot, atlas)].into_iter().collect();
    let cull = match cull_mode::binary(0, Some(pass.pass.quality)) {
        cull_mode::Cull::None => FaceCull::None,
        cull_mode::Cull::Ccw => FaceCull::Ccw,
        cull_mode::Cull::Cw => FaceCull::Cw,
    };

    let (stage_material, _) =
        crate::stage_map::material(stages, &uploaded, None, None).expect("the GRSN stages map");
    let draw = MeshDraw {
        mesh: &mesh,
        transform: Transform::IDENTITY,
        base_colour: [1.0; 3],
        atlas: None,
        blend: None,
        // The same mapping the translated side takes (`pass_state`).
        alpha_test: super::pass_state(&pass.state)
            .expect("the state maps")
            .alpha_test,
        depth: DepthRule::OPAQUE,
        band: DrawBand::OPAQUE,
        palette: None,
        stages: Some(&stage_material),
        cull,
        pass: 0,
        alpha: eden_render::DrawAlpha::FULL,
        lights: eden_render::NO_LIGHTS,
    };
    let mut builder = classic.begin_command_buffer().expect("a command buffer");
    classic.begin(&mut builder, BLACK).expect("begin");
    mesh_pass
        .record(&mut builder, EXTENT, &camera(), &[draw])
        .expect("the hand-written draw records");
    let hand_written = classic.finish(builder).expect("read back");

    let translated_target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let mut dx9s = Dx9sDraw::new(device, translated_target.subpass(), rig()).expect("a dx9s pass");
    if let Some(e) = epilogue {
        dx9s.set_fog(e.fog_params, e.fog_colour)
            .expect("the translated haze");
    }
    let rig = rig();
    let material = super::material(
        &pass,
        Dialect::D3d9,
        &DrawFacts {
            vertex: VertexInputs {
                uv_sets: 1,
                has_normal: true,
                has_frame: false,
                directional: 2,
                tex_trans: [[[0.0; 4]; 2]; 8],
            },
            engine: EngineConstants {
                model_colour: [1.0; 4],
                light_dir_diffuse0: key_diffuse0(&rig),
            },
            cull: cull_mode::binary(0, Some(pass.pass.quality)),
            depth: DepthRule::OPAQUE,
            material_flags: 0,
            still: false,
            texture: &|slot| (uploaded.get(&(BASE + slot)).copied(), false),
            cube: None,
            constant: &|_| None,
        },
    )
    .expect("the pass translates");
    let prepared = dx9s
        .prepare(&mesh_pass, &mesh, &material)
        .expect("the translated pass prepares");
    let mut builder = translated_target
        .begin_command_buffer()
        .expect("a command buffer");
    translated_target.begin(&mut builder, BLACK).expect("begin");
    dx9s.record(
        &mut builder,
        EXTENT,
        &camera(),
        &[Placed::placed(&prepared, Transform::IDENTITY)],
    )
    .expect("the translated draw records");
    let translated = translated_target.finish(builder).expect("read back");
    (hand_written, translated)
}

/// The largest RGB difference between two pictures, and how many pixels the
/// first one covers (not the clear colour).
fn compare(a: &[u8], b: &[u8]) -> (u8, usize) {
    let mut worst = 0;
    let mut covered = 0;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        for c in 0..3 {
            worst = worst.max(pa[c].abs_diff(pb[c]));
        }
        covered += usize::from(pa[..3] != [0, 0, 0]);
    }
    (worst, covered)
}

/// **One retail material draws the same picture through its translated
/// program as through the hand-written path, and fogs alike through both** —
/// every file of the form (module docs) in the archive. Unfogged: each pixel's
/// RGB within [`TOLERANCE`], the quad covering most of the frame and the
/// picture textured (more than one colour). Fails on the translated draw
/// sampling the wrong slot or UV set, dropping the `x2` or the lighting, a
/// lighting term or the rig read differently from `mesh.frag`, the camera,
/// transform or vertex layout crossed. Both sides are Eden's: the `GRSN` stage
/// builder and `mesh.frag` against the `DX9S` tokens, the translator and
/// `dx9s.vert`.
///
/// Fogged: one haze (factor 0.5, a blue-grey colour) set on both passes, the
/// classic stages saturated as D3D9's are (the program's `_sat` is), and the
/// retail `ALPHAREF` 1 `GREATEREQUAL` test on both: each pixel's RGB within
/// [`TOLERANCE`], every pixel kept (both alphas are at least 1/255) and the
/// picture moved toward the haze. The cut itself is NOT compared across the
/// paths: the form's `GRSN` alpha is 1 everywhere while its program's is the
/// texture's (authoring); the translator's cut is pinned by
/// `eden_render::dx9s` `gpu_tests` / `draw`. Fails on the epilogue's fog
/// mixing another way or toward another colour, `Dx9sPass::set_fog` not
/// reaching the module, the alpha test cutting a kept pixel. The fog's two
/// sides are `mesh.frag` and the translator's own SPIR-V.
///
/// `EDEN_GAME_DAT` names the archive; `EDEN_REQUIRE_GAME_DAT=1` and
/// `EDEN_REQUIRE_VULKAN=1` turn the skips into failures.
#[test]
#[ignore = "needs the 4.2 GB retail Gw.dat and a Vulkan device"]
fn one_retail_material_draws_and_fogs_as_the_hand_written_path() {
    let epilogue = Epilogue {
        alpha_ref: 1,
        fog_params: [0.0, 0.5, 0.0, 0.0],
        fog_colour: [0.3, 0.4, 0.6, 0.0],
    };
    let Some(found) = the_forms() else {
        return;
    };
    let Some(device) = crate::gpu_test::or_skip("the dx9s picture test", || {
        let instance = eden_render::instance::headless_instance()?;
        RenderDevice::new(&instance, None)
    }) else {
        return;
    };
    for (file_id, pass, stages) in &found {
        let (hand_written, clear) = both_pictures(&device, pass, stages, None);
        let (worst, covered) = compare(&hand_written, &clear);
        let colours: std::collections::BTreeSet<&[u8]> =
            clear.as_chunks::<4>().0.iter().map(|p| &p[..3]).collect();
        println!(
            "file {file_id} (archive EDEN_GAME_DAT): worst RGB difference {worst}, {covered} \
             pixels covered, {} colours",
            colours.len()
        );
        assert!(
            covered > (EXTENT[0] * EXTENT[1] / 2) as usize,
            "file {file_id}: the quad covers {covered} pixels"
        );
        assert!(
            colours.len() > 16,
            "file {file_id}: the picture is not textured"
        );
        assert!(
            worst <= TOLERANCE,
            "file {file_id}: the translated picture differs by {worst}"
        );

        let (hand_written, translated) = both_pictures(&device, pass, stages, Some(epilogue));
        let (worst, covered) = compare(&hand_written, &translated);
        let (_, kept) = compare(&translated, &translated);
        let (moved, _) = compare(&clear, &translated);
        println!(
            "file {file_id} (archive EDEN_GAME_DAT): fogged, worst RGB difference {worst}, \
             {covered} / {kept} pixels kept, moved by up to {moved}"
        );
        assert!(
            covered > (EXTENT[0] * EXTENT[1] / 2) as usize && kept == covered,
            "file {file_id}: kept {covered} (hand-written) / {kept} (translated)"
        );
        assert!(moved > 16, "file {file_id}: the haze moved nothing");
        assert!(
            worst <= TOLERANCE,
            "file {file_id}: the fogged translated picture differs by {worst}"
        );
    }
}

/// Every file of the form (module docs) in the archive, `None` when the
/// archive is absent (a skip).
fn the_forms() -> Option<Vec<(u32, Dx9sPass, PartStages)>> {
    let amats = retail_amats()?;
    let mut found = Vec::new();
    for (file_id, bytes) in &amats {
        let Ok(Some(passes)) = picked_passes(bytes, DEFAULT_QUALITY, DEVICE_CAPS) else {
            continue;
        };
        let [pass] = passes.as_slice() else {
            continue;
        };
        let Ok(layers) = eden_assets::material::stages::binary_layers(bytes) else {
            continue;
        };
        let Ok(stages) = eden_client::part_stages::lower(&layers, &|t| Some(BASE + t), false)
        else {
            continue;
        };
        if is_the_form(pass, &stages) {
            found.push((*file_id, pass.clone(), stages));
        }
    }
    assert!(!found.is_empty(), "no retail material of the form");
    Some(found)
}
