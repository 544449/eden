//! The water against pixels drawn by GWToolbox's own shader: its text,
//! compiled as HLSL, behind the bindings of `day_water_test.frag`.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]

use std::sync::Arc;

use vulkano::buffer::BufferContents;
use vulkano::image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo};

use super::DayWater;
use crate::day_shot::{noise, shot};
use crate::device::RenderDevice;
use crate::gpu_tests::device_or_skip;
use crate::texture::linear_clamped_sampler;

/// `day_water_test.frag`'s uniforms.
#[derive(Clone, Copy, BufferContents)]
#[repr(C)]
struct Scene {
    water: DayWater,
    pattern: [f32; 4],
    absorption: [f32; 4],
    haze: [f32; 4],
    scales: [f32; 4],
    screen: [f32; 4],
    eye: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    ahead: [f32; 4],
}

/// An evening, all of it on.
const EVENING: DayWater = DayWater {
    drift: [0.127, 0.191, -0.254, 0.064],
    control: [0.76, 0.896, 0.46, 0.48],
    light: [0.48, -0.6, 0.64, 0.34],
    glint: [2.905, 2.254, 1.482, 0.0],
    incident: [0.681, 0.528, 0.347, 0.225],
    sky: [0.882, 0.743, 0.579, 0.34],
    cloud_colour: [0.639, 0.688, 0.803, 0.0],
    cloud_drift: [3.25, -1.5, 1.1, 0.245],
    cloud_frame: [0.8, -0.6, 0.72, 0.96],
    cloud_shape: [0.42, 4.0, 0.95, 1.0],
    steps: [[0.0, 0.0, 0.0, 1.0]; 2],
};

/// What a picture shows.
#[derive(Clone, Copy)]
struct Look {
    water: DayWater,
    /// Toward the middle, length 1, Z down; not straight down.
    ahead: [f32; 3],
    /// A pixel's width at distance 1.
    pixel: f32,
}

/// Where the sun is seen in the water.
const GLITTER: [f32; 3] = [0.48, -0.6, 0.64];

/// `look` from 300 units over the water.
fn draw(device: &RenderDevice, look: Look) -> Vec<[u8; 4]> {
    let [x, y, z] = look.ahead;
    let level = x.hypot(y);
    let scene = Scene {
        water: look.water,
        pattern: [0.8, 0.9, 1.0, 0.5],
        absorption: [0.9, 0.95, 1.0, 0.85],
        haze: [0.6, 0.5, 0.4, 0.9],
        scales: [0.002, 0.003, 0.06, 0.93],
        screen: [1.0 / 8.0, 1.0 / 6.0, 4.0 * look.pixel, 3.0 * look.pixel],
        eye: [1000.0, -2000.0, -300.0, 0.0],
        right: [-y / level, x / level, 0.0, 0.0],
        up: [x * z / level, y * z / level, -level, 0.0],
        ahead: [x, y, z, 0.0],
    };
    // Not the world's: that one is anisotropic, which every card does its own
    // way.
    let all_round = || {
        let info = SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            address_mode: [SamplerAddressMode::Repeat; 3],
            ..Default::default()
        };
        Sampler::new(Arc::clone(device.device()), info).expect("a sampler")
    };
    let clamped = || linear_clamped_sampler(device).expect("a sampler");
    // Ripples a quarter as high as they can be, a reflection that is not
    // white.
    let ripples = noise(3).into_iter().map(|v| 96 + v / 4).collect();
    let mirror = noise(5).into_iter().map(|v| v / 2).collect();
    let textures = [
        (ripples, all_round()),
        (mirror, clamped()),
        (noise(7), clamped()),
        (noise(11), all_round()),
        (noise(13), all_round()),
    ];
    let frag = include_bytes!("../../shaders/day_water_test.frag.spv");
    shot(
        device,
        [8, 6],
        ("day_water_test.frag", frag),
        scene,
        textures,
    )
    .expect("a picture")
}

