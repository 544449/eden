//! The terrain texture table against the retail archive.
//!
//! Sweeps every map container in the archive, parses each one's `0x2100_0002`
//! chunk with [`TerrainTextureTable`], and checks it against the `Terrain`
//! data chunk beside it.
//!
//! # What this asserts, and what it only reports
//!
//! The archive changes with game patches, so this test **asserts relations,
//! which are per-payload and survive a patch**, and **reports absolute counts**
//! rather than pinning them.
//!
//! ⚠ **These are per-READ counts, and a read is not a map**: most maps are named
//! by two file ids, so a per-record tally counts them twice.
//!
//! The relations asserted:
//!
//! * every map carries the variant-1 `Terrain` sibling;
//! * it parses;
//! * its length is the tile-type count or one more;
//! * every entry is an encodable pair with a zero terminator.
//!
//! # Retail gating
//!
//! `EDEN_GAME_DAT` names the archive. **`EDEN_REQUIRE_GAME_DAT=1` turns a missing
//! or locked archive into a failure instead of a skip** — without it a sweep
//! that reads nothing reports `ok`. The count
//! assertions below are the second half of that guard: they fail if the walk
//! found no maps, so a run that silently read zero containers cannot pass.

use eden_assets::map::{ChunkTag, MapChunks, TerrainChunk, TerrainTextureTable};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;
use std::collections::{BTreeMap, BTreeSet};

use crate::common::plaintext;

/// The FFNA container type byte that marks a map.
const FFNA_TYPE_MAP: u8 = 3;

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn every_real_map_terrain_texture_table_parses_and_agrees_with_its_terrain_chunk() {
    let Some(file) = open_archive() else {
        return;
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    let mut maps = 0u32;
    let mut with_table = 0u32;
    let mut parsed = 0u32;
    let mut exact = 0u32;
    let mut plus_one = 0u32;
    let mut neither: Vec<(u32, usize, usize)> = Vec::new();
    let mut entries = 0u64;
    let mut unique: BTreeSet<u32> = BTreeSet::new();
    let mut tile_counts: BTreeMap<usize, u32> = BTreeMap::new();

    for (file_id, stream) in ids {
        let Some(plain) = read_map(&mut archive, file_id, stream) else {
            continue;
        };
        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };
        maps = maps.saturating_add(1);

        // A map carries the `Terrain` tag TWICE -- variant 0 is the heightfield
        // and its tile tables, variant 1 is this texture table. Select on the
        // variant, not on position: the sibling is last in most maps.
        let mut data = None;
        let mut table = None;
        for c in chunks.by_tag(ChunkTag::Terrain) {
            if c.id.is_path_table() {
                table = Some(c.bytes);
            } else {
                data = Some(c.bytes);
            }
        }

        let (Some(data), Some(table)) = (data, table) else {
            continue;
        };
        with_table = with_table.saturating_add(1);

        let terrain = TerrainChunk::parse(data)
            .unwrap_or_else(|e| panic!("map {file_id}: terrain data chunk: {e}"));
        let parsed_table = TerrainTextureTable::parse(table)
            .unwrap_or_else(|e| panic!("map {file_id}: terrain texture table: {e}"));
        parsed = parsed.saturating_add(1);

        let count = terrain.tile_type_count();
        *tile_counts.entry(count).or_default() += 1;
        entries = entries.saturating_add(parsed_table.len() as u64);
        unique.extend(parsed_table.ids().iter().map(|f| f.get()));

        match parsed_table.extra_entry(count) {
            Some(false) => exact = exact.saturating_add(1),
            Some(true) => plus_one = plus_one.saturating_add(1),
            None => neither.push((file_id, parsed_table.len(), count)),
        }

        check_every_tile_type_resolves(&parsed_table, count, file_id);
    }

    println!(
        "maps={maps} with_table={with_table} parsed={parsed} \
         exact={exact} plus_one={plus_one} entries={entries} unique={}",
        unique.len()
    );
    println!("tile-type count histogram={tile_counts:?}");

    // The guard against a sweep that read nothing: without this, an archive
    // that yielded zero maps would print zeroes and pass.
    assert!(
        maps > 0,
        "the sweep found no map containers -- it read nothing"
    );
    assert_eq!(
        with_table,
        maps,
        "{} of {maps} maps carry no variant-1 Terrain sibling",
        maps.saturating_sub(with_table)
    );
    assert_eq!(
        parsed, with_table,
        "a terrain texture table failed to parse"
    );
    assert!(
        neither.is_empty(),
        "maps whose table length is neither the tile-type count nor one more \
         (file_id, len, count): {neither:?}"
    );
    assert_eq!(
        exact.saturating_add(plus_one),
        maps,
        "every map must be one of the two shapes"
    );
    assert!(
        plus_one > 0,
        "the one-extra-entry shape did not occur -- 48 of 718 reads (24 of 361 \
         maps) have it in the full archive, and its absence means the sweep or the \
         relation changed"
    );
}

