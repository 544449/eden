#![allow(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "test scaffolding indexes fixtures it built from literals"
)]

use super::{RgbaError, expand_into, rgba8_len};
use crate::texture::format::TextureFormat;

/// A `DXT1` block: two endpoints and a 2-bit index per texel.
fn dxt1(c0: u16, c1: u16, indices: u32) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&c0.to_le_bytes());
    b.extend_from_slice(&c1.to_le_bytes());
    b.extend_from_slice(&indices.to_le_bytes());
    b
}

/// A `DXT5` block: a `BC4` alpha half then a `DXT1`-shaped colour half.
fn dxt5(a0: u8, a1: u8, alpha_indices: [u8; 6], c0: u16, c1: u16, indices: u32) -> Vec<u8> {
    let mut b = vec![a0, a1];
    b.extend_from_slice(&alpha_indices);
    b.extend_from_slice(&dxt1(c0, c1, indices));
    b
}

fn expand(format: TextureFormat, w: u32, h: u32, blocks: &[u8]) -> Vec<u8> {
    let mut dst = vec![0u8; rgba8_len(w, h).unwrap()];
    expand_into(format, w, h, blocks, &mut dst).expect("the fixture expands");
    dst
}

/// The two endpoints come out exactly, with `255` at full scale rather
/// than `248` — the bit-replication rule.
///
/// Fails on a `<< 3` with no replication, on a byte-swapped `RGB565`, and on a
/// `BGR` channel order.
#[test]
fn a_dxt1_block_reproduces_its_endpoints_at_full_scale() {
    // c0 = white (every bit set), c1 = pure red.
    let out = expand(
        TextureFormat::Dxt1,
        4,
        1,
        &dxt1(0xFFFF, 0xF800, 0b_11_10_01_00),
    );
    assert_eq!(&out[0..4], &[255, 255, 255, 255], "index 0 is c0");
    assert_eq!(&out[4..8], &[255, 0, 0, 255], "index 1 is c1");
}

/// The punch-through mode is `DXT1`'s alone. With `c0 <= c1` the client's DXT1
/// decoder makes index 2 the rounded midpoint, opaque, and index 3 **the same
/// midpoint with alpha 0** — not transparent black. In `DXT5` (the DXT4/5
/// decoder) both are the midpoint and opaque.
///
/// Fails on a transparent-black index 3 (the published rule), on a decoder that
/// punches a hole in `DXT5`, on the four-colour ramp (85/170), and on a
/// truncated midpoint (127).
#[test]
fn punch_through_is_dxt1_only() {
    // c0 <= c1 in both, and every texel takes index 3.
    let indices = 0xFFFF_FFFF;
    let one = expand(TextureFormat::Dxt1, 4, 1, &dxt1(0x0000, 0xFFFF, indices));
    assert_eq!(
        &one[0..4],
        &[128, 128, 128, 0],
        "DXT1 index 3 is the midpoint colour, transparent"
    );
    let one_i2 = expand(
        TextureFormat::Dxt1,
        4,
        1,
        &dxt1(0x0000, 0xFFFF, 0xAAAA_AAAA),
    );
    assert_eq!(
        &one_i2[0..4],
        &[128, 128, 128, 255],
        "DXT1 index 2 is the same midpoint, opaque"
    );

    let five = expand(
        TextureFormat::Dxt5,
        4,
        1,
        &dxt5(255, 255, [0; 6], 0x0000, 0xFFFF, indices),
    );
    assert_eq!(
        &five[0..3],
        &[128, 128, 128],
        "DXT5 index 3 with c0 <= c1 is the midpoint (c0 + c1 + 1) / 2, not a hole"
    );
    assert_eq!(five[3], 255, "and its alpha comes from the leading half");

    let two = expand(
        TextureFormat::Dxt5,
        4,
        1,
        &dxt5(255, 255, [0; 6], 0x0000, 0xFFFF, 0xAAAA_AAAA),
    );
    assert_eq!(&two[0..3], &[128, 128, 128], "index 2 is the same midpoint");
}

