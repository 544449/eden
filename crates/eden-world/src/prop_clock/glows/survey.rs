//! On which maps a prop's visibility tracks hide what glows or burns.

use std::collections::BTreeSet;

use eden_client::day_night::lights::FlameDraw;
use eden_client::map_content::geometry::{MapLoader, MapProps};
use eden_client::props::animation::FrameStep;
use eden_client::props::effects::EffectItem;
use eden_math::v3::{length, sub};

use super::super::fires::mesh;
use super::glow_of;
use crate::day_lights::flames_of;

/// How part `index` of `props` burns.
fn fire_of(props: &MapProps, index: usize) -> Option<FlameDraw> {
    let program = props.part_stages(index, true).and_then(Result::ok);
    let state = props.part_state(index);
    mesh(props.part(index)?, (program, state), props.textures())
}

/// Whether part `index` of `props` gives light, as a glow or a fire.
fn gives_light(props: &MapProps, index: usize) -> bool {
    glow_of(props, index, true).is_some() || fire_of(props, index).is_some()
}

/// The map files that `EDEN_SURVEY_MAPS=<map file>,…` names, if it is set.
fn named_maps() -> Option<BTreeSet<u32>> {
    let text = std::env::var("EDEN_SURVEY_MAPS").ok()?;
    let file = |id: &str| id.trim().parse().expect("a map file");
    Some(text.split(',').map(file).collect())
}

/// The archive's maps; `None`, said aloud: there is no archive.
fn maps() -> Option<MapLoader> {
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return None;
    };
    Some(MapLoader::open_legacy_archive(&path).expect("the archive opens"))
}

/// **A part of a prop is one light, not two**: one that burns, as the glow in
/// the portals of map file 352981 does, is a fire and no glow beside it.
/// `EDEN_SURVEY_MAPS` looks at other maps.
///
/// Fails with `glow_of` without `mesh`.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn a_part_that_burns_is_no_glow_as_well() {
    let Some(loader) = maps() else {
        return;
    };
    let (mut fires, mut glows, mut twice, mut dark) = (0, 0, 0, 0);
    for file in named_maps().unwrap_or_else(|| BTreeSet::from([352_981])) {
        let props = loader.props(file);
        for part in 0..props.len() {
            let glow = glow_of(&props, part, true).is_some();
            glows += usize::from(glow);
            // Those that add, and so could be a glow.
            let fire = fire_of(&props, part).filter(|_| props.part_glow(part).is_some());
            let Some(fire) = fire else {
                continue;
            };
            fires += 1;
            twice += usize::from(glow);
            // A single triangle is no flame to the lights: it would give none.
            dark += usize::from(fire.triangles < 2);
        }
    }
    println!("SURVEY fires that add {fires}, glows {glows}, both {twice}, no light {dark}");
    assert!(fires > 0 && glows > 0, "both kinds are there");
    assert_eq!((twice, dark), (0, 0), "both, none");
}

/// **A portal that the server closes gives no light, by its part nor by its
/// particles**: the one that lit the ground of map file 352981 unseen.
///
/// Fails when the effects are left on the open sequence.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn a_portal_the_server_closes_gives_no_light() {
    const MAP: u32 = 352_981;
    const TAG: u16 = 62_939;
    const OPEN: u32 = 0x35e6_ae29;
    const CLOSED: u32 = 0x36f0_5e31;
    /// Its emitters are nearer than this.
    const NEAR: f32 = 1000.0;

    let Some(loader) = maps() else {
        return;
    };
    let props = loader.props(MAP);
    let (mut clock, mut effects) = (props.animation().clone(), props.effects().clone());
    let tagged = clock.tagged().into_iter().find(|&(tag, _)| tag == TAG);
    let (_, instance) = tagged.expect("the portal");
    let place = clock.instance_position(instance).expect("its place");
    let (range, _) = clock.instance_parts(instance).expect("its parts");
    let lit: Vec<usize> = range
        .enumerate()
        .filter(|&(_, template)| gives_light(&props, template))
        .map(|(part, _)| part)
        .collect();
    let flames: Vec<_> = effects.models().map(|m| flames_of(m, true)).collect();
    // The parts that shine and the particles that may, 20 s into `sequence`.
    let mut shining = |sequence| {
        assert!(clock.set_animation(TAG, sequence, 7), "the parts");
        let followed = effects.set_animation(TAG, sequence, 7);
        for _ in 0..1200 {
            let step = FrameStep {
                dt: 1.0 / 60.0,
                view_direction: Some([1.0, 0.0, 0.0]),
            };
            clock.update(step, |_| true, |_, _, _, _| {});
            effects.advance(step.dt);
        }
        let parts = lit
            .iter()
            .filter(|&&part| clock.part_hidden(instance, part) != Some(true))
            .count();
        let mut particles = 0;
        effects.for_each_item(place, &mut |item| {
            if let EffectItem::Cloud {
                model,
                cloud,
                sprites,
                ..
            } = item
                && flames[model][cloud].is_some()
            {
                particles += sprites
                    .filter(|sprite| length(sub(sprite.centre, place)) < NEAR)
                    .count();
            }
        });
        println!("{sequence:#x}: parts {parts}, particles {particles}, effects {followed}");
        (parts, particles)
    };
    let (parts, particles) = shining(OPEN);
    assert!(parts > 0 && particles > 0, "open");
    assert_eq!(shining(CLOSED), (0, 0), "closed");
}