/// Every terrain tile texture the corpus names is in the archive and decodes at
/// every mip level. A wrong inverse of the path-to-id conversion yields
/// plausible-looking ids that name nothing.
///
/// # What this checks, and what would make it go red
///
/// Not "decode returned `Ok`". Three things, each of which a real defect
/// breaks and each counted separately:
///
/// 1. **Every level of every image decodes** — the full mip chain, not level 0.
///    A stage that mishandled a small level would pass a level-0-only sweep.
/// 2. **`PayloadUse::is_exact`** — the ATEX payload's only integrity signal. A
///    desynchronised decode still returns `Ok` and still fills the buffer; it
///    shows up here as a residue the format does not permit.
/// 3. **The decoded level 0 is not uniformly zero.** A decoder that wrote
///    nothing at all would satisfy 1 and 2 and hand back the caller's own
///    zeroed buffer. `the_all_zero_guard_rejects_an_untouched_buffer` is the
///    negative control for this predicate and runs without the archive.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn every_tile_texture_decodes_at_every_level() {
    let Some(file) = open_archive() else {
        return;
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");

    let records: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();
    let stream_of: BTreeMap<u32, u16> = records.iter().copied().collect();
    let unique = tile_texture_ids(&mut archive, &records);

    let mut attempted = 0u32;
    let mut absent: Vec<u32> = Vec::new();
    let mut census = DecodeCensus::default();

    for id in unique.iter().copied() {
        let plain = stream_of
            .get(&id)
            .and_then(|&stream| {
                archive
                    .read_raw(SourceKey::Archive {
                        file_id: id,
                        stream,
                    })
                    .ok()
            })
            .and_then(plaintext);
        let Some(plain) = plain else {
            absent.push(id);
            continue;
        };
        attempted = attempted.saturating_add(1);

        decode_one(&plain, &mut census);
    }

    let DecodeCensus {
        atex_family,
        decoded,
        levels_decoded,
        all_zero,
        inexact,
        ref not_atex,
        ref parse_err,
        ref decode_err,
    } = census;

    println!(
        "tile textures: unique={} attempted={attempted} atex_family={atex_family}          decoded={decoded} levels={levels_decoded} all_zero={all_zero} inexact={inexact}",
        unique.len()
    );
    println!("non-ATEX containers={not_atex:?}");
    println!("parse failures={parse_err:?}");
    println!("decode failures={decode_err:?}");

    assert!(attempted > 0, "the sweep read nothing");
    assert!(
        absent.is_empty(),
        "{} tile texture ids name no readable file in the archive: {:?}",
        absent.len(),
        absent.iter().take(16).collect::<Vec<_>>()
    );
    assert!(
        levels_decoded > 0,
        "no level was decoded -- the sweep would report success having done          nothing, which is the failure this assertion exists for"
    );
    assert!(
        parse_err.is_empty(),
        "an ATEX-family tile texture failed to parse: {parse_err:?}"
    );
    assert!(
        decode_err.is_empty(),
        "a tile texture level failed to decode: {decode_err:?}"
    );
    assert_eq!(inexact, 0, "a decode did not consume its payload exactly");
    assert_eq!(
        all_zero, 0,
        "a decoded level 0 was uniformly zero -- the decoder returned the          caller's own buffer untouched"
    );
    assert_eq!(
        decoded,
        atex_family,
        "{} of {atex_family} ATEX-family tile textures did not fully decode",
        atex_family.saturating_sub(decoded)
    );
}

/// The negative control for the all-zero predicate above.
///
/// Runs without the archive, deliberately: the predicate that guards against a
/// decoder writing nothing is itself worthless if it cannot distinguish a
/// written buffer from an unwritten one, and that is checkable with no retail
/// data at all.
#[test]
fn the_all_zero_guard_rejects_an_untouched_buffer() {
    let untouched = vec![0u8; 65_536];
    assert!(
        untouched.iter().all(|&b| b == 0),
        "an untouched buffer must trip the guard the sweep relies on"
    );

    let mut written = vec![0u8; 65_536];
    if let Some(slot) = written.get_mut(12_345) {
        *slot = 1;
    }
    assert!(
        !written.iter().all(|&b| b == 0),
        "a buffer with one non-zero byte must NOT trip it"
    );
}

/// Every tile type the terrain chunk admits must resolve to a texture, and the
/// first index past the count must not.
///
/// The boundary half is the half that matters: a resolver bounded on the
/// table's own length instead of on the tile-type count would pass the first
/// loop on every map and fail only here, and only on the 48 maps whose table
/// carries an extra entry.
fn check_every_tile_type_resolves(table: &TerrainTextureTable, count: usize, file_id: u32) {
    for tile in 0..count {
        let Ok(tile) = u8::try_from(tile) else {
            break;
        };
        assert!(
            table.texture_for(tile, count).is_some(),
            "map {file_id}: tile type {tile} of {count} has no texture, table len {}",
            table.len()
        );
    }
    if let Ok(past) = u8::try_from(count) {
        assert!(
            table.texture_for(past, count).is_none(),
            "map {file_id}: tile type {past} is past the count {count} and must not resolve"
        );
    }
}

