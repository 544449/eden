//! The stage uber-shader on a device: its formulas, its argument rules, the legacy program's byte
//! identity, and direct/indirect agreement (the direct-record reference replaced the classic record;
//! it runs only on a device without the bindless features). `EDEN_REQUIRE_VULKAN=1` turns a skip
//! into a failure.
//!
//! Each op test renders the op AND a different op in the same slot, and asserts
//! the expectation holds for the first and fails for the second.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use super::{
    MAX_TSS_STAGES, StageDesc, StageMaterial, StageProgram, StageTexCoord, TssArg, TssArgRef,
    TssChannel, TssOp,
};
use crate::gpu_tests::device_or_skip;
use crate::light::CLEAR_COLOUR;
use crate::{
    AlphaTest, AtlasId, Blend, BlendFactor, DepthRule, DrawBand, GpuMesh, MeshDraw, MeshPass,
    OffscreenTarget, RenderDevice, Transform, camera,
};

const EXTENT: [u32; 2] = [128, 128];
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];
const VIEW_AXIS: [f32; 3] = [0.0, 1.0, 0.0];

/// A 100-unit quad in the x / -z plane facing `+y`, its corner at
/// `(x0, 0, -z0)`, with or without a normal.
fn quad(pass: &MeshPass, x0: f32, z0: f32, normal: Option<[f32; 3]>) -> GpuMesh {
    let corners: [([f32; 3], [f32; 2]); 4] = [
        ([x0, 0.0, -z0], [0.0, 1.0]),
        ([x0 + 100.0, 0.0, -z0], [1.0, 1.0]),
        ([x0, 0.0, -z0 - 100.0], [0.0, 0.0]),
        ([x0 + 100.0, 0.0, -z0 - 100.0], [1.0, 0.0]),
    ];
    let mut vertices = Vec::new();
    for (position, uv) in corners {
        let n = normal.map_or_default(Vec::from);
        for value in position.into_iter().chain(n).chain(uv) {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let indices: Vec<u8> = [0_u16, 1, 2, 2, 1, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let has_normal = normal.is_some();
    let desc = eden_assets::model::MeshDesc {
        normal_offset: if has_normal {
            std::num::NonZeroU16::new(12)
        } else {
            None
        },
        texcoord0_offset: std::num::NonZeroU16::new(if has_normal { 24 } else { 12 }),
        ..eden_assets::model::MeshDesc::bare(
            4,
            std::num::NonZeroU16::new(if has_normal { 32 } else { 20 }).expect("stride"),
            6,
        )
    };
    pass.upload_mesh(desc, &vertices, &indices).expect("quad")
}

fn view_of(x1: f32, z1: f32) -> crate::camera::Camera {
    camera::frame_bounding_box(
        [0.0, 0.0, -z1],
        [x1, 0.0, 0.0],
        GAME_UP,
        VIEW_AXIS,
        std::f32::consts::FRAC_PI_6,
        1.0,
    )
    .expect("framing")
}

fn draw<'a>(mesh: &'a GpuMesh, stages: Option<&'a StageMaterial>) -> MeshDraw<'a> {
    MeshDraw {
        cull: crate::FaceCull::None,
        mesh,
        transform: Transform::IDENTITY,
        base_colour: [1.0, 0.0, 1.0],
        atlas: None,
        blend: None,
        alpha_test: None,
        palette: None,
        stages,
        depth: DepthRule::OPAQUE,
        band: DrawBand::OPAQUE,
        pass: 0,
        alpha: crate::DrawAlpha::FULL,
        lights: crate::NO_LIGHTS,
    }
}

fn shoot(
    target: &OffscreenTarget,
    pass: &mut MeshPass,
    view: &crate::camera::Camera,
    draws: &[MeshDraw<'_>],
    bindless: bool,
) -> Vec<u8> {
    let mut builder = target.begin_command_buffer().expect("builder");
    target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
    // Not `bindless`: the direct-record reference (`MeshPass::set_direct_record`).
    pass.set_direct_record(!bindless);
    pass.record_bindless(&mut builder, target.extent(), view, draws)
        .expect("bindless record");
    pass.set_direct_record(false);
    target.finish(builder).expect("finish")
}

fn pixel(frame: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * EXTENT[0] + x) * 4) as usize;
    [frame[at], frame[at + 1], frame[at + 2], frame[at + 3]]
}

fn centre(frame: &[u8]) -> [u8; 4] {
    pixel(frame, EXTENT[0] / 2, EXTENT[1] / 2)
}

fn close(got: [u8; 4], want: [f32; 4]) -> bool {
    got.iter()
        .zip(want)
        .all(|(&g, w)| (f32::from(g) - (w.clamp(0.0, 1.0) * 255.0)).abs() <= 1.5)
}

fn n(v: [u8; 4]) -> [f32; 4] {
    v.map(|c| f32::from(c) / 255.0)
}

fn stage(colour: TssChannel, alpha: TssChannel, slot: Option<u8>) -> StageDesc {
    StageDesc {
        colour,
        alpha,
        texture: slot,
        tex_coord: StageTexCoord::Uv(0),
    }
}

/// Stage 0 loads slot 0 (colour and alpha); stage 1 is `op(TEXTURE slot 1,
/// CURRENT)` on both channels.
fn two_stage(op: TssOp, t0: AtlasId, t1: AtlasId) -> StageMaterial {
    let load = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let combine = TssChannel::new(op, TssArg::Texture, TssArg::Current);
    let program =
        StageProgram::new(&[stage(load, load, Some(0)), stage(combine, combine, Some(1))])
            .expect("valid");
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(t0);
    textures[1] = Some(t1);
    StageMaterial {
        program,
        textures,
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    }
}

struct Rig {
    device: RenderDevice,
    target: OffscreenTarget,
}

fn rig(what: &str) -> Option<Rig> {
    let device = device_or_skip(what)?;
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("target");
    Some(Rig { device, target })
}

const T0: [u8; 4] = [120, 60, 30, 200];
const T1: [u8; 4] = [100, 150, 60, 128];

/// The per-op formulas on a 2-stage quad with two flat textures, unlit (no
/// normal: DIFFUSE = 1, no fog), colour AND alpha read back.
///
/// Fails on: a formula wrong in `stage_program.glsl` (a missing `2.0`, an
/// argument order swapped in `mix`, BLENDTEXTUREALPHA weighting by CURRENT's
/// alpha); an op code off by one; the slot-1 texture not bound. Each op is also
/// drawn as another and must then miss. 1x1 textures, so no filtering;
/// tolerance 1.5/255 for the unorm round trip.
#[test]
fn each_stage_op_computes_its_formula_and_another_op_does_not() {
    let Some(rig) = rig("the stage-op formulas") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let t0 = pass.upload_atlas_now(1, 1, &T0).expect("t0");
    let t1 = pass.upload_atlas_now(1, 1, &T1).expect("t1");
    let mesh = quad(&pass, 0.0, 0.0, None);
    let view = view_of(100.0, 100.0);
    let (a, b) = (n(T0), n(T1));
    let lerp = |x: f32, y: f32, t: f32| x + (y - x) * t;
    // (op, expected, other op)
    let cases: [(TssOp, [f32; 4], TssOp); 6] = [
        (
            TssOp::Modulate,
            [b[0] * a[0], b[1] * a[1], b[2] * a[2], b[3] * a[3]],
            TssOp::Add,
        ),
        (
            TssOp::Add,
            [b[0] + a[0], b[1] + a[1], b[2] + a[2], 1.0],
            TssOp::Modulate,
        ),
        (
            TssOp::Modulate2x,
            [
                2.0 * b[0] * a[0],
                2.0 * b[1] * a[1],
                2.0 * b[2] * a[2],
                2.0 * b[3] * a[3],
            ],
            TssOp::Modulate,
        ),
        (
            TssOp::BlendTextureAlpha,
            [
                lerp(a[0], b[0], b[3]),
                lerp(a[1], b[1], b[3]),
                lerp(a[2], b[2], b[3]),
                lerp(a[3], b[3], b[3]),
            ],
            TssOp::BlendCurrentAlpha,
        ),
        (TssOp::SelectArg1, b, TssOp::SelectArg2),
        (TssOp::SelectArg2, a, TssOp::SelectArg1),
    ];
    for (op, want, other) in cases {
        let material = two_stage(op, t0, t1);
        let got = centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&material))],
            false,
        ));
        assert!(close(got, want), "{op:?}: got {got:?}, want {want:?}");
        let control = two_stage(other, t0, t1);
        let got = centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&control))],
            false,
        ));
        assert!(
            !close(got, want),
            "{op:?} swapped for {other:?} still reads {want:?}: the check cannot fail"
        );
    }
}

