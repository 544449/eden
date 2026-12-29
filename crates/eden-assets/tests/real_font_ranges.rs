//! The retail bitmap-font census, re-run through `eden_assets::font`.
//!
//! Decodes through Eden's own path: `eden-container` → `eden-compress` →
//! [`DecodedRange`]. It covers language 0, face 0, size step 0, all 13 range
//! files, and asserts **35,171 glyphs, each file exactly `term − first`, modes
//! 0 / 1 / `0xf` = 33,803 / 311 / 1,057**, every byte consumed, and four shape
//! glyphs.
//!
//! `#[ignore]`d: it needs the retail archive. Point `EDEN_GAME_DAT` at it, and
//! set `EDEN_REQUIRE_GAME_DAT=1` where a skip must be a red build rather than a
//! quiet pass.
//!
//! The file ids are the publisher's data.

use eden_assets::font::{DecodedRange, GLYPH_RANGES, GlyphMode};
use eden_container::legacy::LegacyArchive;
use std::fs::File;

use crate::common::{announce_skip, skip_reason};

/// Language 0, size step 0, face 0 — one file id per [`GLYPH_RANGES`] entry.
///
/// **Build constants of one client build, not of the live client.**
/// The runtime path reads them out of the font table in the user's game executable; this test
/// carries them because it checks the codec, not the exe read.
const FACE_0_SIZE_0: [u32; 13] = [
    123_023, 123_043, 281_662, 153_869, 198_020, 152_665, 152_666, 152_669, 123_049, 123_055,
    123_065, 123_067, 152_684,
];

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn face_0_size_0_decodes_to_the_expected_counts() {
    let Some(mut archive) = open_archive() else {
        return;
    };
    let mut total = 0usize;
    let mut modes = [0usize; 3];
    for (i, (&file_id, &range)) in FACE_0_SIZE_0.iter().zip(&GLYPH_RANGES).enumerate() {
        let bytes = archive
            .read_plain(file_id)
            .unwrap_or_else(|e| panic!("range {i} file {file_id}: {e}"));
        let decoded = DecodedRange::decode(&bytes, range)
            .unwrap_or_else(|e| panic!("range {i} file {file_id}: {e}"));
        let expected = usize::try_from(range.term - range.first).unwrap();
        let mut seen = [0usize; 3];
        for g in decoded.glyphs() {
            seen[mode_slot(g.mode)] += 1;
        }
        println!(
            "range {i:2} U+{:04X}..U+{:04X} file {file_id}: {} bytes, {} glyphs, modes 0/1/f = {seen:?}",
            range.first,
            range.term,
            bytes.len(),
            decoded.glyphs().len()
        );
        assert_eq!(decoded.glyphs().len(), expected, "range {i}: glyphs");
        assert_eq!(decoded.consumed(), bytes.len(), "range {i}: bytes");
        total += expected;
        for (m, s) in modes.iter_mut().zip(seen) {
            *m += s;
        }
    }
    assert_eq!(total, 35_171);
    assert_eq!(modes, [33_803, 311, 1_057], "modes 0 / 1 / 0xf");

    // The shape glyphs: (lead, width, height).
    let ascii = DecodedRange::decode(
        &archive.read_plain(FACE_0_SIZE_0[0]).expect("range 0"),
        GLYPH_RANGES[0],
    )
    .expect("range 0 decodes");
    for (ch, want) in [
        ('_', (11, 6, 1)),
        ('|', (0, 6, 12)),
        ('.', (8, 4, 1)),
        ('!', (1, 4, 8)),
    ] {
        let g = ascii.get(ch).expect("in range 0");
        assert_eq!((g.lead, g.width, g.height), want, "{ch:?}");
    }
    // '!' has a clean one-row gap before its dot; '|' is inked on every row.
    let bang = ascii.get('!').unwrap();
    let row_empty = |y| (0..bang.width).all(|x| bang.coverage_at(x, y) == Some(0));
    assert!(row_empty(bang.height - 2) && !row_empty(bang.height - 1));
    let bar = ascii.get('|').unwrap();
    let row_peaks: Vec<u8> = (0..bar.height)
        .map(|y| {
            (0..bar.width)
                .filter_map(|x| bar.coverage_at(x, y))
                .max()
                .unwrap_or(0)
        })
        .collect();
    println!("'|' per-row peak coverage: {row_peaks:?}");
    assert!(row_peaks.iter().all(|&p| p > 0), "{row_peaks:?}");
}

fn mode_slot(mode: GlyphMode) -> usize {
    match mode {
        GlyphMode::RunsFromClear => 0,
        GlyphMode::PerSpanLevel => 1,
        GlyphMode::RunsFromOpaque => 2,
    }
}

/// Opens the archive, or announces a skip and returns `None`.
///
/// # Panics
///
/// If the archive exists but will not open or parse.
fn open_archive() -> Option<LegacyArchive<File>> {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return None;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return None;
            }
            #[allow(clippy::panic, reason = "a test helper; the failure is the report")]
            {
                panic!("open {}: {e}", path.display());
            }
        }
    };
    println!("archive: {}", path.display());
    #[allow(
        clippy::expect_used,
        reason = "a test helper; the failure is the report"
    )]
    Some(LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory"))
}
