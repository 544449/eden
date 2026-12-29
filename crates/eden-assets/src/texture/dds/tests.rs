use super::{DdsError, DdsFormat, DdsImage, MIN_INPUT_LEN, level_count};
use crate::texture::{DEFAULT_DIMENSION_CAP, TextureFormat, rgba8_len};

const DDSD_REQUIRED: u32 = 0x1007; // CAPS | HEIGHT | WIDTH | PIXELFORMAT (CAPS is not checked)
const DDSD_MIPMAPCOUNT: u32 = 0x2_0000;
const DDPF_ALPHAPIXELS: u32 = 0x1;
const DDPF_ALPHA: u32 = 0x2;
const DDPF_FOURCC: u32 = 0x4;
const DDPF_RGB: u32 = 0x40;
const DDPF_LUMINANCE: u32 = 0x2_0000;
const DDPF_BUMPDUDV: u32 = 0x8_0000;

/// A synthetic header: every field a test varies, and nothing else.
#[derive(Clone, Copy)]
struct Header {
    size: u32,
    flags: u32,
    height: u32,
    width: u32,
    mips: u32,
    pf_size: u32,
    pf_flags: u32,
    fourcc: [u8; 4],
    bits: u32,
    /// R, G, B, A — the file's order.
    masks: [u32; 4],
    caps2: u32,
}

impl Header {
    fn rgb(width: u32, height: u32, bits: u32, masks: [u32; 4], pf_flags: u32) -> Self {
        Self {
            size: 0x7c,
            flags: DDSD_REQUIRED,
            height,
            width,
            mips: 0,
            pf_size: 32,
            pf_flags,
            fourcc: [0; 4],
            bits,
            masks,
            caps2: 0,
        }
    }

    fn argb8888(width: u32, height: u32) -> Self {
        Self::rgb(
            width,
            height,
            32,
            [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000],
            DDPF_RGB | DDPF_ALPHAPIXELS,
        )
    }

    fn fourcc(width: u32, height: u32, fourcc: [u8; 4]) -> Self {
        Self {
            pf_flags: DDPF_FOURCC,
            fourcc,
            bits: 0,
            masks: [0; 4],
            ..Self::argb8888(width, height)
        }
    }

    /// 128 header bytes, then `data`.
    fn bytes(&self, data: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"DDS ");
        let words = [
            self.size,
            self.flags,
            self.height,
            self.width,
            0,
            0,
            self.mips,
        ];
        for w in words {
            b.extend_from_slice(&w.to_le_bytes());
        }
        b.extend_from_slice(&[0; 44]); // dwReserved1[11]
        for w in [self.pf_size, self.pf_flags] {
            b.extend_from_slice(&w.to_le_bytes());
        }
        b.extend_from_slice(&self.fourcc);
        b.extend_from_slice(&self.bits.to_le_bytes());
        for m in self.masks {
            b.extend_from_slice(&m.to_le_bytes());
        }
        for w in [0x1000, self.caps2, 0, 0, 0] {
            b.extend_from_slice(&u32::to_le_bytes(w));
        }
        assert_eq!(b.len(), 128);
        b.extend_from_slice(data);
        b
    }
}

/// What a test reads back from a parse, owned so `bytes` can be a temporary.
struct Parsed {
    format: DdsFormat,
    width: u32,
    height: u32,
    levels: u32,
    level0: Vec<u8>,
}

fn decode(bytes: &[u8]) -> (Parsed, Vec<u8>) {
    let img = DdsImage::parse(bytes).unwrap();
    let mut dst = vec![0u8; rgba8_len(img.width, img.height).unwrap()];
    img.decode_level0_into(&mut dst).unwrap();
    let DdsImage {
        width,
        height,
        format,
        levels,
        level0,
    } = img;
    let parsed = Parsed {
        format,
        width,
        height,
        levels,
        level0: level0.to_vec(),
    };
    (parsed, dst)
}

// ---- well-formed inputs -------------------------------------------------

#[test]
fn a8r8g8b8_is_bgra_in_memory_and_decodes_straight() {
    // Two texels, little-endian ARGB words: BGRA byte order.
    let data = [0x10, 0x20, 0x30, 0x80, 0x01, 0x02, 0x03, 0x00];
    let bytes = Header::argb8888(2, 1).bytes(&data);
    let (img, rgba) = decode(&bytes);
    assert_eq!(img.format, DdsFormat::A8R8G8B8);
    assert_eq!((img.width, img.height, img.levels), (2, 1, 1));
    // Alpha 0 keeps its colour: straight, never premultiplied.
    assert_eq!(rgba, [0x30, 0x20, 0x10, 0x80, 0x03, 0x02, 0x01, 0x00]);
}

