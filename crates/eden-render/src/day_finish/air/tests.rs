//! The haze, the rays and the fogs in front of them against GWToolbox's
//! formulas and the frame's own, worked out here on the CPU.

#![allow(
    clippy::many_single_char_names,
    clippy::suboptimal_flops,
    reason = "the source's formulas, term for term"
)]

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::ClearColorImageInfo,
    format::Format,
    image::{Image, ImageCreateInfo, ImageUsage, view::ImageView},
    memory::allocator::AllocationCreateInfo,
};

use super::{AirUniform, AirView, DAY_AIR_CONSTANTS, in_picture};
use crate::camera::Camera;
use crate::day_finish::DayFinish;
use crate::day_finish::tests::{
    FAR, FOV, NEAR, Texel, apart, brightness, half_sky, looked, looking, painted, seen, shot_over,
    shot_with, smooth, texels,
};
use crate::device::RenderDevice;
use crate::gpu_tests::device_or_skip;
use crate::offscreen::OffscreenTarget;
use crate::point_lights::{PointLight, PointLightUniform, PointLights, no_lights};
use crate::render_scale::{FinishInputs, RenderScale};
use crate::shadow::contact::ContactFrame;
use crate::terrain::pass::CameraRelative;

/// The depth of `half_sky`'s ground.
const GROUND: f32 = 200.0 / 255.0;

type Constants = [[f32; 4]; DAY_AIR_CONSTANTS];

/// How deep `half_sky`'s ground lies under [`looking`]'s projection.
fn ground_depth() -> f32 {
    let far = FAR / (FAR - NEAR);
    NEAR * far / (far - GROUND)
}

/// The point `deep` units deep at the uv `[u, v]`, Z up, from the camera's own
/// axes.
fn place(view: &Camera, [u, v]: [f32; 2], deep: f32) -> [f32; 3] {
    let half = (FOV / 2.0).tan();
    let [[rx, ry, rz, _], [ux, uy, uz, _], [ax, ay, az, _]] = view.view_rows();
    let (x, y) = ((2.0 * u - 1.0) * half, (1.0 - 2.0 * v) * half);
    [
        (ax + x * rx + y * ux) * deep,
        (ay + x * ry + y * uy) * deep,
        -(az + x * rz + y * uz) * deep,
    ]
}

fn length([x, y, z]: [f32; 3]) -> f32 {
    (x * x + y * y + z * z).sqrt()
}

fn mix3(a: Texel, b: Texel, t: f32) -> Texel {
    let ([ar, ag, ab], [br, bg, bb]) = (a, b);
    [ar + (br - ar) * t, ag + (bg - ag) * t, ab + (bb - ab) * t]
}

/// `c + (1 - c) * hue * share`.
fn lit(c: Texel, hue: Texel, share: f32) -> Texel {
    let ([r, g, b], [hr, hg, hb]) = (c, hue);
    let open = |v: f32| 1.0 - v.clamp(0.0, 1.0);
    [
        r + open(r) * hr * share,
        g + open(g) * hg * share,
        b + open(b) * hb * share,
    ]
}

/// The source's `applyHaze`.
fn hazed(c: Texel, place: [f32; 3], air: &Constants) -> Texel {
    let [
        [lx, ly, lz, visible],
        [warmth, night, cover, haze],
        [dr, dg, db, thick],
        [nr, ng, nb, far_share],
        [moon, ..],
    ] = *air;
    let dist = length(place);
    let [x, y, height] = place;
    let (rx, ry, rz) = (x / dist, y / dist, height / dist);
    let valley = 1.0 + 0.22 * (1.0 - smooth(-800.0, 400.0, height));
    let far_air = 1.0 - (-(dist - 420.0).max(0.0) * 0.000_39 * valley).exp2();
    let low_air = 1.0 - 0.67 * smooth(0.03, 0.52, rz.abs());
    let floor_mist = 1.0 - smooth(0.02, 0.38, (rz + 0.043).abs());
    let lower = smooth(530.0, 3800.0, dist) * valley * floor_mist * 0.62;
    let toward = (rx * lx + ry * ly + rz * lz).clamp(0.0, 1.0);
    let backlight = ((toward - 1.0) * 6.5).exp2() * visible * (1.0 - 0.72 * cover);
    let evening = mix3(
        [0.676, 0.32, 0.646],
        [1.0, 0.617, 0.348],
        (toward * toward * visible + 0.26 * backlight).clamp(0.0, 1.0),
    );
    let moonlit = (1.82 * moon).clamp(0.0, 1.0) * (0.35 + 0.65 * backlight);
    let mist_night = [
        nr + 0.060 * moonlit,
        ng + 0.119 * moonlit,
        nb + 0.121 * moonlit,
    ];
    let scattered = mix3(mix3([dr, dg, db], evening, warmth), mist_night, night);
    let veil = lower * (0.34 + 0.24 * night + 0.19 * warmth) + far_air * low_air * far_share;
    let amount = (haze * thick * veil * (0.93 + 0.47 * backlight)).clamp(0.0, 1.0);
    mix3(c, scattered, amount * smooth(0.0, 0.09, brightness(c)))
}

