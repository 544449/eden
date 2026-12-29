#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::float_cmp,
    clippy::integer_division,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "hand-built fixtures: every value is a small literal; the models name the client's u, v, n, r"
)]

use super::super::heightfield::tests::{BitWriter, DC_BASE, flat_block};
use super::super::intensity::{self, Cross, V3, unit_normal};
use super::super::{BloatLimits, IntensityRounding, Records};
use super::{TerrainBloatError, theta};
use crate::map::{TerrainChunk, WorldRect};

/// The terrain filter as the reference client runs it.
fn bloat_terrain(
    data: &[u8],
    rect: WorldRect,
    limits: &BloatLimits,
    out: &mut Records,
) -> Result<(), TerrainBloatError> {
    super::bloat_terrain(data, rect, limits, IntensityRounding::HalfAway, out)
}

/// One intensity cell as the reference client rounds it.
fn intensity(cross: Cross, dir: (f32, f32)) -> u8 {
    intensity::intensity(cross, dir, IntensityRounding::HalfAway)
}

/// **The two halfway roundings**: exactly `k + 0.5` goes to `k + 1` half-away
/// (the client's `roundf`) and to the even neighbour half-even (most retail maps);
/// one ULP either side of the half, both agree. Fails when either mode rounds
/// the other way at a half, or off it. Retail cells have values like `254.5`,
/// `246.5`, `76.5`.
#[test]
fn the_two_halfway_roundings() {
    let below = |v: f32| f32::from_bits(v.to_bits() - 1);
    let above = |v: f32| f32::from_bits(v.to_bits() + 1);
    for (value, away, even) in [
        (254.5, 255, 254),
        (253.5, 254, 254),
        (76.5, 77, 76),
        (0.5, 1, 0),
    ] {
        assert_eq!(
            intensity::to_byte(value, IntensityRounding::HalfAway),
            away,
            "{value}"
        );
        assert_eq!(
            intensity::to_byte(value, IntensityRounding::HalfEven),
            even,
            "{value}"
        );
        for mode in [IntensityRounding::HalfAway, IntensityRounding::HalfEven] {
            assert_eq!(intensity::to_byte(below(value), mode), away - 1, "{value}-");
            assert_eq!(intensity::to_byte(above(value), mode), away, "{value}+");
        }
    }
}

/// The knobs of one stage-1 terrain fixture.
#[derive(Clone)]
struct Shape {
    /// `P` as written: `0x80 | code`, `0x60`, `dim_y / 32 - 1`, `dim_x / 32 - 1`.
    word: [u8; 4],
    theta: u8,
    /// Tag 4's and tag 5's values (`n == 0` when empty).
    types: Vec<u8>,
    flags: Vec<u8>,
    /// Tag 7's per-block data length; `None` omits the record's tag.
    shadow: Option<u32>,
    /// Bytes after the optional tag 3; `None` omits it.
    shiny: Option<usize>,
    /// Bytes after `FF`.
    trailing: Vec<u8>,
}

const ONE_BLOCK: Shape = Shape {
    word: [0x82, 0x60, 0, 0],
    theta: 40,
    types: Vec::new(),
    flags: Vec::new(),
    shadow: Some(3),
    shiny: Some(17),
    trailing: Vec::new(),
};

fn one_block() -> Shape {
    Shape {
        types: vec![5, 2],
        flags: vec![1, 6],
        ..ONE_BLOCK
    }
}

/// The DC of sub-block `i`: a ramp, so neighbouring heights differ.
fn dc() -> [u8; 64] {
    std::array::from_fn(|i| (i * 2 + (i / 8) * 5) as u8)
}

fn packed(values: &[u8]) -> Vec<u8> {
    let mut w = BitWriter::default();
    w.put(values.len() as u32, 8);
    if !values.is_empty() {
        w.put(3, 3);
        for &v in values {
            w.put(u32::from(v), 3);
        }
    }
    w.align();
    w.finish()
}

