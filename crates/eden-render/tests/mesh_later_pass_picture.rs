//! A multi-pass material's later passes on a real device, through
//! [`Scene::set_later_passes`] on **both** forms of the bindless record: the
//! packed indirect one and the direct-record reference in caller order.
//!
//! # The instrument
//!
//! One unlit quad facing the eye. Pass 0 is the legacy draw of a 1×1 green
//! texel at alpha 128; its later pass is a `SELECTARG1(TEXTURE)` program over
//! a 1×1 red texel at alpha 128, blended `SrcAlpha / InvSrcAlpha`. Where both
//! passes land the centre pixel is red over green at 50 %.
//!
//! (c) draws two such parts whose pass-0 pipelines differ, so the bindless
//! packer must not draw the second part's later pass before its own pass 0.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::integer_division
)]

use eden_render::{
    AlphaTest, Blend, BlendFactor, DepthAttachment, DepthFunc, DepthRule, DrawBand, LaterPass,
    MAX_TSS_STAGES, OffscreenTarget, PartAppearance, PartGeometry, RenderDevice, Scene,
    SceneCamera, ScenePose, StageDesc, StageMaterial, StageProgram, StageTexCoord, Subject,
    Transform, TssArg, TssChannel, TssOp,
};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [64, 64];
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// Position then texcoord 0; no normal, so the part draws unlit.
const STRIDE: u16 = 20;
/// Both texels' alpha: half coverage.
const HALF: u8 = 128;

const OVER: Blend = Blend {
    src: BlendFactor::SrcAlpha,
    dst: BlendFactor::InvSrcAlpha,
};

fn desc() -> eden_assets::model::MeshDesc {
    eden_assets::model::MeshDesc {
        texcoord0_offset: std::num::NonZeroU16::new(12),
        ..eden_assets::model::MeshDesc::bare(
            4,
            std::num::NonZeroU16::new(STRIDE).expect("20 is not zero"),
            6,
        )
    }
}

/// A 100 × 100 quad in the x / z plane at y = 0, facing an eye on `-y`.
fn quad() -> (Vec<u8>, Vec<u8>, [f32; 3], [f32; 3]) {
    quad_at(-50.0, 50.0, 50.0)
}