/// The source's `lightShafts` over a picture whose left half is sky.
fn rayed(
    c: Texel,
    at: [f32; 2],
    place: [f32; 3],
    air: &Constants,
    [lu, lv, width, _]: [f32; 4],
) -> Texel {
    let [[lx, ly, lz, _], [warmth, ..], _, _, [_, moon, glow, gain]] = *air;
    let sky_at = |u: f32| if u < 0.5 { 1.0 } else { 0.0 };
    let [u, _] = at;
    let sky = sky_at(u);
    let dist = length(place);
    let [x, y, z] = place;
    let toward = (x * lx + y * ly + z * lz) / dist;
    if toward < 0.6 {
        return c;
    }
    assert!((0.1..0.9).contains(&lv), "the light is well inside");
    let open = 0.2 * (3.0 * sky_at(lu) + sky_at(lu + width) + sky_at(lu - width));
    if open <= 0.0 {
        return c;
    }
    let free = (0..10_u8)
        .map(|i| {
            let t = (f32::from(i) + 0.5) / 10.0;
            sky_at(lu + (u - lu) * (t * (0.44 + 0.56 * t))) * (1.5 - t)
        })
        .sum::<f32>()
        * 0.1;
    let r2 = (1.0 - toward * toward).max(0.000_01);
    let r = r2.sqrt();
    let silhouettes = (4.0 * free * (1.0 - free)).clamp(0.0, 1.0);
    let fade = f32::max(sky, smooth(140.0, 3100.0, dist) * 0.77);
    let fan = smooth(0.008, 0.075, r) * (1.0 - smooth(0.18, 0.625, r));
    let mut scattering =
        gain * open.sqrt() * fade * fan * free * (0.135 + 0.11 * warmth + 0.62 * silhouettes);
    scattering +=
        gain * open * fade * (0.28 + 0.30 * moon + 0.21 * warmth) * free * (-r2 * 25.0).exp2();
    let hue = mix3(
        mix3([1.0, 0.946, 0.72], [1.0, 0.645, 0.292], warmth),
        [0.24, 0.65, 1.0],
        moon,
    );
    let c = lit(c, hue, scattering.clamp(0.0, 1.0));
    let glow = glow
        * (gain * 1.65).clamp(0.0, 1.0)
        * open
        * free
        * fade
        * (0.64 * (-r2 * 35.0).exp2() + 0.36 * (-r2 * 180.0).exp2())
        * (0.10 + 0.90 * sky);
    lit(c, [0.88, 0.77, 0.49], glow)
}

/// What `seen`'s fogs put in front of `place`, `deep` along the view, and how
/// much of it they leave: the map's as `terrain.vert` has it, over it the
/// weather's of one density everywhere, as `fog.frag` has it.
fn veil(seen: &AirView, place: [f32; 3], deep: f32) -> (Texel, f32) {
    let [[scale, offset, per, top], [r, g, b, _]] = seen.map_fog;
    let ([_, _, eye], [x, y, height]) = (seen.camera.camera_pos, place);
    let mut clear = deep * scale + offset;
    if per > 0.0 {
        let above = top - (eye - height) * per;
        clear = clear.min(above).max(1.0 - deep * 0.5 * per);
    }
    let clear = clear.clamp(0.0, 1.0);
    let Some(
        [
            _,
            [density, ..],
            [cr, cg, cb, key],
            to_sun,
            [sr, sg, sb, _],
            _,
        ],
    ) = seen.air_fog
    else {
        return ([r, g, b].map(|v| v * (1.0 - clear)), clear);
    };
    let dist = length(place);
    let left = (-density * dist).exp();
    let [sx, sy, sz, _] = to_sun;
    let toward = ((x * sx + y * sy - height * sz) / dist).max(0.0);
    let glow = key * 0.35 * toward.powi(8);
    let light = |map: f32, colour: f32, sun: f32| {
        map * (1.0 - clear) * left + (colour * (0.7 + 0.3 * key) + sun * glow) * (1.0 - left)
    };
    (
        [light(r, cr, sr), light(g, cg, sg), light(b, cb, sb)],
        clear * left,
    )
}

