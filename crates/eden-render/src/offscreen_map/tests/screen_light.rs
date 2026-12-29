//! The light that what glows gives to the surfaces of the picture.

use super::*;
use crate::world_layer::WorldGlow;

/// **A flame lights the wall behind it as long as no light of the list
/// does**, never the sky, and only with the row on: off, the frame is the
/// same bytes and nothing is held.
///
/// Fails with: a light of the list not passed over, or whole before it is in;
/// the light not handed to the finish; the pass kept while off.
#[test]
fn a_flame_lights_what_no_listed_light_does() {
    use crate::point_lights::{PointLight, PointLights};
    let Some(device) = crate::gpu_tests::device_or_skip("the light of a flame") else {
        return;
    };
    let place = [70.0, 40.0];
    let [x, y] = place;
    // Where the flame is or far from it, and black: it changes no pixel.
    let listed = |x, share| PointLights {
        lights: vec![PointLight {
            position: [x, y, -75.0],
            radius: 200.0,
            colour: [0.0; 3],
            wrap: 0.0,
            share,
            size: 0.0,
            narrow: false,
        }],
        ..PointLights::default()
    };
    let shot = |light: f32, burns: bool, lights: Option<PointLights>| {
        let finish = lit_alone(light);
        let mut map = box_scene(&device, Some(finish), |scene| {
            let _wall = dark_wall(scene);
            flame_of(scene, burns.then_some(place), 30.0);
        });
        map.set_point_lights(lights).expect("the lights");
        let pixels = map.render(SKY).expect("a frame");
        assert_eq!(map.world.glow.is_some(), light > 0.0, "off holds nothing");
        let prepass = map.world.shadow.as_ref().and_then(ShadowMap::fog_depth);
        assert!(prepass.is_some(), "the paint's");
        pixels
    };
    for lights in [None, Some(listed(-900.0, 1.0))] {
        let dark = shot(0.0, true, lights.clone());
        let lit = shot(STRONG, true, lights.clone());
        let rows = dark.chunks(128 * 4).zip(lit.chunks(128 * 4));
        let mut most = 0;
        for (row, (was, is)) in rows.enumerate() {
            for (was, is) in was.as_chunks::<4>().0.iter().zip(is.as_chunks::<4>().0) {
                most = most.max(is[0].saturating_sub(was[0]));
                assert!(row > 4 || is == was, "the sky: {was:?}, {is:?}");
            }
        }
        assert!(most > 15, "{most} brighter with {lights:?}");
        assert!(
            shot(0.0, false, lights.clone()) == shot(STRONG, false, lights),
            "nothing burns, nothing is lit"
        );
    }
    let here = |share| Some(listed(x, share));
    let dark = shot(0.0, true, here(1.0));
    assert!(dark == shot(STRONG, true, here(1.0)), "lit twice");
    // As the listed light comes in, the picture's goes out, evenly.
    let left = [None, here(0.0), here(0.25), here(0.5), here(0.75)]
        .map(|lights| red(&shot(WEAK, true, lights)) - red(&dark));
    let [alone, out, rest @ ..] = left;
    assert!((out - alone).abs() < 0.01 * alone, "{left:?}");
    for (got, want) in rest.into_iter().zip([0.75, 0.5, 0.25]) {
        assert!((got / alone - want).abs() < 0.06, "{left:?}");
    }

    // Off again beside a glow that stays: no pass, no picture, the frame
    // as before.
    let finish = |light| DayFinish {
        glow: 0.8,
        ..lit_alone(light)
    };
    let mut map = box_scene(&device, Some(finish(0.0)), |scene| {
        let _wall = dark_wall(scene);
        flame_of(scene, Some(place), 30.0);
    });
    let [before, lit, after] = [0.0, STRONG, 0.0].map(|light| {
        map.set_day_finish(Some(finish(light)));
        let pixels = map.render(SKY).expect("a frame");
        let glow = map.world.glow.as_ref().expect("the glow's");
        assert_eq!(glow.holds_light(), light > 0.0, "off holds nothing");
        pixels
    });
    assert!(before == after && before != lit, "off is the old frame");
}

/// A map with a flame before a wall wider than the picture. A view of it is
/// the flame's x and how far the camera is turned ([`aim`]). The flame's
/// width comes second.
struct Lit(OffscreenMap, f32);

impl Lit {
    fn new(device: &crate::RenderDevice, scale: crate::render_scale::RenderScale) -> Self {
        let mode = crate::antialias::AntiAlias::requested();
        Self::with(device, [128, 96], (mode, scale))
    }