#[test]
fn a4r4g4b4_expands_each_nibble_by_seventeen() {
    let h = Header::rgb(
        1,
        1,
        16,
        [0x0f00, 0x00f0, 0x000f, 0xf000],
        DDPF_RGB | DDPF_ALPHAPIXELS,
    );
    // 0xA5C3: a=0xA r=5 g=0xC b=3.
    let bytes = h.bytes(&0xa5c3u16.to_le_bytes());
    let (img, rgba) = decode(&bytes);
    assert_eq!(img.format, DdsFormat::A4R4G4B4);
    assert_eq!(rgba, [0x55, 0xcc, 0x33, 0xaa]);
}

#[test]
fn r5g6b5_rounds_to_nearest_and_is_opaque() {
    let h = Header::rgb(2, 1, 16, [0xf800, 0x07e0, 0x001f, 0], DDPF_RGB);
    let texels = [0xffffu16, 0x0821]; // white; r=1 g=1 b=1
    let data: Vec<u8> = texels.iter().flat_map(|t| t.to_le_bytes()).collect();
    let (img, rgba) = decode(&h.bytes(&data));
    assert_eq!(img.format, DdsFormat::R5G6B5);
    // 1/31 * 255 = 8.2 -> 8; 1/63 * 255 = 4.05 -> 4.
    assert_eq!(rgba, [255, 255, 255, 255, 8, 4, 8, 255]);
}

#[test]
fn a1r5g5b5_alpha_bit_is_zero_or_full() {
    let h = Header::rgb(
        2,
        1,
        16,
        [0x7c00, 0x03e0, 0x001f, 0x8000],
        DDPF_RGB | DDPF_ALPHAPIXELS,
    );
    let data: Vec<u8> = [0x8000u16 | 0x7c00, 0x001f]
        .iter()
        .flat_map(|t| t.to_le_bytes())
        .collect();
    let (img, rgba) = decode(&h.bytes(&data));
    assert_eq!(img.format, DdsFormat::A1R5G5B5);
    assert_eq!(rgba, [255, 0, 0, 255, 0, 0, 255, 0]);
}

#[test]
fn an_alpha_mask_without_an_alpha_flag_is_ignored_and_reads_as_x8r8g8b8() {
    // The client's DDS detect takes the A mask only under DDPF_ALPHAPIXELS or DDPF_ALPHA.
    let mut h = Header::argb8888(1, 1);
    h.pf_flags = DDPF_RGB;
    let (img, rgba) = decode(&h.bytes(&[1, 2, 3, 4]));
    assert_eq!(img.format, DdsFormat::X8R8G8B8);
    assert_eq!(rgba, [3, 2, 1, 255]);
}

#[test]
fn a_24_bit_header_is_classified_by_masks_alone_as_x8r8g8b8() {
    // The client never compares dwRGBBitCount for an RGB format: R8G8B8's
    // masks equal X8R8G8B8's and the first match wins, so the texels are
    // read 4 bytes apiece.
    let h = Header::rgb(
        1,
        1,
        24,
        [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0],
        DDPF_RGB,
    );
    let (img, rgba) = decode(&h.bytes(&[1, 2, 3, 9]));
    assert_eq!(img.format, DdsFormat::X8R8G8B8);
    assert_eq!(img.level0.len(), 4);
    assert_eq!(rgba, [3, 2, 1, 255]);
}