/// Toward the uv `at` of `view`'s picture, Z up.
fn toward(view: &Camera, at: [f32; 2]) -> [f32; 4] {
    let point = place(view, at, 1.0);
    let far = length(point);
    let [x, y, z] = point.map(|v| v / far);
    [x, y, z, 1.0]
}

/// A paint that leaves every colour as it is.
const NO_PAINT: [[f32; 4]; 3] = [[1.0; 4], [0.0; 4], [1.0; 4]];

fn finish(paint: [[f32; 4]; 3], air: Constants) -> DayFinish {
    DayFinish {
        sharpen: 0.0,
        grade: None,
        paint: Some(paint),
        air: Some(air),
        glow: 0.0,
        light: 0.0,
    }
}

/// Every pixel's uv.
fn places() -> impl Iterator<Item = [f32; 2]> {
    let side = |i: u16| (f32::from(i) + 0.5) / 32.0;
    (0..32).flat_map(move |y| (0..32).map(move |x| [side(x), side(y)]))
}

/// The light stands where a pixel looks at it, at the size its angle has
/// there, and its rays go as it leaves the picture; behind the camera it has
/// none.
///
/// Fails without the test of `ahead`, or with the light's height unturned.
#[test]
fn a_light_behind_the_camera_has_no_rays() {
    for look in [[1.0, 0.0, 0.0], [0.6, 0.7, 0.4], [0.6, -0.7, -0.4]] {
        let view = looking(look);
        let view_proj = view.view_projection().cols;
        for at in [[0.5, 0.5], [0.2, 0.7], [0.9, 0.4]] {
            let [x, y, z, _] = toward(&view, at);
            let ([u, v, width, height], share) =
                in_picture([x, y, z, 1.0], &view_proj).expect("in front");
            let [want_u, want_v] = at;
            assert!(
                (u - want_u).abs() < 1e-4 && (v - want_v).abs() < 1e-4,
                "{u} {v} for {at:?}"
            );
            assert!(share > 0.999, "inside: {share}");
            // The picture is square, and so is the light in it.
            assert!((width - height).abs() < 1e-6 && width > 0.0);
            assert_eq!(in_picture([-x, -y, -z, 1.0], &view_proj), None, "behind");
        }
        let share = |u: f32| in_picture(toward(&view, [u, 0.5]), &view_proj).map(|(_, s)| s);
        assert!(
            share(0.0275).is_some_and(|s| (s - 0.5).abs() < 0.01),
            "at the edge"
        );
        assert!(share(-0.1).is_some_and(|s| s <= 0.0), "outside");
        let ([_, _, width, _], _) =
            in_picture(toward(&view, [0.5; 2]), &view_proj).expect("in front");
        // Half the picture is `tan(FOV / 2)` wide at a depth of 1.
        let want = 0.0055 / (FOV / 2.0).tan();
        assert!((width - want).abs() < 1e-5, "{width}");
    }
}