    /// In a picture of `extent` pixels.
    fn with(
        device: &crate::RenderDevice,
        extent: [u32; 2],
        (mode, scale): (
            crate::antialias::AntiAlias,
            crate::render_scale::RenderScale,
        ),
    ) -> Self {
        let mut map = box_scene_of(device, extent, mode, None, |scene| {
            let wall = dark_wall(scene);
            let wide = crate::Transform::from_rows([
                [12.0, 0.0, 0.0, 0.0],
                [0.0, 2.0, 0.0, 60.0],
                [0.0, 0.0, 2.0, -75.0],
            ]);
            let (min, max) = ([-600.0, 59.0, -175.0], [600.0, 61.0, 25.0]);
            assert!(scene.set_transform(wall, wide, min, max));
        });
        map.target =
            crate::OffscreenTarget::with_depth_aa_scaled(device, map.extent(), mode, scale)
                .expect("a target of that scale");
        Self(map, 40.0)
    }

    /// The frame with the light at strength `light`.
    fn frame(&mut self, (x, right): (f32, f32), light: f32) -> Vec<u8> {
        let flame = ([x, 40.0], self.1, [255, 128, 64]);
        let map = &mut self.0;
        aim(map, right);
        flames_of(map.scene(), &[flame], true);
        map.set_day_finish(Some(lit_alone(light)));
        frame(map)
    }

    /// How much red the light adds to the whole picture.
    fn light(&mut self, view: (f32, f32)) -> f32 {
        let [dark, lit] = [0.0, STRONG].map(|light| self.frame(view, light));
        red(&lit) - red(&dark)
    }
}

/// **A light shaft glows and lights nothing**: a sheet that adds and is
/// longer than anything that burns. One as long as a portal lights the
/// wall behind it; a long one that lies flat, a stream's water, does not.
///
/// Fails with: the shafts not told apart; not drawn after the light (the frame
/// loses their glow); only the steep ones told apart (the flat one lights the
/// wall).
#[test]
fn a_light_shaft_gives_no_light() {
    let Some(device) = crate::gpu_tests::device_or_skip("a light shaft") else {
        return;
    };
    let mut shots = [(60.0, 200.0), (1200.0, 200.0), (60.0, 1200.0)].map(|(wide, high)| {
        let mut map = Lit::new(&device, crate::render_scale::RenderScale::Off).0;
        let scene = map.scene();
        let atlas = scene.upload_atlas(1, 1, &[204, 102, 51, 255]);
        let adds = crate::Blend::from_d3d(2, 2);
        let atlas = Some(atlas.expect("an atlas"));
        let sheet = quad_at(scene, (crate::Subject::Props, adds, atlas), (40.0, false));
        let place = crate::Transform::from_rows([
            [0.01 * wide, 0.0, 0.0, 120.0],
            [0.0, 2.0, 0.0, 40.0],
            [0.0, 0.0, 0.01 * high, -75.0],
        ]);
        let corner = |side: f32| {
            [
                120.0 + 0.5 * wide * side,
                40.0 + side,
                -75.0 + 0.5 * high * side,
            ]
        };
        let (min, max) = (corner(-1.0), corner(1.0));
        assert!(scene.set_transform(sheet, place, min, max));
        [0.0, STRONG].map(|light| {
            map.set_day_finish(Some(DayFinish {
                glow: 0.8,
                ..lit_alone(light)
            }));
            frame(&mut map)
        })
    });
    let [[dark, lit], long @ ..] = &mut shots;
    assert!(red(lit) > red(dark) + 1000.0, "a portal's light");
    for [before, after] in long {
        // What the light is not laid over rounds as it did.
        assert!(before == after, "{} and {}", red(before), red(after));
    }
}

