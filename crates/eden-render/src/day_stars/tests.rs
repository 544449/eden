//! The night against pixels drawn by GWToolbox's own shader: its text,
//! compiled as HLSL, behind the bindings of `day_stars_test.frag`.
#![allow(clippy::integer_division, reason = "test arithmetic on small fixtures")]

use vulkano::buffer::BufferContents;
use vulkano::image::sampler::SamplerAddressMode;

use super::DayStars;
use crate::day_shot::{noise, shot};
use crate::device::RenderDevice;
use crate::gpu_tests::device_or_skip;
use crate::texture::{linear_addressed_sampler, linear_clamped_sampler};

/// `day_stars_test.frag`'s uniforms.
#[derive(Clone, Copy, BufferContents)]
#[repr(C)]
struct Scene {
    night: DayStars,
    light: [f32; 4],
    phase: [f32; 4],
    screen: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    ahead: [f32; 4],
}

/// All of it on: a turned Milky Way, some clouds, the moon and the northern
/// lights.
const NIGHT: DayStars = DayStars {
    stars: [1.0, 0.59, 0.8, -0.6],
    sky: [0.3, 0.88, 1.2, 0.0],
    moon: [0.4, 0.7, 0.0, 0.0],
    aurora: [0.8, 0.37, 0.42, 0.0],
};

/// What a picture shows.
#[derive(Clone, Copy)]
struct Look {
    night: DayStars,
    /// How much it is night.
    phase: f32,
    /// Toward the middle, length 1, not straight up.
    ahead: [f32; 3],
    /// A pixel's width at distance 1.
    pixel: f32,
}

/// Toward the moon.
const MOON: [f32; 3] = [-0.48, 0.6, 0.64];
/// 37 degrees up in the north.
const NORTH: [f32; 3] = [0.0, 0.8, 0.6];

/// `look` with `dome` as the stars' texture.
fn draw(device: &RenderDevice, extent: [u16; 2], look: Look, dome: Vec<u8>) -> Vec<[u8; 4]> {
    let [x, y, z] = look.ahead;
    let level = x.hypot(y);
    let ([width, height], [moon_x, moon_y, moon_z]) = (extent.map(f32::from), MOON);
    let scene = Scene {
        night: look.night,
        light: [moon_x, moon_y, moon_z, 0.6],
        phase: [look.phase, 0.0, 0.0, 0.0],
        screen: [
            1.0 / width,
            1.0 / height,
            0.5 * width * look.pixel,
            0.5 * height * look.pixel,
        ],
        right: [y / level, -x / level, 0.0, 0.0],
        up: [-x * z / level, -y * z / level, level, 0.0],
        ahead: [x, y, z, 0.0],
    };
    let around = [SamplerAddressMode::Repeat, SamplerAddressMode::ClampToEdge];
    let textures = [
        (dome, linear_clamped_sampler(device).expect("a sampler")),
        (
            noise(11),
            linear_addressed_sampler(device, around).expect("a sampler"),
        ),
    ];
    let frag = include_bytes!("../../shaders/day_stars_test.frag.spv");
    shot(
        device,
        extent,
        ("day_stars_test.frag", frag),
        scene,
        textures,
    )
    .expect("a picture")
}

/// A made-up Milky Way, dark enough not to end in white.
fn milky_way() -> Vec<u8> {
    noise(7).into_iter().map(|v| v / 4).collect()
}

/// A picture of 8 x 6 pixels, and the source's.
struct Case {
    look: Look,
    want: [[u32; 8]; 6],
}

