//! The agents' bars over a finished frame.

use super::*;

/// A bar's picture, one colour.
const BAR: [u8; 3] = [40, 90, 200];

/// Puts one bar of [`BAR`] into the next frames, `half` to each side of
/// the view's middle, at `y`.
fn bar(map: &mut OffscreenMap, y: f32, half: f32) {
    use crate::agent_markers::{MarkerDraw, MarkerTexture, MarkerVertex};
    let [red, green, blue] = BAR;
    let image = [red, green, blue, 255].repeat(16);
    map.set_marker_image(MarkerTexture::Bar, 4, 4, &image)
        .expect("the image");
    let corner = |x: f32, z: f32| MarkerVertex {
        position: [x * half, y, -75.0 + z * half],
        ..MarkerVertex::default()
    };
    map.set_agent_markers(&[MarkerDraw {
        texture: MarkerTexture::Bar,
        argb: 0xFFFF_FFFF,
        vertices: &[
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ],
        indices: &[0, 1, 2, 0, 2, 3],
    }]);
}

/// The middle of a 128 by 96 frame, and a pixel beside the box in it.
fn middle_and_beside(pixels: &[u8]) -> [[u8; 3]; 2] {
    [[64, 48], [44, 48]].map(|at| pixel(pixels, at))
}

/// **Day and Night's finish does not cover the bars**: before a flame a
/// bar keeps its colour under the glow, the screen's light and the
/// grading, as it does with no finish, and under the grading at each
/// anti-aliasing and render scale. The frame around it is finished. A bar behind the box stays
/// hidden by it, and shows beside it.
///
/// Fails with: the bars drawn in the world's pass under a finish, their picture
/// not laid over the frame, no depth test in their pass.
#[test]
fn the_finish_does_not_cover_the_bars() {
    use crate::antialias::{AntiAlias, MsaaLevel};
    use crate::render_scale::RenderScale;
    let Some(device) = crate::gpu_tests::device_or_skip("bars over the finish") else {
        return;
    };
    let finishes = [
        ("none", None),
        ("the glow", Some(DayFinish { glow: 0.8, ..BARE })),
        (
            "the screen's light",
            Some(DayFinish {
                paint: Some([[1.0; 4], [0.0; 4], [10.0; 4]]),
                light: STRONG,
                ..BARE
            }),
        ),
        (
            "the grading",
            Some(DayFinish {
                grade: Some([0.5, 0.0, 0.0, 0.0]),
                ..BARE
            }),
        ),
    ];
    let modes = [
        (AntiAlias::None, RenderScale::Off),
        (AntiAlias::None, RenderScale::X50),
        (AntiAlias::None, RenderScale::X200),
        (AntiAlias::Fxaa, RenderScale::Off),
        (AntiAlias::Fxaa, RenderScale::X50),
        (AntiAlias::Msaa(MsaaLevel::X4), RenderScale::Off),
        (AntiAlias::Msaa(MsaaLevel::X4), RenderScale::X200),
    ];
    for mode in modes {
        // Every finish at the plain mode, the grading at the others.
        let every = mode == (AntiAlias::None, RenderScale::Off);
        for (name, finish) in (finishes.into_iter()).filter(|&(n, _)| every || n == "the grading") {
            let what = format!("{name} at {mode:?}");
            let mut map = box_scene_at(&device, [128, 96], mode, finish, |scene| {
                flame(scene, Some(-60.0));
            });
            let bare = frame(&mut map);
            assert!(
                map.world.marker_layer.is_none(),
                "{what}: no bar, no picture"
            );
            bar(&mut map, -200.0, 30.0);
            let before = frame(&mut map);
            assert_eq!(map.marker_stats().drawn, 1, "{what}");
            assert_eq!(map.world.marker_layer.is_some(), finish.is_some(), "{what}");
            let [middle, beside] = middle_and_beside(&before);
            assert!(alike(middle, BAR), "{what}: {middle:?} for {BAR:?}");
            let [_, bare_beside] = middle_and_beside(&bare);
            assert_eq!(beside, bare_beside, "{what}: beside the bar");
            bar(&mut map, 200.0, 110.0);
            let behind = frame(&mut map);
            let [middle, beside] = middle_and_beside(&behind);
            assert!(alike(beside, BAR), "{what}: {beside:?} beside the box");
            let [bare_middle, _] = middle_and_beside(&bare);
            assert_eq!(middle, bare_middle, "{what}: hidden by the box");
        }
    }
}

/// Puts `bars` into the next frames 200 before the box, each at a place in
/// the frame, -1 to 1 from its left and its top, and half as large as its
/// last says. `whole`: a card of no width that reaches past the eye has
/// their picture take the whole frame.
fn bars_at(map: &mut OffscreenMap, bars: &[[f32; 3]], whole: bool) {
    use crate::agent_markers::{MarkerDraw, MarkerTexture, MarkerVertex};
    let high = 400.0 * (crate::scene::tests::framing().fov_y_radians / 2.0).tan();
    let corners = |&[x, z, half]: &[f32; 3]| {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(dx, dz)| MarkerVertex {
            position: [
                (x + dx * half) * high * 4.0 / 3.0,
                -200.0,
                -75.0 + (z + dz * half) * high,
            ],
            uv0: [dx, dz].map(|v: f32| v.max(0.0)),
            uv1: [dx, dz].map(|v: f32| v.max(0.0)),
        })
    };
    let cards: Vec<_> = bars.iter().map(corners).collect();
    let draw = |vertices, indices| MarkerDraw {
        texture: MarkerTexture::Bar,
        argb: 0xFFFF_FFFF,
        vertices,
        indices,
    };
    let mut draws: Vec<_> = (cards.iter())
        .map(|card| draw(card, &[0, 1, 2, 0, 2, 3]))
        .collect();
    let line = [-900.0, -200.0].map(|y| MarkerVertex {
        position: [0.0, y, -75.0],
        ..MarkerVertex::default()
    });
    if whole {
        draws.push(draw(&line, &[0, 1, 1]));
    }
    map.set_agent_markers(&draws);
}