/// **A light switched on in a window begins when all that glows can be
/// drawn with it**: until then every frame is the one before, and then the
/// one of a shot. What cannot be built is not waited for.
///
/// Fails with: the light not held back; the particles drawn now not asked for;
/// a failed build waited for.
#[test]
fn a_light_switched_on_later_begins_whole() {
    let finish = |light| {
        Some(DayFinish {
            glow: 0.8,
            ..lit_alone(light)
        })
    };
    let new = |light| {
        // Its own: no pipeline of the other's is there.
        let device = crate::gpu_tests::device_or_skip("a light switched on later")?;
        let map = box_scene(&device, finish(light), |scene| {
            let place = |scene: &mut crate::Scene, part, scale: f32, [x, y]: [f32; 2]| {
                let rows = crate::Transform::from_rows([
                    [scale, 0.0, 0.0, x],
                    [0.0, scale, 0.0, y],
                    [0.0, 0.0, scale, -75.0],
                ]);
                let half = 50.0 * scale;
                let min = [x - half, y - 1.0, -75.0 - half];
                let max = [x + half, y + 1.0, half - 75.0];
                assert!(scene.set_transform(part, rows, min, max));
            };
            let wall = dark_wall(scene);
            place(scene, wall, 12.0, [0.0, 60.0]);
            // Side by side, so that none hides that another is missing.
            for (kind, x) in [(Card::Stage, -180.0), (Card::Translated, 180.0)] {
                let part = card(scene, (kind, crate::Subject::Props), (-60.0, false));
                place(scene, part, 0.4, [x, -60.0]);
            }
            flame_of(scene, Some([0.0, -80.0]), 40.0);
        });
        Some((device, map))
    };
    let shot = |light| new(light).map(|(_, mut map)| frame(&mut map));
    let (Some(before), Some(after)) = (shot(0.0), shot(STRONG)) else {
        return;
    };
    assert!(before != after, "it lights");
    for fails in [false, true] {
        let (device, mut map) = new(0.0).expect("a device");
        map.scene().set_async_pipelines(true);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let still = || std::time::Instant::now() < end;
        while frame(&mut map) != before {
            assert!(still(), "the window's first picture");
        }
        if fails {
            device.mesh_pipelines().panic_next_build();
        }
        map.set_day_finish(finish(STRONG));
        assert!(frame(&mut map) == before, "nothing is built yet");
        loop {
            let now = frame(&mut map);
            if (map.world.glow.as_ref()).is_some_and(WorldGlow::holds_light) {
                assert_eq!(now == after, !fails, "whole but for what failed");
                break;
            }
            assert!(now == before, "a glow in parts");
            assert!(still(), "the light never began, fails: {fails}");
        }
    }
}

/// **A surface is lit by its distance from what glows**: a wall right
/// behind a flame more than twice as much as one farther back, one out of
/// its reach not at all; the floor under it more than a wall far behind it.
///
/// Fails with what glows taken to be where its ray passes the surface: the far
/// wall is lit.
#[test]
fn a_surface_is_lit_by_its_distance_from_the_flame() {
    let Some(device) = crate::gpu_tests::device_or_skip("a wall far behind") else {
        return;
    };
    let place = |scene: &mut crate::Scene, rows: [[f32; 4]; 3]| {
        let part = dark_wall(scene);
        let wide = [2000.0; 3];
        let rows = crate::Transform::from_rows(rows);
        assert!(scene.set_transform(part, rows, wide.map(|v: f32| -v), wide));
    };
    // The red the light at `strength` adds to the pixels of each `rows`,
    // right of the box: the most to one, and all of it.
    let more = |strength, wall: f32, floor: bool, rows: [std::ops::Range<usize>; 2]| {
        let mut map = box_scene(&device, None, |scene| {
            let across = [20.0, 0.0, 0.0, 0.0];
            place(
                scene,
                [across, [0.0, 1.0, 0.0, wall], [0.0, 0.0, 8.0, -75.0]],
            );
            if floor {
                place(
                    scene,
                    [across, [0.0, 0.0, 10.0, 0.0], [0.0, 1.0, 0.0, -15.0]],
                );
            }
            flame_of(scene, Some([90.0, 40.0]), 30.0);
        });
        let [dark, lit] = [0.0, strength].map(|light| {
            map.set_day_finish(Some(lit_alone(light)));
            frame(&mut map)
        });
        rows.map(|rows| {
            let pixels = rows.flat_map(|y| (80..110).map(move |x| (y * 128 + x) * 4));
            let more = pixels.map(|at| i32::from(lit[at]) - i32::from(dark[at]));
            more.fold((0, 0), |(most, all), more| (more.max(most), all + more))
        })
    };
    let all = || [0..96, 0..1];
    let [near, back] = [60.0, 440.0].map(|wall| more(WEAK, wall, false, all())[0].1);
    assert!(near > 2 * back && back > 0, "{near}, {back}");
    assert_eq!(
        more(STRONG, 1200.0, false, all())[0],
        (0, 0),
        "out of reach"
    );
    let [(wall, _), (floor, _)] = more(STRONG, 900.0, true, [10..40, 60..96]);
    assert!(
        floor > 3 * wall.max(2),
        "the floor {floor}, the wall {wall}"
    );
}

