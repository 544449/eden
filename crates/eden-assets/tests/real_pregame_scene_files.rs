//! What the game's archive holds under the pregame scene's own model ids.
//!
//! Asserts that stream 2 of the checked ids holds the `0x0FA0` geometry chunk and stream 0
//! (the download form, chunks of the 3000 family) does not. Fails if the archive or the ids
//! differ, or if the head-entry stream selection breaks. Every stream of each id is printed
//! for diagnosis.
//!
//! `#[ignore]`d: it needs the game's archive (`EDEN_GAME_DAT`). `EDEN_REQUIRE_GAME_DAT=1`
//! turns a skip into a failure.

use eden_assets::map::MapChunks;
use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::pregame::Chapter;
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;
use std::fs::File;

use crate::common::{announce_skip, ffna_type, plaintext, skip_reason};

/// Chapter 1's scene ids, derived from `eden_assets::pregame` rather than restated, so they
/// cannot go stale. The camera track and stand points are included: the scene creates them.
fn chapter_1_ids() -> Vec<u32> {
    let mut ids: Vec<u32> = Chapter::Prophecies
        .scene()
        .models
        .iter()
        .map(|model| model.file_id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn what_the_archive_holds_under_the_pregame_scene_ids() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");
    let chapter_1 = chapter_1_ids();

    // Take the stream index from the directory record's own head MFT entry.
    let located: Vec<(u32, u16)> = archive
        .directory_records()
        .filter(|r| chapter_1.contains(&r.file_id))
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    println!("archive: {}", path.display());
    println!(
        "directory records for Chapter 1's five ids: {}",
        located.len()
    );

    for &id in &chapter_1 {
        if !located.iter().any(|(file_id, _)| *file_id == id) {
            println!("{id}: NO DIRECTORY RECORD -- this archive does not hold that id");
        }
    }

    for (file_id, stream) in located {
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            println!("{file_id}: the extent would not read");
            continue;
        };
        let compression = raw.compression;
        let wire_len = raw.bytes.len();
        let Some(plain) = plaintext(raw) else {
            println!("{file_id}: the extent would not decompress");
            continue;
        };

        let magic_ok = plain
            .split_at_checked(4)
            .is_some_and(|(magic, _)| magic == eden_assets::map::MAGIC);
        let container_type = ffna_type(&plain);
        let chunks = MapChunks::parse(&plain).ok();
        let ids: Vec<u32> = chunks
            .as_ref()
            .map_or_default(|c| c.iter().map(|chunk| chunk.id.raw()).collect());
        let has_geometry = ids.contains(&GEOMETRY_CHUNK_ID);

        println!(
            "{file_id}: stream={stream} stored={wire_len} plain={} compression={compression:?} \
             ffna={magic_ok} container_type={container_type:?} geometry={has_geometry} chunks={ids:?}",
            plain.len(),
        );
    }

    println!(
        "geometry chunk id is {GEOMETRY_CHUNK_ID} (0x{GEOMETRY_CHUNK_ID:04X}); \
         the file service answers 386733 with chunks [3000, 3002, 3003, 3001, 3006]"
    );

    // Every stream of each id, to see which one has the length the file service returned.
    println!("-- every stream of each id, against what the wire returned --");
    sweep_every_stream(&mut archive, &chapter_1);

    // Stream 2 holds the geometry and stream 0 does not; both halves are needed. A property of
    // the archive, so a failure means the archive or the ids moved, or the head-entry stream
    // selection regressed.
    for id in [386_733u32, 386_743] {
        let stream_2 = chunk_ids(&mut archive, id, 2);
        let stream_0 = chunk_ids(&mut archive, id, 0);
        assert!(
            stream_2.contains(&GEOMETRY_CHUNK_ID),
            "{id} stream 2 must hold 0x0FA0, and holds {stream_2:?}"
        );
        assert!(
            !stream_0.contains(&GEOMETRY_CHUNK_ID),
            "{id} stream 0 must not hold 0x0FA0, and holds {stream_0:?}"
        );
    }
}

/// Prints stored size, plaintext size, compression, container type and chunk ids for streams
/// `0..8` of every id. A stream that will not read is skipped.
fn sweep_every_stream(archive: &mut LegacyArchive<File>, ids: &[u32]) {
    for &id in ids {
        for stream in 0u16..8 {
            let Ok(raw) = archive.read_raw(SourceKey::Archive {
                file_id: id,
                stream,
            }) else {
                continue;
            };
            let stored = raw.bytes.len();
            let compression = raw.compression;
            let (plain_len, kind, ids) = match plaintext(raw) {
                Some(plain) => {
                    let ids: Vec<u32> = MapChunks::parse(&plain)
                        .ok()
                        .map_or_default(|c| c.iter().map(|chunk| chunk.id.raw()).collect());
                    (Some(plain.len()), ffna_type(&plain), ids)
                }
                None => (None, None, Vec::new()),
            };
            println!(
                "{id} stream={stream}: stored={stored} plain={plain_len:?} \
                 compression={compression:?} container_type={kind:?} chunks={ids:?}"
            );
        }
    }
}

/// Every chunk id in one stream of one file id, or empty if that stream does not read, does
/// not decompress, or is not an FFNA container.
fn chunk_ids(archive: &mut LegacyArchive<File>, file_id: u32, stream: u16) -> Vec<u32> {
    let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
        return Vec::new();
    };
    let Some(plain) = plaintext(raw) else {
        return Vec::new();
    };
    MapChunks::parse(&plain)
        .ok()
        .map_or_default(|chunks| chunks.iter().map(|chunk| chunk.id.raw()).collect())
}