/// Where the weather's fog is drawn as a volume its own beams are the only
/// ones; the haze stays. The other fog leaves the rays, and a frame without
/// one still has its eye, for the map's height haze.
///
/// Fails with `volume` always false in the gain.
#[test]
fn a_fog_volume_has_rays_of_its_own() {
    let view = looking([1.0, 0.0, 0.0]);
    let constants = [
        toward(&view, [0.4, 0.4]),
        [0.0, 0.0, 0.0, 0.3],
        [0.5; 4],
        [0.2; 4],
        [0.0, 0.0, 0.3, 0.8],
    ];
    let fog = |kind: f32| {
        let air = [0.001, 0.002, 50.0, 0.7];
        let to_sun = [0.0, 0.0, -1.0, 4.0];
        [
            [1.0, 2.0, 3.0, kind],
            air,
            [0.5; 4],
            to_sun,
            [0.6; 4],
            [5.0, 6.0, 0.1, 9.0],
        ]
    };
    let block = |air_fog| {
        let mut through = seen(&view, 0.7);
        through.camera.camera_pos = [1.0, 2.0, 3.0];
        through.air_fog = air_fog;
        AirUniform::new(Some(constants), &through)
    };
    let gain = |block: &AirUniform| {
        let [_, _, _, _, [_, _, _, gain]] = block.constants;
        gain
    };
    let reach = |block: &AirUniform| {
        let [_, [_, _, _, reach]] = block.map_fog;
        reach
    };
    let clear = block(None);
    assert!((gain(&clear) - 0.8).abs() < 1e-6);
    let [eye, ..] = clear.fog;
    assert_eq!(eye, [1.0, 2.0, 3.0, 0.0], "off, at its eye");

    let thin = block(Some(fog(1.0)));
    assert!((gain(&thin) - 0.8).abs() < 1e-6);
    assert_eq!(thin.fog, fog(1.0), "its own terms");
    assert!(reach(&thin) >= 60_000.0, "as far as anything");

    let volume = block(Some(fog(2.4)));
    assert!(gain(&volume) <= 0.0, "the volume has its own");
    let [_, [_, _, _, haze], ..] = volume.constants;
    assert!((haze - 0.3).abs() < 1e-6);
    let [_, [_, _, _, noise], ..] = volume.fog;
    assert!((reach(&volume) - crate::fog::volume::FAR).abs() < 1.0 && noise <= 0.0);
}

/// The ground has the source's haze, by day, at dusk and under the moon; the
/// sky beside it changes in no byte.
///
/// Fails when any constant of `haze` in `day_air.glsl` changes, the view's
/// height is unturned, or the haze is on the sky.
#[test]
fn the_haze_is_the_sources() {
    let Some(device) = device_or_skip("the haze") else {
        return;
    };
    let plain = texels(&shot_over(&device, RenderScale::Off, (None, None), None));
    for look in [[1.0, 0.0, 0.05], [0.3, 0.9, 0.35]] {
        let view = looking(look);
        let light = toward(&view, [0.7, 0.2]);
        for (hour, moon) in [
            ([0.0, 0.0, 0.2, 0.9], 0.0),
            ([0.9, 0.0, 0.0, 0.8], 0.0),
            ([0.0, 1.0, 0.5, 1.0], 0.4),
        ] {
            let air = [
                light,
                hour,
                [0.53, 0.83, 0.76, 0.9],
                [0.05, 0.35, 0.69, 0.30],
                [moon, 0.0, 0.0, 0.0],
            ];
            let got = texels(&shot_over(
                &device,
                RenderScale::Off,
                (Some(finish(NO_PAINT, air)), None),
                Some(half_sky(&device, 32, seen(&view, 1.0))),
            ));
            let deep = ground_depth();
            let want: Vec<Texel> = plain
                .iter()
                .zip(places())
                .map(|(&c, at)| {
                    let [u, _] = at;
                    if u < 0.5 {
                        return c;
                    }
                    looked(c, ([0.0; 3], 1.0), NO_PAINT, |c| {
                        hazed(c, place(&view, at, deep), &air)
                    })
                })
                .collect();
            let off = apart(&got, &want);
            assert!(off <= 1.01, "{look:?} {hour:?}: {off} off");
            assert!(apart(&got, &plain) > 8.0, "{look:?} {hour:?}: no haze");
        }
    }
}

