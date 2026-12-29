// Test scaffolding: the casts are between small grid indices and floats, and
// the float comparisons are against literals this file also produced.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::indexing_slicing
)]

//! Tests for the foliage world gates.
//!
//! # Why there are only three of these
//!
//! A test that proves something a frame dump already shows is the wrong work —
//! foliage in a lake, foliage up a cliff face and foliage at the wrong density
//! are all visible in a frame dump, so the tile-flag arm, the slope arms and
//! the density coin flip get no assertions here.
//!
//! What is left is the three places where a **wrong result is invisible**:
//!
//! | test | what turns it red | why a picture would not |
//! |---|---|---|
//! | `the_grid_rows_grow_toward_negative_y` | a north/south flip of every map | a mirrored heightfield still looks like terrain |
//! | `the_grid_is_handed_over_with_bordered_dimensions_and_not_transposed` | a grid short by one vertex, or transposed | a shifted heightfield still looks like terrain |
//! | `the_occupancy_walk_halves_the_chunk_coordinate` | the coarser-mip test never matching | it silently *adds* plants, which reads as denser foliage |
//!
//! A wrong result in each of these leaves the picture looking plausible.

use eden_assets::map::WorldRect;

use super::{FoliageTerrain, MAX_MIP, PlacedProps, chunk_rect};

/// A terrain built directly, without a chunk payload.
///
/// `tests` is a child module, so it reaches the private fields; that is
/// deliberate rather than a test-only constructor on the public type.
///
/// `heights` is the bordered vertex grid, `(dim_x + 1) * (dim_y + 1)`,
/// row-major, **row 0 north**.
fn terrain(rect: WorldRect, dim_x: u32, dim_y: u32, heights: Vec<f32>) -> FoliageTerrain {
    assert_eq!(
        heights.len(),
        ((dim_x + 1) * (dim_y + 1)) as usize,
        "the fixture must supply the whole bordered vertex grid"
    );
    FoliageTerrain {
        rect,
        dim_x,
        dim_y,
        heights,
        tile_flags: vec![0; (dim_x * dim_y) as usize],
        // No water plane: `query_altitude`'s sea clamp would otherwise
        // replace every positive altitude with 0.0 and flatten the fixtures
        // these tests are built on.
        has_water: false,
    }
}