/// The stage-1 bytes of `shape` (blocks given by `P`, each a flat ramp).
fn stage1(shape: &Shape) -> Vec<u8> {
    let blocks = (usize::from(shape.word[2]) + 1) * (usize::from(shape.word[3]) + 1);
    let cells = blocks * 1024;
    let mut b = 0x8782_1134_u32.to_le_bytes().to_vec();
    b.push(0x11);
    b.push(0);
    b.extend_from_slice(&shape.word);
    b.extend_from_slice(&[shape.theta, 0x34, 0x12, 200, 7]);
    b.push(1);
    let mut w = BitWriter::default();
    for _ in 0..blocks {
        flat_block(&mut w, &dc());
    }
    b.extend_from_slice(&w.finish());
    b.push(2);
    b.extend((0..cells).map(|i| (i % 7) as u8));
    b.push(4);
    b.extend_from_slice(&packed(&shape.types));
    b.push(5);
    b.extend_from_slice(&packed(&shape.flags));
    b.push(3);
    b.extend((0..cells / 4).map(|i| (i % 251) as u8));
    if let Some(len) = shape.shadow {
        b.push(7);
        for block in 0..blocks {
            b.extend_from_slice(&len.to_le_bytes());
            b.extend((0..len).map(|i| (i as usize + block) as u8));
            b.extend_from_slice(&[0xA5; 128]);
        }
    }
    if let Some(len) = shape.shiny {
        b.push(3);
        b.extend((0..len).map(|i| i as u8 ^ 0x5A));
    }
    b.push(0xFF);
    b.extend_from_slice(&shape.trailing);
    b
}

/// The rect a `P` of `shape` needs.
fn rect(shape: &Shape) -> WorldRect {
    let dim_x = (f32::from(shape.word[3]) + 1.0) * 32.0 * 96.0;
    let dim_y = (f32::from(shape.word[2]) + 1.0) * 32.0 * 96.0;
    WorldRect {
        min_x: -3072.0,
        min_y: 0.0,
        max_x: dim_x - 3072.0,
        max_y: dim_y,
    }
}

/// A one-block stage-1 terrain and the rect it needs, for the driver's tests.
pub(in crate::map::bloat) fn one_block_terrain() -> (Vec<u8>, WorldRect) {
    let shape = one_block();
    (stage1(&shape), rect(&shape))
}

fn bloat(shape: &Shape, limits: &BloatLimits) -> Result<Vec<u8>, TerrainBloatError> {
    let mut out = Records::default();
    bloat_terrain(&stage1(shape), rect(shape), limits, &mut out)?;
    Ok(out.bytes)
}

/// The record tags of a stage-2 terrain, in order.
fn tags(bytes: &[u8]) -> Vec<u8> {
    let mut at = 8;
    let mut out = Vec::new();
    while at < bytes.len() {
        out.push(bytes[at]);
        let size = u32::from_le_bytes(bytes[at + 1..at + 5].try_into().expect("4"));
        at += 5 + size as usize;
    }
    out
}