/// **The detail plate MODULATEs, it does not replace** (a 32x32 plate
/// must not paint over a 256x256 skin): a red/green base at stage 0 and a
/// 1x1 grey detail at stage 1. MODULATE keeps both base colours, halved;
/// SELECTARG1 (replace) leaves one flat grey.
///
/// Fails on: stage 1 replacing the accumulator; stage 1 sampling slot 0.
#[test]
fn a_detail_plate_modulates_the_base_and_does_not_replace_it() {
    let Some(rig) = rig("the detail-plate rule") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    // 8x8, left half red, right half green: wide pure regions under the
    // linear sampler.
    let px: Vec<u8> = (0..64)
        .flat_map(|i| {
            if i % 8 < 4 {
                [200, 0, 0, 255]
            } else {
                [0, 200, 0, 255]
            }
        })
        .collect();
    let base = pass.upload_atlas_now(8, 8, &px).expect("base");
    let detail = pass
        .upload_atlas_now(1, 1, &[128, 128, 128, 255])
        .expect("detail");
    let mesh = quad(&pass, 0.0, 0.0, None);
    let view = view_of(100.0, 100.0);
    let mut shade = |op| {
        let material = two_stage(op, base, detail);
        let frame = shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&material))],
            false,
        );
        let (c, d) = (EXTENT[0] / 2, EXTENT[0] / 8);
        [pixel(&frame, c - d, c), pixel(&frame, c + d, c)]
    };
    let grey = 128.0 / 255.0;
    let red = [200.0 / 255.0 * grey, 0.0, 0.0, 1.0];
    let green = [0.0, 200.0 / 255.0 * grey, 0.0, 1.0];
    let [left, right] = shade(TssOp::Modulate);
    assert!(
        (close(left, red) && close(right, green)) || (close(left, green) && close(right, red)),
        "MODULATE must keep the base's two colours, halved: {left:?} {right:?}"
    );
    let [left, right] = shade(TssOp::SelectArg1);
    assert_eq!(left, right, "the replace control paints one flat plate");
}

/// **Lighting reaches a stage only through DIFFUSE, and stage 0's CURRENT is
/// DIFFUSE**. On a LIT quad:
/// `SELECTARG1(TEXTURE)` and `MODULATE(TEXTURE, TFACTOR)` draw the bare texel
/// (unlit, TFACTOR white); `MODULATE(TEXTURE, DIFFUSE)` and `MODULATE(TEXTURE,
/// CURRENT)` draw the same lit picture, which is not the texel.
///
/// Fails on: lighting applied after the chain (every op lit, the defect);
/// stage-0 CURRENT read as white or as zero; TFACTOR not white.
#[test]
fn lighting_reaches_the_colour_only_through_diffuse() {
    let Some(rig) = rig("the DIFFUSE rule") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let texel = [160, 120, 80, 255];
    let t = pass.upload_atlas_now(1, 1, &texel).expect("t");
    let mesh = quad(&pass, 0.0, 0.0, Some([0.0, -1.0, 0.0]));
    let view = view_of(100.0, 100.0);
    let mut one = |arg2: TssArg| {
        let colour = TssChannel::new(TssOp::Modulate, TssArg::Texture, arg2);
        let alpha = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
        let mut textures = [None; MAX_TSS_STAGES];
        textures[0] = Some(t);
        let material = StageMaterial {
            program: StageProgram::new(&[stage(colour, alpha, Some(0))]).expect("valid"),
            textures,
            tfactor: StageMaterial::WHITE,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        };
        shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&material))],
            false,
        )
    };
    let tfactor = one(TssArg::TFactor);
    let diffuse = one(TssArg::Diffuse);
    let current = one(TssArg::Current);
    assert!(close(centre(&tfactor), n(texel)), "TFACTOR is white: unlit");
    assert_ne!(
        centre(&diffuse),
        centre(&tfactor),
        "DIFFUSE carries the light"
    );
    assert_eq!(diffuse, current, "stage-0 CURRENT is DIFFUSE");
    let select = {
        let colour = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Diffuse);
        let mut textures = [None; MAX_TSS_STAGES];
        textures[0] = Some(t);
        let material = StageMaterial {
            program: StageProgram::new(&[stage(colour, colour, Some(0))]).expect("valid"),
            textures,
            tfactor: StageMaterial::WHITE,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        };
        shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&material))],
            false,
        )
    };
    assert!(
        close(centre(&select), n(texel)),
        "SELECTARG1(TEXTURE) discards ARG2, so the light never reaches it"
    );
}

