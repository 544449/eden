#![no_main]

use eden_assets::texture::dds::{DdsFormat, DdsImage, level_count};
use eden_assets::texture::{DEFAULT_DIMENSION_CAP, rgba8_len};
use libfuzzer_sys::fuzz_target;

// The `DDS ` header reader and its level-0 expansion. 158 of the client's UI
// textures are `DDS `, and the header's `dwSize` is itself an offset: the
// client puts the texels at `dwSize + 4`, so the one offset in the format is
// attacker-controlled.
//
// Properties beyond "never panics":
//
//   1. a successful parse never reports a zero or over-cap dimension, and its
//      level count is in `1..=level_count(w, h)`;
//   2. `level0` is exactly one level long — the texel count times the
//      format's bytes per texel, or whole 4x4 blocks — and lies inside the
//      input, so a wrapped `dwSize + 4` cannot have moved it;
//   3. decoding into an exactly-sized destination either succeeds or refuses
//      `VU 88`, and never writes past the slice; a destination one byte short
//      is refused.
fuzz_target!(|data: &[u8]| {
    let Ok(image) = DdsImage::parse(data) else {
        return;
    };

    let cap = u32::from(DEFAULT_DIMENSION_CAP);
    assert!(image.width > 0 && image.height > 0);
    assert!(image.width <= cap && image.height <= cap);
    assert!(image.levels >= 1 && image.levels <= level_count(image.width, image.height));

    let texels = u64::from(image.width) * u64::from(image.height);
    let expected = match image.format {
        DdsFormat::Block(format) => {
            u64::from(image.width.div_ceil(4))
                * u64::from(image.height.div_ceil(4))
                * u64::from(format.block_bytes())
        }
        other => texels * u64::from(other.bits_per_texel()) / 8,
    };
    assert_eq!(image.level0.len() as u64, expected);
    let start = image.level0.as_ptr() as usize - data.as_ptr() as usize;
    assert!(start >= 0x7c && start + image.level0.len() <= data.len());

    let Some(len) = rgba8_len(image.width, image.height) else {
        return;
    };
    let mut dst = vec![0u8; len];
    match image.decode_level0_into(&mut dst) {
        Ok(()) => assert_ne!(image.format, DdsFormat::V8U8),
        Err(_) => assert_eq!(image.format, DdsFormat::V8U8),
    }
    let mut short = vec![0u8; len - 1];
    assert!(image.decode_level0_into(&mut short).is_err());
});