/// The whole northern sky; around a star; the moon's disc; low in the south
/// at dusk; a star of the widest layer, where the others are nearly gone.
#[rustfmt::skip]
const CASES: [Case; 5] = [
    Case {
        look: Look { night: NIGHT, phase: 1.0, ahead: NORTH, pixel: 0.25 },
        want: [
            [0x4f_a8ae, 0x40_8986, 0x28_5364, 0x2b_2432, 0x21_2138, 0x2d_4e5a, 0x36_6f87, 0x4c_94d0],
            [0x5e_aedb, 0x5d_d3f4, 0x57_9be3, 0x40_7a88, 0x3e_858b, 0x44_92a0, 0x45_b7bd, 0x5e_a6e5],
            [0x6e_8ce1, 0x70_8dd7, 0x5e_99d5, 0x59_e4ff, 0x54_a6c1, 0x51_8dad, 0x59_b0d5, 0x4c_4c7a],
            [0x63_7cc9, 0x74_c5ff, 0x55_b0d7, 0x58_e1fd, 0x60_cfe9, 0x3e_76a6, 0x3f_7378, 0x37_6572],
            [0x46_89b5, 0x6a_befb, 0x3b_96a9, 0x68_d4fd, 0x52_e4d5, 0x4d_b7d4, 0x46_aab9, 0x5f_e1ff],
            [0x28_4a60, 0x31_5475, 0x1b_4154, 0x44_84b7, 0x34_5174, 0x3a_648c, 0x29_445f, 0x25_6771],
        ],
    },
    Case {
        look: Look { night: NIGHT, phase: 1.0, ahead: [-0.106_62, 0.763_29, 0.637_2], pixel: 0.0004 },
        want: [
            [0x4b_bbdd, 0x4d_bee1, 0x4f_c3e5, 0x54_c9eb, 0x55_cdef, 0x53_d0f2, 0x53_d3f6, 0x54_d6f9],
            [0x4b_badc, 0x4d_bee1, 0x57_c6e6, 0x85_daf1, 0x84_ddf4, 0x5a_d2f3, 0x53_d3f6, 0x54_d6f9],
            [0x4b_badc, 0x4d_bee0, 0x6c_ceea, 0xff_ffff, 0xfe_ffff, 0x6d_d8f4, 0x54_d3f6, 0x54_d5f8],
            [0x4b_b9dc, 0x4d_bee0, 0x71_cee9, 0xff_ffff, 0xff_ffff, 0x71_d8f4, 0x53_d3f5, 0x54_d5f8],
            [0x4b_b9dc, 0x4c_bde0, 0x58_c5e5, 0x8d_daf0, 0x8b_ddf3, 0x5b_d1f2, 0x53_d2f5, 0x53_d5f8],
            [0x4b_b9db, 0x4c_bddf, 0x4e_c1e3, 0x54_c7e9, 0x55_cced, 0x52_cef1, 0x52_d2f5, 0x53_d5f8],
        ],
    },
    Case {
        look: Look { night: NIGHT, phase: 1.0, ahead: MOON, pixel: 0.006 },
        want: [
            [0x3d_5b76, 0x41_6683, 0x45_6d8a, 0x8b_a2b5, 0x8b_9cb0, 0x4a_6a8c, 0x4f_7a9f, 0x52_7da4],
            [0x3c_5571, 0x42_617f, 0xb1_bac9, 0xbf_c9d7, 0xbe_c6d4, 0xb8_bfcd, 0x50_7399, 0x54_7ba3],
            [0x3e_5371, 0x88_95a8, 0xbe_c5d4, 0xc0_c9d8, 0xc2_cad8, 0xbc_c2d1, 0x8d_99ae, 0x56_79a3],
            [0x40_5170, 0x88_93a6, 0xbf_c5d3, 0xc4_ccda, 0xc1_c8d7, 0xbb_c0cf, 0x8e_98ad, 0x58_76a3],
            [0x41_4f70, 0x46_5679, 0xb8_becd, 0xbe_c5d4, 0xbc_c2d2, 0xb6_bccb, 0x52_658e, 0x59_73a2],
            [0x46_5378, 0x4a_5980, 0x4c_5c83, 0x8e_9ab1, 0x90_9ab2, 0x52_608b, 0x53_628d, 0x5b_71a2],
        ],
    },
    Case {
        look: Look { night: NIGHT, phase: 0.8, ahead: [0.6, -0.793_73, 0.1], pixel: 0.04 },
        want: [
            [0x1e_3442, 0x26_4659, 0x23_3d4f, 0x22_3546, 0x24_3c4a, 0x26_454c, 0x21_333e, 0x1e_3541],
            [0x1f_3d47, 0x25_4955, 0x24_3f4c, 0x25_424d, 0x27_494f, 0x26_4146, 0x22_3841, 0x21_404c],
            [0x1c_303f, 0x1f_2b3d, 0x20_293c, 0x24_3645, 0x23_383f, 0x21_3136, 0x1e_3038, 0x1f_3d46],
            [0x16_1d2e, 0x16_182b, 0x17_1628, 0x18_1c2c, 0x16_1a25, 0x16_1a23, 0x15_1c27, 0x14_202b],
            [0x09_0c17, 0x0a_0c17, 0x0a_0c17, 0x0b_0d17, 0x0a_0c14, 0x0a_0d15, 0x09_0d15, 0x09_0c15],
            [0x05_080f, 0x05_080f, 0x05_080f, 0x05_080f, 0x05_080f, 0x05_080f, 0x05_080f, 0x05_080f],
        ],
    },
    Case {
        look: Look { night: NIGHT, phase: 1.0, ahead: [0.399_79, 0.266_646, 0.876_965], pixel: 0.001_05 },
        want: [
            [0x2b_3e51, 0x2b_3e51, 0x2d_4054, 0x32_4559, 0x32_4558, 0x2d_4054, 0x2b_3e52, 0x2b_3e52],
            [0x2b_3e51, 0x2d_4053, 0x3f_5367, 0x6a_8092, 0x64_7a8d, 0x39_4e63, 0x2d_3f54, 0x2c_3e53],
            [0x2b_3e52, 0x31_4458, 0x6a_8092, 0xeb_ffff, 0xdb_f7ff, 0x5b_7084, 0x2f_4257, 0x2c_3e53],
            [0x2b_3f52, 0x32_4559, 0x6d_8496, 0xf6_ffff, 0xe5_ffff, 0x5e_7387, 0x31_4357, 0x2c_3e53],
            [0x2c_3f52, 0x2e_4155, 0x44_586b, 0x75_8c9e, 0x6f_8698, 0x42_5364, 0x2e_4055, 0x2c_3e54],
            [0x2c_3f53, 0x2c_3f53, 0x2f_4256, 0x35_485d, 0x36_485b, 0x2f_4156, 0x2d_3f54, 0x2c_3e54],
        ],
    },
];