#[test]
fn luminance_formats_replicate_into_rgb() {
    let l8 = Header::rgb(1, 1, 8, [0xff, 0, 0, 0], DDPF_LUMINANCE);
    let (img, rgba) = decode(&l8.bytes(&[0x42]));
    assert_eq!(
        (img.format, rgba.as_slice()),
        (DdsFormat::L8, &[0x42, 0x42, 0x42, 255][..])
    );

    let a8l8 = Header::rgb(
        1,
        1,
        16,
        [0xff, 0, 0, 0xff00],
        DDPF_LUMINANCE | DDPF_ALPHAPIXELS,
    );
    let (img, rgba) = decode(&a8l8.bytes(&[0x42, 0x80]));
    assert_eq!(
        (img.format, rgba.as_slice()),
        (DdsFormat::A8L8, &[0x42, 0x42, 0x42, 0x80][..])
    );

    let a4l4 = Header::rgb(
        1,
        1,
        8,
        [0x0f, 0, 0, 0xf0],
        DDPF_LUMINANCE | DDPF_ALPHAPIXELS,
    );
    let (img, rgba) = decode(&a4l4.bytes(&[0x3c]));
    assert_eq!(
        (img.format, rgba.as_slice()),
        (DdsFormat::A4L4, &[0xcc, 0xcc, 0xcc, 0x33][..])
    );

    // "AL 8": one byte is both luminance and alpha.
    let one_byte = Header::rgb(
        1,
        1,
        8,
        [0xff, 0, 0, 0xff],
        DDPF_LUMINANCE | DDPF_ALPHAPIXELS,
    );
    let (img, rgba) = decode(&one_byte.bytes(&[0x42]));
    assert_eq!(
        (img.format, rgba.as_slice()),
        (DdsFormat::Al8, &[0x42; 4][..])
    );
}

#[test]
fn luminance_ignores_the_green_and_blue_masks() {
    let h = Header::rgb(1, 1, 8, [0xff, 0x1234, 0x5678, 0], DDPF_LUMINANCE);
    assert_eq!(
        DdsImage::parse(&h.bytes(&[7])).unwrap().format,
        DdsFormat::L8
    );
}

#[test]
fn alpha_only_is_a8_with_black_colour() {
    // DDPF_ALPHA zeroes every colour mask before the table lookup.
    let h = Header::rgb(1, 1, 8, [0xff, 0xff, 0xff, 0xff], DDPF_ALPHA);
    let (img, rgba) = decode(&h.bytes(&[0x99]));
    assert_eq!(img.format, DdsFormat::A8);
    assert_eq!(rgba, [0, 0, 0, 0x99]);
}

#[test]
fn v8u8_parses_and_refuses_to_decode_as_colour() {
    let h = Header::rgb(2, 2, 16, [0xff, 0xff00, 0, 0], DDPF_BUMPDUDV);
    let bytes = h.bytes(&[0; 8]);
    let img = DdsImage::parse(&bytes).unwrap();
    assert_eq!(img.format, DdsFormat::V8U8);
    assert_eq!(img.format.gr_pixel_format(), 14);
    let mut dst = vec![0; 16];
    assert!(matches!(
        img.decode_level0_into(&mut dst),
        Err(DdsError::NotColour {
            format: DdsFormat::V8U8
        })
    ));
}

#[test]
fn a_dxt_fourcc_decodes_through_the_block_expander() {
    // One DXT1 block, colour0 = colour1 = pure red (565 0xf800), indices 0.
    let block = [0x00, 0xf8, 0x00, 0xf8, 0, 0, 0, 0];
    let bytes = Header::fourcc(4, 4, *b"DXT1").bytes(&block);
    let (img, rgba) = decode(&bytes);
    assert_eq!(img.format, DdsFormat::Block(TextureFormat::Dxt1));
    assert_eq!(img.level0.len(), 8);
    assert!(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [255, 0, 0, 255])
    );
}

#[test]
fn a_small_block_texture_still_occupies_a_whole_block() {
    let bytes = Header::fourcc(1, 1, *b"DXT5").bytes(&[0; 16]);
    assert_eq!(DdsImage::parse(&bytes).unwrap().level0.len(), 16);
}

#[test]
fn level0_is_exactly_one_level_and_mips_are_counted() {
    let mut h = Header::argb8888(4, 2);
    h.flags |= DDSD_MIPMAPCOUNT;
    h.mips = 3;
    // 4x2 + 2x1 + 1x1 texels.
    let bytes = h.bytes(&[0; 4 * (8 + 2 + 1)]);
    let img = DdsImage::parse(&bytes).unwrap();
    assert_eq!(img.levels, 3);
    assert_eq!(img.level0.len(), 32);
}

#[test]
fn the_legacy_120_byte_header_puts_texels_at_0x7c() {
    let mut h = Header::argb8888(1, 1);
    h.size = 0x78;
    let mut bytes = h.bytes(&[]);
    bytes.truncate(0x7c);
    bytes.extend_from_slice(&[1, 2, 3, 4]);
    let (img, rgba) = decode(&bytes);
    assert_eq!(img.level0, [1, 2, 3, 4]);
    assert_eq!(rgba, [3, 2, 1, 4]);
}

