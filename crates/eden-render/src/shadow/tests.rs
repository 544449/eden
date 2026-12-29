//! The mode switch and the light-box fit: pure arithmetic, no device.
//!
//! The camera is the viewer's own spelling (`map_frame::frame_views`): the
//! matrix built with the eye at the origin, the eye beside it, the client's
//! near/far pair, and the eye far from the world origin as on a retail map.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    // Grid indices.
    clippy::integer_division,
    // The texel size and radius must be EXACTLY equal across camera moves: an
    // epsilon would let the grid drift, which is the defect under test.
    clippy::float_cmp
)]

use super::{
    fit::WideLight, fit_sun_box, settings::ShadowMode, settings::ShadowSettings,
    uniform::ShadowFrame, uniform::ShadowUniform,
};
use crate::{camera, terrain::pass::CameraRelative};

/// A view on map 113021, as `EDEN_CAMERA` (focus, yaw, pitch, distance).
const FOCUS: [f32; 3] = [-13_204.718, -6_231.337, -1_283.126_3];
/// A game sun: `(cos a, 0, sin a)`, travelling down (+Z is down).
const SUN: [f32; 3] = [0.6, 0.0, 0.8];
const FOV_Y: f32 = std::f32::consts::FRAC_PI_6;
const ASPECT: f32 = 16.0 / 9.0;

/// The eye on an orbit round `FOCUS`: yaw about world up (-Z), pitch above.
fn eye_at(yaw: f32, pitch: f32, distance: f32) -> [f32; 3] {
    [
        FOCUS[0] + distance * pitch.cos() * yaw.cos(),
        FOCUS[1] + distance * pitch.cos() * yaw.sin(),
        FOCUS[2] - distance * pitch.sin(),
    ]
}

/// `CameraRelative` for an eye looking at `target`, the viewer's way.
fn camera_for(eye: [f32; 3], target: [f32; 3]) -> CameraRelative {
    let toward = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
    let [near, far] = camera::CLIENT_NEAR_FAR;
    let cam = camera::camera([0.0; 3], toward, [0.0, 0.0, -1.0], FOV_Y, ASPECT, near, far)
        .expect("a camera");
    let flat = cam.to_col_major_array();
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (column, chunk) in view_proj.iter_mut().zip(flat.as_chunks::<4>().0.iter()) {
        column.copy_from_slice(chunk);
    }
    CameraRelative::new(view_proj, eye)
}

fn fit(camera: &CameraRelative) -> ShadowFrame {
    fit_sun_box(camera, camera::CLIENT_Z_NEAR, SUN, &ShadowSettings::SHIPPED).expect("a fitted box")
}

