//! The fires of the light list: their shadows, and the parts that take their light.

use super::*;
use crate::point_lights::{PointLight, PointLights};

/// A white fire of the light list.
fn fire(position: [f32; 3], radius: f32, size: f32) -> PointLight {
    PointLight {
        position,
        radius,
        colour: [2.0; 3],
        wrap: 0.3,
        share: 1.0,
        size,
        narrow: false,
    }
}

/// A frame of `map` with `fire` in the light list, its shadows on or off, and
/// whether the fires' shadow passes are held.
fn shoot(map: &mut OffscreenMap, fire: Option<PointLight>, shadows: bool) -> (Vec<u8>, bool) {
    let lights = PointLights {
        lights: fire.into_iter().collect(),
        shadows,
        ..PointLights::default()
    };
    map.set_point_lights(Some(lights)).expect("the lights");
    let pixels = frame(map);
    let shadow = map.world.shadow.as_ref().expect("a shadow map");
    (pixels, shadow.holds_fire_shadows())
}

/// [`shoot`] with the small fire beside the post of [`wall_and_post`], when it
/// `burns`.
fn lamp_shot(map: &mut OffscreenMap, burns: bool, shadows: bool) -> (Vec<u8>, bool) {
    let lamp = burns.then(|| fire([100.0, 20.0, -75.0], 300.0, 10.0));
    shoot(map, lamp, shadows)
}

/// The box, a wall behind it and before that a post, `half` wide to each side
/// of `x` at the depth `y`: a living agent's, or a thing.
fn wall_and_post(device: &crate::RenderDevice, post: [f32; 3], living: bool) -> OffscreenMap {
    let mut map = empty_map(device, [512, 384]);
    map.set_shadow_mode(ShadowMode::Off).expect("no shadows");
    map.scene().load_placeholder().expect("the box");
    aim(&mut map, 0.0);
    let scene = map.scene();
    let atlas = scene.upload_atlas(1, 1, &[48, 48, 48, 255]);
    let atlas = Some(atlas.expect("an atlas"));
    let (desc, vertices, indices) = facing_quad();
    // At `x` and `y`, `half` wide to each side.
    let mut place = |[x, y, half]: [f32; 3]| {
        let part = scene.load(
            crate::Subject::Props,
            crate::PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: [x - half, y - 1.0, -275.0],
                max: [x + half, y + 1.0, 125.0],
            },
            crate::Transform::from_rows([
                [half / 50.0, 0.0, 0.0, x],
                [0.0, 2.0, 0.0, y],
                [0.0, 0.0, 4.0, -75.0],
            ]),
            crate::PartAppearance {
                base_colour: [1.0; 3],
                atlas,
                blend: None,
                alpha_test: None,
            },
        );
        part.expect("the part uploads")
    };
    let _wall = place([0.0, 60.0, 600.0]);
    let post = place(post);
    assert!(scene.set_agent_caster(post, living));
    map
}

/// **A post shades the wall behind it in the light of a fire of the list**,
/// and nothing else changes, by a byte; off, or without a fire, the frame
/// has the same bytes as ever and nothing is held.
///
/// Fails with: the mask's fourth channel not read; the lights' block not told
/// of it; the passes kept while off.
#[test]
fn a_post_shades_the_wall_in_a_fires_light() {
    let Some(device) = crate::gpu_tests::device_or_skip("a post before a fire") else {
        return;
    };
    let mut map = wall_and_post(&device, [150.0, 40.0, 15.0], false);
    let mut shot = |burns, shadows| lamp_shot(&mut map, burns, shadows);
    let (dark, held) = shot(false, true);
    assert!(!held, "no fire, nothing held");
    assert!(dark == shot(false, false).0, "no fire, no shadow");
    let (open, _) = shot(true, false);
    let (shaded, held) = shot(true, true);
    assert!(held);
    let (again, held) = shot(true, false);
    assert!(again == open && !held, "off again");
    // The post ends at column 438; the wall is shaded from there to 500.
    let beside = |frame: &[u8]| -> Vec<u8> {
        let (rows, _) = frame.as_chunks::<{ 512 * 4 }>();
        let left = rows.iter().flat_map(|row| &row[..430 * 4]);
        left.copied().collect()
    };
    assert!(beside(&shaded) == beside(&open), "beside the shadow");
    // The light in the row at its height.
    let light = |frame: &[u8], x: usize| {
        let at = (192 * 512 + x) * 4;
        i32::from(frame[at]) - i32::from(dark[at])
    };
    for x in 445..490 {
        let (all, left) = (light(&open, x), light(&shaded, x));
        assert!(all >= 8 && left <= 1, "column {x}: {left} of {all}");
    }
}