/// **A terrain bloats to the stage-2 sequence Eden's own terrain reader
/// takes**: the header's dims, extent, θ, verbatim `u16` and the two `2b/255`
/// values; the heights in block tiling; tile map, tables, variation, a
/// synthesised intensity map, the shadow blocks verbatim and the optional
/// second tag 3. Two blocks across, so the tiling is exercised. Fails on any
/// record out of order or mis-sized, a header field misplaced, or heights in
/// row-major order.
#[test]
fn a_terrain_bloats_to_the_stage_2_sequence() {
    let shape = Shape {
        word: [0x82, 0x60, 0, 1],
        ..one_block()
    };
    let bytes = bloat(&shape, &BloatLimits::default()).expect("bloats");
    assert_eq!(tags(&bytes), [0, 1, 2, 4, 5, 3, 9, 7, 3, 0xFF]);
    let chunk = TerrainChunk::parse(&bytes).expect("the stage-2 reader takes it");
    assert_eq!((chunk.dim_x.get(), chunk.dim_y.get()), (64, 32));
    assert_eq!(chunk.unknown_f32_08, 2.0 * 3072.0);
    assert_eq!(chunk.max_slope_angle, theta(40));
    assert_eq!(chunk.unknown_u16_10, 0x1234);
    assert_eq!(chunk.unknown_f32_12, (400.0_f64 / 255.0) as f32);
    assert_eq!(chunk.unknown_f32_16, (14.0_f64 / 255.0) as f32);
    let dc = dc();
    for (x, y) in [(0, 0), (5, 9), (31, 31), (32, 0), (63, 31), (40, 17)] {
        let want = DC_BASE + i32::from(dc[((y % 32) / 4) * 8 + (x % 32) / 4]);
        assert_eq!(
            chunk.height(x as u32, y as u32),
            Some(want as f32),
            "({x},{y})"
        );
    }
    // Copied in block tiling: cell (33, 0) is the second cell of block 1.
    assert_eq!(chunk.tile_type(33, 0), Some((1025 % 7) as u8));
    assert_eq!(chunk.blocks.len(), 2);
    assert_eq!(chunk.blocks[1].shadow, [0xA5; 128]);
    assert!(chunk.extra.is_some());
}

/// **`n == 0` writes no tag-4/5 record at all**, and the cursor still
/// advances one byte. Fails when an empty record is written.
#[test]
fn an_empty_table_writes_no_record() {
    let shape = Shape {
        flags: Vec::new(),
        ..one_block()
    };
    let bytes = bloat(&shape, &BloatLimits::default()).expect("bloats");
    assert_eq!(tags(&bytes), [0, 1, 2, 4, 3, 9, 7, 3, 0xFF]);
}

/// **The header refusals**: a format word without `0x80` in its top bits or
/// without `0x60`, a zero-height grid (byte 2 `0xFF` wraps), a grid over the
/// cap — refused **before** the height buffer is sized — and a rect that does
/// not span `dim × 96`. Fails when any of them bloats, or the cap is checked
/// after allocating.
#[test]
fn the_header_refusals() {
    let limits = BloatLimits::default();
    for word in [[0x42, 0x60, 0, 0], [0x82, 0x61, 0, 0]] {
        let shape = Shape {
            word,
            ..one_block()
        };
        assert!(
            matches!(
                bloat(&shape, &limits),
                Err(TerrainBloatError::Format { .. })
            ),
            "{word:02x?}"
        );
    }
    let mut bytes = stage1(&one_block());
    bytes[8] = 0xFF;
    let mut out = Records::default();
    assert_eq!(
        bloat_terrain(&bytes, rect(&one_block()), &limits, &mut out),
        Err(TerrainBloatError::Grid {
            dim_x: 32,
            dim_y: 0
        })
    );
    let small = BloatLimits {
        max_terrain_cells: 1023,
        ..limits
    };
    assert_eq!(
        bloat(&one_block(), &small),
        Err(TerrainBloatError::Grid {
            dim_x: 32,
            dim_y: 32
        })
    );
    let mut wide = rect(&one_block());
    wide.max_x += 96.0;
    let mut out = Records::default();
    assert_eq!(
        bloat_terrain(&stage1(&one_block()), wide, &limits, &mut out),
        Err(TerrainBloatError::Rect {
            dim_x: 32,
            dim_y: 32
        })
    );
    let mut out = Records::default();
    assert_eq!(
        bloat_terrain(
            &stage1(&one_block())[..12],
            rect(&one_block()),
            &limits,
            &mut out
        ),
        Err(TerrainBloatError::Truncated { tag: 0 })
    );
}