/// The paint and the haze change what stands behind the fogs, not the fogs:
/// the map's by depth and by height, the weather's over it, and both. Where
/// one of them covers all, as on the sky beside it, nothing changes, so no
/// seam stands between a hill and the sky.
///
/// Fails with `veil_of` without its light, without the weather, without the
/// height haze, or with the eye's height unturned.
#[test]
fn mist_is_not_tinted_twice() {
    let Some(device) = device_or_skip("the finish in the fog") else {
        return;
    };
    let view = looking([1.0, 0.0, 0.05]);
    let air = [
        toward(&view, [0.7, 0.2]),
        [0.9, 0.2, 0.0, 1.0],
        [0.1, 0.2, 0.9, 1.0],
        [0.0, 0.0, 0.0, 0.8],
        [0.0; 4],
    ];
    let dusk = [
        [0.95, 0.80, 0.65, 0.95],
        [0.3, 0.9, 0.2, 1.0],
        [1.0, 1.1, 1.2, 0.0],
    ];
    let plain = texels(&shot_over(&device, RenderScale::Off, (None, None), None));
    let deep = ground_depth();
    // The same density at every height, and no noise in it.
    let weather = |density: f32| {
        [
            [0.0, 0.0, 0.0, 1.0],
            [density, 0.001, -1e6, 0.0],
            [0.30, 0.35, 0.42, 0.6],
            [0.8, 0.0, -0.6, 0.0],
            [0.5, 0.4, 0.2, 0.0],
            [0.0, 0.0, 0.002, 0.0],
        ]
    };
    let none = [0.0, 1.0, 0.0, 0.0];
    // Half gone at the ground's depth.
    let by_depth = [-0.5 / deep, 1.0, 0.0, 0.0];
    let by_height = [-0.1 / deep, 1.0, 0.0006, 0.9];
    let nothing_left = [0.0, 0.0, 0.0, 0.0];
    for (operands, density, all_fog) in [
        (none, None, false),
        (none, Some(0.000_15), false),
        (by_depth, None, false),
        (by_height, None, false),
        (by_height, Some(0.000_1), false),
        (none, Some(1.0), true),
        (nothing_left, None, true),
    ] {
        let mut through = seen(&view, 1.0);
        through.camera.camera_pos = [100.0, -200.0, 300.0];
        through.map_fog = [operands, [0.35, 0.28, 0.50, 0.0]];
        through.air_fog = density.map(weather);
        let got = texels(&shot_over(
            &device,
            RenderScale::Off,
            (Some(finish(dusk, air)), None),
            Some(half_sky(&device, 32, through)),
        ));
        let want: Vec<Texel> = plain
            .iter()
            .zip(places())
            .map(|(&c, at)| {
                let [u, _] = at;
                if u < 0.5 {
                    return c;
                }
                let place = place(&view, at, deep);
                looked(c, veil(&through, place, deep), dusk, |c| {
                    hazed(c, place, &air)
                })
            })
            .collect();
        let off = apart(&got, &want);
        assert!(off <= 1.01, "{operands:?} {density:?}: {off} off");
        if all_fog {
            assert_eq!(got, plain, "{operands:?} {density:?}: all fog");
        } else {
            assert!(
                apart(&got, &plain) > 5.0,
                "{operands:?} {density:?}: no paint"
            );
        }
    }
}

/// The rays are the source's, over the sky and over the ground beside it; a
/// light behind the ground has none.
///
/// Fails when any constant of `rays` in `day_air.glsl` changes, with the
/// picture's own size for the depth's, or with no test of `open`.
#[test]
fn the_rays_come_past_what_stands_in_front() {
    let Some(device) = device_or_skip("the rays") else {
        return;
    };
    let view = looking([1.0, 0.0, -0.2]);
    let view_proj = view.view_projection().cols;
    let plain = texels(&shot_over(&device, RenderScale::Off, (None, None), None));
    // Every prepass size with the first light; reading it does not depend on
    // the light.
    let mut sizes = 3;
    for (at, warmth, moon, glow) in [
        ([0.30, 0.45], 0.0, 0.0, 0.3),
        ([0.42, 0.30], 0.9, 0.0, 1.0),
        ([0.35, 0.60], 0.0, 0.8, 0.0),
        ([0.75, 0.45], 0.0, 0.0, 0.3),
    ] {
        let light = toward(&view, at);
        let air = [
            light,
            [warmth, 0.0, 0.0, 0.0],
            [0.0; 4],
            [0.0; 4],
            [0.0, moon, glow, 0.9],
        ];
        let (disc, _) = in_picture(light, &view_proj).expect("in front");
        let want: Vec<Texel> = plain
            .iter()
            .zip(places())
            .map(|(&c, uv)| {
                let [u, _] = uv;
                let deep = if u < 0.5 { 60_000.0 } else { ground_depth() };
                rayed(c, uv, place(&view, uv, deep), &air, disc)
            })
            .collect();
        for drawn in [32, 64, 16].into_iter().take(sizes) {
            let got = texels(&shot_over(
                &device,
                RenderScale::Off,
                (Some(finish(NO_PAINT, air)), None),
                Some(half_sky(&device, drawn, seen(&view, 1.0))),
            ));
            let off = apart(&got, &want);
            assert!(off <= 1.01, "the light at {at:?}, {drawn} drawn: {off} off");
            let [u, _] = at;
            if u > 0.5 {
                assert_eq!(got, plain, "behind the ground");
            } else {
                assert!(apart(&got, &plain) > 20.0, "{at:?}: no rays");
            }
        }
        sizes = 1;
    }
}