/// **A frame does not wait for the fires' shadows**: with the builds on
/// workers the first ones have the fire's light alone, and the shadow comes
/// by itself, as it is built in the record. They are asked for before a
/// fire is there; built, they stay while the row is off.
///
/// Fails with: built in the record (the shadow in the first frame); not asked
/// for ahead (nothing built without a fire).
#[test]
fn a_fires_first_frame_does_not_wait_for_its_shadow() {
    let Some(device) = crate::gpu_tests::device_or_skip("a fire's first frame") else {
        return;
    };
    // Waits until the workers have built the passes a frame asked for.
    let built = |map: &OffscreenMap| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let shadow = map.world.shadow.as_ref().expect("a shadow map");
        while !shadow.built_fire_shadows() {
            assert!(std::time::Instant::now() < until, "never built");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let post = [150.0, 40.0, 15.0];
    let mut inline = wall_and_post(&device, post, false);
    let (shaded, held) = lamp_shot(&mut inline, true, true);
    assert!(held, "a one-frame shot builds them itself");
    let (open, _) = lamp_shot(&mut inline, true, false);

    let mut map = wall_and_post(&device, post, false);
    // Its other pipelines are built first, in the record.
    let _ = lamp_shot(&mut map, true, false);
    let shadow = map.world.shadow.as_mut().expect("a shadow map");
    shadow.set_async_pipelines(true);
    // Every worker waits until the first frame is drawn.
    let busy = std::sync::Arc::new(std::sync::Mutex::new(()));
    let wait = busy.lock().expect("a lock");
    for _ in 0..crate::build_queue::worker_count() {
        let busy = std::sync::Arc::clone(&busy);
        let job = move || drop(busy.lock());
        let level = crate::build_queue::Level::Waited;
        crate::build_queue::global().push(0, level, "a test", Box::new(job));
    }
    let (first, held) = lamp_shot(&mut map, true, true);
    assert!(!held && first == open, "the light, without its shadow");
    drop(wait);
    built(&map);
    let (later, held) = lamp_shot(&mut map, true, true);
    assert!(held && later == shaded, "the same shadow");

    let mut map = wall_and_post(&device, post, false);
    let shadow = map.world.shadow.as_mut().expect("a shadow map");
    shadow.set_async_pipelines(true);
    let _ = lamp_shot(&mut map, false, true);
    built(&map);
    let _ = lamp_shot(&mut map, false, false);
    assert!(
        lamp_shot(&mut map, true, true).1,
        "in the fire's first frame"
    );
}

/// **Who stands beside a large fire casts in its light, a thing there does
/// not**: it may be what holds the fire. Nearer than 100 nobody does.
///
/// Fails with: agents not marked, or as clear as things → no shadow; things
/// taken for agents → the post casts; agents never clear → the near one casts.
#[test]
fn an_agent_beside_a_large_fire_casts_and_a_thing_does_not() {
    let Some(device) = crate::gpu_tests::device_or_skip("an agent beside a large fire") else {
        return;
    };
    // How much of the fire's light is left on the wall at `columns`: the
    // least and the most, in hundredths.
    let left = |size: f32, post: ([f32; 3], bool), columns: std::ops::Range<usize>| {
        let mut map = wall_and_post(&device, post.0, post.1);
        let mut row = |burns: bool, shadows: bool| -> Vec<i32> {
            let fire = burns.then(|| fire([50.0, -80.0, -75.0], 1000.0, size));
            let (pixels, _) = shoot(&mut map, fire, shadows);
            let red = |x: usize| i32::from(pixels[(192 * 512 + x) * 4]);
            columns.clone().map(red).collect()
        };
        let (dark, open, shaded) = (row(false, true), row(true, false), row(true, true));
        let columns = dark.iter().zip(open).zip(shaded);
        #[expect(clippy::integer_division, reason = "whole hundredths are enough here")]
        let share = |((dark, open), shaded): ((&i32, i32), i32)| {
            assert!(open - dark >= 20, "the fire lights the wall: {open} {dark}");
            (shaded - dark) * 100 / (open - dark)
        };
        let shares: Vec<i32> = columns.map(share).collect();
        let ends = (shares.iter().min(), shares.iter().max());
        (*ends.0.expect("a column"), *ends.1.expect("a column"))
    };
    // 156 from the fire; its shadow shows from column 438 to 453.
    // The wall there is 228 from it: nearer than the first is large, not
    // than the second.
    let beside = [150.0, 40.0, 15.0];
    for size in [250.0, 200.0] {
        let (_, most) = left(size, (beside, true), 441..450);
        assert!(most <= 5, "the agent, {size}: {most} %");
        let (least, _) = left(size, (beside, false), 441..450);
        assert!(least >= 99, "the thing, {size}: {least} %");
    }
    // 82 from it; its shadow would fall on columns 474 and up.
    let (least, _) = left(250.0, ([115.0, -30.0, 10.0], true), 480..505);
    assert!(least >= 99, "the near one: {least} %");
}

/// **A part whose daylight is painted into its textures takes a fire's
/// light at night**, leaves from behind too. By day it takes none, and a
/// sunbeam never does, to the byte.
///
/// Fails with: the light not joined; joined by day as at night; `fog_word` not
/// asked for; both sides lit without the alpha test, or neither with it.
#[test]
fn a_painted_part_takes_a_fires_light_at_night() {
    use crate::{StageDesc, StageTexCoord, TssArg, TssChannel, TssOp};
    let Some(device) = crate::gpu_tests::device_or_skip("a painted part by a fire") else {
        return;
    };
    let (desc, vertices, indices) = facing_quad();
    let half = crate::AlphaTest {
        greater_equal: true,
        reference: 0.5,
    };
    // How much the fire at `y` adds to a wall at 60: the most, by channel.
    let added = |blend: Option<crate::Blend>, leaves: bool, y: f32, night: bool| {
        let share = if night { 0.2 } else { 1.0 };
        let mut map = box_scene(&device, None, |scene| {
            let atlas = scene.upload_atlas(1, 1, &[120, 120, 120, 255]);
            let atlas = atlas.expect("an atlas");
            let wall = scene.load(
                crate::Subject::Props,
                crate::PartGeometry {
                    desc,
                    vertices: &vertices,
                    indices: &indices,
                    min: [-600.0, 59.0, -275.0],
                    max: [600.0, 61.0, 125.0],
                },
                crate::Transform::from_rows([
                    [12.0, 0.0, 0.0, 0.0],
                    [0.0, 2.0, 0.0, 60.0],
                    [0.0, 0.0, 4.0, -75.0],
                ]),
                crate::PartAppearance {
                    base_colour: [1.0; 3],
                    atlas: Some(atlas),
                    blend,
                    alpha_test: leaves.then_some(half),
                },
            );
            let wall = wall.expect("the part uploads");
            let load = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
            let stage = StageDesc {
                colour: load,
                alpha: load,
                texture: Some(0),
                tex_coord: StageTexCoord::Uv(0),
            };
            let unlit = crate::StageMaterial {
                program: crate::StageProgram::new(&[stage]).expect("a program"),
                ..textured(atlas)
            };
            assert!(scene.set_stages(wall, Some(unlit)));
            assert!(scene.set_painted_light(wall, true));
            let rig = crate::light::rig_uniform().with_painted_light([share; 3]);
            scene.set_rig(rig).expect("the rig");
        });
        let mut shot = |burns: bool| {
            let fire = PointLight {
                position: [100.0, y, -75.0],
                radius: 300.0,
                colour: [2.0, 1.0, 0.4],
                wrap: 0.0,
                share: 1.0,
                size: 10.0,
                narrow: false,
            };
            let lights = PointLights {
                lights: burns.then_some(fire).into_iter().collect(),
                night: f32::from(u8::from(night)),
                hour: Some([share; 3]),
                ..PointLights::default()
            };
            map.set_point_lights(Some(lights)).expect("the lights");
            frame(&mut map)
        };
        let (dark, lit) = (shot(false), shot(true));
        let mut most = [0; 3];
        let pixels = dark.as_chunks::<4>().0.iter().zip(lit.as_chunks::<4>().0);
        // Beside the box, which takes the light as ever.
        for (_, (was, is)) in pixels.enumerate().filter(|(i, _)| i % 128 >= 100) {
            for (most, (was, is)) in most.iter_mut().zip(was.iter().zip(is)) {
                *most = (*most).max(is.abs_diff(*was));
            }
        }
        most
    };
    let (before, behind) = (20.0, 100.0);
    let [red, green, blue] = added(None, false, before, true);
    assert!(red > 60, "{red}");
    assert!(red > green && green > blue, "{red} {green} {blue}");
    assert_eq!(added(None, false, before, false), [0; 3], "by day");
    assert_eq!(added(None, false, behind, true), [0; 3], "a wall's back");
    assert!(added(None, true, behind, true)[0] > 60, "leaves");
    let beam = crate::Blend {
        src: crate::BlendFactor::SrcAlpha,
        dst: crate::BlendFactor::One,
    };
    assert_eq!(added(Some(beam), false, before, true), [0; 3], "a sunbeam");
}