fn rect(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> WorldRect {
    WorldRect {
        min_x,
        min_y,
        max_x,
        max_y,
    }
}

/// A chunk's class against a zone is read from the zone's
/// coverage bitmap (192-unit cells): 3 when every cell it meets is inside, 1
/// when one is partial (the zone's edge crosses that cell, even where it
/// misses the chunk's corners), 0 when none is inside (the zone adds nothing
/// to the chunk). A mip-0 chunk is half a cell: two of them share one.
/// **Fails if** the classes come from the chunk's corners instead.
#[test]
fn a_chunk_is_classed_from_the_zone_bitmap() {
    use eden_assets::map::bloat::{intersects, zone_coverage};
    // A 1000-unit square, clockwise with y up as retail zones are: cells
    // 1..4 inside, cell 5 (960..1152) partial.
    let zone = [[0.0, 0.0], [0.0, 1000.0], [1000.0, 1000.0], [1000.0, 0.0]];
    let map = rect(-4096.0, -4096.0, 4096.0, 4096.0);
    let (bitmap, cells) = zone_coverage(&zone, map, 1 << 16).expect("a bitmap");
    let class = |mip: u32, chunk: [i32; 2]| intersects(&bitmap, 0, cells, mip, chunk).expect("in");
    // Mip 1 is one cell.
    assert_eq!(chunk_rect(1, [2, 2]), [384.0, 384.0, 576.0, 576.0]);
    assert_eq!(class(1, [2, 2]), 3, "wholly inside");
    // Its corners (960..1152) straddle the edge at 1000; the cell is partial.
    assert_eq!(class(1, [5, 2]), 1, "the edge crosses its cell");
    assert_eq!(class(1, [9, 9]), 0, "no inside cell");
    // A mip-0 chunk is half a cell, and both halves read the same cell: the
    // edge crosses the chunk 960..1056, and misses its neighbour 1056..1152
    // (all four corners outside), yet both meet the partial cell: 1.
    assert_eq!(chunk_rect(0, [10, 4]), [960.0, 384.0, 1056.0, 480.0]);
    assert_eq!(class(0, [10, 4]), 1);
    assert_eq!(class(0, [11, 4]), 1, "corners all outside, still met");
    assert_eq!(class(0, [4, 4]), class(0, [5, 4]), "one cell, two chunks");
    assert_eq!(class(0, [4, 4]), 3);
}

/// Grid rows grow toward `−y`: row 0 is the **north** edge, at `max_y`.
///
/// **A north/south flip is an error a picture never shows** — a mirrored heightfield
/// is still a plausible landscape; the mapping is `world.y = rect.max_y − gy * 96`,
/// spelled out precisely because dividing `y − min_y` by a positive cell size is the
/// natural thing to write and is wrong.
///
/// The fixture makes the two answers maximally far apart: the north row is at
/// height 100 and the south row at 0, so a flipped read does not merely shift
/// by a cell, it returns the other end of the relief.
#[test]
fn the_grid_rows_grow_toward_negative_y() {
    // One cell, 96 units, spanning y in [0, 96]. Row 0 (north) is y = 96.
    let t = terrain(
        rect(0.0, 0.0, 96.0, 96.0),
        1,
        1,
        vec![
            100.0, 100.0, // row 0 — north, at y = 96
            0.0, 0.0, // row 1 — south, at y = 0
        ],
    );

    // Just inside the north edge must read the north row.
    let north = t.altitude([48.0, 95.0]).expect("on the grid");
    assert!(
        north > 90.0,
        "a point at the north edge must read the north row's 100, found {north}"
    );

    // Just inside the south edge must read the south row.
    let south = t.altitude([48.0, 1.0]).expect("on the grid");
    assert!(
        south < 10.0,
        "a point at the south edge must read the south row's 0, found {south}"
    );

    assert!(
        north > south,
        "north is at max_y and carries the higher ground; a flipped mapping \
         swaps these two and every map with it"
    );
}

/// The grid is handed to the client's solve with the **bordered vertex**
/// dimensions, not the cell dimensions, and not transposed.
///
/// **It does not assert the NE-SW triangulation**: `FoliageTerrain::altitude`
/// delegates to `eden_compat::intersect::query_altitude`, the
/// full-resolution terrain altitude query, which has its own tests.
///
/// What is still this module's to get wrong is the **wiring**: passing
/// `dim_x`/`dim_y` where `HeightGrid` wants `dim_x + 1`/`dim_y + 1`, or
/// swapping them. **The fixture is deliberately non-square (2x1 cells) and its
/// four corners are all different**, because a square grid of equal corners is
/// invariant under exactly the transposition being tested —
/// many maps are square.
#[test]
fn the_grid_is_handed_over_with_bordered_dimensions_and_not_transposed() {
    // 2x1 cells => a 3x2 vertex grid, spanning x in [0, 192], y in [0, 96].
    let t = terrain(
        rect(0.0, 0.0, 192.0, 96.0),
        2,
        1,
        vec![
            // row 0 (north, y = 96): west, middle, east
            10.0, 20.0, 30.0, //
            // row 1 (south, y = 0)
            40.0, 50.0, 60.0,
        ],
    );

    // West and east differ by 20 across the grid. A transposed or
    // short-by-one grid reads a different vertex and lands elsewhere.
    let west = t.altitude([4.0, 92.0]).expect("on the grid");
    let east = t.altitude([188.0, 92.0]).expect("on the grid");
    assert!(
        east > west,
        "heights rise toward +x on this fixture: west {west}, east {east}"
    );
    assert!(
        (west - 10.0).abs() < 2.0,
        "the north-west corner is 10.0, found {west}"
    );
    assert!(
        (east - 30.0).abs() < 2.0,
        "the north-east corner is 30.0, found {east}"
    );

    // And a point past the east edge is off the map, not wrapped.
    assert!(
        t.altitude([500.0, 48.0]).is_none(),
        "a point outside the rect must be None, not a wrapped read"
    );
}

/// The occupancy walk halves the chunk coordinate at each coarser mip.
///
/// **A wrong key here never matches, so nothing is ever rejected — and the
/// failure looks like denser foliage rather than like a bug.** That is why it
/// is worth a test and the slope arms are not: a plant on a cliff face is
/// obvious, and one extra plant beside a big one is not.
///
/// The fixture places a coarse prop at mip 4 in chunk `(3, 5)` and asks from
/// mip 2 in chunk `(13, 21)`. `13 → 6 → 3` and `21 → 10 → 5` reaches it; any
/// walk that does not halve, or halves once instead of twice, misses.
#[test]
fn the_occupancy_walk_halves_the_chunk_coordinate() {
    let mut placed = PlacedProps::new();
    placed.insert(MAX_MIP, [3, 5], 0, [1000.0, 2000.0], 50.0);
    assert_eq!(placed.len(), 1);

    // Two halvings, mip 2 -> 3 -> 4, land on (3, 5).
    assert!(
        placed.intersects_coarser([1010.0, 2000.0], 10.0, 2, [13, 21]),
        "13 -> 6 -> 3 and 21 -> 10 -> 5 must reach the mip-4 bucket"
    );

    // Far enough away that the radii do not reach, in the same bucket.
    assert!(
        !placed.intersects_coarser([1200.0, 2000.0], 10.0, 2, [13, 21]),
        "the bucket is found but the circles do not overlap"
    );

    // A prop at the SAME mip is never tested: the walk starts at `mip + 1`.
    let mut same = PlacedProps::new();
    same.insert(2, [13, 21], 0, [1000.0, 2000.0], 50.0);
    assert!(
        !same.intersects_coarser([1000.0, 2000.0], 10.0, 2, [13, 21]),
        "the test is against COARSER mips only; the client's mip-4-down-to-0 \
         order is what makes that sufficient"
    );
}

/// The coarser-mip overlap test halves toward zero
/// (signed division) and, by the finer chunk's quadrant, tests one neighbour's
/// prop: quadrant 0 the west neighbour's `props[mask & 1]` when slot 1
/// placed, quadrant 1 the south neighbour's `props[0]` when slot 0 placed.
#[test]
fn the_occupancy_walk_truncates_and_reads_one_neighbour() {
    // -3 halves to -1 (toward zero), not -2 (floor).
    let mut placed = PlacedProps::new();
    placed.insert(1, [-1, 0], 0, [0.0, 0.0], 50.0);
    assert!(placed.intersects_coarser([0.0, 0.0], 1.0, 0, [-3, 0]));
    let mut floor = PlacedProps::new();
    floor.insert(1, [-2, 0], 0, [0.0, 0.0], 50.0);
    assert!(!floor.intersects_coarser([0.0, 0.0], 1.0, 0, [-3, 1]));

    // Quadrant 0 (even, even) -> parent (2, 2); west (1, 2) holds slots 0
    // and 1, so `props[1]` is tested and `props[0]` is not.
    let mut west = PlacedProps::new();
    west.insert(1, [1, 2], 0, [0.0, 0.0], 50.0);
    west.insert(1, [1, 2], 1, [500.0, 0.0], 50.0);
    assert!(west.intersects_coarser([500.0, 0.0], 1.0, 0, [4, 4]));
    assert!(!west.intersects_coarser([0.0, 0.0], 1.0, 0, [4, 4]));
    // Quadrant 2 (even, odd) reads no neighbour.
    assert!(!west.intersects_coarser([500.0, 0.0], 1.0, 0, [4, 5]));

    // Quadrant 1 (odd, even) -> parent (2, 2); south (2, 1) only when its
    // slot 0 placed.
    let mut south = PlacedProps::new();
    south.insert(1, [2, 1], 0, [0.0, 0.0], 50.0);
    assert!(south.intersects_coarser([0.0, 0.0], 1.0, 0, [5, 4]));
    let mut south_late = PlacedProps::new();
    south_late.insert(1, [2, 1], 3, [0.0, 0.0], 50.0);
    assert!(!south_late.intersects_coarser([0.0, 0.0], 1.0, 0, [5, 4]));
}

// ---------------------------------------------------------------------------
// Retail — the picture
// ---------------------------------------------------------------------------

/// The archive named by `EDEN_GAME_DAT` and its path; `None` after the skip
/// (or failure, under `EDEN_REQUIRE_GAME_DAT=1`) when it cannot be read.
fn archive() -> Option<(std::path::PathBuf, eden_store::ReadOnlyProvisioning)> {
    let path = crate::retail_dat::game_dat()?;
    match eden_store::bootstrap_legacy_archive(&path) {
        Ok(provisioning) => Some((path, provisioning)),
        Err(error) => {
            crate::retail_dat::skip(&format!("{} is unusable: {error}", path.display()));
            None
        }
    }
}

/// The image side, in pixels, of the dumps below.
const PICTURE_SIDE: u32 = 768;

/// The same five maps `map_content::sky`'s retail test uses.
const MAPS: [u32; 5] = [10682, 11565, 12040, 12244, 219_215];

/// Renders the gate's verdict over real maps and writes them to `target/`.
///
/// # This is a LOOK, not an assertion, and that is the point
///
/// Nothing here can assert the scatter matches the game's. What it can do is put
/// the terrain gate on real ground where a person can see whether it behaves:
/// plants in lakes, plants off the map edge, plants outside their zone.
///
/// **The layers are the map's own**, out of the tag-1 definition table. So
/// every input is real: terrain, zone polygons, seeds, densities, radii,
/// distributions and per-model CDFs. What is still absent is the model
/// *geometry* — these are placements, not plants.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn the_gate_over_a_real_map_writes_a_picture() {
    use super::{MapZones, load_map_foliage, scatter_map};

    let Some((path, provisioning)) = archive() else {
        return;
    };
    let Some(tables) = super::tables_beside(&path) else {
        println!(
            "SKIPPED -- NOT A PASS: no foliage tables in the Gw.exe beside {}",
            path.display()
        );
        return;
    };
    let source = provisioning.source();

    let mut rendered = 0_u32;
    for file_id in MAPS {
        let Some((terrain, zones)) = load_map_foliage(source.as_ref(), file_id) else {
            println!("map {file_id}: no terrain, no map rect, or no zones");
            continue;
        };
        let (dim_x, dim_y) = terrain.dims();
        let rect = terrain.rect();
        // The map's OWN layers, out of the tag-1 definition table.
        let map_zones = MapZones::from_chunk(&zones);
        let layer_count: usize = map_zones
            .scatters(rect)
            .iter()
            .map(|z| z.entries.len())
            .sum();
        println!(
            "map {file_id}: {dim_x}x{dim_y} cells, {} zones ({} resolved to a def, \
             {layer_count} layers), {} defs, rect [{}, {}, {}, {}]",
            zones.zones.len(),
            map_zones.len(),
            zones.defs.len(),
            rect.min_x,
            rect.min_y,
            rect.max_x,
            rect.max_y
        );
        if map_zones.is_empty() {
            println!("map {file_id}: no zone resolved to a definition");
            continue;
        }

        let scatters = map_zones.scatters(rect);
        // Mip 1 and up. Mip 0 is the grass -- a million
        // cells on a map this size.
        let props = scatter_map(
            &tables,
            &terrain,
            &scatters,
            1,
            &crate::load_progress::LoadProgress::new(),
        );
        let mut by_mip = [0_usize; 5];
        for prop in &props {
            if let Some(slot) = by_mip.get_mut(prop.mip.min(4) as usize) {
                *slot += 1;
            }
        }
        println!(
            "map {file_id}: {} props placed, by mip {by_mip:?}",
            props.len()
        );
        write_picture(file_id, &terrain, &scatters, &props);
        rendered += 1;
    }

    assert!(rendered > 0, "no sampled map yielded terrain and zones");
}