/// `DXT3`'s 4-bit alpha replicates too: `0xF` is `255`, not `240`.
///
/// Fails on `nibble << 4`, which caps every opaque texel at `240` — a 6 %
/// transparency nothing shows until something blends over it.
#[test]
fn dxt3_alpha_nibbles_replicate() {
    let mut blocks = vec![0u8; 8];
    blocks[0] = 0xF0; // texel 0 = 0x0, texel 1 = 0xF
    blocks.extend_from_slice(&dxt1(0xFFFF, 0xFFFF, 0));
    let out = expand(TextureFormat::Dxt3, 4, 1, &blocks);
    assert_eq!(out[3], 0, "the LOW nibble is texel 0");
    assert_eq!(out[7], 255, "0xF replicates to 255, not 240");
}

/// The four-colour interpolants of `DXT1`, `DXT3` and `DXT5` round up, as the
/// client's blitters do: `(2 c0 + c1 + 1) / 3`, and `DXT3`'s colour half has
/// the rounded midpoint for both middles when `c1 >= c0`.
///
/// Red `c0 = 255`, red `c1 = 8` (5-bit 1): index 2 is
/// `(510 + 8 + 1) / 3 = 173`, where truncation gives 172. The midpoint is 128,
/// not 85/170.
///
/// Fails on the published truncating ramps.
#[test]
fn the_four_colour_interpolants_round_like_the_client() {
    let thirds = dxt1(0xF800, 1 << 11, 0xAAAA_AAAA);
    let midpoint = dxt1(0x0000, 0xFFFF, 0xFFFF_FFFF);
    let opaque_dxt3 = |colour: &[u8]| [&[0xFFu8; 8][..], colour].concat();
    let cases = [
        (
            "DXT1",
            TextureFormat::Dxt1,
            thirds.clone(),
            [173, 0, 0, 255],
        ),
        (
            "DXT5",
            TextureFormat::Dxt5,
            dxt5(255, 255, [0; 6], 0xF800, 1 << 11, 0xAAAA_AAAA),
            [173, 0, 0, 255],
        ),
        (
            "DXT3 thirds",
            TextureFormat::Dxt3,
            opaque_dxt3(&thirds),
            [173, 0, 0, 255],
        ),
        (
            "DXT3 midpoint",
            TextureFormat::Dxt3,
            opaque_dxt3(&midpoint),
            [128, 128, 128, 255],
        ),
    ];
    for (name, format, block, expected) in cases {
        assert_eq!(&expand(format, 4, 1, &block)[0..4], &expected, "{name}");
    }
}

/// `DXT2` and `DXT4` un-premultiply, per the client's decoders: a `DXT3` or
/// `DXT5` decode, then when `a != 0` each channel becomes
/// `min(255, (c * 255 + a / 2) / a)`; when `a == 0` it is left as decoded.
///
/// Colour `(66, 0, 206)` (5-bit red 8, blue 25) at `a = 136`: red
/// `(16830 + 68) / 136 = 124` (no rounding bias gives 123, no divide gives
/// 66), blue clamps to 255. At `a = 0` it stays `(66, 0, 206)`.
///
/// Fails on no un-premultiply (either format), on a missing `a / 2` bias, on a
/// clamp that wraps instead of saturating, and on dividing when `a == 0` (a
/// panic).
#[test]
fn dxt2_and_dxt4_unpremultiply_like_the_client() {
    let colour = (8u16 << 11) | 0b1_1001;
    // Texel 0 has nibble 8, so `a = 136`; texel 1 has nibble 0.
    let mut block = vec![0x08u8, 0, 0, 0, 0, 0, 0, 0];
    block.extend_from_slice(&dxt1(colour, 0, 0));
    let out = expand(TextureFormat::Dxt2, 4, 1, &block);
    assert_eq!(&out[0..4], &[124, 0, 255, 136], "a = 136 un-premultiplies");
    assert_eq!(&out[4..8], &[66, 0, 206, 0], "a = 0 is left as decoded");

    let out = expand(
        TextureFormat::Dxt4,
        4,
        1,
        &dxt5(136, 136, [0; 6], colour, colour, 0),
    );
    assert_eq!(&out[0..4], &[124, 0, 255, 136]);
    let zero = expand(
        TextureFormat::Dxt4,
        4,
        1,
        &dxt5(0, 0, [0; 6], colour, colour, 0),
    );
    assert_eq!(&zero[0..4], &[66, 0, 206, 0]);
}