/// **The bars' picture kept to where they are gives the frame that a whole
/// one gives**, to the byte, at each anti-aliasing and render scale: in the
/// middle, cut by the frame's edges, apart, and small after large. A bar
/// off the frame or behind the eye makes no picture.
///
/// Fails with: `CLEARED` 0, no pixel more round the markers, the scissor in the
/// picture's pixels, or rounded down.
#[test]
fn the_bars_rectangle_gives_the_whole_frame_s_picture() {
    use crate::antialias::{AntiAlias, MsaaLevel};
    use crate::render_scale::RenderScale;
    let Some(device) = crate::gpu_tests::device_or_skip("the bars' rectangle") else {
        return;
    };
    let finish = DayFinish {
        grade: Some([0.5, 0.0, 0.0, 0.0]),
        glow: 0.8,
        ..BARE
    };
    let frames: [&[[f32; 3]]; 9] = [
        &[[0.0, 0.0, 0.6]],
        &[[0.013, -0.021, 0.17]],
        &[[-0.97, 0.3, 0.11]],
        &[[0.4, -1.02, 0.09]],
        &[[1.01, 0.98, 0.13]],
        &[[-0.61, -0.52, 0.071], [0.33, 0.47, 0.053]],
        &[[0.507, 0.303, 0.022]],
        &[[-0.2, 0.1, 0.08], [1.6, 0.1, 0.08]],
        &[[0.137, -0.411, 0.043]],
    ];
    // Half of it see-through, and no two texels alike.
    let image: Vec<u8> = (0_u8..16)
        .flat_map(|i| {
            [
                250 - 9 * i,
                20 + 13 * i,
                90 + 5 * i,
                [255, 140][usize::from(i % 2)],
            ]
        })
        .collect();
    for (mode, scale) in [
        (AntiAlias::None, RenderScale::Off),
        (AntiAlias::None, RenderScale::X50),
        (AntiAlias::None, RenderScale::X75),
        (AntiAlias::None, RenderScale::X150),
        (AntiAlias::None, RenderScale::X200),
        (AntiAlias::Fxaa, RenderScale::Off),
        (AntiAlias::Msaa(MsaaLevel::X4), RenderScale::Off),
        (AntiAlias::Msaa(MsaaLevel::X4), RenderScale::X50),
        (AntiAlias::Msaa(MsaaLevel::X4), RenderScale::X200),
    ] {
        let scene = || {
            let mut map = box_scene_at(&device, [131, 97], (mode, scale), Some(finish), |scene| {
                flame(scene, Some(-60.0));
            });
            map.set_marker_image(crate::agent_markers::MarkerTexture::Bar, 4, 4, &image)
                .expect("the image");
            map
        };
        let (mut kept, mut whole) = (scene(), scene());
        let bare = frame(&mut kept);
        for away in [[1.4, 0.0, 0.2], [0.0, -1.5, 0.3]] {
            bars_at(&mut kept, &[away], false);
            assert!(frame(&mut kept) == bare, "{mode:?}");
            assert!(kept.world.marker_layer.is_none(), "{away:?}: no picture");
        }
        for bars in frames {
            bars_at(&mut kept, bars, false);
            bars_at(&mut whole, bars, true);
            let [got, want] = [&mut kept, &mut whole].map(frame);
            let differ = got.iter().zip(&want).filter(|(a, b)| a != b).count();
            assert_eq!(differ, 0, "{bars:?} at {mode:?}, {scale:?}");
            assert!(got != bare, "{bars:?} at {mode:?}, {scale:?}: it shows");
        }
    }
}

/// **What the game draws last still covers the bars** under a finish:
/// its post grey, and the death's tint, as with no finish.
///
/// Fails with: no grey in `marker_layer.frag`, no tint handed to its pass.
#[test]
fn the_grey_and_the_death_tint_cover_the_bars_over_a_finish() {
    let Some(device) = crate::gpu_tests::device_or_skip("the tint over the bars") else {
        return;
    };
    let glow = DayFinish { glow: 0.8, ..BARE };
    let death = crate::post::PostTint {
        saturation: 0.0,
        colour: [0.0; 4],
    };
    for (grey, tint) in [
        (Some(64), None),
        (None, Some(death)),
        (Some(160), Some(death)),
    ] {
        let [plain, finished] = [None, Some(glow)].map(|finish| {
            let mut map = box_scene(&device, finish, |scene| flame(scene, Some(-60.0)));
            map.set_post_grey(grey);
            map.set_post_tint(tint);
            bar(&mut map, -200.0, 30.0);
            middle_and_beside(&frame(&mut map))[0]
        });
        let what = format!("grey {grey:?}, tint {tint:?}");
        assert!(!alike(plain, BAR), "{what}: {plain:?}");
        assert!(alike(plain, finished), "{what}: {plain:?}, {finished:?}");
    }
}