#[test]
fn a_larger_declared_header_moves_the_data_with_it() {
    let mut h = Header::argb8888(1, 1);
    h.size = 0x80;
    let bytes = h
        .bytes(&[0xee; 4])
        .into_iter()
        .chain([1, 2, 3, 4])
        .collect::<Vec<_>>();
    assert_eq!(DdsImage::parse(&bytes).unwrap().level0, [1, 2, 3, 4]);
}

#[test]
fn level_count_follows_the_high_bits() {
    // The level count: high bit + 1, plus one more
    // when the value is not a power of two and its second bit is set.
    assert_eq!(level_count(1, 1), 1);
    assert_eq!(level_count(2, 1), 2);
    assert_eq!(level_count(3, 1), 3);
    assert_eq!(level_count(5, 4), 3);
    assert_eq!(level_count(6, 2), 4);
    assert_eq!(level_count(128, 32), 8);
    assert_eq!(level_count(8192, 8192), 14);
}

#[test]
fn declared_mips_clamp_to_the_level_count() {
    let mut h = Header::argb8888(2, 2);
    h.flags |= DDSD_MIPMAPCOUNT;
    h.mips = u32::MAX;
    let bytes = h.bytes(&[0; 4 * (4 + 1)]);
    assert_eq!(DdsImage::parse(&bytes).unwrap().levels, 2);
}

#[test]
fn a_truncated_mip_chain_drops_the_missing_levels() {
    let mut h = Header::argb8888(4, 4);
    h.flags |= DDSD_MIPMAPCOUNT;
    h.mips = 3;
    // Level 0 (64 bytes) and level 1 (16), but not level 2's 4 bytes.
    let bytes = h.bytes(&[0; 64 + 16 + 3]);
    assert_eq!(DdsImage::parse(&bytes).unwrap().levels, 2);
}

// ---- malformed inputs ---------------------------------------------------

#[test]
fn under_128_bytes_is_refused() {
    let bytes = Header::argb8888(1, 1).bytes(&[]);
    for len in [0, 4, 127] {
        assert!(matches!(
            DdsImage::parse(&bytes[..len]),
            Err(DdsError::TooShort { .. })
        ));
    }
    assert_eq!(MIN_INPUT_LEN, 128);
}

#[test]
fn a_wrong_magic_is_refused() {
    let mut bytes = Header::argb8888(1, 1).bytes(&[0; 4]);
    bytes[3] = 0;
    assert!(matches!(
        DdsImage::parse(&bytes),
        Err(DdsError::BadMagic { .. })
    ));
}

#[test]
fn a_header_size_below_124_other_than_120_is_refused() {
    for size in [0, 0x77, 0x79, 0x7b] {
        let mut h = Header::argb8888(1, 1);
        h.size = size;
        assert!(
            matches!(
                DdsImage::parse(&h.bytes(&[0; 8])),
                Err(DdsError::HeaderSize { .. })
            ),
            "size {size:#x}"
        );
    }
}

#[test]
fn a_header_size_past_the_end_is_refused_without_overflow() {
    for size in [0x1000, u32::MAX - 3, u32::MAX] {
        let mut h = Header::argb8888(1, 1);
        h.size = size;
        assert!(
            matches!(
                DdsImage::parse(&h.bytes(&[0; 8])),
                Err(DdsError::DataOffset { .. })
            ),
            "size {size:#x}"
        );
    }
}

#[test]
fn missing_required_flags_are_refused() {
    for drop in [0x2, 0x4, 0x1000] {
        let mut h = Header::argb8888(1, 1);
        h.flags &= !drop;
        assert!(matches!(
            DdsImage::parse(&h.bytes(&[0; 4])),
            Err(DdsError::MissingFlags { .. })
        ));
    }
}

#[test]
fn a_zero_mip_count_under_the_mip_flag_is_refused() {
    let mut h = Header::argb8888(1, 1);
    h.flags |= DDSD_MIPMAPCOUNT;
    h.mips = 0;
    assert!(matches!(
        DdsImage::parse(&h.bytes(&[0; 4])),
        Err(DdsError::ZeroMipCount)
    ));
}

#[test]
fn a_pixel_format_size_other_than_32_is_refused() {
    let mut h = Header::argb8888(1, 1);
    h.pf_size = 24;
    assert!(matches!(
        DdsImage::parse(&h.bytes(&[0; 4])),
        Err(DdsError::PixelFormatSize { size: 24 })
    ));
}

