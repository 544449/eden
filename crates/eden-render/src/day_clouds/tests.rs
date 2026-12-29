//! The clouds against pixels drawn by GWToolbox's own `applyClouds`: its text,
//! compiled as HLSL, behind the bindings of `day_clouds_test.frag`.

use std::sync::Arc;

use vulkano::buffer::BufferContents;

use super::DayClouds;
use crate::day_shot::{noise, shot};
use crate::device::RenderDevice;
use crate::error::RenderError;
use crate::gpu_tests::device_or_skip;
use crate::texture::linear_repeat_sampler;

const EXTENT: [u16; 2] = [8, 6];

/// `day_clouds_test.frag`'s uniforms.
#[derive(Clone, Copy, BufferContents)]
#[repr(C)]
struct Scene {
    clouds: DayClouds,
    light: [f32; 4],
    phase: [f32; 4],
    screen: [f32; 4],
    pixel: [f32; 4],
}

const EVENING: DayClouds = DayClouds {
    drift: [3.25, -1.5, 1.1, 0.245],
    frame: [0.8, -0.6, 0.72, 0.96],
    families: [0.4, 0.1, 0.95, 0.05],
    variants: [0.1, 0.1, 0.1, 0.1],
    shape: [0.42, 4.0, 0.8, 0.1],
    amounts: [0.55, 0.7, 0.8, 0.5508],
    base: [0.312_748, 0.341_327, 0.489_778, 0.919_837],
    dusk: [1.0, 0.6, 0.345_098, 1.18],
    rim: [0.145_098, 0.317_647, 0.517_647, 0.1],
    source: [1.0, 0.673, 0.402, 0.0],
};
const NIGHT: DayClouds = DayClouds {
    families: [0.2, 0.3, 0.8, -0.04],
    variants: [0.1, 0.05, 0.15, 0.15],
    shape: [0.42, 4.0, 0.8, 0.05],
    amounts: [0.3, 0.88, 0.6, 0.6868],
    base: [0.336_288, 0.439_907, 0.533_032, 0.976_15],
    dusk: [1.0, 0.572_549, 0.462_745, 0.65],
    rim: [0.070_588, 0.313_726, 0.286_275, 0.12],
    source: [0.784, 0.8556, 0.9344, 0.0],
    ..EVENING
};
const OVERCAST: DayClouds = DayClouds {
    families: [0.0, 0.0, 0.8, -0.04],
    variants: [0.5, 0.0, 0.0, 0.0],
    shape: [0.42, 4.0, 0.8, 0.5],
    amounts: [0.9, 0.0, 0.5, 0.0212],
    base: [0.455, 0.559, 0.714, 0.785_35],
    source: [1.0, 0.96, 0.78, 0.0],
    ..NIGHT
};

/// A sky, and the source's pixels of it.
struct Case {
    clouds: DayClouds,
    /// Toward the light, and its visibility.
    light: [f32; 4],
    phase: [f32; 4],
    /// Half the picture's size at distance 1.
    half: [f32; 2],
    pixel: f32,
    want: [[u32; 8]; 6],
}