/// Counts one occurrence of `key`, saturating.
///
/// A plain `+= 1` is the workspace's `arithmetic_side_effects` lint, and this
/// helper is outside a `#[test]` fn so the test exemption does not reach it.
fn bump(map: &mut BTreeMap<String, u32>, key: String) {
    let slot = map.entry(key).or_default();
    *slot = slot.saturating_add(1);
}

/// What one sweep of the tile textures found, counted per failure mode.
#[derive(Default)]
struct DecodeCensus {
    atex_family: u32,
    decoded: u32,
    levels_decoded: u64,
    all_zero: u32,
    inexact: u32,
    not_atex: BTreeMap<String, u32>,
    parse_err: BTreeMap<String, u32>,
    decode_err: BTreeMap<String, u32>,
}

/// Decodes one tile texture's whole mip chain into `census`.
///
/// Split out of the sweep so each failure mode is counted at one site: a
/// per-mode tally assembled inline is where two modes quietly become one.
fn decode_one(plain: &[u8], census: &mut DecodeCensus) {
    let magic = plain.get(0..4).unwrap_or_default();
    if magic != b"ATEX" && magic != b"ATTX" {
        bump(
            &mut census.not_atex,
            String::from_utf8_lossy(magic).to_string(),
        );
        return;
    }
    census.atex_family = census.atex_family.saturating_add(1);

    let image = match AtexImage::parse(plain, DEFAULT_DIMENSION_CAP) {
        Ok(i) => i,
        Err(e) => {
            bump(&mut census.parse_err, format!("{e:?}"));
            return;
        }
    };

    let desc = image.desc();
    let mut ok = true;
    for level in 0..desc.levels {
        let Ok(bytes) = usize::try_from(desc.level_bytes(level)) else {
            bump(
                &mut census.decode_err,
                "level does not fit in memory".to_owned(),
            );
            ok = false;
            continue;
        };
        let mut dst = vec![0u8; bytes];
        match image.decode_level_into(level, &mut dst) {
            Ok(use_) => {
                census.levels_decoded = census.levels_decoded.saturating_add(1);
                if !use_.is_exact() {
                    census.inexact = census.inexact.saturating_add(1);
                    ok = false;
                }
                if level == 0 && dst.iter().all(|&b| b == 0) {
                    census.all_zero = census.all_zero.saturating_add(1);
                    ok = false;
                }
            }
            Err(e) => {
                bump(&mut census.decode_err, format!("{e:?}"));
                ok = false;
            }
        }
    }
    if ok {
        census.decoded = census.decoded.saturating_add(1);
    }
}

/// Every distinct `.dat` id the corpus's terrain texture tables name.
///
/// One copy, shared by both sweeps that need it: two walks of the same chain
/// could drift, and a difference between them would look like a decode result.
fn tile_texture_ids(
    archive: &mut LegacyArchive<std::fs::File>,
    records: &[(u32, u16)],
) -> BTreeSet<u32> {
    let mut unique = BTreeSet::new();
    for (file_id, stream) in records.iter().copied() {
        let Some(plain) = read_map(archive, file_id, stream) else {
            continue;
        };
        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };
        for c in chunks.by_tag(ChunkTag::Terrain) {
            if !c.id.is_path_table() {
                continue;
            }
            let Ok(t) = TerrainTextureTable::parse(c.bytes) else {
                continue;
            };
            unique.extend(t.ids().iter().map(|f| f.get()));
        }
    }
    unique
}

/// Opens the archive, honouring `EDEN_REQUIRE_GAME_DAT`.
///
/// Returns `None` only when the archive is genuinely unavailable **and** the
/// caller has not demanded it. A locked archive is told apart from a missing
/// one, because the retail client holds the archive with a share mode that
/// excludes readers and that is not a parser failure.
fn open_archive() -> Option<std::fs::File> {
    let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        eprintln!("skipping: EDEN_GAME_DAT not set");
        return None;
    };
    match std::fs::File::open(&path) {
        Ok(f) => Some(f),
        Err(e) => {
            let msg = format!(
                "{} not readable: {e} -- set EDEN_GAME_DAT to a copy (the retail \
                 client locks the live archive)",
                path.display()
            );
            assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but {msg}");
            eprintln!("skipping: {msg}");
            None
        }
    }
}

/// Reads one directory entry and returns its bytes if it is a map container.
fn read_map(
    archive: &mut LegacyArchive<std::fs::File>,
    file_id: u32,
    stream: u16,
) -> Option<Vec<u8>> {
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    let plain = plaintext(raw)?;
    if plain.get(0..4) != Some(b"ffna") || plain.get(4) != Some(&FFNA_TYPE_MAP) {
        return None;
    }
    Some(plain)
}