/// **What glows takes none of its own light**: before a black wall it
/// looks as it does without.
///
/// Fails with what glows not taken out of what the light meets.
#[test]
fn a_glow_is_not_lit_by_itself() {
    let Some(device) = crate::gpu_tests::device_or_skip("a glow by itself") else {
        return;
    };
    let mut map = box_scene(&device, None, |scene| {
        scene.clear_subject(crate::Subject::Character);
        let black = scene.upload_atlas(1, 1, &[0, 0, 0, 255]);
        let atlas = Some(black.expect("an atlas"));
        let _wall = quad_at(scene, (crate::Subject::Props, None, atlas), (60.0, true));
        flame_of(scene, Some([0.0, 40.0]), 200.0);
    });
    let [dark, lit] = [0.0, STRONG].map(|light| {
        map.set_day_finish(Some(lit_alone(light)));
        frame(&mut map)
    });
    // Inside the flame, 55 pixels wide.
    for (x, y) in (44..84).flat_map(|x| (30..66).map(move |y| (x, y))) {
        let at = (y * 128 + x) * 4;
        let [was, is] = [&dark, &lit].map(|frame| &frame[at..at + 3]);
        assert!(was[0] > 100 && was == is, "{x}, {y}: {was:?}, {is:?}");
    }
}

/// **What is seen through a glow is lit as what stands beside it**: a wall
/// behind a faint glow, and where it is bare, both by a bright one.
///
/// Fails with no light on what is seen through a glow.
#[test]
fn what_is_seen_through_a_glow_is_lit_too() {
    let Some(device) = crate::gpu_tests::device_or_skip("a faint glow") else {
        return;
    };
    let shot = |light, both: bool| {
        let finish = lit_alone(light);
        let mut map = Lit::new(&device, crate::render_scale::RenderScale::Off).0;
        let [bright, faint] = [[204, 102, 51], [51, 26, 13]];
        let flames = [([50.0, 40.0], 80.0, bright), ([200.0, 40.0], 80.0, faint)];
        let shown = if both { &flames[..] } else { &flames[..1] };
        flames_of(map.scene(), shown, false);
        map.set_day_finish(Some(finish));
        frame(&mut map)
    };
    // 3.6 units to a pixel at the flames, from the picture's middle: the
    // wall between them, and where the faint one is.
    let more = |both| {
        let [dark, lit] = [0.0, STRONG].map(|light| shot(light, both));
        [98, 115].map(|x: usize| {
            let at = (48 * 128 + x) * 4;
            i32::from(lit[at]) - i32::from(dark[at])
        })
    };
    let ([beside, bare], [still, through]) = (more(false), more(true));
    assert!(bare > 5 && through * 4 > bare * 3, "{through} of {bare}");
    assert!(still * 4 > beside * 3, "{still} of {beside}");
}

/// **The light holds nothing of the frame before**: turned away and back,
/// or to where a new map starts, the picture is the same bytes. And a
/// flame that stays in the picture lights the wall as much from the side.
///
/// Fails with the light's picture of the frame before handed to the finish.
#[test]
fn the_light_of_a_flame_does_not_trail() {
    let Some(device) = crate::gpu_tests::device_or_skip("a turning camera") else {
        return;
    };
    let off = crate::render_scale::RenderScale::Off;
    let (ahead, aside) = ((70.0, 0.0), (70.0, 0.1));
    let mut map = Lit::new(&device, off);
    let first = map.frame(ahead, STRONG);
    let turned = map.frame(aside, STRONG);
    assert!(first != turned, "the camera turned");
    assert!(map.frame(ahead, STRONG) == first, "turned back");
    let new = Lit::new(&device, off).frame(aside, STRONG);
    assert!(new == turned, "as a map that never looked elsewhere");
    let [a, b] = [ahead, aside].map(|view| map.light(view));
    assert!(a > 0.0 && (a / b - 1.0).abs() < 0.25, "{a}, {b}");
}

/// **A flame that leaves the picture takes its light along bit by bit**,
/// to nothing, and never by a leap.
///
/// Fails with no fade at the picture's edge.
#[test]
fn a_flame_leaves_the_picture_without_a_leap() {
    let Some(device) = crate::gpu_tests::device_or_skip("a flame at the edge") else {
        return;
    };
    let mut map = Lit::new(&device, crate::render_scale::RenderScale::X200);
    // The picture's edge is 229 units from the middle, there.
    let light: Vec<f32> = (0..=20_u8)
        .map(|step| map.light((160.0 + 5.0 * f32::from(step), 0.0)))
        .collect();
    let most = light.iter().copied().fold(0.0, f32::max);
    let gone = light.last().copied().expect("21 of them");
    assert!(most > 0.0 && gone.abs() <= 0.0, "{light:?}");
    for pair in light.windows(2) {
        assert!((pair[0] - pair[1]).abs() < 0.16 * most, "{light:?}");
    }
}