/// Writes a top-down RGBA dump into `target/`, for conversion to PNG.
///
/// Raw RGBA rather than an encoded image because `eden-client` has no encoder
/// and may not name `eden-render`, which has one. The companion `.txt` carries
/// the extent so the conversion needs no guessing.
fn write_picture(
    file_id: u32,
    terrain: &FoliageTerrain,
    zones: &[super::ZoneScatter<'_>],
    props: &[eden_foliage::ScatteredProp],
) {
    let side = PICTURE_SIDE;
    let rect = terrain.rect();
    let span = (rect.max_x - rect.min_x).max(rect.max_y - rect.min_y);
    let sidef = side as f32;

    // World to image. **Image row 0 is NORTH**, matching the terrain grid, so
    // the picture is not a mirror of the thing it is showing — which is the
    // same sign `the_grid_rows_grow_toward_negative_y` is about.
    let to_px = |x: f32, y: f32| -> Option<(u32, u32)> {
        let u = (x - rect.min_x) / span * sidef;
        let v = (rect.max_y - y) / span * sidef;
        if !u.is_finite() || !v.is_finite() || u < 0.0 || v < 0.0 || u >= sidef || v >= sidef {
            return None;
        }
        Some((u as u32, v as u32))
    };

    let mut rgba = vec![0_u8; (side as usize) * (side as usize) * 4];
    let mut put = |x: u32, y: u32, c: [u8; 4]| {
        if x < side && y < side {
            let i = ((y * side + x) as usize) * 4;
            rgba[i..i + 4].copy_from_slice(&c);
        }
    };

    // 1. Relief as greyscale. Up is -Z, so LOWER z is higher ground; the shade
    // is inverted so hills read light, which is what an eye expects.
    for py in 0..side {
        for px in 0..side {
            let wx = rect.min_x + (px as f32 + 0.5) / sidef * span;
            let wy = rect.max_y - (py as f32 + 0.5) / sidef * span;
            let Some(h) = terrain.altitude([wx, wy]) else {
                continue;
            };
            let shade = (128.0 - h / 40.0).clamp(20.0, 235.0) as u8;
            put(px, py, [shade, shade, shade, 255]);
        }
    }

    // 2. Zone outlines, dim red.
    for zone in zones {
        for (a, b) in zone
            .polygon
            .iter()
            .zip(zone.polygon.iter().cycle().skip(1))
            .take(zone.polygon.len())
        {
            for step in 0..=256_u32 {
                let t = step as f32 / 256.0;
                let x = a[0] + (b[0] - a[0]) * t;
                let y = a[1] + (b[1] - a[1]) * t;
                if let Some((px, py)) = to_px(x, y) {
                    put(px, py, [180, 40, 40, 255]);
                }
            }
        }
    }

    // 3. Placed props, green, brighter and fatter for coarser mips.
    for prop in props {
        let Some((px, py)) = to_px(prop.position[0], prop.position[1]) else {
            continue;
        };
        let g = 140_u8.saturating_add((prop.mip.min(4) as u8).saturating_mul(28));
        put(px, py, [30, g, 40, 255]);
        if prop.mip >= 3 {
            for dy in 0..3_u32 {
                for dx in 0..3_u32 {
                    put(
                        px.saturating_add(dx).saturating_sub(1),
                        py.saturating_add(dy).saturating_sub(1),
                        [30, g, 40, 255],
                    );
                }
            }
        }
    }

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    std::fs::create_dir_all(&dir).expect("create the target directory");
    std::fs::write(dir.join(format!("foliage-gate-{file_id}.rgba")), &rgba)
        .expect("write the RGBA dump");
    std::fs::write(
        dir.join(format!("foliage-gate-{file_id}.txt")),
        format!("{side} {side}\n"),
    )
    .expect("write the extent");
    println!("map {file_id}: wrote foliage-gate-{file_id}.rgba ({side}x{side})");
}

// ---------------------------------------------------------------------------
// Retail — the geometry join
// ---------------------------------------------------------------------------

/// Divine Coast, plus the two maps the gate pictures were taken on.
const DRAW_MAPS: [u32; 3] = [33665, 219_215, 10682];

/// Resolves real foliage placements to real model geometry and reports the
/// join, map by map.
///
/// # What this is for, and what it can and cannot say
///
/// It is the instrument for the two halves of the join that a frame dump
/// **does** show — that a placement resolves to a model at all, and that the
/// model is plant-sized rather than terrain-sized — and it prints them rather
/// than asserting them, because the numbers are what a person reads.
///
/// Three things are asserted, and each is a failure a picture would hide:
///
/// * **Every placement resolves.** An unresolved name is a silently missing
///   plant, and a map missing half its foliage looks like a map with sparse
///   foliage.
/// * **The models are plant-sized**: around a 32 × 32 world unit card, about a
///   third of a terrain cell. A resolution that landed on the wrong
///   file kind — a map, a terrain patch, an interface asset — would still
///   decode into geosets, and would be one to three orders of magnitude off.
/// * **The counters close.** `drawn + unresolved + refused == placements`
///   unless the budget bit; a bucket that does not close is how a dropped
///   placement looks like a map that simply has less foliage.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn foliage_placements_resolve_to_plant_sized_geometry() {
    let Some((path, provisioning)) = archive() else {
        return;
    };
    let Some(tables) = super::tables_beside(&path) else {
        println!(
            "SKIPPED -- NOT A PASS: no foliage tables in the Gw.exe beside {}",
            path.display()
        );
        return;
    };
    let source = provisioning.source();

    let mut measured = 0_u32;
    for file_id in DRAW_MAPS {
        if check_one_maps_foliage(source.as_ref(), file_id, &tables) {
            measured += 1;
        }
    }
    assert!(measured > 0, "no sampled map yielded a foliage join");
}