/// What `light` gives of itself at `place`, by the distance alone.
fn fire_at(place: [f32; 3], light: &PointLight) -> Texel {
    let ([x, y, up], [lx, ly, lz]) = (place, light.position);
    let away = length([x - lx, y - ly, -up - lz]) / light.radius;
    let ratio = away * away;
    let edge = (1.0 - ratio).max(0.0);
    light.colour.map(|v| v * edge * edge / (1.0 + 16.0 * ratio))
}

/// `c` behind no fog, lit by `fire`: at night its colour comes back by the
/// fire's share of all light, up to what it keeps by day, and all a fire lights
/// has the source's haze.
fn beside_a_fire(
    c: Texel,
    fire: Texel,
    [[lr, lg, lb, keep], hour, [wr, wg, wb, by_day]]: [[f32; 4]; 3],
    haze: impl Fn(Texel) -> Texel,
) -> Texel {
    let ([r, g, b], [fr, fg, fb]) = (c, fire);
    let n = [r / lr, g / lg, b / lb];
    let [nr, ng, nb] = n;
    let brighter = [1.0 + fr / lr, 1.0 + fg / lg, 1.0 + fb / lb];
    let [mr, mg, mb] = brighter;
    let lamp = smooth(0.6, 2.0, (nr / wr).max(ng / wg).max(nb / wb));
    let still = smooth(0.6, 2.0, (nr / wr / mr).max(ng / wg / mg).max(nb / wb / mb));
    let share = brightness(fire) / brightness([fr + lr, fg + lg, fb + lb]);
    let [_, _, night, _] = hour;
    let keep = keep + (by_day - keep) * night * share;
    let lum = brightness(n);
    let [gr, gg, gb] = n.map(|v| lum + (v - lum) * keep);
    let painted = painted([gr * lr, gg * lg, gb * lb], lum, hour);
    let shown = mix3(c, painted, 1.0 - lamp);
    let ([pr, pg, pb], [hr, hg, hb], [sr, sg, sb]) = (haze(painted), haze(shown), shown);
    let out =
        |c: f32, p: f32, h: f32, s: f32| c + (p - c) * (1.0 - lamp) + (h - s) * (lamp - still);
    [out(r, pr, hr, sr), out(g, pg, hg, sg), out(b, pb, hb, sb)]
}

/// The contact mask of `half_sky`'s ground, `deep` along the view, of which the
/// shadows of fires leave `left`.
fn mask(device: &RenderDevice, deep: f32, left: f32) -> Arc<ImageView> {
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            format: Format::R16G16B16A16_SFLOAT,
            extent: [64, 64, 1],
            usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .expect("a mask");
    let target = OffscreenTarget::new(device, [32, 32]).expect("a target");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    let mut clear = ClearColorImageInfo::image(Arc::clone(&image));
    clear.clear_value = [1.0, deep, 1.0, left].into();
    builder.clear_color_image(clear).expect("a clear");
    target
        .begin(&mut builder, [0.0; 4])
        .expect("the pass begins");
    target.finish(builder).expect("the clear");
    ImageView::new_default(image).expect("a view")
}

/// The block of `lights` at night, `shadowed`: with a contact mask to ask.
fn night_block(
    device: &RenderDevice,
    camera: &CameraRelative,
    lights: Vec<PointLight>,
    shadowed: bool,
) -> Subbuffer<PointLightUniform> {
    let lights = PointLights {
        lights,
        night: 1.0,
        hour: Some([0.3; 3]),
        shadows: shadowed,
        ..PointLights::default()
    };
    let mut value = PointLightUniform::new(&lights, (camera, None), 1.0);
    if shadowed {
        let frame = ContactFrame {
            view_proj: camera.view_proj,
            extent: [32.0; 2],
            size: [32; 2],
            squeezed: false,
            ao: false,
        };
        value.shade(&frame, [0.0; 3]);
    }
    let held = no_lights(device).expect("a block");
    *held.write().expect("the block") = value;
    held
}

