//! Shore foam receives the sun shadow — OURS.
//!
//! A prop 200 above the water casts onto a foam ribbon lying on it. The sun
//! travels `(0.6, 0, 0.8)`, so the shadow lands 150 east of the prop. The foam
//! tint is white with an ambient share of 0.2, so its sun share is 0.8; a
//! full shadow at strength 0.5 leaves `0.2 + 0.8 * 0.5 = 0.6`. The geometry
//! and the sample points are `shadow_identity_blend_picture.rs`'s.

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
use eden_render::shadow::{ShadowMap, settings::ShadowMode, settings::ShadowSettings};
use eden_render::water::disc::{PlanePlacement, build_water_disc};
use eden_render::water::shore::{FOAM_SHADOW_STRENGTH, ShoreDraw, ShoreTexture, ShoreUpload};
use eden_render::water::{WaterFrame, WaterPass, WaterShading};
use eden_render::{
    DepthAttachment, OffscreenTarget, PartAppearance, PartGeometry, RenderDevice, Scene,
    SceneCamera, ScenePose, Subject, Transform,
};

use crate::common;
use crate::shared::prop_shadow::{
    EXTENT, EYE, FOV, OPEN, SHADOWED, SUN, UP, env, pixel_of, square, view,
};
use crate::shared::quad_desc;
use common::device_or_skip;

/// The caster: a 400-wide square 200 above the water.
const CASTER_HALF: f32 = 200.0;
const CASTER_Z: f32 = -200.0;
/// The water plane, the disc's radius, and the ribbon a unit above the water.
const SEA_LEVEL: f32 = 0.0;
const DISC_RADIUS: f32 = 1000.0;
const RIBBON_HALF: f32 = 2000.0;
const RIBBON_Z: f32 = -1.0;
/// Opaque white vertex colour, `D3DCOLOR`.
const RIBBON_COLOUR: u32 = 0xFFFF_FFFF;
const WHITE: [u8; 4] = [255, 255, 255, 255];
/// The foam quad, wound as the client's ribbons are: the face up, `-Z`.
const FOAM_INDICES: [u16; 6] = [0, 2, 1, 0, 3, 2];
/// The foam tint and its ambient share.
const TINT: [f32; 3] = [1.0; 3];
const AMBIENT: f32 = 0.2;
/// A still ribbon's envelope byte at phase 0.5 (`floor(0.9 * 255)`), and the
/// two layers folded: `1 - (1 - e)^2`.
const STILL_ENVELOPE: f32 = 229.0 / 255.0;
/// Per-channel slack against the predicted value.
const TOLERANCE: f32 = 6.0;

/// The ribbon: one flat quad as shore vertex bytes (position, colour, uv).
fn ribbon() -> Vec<u8> {
    let h = RIBBON_HALF;
    let mut out = Vec::new();
    for [x, y] in [[-h, -h], [h, -h], [h, h], [-h, h]] {
        for f in [x, y, RIBBON_Z] {
            out.extend_from_slice(&f32::to_le_bytes(f));
        }
        out.extend_from_slice(&RIBBON_COLOUR.to_le_bytes());
        out.extend_from_slice(&0.0_f32.to_le_bytes());
        out.extend_from_slice(&0.0_f32.to_le_bytes());
    }
    out
}

/// When the water is handed the shadow map, relative to the shore upload.
#[derive(Clone, Copy, Debug)]
enum Bind {
    /// The composition root's order: the map first (`load_water`), the
    /// shore later; the shore takes the kept receiver.
    BeforeShore,
    /// A shadow-mode change over a loaded shore: forwarded.
    AfterShore,
}