/// One map's half of [`foliage_placements_resolve_to_plant_sized_geometry`].
///
/// Split out only to keep that function inside the workspace line limit;
/// `true` means the map had foliage and every assertion held.
fn check_one_maps_foliage(
    source: &dyn eden_store::AssetSource,
    file_id: u32,
    tables: &eden_foliage::FoliageTables,
) -> bool {
    use super::draw::{FoliagePolicy, load_map_foliage_models};

    let foliage = load_map_foliage_models(source, file_id, FoliagePolicy::default(), Some(tables));
    let Some(outcome) = foliage.outcome() else {
        panic!("map {file_id}: foliage reported nothing at all");
    };
    if let Some(reason) = outcome.skipped {
        println!("map {file_id}: skipped -- {reason}");
        return false;
    }
    let (lo, hi) = foliage.bounds();
    println!(
        "map {file_id}: {} of {} placements drawn as {} parts, from {} models \
             ({} refused, costing {} placements), {} unresolved names of {} table \
             entries, {} of {} textures decoded, {} bytes baked{} -- bounds              [{:.0} {:.0} {:.0}]..[{:.0} {:.0} {:.0}]",
        outcome.placements_drawn,
        outcome.placements,
        foliage.len(),
        outcome.models,
        outcome.models_refused,
        outcome.placements_refused_model,
        outcome.unresolved_names,
        outcome.name_entries,
        outcome.textures_decoded,
        outcome.textures_named,
        outcome.baked_bytes,
        if outcome.budget_spent {
            " -- THE BUDGET RAN OUT"
        } else {
            ""
        },
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
    );

    if outcome.placements == 0 {
        println!("map {file_id}: no mip >= 1 placement, nothing to join");
        return false;
    }
    assert_eq!(
        outcome.unresolved_names, 0,
        "map {file_id}: {} placements named a model the table could not \
             resolve -- that is a silently missing plant, and a map missing half \
             its foliage looks like a map with sparse foliage",
        outcome.unresolved_names
    );
    if !outcome.budget_spent {
        assert_eq!(
            outcome.placements_drawn
                + outcome.unresolved_names
                + outcome.placements_refused_model
                + outcome.placements_emitted,
            outcome.placements,
            "map {file_id}: the placement counters do not close"
        );
    }
    assert!(
        outcome.placements_drawn > 0,
        "map {file_id}: every placement resolved and none drew"
    );

    // Plant-sized, measured PER PART and not over the union.
    //
    // Not on `bounds`: the union of every plant on Divine Coast spans 4,289
    // units vertically, which is the map's own relief and says nothing about a
    // plant.
    //
    // One baked part is one geoset of one plant at one place, so its extent
    // IS that plant's size. The yardstick is a 32 x 32
    // world unit card, about a third of a terrain cell -- and the bound is
    // deliberately two orders of magnitude wide on each side, because the
    // failure it exists to catch is a resolution that landed on the wrong
    // KIND of file. A map, a terrain patch or an interface asset decodes
    // into geosets perfectly well and is nowhere near this range.
    let mut extents: Vec<f32> = Vec::with_capacity(foliage.len());
    for index in 0..foliage.len() {
        let Some((.., pmin, pmax, _, _)) = foliage.part(index) else {
            continue;
        };
        let mut widest = 0.0_f32;
        for axis in 0..3 {
            widest = widest.max(pmax[axis] - pmin[axis]);
        }
        extents.push(widest);
    }
    extents.sort_by(f32::total_cmp);
    let at = |q: f32| extents[((extents.len() - 1) as f32 * q) as usize];
    println!(
        "map {file_id}: per-part extent p5 {:.1}, median {:.1}, p95 {:.1}, max {:.1} \
             (the client's own fallback card is 32); union {:.0} x {:.0} x {:.0}",
        at(0.05),
        at(0.5),
        at(0.95),
        at(1.0),
        hi[0] - lo[0],
        hi[1] - lo[1],
        hi[2] - lo[2],
    );
    let median = at(0.5);
    assert!(
        (1.0..=3_200.0).contains(&median),
        "map {file_id}: the median baked foliage part is {median} units across; \
             the client's own foliage card is 32, so this is not plant geometry"
    );
    true
}