/// The eight-value alpha ramp has two shapes, chosen by `a0 > a1`.
///
/// Fails on a six-step ramp used where the four-step one belongs, and on
/// missing the `0`/`255` sentinels at indices 6 and 7.
#[test]
fn the_alpha_ramp_has_both_shapes() {
    // a0 <= a1, so indices 6 and 7 are the sentinels.
    // Three bits each, little-endian within the triple: 6, 7, 0, 1.
    let idx = [0b_0011_1110u8, 0b0000_0010, 0, 0, 0, 0];
    let out = expand(
        TextureFormat::Dxt5,
        4,
        1,
        &dxt5(10, 200, idx, 0xFFFF, 0xFFFF, 0),
    );
    assert_eq!(out[3], 0, "index 6 is the zero sentinel");
    assert_eq!(out[7], 255, "index 7 is the full sentinel");
    assert_eq!(out[11], 10, "index 0 is a0");
    assert_eq!(out[15], 200, "index 1 is a1");
}

/// The other ramp shape, where `a0 > a1` and every index interpolates,
/// rounding `(… + 3) / 7` as the client's DXT4/5 decoder does.
///
/// Fails on the truncating published ramp, which gives 38 at index 7.
#[test]
fn the_six_step_ramp_has_no_sentinels() {
    let idx = [0b_0011_1110u8, 0, 0, 0, 0, 0];
    let out = expand(
        TextureFormat::Dxt5,
        4,
        1,
        &dxt5(210, 10, idx, 0xFFFF, 0xFFFF, 0),
    );
    // (2*210 + 5*10 + 3) / 7 = 67, and (210 + 6*10 + 3) / 7 = 39.
    assert_eq!(out[3], 67, "index 6 interpolates when a0 > a1");
    assert_eq!(out[7], 39, "index 7 rounds, where truncation gives 38");
}

/// The four-step ramp (`a0 <= a1`) rounds `(… + 2) / 5`.
///
/// `a0 = 0`, `a1 = 3`: index 2 is `(4*0 + 3 + 2) / 5 = 1`; truncation 0.
///
/// Fails on the truncating ramp.
#[test]
fn the_four_step_ramp_rounds_like_the_client() {
    // Every texel takes index 2: 3-bit 0b010 repeated.
    let idx = [
        0b1001_0010u8,
        0b0010_0100,
        0b0100_1001,
        0b1001_0010,
        0b0010_0100,
        0b0100_1001,
    ];
    let out = expand(
        TextureFormat::Dxt5,
        4,
        1,
        &dxt5(0, 3, idx, 0xFFFF, 0xFFFF, 0),
    );
    assert_eq!(out[3], 1);
}

