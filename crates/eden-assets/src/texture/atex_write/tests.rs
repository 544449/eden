//! Unit tests for the ATEX writer: it must be the decoder's inverse.

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test fixtures of known sizes; the decoder's integer palette"
)]

use super::{SOLID_COLOR_STEPS, encode_atex, extract_solid_color, uniform_alpha};
use crate::texture::subcode::encode_solid_color;
use crate::texture::{AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat};

/// A deterministic word stream (no content).
fn noise(seed: u32) -> impl FnMut() -> u32 {
    let mut s = seed;
    move || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        s
    }
}

/// Encodes one level and decodes it back.
fn round_trip(format: TextureFormat, w: u16, h: u16, blocks: &[u8]) -> (u32, Vec<u8>) {
    let file = encode_atex(format, w, h, &[blocks]);
    let image = AtexImage::parse(&file, DEFAULT_DIMENSION_CAP).expect("parses");
    let mut out = vec![0u8; blocks.len()];
    image.decode_level_into(0, &mut out).expect("decodes");
    (image.level(0).expect("level 0").flags, out)
}

fn words(list: &[u32]) -> Vec<u8> {
    list.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The steps an opaque `rgb` walks to its fixed point through the
/// solid-colour encoder. Panics if the walk would not end inside
/// [`SOLID_COLOR_STEPS`], which the stage's walk would cut short (or,
/// unbounded, never leave).
fn solid_color_walk(rgb: u32, dxt1: bool) -> usize {
    let mut fixed = 0xff00_0000 | rgb;
    let mut steps = 0;
    loop {
        let [e, i] = encode_solid_color(fixed, dxt1);
        let next = extract_solid_color(e, i);
        if next == fixed {
            return steps;
        }
        fixed = next;
        steps += 1;
        assert!(steps < SOLID_COLOR_STEPS, "{rgb:06x} dxt1 {dxt1}");
    }
}

/// Every channel's extremes and a fixed stride over the colours, for both
/// block kinds, reach their fixed point inside [`SOLID_COLOR_STEPS`].
#[test]
fn atex_writer_solid_color_walk_fits_its_bound() {
    let corners = [
        0x00_0000, 0xff_ffff, 0xff_0000, 0x00_ff00, 0x00_00ff, 0x00_ffff, 0xff_00ff,
    ];
    for dxt1 in [false, true] {
        for rgb in (0..=0x00ff_ffff_u32).step_by(4099).chain(corners) {
            solid_color_walk(rgb, dxt1);
        }
    }
}

/// [`atex_writer_solid_color_walk_fits_its_bound`] over every opaque colour.
#[test]
#[ignore = "walks all 2^24 colours twice; run when the solid-colour encoder changes"]
fn atex_writer_solid_color_walk_fits_its_bound_for_every_colour() {
    let started = std::time::Instant::now();
    let mut longest = 0;
    for dxt1 in [false, true] {
        for rgb in 0..=0x00ff_ffff_u32 {
            longest = longest.max(solid_color_walk(rgb, dxt1));
        }
    }
    println!(
        "longest solid-colour walk: {longest} steps, {:?}",
        started.elapsed()
    );
}

/// **DXT5: constant-alpha and solid-colour blocks go through stages `0x04`
/// and `0x08` and come back bit for bit**, the rest as literals.
#[test]
fn atex_writer_round_trips_dxt5_stages() {
    let mut next = noise(7);
    // A colour at its own fixed point, as stage `0x08` writes it.
    let mut c = 0xff40_8020;
    let solid = loop {
        let [e, i] = encode_solid_color(c, false);
        let back = extract_solid_color(e, i);
        if back == c {
            break [e, i];
        }
        c = back;
    };
    let mut list = Vec::new();
    for i in 0..64 {
        let alpha = if i % 3 == 0 {
            [0x8080, 0]
        } else {
            [next(), next()]
        };
        let colour = if i % 2 == 0 { solid } else { [next(), next()] };
        list.extend_from_slice(&alpha);
        list.extend_from_slice(&colour);
    }
    let blocks = words(&list);
    let (flags, back) = round_trip(TextureFormat::Dxt5, 32, 32, &blocks);
    assert_eq!(flags & 0x0c, 0x0c, "both stages pay off");
    assert_eq!(back, blocks);
}

/// **DXT1: transparent blocks take stage `0x01`.**
#[test]
fn atex_writer_round_trips_dxt1_transparent() {
    let mut next = noise(3);
    let mut list = Vec::new();
    for i in 0..64 {
        if i % 2 == 0 {
            list.extend_from_slice(&[0xffff_fffe, 0xffff_ffff]);
        } else {
            list.extend_from_slice(&[next(), next()]);
        }
    }
    let blocks = words(&list);
    let (flags, back) = round_trip(TextureFormat::Dxt1, 32, 32, &blocks);
    assert_eq!(flags & 0x01, 0x01);
    assert_eq!(back, blocks);
}

/// **DXT3: constant 4-bit alpha takes stage `0x02`.**
#[test]
fn atex_writer_round_trips_dxt3_alpha4() {
    let mut next = noise(5);
    let mut list = Vec::new();
    for i in 0..64 {
        let alpha = if i % 2 == 0 {
            [0x7777_7777; 2]
        } else {
            [next(), next()]
        };
        list.extend_from_slice(&alpha);
        list.extend_from_slice(&[next(), next()]);
    }
    let blocks = words(&list);
    let (flags, back) = round_trip(TextureFormat::Dxt3, 32, 32, &blocks);
    assert_eq!(flags & 0x02, 0x02);
    assert_eq!(back, blocks);
}

/// **A level with nothing to share is all literals** (`flags` 0).
#[test]
fn atex_writer_literal_level() {
    let mut next = noise(11);
    let blocks = words(&(0..32).map(|_| next() | 1).collect::<Vec<u32>>());
    let (flags, back) = round_trip(TextureFormat::Dxta, 16, 16, &blocks);
    assert_eq!(flags, 0);
    assert_eq!(back, blocks);
}

/// **the solid-colour extract: rounded thirds in 4-colour mode, a rounded half
/// and a transparent index 3 in 3-colour mode.**
#[test]
fn atex_writer_extract_solid_color() {
    // c0 white (0xffff) > c1 black: index 2 is (2·255 + 0 + 1) / 3 = 170.
    assert_eq!(extract_solid_color(0x0000_ffff, 0xaaaa_aaaa), 0xffaa_aaaa);
    // c0 black <= c1 white: index 2 is (255 + 1) / 2 = 128, index 3 clear.
    assert_eq!(extract_solid_color(0xffff_0000, 0xaaaa_aaaa), 0xff80_8080);
    assert_eq!(extract_solid_color(0xffff_0000, 0xffff_ffff) >> 24, 0);
}

/// **Uniform interpolated alpha: all eight codes, both modes.**
#[test]
fn atex_writer_uniform_alpha() {
    // 8-value mode (a0 = 200 > a1 = 100), code 2: (6·200 + 100 + 3) / 7.
    let w1 = 0x4924_9249;
    let w0 = (((w1 >> 8) & 0xffff) << 16) | (0x64 << 8) | 0xc8;
    assert_eq!(uniform_alpha(w0, w1), Some((6 * 0xc8 + 0x64 + 3) / 7));
    // 6-value mode, code 7: 255; code 6: 0.
    let w1 = u32::MAX;
    assert_eq!(uniform_alpha(0xffff_c864, w1), Some(255));
    assert_eq!(uniform_alpha(0x0000_c864, 0x1234), None);
}