/// Ground in the light of a fire is no lamp: it goes behind the haze, and at
/// night its colour comes back by the fire's share of the light, never past
/// what it keeps by day. Out of the fire's
/// reach, in its shadow and with no fire listed not one byte is another; by
/// day only the haze is. A mask that shows another surface does not count.
///
/// Fails with `lamp` for `lamp_in_light`, `colour` left as the hour has it or
/// going to 1, no `mask.w`, or no test of the mask's depth.
#[test]
fn a_fires_ground_is_hazed_and_keeps_its_colour() {
    let Some(device) = device_or_skip("the fires in the finish") else {
        return;
    };
    let view = looking([1.0, 0.0, 0.05]);
    let deep = ground_depth();
    let [x, y, up] = place(&view, [0.72, 0.45], deep);
    let fire = PointLight {
        position: [x, y, -up],
        radius: 0.45 * deep,
        colour: [1.6, 0.8, 0.3],
        wrap: 0.4,
        share: 1.0,
        size: 0.0,
        narrow: false,
    };
    let through = seen(&view, 1.0);
    let camera = through.camera;
    let block = |lights, shadowed| night_block(&device, &camera, lights, shadowed);
    let night = [
        [0.29, 0.40, 0.53, 0.34],
        [0.0, 0.0, 1.0, 0.64],
        [1.0, 1.19, 1.36, 0.80],
    ];
    let noon = [[1.0; 4], [1.0, 0.0, 0.0, 0.64], [1.0; 4]];
    let plain = texels(&shot_over(&device, RenderScale::Off, (None, None), None));
    for (paint, dark) in [(night, 1.0), (noon, 0.0)] {
        let air = [
            toward(&view, [0.7, 0.2]),
            [0.0, dark, 0.2, 1.0],
            [0.53, 0.83, 0.76, 1.0],
            [0.05, 0.35, 0.69, 0.60],
            [0.4 * dark, 0.0, 0.0, 0.0],
        ];
        let shot = |fires| {
            let inputs = FinishInputs {
                depth: Some(half_sky(&device, 32, seen(&view, 1.0))),
                fires,
                ..FinishInputs::default()
            };
            shot_with(
                &device,
                RenderScale::Off,
                (Some(finish(paint, air)), None),
                inputs,
            )
        };
        let without = shot(None);
        assert_eq!(
            shot(Some((block(Vec::new(), false), None))),
            without,
            "an empty list"
        );
        let lit = shot(Some((block(vec![fire], false), None)));
        let want: Vec<Texel> = plain
            .iter()
            .zip(places())
            .map(|(&c, at)| {
                let [u, _] = at;
                if u < 0.5 {
                    return c;
                }
                let place = place(&view, at, deep);
                beside_a_fire(c, fire_at(place, &fire), paint, |c| hazed(c, place, &air))
            })
            .collect();
        let off = apart(&texels(&lit), &want);
        assert!(off <= 1.01, "night {dark}: {off} off");
        let changed = apart(&texels(&lit), &texels(&without));
        // By day only what is too bright for the hour takes more haze.
        let least = 3.0 + 5.0 * dark;
        assert!(changed > least, "night {dark}: only {changed} of 255");
        let mut beyond = 0;
        for ((lit, without), at) in lit.chunks(4).zip(without.chunks(4)).zip(places()) {
            let [r, _, _] = fire_at(place(&view, at, deep), &fire);
            if r <= 0.0 {
                assert_eq!(lit, without, "{at:?} is out of reach");
                beyond += 1;
            }
        }
        assert!(beyond > 600, "the sky and more: {beyond}");

        let behind = |depth, left| {
            let mask = mask(&device, depth, left);
            shot(Some((block(vec![fire], true), Some(mask))))
        };
        assert_eq!(behind(deep, 0.0), without, "in the fire's shadow");
        assert_eq!(behind(deep, 1.0), lit, "no shadow there");
        assert_eq!(behind(1.5 * deep, 0.0), lit, "another surface's");
    }
}
