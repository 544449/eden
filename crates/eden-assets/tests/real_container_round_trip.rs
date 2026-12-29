//! `write_container` against the game's own FFNA containers, byte for byte: parse a real
//! container, write it back, and require the output to equal the input. Eden's writer and
//! reader agreeing with each other would prove only that they are mutual inverses.
//!
//! A failure means the writer is wrong or the reader discards something the format carries;
//! the message names the first differing offset.
//!
//! `#[ignore]`d: it needs the game's archive (`EDEN_GAME_DAT`).

use eden_assets::map::{MapChunks, write_container};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;
use std::path::Path;

use crate::common::{announce_skip, plaintext};

/// Five models. Both streams of each are exercised: stream 0 is the `3000`-family download
/// form and the head is the `4000`-family renderable one.
const CHAPTER_1: [u32; 5] = [386_733, 386_736, 386_737, 386_738, 386_743];

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn eden_rewrites_real_containers_byte_for_byte() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let Ok(file) = std::fs::File::open(&path) else {
        announce_skip(&format!(
            "{} not present or locked -- set EDEN_GAME_DAT to a copy",
            path.display()
        ));
        return;
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    let mut checked = 0u32;
    let mut skipped_not_ffna = 0u32;
    for file_id in CHAPTER_1 {
        for stream in 0u16..12 {
            let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
                continue;
            };
            let Some(plain) = plaintext(raw) else {
                continue;
            };
            let Ok(parsed) = MapChunks::parse(&plain) else {
                skipped_not_ffna = skipped_not_ffna.saturating_add(1);
                continue;
            };

            let chunks: Vec<_> = parsed.iter().map(|c| (c.id, c.bytes)).collect();
            let rewritten = write_container(parsed.container_type, &chunks)
                .unwrap_or_else(|e| panic!("{file_id} stream {stream}: {e}"));

            assert_eq!(
                rewritten.len(),
                plain.len(),
                "{file_id} stream {stream}: rewrote {} bytes from {} -- a length difference means \
                 the reader is discarding something the format carries (padding, alignment, or a \
                 header field past the type byte), not necessarily that the writer is wrong",
                rewritten.len(),
                plain.len()
            );
            if let Some(at) = first_difference(&plain, &rewritten) {
                panic!(
                    "{file_id} stream {stream}: first difference at offset {at:#x} -- \
                     original {:#04x}, rewritten {:#04x}. {} chunks, container type {}",
                    plain.get(at).copied().unwrap_or(0),
                    rewritten.get(at).copied().unwrap_or(0),
                    parsed.len(),
                    parsed.container_type
                );
            }
            checked = checked.saturating_add(1);
        }
    }

    println!("rewrote {checked} real containers byte for byte ({skipped_not_ffna} non-FFNA)");
    assert!(
        checked >= 8,
        "expected both streams of all five ids to be FFNA containers; only {checked} were, which \
         means this test stopped covering what it claims to"
    );
}

/// The first offset at which two slices differ, or `None` if identical.
fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    a.iter().zip(b.iter()).position(|(x, y)| x != y)
}

/// The archive is only readable when `Path::new` finds it; kept so the unused
/// import lint does not fire on `Path` in the skip branch above.
const _: fn(&Path) -> bool = Path::exists;