/// **A part whose daylight is painted into its textures keeps the rig's share
/// of its colour**, and all of it, to the byte, where no share is set. A part
/// not marked never loses any.
///
/// Fails when the shader does not ask for `painted_light.w` (black without a
/// share) or for its flag (the other part darkens).
#[test]
fn a_painted_part_keeps_the_rigs_share_of_its_colour() {
    let Some(rig) = rig("the painted light") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let texel = [160, 120, 80, 255];
    let atlas = pass.upload_atlas_now(1, 1, &texel).expect("an atlas");
    let plain = quad(&pass, 0.0, 0.0, Some([0.0, -1.0, 0.0]));
    let mut painted = plain.clone();
    painted.set_painted(true);
    let view = view_of(100.0, 100.0);
    let load = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Diffuse);
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(atlas);
    let material = StageMaterial {
        program: StageProgram::new(&[stage(load, load, Some(0))]).expect("valid"),
        textures,
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    };
    let own = crate::light::rig_uniform_under_with_ambient(crate::light::RIG_DIR_SENSE, [0.3; 3]);
    let mut shot = |mesh: &GpuMesh, rig_of: crate::light::LightRig| {
        pass.set_rig(rig_of).expect("the rig");
        let draws = [draw(mesh, Some(&material))];
        shoot(&rig.target, &mut pass, &view, &draws, true)
    };
    let night = own.with_painted_light([0.25, 0.5, 0.75]);
    let day = shot(&plain, own);
    assert!(close(centre(&day), n(texel)), "unlit: {:?}", centre(&day));
    assert!(shot(&painted, own) == day, "no share set");
    assert!(shot(&plain, night) == day, "a part not marked");
    let [r, g, b, a] = n(texel);
    let dark = centre(&shot(&painted, night));
    assert!(close(dark, [0.25 * r, 0.5 * g, 0.75 * b, a]), "{dark:?}");
}

/// A mixed scene: textured, untextured, no-normal, lit at three normals,
/// alpha-tested, blended, under a partial fog -- every legacy branch.
fn legacy_scene<'a>(
    meshes: &'a [GpuMesh],
    atlases: &[AtlasId],
    staged: Option<&'a StageMaterial>,
) -> Vec<MeshDraw<'a>> {
    meshes
        .iter()
        .enumerate()
        .map(|(i, mesh)| MeshDraw {
            cull: crate::FaceCull::None,
            mesh,
            transform: Transform::IDENTITY,
            base_colour: [0.1 + 0.1 * i as f32, 0.8, 0.3],
            atlas: (i != 2).then(|| atlases[i % atlases.len()]),
            blend: (i == 4).then_some(Blend {
                src: BlendFactor::SrcAlpha,
                dst: BlendFactor::InvSrcAlpha,
            }),
            alpha_test: (i == 3).then_some(AlphaTest {
                greater_equal: true,
                reference: 0.5,
            }),
            palette: None,
            stages: if i == 5 { staged } else { None },
            depth: DepthRule::OPAQUE,
            band: DrawBand::OPAQUE,
            pass: 0,
            alpha: crate::DrawAlpha::FULL,
            lights: crate::NO_LIGHTS,
        })
        .collect()
}

fn legacy_fixture(pass: &mut MeshPass) -> (Vec<GpuMesh>, Vec<AtlasId>) {
    let normals = [
        Some([0.0, -1.0, 0.0]),
        Some([0.6, -0.8, 0.0]),
        Some([0.0, -0.6, -0.8]),
        Some([-0.36, -0.48, 0.8]),
        Some([0.0, -1.0, 0.0]),
        None,
    ];
    let meshes = normals
        .iter()
        .enumerate()
        .map(|(i, normal)| {
            quad(
                pass,
                (i % 3) as f32 * 110.0,
                (i / 3) as f32 * 110.0,
                *normal,
            )
        })
        .collect();
    // 2x2 gradients with partial alpha, so the alpha test cuts per texel.
    let atlases = (0..3_u8)
        .map(|k| {
            let px: Vec<u8> = (0..4_u8)
                .flat_map(|t| [40 + 50 * t, 200 - 40 * t, 60 * k + 20 * t, 70 + 60 * t])
                .collect();
            pass.upload_atlas_now(2, 2, &px).expect("atlas")
        })
        .collect();
    (meshes, atlases)
}

/// **The indirect record and the direct-record reference draw one picture with
/// stage programs too** (it replaced the classic record): the legacy fixture plus a 3-stage,
/// 3-slot program on the last quad (bindless reads `textures[]`).
///
/// Fails on: a packed draw's `firstInstance` naming another draw's record (its
/// `pal.w` and slots); a dedup that merges two programs differing only in the
/// present mask.
#[test]
fn direct_and_indirect_agree_on_staged_draws() {
    let Some(rig) = rig("staged direct/indirect agreement") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let (meshes, atlases) = legacy_fixture(&mut pass);
    let load = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let add = TssChannel::new(TssOp::AddSmooth, TssArg::Texture, TssArg::Current);
    let pm = TssChannel {
        op: TssOp::BlendTextureAlphaPm,
        arg1: TssArgRef::plain(TssArg::Texture),
        arg2: TssArgRef {
            source: TssArg::Current,
            complement: true,
        },
    };
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(atlases[2]);
    textures[3] = Some(atlases[0]);
    textures[6] = Some(atlases[1]);
    let material = StageMaterial {
        program: StageProgram::new(&[
            stage(load, load, Some(0)),
            stage(add, load, Some(3)),
            stage(pm, pm, Some(6)),
        ])
        .expect("valid"),
        textures,
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    };
    let view = view_of(320.0, 210.0);
    let draws = legacy_scene(&meshes, &atlases, Some(&material));
    let direct = shoot(&rig.target, &mut pass, &view, &draws, false);
    let bindless = shoot(&rig.target, &mut pass, &view, &draws, true);
    let differing = direct
        .as_chunks::<4>()
        .0
        .iter()
        .zip(bindless.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differing, 0, "{differing} pixels differ direct vs indirect");
    // The staged quad is not the legacy one: the program reached the draw.
    let legacy = shoot(
        &rig.target,
        &mut pass,
        &view,
        &legacy_scene(&meshes, &atlases, None),
        false,
    );
    assert_ne!(direct, legacy, "the stage program changed nothing");
}

