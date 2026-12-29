//! The textured terrain path over every retail map, not one.
//!
//! The picture test proves the chain end to end on **one** map; the explorer
//! meets all of them.
//!
//! This sweep runs the palette, the variation resolution, the surface and
//! `build_textured` over the whole corpus and counts every outcome separately.
//! It does not touch a GPU: the question is whether the CPU half refuses, not
//! whether it rasterises.
//!
//! # What it is for, concretely
//!
//! Three questions a caller wiring this into a UI has to answer, and which
//! cannot be answered honestly from one map:
//!
//! 1. **How many maps fail, and for what distinct reasons?** A UI needs a
//!    known state per reason, not a single "did not load".
//! 2. **Does any map have a decreasing tag 4** (`priorities_are_non_decreasing`)?
//!    Layers are ordered by priority, so nothing depends on it; no retail map
//!    has one, and it is kept as a count.
//! 3. **Does any map exceed the palette bound**, or carry no tile types at
//!    all?
//!
//! # Counted by MFT slot, not by file id
//!
//! Most maps are named by two file ids, so sweeping directory records would run
//! them twice and report a doubled denominator.

// Every helper here serves the `#[test]` above it, and a panic in one IS the
// test failing. `clippy.toml` exempts test functions but not their helpers.
#![allow(clippy::expect_used, clippy::arithmetic_side_effects)]

use crate::shared::plaintext;
use eden_assets::map::{ChunkTag, MapChunks, TerrainChunk, TerrainTextureTable};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, build_textured};
use std::collections::{BTreeMap, BTreeSet};

const FFNA_TYPE_MAP: u8 = 3;

/// Cells a side per patch. 64 is the picture test's, so the sweep exercises
/// the same patching the explorer would use.
const PATCH_CELLS: u32 = 64;