/// **Tag 7**: absent, its byte is still consumed and the record is still
/// written — `len 0` and 128 zero bytes per block; a `len` past the chunk is
/// refused. Fails on an absent tag 7 failing the terrain, or a `len` trusted
/// into an allocation.
#[test]
fn the_shadow_record() {
    let limits = BloatLimits::default();
    let shape = Shape {
        shadow: None,
        shiny: None,
        ..one_block()
    };
    // Without tag 7 the next byte, `FF`, is consumed as the shadow tag, so
    // put a spare byte in its place.
    let mut bytes = stage1(&shape);
    let end = bytes.len() - 1;
    bytes.insert(end, 0x00);
    let mut out = Records::default();
    bloat_terrain(&bytes, rect(&shape), &limits, &mut out).expect("bloats");
    let chunk = TerrainChunk::parse(&out.bytes).expect("parses");
    assert_eq!(chunk.blocks[0].shadow, [0; 128]);
    assert_eq!(tags(&out.bytes), [0, 1, 2, 4, 5, 3, 9, 7, 0xFF]);

    // `07, u32 0, 128 shadow bytes, FF`: rewrite the length to 2^30.
    let shape = Shape {
        shadow: Some(0),
        shiny: None,
        ..one_block()
    };
    let mut bytes = stage1(&shape);
    let tag7 = bytes.len() - 1 - 128 - 4 - 1;
    assert_eq!(bytes[tag7], 7);
    bytes[tag7 + 1..tag7 + 5].copy_from_slice(&(1_u32 << 30).to_le_bytes());
    let mut out = Records::default();
    assert_eq!(
        bloat_terrain(&bytes, rect(&shape), &limits, &mut out),
        Err(TerrainBloatError::Truncated { tag: 7 })
    );
}

/// **The optional second tag 3 and the terminator**: absent, the cursor is
/// restored and `FF` parses; present with fewer than 17 bytes it refuses; a
/// missing `FF` refuses; bytes after `FF` are ignored. Fails on a required tag
/// 3, a short one accepted, or trailing bytes refused.
#[test]
fn the_shiny_record_and_the_terminator() {
    let limits = BloatLimits::default();
    let without = Shape {
        shiny: None,
        trailing: vec![1, 2, 3],
        ..one_block()
    };
    let bytes = bloat(&without, &limits).expect("bloats");
    assert_eq!(tags(&bytes), [0, 1, 2, 4, 5, 3, 9, 7, 0xFF]);
    let short = Shape {
        shiny: Some(16),
        ..one_block()
    };
    assert!(bloat(&short, &limits).is_err(), "a 16-byte tag 3");
    let mut bytes = stage1(&without);
    bytes.truncate(bytes.len() - 4);
    let mut out = Records::default();
    assert_eq!(
        bloat_terrain(&bytes, rect(&without), &limits, &mut out),
        Err(TerrainBloatError::Tag {
            expected: 0xFF,
            found: None
        })
    );
}

/// **θ is evaluated in `f64`**: `f32((b × 282.74334716796875) / 45720.0)` with
/// the product and quotient in f64, for all 256 bytes; and **83** of them
/// differ from the `f32` evaluation. Fails on an `f32` evaluation, or another
/// constant.
#[test]
fn theta_is_evaluated_in_f64() {
    let mut differ = 0;
    for b in 0..=u8::MAX {
        let wide = (f64::from(b) * 282.743_347_167_968_75 / 45720.0) as f32;
        // The `f32` form: each op rounded to `f32` (the constants stay `f64`).
        let product = (f64::from(b) * 282.743_347_167_968_75) as f32;
        let f32_rounded = (f64::from(product) / 45720.0) as f32;
        assert_eq!(theta(b).to_bits(), wide.to_bits(), "byte {b}");
        differ += usize::from(wide.to_bits() != f32_rounded.to_bits());
    }
    assert_eq!(differ, 83);
}