#[test]
fn a_fourcc_without_its_flag_or_a_flag_without_a_fourcc_is_refused() {
    let mut no_flag = Header::fourcc(4, 4, *b"DXT1");
    no_flag.pf_flags = 0;
    let mut no_code = Header::fourcc(4, 4, [0; 4]);
    no_code.pf_flags = DDPF_FOURCC;
    for h in [no_flag, no_code] {
        assert!(matches!(
            DdsImage::parse(&h.bytes(&[0; 16])),
            Err(DdsError::FourccFlagMismatch { .. })
        ));
    }
}

#[test]
fn an_unknown_fourcc_is_refused() {
    for code in [*b"DXT6", *b"ATI2", *b"dxt1"] {
        assert!(matches!(
            DdsImage::parse(&Header::fourcc(4, 4, code).bytes(&[0; 16])),
            Err(DdsError::UnknownFourcc { .. })
        ));
    }
}

#[test]
fn a_bump_format_other_than_v8u8_is_refused() {
    for (bits, masks) in [
        (32, [0xff, 0xff00, 0, 0]),
        (16, [0xff00, 0xff, 0, 0]),
        (16, [0x1f, 0x3e0, 0, 0]),
    ] {
        let h = Header::rgb(1, 1, bits, masks, DDPF_BUMPDUDV);
        assert!(matches!(
            DdsImage::parse(&h.bytes(&[0; 4])),
            Err(DdsError::BumpFormat { .. })
        ));
    }
}

#[test]
fn masks_no_client_format_matches_are_refused() {
    for (flags, masks) in [
        (DDPF_RGB, [0xff, 0xff00, 0, 0]), // VU88's masks without the bump flag
        (DDPF_RGB, [0, 0, 0, 0]),
        (
            DDPF_RGB | DDPF_ALPHAPIXELS,
            [0xff, 0xff00, 0xff_0000, 0xff00_0000],
        ), // ABGR order
        (DDPF_LUMINANCE, [0xffff, 0, 0, 0]),
        (DDPF_ALPHA | DDPF_LUMINANCE, [0xff, 0, 0, 0xff]),
    ] {
        let h = Header::rgb(1, 1, 16, masks, flags);
        assert!(
            matches!(
                DdsImage::parse(&h.bytes(&[0; 4])),
                Err(DdsError::UnknownMasks { .. })
            ),
            "{flags:#x} {masks:x?}"
        );
    }
}

#[test]
fn cube_maps_and_volumes_are_refused() {
    for caps2 in [0x200, 0x200 | 0xfc00, 0x20_0000] {
        let mut h = Header::argb8888(1, 1);
        h.caps2 = caps2;
        assert!(matches!(
            DdsImage::parse(&h.bytes(&[0; 4])),
            Err(DdsError::NotFlat { .. })
        ));
    }
}

#[test]
fn zero_and_oversized_dimensions_are_refused() {
    for (w, h) in [(0, 1), (1, 0), (0, 0)] {
        assert!(matches!(
            DdsImage::parse(&Header::argb8888(w, h).bytes(&[0; 4])),
            Err(DdsError::DegenerateDimensions { .. })
        ));
    }
    let over = u32::from(DEFAULT_DIMENSION_CAP) + 1;
    for (w, h) in [(over, 1), (1, over), (u32::MAX, u32::MAX)] {
        assert!(matches!(
            DdsImage::parse(&Header::argb8888(w, h).bytes(&[0; 4])),
            Err(DdsError::DimensionsOverCap { .. })
        ));
    }
}

#[test]
fn a_truncated_level0_is_refused() {
    let bytes = Header::argb8888(2, 2).bytes(&[0; 15]);
    assert!(matches!(
        DdsImage::parse(&bytes),
        Err(DdsError::Truncated {
            needed: 16,
            available: 15
        })
    ));
    let bytes = Header::fourcc(8, 8, *b"DXT3").bytes(&[0; 63]);
    assert!(matches!(
        DdsImage::parse(&bytes),
        Err(DdsError::Truncated { .. })
    ));
}