/// A picture of 8 x 6 pixels, and the source's.
struct Case {
    look: Look,
    want: [[u32; 8]; 6],
}

/// The sun's glitter; a night with two steps in warm water; far water with
/// nothing but sky and clouds in it, low over the horizon; the glitter's
/// middle.
#[rustfmt::skip]
const CASES: [Case; 4] = [
    Case {
        look: Look { water: EVENING, ahead: GLITTER, pixel: 0.1 },
        want: [
            [0x2022_2b5a, 0x2a30_3b73, 0x2d2c_4267, 0x2c3e_4070, 0x3532_3462, 0x3755_3789, 0x3744_4293, 0x1a2b_2a5e],
            [0x517b_5f9e, 0x462e_4a83, 0x2f2a_214f, 0x3226_1b55, 0x2427_233f, 0x383f_4f83, 0x2636_3f65, 0x3d35_5676],
            [0x485a_2f7d, 0x3c3f_2975, 0x4d52_5890, 0x3538_4376, 0x3832_2e62, 0x3532_3b6f, 0x2e2c_345c, 0x3758_3c89],
            [0x2c44_2d61, 0x2334_3459, 0x3752_4688, 0x3339_3b6e, 0x4668_6e9d, 0x4b6b_6695, 0x2d38_306d, 0x1d1b_142c],
            [0x202b_1b55, 0x2937_3567, 0x413c_5b96, 0x2a3c_317f, 0x233f_3a87, 0x464e_5d97, 0x3e4e_5689, 0x242a_316c],
            [0x3840_419e, 0x4f49_56ac, 0x4236_409a, 0x3e66_55a8, 0x4748_4ba5, 0x3c46_7baf, 0x2d3f_4b94, 0x4463_44a2],
        ],
    },
    Case {
        look: Look {
            water: DayWater {
                control: [0.9, 1.2, 0.3, 0.9],
                glint: [1.06, 1.278, 1.452, 0.27],
                steps: [[1240.0, -2300.0, 5.0, 0.3], [1210.0, -2270.0, -8.0, 0.6]],
                ..EVENING
            },
            ahead: GLITTER,
            pixel: 0.03,
        },
        want: [
            [0x4b81_747e, 0x406a_6470, 0x293a_4b5d, 0x2435_466c, 0x2a33_386a, 0x2628_304d, 0x2d36_5072, 0x2f54_5f7e],
            [0x395a_5686, 0x436c_6f92, 0x3656_6b77, 0x3f5a_7876, 0x424a_637c, 0x354f_4762, 0x2a41_3a64, 0x2f4b_3f75],
            [0x2745_375f, 0x2545_415a, 0x1e31_393e, 0x263b_4f5b, 0x2833_3f4c, 0x2f42_4641, 0x303c_4c58, 0x363c_5d75],
            [0x3463_5570, 0x223a_4456, 0x1f3c_4055, 0x3853_5978, 0x3a4a_657b, 0x2e3f_4a6a, 0x263b_4369, 0x2430_4c67],
            [0x3664_6c86, 0x2f4b_5875, 0x2b41_4f70, 0x3a60_5881, 0x3462_7f92, 0x3165_7b9b, 0x275d_5992, 0x253f_4d87],
            [0x3958_8d94, 0x3148_6b75, 0x2c38_3f58, 0x2b50_5270, 0x2b6d_8689, 0x2a58_6b8d, 0x3b6b_7490, 0x2c4e_5585],
        ],
    },
    Case {
        look: Look {
            water: DayWater { sky: [0.882, 0.743, 0.579, 1.0], ..EVENING },
            ahead: [0.6, 0.793_73, 0.1],
            pixel: 0.02,
        },
        want: [
            [0x2b4b_3198, 0x3b4d_3889, 0x353c_4099, 0x363c_4387, 0x3743_3681, 0x3f36_5096, 0x3126_4185, 0x3330_358b],
            [0x3b4c_58a2, 0x3f50_57a0, 0x3d33_2e8a, 0x3f45_3583, 0x2e53_62a9, 0x506c_58b0, 0x3c3e_3989, 0x3539_468b],
            [0x506a_71c0, 0x3c4a_63c7, 0x3445_62c8, 0x4a4e_5fc1, 0x4f5e_5bc4, 0x4d4a_3bb4, 0x5360_76c3, 0x5b78_61bb],
            [0x738e_7dd4, 0x5951_6bc9, 0x4e64_47d8, 0x544a_3fc0, 0x5a85_49cf, 0x5f61_46c1, 0x4863_6bc2, 0x656a_67ca],
            [0x3e56_4798, 0x424a_57ae, 0x413c_42a3, 0x3a47_55a0, 0x2957_80bd, 0x405e_54a8, 0x474d_71b7, 0x3c2e_50a5],
            [0x4754_3c98, 0x2e4b_2d8c, 0x322b_3276, 0x2a45_4279, 0x4d49_69a0, 0x3a49_458b, 0x4760_509b, 0x3744_4d8b],
        ],
    },
    Case {
        look: Look { water: EVENING, ahead: GLITTER, pixel: 0.01 },
        want: [
            [0x2e30_3a60, 0x2d3c_4066, 0x3231_5671, 0x3b36_5477, 0x433c_5475, 0x4334_4567, 0x4839_3a5a, 0x4c45_3b4f],
            [0x2026_213e, 0x242a_3150, 0x2c2d_3c5b, 0x3333_3d5e, 0x342e_3959, 0x342f_2f4c, 0x433c_313c, 0x5b4c_3b3b],
            [0x282e_2e3f, 0x3033_324c, 0x3735_3555, 0x3b33_3356, 0x382e_2d4d, 0x352c_2b41, 0x382e_2c38, 0x342d_2933],
            [0x2833_3250, 0x373a_395f, 0x4a43_3671, 0x5140_3573, 0x4b3c_3b68, 0x473c_3a5d, 0x3c33_3755, 0x332c_334f],
            [0x2a3e_3961, 0x3745_406e, 0x4545_4578, 0x4e4b_4a81, 0x5046_5283, 0x493f_4b7b, 0x413a_4a74, 0x3f33_446e],
            [0x2d3c_3b68, 0x3744_4272, 0x4049_4d7b, 0x4754_5683, 0x534e_658a, 0x4d4e_718f, 0x4744_6a89, 0x4245_5984],
        ],
    },
];