/// **The spray at the foot of the falls stands in their light shafts, a
/// portal's glow does not**: all five clouds of two sprays of map 389551, and
/// none on map 214476; at a fire of map 51061 the embers too. The clock on
/// screen knows them. **Fails if**
/// [`PropClock::bind`](super::super::PropClock::bind) loses them.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn the_spray_under_the_falls_stands_in_a_light_shaft() {
    let Some(loader) = maps() else {
        return;
    };
    let falls = loader.props(389_551);
    let mut sprays = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for lit in falls.clouds_in_light() {
        assert!(!lit.parts.is_empty());
        sprays.entry(lit.instance).or_default().push(lit.cloud);
    }
    let sprays: Vec<_> = sprays.into_values().collect();
    assert_eq!(sprays, [[0, 1, 2, 3, 4]; 2]);
    assert!(loader.props(214_476).clouds_in_light().is_empty());
    // A fire's embers go with its smoke.
    let fires = loader.props(51_061);
    let models: Vec<usize> = fires
        .effects()
        .placements()
        .map(|(model, _)| model)
        .collect();
    let glow = |lit: &eden_client::props::effects::CloudInLight| {
        let model = fires.effects().model(models[lit.instance]);
        model.expect("a model").clouds()[lit.cloud]
            .look
            .state
            .adds_light()
    };
    assert!(fires.clouds_in_light().iter().any(glow));

    let Some(device) = eden_mapdraw::gpu_test::or_skip("the spray in the light", || {
        let instance = eden_render::instance::headless_instance()?;
        eden_render::RenderDevice::new(&instance, None)
    }) else {
        return;
    };
    let rig = eden_render::light::rig_uniform();
    let framing = eden_mapdraw::map_controls::map_scene_camera();
    let mut map = eden_render::offscreen_map::OffscreenMap::new(&device, [16, 16], framing, rig)
        .expect("a map");
    let scene = map.scene();
    let mut clock = super::super::PropClock::default();
    let mut ids = Vec::new();
    for index in 0..falls.len() {
        let (desc, vertices, indices, min, max, ..) = falls.part(index).expect("a part");
        let geometry = eden_render::PartGeometry {
            desc,
            vertices,
            indices,
            min,
            max,
        };
        let look = eden_render::PartAppearance {
            base_colour: [1.0; 3],
            atlas: None,
            blend: None,
            alpha_test: None,
        };
        let (at, props) = (
            eden_render::Transform::IDENTITY,
            eden_render::Subject::Props,
        );
        ids.push(scene.load(props, geometry, at, look).expect("it loads"));
        clock.loaded(ids[index]);
    }
    clock.bind(&falls, scene, |_, _, _| {});
    for lit in falls.clouds_in_light() {
        let light: Vec<_> = lit.parts.iter().map(|&part| ids[part]).collect();
        let known = clock.lit_clouds.get(&(lit.instance, lit.cloud));
        assert_eq!(known.map(AsRef::as_ref), Some(light.as_slice()));
    }
}
