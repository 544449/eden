#![no_main]

use eden_assets::texmod::image::decode;
use libfuzzer_sys::fuzz_target;

// A pack entry's image (`.dds`, `.tga`, `.bmp`) from arbitrary bytes. A
// replacement image is untrusted input from the internet.
//
// Properties beyond "never panics":
//
//   1. a decode has a non-zero size within the texture cap, and at least
//      one level;
//   2. each level is exactly `max(1, w >> n) * max(1, h >> n) * 4` bytes,
//      so no reader returns a partial or oversized image.
fuzz_target!(|data: &[u8]| {
    for ext in ["dds", "tga", "bmp"] {
        let Ok(image) = decode(ext, data) else {
            continue;
        };
        assert!(image.width > 0 && image.height > 0);
        assert!(image.width <= 8192 && image.height <= 8192);
        assert!(!image.levels.is_empty());
        for (n, level) in (0_u32..).zip(&image.levels) {
            let w = (image.width >> n).max(1) as usize;
            let h = (image.height >> n).max(1) as usize;
            assert_eq!(level.len(), w * h * 4);
        }
    }
});