/// A [`quad`] with a normal and a constant UV set 1 at offset 32 (stride 40).
fn quad_uv1(pass: &MeshPass, normal: [f32; 3], uv1: [f32; 2]) -> GpuMesh {
    let corners: [([f32; 3], [f32; 2]); 4] = [
        ([0.0, 0.0, 0.0], [0.0, 1.0]),
        ([100.0, 0.0, 0.0], [1.0, 1.0]),
        ([0.0, 0.0, -100.0], [0.0, 0.0]),
        ([100.0, 0.0, -100.0], [1.0, 0.0]),
    ];
    let mut vertices = Vec::new();
    for (position, uv) in corners {
        for value in position.into_iter().chain(normal).chain(uv).chain(uv1) {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let indices: Vec<u8> = [0_u16, 1, 2, 2, 1, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let desc = eden_assets::model::MeshDesc {
        normal_offset: std::num::NonZeroU16::new(12),
        texcoord0_offset: std::num::NonZeroU16::new(24),
        texcoord1_offset: std::num::NonZeroU16::new(32),
        ..eden_assets::model::MeshDesc::bare(4, std::num::NonZeroU16::new(40).expect("stride"), 6)
    };
    pass.upload_mesh(desc, &vertices, &indices).expect("quad")
}

/// An 8x1 plate, left half red, right half green.
fn red_green(pass: &mut MeshPass) -> AtlasId {
    let px: Vec<u8> = (0..8)
        .flat_map(|i| {
            if i < 4 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            }
        })
        .collect();
    pass.upload_atlas_now(8, 1, &px).expect("plate")
}

/// One `SELECTARG1(TEXTURE)` stage on slot 0 at `tex_coord`.
fn select_at(t: AtlasId, tex_coord: StageTexCoord) -> StageMaterial {
    let colour = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(t);
    StageMaterial {
        program: StageProgram::new(&[StageDesc {
            colour,
            alpha: colour,
            texture: Some(0),
            tex_coord,
        }])
        .expect("valid"),
        textures,
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    }
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// **A stage samples its own UV set**: UV set 1 is a constant
/// `(0.8, 0.5)`, green; set 0 at the centre is the red/green seam.
///
/// Fails on: set 1 not bound (location 4 aliasing the position), the texcoord
/// code ignored (every stage on set 0), sets swapped in `stage_uv`. The control
/// draws the same program on set 0 and must not read green, on both paths.
#[test]
fn a_stage_samples_its_own_uv_set() {
    let Some(rig) = rig("the UV-set rule") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let plate = red_green(&mut pass);
    let mesh = quad_uv1(&pass, [0.0, -1.0, 0.0], [0.8, 0.5]);
    let view = view_of(100.0, 100.0);
    for bindless in [false, true] {
        let material = select_at(plate, StageTexCoord::Uv(1));
        let got = centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&material))],
            bindless,
        ));
        assert!(close(got, GREEN), "set 1 samples green: {got:?}");
        let control = select_at(plate, StageTexCoord::Uv(0));
        let got = centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&control))],
            bindless,
        ));
        assert!(!close(got, GREEN), "set 0 is the seam, not green: {got:?}");
    }
}

/// **A stage's UV transform moves its texcoord** (the game's
/// `u' = _11 u + _12 v + _14`): UV set 1 is a constant `(0.2, 0.5)`, red;
/// `u' = 1 - u` reads `0.8`, green, on both paths. A second draw in the same
/// frame with its own transform (`u' = u + 0.6`) lands its block after the
/// first record's, and must read its own.
///
/// Fails on: the transform not applied (red), applied with the wrong row (the
/// `v` row: `0.5`, the seam), the block word not set or a block aliased to
/// another record's. The control draws no transform and must read red.
#[test]
fn a_stage_uv_transform_moves_its_texcoord() {
    let Some(rig) = rig("the UV transform") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let plate = red_green(&mut pass);
    let mesh = quad_uv1(&pass, [0.0, -1.0, 0.0], [0.2, 0.5]);
    let view = view_of(100.0, 100.0);
    for bindless in [false, true] {
        let mut flipped = select_at(plate, StageTexCoord::Uv(1));
        flipped.uv_transforms[0] = Some([-1.0, 0.0, 1.0, 0.0, 1.0, 0.0]);
        let mut shifted = flipped;
        shifted.uv_transforms[0] = Some([1.0, 0.0, 0.6, 0.0, 1.0, 0.0]);
        for material in [flipped, shifted] {
            let other = if material == flipped {
                shifted
            } else {
                flipped
            };
            let got = centre(&shoot(
                &rig.target,
                &mut pass,
                &view,
                &[draw(&mesh, Some(&other)), draw(&mesh, Some(&material))],
                bindless,
            ));
            assert!(close(got, GREEN), "the transform reads green: {got:?}");
        }
        // Same program words, different blocks, side by side: each draw must
        // read its own block, in either order (a dedup on the words
        // alone hands the second draw the first one's block).
        let mut held = flipped;
        held.uv_transforms[0] = Some([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let wide = view_of(200.0, 100.0);
        let east = Transform::from_rows([
            [1.0, 0.0, 0.0, 100.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]);
        for (west, east_material, want) in
            [(held, flipped, [RED, GREEN]), (flipped, held, [GREEN, RED])]
        {
            let frame = shoot(
                &rig.target,
                &mut pass,
                &wide,
                &[
                    draw(&mesh, Some(&west)),
                    MeshDraw {
                        transform: east,
                        ..draw(&mesh, Some(&east_material))
                    },
                ],
                bindless,
            );
            // World +x runs right to left on screen from this eye (`+y`
            // axis, `-z` up): the west quad is on the image's right.
            let got = [EXTENT[0] * 3 / 4, EXTENT[0] / 4].map(|x| pixel(&frame, x, EXTENT[1] / 2));
            assert!(
                close(got[0], want[0]) && close(got[1], want[1]),
                "each quad reads its own block: {got:?}, want {want:?}"
            );
        }
        let control = select_at(plate, StageTexCoord::Uv(1));
        let got = centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&control))],
            bindless,
        ));
        assert!(close(got, RED), "no transform reads red: {got:?}");
    }
}

