//! `setup::art`'s tests: the def scan over a synthetic PE (never bytes cut
//! out of the game executable) with adversarial records beside the good
//! ones, the uniqueness rule, the unpack, and a retail check (`#[ignore]`d).

use eden_exedata::pe::PeImage;
use eden_exedata::synthetic::{PeBuilder, SCN_INIT_READ};

use super::{ArtError, FOLDER_SIZE, ImageDef, LOGO_SIZE, find_defs, launcher_art, the_def, unpack};

/// The `.data` section's RVA and the image base, so a test can write VAs.
const RVA: u32 = 0x2000;
const BASE: u32 = eden_exedata::synthetic::IMAGE_BASE;

fn va(offset: u32) -> u32 {
    BASE.checked_add(RVA)
        .and_then(|data| data.checked_add(offset))
        .expect("a VA inside the image")
}

fn record(w: u32, h: u32, packed: u32, ptr: u32, raw: u32) -> Vec<u8> {
    [w, h, packed, ptr, raw]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

/// A `.data` section laid out as: 0x000 an 8×4 image def (stored: packed =
/// raw = 16) → its bytes at 0x100; 0x014 a **truncated** def (its ptr runs
/// past the section); 0x028 an **oversized** def (2048×4); 0x03c a
/// **non-DXT1** def (rawLen ≠ w·h/2); 0x050 **packed > raw**; 0x064 a zero
/// packed length; 0x078 a 16×16 icon def, stored, bytes at 0x110.
fn image() -> Vec<u8> {
    let mut data = vec![0u8; 0x200];
    let mut put = |at: usize, bytes: &[u8]| data[at..][..bytes.len()].copy_from_slice(bytes);
    put(0x000, &record(8, 4, 16, va(0x100), 16));
    put(0x014, &record(8, 4, 16, va(0x1f8), 16));
    put(0x028, &record(2048, 4, 16, va(0x100), 4096));
    put(0x03c, &record(8, 4, 16, va(0x100), 32));
    put(0x050, &record(8, 4, 17, va(0x100), 16));
    put(0x064, &record(8, 4, 0, va(0x100), 16));
    put(0x078, &record(16, 16, 128, va(0x110), 128));
    put(0x100, &[0xAB; 16]);
    put(0x110, &[0xCD; 128]);
    PeBuilder::new()
        .section(*b".data\0\0\0", RVA, SCN_INIT_READ, data)
        .build()
}

/// Only the well-formed defs are found, at their addresses; every
/// adversarial record beside them is refused.
///
/// Fails when the `read_va(ptr, packed_len)` check is dropped (the truncated
/// def is found), `rawLen == w·h/2` is dropped (the non-DXT1 def), `MAX_SIDE`
/// is raised past 2048 (the oversized def), or `packed_len <= raw_len` is
/// dropped.
#[test]
fn only_well_formed_defs_are_found() {
    let bytes = image();
    let pe = PeImage::parse(&bytes).expect("a synthetic image");
    let defs = find_defs(&pe);
    let at: Vec<(u64, u32, u32)> = defs.iter().map(|d| (d.at, d.w, d.h)).collect();
    assert_eq!(
        at,
        vec![(u64::from(va(0x000)), 8, 4), (u64::from(va(0x078)), 16, 16)]
    );
}

/// A found def unpacks to its blocks (the stored case is a copy), and a def
/// whose bytes do not unpack is an error, not a picture.
///
/// Fails when `unpack` reads `raw_len` bytes from `ptr` instead of unpacking
/// `packed_len` (the corrupt case returns `Ok`).
#[test]
fn a_def_unpacks_and_a_corrupt_one_is_an_error() {
    let bytes = image();
    let pe = PeImage::parse(&bytes).expect("a synthetic image");
    let defs = find_defs(&pe);
    let icon = the_def(&defs, FOLDER_SIZE).expect("one icon");
    let dxt1 = unpack(&pe, &icon).expect("stored");
    assert_eq!((dxt1.w, dxt1.h, dxt1.blocks), (16, 16, vec![0xCD; 128]));

    let corrupt = ImageDef {
        packed_len: 8,
        ..icon
    };
    assert!(matches!(
        unpack(&pe, &corrupt),
        Err(ArtError::Unpack { .. })
    ));
}

/// One def per size is taken; none or two is refused.
///
/// Fails when `the_def` takes the first of two.
#[test]
fn a_size_is_taken_only_when_exactly_one_def_has_it() {
    let def = ImageDef {
        at: 0,
        w: 460,
        h: 136,
        packed_len: 1,
        ptr: 0,
        raw_len: 31_280,
    };
    assert_eq!(the_def(&[def], LOGO_SIZE), Ok(def));
    assert_eq!(
        the_def(&[def, ImageDef { at: 20, ..def }], LOGO_SIZE),
        Err(ArtError::Ambiguous {
            w: 460,
            h: 136,
            count: 2
        })
    );
    assert_eq!(
        the_def(&[], LOGO_SIZE),
        Err(ArtError::Missing { w: 460, h: 136 })
    );
}

/// The launcher's two images: the icon from the synthetic image, the logo
/// missing (no 460×136 def there) without losing the icon; a file that is
/// not a PE is refused.
///
/// Fails when `launcher_art` returns the first error for both (the icon is lost
/// with the logo).
#[test]
fn each_image_is_read_on_its_own() {
    let art = launcher_art(&image()).expect("a PE");
    assert!(matches!(art.logo, Err(ArtError::Missing { .. })));
    assert_eq!(art.folder.map(|d| d.blocks.len()), Ok(128));
    assert!(matches!(
        launcher_art(b"MZ not a PE"),
        Err(ArtError::NotAnImage { .. })
    ));
}

/// The retail check: the user's game executable (`EDEN_GAME_EXE`) holds exactly the
/// five defs of the module docs, and the logo and the icon unpack.
#[test]
#[ignore = "requires the retail Gw.exe in EDEN_GAME_EXE"]
fn the_retail_exe_holds_the_five_defs() {
    let Some(path) = std::env::var_os("EDEN_GAME_EXE") else {
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_EXE unset");
        return;
    };
    let bytes = std::fs::read(path).expect("Gw.exe");
    let pe = PeImage::parse(&bytes).expect("a PE");
    let mut sizes: Vec<(u32, u32)> = find_defs(&pe).iter().map(|d| (d.w, d.h)).collect();
    sizes.sort_unstable();
    assert_eq!(
        sizes,
        vec![(16, 16), (80, 64), (460, 136), (512, 84), (512, 360)]
    );
    let art = launcher_art(&bytes).expect("a PE");
    assert_eq!(art.logo.map(|d| d.blocks.len()), Ok(31_280));
    assert_eq!(art.folder.map(|d| d.blocks.len()), Ok(128));
}
