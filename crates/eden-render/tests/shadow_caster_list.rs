//! The sun shadow's caster list (`Scene::shadow_casters`,
//! `Scene::shadow_casters_in`): kept across frames and rebuilt on every change
//! to what casts; per frame built only for the casters the light box sees,
//! since a large map has many times more casting parts than the box holds.
//! Needs a GPU device.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss
)]

use eden_render::WorldFrame;
use eden_render::shadow::{ShadowMap, settings::ShadowMode, settings::ShadowSettings};
use eden_render::terrain::pass::CameraRelative;
use eden_render::{
    DepthAttachment, OffscreenTarget, PartAppearance, PartGeometry, PartId, Scene, SceneCamera,
    Subject, Transform, camera,
};

use crate::common;
use common::device_or_skip;

const EXTENT: [u32; 2] = [64, 64];
const UP: [f32; 3] = [0.0, 0.0, -1.0];
const SUN: [f32; 3] = [0.6, 0.0, 0.8];
/// Where the far caster sits: well past any box fitted to an eye at the
/// origin.
const FAR: f32 = 1_000_000.0;

/// A 200-unit horizontal square at `x`, position only.
fn square(x: f32) -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (dx, y) in [
        (-100.0, -100.0),
        (100.0, -100.0),
        (100.0, 100.0),
        (-100.0, 100.0),
    ] {
        for v in [x + dx, y, -200.0_f32] {
            vertices.extend_from_slice(&v.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for i in [0_u16, 1, 2, 0, 2, 3] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    (vertices, indices)
}

fn load(scene: &mut Scene, x: f32) -> PartId {
    load_as(scene, Subject::Props, x)
}

fn load_as(scene: &mut Scene, subject: Subject, x: f32) -> PartId {
    let (vertices, indices) = square(x);
    scene
        .load(
            subject,
            PartGeometry {
                desc: eden_assets::model::MeshDesc::bare(
                    4,
                    std::num::NonZeroU16::new(12).expect("12"),
                    6,
                ),
                vertices: &vertices,
                indices: &indices,
                min: [x - 100.0, -100.0, -200.0],
                max: [x + 100.0, 100.0, -200.0],
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: [1.0, 1.0, 1.0],
                atlas: None,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("a part")
}

/// A camera above the origin looking down a little north.
fn view() -> CameraRelative {
    let eye = [0.0, -600.0, -1500.0];
    let [near, far] = camera::CLIENT_NEAR_FAR;
    let cam =
        camera::camera([0.0; 3], [0.0, 600.0, 1500.0], UP, 1.0, 1.0, near, far).expect("a camera");
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (column, chunk) in view_proj
        .iter_mut()
        .zip(cam.to_col_major_array().as_chunks::<4>().0.iter())
    {
        column.copy_from_slice(chunk);
    }
    CameraRelative::new(view_proj, eye)
}

/// **The cross-frame list follows every change to what casts**: built on the
/// first ask, then a load, an instance, a cast flag and a clear each show in
/// the next list. Fails on the list kept across any of them (a new part not
/// casting, a dropped one cast from a stale index).
#[test]
fn the_caster_list_follows_loads_flags_and_clears() {
    let Some(device) = device_or_skip("the caster list") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let depth = DepthAttachment::new(&device).expect("depth");
    let mut scene = Scene::new(
        &device,
        target.subpass(),
        depth,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: 1.0,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a scene");
    let first = load(&mut scene, 0.0);
    assert_eq!(scene.shadow_casters().len(), 1);
    let second = load(&mut scene, FAR);
    assert_eq!(scene.shadow_casters().len(), 2, "a load joins the list");
    let copy = scene
        .load_instance(first, Transform::IDENTITY, [0.0; 3], [1.0; 3])
        .expect("an instance");
    assert_eq!(scene.shadow_casters().len(), 3, "an instance joins it");
    assert!(scene.set_casts_shadow(second, false));
    assert_eq!(scene.shadow_casters().len(), 2, "a cast flag leaves it");
    assert!(scene.set_casts_shadow(copy, true));
    scene.clear_subject(Subject::Props);
    assert!(scene.shadow_casters().is_empty(), "a clear empties it");
}

/// **A frame builds only the casters its light box sees**, and counts the rest
/// as culled, as `ShadowMap::record`'s own test would. Fails on every caster
/// built (the far one too), or the far one dropped without being counted.
#[test]
fn a_frame_builds_only_the_casters_its_box_sees() {
    let Some(device) = device_or_skip("the caster list") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let depth = DepthAttachment::new(&device).expect("depth");
    let mut scene = Scene::new(
        &device,
        target.subpass(),
        depth,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: 1.0,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a scene");
    let _ = load(&mut scene, 0.0);
    let _ = load(&mut scene, FAR);
    let mut shadow = ShadowMap::new(&device, ShadowMode::Dynamic, ShadowSettings::SHIPPED)
        .expect("a shadow map");
    let frame = shadow
        .update(&view(), SUN)
        .expect("fit")
        .expect("a dynamic box");
    let (casters, culled) = scene.shadow_casters_in(&frame);
    assert_eq!((casters.len(), culled), (1, 1));
    assert!(casters[0].bounds.0[0] < FAR / 2.0, "the near square casts");
}

/// The scene the tests below draw into.
fn scene_on(device: &eden_render::RenderDevice, target: &OffscreenTarget) -> Scene {
    let depth = DepthAttachment::new(device).expect("depth");
    Scene::new(
        device,
        target.subpass(),
        depth,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: 1.0,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a scene")
}

/// **A clear shows in the very next list**, with no load after it. Two props
/// cast; of two environment parts at x = 1000 and 2000 only the second casts.
/// Once the props are cleared the list is that one part. Fails on the clear
/// keeping the list: its indices then point into the shorter part list and cast
/// from the non-casting part (two casters, the first at x = 1000).
#[test]
fn a_clear_shows_in_the_next_list_before_any_load() {
    let Some(device) = device_or_skip("the caster list") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let mut scene = scene_on(&device, &target);
    let _ = load(&mut scene, 0.0);
    let _ = load(&mut scene, FAR);
    let quiet = load_as(&mut scene, Subject::Environment, 1000.0);
    let _ = load_as(&mut scene, Subject::Environment, 2000.0);
    assert!(scene.set_casts_shadow(quiet, false));
    assert_eq!(scene.shadow_casters().len(), 3);
    scene.clear_subject(Subject::Props);
    let casters = scene.shadow_casters();
    assert_eq!(casters.len(), 1, "the casting environment part only");
    assert!(casters[0].bounds.0[0] > 1500.0, "the part at x = 2000");
}

/// **A part posed through `set_palette` casts wherever its box says**, as the
/// colour pass never culls it; posed through `set_posed` (its box follows the
/// pose) it is culled like a rigid part. Fails on the posed exemption dropped:
/// the far posed square is culled by its stale box.
#[test]
fn a_palette_posed_caster_is_never_culled() {
    let Some(device) = device_or_skip("the caster list") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
    let mut scene = scene_on(&device, &target);
    let _ = load(&mut scene, 0.0);
    let far = load(&mut scene, FAR);
    let identity: [eden_render::mesh::PaletteMatrix; 1] = [[
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]];
    let mut shadow = ShadowMap::new(&device, ShadowMode::Dynamic, ShadowSettings::SHIPPED)
        .expect("a shadow map");
    let frame = shadow
        .update(&view(), SUN)
        .expect("fit")
        .expect("a dynamic box");
    assert!(scene.set_palette(far, Some(&identity)));
    let (casters, culled) = scene.shadow_casters_in(&frame);
    assert_eq!((casters.len(), culled), (2, 0), "posed: never culled");
    let (min, max) = ([FAR - 100.0, -100.0, -200.0], [FAR + 100.0, 100.0, -200.0]);
    assert!(scene.set_posed(far, &identity, min, max));
    let (casters, culled) = scene.shadow_casters_in(&frame);
    assert_eq!((casters.len(), culled), (1, 1), "set_posed: culled");
}

/// **A map frame's shadow stats count the casters its box left out**: the near
/// square drawn, the far one culled. Fails on the scene's culled count not
/// added to the stats (`culled` 0).
#[test]
fn a_map_frame_reports_the_casters_its_box_culled() {
    use eden_render::light::TerrainEnv;
    use eden_render::offscreen_map::OffscreenMap;
    let Some(device) = device_or_skip("the caster list") else {
        return;
    };
    let mut map = OffscreenMap::new(
        &device,
        EXTENT,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: 1.0,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a map");
    map.set_shadow_mode(ShadowMode::Dynamic).expect("dynamic");
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    let mut env = TerrainEnv::UNLIT;
    env.sun_direction = [SUN[0], SUN[1], SUN[2], 0.0];
    map.set_terrain_environment(env);
    let _ = load(map.scene(), 0.0);
    let _ = load(map.scene(), FAR);
    let _ = map.render([0.0, 0.0, 0.0, 1.0]).expect("a frame");
    let stats = map.last_shadow().0;
    assert_eq!((stats.casters, stats.culled), (1, 1), "{stats:?}");
}

/// **A still camera keeps the contact prepass's rigid plan and gathers only the
/// posed casters**; a turned camera gathers them all again. A rigid square and
/// a palette-posed one, both in view. Frame 1 gathers both; frame 2 at the same
/// camera gathers the posed one alone and draws the same picture; frame 3,
/// turned, gathers both. Fails on every caster gathered on a kept frame (the
/// rigid ones drawn twice, which depth cannot show): frame 2 gathers 2. The
/// plan never kept: frame 2 gathers 2. The key blind to the camera: frame 3
/// gathers 1.
#[test]
fn a_still_camera_keeps_the_contact_plan_and_a_turn_rebuilds_it() {
    use eden_render::light::TerrainEnv;
    use eden_render::offscreen_map::OffscreenMap;
    let Some(device) = device_or_skip("the contact plan") else {
        return;
    };
    let mut map = OffscreenMap::new(
        &device,
        EXTENT,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: 1.0,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a map");
    map.set_shadow_mode(ShadowMode::Dynamic).expect("dynamic");
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    let mut env = TerrainEnv::UNLIT;
    env.sun_direction = [SUN[0], SUN[1], SUN[2], 0.0];
    map.set_terrain_environment(env);
    let _ = load(map.scene(), 0.0);
    let posed = load(map.scene(), 300.0);
    let identity: [eden_render::mesh::PaletteMatrix; 1] = [[
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]];
    assert!(map.scene().set_palette(posed, Some(&identity)));
    let clear = [0.0, 0.0, 0.0, 1.0];
    let first = map.render(clear).expect("frame 1");
    assert_eq!(map.last_shadow().0.contact_gathered, 2, "frame 1 builds");
    let second = map.render(clear).expect("frame 2");
    assert_eq!(
        map.last_shadow().0.contact_gathered,
        1,
        "frame 2 kept the rigid plan: the posed caster only"
    );
    assert!(
        first == second,
        "the kept plan draws the built frame's picture"
    );
    let mut turned = view();
    turned.view_proj[0][0] *= 0.999;
    map.set_terrain_view(turned, [1.0, 1.0, 0.0, 0.0]);
    let _ = map.render(clear).expect("frame 3");
    assert_eq!(
        map.last_shadow().0.contact_gathered,
        2,
        "a moved camera rebuilds the plan"
    );
}

/// **A placement the record does not draw casts nothing**: a square past its
/// keep radius (the grass' draw distance) is in the camera's view and the light
/// box, and is left out of both the contact prepass and the cascades. The eye
/// stands 670 units (horizontally) from the far square's centre; its radius is
/// 500, the near square has none. Fails on the gathers blind to the keep radius
/// (no eye): the contact prepass gathers 2 and the cascades cast 2.
#[test]
fn a_placement_past_its_keep_radius_casts_nothing() {
    use eden_render::light::TerrainEnv;
    use eden_render::offscreen_map::OffscreenMap;
    let Some(device) = device_or_skip("the keep radius") else {
        return;
    };
    let mut map = OffscreenMap::new(
        &device,
        EXTENT,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: 1.0,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a map");
    map.set_shadow_mode(ShadowMode::Dynamic).expect("dynamic");
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    let mut env = TerrainEnv::UNLIT;
    env.sun_direction = [SUN[0], SUN[1], SUN[2], 0.0];
    map.set_terrain_environment(env);
    let _ = load(map.scene(), 0.0);
    let far = load(map.scene(), 300.0);
    assert!(map.scene().set_keep_radius(far, Some(500.0)));
    let _ = map.render([0.0, 0.0, 0.0, 1.0]).expect("a frame");
    let stats = map.last_shadow().0;
    assert_eq!(stats.contact_gathered, 1, "the contact prepass: {stats:?}");
    assert_eq!(stats.casters, 1, "the cascades: {stats:?}");
}

/// Every pipeline the device has built, at any site.
fn built(device: &eden_render::RenderDevice) -> u64 {
    let stats = device.pipeline_stats();
    stats
        .at_load
        .saturating_add(stats.in_record)
        .saturating_add(stats.in_background)
}

/// **A shadow-mode toggle builds no caster pipeline the device has built
/// before.** Each toggle makes a new `ShadowMap` (and in DYNAMIC a new contact
/// prepass); their caster caches are the device's (`shadow::store`), so dynamic
/// -> baked -> dynamic draws the second dynamic frame from the first one's
/// pipelines. Fails on a map that starts with an empty cache of its own: the
/// second dynamic frame rebuilds the square's casters and the count rises.
#[test]
fn a_shadow_mode_toggle_builds_no_caster_pipeline_again() {
    use eden_render::light::TerrainEnv;
    use eden_render::offscreen_map::OffscreenMap;
    let Some(device) = device_or_skip("the shadow-mode toggle") else {
        return;
    };
    let mut map = OffscreenMap::new(
        &device,
        EXTENT,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: 1.0,
        },
        eden_render::light::rig_uniform(),
    )
    .expect("a map");
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    let mut env = TerrainEnv::UNLIT;
    env.sun_direction = [SUN[0], SUN[1], SUN[2], 0.0];
    map.set_terrain_environment(env);
    let _ = load(map.scene(), 0.0);
    let frame = |map: &mut OffscreenMap, mode: ShadowMode| {
        map.set_shadow_mode(mode).expect("the mode");
        let _ = map.render([0.0, 0.0, 0.0, 1.0]).expect("a frame");
    };
    frame(&mut map, ShadowMode::Dynamic);
    frame(&mut map, ShadowMode::Baked);
    let warm = built(&device);
    assert!(warm > 0, "the first dynamic frame built its casters");
    frame(&mut map, ShadowMode::Dynamic);
    frame(&mut map, ShadowMode::Baked);
    frame(&mut map, ShadowMode::Dynamic);
    assert_eq!(built(&device), warm, "{:?}", device.pipeline_stats());
}