/// The slice corners rebuilt independently of the fit: from the field of view
/// and aspect directly.
fn slice_corners(eye: [f32; 3], target: [f32; 3], near: f32, far: f32) -> Vec<[f32; 3]> {
    let norm = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let fwd = norm([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let right = norm(cross([0.0, 0.0, -1.0], fwd));
    let up = cross(fwd, right);
    let th = (FOV_Y * 0.5).tan();
    let mut out = Vec::new();
    for d in [near, far] {
        let hh = d * th;
        let hw = hh * ASPECT;
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            out.push([
                eye[0] + fwd[0] * d + right[0] * sx * hw + up[0] * sy * hh,
                eye[1] + fwd[1] * d + right[1] * sx * hw + up[1] * sy * hh,
                eye[2] + fwd[2] * d + right[2] * sx * hw + up[2] * sy * hh,
            ]);
        }
    }
    out
}

#[test]
fn the_mode_parses_three_words_and_defaults_to_dynamic() {
    assert_eq!(ShadowMode::parse("dynamic"), Ok(ShadowMode::Dynamic));
    assert_eq!(ShadowMode::parse(" Baked\n"), Ok(ShadowMode::Baked));
    assert_eq!(ShadowMode::parse("OFF"), Ok(ShadowMode::Off));
    assert!(ShadowMode::parse("on").is_err());
    assert!(ShadowMode::parse("").is_err());
    assert_eq!(ShadowMode::default(), ShadowMode::Dynamic);
    // The shader's words, exact: `game_shadow_mode_is` matches within 0.5.
    assert_eq!(ShadowMode::Off.code(), 0.0);
    assert_eq!(ShadowMode::Dynamic.code(), 1.0);
    assert_eq!(ShadowMode::Baked.code(), 2.0);
}

/// The shader's mode constants are `ShadowMode::code`'s. Fails when a GLSL
/// constant moves off its code (BAKED read as DYNAMIC: the bake dropped offline
/// unseen). It reads the checked-in include.
#[test]
fn the_glsl_mode_codes_match() {
    let glsl = include_str!("../../shaders/shadow_sample.glsl");
    for (name, mode) in [
        ("GAME_SHADOW_OFF", ShadowMode::Off),
        ("GAME_SHADOW_BAKED", ShadowMode::Baked),
    ] {
        let line = format!("const float {name} = {:.1};", mode.code());
        assert!(glsl.contains(&line), "{line}");
    }
}

/// std140: the shader's four `mat4`s, 4 + 4 + 5 `vec4`s, the contact mask's `mat4` + 2 `vec4`s.
#[test]
fn the_receiver_block_is_four_mat4s_and_thirteen_vec4s() {
    assert_eq!(std::mem::size_of::<ShadowUniform>(), 576);
    assert_eq!(std::mem::offset_of!(ShadowUniform, contact_vp), 464);
    assert_eq!(std::mem::offset_of!(ShadowUniform, origin), 256);
    assert_eq!(std::mem::offset_of!(ShadowUniform, split), 320);
    assert_eq!(std::mem::offset_of!(ShadowUniform, cam), 384);
    assert_eq!(std::mem::offset_of!(ShadowUniform, origin_mode), 416);
    assert_eq!(std::mem::offset_of!(ShadowUniform, params), 432);
    assert_eq!(std::mem::offset_of!(ShadowUniform, params2), 448);
}

/// Every receiver the box claims lies inside it: the eight corners of the
/// view slice project into `[-1, 1]²` and depth `[0, 1]`. Fails on a box fitted
/// to the wrong eye, a radius from the near corners, or a transposed matrix.
/// The corners are rebuilt from the field of view, not by the fit.
#[test]
fn the_view_slice_lies_inside_the_box() {
    let eye = eye_at(5.498_788_4, 0.325_001_06, 1536.0);
    let frame = fit(&camera_for(eye, FOCUS));
    let settings = ShadowSettings::SHIPPED;
    for corner in slice_corners(eye, FOCUS, camera::CLIENT_Z_NEAR, settings.distance) {
        let p = frame.project(corner);
        assert!(
            p[0].abs() <= 1.0 && p[1].abs() <= 1.0,
            "corner {corner:?} lands at {p:?}, outside the box"
        );
        assert!((0.0..=1.0).contains(&p[2]), "corner depth {}", p[2]);
    }
    // The box is the sphere: ~5354 at 6000 coverage with the game's 1.308 fov;
    // narrower here at the viewer's pi/6.
    assert!(
        frame.radius > 3000.0 && frame.radius < 6000.0,
        "{}",
        frame.radius
    );
}

/// A caster standing between the sun and the view, up to `pull` out, is
/// inside the depth range; one past it is clipped. Fails when the pull is
/// applied on the far side, or not at all.
#[test]
fn casters_toward_the_sun_are_kept_as_far_as_the_pull() {
    let eye = eye_at(5.498_788_4, 0.325_001_06, 1536.0);
    let frame = fit(&camera_for(eye, FOCUS));
    let l = frame.axes[2];
    let pull = ShadowSettings::SHIPPED.pull;
    // The point of the view sphere nearest the sun, then out along -l.
    let near_side = |extra: f32| {
        let back = frame.radius + extra;
        [
            frame.origin[0] - l[0] * back,
            frame.origin[1] - l[1] * back,
            frame.origin[2] - l[2] * back,
        ]
    };
    let kept = frame.project(near_side(pull * 0.99));
    assert!(
        kept[2] >= 0.0 && kept[2] < 0.01,
        "kept caster depth {}",
        kept[2]
    );
    let clipped = frame.project(near_side(pull * 1.01));
    assert!(
        clipped[2] < 0.0,
        "a caster past the pull must clip: {}",
        clipped[2]
    );
    assert!(frame.overlaps(near_side(pull * 0.5), near_side(pull * 0.5)));
    assert!(!frame.overlaps(near_side(pull * 1.2), near_side(pull * 1.1)));
}

/// **Pancaking.** With [`ShadowSettings::pancake`] the cull
/// keeps a caster however far toward the sun it stands (its depth is clamped
/// onto the near plane), still not one beside the box or behind it. Fails when
/// the pull still bounds the near side, or when the far side or the lateral
/// limits are dropped with it.
#[test]
fn a_pancaked_box_keeps_casters_past_the_pull() {
    let eye = eye_at(5.498_788_4, 0.325_001_06, 1536.0);
    let camera = camera_for(eye, FOCUS);
    let settings = ShadowSettings {
        pancake: true,
        ..ShadowSettings::SHIPPED
    };
    let frame = fit_sun_box(&camera, camera::CLIENT_Z_NEAR, SUN, &settings).expect("a box");
    let l = frame.axes[2];
    let right = frame.axes[0];
    let along = |toward: f32, side: f32| {
        [
            frame.origin[0] + l[0] * toward + right[0] * side,
            frame.origin[1] + l[1] * toward + right[1] * side,
            frame.origin[2] + l[2] * toward + right[2] * side,
        ]
    };
    let far_out = -(frame.radius + settings.pull * 5.0);
    assert!(frame.overlaps(along(far_out, 0.0), along(far_out, 0.0)));
    let beside = frame.radius * 1.5;
    assert!(!frame.overlaps(along(far_out, beside), along(far_out, beside)));
    let behind = frame.radius * 1.5;
    assert!(!frame.overlaps(along(behind, 0.0), along(behind, 0.0)));
}

/// **Texel snapping.** Walking the eye by amounts that are not whole texels,
/// a fixed world point keeps its sub-texel position in the map -- the box
/// moves in whole texels only, so shadows do not swim. Fails without the
/// `floor` snap: the fraction then moves with the eye.
#[test]
fn a_still_point_keeps_its_texel_phase_as_the_camera_walks() {
    let settings = ShadowSettings::SHIPPED;
    let size = settings.size as f32;
    let point = [FOCUS[0] + 211.3, FOCUS[1] - 97.7, FOCUS[2] + 12.0];
    let phase = |frame: &ShadowFrame| {
        let p = frame.project(point);
        let px = (p[0] * 0.5 + 0.5) * size;
        let py = (p[1] * 0.5 + 0.5) * size;
        [px - px.floor(), py - py.floor()]
    };
    let eye = eye_at(5.498_788_4, 0.325_001_06, 1536.0);
    let base = fit(&camera_for(eye, FOCUS));
    let want = phase(&base);
    let mut moved_box = 0;
    for step in [0.37_f32, 1.9, 13.1, 77.7, 403.3] {
        let delta = [step, -step * 0.61, step * 0.13];
        let eye2 = [eye[0] + delta[0], eye[1] + delta[1], eye[2] + delta[2]];
        let target2 = [
            FOCUS[0] + delta[0],
            FOCUS[1] + delta[1],
            FOCUS[2] + delta[2],
        ];
        let frame = fit(&camera_for(eye2, target2));
        assert_eq!(frame.texel_world, base.texel_world, "texel size moved");
        if frame.origin != base.origin {
            moved_box += 1;
        }
        let got = phase(&frame);
        for axis in 0..2 {
            let d = (got[axis] - want[axis]).abs();
            let d = d.min(1.0 - d);
            assert!(
                d < 0.02,
                "step {step}: axis {axis} phase {} vs {} -- the box moved by a fraction of a texel",
                got[axis],
                want[axis]
            );
        }
    }
    assert!(
        moved_box >= 3,
        "the box must follow the camera ({moved_box})"
    );
}

/// Turning the camera changes neither the box size nor the texel size: the
/// sphere depends on the frustum's shape alone. Fails on a radius from the
/// corners' light-space extent.
#[test]
fn turning_the_camera_keeps_the_texel_size() {
    let base = fit(&camera_for(eye_at(0.0, 0.3, 1536.0), FOCUS));
    for yaw in [0.4_f32, 1.3, 2.9, 4.4, 5.9] {
        for pitch in [0.1_f32, 0.35, 0.8] {
            let frame = fit(&camera_for(eye_at(yaw, pitch, 1536.0), FOCUS));
            assert_eq!(frame.radius, base.radius, "yaw {yaw} pitch {pitch}");
            assert_eq!(frame.texel_world, base.texel_world);
        }
    }
}

/// An upward sun is flipped to travel down, and a zero sun fits nothing.
#[test]
fn an_upward_sun_is_flipped_and_a_zero_sun_fits_nothing() {
    let camera = camera_for(eye_at(1.0, 0.4, 1536.0), FOCUS);
    let settings = ShadowSettings::SHIPPED;
    let down = fit_sun_box(&camera, 46.875, [0.6, 0.0, 0.8], &settings);
    let up = fit_sun_box(&camera, 46.875, [-0.6, 0.0, -0.8], &settings);
    assert_eq!(down, up);
    assert!(fit_sun_box(&camera, 46.875, [0.0; 3], &settings).is_none());
}

/// Culling: a box in the view overlaps, one far to the side does not, one
/// behind the view's far side does not.
#[test]
fn the_overlap_test_keeps_the_view_and_drops_the_rest() {
    let frame = fit(&camera_for(eye_at(1.0, 0.4, 1536.0), FOCUS));
    let at = |p: [f32; 3], half: f32| {
        (
            [p[0] - half, p[1] - half, p[2] - half],
            [p[0] + half, p[1] + half, p[2] + half],
        )
    };
    let (lo, hi) = at(FOCUS, 50.0);
    assert!(frame.overlaps(lo, hi));
    let r = frame.radius * 1.5;
    let side = frame.axes[0];
    let (lo, hi) = at(
        [
            frame.origin[0] + side[0] * r,
            frame.origin[1] + side[1] * r,
            frame.origin[2] + side[2] * r,
        ],
        50.0,
    );
    assert!(!frame.overlaps(lo, hi));
    let l = frame.axes[2];
    let (lo, hi) = at(
        [
            frame.origin[0] + l[0] * r,
            frame.origin[1] + l[1] * r,
            frame.origin[2] + l[2] * r,
        ],
        50.0,
    );
    assert!(!frame.overlaps(lo, hi));
}

/// The cascades of a view from `eye`, as the frame fits them.
fn cascades_from(eye: [f32; 3]) -> Vec<super::fit::Cascade> {
    let settings = ShadowSettings {
        pancake: true,
        ..ShadowSettings::SHIPPED
    };
    let camera = camera_for(eye, FOCUS);
    let light = (SUN, &mut super::SunGrid::default());
    super::fit::fit_cascades(&camera, camera::CLIENT_Z_NEAR, light, &settings)
        .expect("cascades")
        .1
}

/// **No visible shadow is lost.** Whatever stands between the sun and a point
/// the view shades from a cascade is kept in that cascade, however far toward
/// the sun; the last cascade also shades what its box holds past its slice.
/// Fails when the last cascade's reach is 1.
#[test]
fn a_caster_over_a_visible_point_is_kept() {
    let mut past_the_last = 0;
    for (yaw, pitch) in [(0.0, 0.3), (1.0, 0.05), (2.6, 1.2), (4.4, 0.6), (5.9, 0.1)] {
        let eye = eye_at(yaw, pitch, 1536.0);
        let mut near = camera::CLIENT_Z_NEAR;
        let cascades = cascades_from(eye);
        for (c, cascade) in cascades.iter().enumerate() {
            let last = c + 1 == cascades.len();
            let far = if last { 12_000.0 } else { cascade.far };
            let corners = slice_corners(eye, FOCUS, near, far);
            let l = cascade.frame.axes[2];
            for step in 0..6 * 6 * 9 {
                let t = [step % 6, step / 6 % 6].map(|v| v as f32 / 5.0);
                let d = (step / 36) as f32 / 8.0;
                let point: [f32; 3] = std::array::from_fn(|k| {
                    let side = |at: usize| {
                        let row = |a: f32, b: f32| a + (b - a) * t[0];
                        let low = row(corners[at][k], corners[at + 1][k]);
                        let high = row(corners[at + 2][k], corners[at + 3][k]);
                        low + (high - low) * t[1]
                    };
                    side(0) + (side(4) - side(0)) * d
                });
                let p = cascade.frame.project(point);
                if p[0].abs() > 1.0 || p[1].abs() > 1.0 || !(0.0..1.0).contains(&p[2]) {
                    continue;
                }
                past_the_last += usize::from(last && d > 0.6);
                for back in [0.0, 400.0, 3000.0, 20_000.0] {
                    let caster: [f32; 3] = std::array::from_fn(|k| point[k] - l[k] * back);
                    assert!(
                        cascade.frame.overlaps(caster, caster),
                        "cascade {c}, yaw {yaw}, pitch {pitch}: {point:?} lost its caster {back} up"
                    );
                }
            }
            near = cascade.band;
        }
    }
    assert!(past_the_last > 0, "no point past the last slice was tried");
}

/// A place in view keeps its texel to a fraction while the sun goes on in small
/// steps and the camera walks, and the grid does not spin, also where the sun
/// passes the world's Y. A sun that stands leaves the boxes a new grid gives.
///
/// Fails when `pivots` is never set, or set to the box's centre and not its
/// `origin`, or with the first axes at each step.
#[test]
fn a_sun_that_goes_on_does_not_drag_the_texels() {
    let settings = ShadowSettings::SHIPPED;
    let mut grid = super::SunGrid::default();
    // From the world's Y a little to one side, over it to the other.
    let sun = |step: u16| {
        let angle = 0.35 - f32::from(step) / 4096.0;
        [0.05, angle.cos(), angle.sin()]
    };
    let mut before: Option<Vec<super::Cascade>> = None;
    for step in 0..400_u16 {
        let mut eye = eye_at(1.0, 0.4, 1536.0);
        let walked = f32::from(step) * 0.37;
        eye[0] += walked;
        let focus = [FOCUS[0] + walked, FOCUS[1], FOCUS[2]];
        let camera = camera_for(eye, focus);
        let fitted = |grid: &mut super::SunGrid| {
            let light = (sun(step), grid);
            super::fit_cascades(&camera, camera::CLIENT_Z_NEAR, light, &settings)
                .expect("cascades")
                .1
        };
        let now = fitted(&mut grid);
        assert_eq!(now, fitted(&mut grid), "{step}: the sun stands");
        for (c, (a, b)) in before.iter().flatten().zip(&now).enumerate() {
            // A place near the box's middle, in texels of either grid.
            let place = a.frame.origin;
            let texels = |frame: &super::ShadowFrame| {
                let half = f64::from(frame.radius) / f64::from(frame.texel_world);
                let at = frame.project(place);
                [f64::from(at[0]) * half, f64::from(at[1]) * half]
            };
            for (a, b) in texels(&a.frame).into_iter().zip(texels(&b.frame)) {
                let shift = b - a - (b - a).round();
                assert!(shift.abs() < 0.1, "{step}, cascade {c}: {shift} texels");
            }
            let [_, up, _] = a.frame.axes;
            let [right, ..] = b.frame.axes;
            let spin: f32 = up.iter().zip(right).map(|(a, b)| a * b).sum();
            assert!(spin.abs() < 1e-5, "{step}: the grid spins by {spin}");
        }
        before = Some(now);
    }
}

/// The part of a cascade's box out of view takes no casters: of the places
/// across each inner cascade's box, well under the whole are kept. Fails with
/// `seen: None`.
#[test]
fn casters_whose_shadow_stays_out_of_view_are_dropped() {
    let cascades = cascades_from(eye_at(1.0, 0.4, 1536.0));
    for (c, cascade) in cascades.iter().take(3).enumerate() {
        let frame = &cascade.frame;
        let mut kept = 0;
        for at in 0..19 * 19 {
            let [x, y] = [at % 19, at / 19].map(|v| (v as f32 / 9.0 - 1.0) * frame.radius);
            let place: [f32; 3] = std::array::from_fn(|k| {
                frame.origin[k] + frame.axes[0][k] * x + frame.axes[1][k] * y
            });
            kept += u32::from(frame.overlaps(place, place));
        }
        assert!((20..240).contains(&kept), "cascade {c}: {kept} of 361 kept");
    }
}

/// A prop's folded matrix puts a model-local vertex where the receiver's
/// world expression puts the same vertex.
#[test]
fn a_models_folded_matrix_agrees_with_the_receiver() {
    let frame = fit(&camera_for(eye_at(1.0, 0.4, 1536.0), FOCUS));
    let t = [FOCUS[0] + 120.0, FOCUS[1] - 40.0, FOCUS[2] + 5.0];
    let (s, c) = 0.7_f32.sin_cos();
    let model = [
        [c, s, 0.0, 0.0],
        [-s, c, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [t[0], t[1], t[2], 1.0],
    ];
    let local = [30.0_f32, -12.0, 7.5];
    let world = [
        c * local[0] - s * local[1] + t[0],
        s * local[0] + c * local[1] + t[1],
        local[2] + t[2],
    ];
    let want = frame.project(world);
    let m = WideLight::of(&frame).model_matrix(model);
    let got: Vec<f32> = (0..3)
        .map(|r| m[0][r] * local[0] + m[1][r] * local[1] + m[2][r] * local[2] + m[3][r])
        .collect();
    for axis in 0..3 {
        assert!(
            (got[axis] - want[axis]).abs() < 1e-5,
            "axis {axis}: {} vs {}",
            got[axis],
            want[axis]
        );
    }
}

/// **The caster's constant bias moves a D16 caster as far as a D32 one**, not
/// ~256x as far: Vulkan's unit is `2^-16` on `D16_UNORM` and at most `2^-24`
/// on `D32_SFLOAT` (depths in `[0.5, 1)`). Fails when the tuned 300 passes
/// through unscaled on the D16 fallback (~50-70 world units over the box,
/// props' shadows detached). The `-24` / `-16` exponents are spelled out on
/// purpose: they pin Vulkan's units independently of `resources`' constants.
#[test]
fn the_d16_fallback_scales_the_constant_bias_to_d32s_offset() {
    use vulkano::format::Format;

    use super::resources::caster_constant_bias;

    let bias = ShadowSettings::SHIPPED.depth_bias;
    let d32 = caster_constant_bias(Format::D32_SFLOAT, bias) * 2.0_f32.powi(-24);
    let d16 = caster_constant_bias(Format::D16_UNORM, bias) * 2.0_f32.powi(-16);
    assert!((d16 - d32).abs() <= d32 * 1e-6, "D16 {d16} vs D32 {d32}");
    assert_eq!(caster_constant_bias(Format::D32_SFLOAT, bias), bias);
}

/// The Options row's side reaches the settings; an unknown value
/// is 4096 (adversarial: a non-power, a size above the cap, padding, empty).
#[test]
fn the_shadow_size_switch_takes_2048_or_falls_back_to_4096() {
    use super::settings::ShadowSettings;
    assert_eq!(ShadowSettings::size_from_text(Some("2048")), 2048);
    assert_eq!(ShadowSettings::size_from_text(Some(" 2048\n")), 2048);
    assert_eq!(ShadowSettings::size_from_text(Some("4096")), 4096);
    for bad in ["3000", "8192", "1024", "", "big", "-2048"] {
        assert_eq!(ShadowSettings::size_from_text(Some(bad)), 4096, "{bad:?}");
    }
    assert_eq!(ShadowSettings::size_from_text(None), 4096);
    assert_eq!(
        super::settings::SIZES[0],
        ShadowSettings::SHIPPED.size,
        "the default first"
    );
}

/// **`EDEN_AO_HALF=1` halves the AO extent; anything else keeps
/// it whole** (the AO at the prepass's extent).
/// Fails on a scale read on any truthy text (`yes` halving), or on an odd
/// frame's last row or column left with no AO texel (the extent rounded down).
#[test]
fn the_ao_half_switch_halves_the_ao_extent_and_only_on_1() {
    use super::contact::{ao_extent, ao_scale_from_text};
    assert_eq!(ao_scale_from_text(Some("1")), 2);
    assert_eq!(ao_scale_from_text(Some(" 1\n")), 2);
    for off in ["0", "", "yes", "2", "true"] {
        assert_eq!(ao_scale_from_text(Some(off)), 1, "{off:?}");
    }
    assert_eq!(ao_scale_from_text(None), 1);
    assert_eq!(ao_extent([3440, 1369], 1), [3440, 1369]);
    assert_eq!(ao_extent([3440, 1369], 2), [1720, 685]);
}

/// Low shader detail in the env probe's cube:
/// the probe's faces bind a copy of the frame's block without the leaf
/// tint, the main receiver keeps it. Fixture: a dynamic map, a block whose
/// every `params2` lane and `params` differ, written as a frame writes it;
/// a placeholder receiver (no faces' copy) hands its faces its own block.
///
/// Fails when `for_faces` keeps `uniform`: the faces read the tint.
#[test]
fn the_probe_faces_bind_the_block_without_the_leaf_tint() {
    let Some(device) = crate::gpu_tests::device_or_skip("the probe faces' shadow block") else {
        return;
    };
    let map = super::ShadowMap::new(&device, ShadowMode::Dynamic, ShadowSettings::SHIPPED)
        .expect("a dynamic map");
    let mut block = ShadowUniform::inactive(ShadowMode::Dynamic);
    block.params = [3.0, 0.5, 1.0e-4, 0.8];
    block.params2 = [4.0, 0.25, super::uniform::TRANSMIT_COLOURED, 1.5];
    map.write_uniform(&block).expect("write the block");
    let main = map.receiver();
    let read = |r: &super::receiver::ShadowReceiver| *r.uniform.read().expect("read the block");
    assert_eq!(read(&main), block, "the main receiver keeps the tint");
    let faces = read(&main.for_faces());
    assert_eq!(
        faces.params2,
        [4.0, 0.25, 0.0, 1.5],
        "the faces' block, untinted"
    );
    assert_eq!(
        ShadowUniform {
            params2: block.params2,
            ..faces
        },
        block,
        "the rest as the frame's"
    );

    let placeholder = super::receiver::ShadowReceiver::placeholder(&device).expect("a placeholder");
    assert!(placeholder.faces_uniform.is_none());
    assert_eq!(read(&placeholder.for_faces()), read(&placeholder));
}

/// The pass runs for the AO in every mode, and
/// marches contact shadows only with cascades and `EDEN_CONTACT`; a baked
/// or shadowless map holds the prepass while the AO is on.
///
/// Fails on the old gate (the pass only with cascades and `EDEN_CONTACT`: the
/// AO reached nothing under baked or no shadows).
#[test]
fn the_ao_prepass_runs_without_cascades_or_contact_shadows() {
    use super::frame::contact_plan;
    assert_eq!(contact_plan(true, true, true), (true, true));
    assert_eq!(contact_plan(true, true, false), (true, true));
    assert_eq!(
        contact_plan(false, true, true),
        (true, false),
        "baked: the AO"
    );
    assert_eq!(
        contact_plan(true, false, true),
        (true, false),
        "EDEN_CONTACT=0"
    );
    assert_eq!(contact_plan(false, true, false), (false, false));
    assert_eq!(contact_plan(true, false, false), (false, false));
    let Some(device) = crate::gpu_tests::device_or_skip("a baked map's prepass") else {
        return;
    };
    for mode in [ShadowMode::Baked, ShadowMode::Off] {
        let map = super::ShadowMap::new(&device, mode, ShadowSettings::SHIPPED).expect("a map");
        assert_eq!(
            map.contact.is_some(),
            super::contact::ao_enabled(),
            "{mode:?} holds the prepass while the AO is on"
        );
    }
}

/// Dropping the occlusion map while a frame still
/// reads the receivers' block ("map the surface uniform failed") succeeds, owes
/// the OFF block to the next record, and puts the depth layer the binding was
/// built over back on every surface slot (their sampler compares). Fixture: a
/// dynamic map (its contact mask is a colour image), the occlusion map on, the
/// block read-locked as an in-flight frame holds it.
///
/// Fails when OFF is written inside `set_occlusion` (`Err`), or with the
/// contact mask on the slots (not the rest view, and not a depth format).
#[test]
fn dropping_the_occlusion_map_under_a_frame_in_flight_keeps_the_slots_depth() {
    let Some(device) = crate::gpu_tests::device_or_skip("dropping the occlusion map") else {
        return;
    };
    let mut map = super::ShadowMap::new(&device, ShadowMode::Dynamic, ShadowSettings::SHIPPED)
        .expect("a dynamic map");
    assert!(map.contact.is_some(), "the fixture holds the contact mask");
    assert!(map.set_occlusion(true).expect("the occlusion map"));
    let held = map.receiver();
    let in_flight = held
        .surface
        .uniform
        .read()
        .expect("a frame reads the block");
    assert!(
        map.set_occlusion(false).expect("dropped under the frame"),
        "the map went"
    );
    drop(in_flight);
    assert!(map.surface_off_owed, "the OFF block waits for the record");
    let surface = &map.receiver.surface;
    let rest = &surface.rest;
    for (slot, view) in [
        ("fine", &surface.map),
        ("coarse", &surface.coarse),
        ("fine canopy", &surface.canopy[0]),
        ("coarse canopy", &surface.canopy[1]),
    ] {
        assert!(
            std::sync::Arc::ptr_eq(view, rest),
            "the {slot} slot is back on the rest view"
        );
        assert!(
            view.format()
                .aspects()
                .intersects(vulkano::image::ImageAspects::DEPTH),
            "the {slot} slot is depth, under its compare sampler"
        );
    }
    assert!(!surface.on, "the passes leave their surface pipelines");
}

/// The last cascade's layer is kept only while asked, only for its time, and
/// only while the view stays where it serves; a kept frame hands the receivers
/// the box the layer was drawn with. Fails when `serves` is always true: the
/// turned view keeps it.
#[test]
fn the_far_layer_is_kept_for_a_moment_while_it_serves() {
    use std::time::{Duration, Instant};
    let Some(device) = crate::gpu_tests::device_or_skip("the kept far cascade") else {
        return;
    };
    let mut map = super::ShadowMap::new(&device, ShadowMode::Dynamic, ShadowSettings::SHIPPED)
        .expect("a dynamic map");
    let draw = |map: &mut super::ShadowMap, eye: [f32; 3]| {
        let mut builder = vulkano::command_buffer::AutoCommandBufferBuilder::primary(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            vulkano::command_buffer::CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a builder");
        map.update(&camera_for(eye, FOCUS), SUN).expect("a fit");
        map.record(&mut builder, None, &[]).expect("a record");
        (map.far_kept, *map.cascades.last().expect("cascades"))
    };
    let eye = eye_at(1.0, 0.4, 1536.0);
    let step = [eye[0] + 20.0, eye[1], eye[2]];
    let _ = draw(&mut map, eye);
    assert!(!draw(&mut map, eye).0, "not asked");
    map.set_keep_far(true);
    let (_, drawn) = draw(&mut map, eye);
    // The clock is held: the layer counts as just drawn.
    let held = Some((Instant::now() + Duration::from_secs(3600), drawn));
    map.far_drawn = held;
    assert_eq!(draw(&mut map, step), (true, drawn), "a step on");
    map.far_drawn = held;
    assert!(!draw(&mut map, eye_at(1.3, 0.4, 1536.0)).0, "a turn");
    let old = Instant::now().checked_sub(super::FAR_KEPT_FOR);
    map.far_drawn = Some((old.expect("a clock past its start"), drawn));
    assert!(!draw(&mut map, eye).0, "its time is over");
}

/// `beyond_agent_cut`'s zip form gives the index form's verdicts (the
/// sphere distance `|centre - eye| - radius` against the cut).
#[test]
fn the_agent_cut_keeps_the_sphere_test() {
    #[allow(clippy::manual_midpoint, reason = "the former spelling, the reference")]
    let indexed = |eye: [f32; 3], (min, max): ([f32; 3], [f32; 3]), cut: f32| {
        let centre = [0, 1, 2].map(|k| (min[k] + max[k]) * 0.5);
        let half = [0, 1, 2].map(|k| (max[k] - min[k]) * 0.5);
        let radius = half.iter().map(|h| h * h).sum::<f32>().sqrt();
        let distance = [0, 1, 2]
            .map(|k| centre[k] - eye[k])
            .iter()
            .map(|d| d * d)
            .sum::<f32>()
            .sqrt();
        distance - radius > cut
    };
    let boxes = [
        ([-50.0, -50.0, -200.0], [50.0, 50.0, 0.0]),
        (
            [FOCUS[0] - 30.0, FOCUS[1] - 30.0, FOCUS[2] - 120.0],
            [FOCUS[0] + 30.0, FOCUS[1] + 30.0, FOCUS[2]],
        ),
        ([1_000.0, 2_000.0, -10.0], [1_000.0, 2_000.0, -10.0]),
    ];
    let eyes = [
        [0.0, 0.0, -100.0],
        FOCUS,
        eye_at(0.7, 0.5, 900.0),
        [5_000.0, -3_000.0, -400.0],
    ];
    for (min, max) in boxes {
        for eye in eyes {
            for cut in [0.0, 150.0, 1_000.0, 2_500.0, 20_000.0] {
                assert_eq!(
                    super::cull::beyond_agent_cut(eye, (min, max), cut),
                    indexed(eye, (min, max), cut),
                    "eye {eye:?} box {min:?}..{max:?} cut {cut}"
                );
            }
        }
    }
}

/// How far the caller's reach lets the shadows go.
const REACH: super::ShadowReach = super::ShadowReach {
    distance: 6000.0,
    last_distance: 10_000.0,
    focus: FOCUS,
    agents: Some(900.0),
};

/// The caller's reach moves the end of the last cascade and nothing else;
/// without it every box is the settings' own, bit for bit, also after one.
/// With no strength left no box is fitted.
///
/// Fails when `fit_settings` drops the reach's last distance, or `update` its
/// test of the strength.
#[test]
fn the_callers_reach_moves_the_last_cascade_only() {
    let Some(device) = crate::gpu_tests::device_or_skip("the caller's reach") else {
        return;
    };
    let mut map = super::ShadowMap::new(&device, ShadowMode::Dynamic, ShadowSettings::SHIPPED)
        .expect("a dynamic map");
    let camera = camera_for(eye_at(1.0, 0.4, 1536.0), FOCUS);
    let own = super::fit_cascades(
        &camera,
        camera::CLIENT_Z_NEAR,
        (SUN, &mut super::SunGrid::default()),
        &ShadowSettings::SHIPPED,
    )
    .expect("cascades")
    .1;
    let mut fitted = |reach| {
        map.set_reach(reach);
        map.update(&camera, SUN).expect("a fit");
        map.cascades().to_vec()
    };
    assert_eq!(fitted(None), own);
    let far = fitted(Some(REACH));
    assert_eq!(far[..3], own[..3]);
    let (last, shipped) = (far[3].frame.radius, own[3].frame.radius);
    assert!(last > 1.5 * shipped, "{last} from {shipped}");
    assert_eq!(fitted(None), own);

    map.set_weather(super::ShadowWeather {
        strength_scale: 0.0,
        ..super::ShadowWeather::NONE
    });
    assert_eq!(map.update(&camera, SUN).expect("no fit"), None);
}

/// With the caller's reach living agents count from what the camera looks
/// at: the player casts however far the camera is, in every cascade, and an
/// agent beside the camera does not. Without it they count from the camera.
///
/// Fails when `ShadowMap::agent_cut` is always from the eye, `cascade_passes`
/// drops its test of the reach, or the cut is left out of `cut_plan_key`.
#[test]
fn the_player_casts_however_far_the_camera_is() {
    let Some(device) = crate::gpu_tests::device_or_skip("the agents' reach") else {
        return;
    };
    let mut map = super::ShadowMap::new(&device, ShadowMode::Dynamic, ShadowSettings::SHIPPED)
        .expect("a dynamic map");
    let body = |at: [f32; 3]| {
        let [x, y, z] = at;
        ([x - 30.0, y - 30.0, z - 120.0], [x + 30.0, y + 30.0, z])
    };
    let eye = eye_at(1.0, 0.4, 3000.0);
    let own = map.agent_cut(eye).expect("a cut by default");
    assert!(own.drops(body(FOCUS)) && !own.drops(body(eye)));
    map.set_reach(Some(REACH));
    let day = map.agent_cut(eye).expect("the caller's");
    assert!(!day.drops(body(FOCUS)) && day.drops(body(eye)));
    map.set_reach(Some(super::ShadowReach {
        agents: None,
        ..REACH
    }));
    let none = map.agent_cut(eye).expect("the caller's");
    assert!(none.drops(body(FOCUS)), "no agent casts");

    let key = |cut| super::transmit::cut_plan_key(&[], (eye, cut), 7);
    let keys = [key(None), key(Some(own)), key(Some(day)), key(Some(none))];
    for (i, a) in keys.iter().enumerate() {
        assert!(keys.iter().skip(i + 1).all(|b| a != b), "{i}: {keys:?}");
    }

    // A last cascade that starts beyond the settings' own cut.
    let open = |map: &mut super::ShadowMap, reach| {
        map.set_reach(reach);
        map.update(&camera_for(eye, FOCUS), SUN).expect("a fit");
        let passes = map.cascade_passes();
        passes.iter().filter(|pass| pass.agents).count()
    };
    let wide = super::ShadowReach {
        distance: 12_000.0,
        ..REACH
    };
    assert_eq!(open(&mut map, Some(wide)), 4);
    map.settings.distance = 12_000.0;
    assert_eq!(open(&mut map, None), 3);
}

/// The weather and the caller's reach outlive a rebuild in another mode or
/// size, and the characters' own shadows are asked for where none casts here.
///
/// Fails when `replace_shadow` drops the reach, or `agents_cast` its test of
/// it.
#[test]
fn a_rebuilt_map_keeps_its_reach() {
    use crate::WorldFrame as _;
    let framing = crate::SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: FOV_Y,
    };
    let rig = crate::light::rig_uniform();
    let map = crate::offscreen_map::OffscreenMap::headless([16, 16], framing, rig);
    let mut map = match map {
        Ok(map) => map,
        Err(error) => {
            assert!(
                crate::gpu_tests::device_or_skip("a rebuilt map").is_none(),
                "{error}"
            );
            return;
        }
    };
    let weather = super::ShadowWeather {
        strength_scale: 0.5,
        pcf_spacing: 2.0,
    };
    map.set_shadow_weather(weather);
    map.set_shadow_reach(Some(REACH));
    for (mode, size) in [
        (ShadowMode::Baked, 4096),
        (ShadowMode::Dynamic, 2048),
        (ShadowMode::Dynamic, 4096),
    ] {
        map.set_shadow_map(mode, size).expect("a rebuilt map");
        assert_eq!(map.shadow_map(), Some((mode, size)));
        let shadow = map.world_layer().shadow.as_ref().expect("a map");
        assert_eq!((shadow.weather(), shadow.reach()), (weather, Some(REACH)));
        assert_eq!(map.agents_cast(), mode == ShadowMode::Dynamic);
    }
    map.set_shadow_reach(Some(super::ShadowReach {
        agents: None,
        ..REACH
    }));
    assert!(!map.agents_cast(), "the game's own come back");
    map.set_shadow_reach(None);
    assert!(map.agents_cast());
}

/// With no shadow map only the scene side
/// runs, its count and its error passed through (the worker path needs a
/// device: the offscreen picture tests cover it).
#[test]
fn prepare_beside_shadow_without_a_shadow_is_the_scene_side() {
    let asked = super::pipelines::prepare_beside_shadow(None, None, None, || Ok(3));
    assert!(matches!(asked, Ok(3)));
    let failed = super::pipelines::prepare_beside_shadow(None, None, None, || {
        Err(crate::error::RenderError::Vulkan {
            context: "test",
            source: std::io::Error::other("no").into(),
        })
    });
    assert!(failed.is_err());
}

/// The clear: a box's light clip rect holds every corner of the box as
/// the light projects it, and no more than the corners' own bounds.
#[test]
fn a_boxs_clip_rect_is_its_projected_corners() {
    let frame = fit(&camera_for(eye_at(1.0, 0.4, 1536.0), FOCUS));
    let min = [FOCUS[0] - 40.0, FOCUS[1] + 10.0, FOCUS[2] - 300.0];
    let max = [FOCUS[0] + 25.0, FOCUS[1] + 90.0, FOCUS[2] + 4.0];
    let rect = WideLight::of(&frame).clip_rect(min, max);
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    for i in 0..8 {
        let corner = [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ];
        let p = frame.project(corner);
        for a in 0..2 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    for a in 0..2 {
        assert!(
            (rect[a] as f32 - lo[a]).abs() < 1e-5,
            "min {a}: {rect:?} vs {lo:?}"
        );
        assert!(
            (rect[a + 2] as f32 - hi[a]).abs() < 1e-5,
            "max {a}: {rect:?} vs {hi:?}"
        );
    }
}

/// The clear: a clip rect becomes the tile's texels with the margin,
/// clipped to the tile; one wholly outside is none.
#[test]
fn a_clip_rect_maps_to_its_tile_texels() {
    use super::transmit::TexelRect;
    use vulkano::pipeline::graphics::viewport::Viewport;
    // Tile 1 of a 2x 4096 atlas: x from 4096.
    let tile = Viewport {
        offset: [4096.0, 0.0],
        extent: [4096.0, 4096.0],
        depth_range: 0.0..=1.0,
    };
    let rect = TexelRect::of_clip([-0.5, 0.0, 0.25, 0.5], &tile, 2).expect("inside");
    assert_eq!(rect.min, [4096 + 1024 - 2, 2048 - 2]);
    assert_eq!(rect.max, [4096 + 2560 + 2, 3072 + 2]);
    let edge = TexelRect::of_clip([-3.0, -3.0, -0.999_999, 3.0], &tile, 2).expect("at the edge");
    assert_eq!(edge.min, [4096, 0]);
    assert_eq!(edge.max, [4096 + 3, 4096]);
    assert_eq!(TexelRect::of_clip([1.5, -1.0, 2.0, 1.0], &tile, 0), None);
    assert_eq!(
        TexelRect::of_viewport(&tile),
        Some(TexelRect {
            min: [4096, 0],
            max: [8192, 4096]
        })
    );
}

/// The clear: a tile clears what it draws now and what it drew before;
/// a tile drawn before and not now is cleared once, then left alone.
#[test]
fn a_tile_clears_its_drawn_and_its_earlier_texels() {
    use super::transmit::{TexelRect, tile_areas};
    #[expect(clippy::unnecessary_wraps, reason = "the tile areas are `Option`s")]
    fn r(x0: u32, y0: u32, x1: u32, y1: u32) -> Option<TexelRect> {
        Some(TexelRect {
            min: [x0, y0],
            max: [x1, y1],
        })
    }
    // The first frame: every tile still whole-dirty.
    let mut dirty = [
        r(0, 0, 8, 8),
        r(8, 0, 16, 8),
        r(0, 8, 8, 16),
        r(8, 8, 16, 16),
    ];
    let areas = tile_areas(&[r(1, 1, 3, 3), None, None, None], &mut dirty);
    assert_eq!(
        areas,
        [
            r(0, 0, 8, 8),
            r(8, 0, 16, 8),
            r(0, 8, 8, 16),
            r(8, 8, 16, 16)
        ]
    );
    assert_eq!(dirty, [r(1, 1, 3, 3), None, None, None]);
    // The caster moved: the old rect and the new one.
    let areas = tile_areas(&[r(4, 2, 6, 5), None, None, None], &mut dirty);
    assert_eq!(areas, [r(1, 1, 6, 5), None, None, None]);
    // Gone: its rect cleared once more, then nothing.
    let areas = tile_areas(&[None; 4], &mut dirty);
    assert_eq!(areas, [r(4, 2, 6, 5), None, None, None]);
    assert_eq!(tile_areas(&[None; 4], &mut dirty), [None; 4]);
}