/// The fuzz target's properties over deterministic mutations of valid
/// headers, so they run in every `cargo test` and not only under
/// `cargo fuzz`.
#[test]
fn mutated_headers_never_panic_and_keep_level0_inside_the_input() {
    let seeds = [
        Header::argb8888(8, 4).bytes(&[0x5a; 8 * 4 * 4 + 64]),
        Header::fourcc(8, 8, *b"DXT5").bytes(&[0xa5; 64 + 16]),
        Header::rgb(4, 4, 16, [0xff, 0xff00, 0, 0], DDPF_BUMPDUDV).bytes(&[1; 32]),
        Header::rgb(
            4,
            4,
            8,
            [0xff, 0, 0, 0xff],
            DDPF_LUMINANCE | DDPF_ALPHAPIXELS,
        )
        .bytes(&[2; 16]),
    ];
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut parsed = 0;
    for round in 0..20_000 {
        let mut bytes = seeds[round % seeds.len()].clone();
        for _ in 0..=next() % 4 {
            let at = usize::try_from(next() % 132).unwrap();
            let value = next();
            match value % 3 {
                0 => {
                    if let Some(byte) = bytes.get_mut(at) {
                        *byte = value.to_le_bytes()[1];
                    }
                }
                1 => bytes.truncate(usize::try_from(next()).unwrap() % bytes.len() + 1),
                _ => {
                    if at + 4 <= bytes.len() {
                        let word = [0, 1, 0x7c, 0xffff_ffff, 0x8000_0000]
                            [usize::try_from(value >> 8).unwrap() % 5];
                        bytes[at..at + 4].copy_from_slice(&u32::to_le_bytes(word));
                    }
                }
            }
        }
        let Ok(img) = DdsImage::parse(&bytes) else {
            continue;
        };
        parsed += 1;
        assert!(img.levels >= 1 && img.levels <= level_count(img.width, img.height));
        let start = img.level0.as_ptr() as usize - bytes.as_ptr() as usize;
        assert!(start >= 0x7c && start + img.level0.len() <= bytes.len());
        let mut dst = vec![0; rgba8_len(img.width, img.height).unwrap()];
        assert_eq!(
            img.decode_level0_into(&mut dst).is_err(),
            img.format == DdsFormat::V8U8
        );
    }
    assert!(
        parsed > 1000,
        "mutations should mostly keep a valid header: {parsed}"
    );
}

#[test]
fn a_wrongly_sized_destination_is_refused() {
    let bytes = Header::argb8888(2, 2).bytes(&[0; 16]);
    let img = DdsImage::parse(&bytes).unwrap();
    for len in [0, 15, 17] {
        let mut dst = vec![0; len];
        assert!(matches!(
            img.decode_level0_into(&mut dst),
            Err(DdsError::DestinationSize { expected: 16, .. })
        ));
    }
    let bytes = Header::fourcc(4, 4, *b"DXT1").bytes(&[0; 8]);
    let img = DdsImage::parse(&bytes).unwrap();
    let mut dst = vec![0; 63];
    assert!(img.decode_level0_into(&mut dst).is_err());
}

// ---- the retail archive -------------------------------------------------

/// Every UI-art texture the client names, plus the six system
/// cursors: 106 ids, 80 of them `DDS `.
#[allow(
    clippy::unreadable_literal,
    reason = "file ids, spelled as the archive's ids are usually written"
)]
const CHROME_IDS: [u32; 106] = [
    134731, 134712, 158484, 293020, 293021, 134711, 134710, 134733, 388480, 143778, 143762, 111776,
    134732, 164469, 144524, 156340, 134697, 191395, 134698, 143005, 284000, 134721, 134722, 134720,
    134714, 134702, 195338, 382135, 382137, 134705, 134704, 134703, 134700, 134709, 134708, 134707,
    134699, 134713, 300838, 134715, 134716, 134717, 8959, 134723, 134724, 386884, 386886, 386888,
    386890, 134725, 134726, 134727, 134728, 134729, 205451, 134730, 205452, 294789, 329728, 143760,
    388482, 193142, 122679, 122681, 122683, 151817, 344369, 151819, 151818, 151820, 108147, 31522,
    143780, 205419, 205420, 205421, 205422, 198581, 198582, 205426, 205427, 205428, 205429, 205430,
    205431, 205432, 205433, 205434, 205435, 205436, 143021, 143022, 143023, 143024, 265556, 265565,
    265566, 265567, 265568, 265569, 8957, 134682, 134688, 134690, 134692, 134694,
];

/// The one 16-bit two-channel texture, a pregame backdrop.
const VU88_ID: u32 = 157_020;