#[test]
#[ignore = "requires the retail archive (4.2 GB), not present in CI"]
#[allow(
    clippy::too_many_lines,
    reason = "one linear pass per map -- terrain, palette, surface, heights,               mesh -- with every outcome counted at its own site. Splitting it               would separate a counter from the step it counts, which is the               defect the per-mode tally exists to avoid"
)]
fn every_retail_map_builds_a_textured_mesh() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        eprintln!("skipping: EDEN_GAME_DAT not set");
        return;
    };
    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 but {}: {e}",
                path.display()
            );
            eprintln!("skipping: {}: {e}", path.display());
            return;
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse the archive");

    let records: Vec<(u32, u16, u32)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index), r.mft_index))
        })
        .collect();

    // The corpus count, as this sweep itself sees it: directory records, map
    // reads and maps are different counts.
    let directory_records = records.len();
    let mut map_reads = 0_u64;
    let mut slots_by_read: BTreeMap<u32, u32> = BTreeMap::new();

    let mut seen_slots: BTreeSet<u32> = BTreeSet::new();
    let mut maps = 0u32;
    let mut meshed = 0u32;
    let mut refusals: BTreeMap<String, u32> = BTreeMap::new();
    let mut no_tile_types = Vec::new();
    let mut priorities_decrease = Vec::new();
    let mut slice_counts: BTreeMap<usize, u32> = BTreeMap::new();
    let mut unblended = Vec::new();
    let mut biggest = (0u64, 0u32);
    let mut total_vertices = 0u64;
    let mut surface_extent_fired = Vec::new();
    let mut variation_extent_wrong = Vec::new();
    let mut too_many_slices = Vec::new();
    // (5) Cells whose tile-type byte has no texture-table entry, past the
    // tile-type count or past the table: Eden's fallback for one is a choice of
    // its own, so count whether it occurs.
    let mut unmapped_cells = 0_u64;
    let mut maps_with_unmapped: Vec<u32> = Vec::new();
    let mut max_tile_byte = 0_u8;

    for (file_id, stream, slot) in records {
        let first_time = seen_slots.insert(slot);
        let Some(plain) = read_map(&mut archive, file_id, stream) else {
            continue;
        };
        // Counted BEFORE the dedup: this is the read/multiset population, the
        // one a per-file-id walk sees.
        map_reads += 1;
        *slots_by_read.entry(slot).or_default() += 1;
        if !first_time {
            continue;
        }
        let Ok(chunks) = MapChunks::parse(&plain) else {
            continue;
        };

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
        let Ok(terrain) = TerrainChunk::parse(data) else {
            continue;
        };
        let Ok(table) = TerrainTextureTable::parse(table) else {
            continue;
        };
        maps += 1;

        let count = terrain.tile_type_count();
        if count == 0 {
            no_tile_types.push(file_id);
        }

        let mut ids = Vec::with_capacity(count);
        let mut priorities = Vec::with_capacity(count);
        for tile in 0..count {
            let Ok(tile) = u8::try_from(tile) else { break };
            ids.push(
                table
                    .texture_for(tile, count)
                    .map_or(0, eden_assets::map::FileId::get),
            );
            priorities.push(terrain.blend_priority(tile).unwrap_or(0));
        }

        let layout = match TerrainTextureLayout::new(&ids, &priorities) {
            Ok(l) => l,
            Err(e) => {
                bump(&mut refusals, format!("layout: {e:?}"));
                continue;
            }
        };
        if !layout.priorities_are_non_decreasing() {
            priorities_decrease.push(file_id);
        }
        *slice_counts.entry(layout.slice_count()).or_default() += 1;

        // Cells for the tile map, `dim + 1` vertices for the heights -- the
        // pairing `build_textured`'s `SurfaceExtent` guard enforces.
        let (dim_x, dim_y) = (terrain.dim_x.get(), terrain.dim_y.get());
        let cells = (dim_x as usize) * (dim_y as usize);
        let mut tiles = Vec::with_capacity(cells);
        let mut variations = Vec::with_capacity(cells);
        let mut unmapped_here = 0_u64;
        for y in 0..dim_y {
            for x in 0..dim_x {
                let tile = terrain.tile_type(x, y).unwrap_or(0);
                if tile > max_tile_byte {
                    max_tile_byte = tile;
                }
                if table.texture_for(tile, count).is_none() {
                    unmapped_here += 1;
                }
                tiles.push(tile);
                variations.push(terrain.variation(x, y).unwrap_or(0));
            }
        }
        if unmapped_here > 0 {
            unmapped_cells += unmapped_here;
            maps_with_unmapped.push(file_id);
        }
        // (4) The variation map must be the tile map's extent. `TerrainSurface`
        // refuses otherwise, but counting it here separates "this map's tag 3
        // is a different shape" from every other surface refusal.
        if variations.len() != tiles.len() {
            variation_extent_wrong.push(file_id);
        }
        let surface = match TerrainSurface::new(layout, &tiles, &variations, dim_x, dim_y) {
            Ok(s) => s,
            Err(e) => {
                bump(&mut refusals, format!("surface: {e:?}"));
                continue;
            }
        };
        if surface.layout().slice_count() > eden_render::terrain::texture::MAX_TILE_TYPES {
            too_many_slices.push(file_id);
        }
        if surface.blended_cell_count() == 0 {
            unblended.push(file_id);
        }

        let (vx, vy) = (dim_x + 1, dim_y + 1);
        let mut heights = Vec::with_capacity((vx as usize) * (vy as usize));
        for y in 0..vy {
            for x in 0..vx {
                heights.push(terrain.height_bordered(x, y).unwrap_or(0.0));
            }
        }
        let grid = match HeightGrid::new(&heights, vx, vy) {
            Ok(g) => g,
            Err(e) => {
                bump(&mut refusals, format!("grid: {e:?}"));
                continue;
            }
        };
        let placement = GridPlacement::new(
            [0.0, 0.0, 0.0],
            [96.0, 0.0, 0.0],
            [0.0, -96.0, 0.0],
            [0.0, 0.0, 1.0],
        )
        .expect("a fixed, valid placement");

        match build_textured(&grid, &placement, &surface, PATCH_CELLS) {
            Ok(mesh) => {
                meshed += 1;
                let v = mesh.vertices();
                total_vertices += v;
                if v > biggest.0 {
                    biggest = (v, file_id);
                }
            }
            Err(e) => {
                // (2) The cell/vertex guard: if it fires on retail data, a grid
                // relation is wrong.
                if matches!(
                    e,
                    eden_render::terrain::TerrainMeshError::SurfaceExtent { .. }
                ) {
                    surface_extent_fired.push(file_id);
                }
                bump(&mut refusals, format!("mesh: {e:?}"));
            }
        }
    }

    // The counts, printed first because every other number here is per map.
    let mut by_multiplicity: BTreeMap<u32, u32> = BTreeMap::new();
    for n in slots_by_read.values() {
        *by_multiplicity.entry(*n).or_default() += 1;
    }
    println!("COUNT: directory records walked = {directory_records}");
    println!("COUNT: ffna type-3 READS (multiset) = {map_reads}");
    println!(
        "COUNT: distinct MFT slots (maps)   = {}",
        slots_by_read.len()
    );
    println!("COUNT: slots by read count = {by_multiplicity:?}");

    println!("maps={maps} meshed={meshed}");
    println!("refusals={refusals:?}");
    println!("maps with no tile types={no_tile_types:?}");
    println!("maps whose tag 4 DECREASES={priorities_decrease:?}");
    println!("maps with no blended cell={unblended:?}");
    println!(
        "slice counts: min={:?} max={:?} distinct={}",
        slice_counts.keys().next(),
        slice_counts.keys().next_back(),
        slice_counts.len()
    );
    println!(
        "vertices: total={total_vertices} biggest={} (map {})",
        biggest.0, biggest.1
    );

    println!("SurfaceExtent fired on={surface_extent_fired:?}");
    println!("variation extent != tile extent={variation_extent_wrong:?}");
    println!("maps needing more than MAX_TILE_TYPES slices={too_many_slices:?}");

    println!(
        "unmapped cells: {unmapped_cells} across {} maps; highest tile byte seen {max_tile_byte}",
        maps_with_unmapped.len()
    );
    if !maps_with_unmapped.is_empty() {
        println!("  maps: {maps_with_unmapped:?}");
    }

    assert!(maps > 0, "the sweep read nothing");
    // (5) No retail map has one, so `TerrainSurface::slice_at`'s fallback is
    // unreachable on retail data; this assert tells if that stops being true.
    assert_eq!(
        unmapped_cells, 0,
        "{unmapped_cells} cells across {maps_with_unmapped:?} have a tile \
         byte with no texture-table entry. That was 0 when `slice_at`'s \
         fallback was written, which is why the fallback was never settled \
         against the client -- work out what the client does there before \
         choosing"
    );
    assert!(
        surface_extent_fired.is_empty(),
        "the cell/vertex guard fired on retail maps -- a grid relation is wrong, not the guard: {surface_extent_fired:?}"
    );
    assert!(
        variation_extent_wrong.is_empty(),
        "these maps' variation map is not the tile map's extent: {variation_extent_wrong:?}"
    );
    assert!(
        too_many_slices.is_empty(),
        "these maps need more slices than a cell byte can name: {too_many_slices:?}"
    );
    assert_eq!(
        meshed,
        maps,
        "{} of {maps} maps did not build a textured mesh: {refusals:?}",
        maps - meshed
    );
    assert!(
        priorities_decrease.is_empty(),
        "these maps have a DECREASING tag 4, which no map had before: \
         {priorities_decrease:?}"
    );
    assert!(
        slice_counts.keys().next_back().copied().unwrap_or(0)
            <= eden_render::terrain::texture::MAX_TILE_TYPES,
        "a map needs more slices than a cell byte can name"
    );
}

