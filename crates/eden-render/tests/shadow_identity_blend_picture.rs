//! The sun shadow on props: a prop 200 above a prop floor casts through
//! [`Scene::shadow_casters`] onto it, and the floor receives it in `mesh.frag` /
//! `mesh_bindless.frag` through set 1. A cut-out whose blend is `ONE / ZERO`
//! casts too (`Blend::is_identity`): that blend is not blending, the part is
//! opaque where it survives its alpha test. Needs a GPU device.
//!
//! Up is `-Z` and the sun travels `(0.6, 0, 0.8)`, so the shadow is thrown 150
//! east. Map light: ambient 0.2, sun 1.0 at N.L 0.8, so the lit floor is white
//! and the shadowed floor keeps the ambient alone.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use eden_render::light::CLEAR_COLOUR;
use eden_render::map_light::MapLighting;
use eden_render::shadow::{
    ShadowMap, caster::ShadowStats, settings::ShadowMode, settings::ShadowSettings,
};
use eden_render::{
    Blend, BlendFactor, DepthAttachment, OffscreenTarget, PartAppearance, PartGeometry,
    RenderDevice, Scene, SceneCamera, ScenePose, Subject, Transform,
};

use crate::common;
use crate::shared::prop_shadow::{
    EXTENT, EYE, FOV, OPEN, SHADOWED, SUN, UP, env, pixel_of, square, view,
};
use crate::shared::quad_desc;
use common::device_or_skip;

fn luma(pixels: &[u8], at: usize) -> f32 {
    (f32::from(pixels[at]) + f32::from(pixels[at + 1]) + f32::from(pixels[at + 2])) / 3.0
}

/// One frame of the two props with the map in `mode`, the upper one drawn with
/// `caster_blend`, on the bindless path, indirect or its direct-record reference
/// (`Scene::set_direct_record`).
fn frame(
    device: &RenderDevice,
    mode: ShadowMode,
    caster_blend: Option<Blend>,
    direct: bool,
) -> (Vec<u8>, ShadowStats) {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let framing = SceneCamera {
        up: UP,
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: FOV,
    };
    let rig = MapLighting::from_env(&env(), Vec::new()).rig();
    let depth = DepthAttachment::new(device).expect("depth");
    let mut scene = Scene::new(device, target.subpass(), depth, framing, rig).expect("a scene");
    scene.set_direct_record(direct);
    for (half, z) in [(800.0, 0.0), (200.0, -200.0)] {
        let (vertices, indices) = square(half, z);
        scene
            .load(
                Subject::Props,
                PartGeometry {
                    desc: quad_desc(),
                    vertices: &vertices,
                    indices: &indices,
                    min: [-half, -half, z],
                    max: [half, half, z],
                },
                Transform::IDENTITY,
                PartAppearance {
                    base_colour: [1.0, 1.0, 1.0],
                    atlas: None,
                    // The floor (z 0) unblended; the caster with the case's blend.
                    blend: if z < 0.0 { caster_blend } else { None },
                    alpha_test: None,
                },
            )
            .expect("a part");
    }
    scene.set_pose(Some(ScenePose {
        eye: EYE,
        target: SHADOWED,
    }));
    let mut shadow = ShadowMap::new(
        device,
        mode,
        ShadowSettings {
            size: 1024,
            ..ShadowSettings::SHIPPED
        },
    )
    .expect("a shadow map");
    scene.set_shadow(&shadow).expect("bind the shadow");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    shadow.update(&view(), SUN).expect("fit");
    let stats = shadow
        .record(&mut builder, None, &scene.shadow_casters())
        .expect("record the casters");
    target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    (target.finish(builder).expect("finish"), stats)
}

/// `ONE / ZERO`: no blending.
const IDENTITY: Blend = Blend {
    src: BlendFactor::One,
    dst: BlendFactor::Zero,
};
/// `SRCALPHA / INVSRCALPHA`: really blended.
const ALPHA: Blend = Blend {
    src: BlendFactor::SrcAlpha,
    dst: BlendFactor::InvSrcAlpha,
};

/// **A prop floor receives a prop's shadow, through the sun term alone, from
/// an unblended or identity-blend prop and not from a truly blended one**, on
/// both paths.
///
/// Fails on the receiver not wired into the prop shaders (no darkening), set 1
/// not rebuilt by `Scene::set_shadow` (placeholder: no darkening), the factor
/// applied to the ambient too (near black) or after the stages, and on
/// `Scene::shadow_casters` refusing every `Some` blend (the identity caster is
/// dropped: 1 caster, a lit floor) or casting every blend (the blended caster
/// darkens it).
#[test]
fn an_identity_row_part_casts_and_a_blended_one_does_not() {
    let Some(device) = device_or_skip("the prop shadow receiver") else {
        return;
    };
    let camera = view();
    let dynamic = ShadowMode::Dynamic;
    for direct in [true, false] {
        for blend in [None, Some(IDENTITY)] {
            let (pixels, stats) = frame(&device, dynamic, blend, direct);
            assert_eq!(stats.casters, 2, "{blend:?}: both props cast: {stats:?}");
            let lit = luma(&pixels, pixel_of(&camera, OPEN));
            assert!(lit > 240.0, "direct {direct}, {blend:?}: lit floor {lit}");
            let dark = luma(&pixels, pixel_of(&camera, SHADOWED));
            assert!(
                (dark - 255.0 * 0.2).abs() < 4.0,
                "direct {direct}, {blend:?}: the shadowed floor keeps the ambient alone: {dark}"
            );
        }
        let (pixels, stats) = frame(&device, dynamic, Some(ALPHA), direct);
        assert_eq!(stats.casters, 1, "the row-7 prop casts nothing: {stats:?}");
        let lit = luma(&pixels, pixel_of(&camera, SHADOWED));
        assert!(
            lit > 240.0,
            "direct {direct}: under the row-7 prop the floor stays lit: {lit}"
        );
        let (off, _) = frame(&device, ShadowMode::Off, None, direct);
        let there = luma(&off, pixel_of(&camera, SHADOWED));
        assert!(there > 240.0, "direct {direct}: OFF leaves it lit: {there}");
    }
}
