#![no_main]

use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};
use libfuzzer_sys::fuzz_target;

// The ATEX/ATTX container walker and its literal decode. `AtexImage::parse`
// consumes an attacker-controlled `u32 size` per level record and two `u16`
// dimensions straight off the input, and the same records reach Eden from the
// file service as well as from the archive (see the module docs' "Attacker
// model"), so this is a network-reachable parser.
//
// Four properties:
//
//   1. arbitrary bytes never panic — parse always returns `Ok` or a structured
//      `AtexError`;
//   2. a successful parse never claims more than 16 levels, whatever the input
//      length, and never claims a zero dimension;
//   3. `decode_level_into` with a destination sized from the descriptor never
//      panics, never over-reads the borrowed payload, and never writes outside
//      the slice it was given;
//   4. it always **terminates**. The sub-code stages are driven by a
//      run-length code read from the payload, and a corrupt payload is exactly
//      an adversarial symbol stream. Every stage advances its block index by
//      at least one per symbol and stops at the level's block count, so the
//      work is bounded by the destination size rather than by anything the
//      bit stream says — but that is the property a fuzzer should be trying to
//      break, so it is stated.
fuzz_target!(|data: &[u8]| {
    let Ok(image) = AtexImage::parse(data, DEFAULT_DIMENSION_CAP) else {
        return;
    };

    let desc = image.desc();
    assert!(desc.width > 0 && desc.height > 0);
    assert!(usize::from(desc.levels) <= eden_assets::texture::MAX_LEVELS);
    assert_eq!(usize::from(desc.levels), image.levels().len());

    // Decode every level into an exactly-sized destination. The cap keeps this
    // bounded: at 8192px the whole chain is under 90 MB, and a fuzz corpus
    // reaching that needs a header declaring it.
    for level in 0..desc.levels {
        let Ok(len) = usize::try_from(desc.level_bytes(level)) else {
            continue;
        };
        let mut dst = vec![0u8; len];
        if let Ok(used) = image.decode_level_into(level, &mut dst) {
            // The decode never claims to have read more of the payload than
            // the payload holds. `residue` is a `saturating_sub`, so a
            // violation would silently read zero rather than underflow.
            assert!(used.words_read <= used.words);
            assert!(used.literal_words <= used.words_read);
        }
    }

    // A destination one byte off must be refused rather than written past.
    if desc.levels > 0 {
        let len = usize::try_from(desc.level_bytes(0)).unwrap_or(0);
        let mut short = vec![0u8; len.saturating_sub(1)];
        assert!(image.decode_level_into(0, &mut short).is_err());
    }
});