/// A quad over `x0..x1`, `-half_z..half_z` in the x / z plane at y = 0.
fn quad_at(x0: f32, x1: f32, half_z: f32) -> (Vec<u8>, Vec<u8>, [f32; 3], [f32; 3]) {
    let mut vertices = Vec::new();
    for (x, z, u, v) in [
        (x0, half_z, 0.0_f32, 1.0_f32),
        (x1, half_z, 1.0, 1.0),
        (x0, -half_z, 0.0, 0.0),
        (x1, -half_z, 1.0, 0.0),
    ] {
        for value in [x, 0.0, z, u, v] {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 2, 1, 3] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    (vertices, indices, [x0, 0.0, -half_z], [x1, 0.0, half_z])
}

/// A scene with depth on `target`, looking along `+y`, recording `direct`
/// (the reference, `Scene::set_direct_record`) or indirect.
#[allow(clippy::unnecessary_wraps, reason = "the callers chain it with ?")]
fn scene_on(device: &RenderDevice, target: &OffscreenTarget, direct: bool) -> Option<Scene> {
    let depth = DepthAttachment::new(device).expect("a depth format");
    let mut scene = Scene::new(
        device,
        target.subpass(),
        depth,
        SceneCamera {
            up: [0.0, 0.0, -1.0],
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: std::f32::consts::FRAC_PI_6,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a scene");
    scene.set_direct_record(direct);
    Some(scene)
}

/// The later pass every test draws: `SELECTARG1(TEXTURE)` over `texel`,
/// blended over pass 0 and compared with `func`.
fn red_pass(texel: eden_render::AtlasId, func: DepthFunc) -> LaterPass {
    let colour = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let program = StageProgram::new(&[StageDesc {
        colour,
        alpha: colour,
        texture: Some(0),
        tex_coord: StageTexCoord::Uv(0),
    }])
    .expect("a one-stage program");
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(texel);
    LaterPass {
        stages: StageMaterial {
            program,
            textures,
            tfactor: StageMaterial::WHITE,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        },
        blend: Some(OVER),
        alpha_test: None,
        depth_func: func,
        biased: false,
    }
}

/// Two side-by-side two-pass parts: A's pass 0 opaque, B's pass 0 an
/// identity `ONE / ZERO` blend (it draws as opaque, but its pipeline key
/// differs from A's), both with the same `EQUAL` red later pass. Returns the
/// middle row, recorded `direct` or indirect.
fn two_parts_row(device: &RenderDevice, direct: bool) -> Option<Vec<[u8; 3]>> {
    const IDENTITY: Blend = Blend {
        src: BlendFactor::One,
        dst: BlendFactor::Zero,
    };
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target with depth");
    let mut scene = scene_on(device, &target, direct)?;
    let green = scene
        .upload_atlas(1, 1, &[0, 255, 0, 255])
        .expect("the green texel uploads");
    let red = scene
        .upload_atlas(1, 1, &[255, 0, 0, HALF])
        .expect("the red texel uploads");
    for (x0, x1, blend) in [(-130.0, -10.0, None), (10.0, 130.0, Some(IDENTITY))] {
        let (vertices, indices, min, max) = quad_at(x0, x1, 120.0);
        let id = scene
            .load(
                Subject::Props,
                PartGeometry {
                    desc: desc(),
                    vertices: &vertices,
                    indices: &indices,
                    min,
                    max,
                },
                Transform::IDENTITY,
                PartAppearance {
                    base_colour: [1.0, 1.0, 1.0],
                    atlas: Some(green),
                    blend,
                    alpha_test: None,
                },
            )
            .expect("the quad uploads");
        assert!(scene.set_draw_state(id, DepthRule::OPAQUE, DrawBand::OPAQUE));
        assert!(scene.set_later_passes(id, vec![red_pass(red, DepthFunc::Equal)]));
    }
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -1000.0, 0.0],
        target: [0.0, 0.0, 0.0],
    }));
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, BLACK).expect("begin the pass");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    let pixels = target.finish(builder).expect("read back");
    let row = (EXTENT[1] / 2) * EXTENT[0];
    Some(
        (0..EXTENT[0])
            .map(|x| {
                let at = (row + x) as usize * 4;
                [pixels[at], pixels[at + 1], pixels[at + 2]]
            })
            .collect(),
    )
}

/// Draws the quad, recorded `direct` or indirect, with pass 0 cut by
/// `pass0_test` and one later pass compared with `func`, the part faded to
/// `opacity`; returns the centre pixel.
fn centre_pixel(
    device: &RenderDevice,
    direct: bool,
    pass0_test: Option<AlphaTest>,
    func: DepthFunc,
    opacity: f32,
) -> Option<[u8; 3]> {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target with depth");
    let mut scene = scene_on(device, &target, direct)?;
    let green = scene
        .upload_atlas(1, 1, &[0, 255, 0, HALF])
        .expect("the green texel uploads");
    let red = scene
        .upload_atlas(1, 1, &[255, 0, 0, HALF])
        .expect("the red texel uploads");
    let (vertices, indices, min, max) = quad();
    let id = scene
        .load(
            Subject::Props,
            PartGeometry {
                desc: desc(),
                vertices: &vertices,
                indices: &indices,
                min,
                max,
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: [1.0, 1.0, 1.0],
                atlas: Some(green),
                blend: None,
                alpha_test: pass0_test,
            },
        )
        .expect("the quad uploads");
    assert!(scene.set_draw_state(id, DepthRule::OPAQUE, DrawBand::OPAQUE));
    assert!(scene.set_later_passes(id, vec![red_pass(red, func)]));
    assert!(scene.set_opacity(id, opacity));
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -1000.0, 0.0],
        target: [0.0, 0.0, 0.0],
    }));
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, BLACK).expect("begin the pass");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    let pixels = target.finish(builder).expect("read back");
    let at = ((EXTENT[1] / 2) * EXTENT[0] + EXTENT[0] / 2) as usize * 4;
    Some([pixels[at], pixels[at + 1], pixels[at + 2]])
}