/// `DXTA` expands to white with the value in alpha, as the client's DXTA
/// decoder writes `value << 24 | 0xFFFFFF`.
///
/// Fails on `(v, v, v, v)` (rgb 77), on `rgb` left at zero, and on an opaque
/// alpha.
#[test]
fn dxta_is_white_with_the_value_in_alpha() {
    let out = expand(TextureFormat::Dxta, 4, 1, &[77u8, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&out[0..4], &[255, 255, 255, 77]);
}

/// `DXTA`'s ramp rounds like `DXT5`'s: `a0 = 0`, `a1 = 3`, index 2 is
/// `(4*0 + 3 + 2) / 5 = 1` where truncation gives 0.
///
/// Fails on the truncating ramp.
#[test]
fn the_dxta_ramp_rounds_like_the_client() {
    let block = [
        0u8,
        3,
        0b1001_0010,
        0b0010_0100,
        0b0100_1001,
        0b1001_0010,
        0b0010_0100,
        0b0100_1001,
    ];
    let out = expand(TextureFormat::Dxta, 4, 1, &block);
    assert_eq!(out[3], 1);
}

/// `DXTN` is a swizzled normal map, as the client's DXT4/5 decoder writes it: a
/// `DXT5` decode, then `v & 0xFFFF | (v >> 8) & 0xFF0000 | 0xFF000000`, i.e.
/// red takes the leading half's value, green and blue stay, and alpha is `255`.
///
/// Leading value 77, colour `(255, 65, 206)`: expect `(77, 65, 206, 255)`.
///
/// Fails on a refusal, on keeping the colour's red (255), and on leaving the
/// value in alpha (77).
#[test]
fn dxtn_puts_the_leading_half_in_red_and_is_opaque() {
    let colour = (31u16 << 11) | (16 << 5) | 0b1_1001;
    let out = expand(
        TextureFormat::Dxtn,
        4,
        1,
        &dxt5(77, 77, [0; 6], colour, colour, 0),
    );
    assert_eq!(&out[0..4], &[77, 65, 206, 255]);
}

/// `DXTL` folds its leading half into the colour with the client's
/// rounding, and comes out opaque.
///
/// L = 147 on every texel (both alpha endpoints 147, every index 0) and
/// red = 206 (5-bit 25, replicated). The client writes
/// `(206 * 147 + 0x80) / 255 = 119`.
///
/// Fails on no fold (206), on truncating `c * L / 255` (118, the GWToolbox
/// `AtexReader` form), and on keeping `L` in alpha (147).
#[test]
fn dxtl_folds_luminance_into_colour_with_the_clients_rounding() {
    let red = 25u16 << 11;
    let out = expand(
        TextureFormat::Dxtl,
        4,
        1,
        &dxt5(147, 147, [0; 6], red, red, 0),
    );
    assert_eq!(&out[0..4], &[119, 0, 0, 255]);
}

/// A level narrower or shorter than one block writes only the texels that
/// exist, and reads exactly one block to do it.
///
/// Fails on a decoder that writes a full 4x4 regardless, which runs off the end
/// of every non-multiple-of-four mip.
#[test]
fn a_partial_edge_block_writes_only_the_texels_that_exist() {
    let out = expand(TextureFormat::Dxt1, 3, 2, &dxt1(0xFFFF, 0x0000, 0));
    assert_eq!(out.len(), 3 * 2 * 4);
    assert!(
        out.as_chunks::<4>()
            .0
            .iter()
            .all(|t| *t == [255, 255, 255, 255])
    );
}

/// A short block stream is refused rather than read past.
///
/// Fails on a `get` replaced by an index.
#[test]
fn a_short_block_stream_is_refused() {
    let mut dst = vec![0u8; rgba8_len(8, 8).unwrap()];
    assert_eq!(
        expand_into(TextureFormat::Dxt1, 8, 8, &[0u8; 8], &mut dst),
        Err(RgbaError::SourceTooShort {
            expected: 32,
            given: 8
        })
    );
}

/// A destination of the wrong size is refused and **not partially
/// filled**, matching `decode_level_into`.
#[test]
fn a_wrong_sized_destination_is_refused_untouched() {
    let mut dst = vec![9u8; 60];
    assert_eq!(
        expand_into(TextureFormat::Dxt1, 4, 4, &[0u8; 8], &mut dst),
        Err(RgbaError::DestinationSize {
            expected: 64,
            given: 60
        })
    );
    assert!(dst.iter().all(|&b| b == 9), "nothing was written");
}

/// A zero-area level is a success that writes nothing.
#[test]
fn a_zero_area_level_writes_nothing() {
    let mut dst = Vec::new();
    assert!(expand_into(TextureFormat::Dxt1, 0, 0, &[], &mut dst).is_ok());
}

/// Every format's expansion agrees with [`rgba8_len`] and with
/// `block_bytes`, swept over the closed set rather than restated.
///
/// Fails on a block size that disagrees with `format.rs`.
#[test]
fn every_expandable_format_consumes_its_own_block_size() {
    for format in TextureFormat::ALL {
        let block = vec![0u8; usize::try_from(format.block_bytes()).unwrap()];
        let mut dst = vec![0u8; rgba8_len(4, 4).unwrap()];
        let result = expand_into(format, 4, 4, &block, &mut dst);
        assert!(result.is_ok(), "{format:?} did not expand: {result:?}");
    }
}