/// Fails with the second curtain's channels swapped, the moon's face at 60
/// instead of 64, the stars' tint from another cell, or the Milky Way not
/// turned.
#[test]
fn the_night_is_gwtoolboxs() {
    let Some(device) = device_or_skip("the night sky") else {
        return;
    };
    for (index, case) in CASES.iter().enumerate() {
        let got = draw(&device, [8, 6], case.look, milky_way());
        let mut off = 0;
        for (&[r, g, b, _], want) in got.iter().zip(case.want.as_flattened()) {
            let [_, red, green, blue] = want.to_be_bytes();
            let apart = [r.abs_diff(red), g.abs_diff(green), b.abs_diff(blue)];
            off = apart.into_iter().fold(off, u8::max);
        }
        assert!(off <= 2, "sky {index}: {off} off\n{got:02x?}");
    }
}

/// By day nothing of the night is left, whatever is switched on; the moon and
/// the northern lights have a strength of their own.
///
/// Fails without `night * night` in `day_stars`.
#[test]
fn no_stars_by_day() {
    let Some(device) = device_or_skip("the stars by day") else {
        return;
    };
    let night = DayStars {
        moon: [0.0; 4],
        aurora: [0.0; 4],
        ..NIGHT
    };
    let look = |phase| Look {
        night,
        phase,
        ahead: NORTH,
        pixel: 0.02,
    };
    let plain = [5, 8, 15, 255];
    let day = draw(&device, [32, 32], look(0.0), milky_way());
    assert!(day.iter().all(|&pixel| pixel == plain), "{day:?}");
    let dark = draw(&device, [32, 32], look(1.0), milky_way());
    assert!(dark.iter().any(|&pixel| pixel != plain));
}