/// Runs both paths, checks they agree, and returns the pixel.
fn on_both_paths(device: &RenderDevice, test: Option<AlphaTest>, func: DepthFunc) -> [u8; 3] {
    faded_on_both_paths(device, test, func, 1.0)
}

/// [`on_both_paths`] with the part faded to `opacity`.
fn faded_on_both_paths(
    device: &RenderDevice,
    test: Option<AlphaTest>,
    func: DepthFunc,
    opacity: f32,
) -> [u8; 3] {
    let direct = centre_pixel(device, true, test, func, opacity).expect("the direct reference");
    let indirect = centre_pixel(device, false, test, func, opacity).expect("the indirect record");
    assert_eq!(
        direct, indirect,
        "the indirect record and the direct reference disagree"
    );
    indirect
}

/// A later pass draws over pass 0 with its own program and blend, at `EQUAL`,
/// on the pixels pass 0 wrote: red at 50 % over the opaque green.
///
/// Fails, as pure green, when `Scene::record` emits pass 0 only.
#[test]
fn a_later_pass_blends_its_own_program_over_pass_zero() {
    let Some(device) = device_or_skip("later pass blend") else {
        return;
    };
    let pixel = on_both_paths(&device, None, DepthFunc::Equal);
    println!("(a) {pixel:?}");
    assert!(
        pixel[0] > 100 && pixel[1] > 100 && pixel[2] < 20,
        "red over green at 50 % must keep both: {pixel:?}"
    );
}

/// **A part that starts to fade keeps its later pass's own alpha**: just under
/// full opacity it looks as at full, and at half opacity the later pass covers
/// half of what it did (a quarter red, over green at half).
///
/// Fails, as pure red, when the later pass takes pass 0's negative opacity,
/// which puts the fade in place of the texture's alpha: a rock with lava in its
/// cracks turned lava all over as it began to fade.
#[test]
fn a_fading_parts_later_pass_keeps_its_own_alpha() {
    let Some(device) = device_or_skip("fading later pass") else {
        return;
    };
    let whole = on_both_paths(&device, None, DepthFunc::Equal);
    let fading = faded_on_both_paths(&device, None, DepthFunc::Equal, 0.998);
    let half = faded_on_both_paths(&device, None, DepthFunc::Equal, 0.5);
    println!("whole {whole:?} fading {fading:?} half {half:?}");
    assert!(
        whole.iter().zip(fading).all(|(a, b)| a.abs_diff(b) <= 2),
        "no jump as the fade starts: {whole:?} then {fading:?}"
    );
    assert!(
        half[0].abs_diff(64) <= 2 && half[1].abs_diff(95) <= 2,
        "each pass fades by its own alpha: {half:?}"
    );
}

/// **(b) `EQUAL` keeps a later pass on pass 0's own pixels**: where pass 0's
/// alpha test discarded (alpha 0.5 under `GEQUAL 0.75`, nothing written), the
/// later pass finds the cleared depth and draws nothing, while `LESSEQUAL`
/// (material flag `0x40`) draws it.
///
/// With the later pass's depth func dropped (pass 0's `LESSEQUAL` kept), the
/// `EQUAL` case draws red over black.
#[test]
fn an_equal_later_pass_draws_only_where_pass_zero_did() {
    let Some(device) = device_or_skip("equal later pass") else {
        return;
    };
    let cut = Some(AlphaTest {
        greater_equal: true,
        reference: 0.75,
    });
    let equal = on_both_paths(&device, cut, DepthFunc::Equal);
    let less_equal = on_both_paths(&device, cut, DepthFunc::LessOrEqual);
    println!("(b) EQUAL {equal:?} LESSEQUAL {less_equal:?}");
    assert_eq!(equal, [0, 0, 0], "no pass-0 depth there: EQUAL fails");
    assert!(
        less_equal[0] > 100 && less_equal[1] < 20,
        "LESSEQUAL draws the red pass over the clear: {less_equal:?}"
    );
}