/// Every `DDS ` chrome id parses and decodes, with the expected formats;
/// `157020` is `VU 88`.
#[test]
#[ignore = "requires the real Gw.dat; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn every_retail_dds_chrome_texture_decodes() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let mut archive = match eden_container::legacy::LegacyArchive::open_path(&path) {
        Ok(archive) => archive,
        Err(error) => {
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 and {} would not open: {error}",
                path.display()
            );
            println!(
                "SKIPPED -- NOT A PASS: {} would not open ({error}).",
                path.display()
            );
            return;
        }
    };

    let mut formats = std::collections::BTreeMap::<String, u32>::new();
    let mut dds = 0u32;
    for id in CHROME_IDS {
        let plain = archive
            .read_plain(id)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        if plain.get(..4) != Some(b"DDS ") {
            continue;
        }
        dds += 1;
        let img = DdsImage::parse(&plain).unwrap_or_else(|e| panic!("{id}: {e}"));
        let mut rgba = vec![0u8; rgba8_len(img.width, img.height).unwrap()];
        img.decode_level0_into(&mut rgba)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(
            matches!(img.format, DdsFormat::A8R8G8B8 | DdsFormat::A4R4G4B4),
            "{id}: {:?}",
            img.format
        );
        *formats.entry(format!("{:?}", img.format)).or_default() += 1;
    }
    println!("{dds} DDS chrome ids of {}: {formats:?}", CHROME_IDS.len());
    // The retail archive: 80 (71 A8R8G8B8, 9 A4R4G4B4).
    assert_eq!(dds, 80, "DDS chrome ids");

    let plain = archive.read_plain(VU88_ID).unwrap();
    let img = DdsImage::parse(&plain).unwrap();
    assert_eq!(img.format, DdsFormat::V8U8, "{VU88_ID}");
    println!(
        "{VU88_ID}: {}x{} {:?}, {} levels",
        img.width, img.height, img.format, img.levels
    );
}

/// **The packed walks are the stated result**: the RGB walk in ordinal order
/// (4, 24 and 25 included but shadowed) and the luminance walk, each row's
/// masks as `[B, G, R, A]`; the lookup returns the first match.
#[test]
fn the_generated_mask_walks_are_the_stated_result() {
    use DdsFormat::X8R8G8B8;
    use DdsFormat::{A1R5G5B5, A4L4, A4R4G4B4, A8, A8L8, A8R8G8B8, Al8, L8, R5G6B5, X1R5G5B5};
    let rgb: Vec<_> = DdsFormat::walk(false).collect();
    assert_eq!(
        rgb,
        [
            (Some(A8R8G8B8), [0xff, 0xff00, 0x00ff_0000, 0xff00_0000]),
            (Some(X8R8G8B8), [0xff, 0xff00, 0x00ff_0000, 0]),
            (Some(A4R4G4B4), [0xf, 0xf0, 0xf00, 0xf000]),
            (Some(A1R5G5B5), [0x1f, 0x3e0, 0x7c00, 0x8000]),
            (None, [0xff, 0xff00, 0x00ff_0000, 0]),
            (Some(R5G6B5), [0x1f, 0x7e0, 0xf800, 0]),
            (Some(X1R5G5B5), [0x1f, 0x3e0, 0x7c00, 0]),
            (Some(A8), [0, 0, 0, 0xff]),
            (None, [0xff, 0xff00, 0x00ff_0000, 0xff00_0000]),
            (None, [0xff, 0xff00, 0x00ff_0000, 0]),
        ]
    );
    let luminance: Vec<_> = DdsFormat::walk(true).collect();
    assert_eq!(
        luminance,
        [
            (Some(A8L8), [0, 0, 0xff, 0xff00]),
            (Some(A4L4), [0, 0, 0xf, 0xf0]),
            (Some(Al8), [0, 0, 0xff, 0xff]),
            (Some(L8), [0, 0, 0xff, 0]),
        ]
    );
    // Shadowed rows never win: their masks find the earlier format.
    assert_eq!(
        DdsFormat::from_masks([0xff, 0xff00, 0x00ff_0000, 0], false),
        Some(X8R8G8B8)
    );
    assert_eq!(DdsFormat::from_masks([0, 0, 0xff, 0], true), Some(L8));
    assert_eq!(DdsFormat::from_masks([0, 0, 0xff, 0], false), None);
}
