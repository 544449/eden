//! What a load builds ahead, and how a program built inside a frame is counted.

use super::*;

/// **A load that is told of the day leaves its frames nothing to build**,
/// neither the first with the light of fires, soft edges and the finish nor
/// one after they are all switched off; with the sun's shadows and without.
///
/// Fails with: `expect_day` without the lights and the edges, or without the
/// finish; the plain programs not prepared beside their twins; the finish's
/// depths not made with the load.
#[test]
fn a_load_told_of_the_day_leaves_a_frame_nothing_to_build() {
    use crate::Subject::{Agents, Props};
    for mode in [ShadowMode::Dynamic, ShadowMode::Off] {
        // Its own: no pipeline of the other's is there.
        let Some(device) = crate::gpu_tests::device_or_skip("a load told of the day") else {
            return;
        };
        let mut map = empty_map(&device, [128, 96]);
        map.set_shadow_map(mode, 512).expect("a shadow map");
        if mode == ShadowMode::Off {
            let shadow = map.world.shadow.as_mut().expect("a shadow map");
            shadow.drop_contact();
        }
        map.expect_day(crate::ComingDay {
            fires: true,
            soft: true,
            paints: true,
        })
        .expect("the day");
        ground(&mut map);
        let scene = map.scene();
        scene.load_placeholder().expect("the box");
        let _wall = dark_wall(scene);
        cloth(scene, (Props, 200, false), (20.0, true));
        cloth(scene, (Agents, 200, true), (-20.0, true));
        let _stage = card(scene, (Card::Stage, Props), (-60.0, false));
        let translated = card(scene, (Card::Translated, Props), (-70.0, false));
        assert!(scene.dx9s_takes_surface(translated), "loaded on its twin");
        scene.set_screen_light(true);
        let _keys = map.prepare_pipelines().expect("the pipelines");
        aim(&mut map, 0.0);
        let loaded = map.scene().pipeline_stats();
        for day in [true, false] {
            let lights = day.then(crate::point_lights::PointLights::default);
            map.set_point_lights(lights).expect("the lights");
            map.set_soft_shadows(day.then_some([0.3, 0.01]))
                .expect("the edges");
            map.set_day_finish(day.then(|| lit_alone(STRONG)));
            let _ = frame(&mut map);
            let now = map.scene().pipeline_stats();
            assert_eq!(
                now.in_record, loaded.in_record,
                "{mode:?}, day {day}: the latest by {}",
                now.last_in_record
            );
            assert_eq!(now.at_load, loaded.at_load, "{mode:?}, day {day}");
        }
    }
}

/// **The ground and the water find their pipelines built ahead**: with
/// the foam, the day's water and the ground's twins, the passes add nothing
/// to the device's cache.
///
/// Fails with one of the seven not built ahead, or built with other surfaces
/// than the ground is drawn with.
#[test]
fn the_ground_and_the_water_find_their_pipelines_built_ahead() {
    use crate::ground_warm::GroundWarm;
    use crate::shadow::surface::Surfaces;
    use crate::water::{
        WaterShading,
        disc::{PlanePlacement, build_water_disc},
        shore::{ShoreDraw, ShoreTexture, ShoreUpload, VERTEX_STRIDE},
    };
    let Some(device) = crate::gpu_tests::device_or_skip("the ground built ahead") else {
        return;
    };
    let mut map = empty_map(&device, [128, 96]);
    map.expect_day(crate::ComingDay {
        fires: true,
        soft: true,
        paints: true,
    })
    .expect("the day");
    let cached = || {
        crate::pipeline_cache::of(device.device())
            .expect("the device's cache")
            .get_data()
            .expect("its data")
            .len()
    };
    let before = cached();
    let mut ahead = GroundWarm::start(&device, &map.subpass(), Some(Surfaces::Lights), true);
    ahead.wait_terrain();
    ahead.wait_water();
    let built = cached();
    assert!(built > before, "built ahead: {before} to {built}");

    ground(&mut map);
    assert_eq!(cached(), built, "the ground");
    let plane = PlanePlacement::game_water(0.0).expect("a plane");
    let disc = build_water_disc(1000.0, &plane).expect("a disc");
    let shading = WaterShading::new([1.0; 4], [1.0; 4]);
    map.load_water(disc.desc(), disc.vertices(), disc.indices(), shading)
        .expect("the water");
    assert_eq!(cached(), built, "the water");
    map.set_water_shore(Some(&ShoreUpload {
        vertices: &[0; 3 * VERTEX_STRIDE as usize],
        indices: &[0, 1, 2],
        draws: &[ShoreDraw {
            first_index: 0,
            index_count: 3,
            vertex_offset: 0,
            texture: 0,
            period: 0.0,
        }],
        textures: &[ShoreTexture {
            width: 1,
            height: 1,
            rgba: &[255; 4],
            blocks: None,
        }],
        tint: [1.0; 3],
        ambient: [0.0; 3],
    }))
    .expect("the foam");
    assert_eq!(cached(), built, "the foam");
    map.set_day_water(Some(crate::day_water::DayWater::default()))
        .expect("the day's water");
    assert_eq!(cached(), built, "the day's water");
}

/// **A translated program built inside a frame is counted as that frame's**:
/// the twin of a part that was loaded before the light of fires came on.
///
/// Fails with every translated program counted as the load's.
#[test]
fn a_translated_twin_built_in_a_frame_is_counted_there() {
    let Some(device) = crate::gpu_tests::device_or_skip("a late translated twin") else {
        return;
    };
    let mut map = box_scene(&device, None, |scene| {
        let _card = card(
            scene,
            (Card::Translated, crate::Subject::Props),
            (-60.0, false),
        );
    });
    let _keys = map.prepare_pipelines().expect("the pipelines");
    let _ = frame(&mut map);
    let before = map.scene().pipeline_stats();
    let lights = Some(crate::point_lights::PointLights::default());
    map.set_point_lights(lights).expect("the lights");
    // The meshes' twins are there: the translated one is left.
    let _keys = map.prepare_pipelines().expect("the pipelines");
    let ready = map.scene().pipeline_stats();
    assert!(ready.at_load > before.at_load, "{before:?}, {ready:?}");
    let _ = frame(&mut map);
    let after = map.scene().pipeline_stats();
    assert_eq!(after.at_load, ready.at_load);
    assert_eq!(after.in_record, ready.in_record + 1);
    assert_eq!(after.last_in_record, "dx9s");
}