/// **(d) `Scene::restage` replaces the later passes** (the UV
/// re-stage and the load both hand later passes over through it): a quad
/// loaded with a red later pass, re-staged with a blue one, reads blue over
/// green. With `restage` dropping `later`, red stays.
#[test]
fn a_restage_replaces_the_later_passes() {
    let Some(device) = device_or_skip("restaged later passes") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let mut scene = scene_on(&device, &target, false).expect("a scene");
    let green = scene
        .upload_atlas(1, 1, &[0, 255, 0, HALF])
        .expect("the green texel uploads");
    let red = scene
        .upload_atlas(1, 1, &[255, 0, 0, HALF])
        .expect("the red texel uploads");
    let blue = scene
        .upload_atlas(1, 1, &[0, 0, 255, HALF])
        .expect("the blue texel uploads");
    let (vertices, indices, min, max) = quad();
    let id = scene
        .load(
            Subject::Props,
            PartGeometry {
                desc: desc(),
                vertices: &vertices,
                indices: &indices,
                min,
                max,
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: [1.0, 1.0, 1.0],
                atlas: Some(green),
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the quad uploads");
    assert!(scene.set_draw_state(id, DepthRule::OPAQUE, DrawBand::OPAQUE));
    assert!(scene.restage(id, None, vec![red_pass(red, DepthFunc::Equal)]));
    assert!(scene.restage(id, None, vec![red_pass(blue, DepthFunc::Equal)]));
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -1000.0, 0.0],
        target: [0.0, 0.0, 0.0],
    }));
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, BLACK).expect("begin the pass");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    let pixels = target.finish(builder).expect("read back");
    let at = ((EXTENT[1] / 2) * EXTENT[0] + EXTENT[0] / 2) as usize * 4;
    let pixel = [pixels[at], pixels[at + 1], pixels[at + 2]];
    println!("(d) {pixel:?}");
    assert!(
        pixel[0] < 20 && pixel[1] > 100 && pixel[2] > 100,
        "blue over green, the red pass replaced: {pixel:?}"
    );
}

/// **(c) Each part's later pass follows its OWN pass 0 on both paths**: A's
/// and B's pass-0 pipelines differ, so a packer that grouped by pipeline alone
/// would draw B's later pass before B's pass 0, where its `EQUAL` test finds
/// no depth (B pure green). Both quads must read red over green, and the paths
/// agree.
///
/// With the pass dropped from `bindless::pack`'s opaque key, B reads `[0, 255,
/// 0]` on the bindless path.
#[test]
fn each_later_pass_follows_its_own_pass_zero() {
    /// Middle-row columns inside quad A and quad B.
    const A: usize = 24;
    const B: usize = 40;
    let Some(device) = device_or_skip("later pass order") else {
        return;
    };
    let rows = vec![
        two_parts_row(&device, true).expect("the direct reference"),
        two_parts_row(&device, false).expect("the indirect record"),
    ];
    for row in &rows {
        println!("(c) A {:?} B {:?}", row[A], row[B]);
        for pixel in [row[A], row[B]] {
            assert!(
                pixel[0] > 100 && pixel[1] > 100 && pixel[2] < 20,
                "red over green at 50 % on both quads: {pixel:?}"
            );
        }
    }
    if let [direct, indirect] = rows.as_slice() {
        assert_eq!(direct, indirect, "the middle row differs between paths");
    }
}