/// Fails when the third ripples' height, the glitter's 900, the fold's place,
/// the clouds' matrix, the shore's two texels, the steps' ring or the glow
/// changes.
#[test]
fn the_water_is_gwtoolboxs() {
    let Some(device) = device_or_skip("the day's water") else {
        return;
    };
    for (index, case) in CASES.iter().enumerate() {
        let got = draw(&device, case.look);
        let mut off = 0;
        for (&[r, g, b, a], want) in got.iter().zip(case.want.as_flattened()) {
            let [red, green, blue, alpha] = want.to_be_bytes();
            let apart = [
                r.abs_diff(red),
                g.abs_diff(green),
                b.abs_diff(blue),
                a.abs_diff(alpha),
            ];
            off = apart.into_iter().fold(off, u8::max);
        }
        assert!(off <= 2, "water {index}: {off} off\n{got:02x?}");
    }
}

/// At strength 0 nothing of it is left, whatever the rest is set to.
///
/// Fails with the strength left out of the reflection's slope or of the last
/// line.
#[test]
fn strength_zero_is_the_clients_picture() {
    let Some(device) = device_or_skip("the water without the day") else {
        return;
    };
    for Case { look, .. } in CASES {
        let [_, ripples, sparkle, tint] = look.water.control;
        let picture = |water| draw(&device, Look { water, ..look });
        let none = picture(DayWater {
            control: [0.0, ripples, sparkle, tint],
            ..look.water
        });
        assert_eq!(none, picture(DayWater::default()));
        assert_ne!(none, picture(look.water));
    }
}
