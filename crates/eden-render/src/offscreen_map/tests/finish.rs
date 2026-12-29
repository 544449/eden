//! What Day and Night's finish paints, what it leaves alone, and which side of a part it sees.

use super::*;

/// A new shadow map, after a changed row of the options, draws the camera
/// prepass for the finish that is set already.
///
/// Fails with `WorldLayer::replace_shadow` without `finish_paints`.
#[test]
fn a_new_shadow_map_knows_the_finish() {
    let framing = crate::scene::tests::framing();
    let rig = crate::light::rig_uniform();
    let mut map = match OffscreenMap::headless([8, 8], framing, rig) {
        Ok(map) => map,
        Err(error) => {
            let device = crate::gpu_tests::device_or_skip("a new shadow map");
            assert!(device.is_none(), "{error}");
            return;
        }
    };
    let finish = DayFinish {
        paint: Some([[1.0; 4]; 3]),
        ..BARE
    };
    for (finish, paints) in [(Some(finish), true), (None, false)] {
        map.set_day_finish(finish);
        for mode in [ShadowMode::Dynamic, ShadowMode::Baked] {
            map.set_shadow_mode(mode).expect("a shadow map");
            let shadow = map.world.shadow.as_ref().expect("a shadow map");
            assert_eq!(shadow.finish_paints, paints, "{mode:?}");
        }
    }
}

/// A finish that takes every colour, and nothing else.
const GREY: DayFinish = DayFinish {
    paint: Some([[1.0, 1.0, 1.0, 0.0], [0.0; 4], [10.0; 4]]),
    ..BARE
};

/// The pixel of a 128 wide `frame` at `x` and `y`, and whether it is grey.
fn pixel(frame: &[u8], [x, y]: [usize; 2]) -> ([u8; 3], bool) {
    let [red, green, blue] = super::pixel(frame, [x, y]);
    let is_grey = red.abs_diff(green) <= 1 && green.abs_diff(blue) <= 1;
    ([red, green, blue], is_grey)
}

/// **Ground seen from below is not drawn, and the sky behind it keeps its
/// colour**; from above it takes the hour's paint. With the prepass that
/// the finish alone asks for, and with the shadows' own.
///
/// Fails with the ground's depth drawn from both sides.
#[test]
fn ground_seen_from_below_leaves_the_sky_its_colour() {
    let Some(device) = crate::gpu_tests::device_or_skip("ground from below") else {
        return;
    };
    for mode in [ShadowMode::Off, ShadowMode::Dynamic] {
        for (height, row, painted) in [(75.0, 16, false), (-75.0, 80, true)] {
            let seen = |finish| {
                let mut map = box_scene(&device, finish, |_| {});
                if mode == ShadowMode::Dynamic {
                    map.set_shadow_map(mode, 512).expect("a shadow map");
                }
                ground_of(&mut map, [255, 128, 64, 255]);
                look(&mut map, [0.0, -600.0, height], [0.0, 600.0, 0.0]);
                let frame = map.render(SKY).expect("a frame");
                pixel(&frame, [4, row])
            };
            let (plain, coloured) = (seen(None), seen(Some(GREY)));
            assert!(!plain.1, "{plain:?}");
            assert_eq!(coloured.1, painted, "{mode:?} at {height}: {coloured:?}");
            assert!(painted || coloured == plain, "{plain:?}, {coloured:?}");
        }
    }
}

/// **A part that shows its back is not there for the finish either**: the
/// picture has the bytes it has without the part, a flame behind it
/// included. From the front it is painted. A mirrored part shows the other
/// side.
///
/// Fails with: the solid parts' depth drawn from both sides, the see-through
/// ones', the posed ones'; the sides the other way round; the prepass's kept
/// draws not told of the changed side.
#[test]
fn a_part_seen_from_behind_leaves_the_picture_alone() {
    use crate::FaceCull::{Ccw, Cw};
    let Some(device) = crate::gpu_tests::device_or_skip("a part from behind") else {
        return;
    };
    let over = crate::Blend::from_d3d(5, 6);
    for mode in [ShadowMode::Off, ShadowMode::Dynamic] {
        let shown = |map: &mut OffscreenMap| map.render(SKY).expect("a frame");
        for (blend, posed) in [(None, false), (over, false), (None, true), (over, true)] {
            // Mirrored with the solid rigid part only.
            let sides = if blend.is_none() && !posed { 2 } else { 1 };
            for mirrored in [false, true].into_iter().take(sides) {
                let made = |cull: Option<crate::FaceCull>| {
                    let mut held = None;
                    let mut map = box_scene(&device, Some(GREY), |scene| {
                        flame(scene, Some(60.0));
                        let Some(cull) = cull else {
                            return;
                        };
                        let atlas = scene.upload_atlas(1, 1, &[204, 102, 51, 255]);
                        let atlas = atlas.expect("an atlas");
                        let look = (crate::Subject::Props, blend, Some(atlas));
                        let part = quad_at(scene, look, (-60.0, true));
                        assert!(scene.set_stages(part, Some(textured(atlas))));
                        assert!(scene.set_cull(part, cull));
                        held = Some(part);
                        let across = if mirrored { -2.0 } else { 2.0 };
                        let rows = [
                            [across, 0.0, 0.0, 0.0],
                            [0.0, 2.0, 0.0, -60.0],
                            [0.0, 0.0, 2.0, -75.0],
                        ];
                        let (min, max) = ([-100.0, -61.0, -175.0], [100.0, -59.0, 25.0]);
                        assert!(if posed {
                            scene.set_posed(part, &[rows], min, max)
                        } else {
                            scene.set_transform(part, crate::Transform::from_rows(rows), min, max)
                        });
                    });
                    if mode == ShadowMode::Dynamic {
                        map.set_shadow_map(mode, 512).expect("a shadow map");
                    }
                    (map, held)
                };
                let what = format!("{mode:?} {blend:?} posed {posed} mirrored {mirrored}");
                let without = shown(&mut made(None).0);
                let (front, back) = if mirrored { (Ccw, Cw) } else { (Cw, Ccw) };
                // Beside the box, in the part and the flame.
                let at = [46, 50];
                assert!(!pixel(&without, at).1, "{what}: a flame");
                let (mut map, part) = made(Some(front));
                assert!(pixel(&shown(&mut map), at).1, "{what}: the front");
                let part = part.expect("a part");
                assert!(map.scene().set_cull(part, back));
                assert!(shown(&mut map) == without, "{what}: turned");
                let (mut map, _) = made(Some(back));
                assert!(shown(&mut map) == without, "{what}: the back");
            }
        }
    }
}