/// The stars of a picture 540 pixels high, which stay where they are when the
/// Milky Way turns.
///
/// Fails without `field`, or with `q` turned with the Milky Way.
#[test]
fn a_coarse_picture_has_stars_that_stay() {
    let Some(device) = device_or_skip("the stars of a coarse picture") else {
        return;
    };
    let sky = |cos, sin| {
        let night = DayStars {
            stars: [1.0, 0.59, cos, sin],
            moon: [0.0; 4],
            aurora: [0.0; 4],
            ..NIGHT
        };
        let look = Look {
            night,
            phase: 1.0,
            ahead: NORTH,
            pixel: 0.0017,
        };
        // Without a Milky Way in the texture there are only the drawn stars.
        draw(&device, [64, 64], look, vec![0; 16 * 16 * 4])
    };
    let still = sky(1.0, 0.0);
    let bright = still.iter().filter(|&&[r, ..]| r > 60).count();
    assert!(bright > 10, "{bright} bright pixels");
    assert_eq!(still, sky(0.8, -0.6));
}

/// The whole sky turns as one: a turn moves the stars, and a quarter of it
/// brings each to the same place of the picture that looks a quarter further.
///
/// Fails with the star layers from the unturned `q`, or the Milky Way from it.
#[test]
fn the_sky_turns_as_one() {
    let Some(device) = device_or_skip("the turning sky") else {
        return;
    };
    let sky = |turn, ahead| {
        let night = DayStars {
            sky: [0.3, 0.88, 1.2, turn],
            moon: [0.0; 4],
            aurora: [0.0; 4],
            ..NIGHT
        };
        let look = Look {
            night,
            phase: 1.0,
            ahead,
            pixel: 0.0017,
        };
        draw(&device, [64, 64], look, milky_way())
    };
    let apart = |a: &[[u8; 4]], b: &[[u8; 4]]| {
        let far = |(a, b): (&[u8; 4], &[u8; 4])| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 8);
        a.iter().zip(b).filter(|&pair| far(pair)).count()
    };
    let north = sky(0.0, NORTH);
    let west = sky(std::f32::consts::FRAC_PI_2, [-0.8, 0.0, 0.6]);
    let same = apart(&north, &west);
    assert!(same < 40, "{same} pixels of 4096 differ");
    let turned = apart(&north, &sky(0.1, NORTH));
    assert!(turned > 400, "only {turned} pixels moved");
}

/// A star near the zenith is as wide as it is high, and about a pixel.
///
/// Fails when a star is half as high again as it is wide.
#[test]
fn a_star_is_round() {
    let Some(device) = device_or_skip("a star") else {
        return;
    };
    let look = Look {
        night: DayStars {
            moon: [0.0; 4],
            aurora: [0.0; 4],
            ..NIGHT
        },
        phase: 1.0,
        ahead: [-0.025_292, 0.099_468, 0.994_719],
        pixel: 0.0002,
    };
    // Without a Milky Way in the texture there are only the drawn stars.
    let got = draw(&device, [15, 15], look, vec![0; 16 * 16 * 4]);
    let (mut sum, mut middle, mut spread) = (0.0_f32, [0.0_f32; 2], [0.0_f32; 2]);
    let lit = || {
        let places = (0..15_u8).flat_map(|y| (0..15_u8).map(move |x| [x, y].map(f32::from)));
        places
            .zip(&got)
            .map(|(at, &[r, ..])| (at, f32::from(r.saturating_sub(5))))
    };
    for ([x, y], light) in lit() {
        sum += light;
        middle = [middle[0] + x * light, middle[1] + y * light];
    }
    assert!(sum > 300.0, "no star: {sum}");
    let [across, down] = middle.map(|v| v / sum);
    for ([x, y], light) in lit() {
        spread = [
            spread[0] + (x - across).powi(2) * light,
            spread[1] + (y - down).powi(2) * light,
        ];
    }
    let [wide, high] = spread.map(|v| (v / sum).sqrt());
    assert!((0.4..1.2).contains(&wide), "{wide} wide");
    assert!((wide / high - 1.0).abs() < 0.1, "{wide} wide, {high} high");
}