/// **`-3` is the camera-space reflection through the sphere-map remap**: a quad
/// facing the camera with its normal tilted 18.4° toward view-right reflects
/// the eye to `R.x = sin(36.9°) = 0.6`, so `u = 0.8`: green. Tilted left,
/// `u = 0.2`: red. The mesh UVs are the seam either way.
///
/// Fails on: no reflect (the eye vector alone gives `u = 0.5`, the seam); a
/// dropped `2.0` or a missing normalise (`u` moves toward the seam); the
/// remap's `x` sign flipped (red and green swap). The control draws code `-1`
/// (camera position) and must not read green.
#[test]
fn the_reflection_texcoord_follows_the_view_space_normal() {
    let Some(rig) = rig("the -3 texgen") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let plate = red_green(&mut pass);
    let (s, c) = (0.316_f32, 0.949_f32);
    let right = quad_uv1(&pass, [s, -c, 0.0], [0.5, 0.5]);
    let left = quad_uv1(&pass, [-s, -c, 0.0], [0.5, 0.5]);
    let view = view_of(100.0, 100.0);
    let material = select_at(plate, StageTexCoord::CameraReflection);
    let mut at = |mesh: &GpuMesh, m: &StageMaterial| {
        centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(mesh, Some(m))],
            false,
        ))
    };
    let got = at(&right, &material);
    assert!(
        close(got, GREEN),
        "tilted right reflects to u = 0.8: {got:?}"
    );
    let got = at(&left, &material);
    assert!(close(got, RED), "tilted left reflects to u = 0.2: {got:?}");
    let control = select_at(plate, StageTexCoord::CameraPosition);
    let got = at(&right, &control);
    assert!(!close(got, GREEN), "-1 is not the reflection: {got:?}");
}

/// **TFACTOR is the draw's [`StageMaterial::tfactor`]** (the portal:
/// alpha = texel.a x TFACTOR.a): `MODULATE(TEXTURE, TFACTOR)` on both
/// channels with `(128, 64, 255, 51)` scales the texel; white leaves it.
///
/// Fails on: TFACTOR still hard-wired white; the RGBA8 unpack in the wrong byte
/// order (alpha read from `r`).
#[test]
fn tfactor_is_the_draws_colour() {
    let Some(rig) = rig("the TFACTOR rule") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let t = pass
        .upload_atlas_now(1, 1, &[200, 200, 200, 255])
        .expect("t");
    let mesh = quad(&pass, 0.0, 0.0, None);
    let view = view_of(100.0, 100.0);
    let modulate = TssChannel::new(TssOp::Modulate, TssArg::Texture, TssArg::TFactor);
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(t);
    let mut material = StageMaterial {
        program: StageProgram::new(&[stage(modulate, modulate, Some(0))]).expect("valid"),
        textures,
        tfactor: [128, 64, 255, 51],
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    };
    let mut shade = |m: &StageMaterial| {
        centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(m))],
            false,
        ))
    };
    let v = 200.0 / 255.0;
    let want = [v * 128.0 / 255.0, v * 64.0 / 255.0, v, 51.0 / 255.0];
    let got = shade(&material);
    assert!(close(got, want), "texel x TFACTOR: {got:?} want {want:?}");
    material.tfactor = StageMaterial::WHITE;
    let got = shade(&material);
    assert!(!close(got, want), "white TFACTOR must not scale: {got:?}");
}

/// **The per-stage clamp toggle**: a MODULATE2X
/// stage that overshoots 1, then a MODULATE by one half. Default (no
/// clamp) carries the overshoot, `h * 2 * h * h`; [`StageClamp::D3d9`] clamps
/// it first and reads `h`.
///
/// Fails on: the header bit not read (both settings agree), the clamp applied
/// in the default, or after the chain instead of per stage (the final write
/// clamps anyway).
#[test]
fn the_stage_clamp_saturates_each_stage_only_when_asked() {
    use super::StageClamp;
    let Some(rig) = rig("the per-stage clamp") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    assert_eq!(pass.stage_clamp(), StageClamp::from_env());
    let hi = pass
        .upload_atlas_now(1, 1, &[230, 230, 230, 230])
        .expect("hi");
    let half = pass
        .upload_atlas_now(1, 1, &[128, 128, 128, 128])
        .expect("half");
    let mesh = quad(&pass, 0.0, 0.0, None);
    let view = view_of(100.0, 100.0);
    let load = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let double = TssChannel::new(TssOp::Modulate2x, TssArg::Texture, TssArg::Current);
    let scale = TssChannel::new(TssOp::Modulate, TssArg::Texture, TssArg::Current);
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(hi);
    textures[1] = Some(hi);
    textures[2] = Some(half);
    let material = StageMaterial {
        program: StageProgram::new(&[
            stage(load, load, Some(0)),
            stage(double, double, Some(1)),
            stage(scale, scale, Some(2)),
        ])
        .expect("valid"),
        textures,
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    };
    let (h, k) = (230.0 / 255.0, 128.0 / 255.0);
    let unclamped = [2.0 * h * h * k; 4];
    let clamped = [k; 4];
    for (clamp, want, other) in [
        (StageClamp::Gles, unclamped, clamped),
        (StageClamp::D3d9, clamped, unclamped),
    ] {
        pass.set_stage_clamp(clamp);
        let got = centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&material))],
            false,
        ));
        assert!(close(got, want), "{clamp:?}: got {got:?}, want {want:?}");
        assert!(
            !close(got, other),
            "{clamp:?}: {got:?} reads the other setting"
        );
    }
}