/// From the horizon to the zenith; close around the sun; the moon at one
/// side; and, with a pixel too wide for the noise, under a closed cover.
#[rustfmt::skip]
const CASES: [Case; 4] = [
    Case {
        clouds: EVENING,
        light: [0.36, 0.8, 0.48, 0.8],
        phase: [0.1, 0.3, 0.6, 0.0],
        half: [1.0, 0.76],
        pixel: 0.0005,
        want: [
            [0x8d_7686, 0x92_7a87, 0x6f_667c, 0x79_6d7e, 0x25_3b68, 0x39_476d, 0x4f_5572, 0x6c_6779],
            [0x87_7285, 0x82_6f83, 0xa1_8488, 0x91_7c84, 0x9d_8487, 0x9b_8187, 0x49_536f, 0x7d_727c],
            [0x87_787f, 0x78_6d7d, 0x97_8184, 0x53_5971, 0x6d_6978, 0x53_5970, 0x65_6474, 0x89_7b7e],
            [0x95_7e86, 0x99_8086, 0x80_757b, 0x6d_6a75, 0x79_7178, 0xbf_9e90, 0x86_7a7c, 0x8a_7c7d],
            [0xa1_8b81, 0x8a_7584, 0x92_827c, 0x96_8480, 0x90_817b, 0x9c_887e, 0xb1_938a, 0xa4_8a87],
            [0xa4_8d80, 0xaa_9280, 0xa8_917f, 0xa6_917d, 0xab_9380, 0xaf_9483, 0xab_9282, 0xac_947f],
        ],
    },
    Case {
        clouds: EVENING,
        light: [0.0, 0.8, 0.6, 0.8],
        phase: [0.1, 0.3, 0.6, 0.0],
        half: [0.06, 0.045],
        pixel: 0.0012,
        want: [
            [0x62_6374, 0x5e_6073, 0x6e_6a78, 0x7b_737c, 0x69_6776, 0x69_6776, 0x7a_727b, 0x85_797f],
            [0x5a_5e72, 0x67_6675, 0x63_6374, 0x6a_6876, 0x7d_747c, 0x7d_747c, 0x5e_6073, 0x7c_737c],
            [0x5c_5f72, 0x83_787e, 0x66_6575, 0x79_717a, 0x8e_7f81, 0x8f_8081, 0x76_6f7a, 0x98_8584],
            [0x58_5d70, 0x59_5d71, 0x61_6273, 0x74_6f79, 0x65_6574, 0x82_777d, 0xa6_8e88, 0xaa_9189],
            [0x5a_5e71, 0x5d_6072, 0x59_5e71, 0x59_5e71, 0x70_6c77, 0x8a_7d7f, 0x71_6d78, 0x87_7a7e],
            [0x78_7179, 0x63_6373, 0x65_6574, 0x5c_5f71, 0x5c_5f71, 0x66_6674, 0x66_6574, 0x7c_747b],
        ],
    },
    Case {
        clouds: NIGHT,
        light: [-0.48, 0.6, 0.64, 0.6],
        phase: [0.0, 0.0, 0.2, 0.8],
        half: [1.0, 0.76],
        pixel: 0.0005,
        want: [
            [0x30_4358, 0x2f_435c, 0x27_3b55, 0x28_3f62, 0x24_3a68, 0x2a_3e65, 0x32_4467, 0x3d_4b69],
            [0x3f_4c62, 0x39_4962, 0x2d_3f56, 0x32_4466, 0x31_4461, 0x20_3042, 0x42_4e6c, 0x40_4d62],
            [0x56_5d6d, 0x57_5c70, 0x46_536a, 0x38_475d, 0x45_516b, 0x4e_566e, 0x58_5d70, 0x58_5d6c],
            [0x3a_4754, 0x43_4c58, 0x6c_6a74, 0x5e_616e, 0x4b_5462, 0x53_5a67, 0x72_6e75, 0x73_6f73],
            [0x8b_7f78, 0x62_6467, 0x86_7b77, 0x86_7b77, 0x88_7d78, 0x55_5960, 0x7c_7471, 0x58_595b],
            [0xa2_8e7b, 0x8d_7f72, 0x9d_8b79, 0xa6_917d, 0xa6_917d, 0x83_766a, 0x8d_7e70, 0xa7_927e],
        ],
    },
    Case {
        clouds: OVERCAST,
        light: [0.0, 0.6, 0.8, 0.0],
        phase: [0.0, 1.0, 0.0, 0.0],
        half: [1.0, 0.76],
        pixel: 0.02,
        want: [
            [0x3f_4c6c, 0x39_496e, 0x67_7792, 0x67_7792, 0x6a_7a93, 0x6b_7890, 0x36_466b, 0x40_4d6d],
            [0x76_8296, 0x45_516f, 0x76_8195, 0x5f_6c88, 0x7b_8699, 0x59_6580, 0x4b_5672, 0x78_8091],
            [0x62_6372, 0x58_5d70, 0x76_8296, 0x49_536e, 0x4b_546f, 0x52_5a71, 0x5a_5f72, 0x66_6775],
            [0x8b_909c, 0x8f_949e, 0x6c_6a74, 0x6e_7b91, 0x72_737e, 0x77_8294, 0x79_777e, 0x7b_7578],
            [0x99_9595, 0x84_8790, 0x8b_7f79, 0x88_7d78, 0x8d_837f, 0x98_908c, 0x87_8d98, 0x79_7f8d],
            [0xaa_9581, 0xa7_9686, 0xa9_9787, 0xa6_917d, 0xa0_9388, 0xb2_9f8d, 0xab_9682, 0xab_9a8b],
        ],
    },
];

/// `case` drawn, a pixel as `0xRRGGBB`.
fn draw(device: &RenderDevice, case: &Case) -> Result<Vec<u32>, RenderError> {
    let ([w, h], [half_w, half_h]) = (EXTENT.map(|side| 1.0 / f32::from(side)), case.half);
    let scene = Scene {
        clouds: case.clouds,
        light: case.light,
        phase: case.phase,
        screen: [w, h, half_w, half_h],
        pixel: [case.pixel, 0.0, 0.0, 0.0],
    };
    let sampler = linear_repeat_sampler(device)?;
    let textures = [(noise(7), Arc::clone(&sampler)), (noise(11), sampler)];
    let frag = include_bytes!("../../shaders/day_clouds_test.frag.spv");
    let pixels = shot(
        device,
        EXTENT,
        ("day_clouds_test.frag", frag),
        scene,
        textures,
    )?;
    let colour = |&[r, g, b, _]: &[u8; 4]| u32::from_be_bytes([0, r, g, b]);
    Ok(pixels.iter().map(colour).collect())
}

/// Fails with two channels swapped in `day_clouds_mass`, the farthest of the
/// three places at 3 instead of 4, or no thin clouds.
#[test]
fn the_clouds_are_gwtoolboxs() {
    let Some(device) = device_or_skip("the day's clouds") else {
        return;
    };
    for (index, case) in CASES.iter().enumerate() {
        let got = draw(&device, case).expect("a picture");
        let apart = |(got, want): (&u32, &u32)| {
            let pairs = got.to_be_bytes().into_iter().zip(want.to_be_bytes());
            pairs.map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0)
        };
        let off = got.iter().zip(case.want.as_flattened()).map(apart).max();
        assert!(off <= Some(2), "sky {index}: {off:?} off\n{got:#08x?}");
    }
}