/// **The light of a small flame does not jump as the flame moves** over
/// the texels of the glow's picture, three of which it is wide here. How
/// it falls on so few changes its light by a fifth from one step to the
/// next, on twice as many by a twentieth: each step is held against the
/// two beside it, which leaves out what grows or fades slowly. Nor does it
/// go out anywhere on its way, looser: that has the slow change in it.
///
/// Alone before the wall: a box would hide more or less of what is lit.
///
/// Fails with each sample a texel of the whole picture, not the mean of those
/// it stands for (a quarter).
#[test]
fn the_light_of_a_moving_flame_does_not_flicker() {
    use crate::render_scale::RenderScale;
    let Some(device) = crate::gpu_tests::device_or_skip("a moving flame") else {
        return;
    };
    for (scale, jump, share) in [
        (RenderScale::Off, 0.23, 0.72),
        (RenderScale::X200, 0.05, 0.85),
    ] {
        let mut map = Lit::new(&device, scale);
        map.0.scene().clear_subject(crate::Subject::Character);
        let light: Vec<f32> = (0..=20_u8)
            .map(|step| map.light((60.0 + 3.0 * f32::from(step), 0.0)))
            .collect();
        for (at, near) in light.windows(3).enumerate() {
            let [before, here, after] = near else {
                continue;
            };
            let beside = 0.5 * (before + after);
            let off = (here - beside).abs() / (0.5 * (here + beside));
            assert!(off < jump, "{scale:?}, step {at}: {off} in {light:?}");
        }
        let most = light.iter().copied().fold(0.0, f32::max);
        let least = light.iter().copied().fold(most, f32::min);
        assert!(least > share * most, "{scale:?}: {light:?}");
    }
}

/// **A small flame that moves lights each place steadily**, also one far
/// from it, whose samples stand for many texels: only a larger picture has
/// such. The flame is 8 texels of the glow's picture wide, whose samples
/// see it whole; as above, each step is held against the two beside it.
///
/// Fails with each level the mean of two by two texels of the one before (23 %
/// where this has 1.5).
#[test]
fn a_small_moving_flame_lights_a_far_place_steadily() {
    use crate::antialias::{AntiAlias, MsaaLevel};
    let Some(device) = crate::gpu_tests::device_or_skip("a place far from a flame") else {
        return;
    };
    let mode = AntiAlias::Msaa(MsaaLevel::X4);
    let scale = crate::render_scale::RenderScale::Off;
    let mut map = Lit::with(&device, [1024, 768], (mode, scale));
    map.0.scene().clear_subject(crate::Subject::Character);
    map.1 = 14.0;
    let mut there = |x, light| {
        let frame = map.frame((x, 0.0), light);
        let rows = frame.chunks(1024 * 4).skip(480).take(32);
        rows.map(|row| red(&row[400 * 4..432 * 4])).sum::<f32>()
    };
    let light: Vec<f32> = (0..=30_u8)
        .map(|step| 60.0 + 1.5 * f32::from(step))
        .map(|x| there(x, 100.0) - there(x, 0.0))
        .collect();
    let mean = light.iter().sum::<f32>() / 31.0;
    assert!(mean > 1000.0, "{light:?}");
    for near in light.windows(3) {
        let jump = (near[1] - f32::midpoint(near[0], near[2])).abs() / mean;
        assert!(jump < 0.06, "{jump} in {light:?}");
    }
}

/// **The light is as wide and as bright at another render scale.**
///
/// Fails with the farthest tap a count of texels.
#[test]
fn the_light_is_the_same_at_any_render_scale() {
    use crate::render_scale::RenderScale;
    let Some(device) = crate::gpu_tests::device_or_skip("a scaled light") else {
        return;
    };
    let light = [RenderScale::Off, RenderScale::X200]
        .map(|scale| Lit::new(&device, scale).light((70.0, 0.0)));
    let [plain, double] = light;
    assert!(plain > 0.0, "{light:?}");
    assert!((double / plain - 1.0).abs() < 0.25, "{light:?}");
}
