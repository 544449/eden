//! The props' baked lightmaps (section 6 of the `Props` chunk,
//! `eden_assets::map::prop_lightmaps`) against every map container in the game's archive.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> cargo test -p eden-assets --test all -- real_prop_lightmaps:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d for the game's archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip into a failure.
//! Map geometry comes from the archive because Eden's container does not serve map containers.
#![allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    reason = "a census over retail bytes"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::map::prop_lightmaps::{
    LIGHTMAP_HEADER_LEN, LIGHTMAP_RECORD_LEN, SECTION_LIGHTMAPS, SECTION_PROPS, lightmaps, sections,
};
use eden_assets::map::{ChunkTag, MAGIC, MapChunks, PropsChunk};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, path_table, plaintext};

/// The FFNA container type byte a **map** carries (`map_content::geometry`'s retail
/// tests name it the same).
const MAP_CONTAINER_TYPE: u8 = 3;

/// Every map's section stream walks to its terminator, section 0 is the instance array, and
/// section 6 names textures for real props. Fails on another framing than `u8 tag + u32 size`,
/// a section 0 that `PropsChunk` does not read, or a record whose prop or name index is out of
/// range.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn every_maps_props_sections_walk_and_name_lightmaps() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            announce_skip(&format!("{}: {e}", path.display()));
            return;
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat");
    let mut seen = BTreeSet::new();
    let records: Vec<(u32, u16)> = archive
        .directory_records()
        .filter(|r| seen.insert(r.mft_index))
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();
    let streams: BTreeMap<u32, u16> = records.iter().copied().collect();
    let mut read = |file_id: u32| -> Option<Vec<u8>> {
        let stream = *streams.get(&file_id)?;
        plaintext(
            archive
                .read_raw(SourceKey::Archive { file_id, stream })
                .ok()?,
        )
    };

    let mut maps = 0_usize;
    let mut with_props = 0_usize;
    let mut with_six = 0_usize;
    let mut tag_sets: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
    let mut instances = 0_usize;
    let mut records_total = 0_usize;
    let mut props_lit = 0_usize;
    let mut name_missing = 0_usize;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut files: BTreeSet<u32> = BTreeSet::new();
    let mut same_as_model = 0_usize;
    let mut failures = Vec::new();
    let mut examples = Vec::new();
    for &(map, _) in &records {
        let Some(plain) = read(map) else { continue };
        if plain.get(0..4) != Some(&MAGIC[..]) || plain.get(4) != Some(&MAP_CONTAINER_TYPE) {
            continue;
        }
        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };
        maps += 1;
        let mut data = None;
        let mut names = None;
        for chunk in chunks.by_tag(ChunkTag::Props) {
            if chunk.id.is_path_table() {
                names = Some(chunk.bytes);
            } else {
                data = Some(chunk.bytes);
            }
        }
        let (Some(data), Some(names)) = (data, names) else {
            continue;
        };
        let Ok(props) = PropsChunk::parse(data) else {
            continue;
        };
        if props.props.is_empty() {
            continue;
        }
        with_props += 1;
        instances += props.props.len();
        let table = path_table(names).unwrap_or_default();
        let walked = match sections(data) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("map {map}: walk {e}"));
                continue;
            }
        };
        *tag_sets
            .entry(walked.iter().map(|s| s.tag).collect())
            .or_default() += 1;
        if let Some(zero) = walked.first().filter(|s| s.tag == SECTION_PROPS) {
            let end = zero.offset + zero.bytes.len();
            if end != props.consumed_bytes {
                failures.push(format!(
                    "map {map}: section 0 ends at {end}, the array at {}",
                    props.consumed_bytes
                ));
            }
        } else {
            failures.push(format!("map {map}: no section 0"));
        }
        let records = match lightmaps(data) {
            Ok(r) => r,
            Err(e) => {
                failures.push(format!("map {map}: section 6 {e}"));
                continue;
            }
        };
        if walked.iter().any(|s| s.tag == SECTION_LIGHTMAPS) {
            with_six += 1;
            let six = walked
                .iter()
                .find(|s| s.tag == SECTION_LIGHTMAPS)
                .map_or(0, |s| s.bytes.len());
            if six != LIGHTMAP_HEADER_LEN + records.len() * LIGHTMAP_RECORD_LEN {
                failures.push(format!(
                    "map {map}: section 6 is {six} bytes for {} records",
                    records.len()
                ));
            }
        }
        records_total += records.len();
        let mut lit = BTreeSet::new();
        for r in &records {
            let Some(prop) = props.props.get(usize::from(r.prop)) else {
                failures.push(format!("map {map}: record names prop {}", r.prop));
                continue;
            };
            lit.insert(r.prop);
            let Some(id) = table.get(usize::from(r.name)).copied().flatten() else {
                name_missing += 1;
                continue;
            };
            if table
                .get(usize::from(prop.filename_index))
                .copied()
                .flatten()
                == Some(id)
            {
                same_as_model += 1;
            }
            if files.insert(id) {
                let kind = read(id).map_or_else(
                    || "unreadable".to_owned(),
                    |bytes| {
                        bytes
                            .get(..4)
                            .map_or_default(|b| String::from_utf8_lossy(b).into_owned())
                    },
                );
                *kinds.entry(kind).or_default() += 1;
            }
            if examples.len() < 6 {
                examples.push(format!(
                    "map {map} prop {} (model index {}) -> file {id}",
                    r.prop, prop.filename_index
                ));
            }
        }
        props_lit += lit.len();
    }
    println!("{maps} map containers, {with_props} with props ({instances} instances)");
    println!("section tag sets: {tag_sets:?}");
    println!(
        "section 6 in {with_six} maps: {records_total} records, {props_lit} props lit, \
         {name_missing} names past the table, {same_as_model} naming the prop's own model"
    );
    println!(
        "{} distinct lightmap files by header: {kinds:?}",
        files.len()
    );
    for e in &examples {
        println!("  {e}");
    }
    assert!(
        failures.is_empty(),
        "{} failures: {failures:#?}",
        failures.len()
    );
    assert!(with_props > 300, "the corpus was not reached: {with_props}");
}