/// **The normal helper's inverse-square-root argument `(n.x² + n.y²) + n.z²` is
/// summed in f64**, for the triangle `(north, east, centre)` the intensity
/// pass builds, with integer heights as the codec produces. Some heights
/// separate the `f64` and `f32` results; Eden gives the `f64` one for every
/// height tried. Fails on the sum in `f32` ops. The cross product is exact in
/// f32 for codec heights (`|h| < 2^21`, and `96·Δh = 3·Δh·2^5` with `3·Δh <
/// 2^24`), so no input separates it; it is computed in `f64`.
#[test]
fn the_normal_rounds_once_from_f64() {
    let model = |wide: bool, a: V3, b: V3, c: V3| -> [f32; 3] {
        let u = [a.x - b.x, a.y - b.y, a.z - b.z];
        let v = [c.x - b.x, c.y - b.y, c.z - b.z];
        let cross = |p: f32, q: f32, r: f32, s: f32| {
            if wide {
                (f64::from(p) * f64::from(q) - f64::from(r) * f64::from(s)) as f32
            } else {
                p * q - r * s
            }
        };
        let n = [
            cross(v[1], u[2], v[2], u[1]),
            cross(v[2], u[0], u[2], v[0]),
            cross(u[1], v[0], v[1], u[0]),
        ];
        let len = if wide {
            let [x, y, z] = n.map(f64::from);
            (x * x + y * y + z * z) as f32
        } else {
            n[0] * n[0] + n[1] * n[1] + n[2] * n[2]
        };
        let r = eden_compat::table_math::table_inv_sqrt(len);
        n.map(|c| c * r)
    };
    // The client's inverse square root reads only the top 8 mantissa bits, so the two models
    // part only where the sum's rounding crosses one of its table steps: about
    // one height pair in 2^15. Walk until three are seen.
    let mut found = 0;
    for step in 0_u64..2_000_000 {
        if found == 3 {
            break;
        }
        // Heights to `±2^20`: past `2^24 / 96` the cross products are inexact
        // in f32 too, so both trees are exercised.
        let north = (step * 7919 % 2_000_001) as f32 - 1_000_000.0;
        let east = (step * 104_729 % 1_500_001) as f32 - 750_000.0;
        let centre = (step * 31 % 99_999) as f32;
        let a = V3::new(0.0, -96.0, north);
        let b = V3::new(96.0, 0.0, east);
        let c = V3::new(0.0, 0.0, centre);
        let wide = model(true, a, b, c);
        found += usize::from(wide != model(false, a, b, c));
        let got = unit_normal(a, b, c);
        assert_eq!([got.x, got.y, got.z], wide, "north {north} east {east}");
    }
    assert!(found > 0, "no height in the range separates the models");
}

/// **A flat field is lit by `sin θ` alone, the same in every cell**, and the
/// edge cells (whose missing neighbours are their own height) agree with the
/// interior. Fails on an edge neighbour read past the grid, or a weight order
/// that breaks the symmetry.
#[test]
fn a_flat_field_is_uniform() {
    let heights = vec![7.0; 2048];
    let map = intensity::intensity_map(&heights, 64, 32, 0.5, IntensityRounding::HalfAway);
    let flat = map[0];
    assert!(map.iter().all(|&b| b == flat), "{flat}");
    assert!(flat > 0 && flat < 255);
}

/// **A slope facing the light is brighter than one facing away**, and the
/// intensity saturates at 255 for a light overhead on flat ground — the sign of
/// `dir.x` and the clamp at 1. Fails on: `dir.x` and `dir.z` swapped, or the
/// clamp missing.
#[test]
fn the_light_direction_and_the_clamp() {
    let slope = |rise: f32| Cross {
        centre: 0.0,
        north: 0.0,
        south: 0.0,
        west: -rise,
        east: rise,
    };
    let dir = (0.6_f32, 0.8_f32);
    assert!(intensity(slope(-40.0), dir) > intensity(slope(40.0), dir));
    assert_eq!(intensity(slope(0.0), (0.0, 1.0)), 255);
}