/// **Bit 0 of the map's flags and nothing else.** Lion's Arch's own flags,
/// `0x0100_0000` (level byte 1, no low bits), leave the clamp off although the
/// map draws water; Olafstead's `0x0400_0020` (the mod2x bit) too; a word with
/// bit 0 set turns it on whatever else it carries.
///
/// Fails on: the switch read from any other bit (the level byte, `0x20`), or
/// from a whole-word non-zero test.
#[test]
fn the_sea_clamp_is_bit_zero_of_the_map_flags() {
    assert!(!super::sea_clamp(0x0100_0000), "Lion's Arch");
    assert!(!super::sea_clamp(0x0400_0020), "Olafstead");
    assert!(super::sea_clamp(0x0100_0001));
    assert!(super::sea_clamp(0x0000_0001));
    assert!(!super::sea_clamp(0));
}

/// **THE SEA CLAMP FOLLOWS THE MAP'S FLAGS, NOT ITS WATER.** Lion's Arch
/// (13565) draws water and its `MapParameters` flags (`0x0100_0000`) leave
/// bit 0 clear, so the terrain query does NOT raise the seabed to
/// the surface there: the ground under the harbour keeps a positive
/// (below-sea) altitude, which is where the game stands its coral.
///
/// Fails when the sea-clamp flag is taken from "the map draws water" (every
/// underwater sample reads 0.0, which floats the coral).

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn lions_arch_keeps_its_seabed_below_the_sea() {
    let Some((_, provisioning)) = archive() else {
        return;
    };
    let (terrain, _) = super::load_map_foliage(provisioning.source().as_ref(), 13_565)
        .expect("Lion's Arch has terrain and zones");
    let rect = terrain.rect();
    let mut deepest = f32::NEG_INFINITY;
    for iy in 0..64_u16 {
        for ix in 0..64_u16 {
            let point = [
                rect.min_x + (rect.max_x - rect.min_x) * (f32::from(ix) + 0.5) / 64.0,
                rect.min_y + (rect.max_y - rect.min_y) * (f32::from(iy) + 0.5) / 64.0,
            ];
            if let Some(altitude) = terrain.altitude(point) {
                deepest = deepest.max(altitude);
            }
        }
    }
    assert!(
        deepest > 0.0,
        "no sample below the sea: the seabed was clamped to the surface ({deepest})"
    );
}