/// **A plate stage (the prop's baked lightmap, blit slot 3) follows the
/// shadow mode**: BAKED draws
/// it (`T0 * T1`), OFF and DYNAMIC drop it (`T0`), the far field included.
/// The same program unmarked draws `T0 * T1` in every mode.
///
/// Fails on: the mask not packed (every mode `T0 * T1`), the weight inverted
/// (DYNAMIC-covered keeps the plate), a plate texel weighted to black instead
/// of white. A MODULATE plate cannot tell a white texel from a skipped stage;
/// `a_plate_stage_whitens_its_texel_and_keeps_its_op` does.
#[test]
fn a_plate_stage_follows_the_shadow_mode() {
    use crate::shadow::{ShadowMap, settings::ShadowMode, settings::ShadowSettings};
    use crate::terrain::pass::CameraRelative;

    let Some(rig) = rig("the plate stage") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let t0 = pass.upload_atlas_now(1, 1, &T0).expect("t0");
    let t1 = pass.upload_atlas_now(1, 1, &T1).expect("t1");
    let mesh = quad(&pass, 0.0, 0.0, None);
    let view = view_of(100.0, 100.0);
    let plain = two_stage(TssOp::Modulate, t0, t1);
    let plated = StageMaterial {
        program: plain.program.with_plate_stages(0b10),
        ..plain
    };
    let (a, b) = (n(T0), n(T1));
    let lit = [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]];
    // A camera the sun map can fit: 600 units in front of the quad.
    let eye = [50.0, -600.0, -50.0];
    let relative = camera::camera(
        [0.0; 3],
        [0.0, 600.0, 0.0],
        GAME_UP,
        std::f32::consts::FRAC_PI_4,
        1.0,
        10.0,
        10_000.0,
    )
    .expect("camera");
    let mut vp = [[0.0_f32; 4]; 4];
    for (column, chunk) in vp
        .iter_mut()
        .zip(relative.to_col_major_array().as_chunks::<4>().0.iter())
    {
        column.copy_from_slice(chunk);
    }
    let fit = CameraRelative::new(vp, eye);
    let settings = ShadowSettings {
        size: 256,
        ..ShadowSettings::SHIPPED
    };
    let cases: [(ShadowMode, bool, [f32; 4]); 4] = [
        (ShadowMode::Baked, false, lit),
        (ShadowMode::Off, false, a),
        // As shipped: the far field drops the plate too.
        (ShadowMode::Dynamic, false, a),
        (ShadowMode::Dynamic, true, a),
    ];
    for (mode, record, want) in cases {
        let mut map = ShadowMap::new(&rig.device, mode, settings).expect("map");
        let mut builder = rig.target.begin_command_buffer().expect("builder");
        if record {
            map.update(&fit, [0.6, 0.0, 0.8]).expect("fit");
            let stats = map.record(&mut builder, None, &[]).expect("record");
            assert_eq!(stats.casters, 0);
        }
        pass.set_shadow(map.receiver()).expect("bind");
        rig.target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
        pass.record(
            &mut builder,
            rig.target.extent(),
            &view,
            &[draw(&mesh, Some(&plated))],
        )
        .expect("record");
        let got = centre(&rig.target.finish(builder).expect("finish"));
        assert!(
            close(got, want),
            "{mode:?} (map recorded {record}): got {got:?}, want {want:?}"
        );
        let got = centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&plain))],
            false,
        ));
        assert!(
            close(got, lit),
            "{mode:?}: an unmarked program changed: {got:?}"
        );
    }
}

/// **A plate stage whitens its texel and still runs its op**: the bake is `mix(1, texel, w)`, `w` 1 in
/// BAKED and 0 in OFF and DYNAMIC. Stage 0 loads TFACTOR (0.4) as CURRENT,
/// stage 1 is the plate:
/// - `MODULATE2X(plate, CURRENT)`, the mod2x latch's lightmap pass (Kamadan
///   208649): BAKED `2 * T1 * tf`, OFF and DYNAMIC `2 * tf` -- the x2 kept;
/// - `SELECTARG1(plate)`, the three-pass wall's lightmap pass (210381, whose
///   stage-0 CURRENT is DIFFUSE): BAKED `T1`, OFF and DYNAMIC white -- not
///   CURRENT, which re-applied the light.
///
/// Fails on: the stage skipped instead (`cur = mix(cur, next, w)`, the earlier
/// rule): `tf` for both programs in OFF and DYNAMIC, which the test rejects;
/// the weight not applied (BAKED's value in every mode).
#[test]
fn a_plate_stage_whitens_its_texel_and_keeps_its_op() {
    use crate::shadow::{ShadowMap, settings::ShadowMode, settings::ShadowSettings};

    let Some(rig) = rig("the plate stage's op") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let t1 = pass.upload_atlas_now(1, 1, &T1).expect("t1");
    let mesh = quad(&pass, 0.0, 0.0, None);
    let view = view_of(100.0, 100.0);
    let load_tf = TssChannel::new(TssOp::SelectArg1, TssArg::TFactor, TssArg::Current);
    let tf = [102_u8; 4];
    let material = |plate: TssChannel| {
        let mut textures = [None; MAX_TSS_STAGES];
        textures[0] = Some(t1);
        StageMaterial {
            program: StageProgram::new(&[
                stage(load_tf, load_tf, None),
                stage(plate, plate, Some(0)),
            ])
            .expect("valid")
            .with_plate_stages(0b10),
            textures,
            tfactor: tf,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        }
    };
    let doubled = material(TssChannel::new(
        TssOp::Modulate2x,
        TssArg::Texture,
        TssArg::Current,
    ));
    let selected = material(TssChannel::new(
        TssOp::SelectArg1,
        TssArg::Texture,
        TssArg::Current,
    ));
    let (b, t) = (n(T1), n(tf));
    let skipped = t;
    let cases: [(&str, &StageMaterial, ShadowMode, [f32; 4]); 6] = [
        (
            "MODULATE2X",
            &doubled,
            ShadowMode::Baked,
            [0, 1, 2, 3].map(|k| 2.0 * b[k] * t[k]),
        ),
        ("MODULATE2X", &doubled, ShadowMode::Off, t.map(|v| 2.0 * v)),
        (
            "MODULATE2X",
            &doubled,
            ShadowMode::Dynamic,
            t.map(|v| 2.0 * v),
        ),
        ("SELECTARG1", &selected, ShadowMode::Baked, b),
        ("SELECTARG1", &selected, ShadowMode::Off, [1.0; 4]),
        ("SELECTARG1", &selected, ShadowMode::Dynamic, [1.0; 4]),
    ];
    let settings = ShadowSettings {
        size: 256,
        ..ShadowSettings::SHIPPED
    };
    for (name, program, mode, want) in cases {
        let map = ShadowMap::new(&rig.device, mode, settings).expect("map");
        pass.set_shadow(map.receiver()).expect("bind");
        let got = centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(program))],
            false,
        ));
        assert!(
            close(got, want),
            "{name} {mode:?}: got {got:?}, want {want:?}"
        );
        if mode != ShadowMode::Baked {
            assert!(
                !close(got, skipped),
                "{name} {mode:?}: {got:?} is CURRENT passed through (a skipped stage)"
            );
        }
    }
}

