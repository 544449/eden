//! The air's fog in whole frames: on a blended part that writes depth, and in
//! every shadow mode.
//!
//! The camera prepass draws only identity-blend shadow casters, so an
//! `SRCALPHA / INVSRCALPHA` part that writes depth (a hair shell, a band-10
//! grass card) is absent from it and fogs itself at its own vertices. The fog
//! reads the prepass's depth, which the dynamic mode's contact pass draws; when
//! that pass draws none, the fog draws its own prepass
//! (`shadow::frame::record_fog_prepass`).
//!
//! The scene (up is `-Z`): a near blue quad 200 units in front of the eye,
//! over a far wall at 2000; a thick, uniform red fog (no noise, no height
//! falloff).
#![allow(clippy::integer_division, reason = "test arithmetic on small fixtures")]
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss
)]

use eden_render::WorldFrame;
use eden_render::fog::FogTerms;
use eden_render::light::{TerrainEnv, TerrainLight};
use eden_render::map_light::MapLighting;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::shadow::settings::ShadowMode;
use eden_render::terrain::pass::CameraRelative;
use eden_render::{
    Blend, BlendFactor, DepthRule, DrawBand, PartAppearance, PartGeometry, RenderDevice,
    SceneCamera, ScenePose, Subject, Transform, camera, switches,
};

use crate::common;
use crate::shared::{host_view, quad_desc};
use common::device_or_skip;

const EXTENT: [u32; 2] = [64, 64];
const FOV: f32 = std::f32::consts::FRAC_PI_3;
const UP: [f32; 3] = [0.0, 0.0, -1.0];
const EYE: [f32; 3] = [-200.0, 0.0, -50.0];
const TARGET: [f32; 3] = [0.0, 0.0, -50.0];
const AMBIENT: f32 = 0.8;
/// `SRCALPHA / INVSRCALPHA`: the over row the OIT pair splits.
const ALPHA: Blend = Blend {
    src: BlendFactor::SrcAlpha,
    dst: BlendFactor::InvSrcAlpha,
};

/// A quad in the plane `x`, `y` and `z` within `half` of the eye's line,
/// facing the eye, `(vertex bytes, index bytes)`.
fn quad(x: f32, half: f32) -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for [y, z] in [[-half, -half], [half, -half], [half, half], [-half, half]] {
        for v in [x, y, z + TARGET[2], -1.0, 0.0, 0.0] {
            vertices.extend_from_slice(&f32::to_le_bytes(v));
        }
    }
    let mut indices = Vec::new();
    for i in [0_u16, 1, 2, 0, 2, 3] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    (vertices, indices)
}

/// Ambient alone (a sun direction, so the prepass runs, but no sun colour).
fn env() -> TerrainEnv {
    TerrainEnv::unfogged(TerrainLight {
        ambient: [AMBIENT, AMBIENT, AMBIENT, 1.0],
        diffuse_plus_ambient: [AMBIENT, AMBIENT, AMBIENT, 1.0],
        sun_colour: [0.0, 0.0, 0.0],
        sun_direction: [0.6, 0.0, 0.8],
    })
}

/// The prepass's and the fog's camera: the scene pose's.
fn view() -> CameraRelative {
    let toward = [TARGET[0] - EYE[0], TARGET[1] - EYE[1], TARGET[2] - EYE[2]];
    host_view(EYE, toward, UP, FOV, 1.0, camera::CLIENT_NEAR_FAR)
}

/// A thick red fog: 200 units of it pass about half the light, 2000 none.
const FOG: FogTerms = FogTerms {
    density: 0.003,
    falloff: 1.0e9,
    base_z: 1.0e6,
    tint: [1.0, 0.0, 0.0],
    tint_mix: 1.0,
    noise: 0.0,
    wind: [0.0, 0.0],
    time: 0.0,
    sun: 0.0,
    volume_sun: 0.0,
    wind_strength: 0.0,
    volumetric: false,
    billow_warp: 0.0,
    billow_contrast: 1.0,
    billow_rise: 0.0,
};

/// The anti-aliasing switch is the process's: each test here holds this while it
/// shoots.
static SWITCH: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The centre pixel (on the near quad) of one frame in `mode`, under `fog`; the
/// near quad drawn `blended` or opaque.
fn centre(
    device: &RenderDevice,
    mode: ShadowMode,
    fog: Option<FogTerms>,
    blended: bool,
) -> [u8; 3] {
    let framing = SceneCamera {
        up: UP,
        axis: [1.0, 0.0, 0.0],
        fov_y_radians: FOV,
    };
    let rig = MapLighting::from_env(&env(), Vec::new()).rig();
    let mut map = OffscreenMap::new(device, EXTENT, framing, rig).expect("an offscreen map");
    map.set_shadow_mode(mode).expect("the shadow mode");
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    map.set_terrain_environment(env());
    map.set_air_fog(fog).expect("the fog");
    for (x, half, colour, blend) in [
        (2000.0, 3000.0, [1.0, 1.0, 1.0], None),
        (0.0, 40.0, [0.0, 0.0, 1.0], blended.then_some(ALPHA)),
    ] {
        let (vertices, indices) = quad(x, half);
        let id = map
            .scene()
            .load(
                Subject::Props,
                PartGeometry {
                    desc: quad_desc(),
                    vertices: &vertices,
                    indices: &indices,
                    min: [x, -half, TARGET[2] - half],
                    max: [x, half, TARGET[2] + half],
                },
                Transform::IDENTITY,
                PartAppearance {
                    base_colour: colour,
                    atlas: None,
                    blend,
                    alpha_test: None,
                },
            )
            .expect("a part");
        if blend.is_some() {
            // The hair's and the grass cards' state: blended, depth written.
            assert!(map.scene().set_draw_state(
                id,
                DepthRule::OPAQUE,
                DrawBand::new(10).expect("a band"),
            ));
        }
    }
    map.scene().set_pose(Some(ScenePose {
        eye: EYE,
        target: TARGET,
    }));
    let pixels = map.render([0.0, 0.0, 0.0, 1.0]).expect("a frame");
    let i = ((EXTENT[1] / 2 * EXTENT[0] + EXTENT[0] / 2) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]]
}