/// The archive's own executable copy (file `0x1006`) holds
/// the foliage tables once, and they are the ones in the game executable beside it when that is
/// present, so a network-only install (no game executable) scatters the same plants.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn game_dat_s_executable_copy_holds_the_foliage_tables() {
    let Some((path, _)) = archive() else {
        return;
    };
    let copy = super::tables_in_archive(&path).expect("one place with both tables in 0x1006");
    match super::tables_beside(&path) {
        Some(beside) => assert_eq!(
            copy, beside,
            "Gw.dat's copy and the Gw.exe beside it differ"
        ),
        None => println!("no Gw.exe beside {}: compared nothing", path.display()),
    }
}

/// With no archive, the tables come from the exe the
/// container's provisioning record names, and only while the chain holds it
/// locally. **Fails if** the record's `latest_exe` is not followed, or an id
/// the chain cannot vouch for (`Presence::Unknown`, a network arm) is fetched;
/// or if an exe the container lacks is not the one to fetch.
#[test]
fn the_container_s_recorded_exe_gives_the_tables() {
    use std::collections::HashMap;
    use std::sync::Arc;

    use eden_core::AssetId;
    use eden_store::{
        Asset, AssetSource, BoxFuture, Completion, FetchRequest, PROVISIONING_RECORD_ID, Presence,
        Provenance, ProvisioningRecord, StoreError, Verification,
    };

    /// A local container's ids, or a network arm (`Unknown`, never served).
    #[derive(Debug)]
    struct Chain(HashMap<AssetId, Arc<[u8]>>, Presence);

    impl AssetSource for Chain {
        fn name(&self) -> &'static str {
            "chain"
        }

        fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
            let held = self.0.get(&req.id).filter(|_| self.1 == Presence::Present);
            let held = held.cloned().expect("only a held id is fetched");
            Box::pin(async move {
                Ok(Asset {
                    id: req.id,
                    bytes: held,
                    provenance: Provenance::Fixture,
                    verification: Verification::Unchecked,
                })
            })
        }

        fn probe(&self, id: AssetId) -> Presence {
            match self.1 {
                Presence::Present if !self.0.contains_key(&id) => Presence::Absent,
                presence => presence,
            }
        }

        fn fetch_many(
            &self,
            _: Vec<AssetId>,
            _: std::sync::mpsc::SyncSender<Completion>,
        ) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    // A made-up executable: padding, a jitter (each axis a permutation of
    // the fifths), 256 distinct 4-decimal values, padding.
    let mut words: Vec<f32> = vec![2.0; 8];
    let fifths = [0.0, 0.2, 0.4, 0.6, 0.8];
    let turned = [0.4, 0.8, 0.0, 0.6, 0.2];
    words.extend(fifths.iter().zip(turned).flat_map(|(&x, y)| [x, y]));
    words.extend((0..256_u16).map(|i| f32::from(i * 37 % 9973) / 10_000.0));
    words.extend([2.0; 8]);
    let exe: Arc<[u8]> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let record = ProvisioningRecord {
        depend_table: 7,
        latest_exe: 391_835,
    };
    let held = HashMap::from([
        (
            PROVISIONING_RECORD_ID,
            Arc::from(record.to_bytes().as_slice()),
        ),
        (AssetId::from_raw(391_835), exe),
    ]);

    let (tables, id) = super::tables_in_container(&Chain(held.clone(), Presence::Present))
        .expect("the recorded exe's tables");
    assert_eq!(id, 391_835);
    assert_eq!(tables.noise.get(1).copied(), Some(37.0 / 10_000.0));
    assert_eq!(
        super::exe_to_fetch(&Chain(held.clone(), Presence::Present)),
        None
    );
    assert!(super::tables_in_container(&Chain(held.clone(), Presence::Unknown)).is_none());
    assert_eq!(
        super::exe_to_fetch(&Chain(held.clone(), Presence::Unknown)),
        None
    );
    // A record naming an exe the container lacks is the
    // one to fetch; no tables until it is held.
    let mut lacking = held;
    lacking.remove(&AssetId::from_raw(391_835));
    let lacking = Chain(lacking, Presence::Present);
    assert_eq!(super::exe_to_fetch(&lacking), Some(391_835));
    assert!(super::tables_in_container(&lacking).is_none());
}