/// **A clamped stage samples through a clamping sampler**
/// (game texFlags `0x80` / `0x100`, the client's stage translation
/// writes `D3DTADDRESS_CLAMP`): UV set 1 is a constant
/// `(1.25, 0.5)` on the red/green plate. Wrapping reads `0.25`, red; U
/// clamped reads the right edge, green; V alone clamped leaves U wrapping.
/// Two quads in one frame, one clamped and one not, each read their own
/// sampler (the classic set key and the bindless record both carry it).
///
/// Fails on: the address bits not packed, the shader ignoring them, the
/// bindless set holding one sampler, the classic set keyed on textures alone
/// (the second quad reuses the first's), U and V swapped.
#[test]
fn a_clamped_stage_samples_through_a_clamping_sampler() {
    use super::StageAxes;
    let Some(rig) = rig("the stage address modes") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let plate = red_green(&mut pass);
    let mesh = quad_uv1(&pass, [0.0, -1.0, 0.0], [1.25, 0.5]);
    let view = view_of(100.0, 100.0);
    let wrap = select_at(plate, StageTexCoord::Uv(1));
    let clamped = |axes: StageAxes| StageMaterial {
        program: wrap.program.with_clamped_axes(axes),
        ..wrap
    };
    let u = clamped(StageAxes { u: 1, v: 0 });
    let v = clamped(StageAxes { u: 0, v: 1 });
    for bindless in [false, true] {
        for (material, want, what) in [
            (wrap, RED, "wraps"),
            (u, GREEN, "U clamps"),
            (v, RED, "V only"),
        ] {
            let got = centre(&shoot(
                &rig.target,
                &mut pass,
                &view,
                &[draw(&mesh, Some(&material))],
                bindless,
            ));
            assert!(close(got, want), "bindless {bindless}: {what}: {got:?}");
        }
        let wide = view_of(200.0, 100.0);
        let east = Transform::from_rows([
            [1.0, 0.0, 0.0, 100.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]);
        for (west, east_material, want) in [(wrap, u, [RED, GREEN]), (u, wrap, [GREEN, RED])] {
            let frame = shoot(
                &rig.target,
                &mut pass,
                &wide,
                &[
                    draw(&mesh, Some(&west)),
                    MeshDraw {
                        transform: east,
                        ..draw(&mesh, Some(&east_material))
                    },
                ],
                bindless,
            );
            // The west quad is on the image's right (`a_stage_uv_transform_moves_its_texcoord`).
            let got = [EXTENT[0] * 3 / 4, EXTENT[0] / 4].map(|x| pixel(&frame, x, EXTENT[1] / 2));
            assert!(
                close(got[0], want[0]) && close(got[1], want[1]),
                "bindless {bindless}: each quad its own sampler: {got:?}, want {want:?}"
            );
        }
    }
}

/// **A draw with no directional light takes the ambient and the omnis alone**
/// (the client's material flag `0x1000`, under which
/// its draw batch skips every directional slot): a lit quad
/// marked [`GpuMesh::set_no_directional`] draws exactly what it draws
/// unmarked under a rig whose sun and fill are zero, on the classic path and
/// on the bindless one, and unmarked under the full rig it is brighter.
///
/// Fails on: the flag not reaching the shader, the ambient dropped with the
/// sun, or one path ignoring the bit.
#[test]
fn a_draw_with_no_directional_light_takes_the_ambient_alone() {
    let Some(rig) = rig("the no-directional flag") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let t = pass
        .upload_atlas_now(1, 1, &[160, 120, 80, 255])
        .expect("t");
    let mut mesh = quad(&pass, 0.0, 0.0, Some([0.0, -1.0, 0.0]));
    let view = view_of(100.0, 100.0);
    let colour = TssChannel::new(TssOp::Modulate, TssArg::Texture, TssArg::Diffuse);
    let alpha = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(t);
    let material = StageMaterial {
        program: StageProgram::new(&[stage(colour, alpha, Some(0))]).expect("valid"),
        textures,
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    };
    let unlit_rig = || {
        let mut dark = crate::light::rig_uniform();
        dark.key_dir_intensity[3] = 0.0;
        dark.fill_dir_intensity[3] = 0.0;
        dark
    };
    let paths: &[bool] = &[false, true];
    for &bindless in paths {
        let shot = |pass: &mut MeshPass, mesh: &GpuMesh| {
            centre(&shoot(
                &rig.target,
                pass,
                &view,
                &[draw(mesh, Some(&material))],
                bindless,
            ))
        };
        mesh.set_no_directional(false);
        pass.set_rig(crate::light::rig_uniform()).expect("rig");
        let lit = shot(&mut pass, &mesh);
        pass.set_rig(unlit_rig()).expect("rig");
        let ambient = shot(&mut pass, &mesh);
        mesh.set_no_directional(true);
        pass.set_rig(crate::light::rig_uniform()).expect("rig");
        let flagged = shot(&mut pass, &mesh);
        assert_eq!(
            flagged, ambient,
            "bindless {bindless}: the flag leaves the ambient alone"
        );
        assert!(
            lit[..3].iter().zip(&ambient[..3]).all(|(l, a)| l > a),
            "bindless {bindless}: the sun brightens the unflagged quad: {lit:?} vs {ambient:?}"
        );
    }
}

/// **A plant the terrain bake shades loses its sun in BAKED mode only**: with
/// moving shadows the ground beside it drops the bake, so the plant is lit as
/// an unmarked one.
///
/// Fails when the shader's mode check is dropped (dark in every mode).
#[test]
fn a_baked_shade_takes_the_sun_away_in_baked_mode_only() {
    use crate::shadow::{ShadowMap, settings::ShadowMode, settings::ShadowSettings};
    let Some(rig) = rig("the baked shade") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let t = pass
        .upload_atlas_now(1, 1, &[160, 120, 80, 255])
        .expect("t");
    let mut mesh = quad(&pass, 0.0, 0.0, Some([0.0, -1.0, 0.0]));
    let view = view_of(100.0, 100.0);
    let colour = TssChannel::new(TssOp::Modulate, TssArg::Texture, TssArg::Diffuse);
    let alpha = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(t);
    let material = StageMaterial {
        program: StageProgram::new(&[stage(colour, alpha, Some(0))]).expect("valid"),
        textures,
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    };
    pass.set_rig(crate::light::rig_uniform()).expect("rig");
    let mut shot = |mode, shade: bool, none: bool| {
        let settings = ShadowSettings {
            size: 256,
            ..ShadowSettings::SHIPPED
        };
        let map = ShadowMap::new(&rig.device, mode, settings).expect("map");
        pass.set_shadow(map.receiver()).expect("bind");
        mesh.set_baked_shade(shade);
        mesh.set_no_directional(none);
        centre(&shoot(
            &rig.target,
            &mut pass,
            &view,
            &[draw(&mesh, Some(&material))],
            true,
        ))
    };
    let (baked, dynamic) = (ShadowMode::Baked, ShadowMode::Dynamic);
    let (lit, dark) = (shot(baked, false, false), shot(baked, false, true));
    assert_ne!(lit, dark, "the sun counts");
    assert_eq!(shot(baked, true, false), dark, "BAKED");
    let plain = shot(dynamic, false, false);
    assert_eq!(shot(dynamic, true, false), plain, "DYNAMIC");
    assert_ne!(plain, dark, "the sun counts there too");
}

/// The hover's grey and the damage flash's red, as they lie over a part.
const HOVER: [u8; 4] = [200, 200, 200, 255];
const FLASH: [u8; 4] = [120, 40, 0, 255];

/// A material that draws the texel `atlas` as it is, whatever the light (a mesh
/// without a normal takes no fog, so these quads have one).
fn bare(atlas: AtlasId) -> StageMaterial {
    let load = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(atlas);
    StageMaterial {
        program: StageProgram::new(&[stage(load, load, Some(0))]).expect("valid"),
        textures,
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    }
}

/// **The hover and the damage flash go with a blended part into the froxel
/// fog**: over it they multiply by twice, and add, their colour taken toward
/// the grey and the black that change nothing, so where the fog is full they
/// leave the picture as it is, and without fog they are whole.
///
/// Fails when the hover is fogged toward the fog's light.
#[test]
fn the_hover_and_the_flash_fade_with_the_part_into_the_froxel_fog() {
    use crate::fog::volume::{AirVolume, air_volume_at};
    let Some(rig) = rig("the hover in the froxel fog") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let texel = [160, 120, 80, 255];
    let [body, hover, flash] =
        [texel, HOVER, FLASH].map(|t| bare(pass.upload_atlas_now(1, 1, &t).expect("an atlas")));
    let mesh = quad(&pass, 0.0, 0.0, Some([0.0, -1.0, 0.0]));
    let view = view_of(100.0, 100.0);
    let blend = |src, dst| Some(Blend { src, dst });
    let after = |stages, blend| MeshDraw {
        blend,
        band: DrawBand::new(5).expect("a band after the fog"),
        ..draw(&mesh, Some(stages))
    };
    let part = after(
        &body,
        blend(BlendFactor::SrcAlpha, BlendFactor::InvSrcAlpha),
    );
    let hover = after(
        &hover,
        blend(BlendFactor::DestColour, BlendFactor::SrcColour),
    );
    let flash = after(&flash, blend(BlendFactor::One, BlendFactor::One));
    for clear in [0.0_f32, 0.5, 1.0] {
        let light = [0.3, 0.4, 0.5].map(|c: f32| c * (1.0 - clear));
        let air = [light[0], light[1], light[2], clear];
        let volume = AirVolume::even(&rig.device, air, air_volume_at(EXTENT)).expect("a volume");
        pass.set_air_fog(None, Some(volume)).expect("the fog");
        let mut shot =
            |draws: &[MeshDraw<'_>]| n(centre(&shoot(&rig.target, &mut pass, &view, draws, true)));
        let alone = shot(&[part]);
        let (hovered, flashed) = (shot(&[part, hover]), shot(&[part, flash]));
        for c in 0..3 {
            let near = |got: f32, want: f32, what: &str| {
                let off = (got - want.min(1.0)).abs() * 255.0;
                assert!(off <= 2.0, "{what} at {clear}, channel {c}: {off} steps");
            };
            let toward = |of: [u8; 4], none: f32| n(of)[c] * clear + none * (1.0 - clear);
            near(alone[c], n(texel)[c] * clear + light[c], "the part");
            let factor = 2.0 * toward(HOVER, 127.0 / 255.0);
            near(hovered[c], alone[c] * factor, "the hover");
            near(flashed[c], alone[c] + toward(FLASH, 0.0), "the flash");
        }
    }
}

/// **A mirrored draw does not read the main camera's froxel fog**: a part of a
/// band after the fog's apply, with no blend, reflects the same bytes with the
/// volume and without it, and the main view still reads it after.
///
/// Fails when the reflection is recorded with the volume's place.
#[test]
fn a_mirrored_draw_keeps_out_of_the_main_cameras_froxel_fog() {
    use crate::fog::volume::{AirVolume, air_volume_at};
    let Some(rig) = rig("a mirrored draw in the froxel fog") else {
        return;
    };
    let mut pass = MeshPass::new(&rig.device, rig.target.subpass()).expect("pass");
    let atlas = pass
        .upload_atlas_now(1, 1, &[160, 120, 80, 255])
        .expect("an atlas");
    let stages = bare(atlas);
    let mesh = quad(&pass, 0.0, 0.0, Some([0.0, -1.0, 0.0]));
    let view = view_of(100.0, 100.0);
    let draws = [MeshDraw {
        band: DrawBand::new(5).expect("a band after the fog"),
        ..draw(&mesh, Some(&stages))
    }];
    let mut spare = None;
    let mut shots = |volume| {
        pass.set_air_fog(None, volume).expect("the fog");
        let mut builder = rig.target.begin_command_buffer().expect("builder");
        rig.target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
        pass.record_reflection(
            &mut builder,
            (EXTENT, &view),
            (&draws, &[atlas]),
            (&mut [], &mut spare, None),
        )
        .expect("the reflection");
        let mirrored = rig.target.finish(builder).expect("finish");
        let main = shoot(&rig.target, &mut pass, &view, &draws, true);
        (centre(&mirrored), centre(&main))
    };
    let (mirrored, main) = shots(None);
    let volume = AirVolume::even(&rig.device, [0.4, 0.0, 0.0, 0.2], air_volume_at(EXTENT));
    let (in_fog, main_in_fog) = shots(Some(volume.expect("a volume")));
    assert_eq!(mirrored, main, "the same quad");
    assert_eq!(in_fog, mirrored, "the mirrored draw");
    assert_ne!(main_in_fog, main, "the main view's draw is in the fog");
}