/// **A BLENDED PART THAT WRITES DEPTH IS FOGGED AT ITS OWN DEPTH**, as the
/// same part drawn opaque is.
///
/// **Fails when** the fog reads the prepass alone (`draw`'s `scene_depth`
/// false): the blended quad is fogged at the wall's 2000 units, its blue gone
/// under the red. The wall is flat and the sun dark, so the frames' AO and
/// contact terms agree, and the tolerance is far under the 2000-unit fog's
/// change.
#[test]
fn a_blended_depth_writing_part_is_fogged_at_its_own_depth() {
    let Some(device) = device_or_skip("the fog over the scene depth") else {
        return;
    };
    let _switch = SWITCH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !device.device().enabled_features().independent_blend {
        println!("SKIPPED -- NOT A PASS: no independent blend, so no OIT pair to copy");
        return;
    }
    let shot = |blended| centre(&device, ShadowMode::Dynamic, Some(FOG), blended);
    let opaque = shot(false);
    let blended = shot(true);
    println!("opaque {opaque:?} blended {blended:?}");
    // The control: the opaque quad shows through 200 units of fog, blue and
    // red both present.
    assert!(
        opaque[2] > 60 && opaque[0] > 40,
        "the control must be a fogged blue quad: {opaque:?}"
    );
    for (o, b) in opaque.iter().zip(blended) {
        assert!(
            o.abs_diff(b) <= 6,
            "the blended quad is fogged unlike the opaque one: {blended:?} vs {opaque:?}"
        );
    }
    // The hair and the grass again, with
    // anti-aliasing on: the same under MSAA 4x (the Options row 4), where
    // the frame has no pair. Fails with the fog on the prepass there: the
    // blended quad's blue gone under the wall's red.
    switches::set(eden_render::antialias::AA_SWITCH, "4");
    let msaa = shot(true);
    println!("msaa blended {msaa:?}");
    for (o, b) in opaque.iter().zip(msaa) {
        assert!(
            o.abs_diff(b) <= 6,
            "under MSAA the blended quad is fogged unlike the opaque one: {msaa:?} vs {opaque:?}"
        );
    }
}

/// **THE AIR'S FOG DRAWS UNDER BAKED SHADOWS AND UNDER NONE, AS UNDER
/// DYNAMIC ONES, THE VOLUME INCLUDED.** Each mode's fogged centre is within a
/// few levels of the dynamic mode's, and differs from the same mode unfogged
/// (the red came in).
///
/// **Fails when** the fog depth comes only from the contact pass
/// (`ShadowMap::fog_depth` without the fog prepass): baked and off draw no
/// fog, their centre the unfogged blue. The sun is dark and the quad flat, so
/// no shadow or AO term tells the modes apart, and the tolerance is far under
/// the fog's change.
#[test]
fn the_air_fog_draws_in_every_shadow_mode() {
    let Some(device) = device_or_skip("the fog in every shadow mode") else {
        return;
    };
    let _switch = SWITCH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let volume = FogTerms {
        volumetric: true,
        ..FOG
    };
    for terms in [FOG, volume] {
        let dynamic = centre(&device, ShadowMode::Dynamic, Some(terms), false);
        assert!(
            dynamic[0] > 40 && dynamic[2] > 40,
            "the control is a fogged blue quad: {dynamic:?}"
        );
        for mode in [ShadowMode::Baked, ShadowMode::Off] {
            let clear = centre(&device, mode, None, false);
            let fogged = centre(&device, mode, Some(terms), false);
            println!(
                "{mode:?} volumetric {}: clear {clear:?} fogged {fogged:?} dynamic {dynamic:?}",
                terms.volumetric
            );
            assert!(
                fogged[0] > clear[0].saturating_add(30),
                "{mode:?} draws the fog: {fogged:?} vs unfogged {clear:?}"
            );
            for (f, d) in fogged.iter().zip(dynamic) {
                assert!(
                    f.abs_diff(d) <= 8,
                    "{mode:?}'s fog is the dynamic mode's: {fogged:?} vs {dynamic:?}"
                );
            }
        }
    }
}