/// **The sun's shadow of a part does not ask which side it shows**: a wall
/// that is seen from behind shades the ground before it as one seen from
/// the front does.
///
/// Fails with the sun's maps drawn as the picture.
#[test]
fn a_wall_casts_whichever_side_it_shows() {
    use crate::light::{TerrainEnv, TerrainLight};
    let Some(device) = crate::gpu_tests::device_or_skip("a wall's shadow") else {
        return;
    };
    let ground_before = |cull: Option<crate::FaceCull>| {
        let mut map = box_scene(&device, None, |scene| {
            if let Some(cull) = cull {
                let look = (crate::Subject::Props, None, None);
                let part = quad_at(scene, look, (100.0, true));
                assert!(scene.set_cull(part, cull));
            }
        });
        map.set_shadow_map(ShadowMode::Dynamic, 1024)
            .expect("a shadow map");
        // The sun's maps alone, not what looks into the camera's depth.
        let shadow = map.world.shadow.as_mut().expect("a shadow map");
        shadow.drop_contact();
        ground(&mut map);
        // Low, toward the camera.
        map.set_terrain_environment(TerrainEnv::unfogged(TerrainLight {
            ambient: [0.3, 0.3, 0.3, 1.0],
            sun_colour: [0.7; 3],
            sun_direction: [0.0, -0.9, 0.436],
            ..TerrainLight::UNLIT
        }));
        let frame = frame(&mut map);
        // Under the wall's foot.
        frame[68 * 128 * 4..].to_vec()
    };
    let both = ground_before(Some(crate::FaceCull::None));
    assert!(both != ground_before(None), "it casts");
    for cull in [crate::FaceCull::Ccw, crate::FaceCull::Cw] {
        assert!(ground_before(Some(cull)) == both, "{cull:?}");
    }
}

/// **See-through cloth in front of the sky takes the hour's paint, as the
/// solid box beside it does**, where it is at least half opaque and writes
/// depth, a character's at any alpha; the sky keeps its colour, and so
/// does what the near plane cuts away. What stands behind cloth is
/// painted, however faint the cloth. No finish, no depth of the cloth.
///
/// Fails with: the cloth's depth not handed to the finish, no cut at half the alpha, that cut on
/// the texel's alone, that cut for characters too, the depth write not asked for (by either kind of
/// pass), the prepass clamped at the near plane, the depth kept without a finish.
#[test]
fn cloth_before_the_sky_takes_the_hours_paint() {
    use crate::Subject::{Agents, Props};
    let Some(device) = crate::gpu_tests::device_or_skip("painted cloth") else {
        return;
    };
    for (what, place, painted) in [
        ((Props, 255, false), (-60.0, true), true),
        ((Props, 140, false), (-60.0, true), true),
        ((Props, 100, false), (-60.0, true), false),
        ((Agents, 100, false), (-60.0, true), true),
        ((Props, 255, false), (-60.0, false), false),
        // Its pass draws twice the alpha.
        ((Props, 70, true), (-60.0, true), true),
        ((Props, 50, true), (-60.0, true), false),
        ((Props, 255, true), (-60.0, false), false),
        // Twenty units before the eye.
        ((Props, 255, false), (-580.0, true), false),
    ] {
        let mut map = box_scene(&device, Some(GREY), |scene| cloth(scene, what, place));
        let pixels = map.render(SKY).expect("a frame");
        let is_grey = |x: usize, y: usize| {
            let [r, g, b, _] = pixels.as_chunks::<4>().0[y * 128 + x];
            r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1
        };
        // Beside the box in the cloth, the box behind it, the sky.
        let seen = [is_grey(46, 50), is_grey(64, 50), is_grey(4, 4)];
        assert_eq!(seen, [painted, true, false], "{what:?} at {place:?}");

        let holds = |map: &OffscreenMap| {
            let shadow = map.world.shadow.as_ref().expect("a shadow map");
            shadow.cloth_depth().is_some()
        };
        let (_, writes) = place;
        assert_eq!(holds(&map), writes, "{what:?} at {place:?}");
        map.set_day_finish(None);
        let _ = map.render(SKY).expect("a frame");
        assert!(!holds(&map), "no finish");
    }
}