/// The scene holding the one caster prop, posed on the shadowed point.
fn caster_scene(device: &RenderDevice, target: &OffscreenTarget) -> Scene {
    let framing = SceneCamera {
        up: UP,
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: FOV,
    };
    let rig = MapLighting::from_env(&env(), Vec::new()).rig();
    let depth = DepthAttachment::new(device).expect("depth");
    let mut scene = Scene::new(device, target.subpass(), depth, framing, rig).expect("a scene");
    let (vertices, indices) = square(CASTER_HALF, CASTER_Z);
    scene
        .load(
            Subject::Props,
            PartGeometry {
                desc: quad_desc(),
                vertices: &vertices,
                indices: &indices,
                min: [-CASTER_HALF, -CASTER_HALF, CASTER_Z],
                max: [CASTER_HALF, CASTER_HALF, CASTER_Z],
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: [1.0, 1.0, 1.0],
                atlas: None,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the caster");
    scene.set_pose(Some(ScenePose {
        eye: EYE,
        target: SHADOWED,
    }));
    scene
}

/// Uploads the one still ribbon: white texel, the test's tint and ambient.
fn upload_ribbon(water: &mut WaterPass) {
    let bytes = ribbon();
    let draws = [ShoreDraw {
        first_index: 0,
        index_count: 6,
        vertex_offset: 0,
        texture: 0,
        period: 0.0,
    }];
    let textures = [ShoreTexture {
        width: 1,
        height: 1,
        rgba: &WHITE,
        blocks: None,
    }];
    water
        .set_shore(Some(&ShoreUpload {
            vertices: &bytes,
            indices: &FOAM_INDICES,
            draws: &draws,
            textures: &textures,
            tint: TINT,
            ambient: [AMBIENT; 3],
        }))
        .expect("the shore");
}

/// One frame: the caster prop, the water disc and the foam, the map in `mode`.
fn frame(device: &RenderDevice, mode: ShadowMode, bind: Bind) -> Vec<u8> {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target");
    let mut scene = caster_scene(device, &target);
    let placement = PlanePlacement::game_water(SEA_LEVEL).expect("a plane");
    let disc = build_water_disc(DISC_RADIUS, &placement).expect("a disc");
    let mut water = WaterPass::new(device, target.subpass(), disc.desc()).expect("water");
    water.set_pattern(1, 1, &[0, 0, 255, 255]).expect("pattern");
    water
        .set_shading(WaterShading::new(
            [0.0, 0.0, 1.0, 0.6],
            [1.0, 1.0, 1.0, 0.5],
        ))
        .expect("shading");
    let mut shadow = ShadowMap::new(
        device,
        mode,
        ShadowSettings {
            size: 1024,
            ..ShadowSettings::SHIPPED
        },
    )
    .expect("a shadow map");
    scene.set_shadow(&shadow).expect("bind the props");
    if matches!(bind, Bind::BeforeShore) {
        water.set_shadow(shadow.receiver()).expect("bind the water");
    }
    upload_ribbon(&mut water);
    let mesh = water
        .upload(disc.vertices(), disc.indices())
        .expect("the disc");

    if matches!(bind, Bind::AfterShore) {
        water.set_shadow(shadow.receiver()).expect("bind the foam");
    }

    let camera = view();
    let water_frame = WaterFrame {
        view_proj: camera.view_proj,
        camera: EYE,
        plane_z: SEA_LEVEL,
        flow: [1.0, 0.0],
        time: 0.0,
        pattern_scroll_speed: 0.0,
        pattern_uv_scale: 1.0,
        fresnel_const: 1.0,
        perturb_uv_scale: 0.0,
        perturb_scroll_speed: 0.0,
        bump_env_scale: 0.0,
        technique: 3.0,
        noise_frame: None,
    };
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    shadow.update(&camera, SUN).expect("fit");
    shadow
        .record(&mut builder, None, &scene.shadow_casters())
        .expect("record the caster");
    target.begin(&mut builder, CLEAR_COLOUR).expect("begin");
    scene
        .record(&mut builder, EXTENT)
        .expect("record the scene");
    water
        .draw(&mut builder, EXTENT, &mesh, &water_frame)
        .expect("the disc");
    water
        .draw_shore(&mut builder, EXTENT, &water_frame)
        .expect("the foam");
    target.finish(builder).expect("finish")
}

/// The foam's red over the blue water: `255 * tint * a`, where `a` is the
/// two still layers folded (the water adds no red).
fn foam_red(tint: f32) -> f32 {
    let a = 1.0 - (1.0 - STILL_ENVELOPE) * (1.0 - STILL_ENVELOPE);
    255.0 * tint * a
}

/// **The foam's sun share darkens in the dynamic shadow, by the shipped
/// strength, and the client-accurate mode keeps the flat tint.**
///
/// Fails when `shore.frag` does not sample the map, the shore pass is never
/// given the receiver (`WaterPass::set_shadow` not forwarding, or a shore
/// uploaded after the map keeping the placeholder), the shadow scales the whole
/// tint (0.5 instead of 0.6) or ignores the ambient share, strength is 1 (0.2),
/// or BAKED darkens the foam. The expected values are the tint arithmetic above
/// and the fold `shore/tests.rs` pins.
#[test]
fn shore_foam_takes_the_sun_shadow_on_its_sun_share_only_in_dynamic() {
    let Some(device) = device_or_skip("the shore foam shadow") else {
        return;
    };
    let camera = view();
    let red = |pixels: &[u8], at: [f32; 3]| f32::from(pixels[pixel_of(&camera, at)]);

    let sun = TINT[0] - AMBIENT;
    let want_shaded = foam_red(AMBIENT + sun * (1.0 - FOAM_SHADOW_STRENGTH));
    for bind in [Bind::BeforeShore, Bind::AfterShore] {
        let dynamic = frame(&device, ShadowMode::Dynamic, bind);
        let lit = red(&dynamic, OPEN);
        let shaded = red(&dynamic, SHADOWED);
        println!("{bind:?}: foam red lit {lit}, shadowed {shaded} (want {want_shaded:.1})");
        assert!(
            (lit - foam_red(TINT[0])).abs() <= TOLERANCE,
            "{bind:?}: lit foam {lit}, want {:.1}",
            foam_red(TINT[0])
        );
        assert!(
            (shaded - want_shaded).abs() <= TOLERANCE,
            "{bind:?}: shadowed foam {shaded}: the sun share at strength \
             {FOAM_SHADOW_STRENGTH} leaves {want_shaded:.1}"
        );
    }

    let baked = frame(&device, ShadowMode::Baked, Bind::BeforeShore);
    let flat = red(&baked, SHADOWED);
    assert!(
        (flat - foam_red(TINT[0])).abs() <= TOLERANCE,
        "BAKED is the client's flat tint: {flat}"
    );
}