fn bump(map: &mut BTreeMap<String, u32>, key: String) {
    let slot = map.entry(key).or_default();
    *slot = slot.saturating_add(1);
}

fn read_map(
    archive: &mut LegacyArchive<std::fs::File>,
    file_id: u32,
    stream: u16,
) -> Option<Vec<u8>> {
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    let plain = plaintext(raw)?;
    if plain.get(0..4) != Some(&b"ffna"[..]) || plain.get(4) != Some(&FFNA_TYPE_MAP) {
        return None;
    }
    Some(plain)
}

/// The negative control for the guard the sweep leans on; it needs no archive.
///
/// The sweep's assertion that `build_textured` accepts every retail map counts
/// only if `build_textured` can refuse one. This pairs a tile map with the
/// *unbordered* heights, so the surface is one cell wider than the grid, and
/// requires the refusal.
#[test]
fn the_cell_vertex_guard_refuses_a_mismatched_pairing() {
    use eden_render::terrain::TerrainMeshError;

    // 8x8 cells of tile map...
    let tiles = vec![0u8; 64];
    let variations = vec![0u8; 64];
    let layout = TerrainTextureLayout::new(&[70, 71], &[0, 1]).expect("palette");
    let surface = TerrainSurface::new(layout, &tiles, &variations, 8, 8).expect("surface");

    let placement = GridPlacement::new(
        [0.0, 0.0, 0.0],
        [96.0, 0.0, 0.0],
        [0.0, -96.0, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("placement");

    // ...against 8x8 VERTICES, which is only 7x7 cells: the wrong pairing.
    let heights = vec![0.0f32; 64];
    let grid = HeightGrid::new(&heights, 8, 8).expect("grid");
    let err = build_textured(&grid, &placement, &surface, 8).expect_err("must refuse");
    assert!(
        matches!(
            err,
            TerrainMeshError::SurfaceExtent {
                surface_x: 8,
                surface_y: 8,
                cells_x: 7,
                cells_y: 7
            }
        ),
        "expected the extent mismatch, got {err:?}"
    );

    // And the CORRECT pairing -- 9x9 vertices for 8x8 cells -- must be accepted,
    // or the guard would be refusing everything and the sweep would pass for
    // the wrong reason.
    let heights = vec![0.0f32; 81];
    let grid = HeightGrid::new(&heights, 9, 9).expect("grid");
    build_textured(&grid, &placement, &surface, 8).expect("the correct pairing must build");
}

/// **Two retail maps' whole-map layer counts**: how many cells draw one, two
/// and three layers, as in the client.
#[test]
#[ignore = "requires the retail archive (4.2 GB), not present in CI"]
fn two_retail_maps_draw_the_clients_layer_counts() {
    let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
    let Some(file) = eden_core::retail::game_dat_path().and_then(|p| std::fs::File::open(p).ok())
    else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but the archive did not open"
        );
        eprintln!("skipping: EDEN_GAME_DAT not set or not readable");
        return;
    };
    let mut archive = LegacyArchive::open(file).expect("parse the archive");
    for (file_id, want) in [
        (165_811_u32, [74_781_u64, 20_712, 17_147]),
        (325_404, [97_342, 7_473, 5_777]),
    ] {
        let stream = archive
            .directory_records()
            .find(|r| r.file_id == file_id)
            .and_then(|r| archive.entry(r.mft_index))
            .map(|e| u16::from(e.stream_index))
            .expect("the map's record");
        let plain = read_map(&mut archive, file_id, stream).expect("the map");
        let chunks = MapChunks::parse(&plain).expect("chunks");
        let data = chunks
            .by_tag(ChunkTag::Terrain)
            .find(|c| !c.id.is_path_table())
            .expect("terrain")
            .bytes;
        let terrain = TerrainChunk::parse(data).expect("terrain parses");
        let count = terrain.tile_type_count();
        let types: Vec<u8> = (0..count).filter_map(|t| u8::try_from(t).ok()).collect();
        let ids: Vec<u32> = types.iter().map(|&t| u32::from(t)).collect();
        let priorities: Vec<u8> = types
            .iter()
            .map(|&t| terrain.blend_priority(t).unwrap_or(0))
            .collect();
        let layout = TerrainTextureLayout::new(&ids, &priorities).expect("palette");
        let (dim_x, dim_y) = (terrain.dim_x.get(), terrain.dim_y.get());
        let mut tiles = Vec::new();
        let mut variations = Vec::new();
        for y in 0..dim_y {
            for x in 0..dim_x {
                tiles.push(terrain.tile_type(x, y).unwrap_or(0));
                variations.push(terrain.variation(x, y).unwrap_or(0));
            }
        }
        let surface =
            TerrainSurface::new(layout, &tiles, &variations, dim_x, dim_y).expect("surface");
        let mut counts = [0_u64; 3];
        for y in 0..dim_y {
            for x in 0..dim_x {
                let used = surface.layers_at(x, y).iter().flatten().count();
                counts[used - 1] += 1;
            }
        }
        assert_eq!(counts, want, "map {file_id}: cells by layers 1 / 2 / 3");
    }
}
