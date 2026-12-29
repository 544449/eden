//! Retail terrain: every map's decodes, and the surface is not a permutation of it.

use std::collections::BTreeMap;

use super::{MAP_CONTAINER_TYPE, chosen_maps, deduplicated_records, open};
use crate::geometry::tests::FakeSource;
use crate::map_content::geometry::{Placement, load_map};

/// The whole-archive survey.
///
/// Sweeps **every** directory record — not the first N — reads the head stream,
/// keeps the FFNA type-3 containers, and runs each through [`load_map`]. It
/// then asserts three things about the whole set and prints the spread.
///
/// Fails on a `load_map` that works on a hand-built fixture and refuses real
/// maps: a wrong chunk selection rule, a stage nibble it did not expect, a
/// dimension pair no fixture has, a map with no Map Parameters chunk. The
/// count is asserted as a **range**, because the archive is patched between
/// game builds.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn every_retail_map_container_decodes_its_terrain() {
    let Some(mut archive) = open() else {
        return;
    };

    let records = deduplicated_records(&archive);
    let swept = records.len();
    assert!(
        swept > 100_000,
        "a retail directory names ~171k records, not {swept} -- \
         this is the survey's own denominator and a small one means the \
         sweep is counting something else"
    );

    let mut containers = 0_usize;
    let mut decoded = 0_usize;
    let mut refused: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut dimensions: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    let mut placements: BTreeMap<&'static str, usize> = BTreeMap::new();
    // The extremes, kept so the picture test below can be pointed at a map
    // chosen by CONTENT rather than by whichever id came first.
    let mut biggest: Option<(u32, u64)> = None;
    let mut widest_relief: Option<(u32, f32)> = None;
    let mut worst_seam: Option<(u32, f64)> = None;
    let mut smallest: Option<(u32, u64)> = None;
    let mut most_elongated: Option<(u32, f64, u32, u32)> = None;
    let mut seam_outliers: Vec<(u32, f64)> = Vec::new();
    let mut seam_ratios: Vec<f64> = Vec::new();
    // **THE MOD2X POPULATION.** `MapTerrain::mod2x` doubles the whole
    // ground, so this counts how many retail maps the latch changes.
    let mut doubled = 0_usize;

    for file_id in records {
        let Ok(bytes) = archive.read_plain(file_id) else {
            continue;
        };
        if bytes.len() < 5 || bytes.get(..4) != Some(&b"ffna"[..]) {
            continue;
        }
        if bytes.get(4) != Some(&MAP_CONTAINER_TYPE) {
            continue;
        }
        containers = containers.saturating_add(1);

        let map = load_map(&FakeSource::default().with(file_id, bytes.clone()), file_id);
        let outcome = map.outcome();
        if let Some(reason) = outcome.skipped {
            *refused.entry(reason).or_default() += 1;
        } else {
            decoded = decoded.saturating_add(1);
            *dimensions
                .entry((outcome.cells_x, outcome.cells_y))
                .or_default() += 1;
            *placements.entry(outcome.placement.as_str()).or_default() += 1;

            let terrain = map.terrain().expect("a decoded map has terrain");
            let cells = u64::from(outcome.cells_x) * u64::from(outcome.cells_y);
            if biggest.is_none_or(|(_, held)| cells > held) {
                biggest = Some((file_id, cells));
            }
            if smallest.is_none_or(|(_, held)| cells < held) {
                smallest = Some((file_id, cells));
            }
            let (wide, narrow) = if outcome.cells_x >= outcome.cells_y {
                (outcome.cells_x, outcome.cells_y)
            } else {
                (outcome.cells_y, outcome.cells_x)
            };
            let aspect = f64::from(wide) / f64::from(narrow.max(1));
            if most_elongated.is_none_or(|(_, held, _, _)| aspect > held) {
                most_elongated = Some((file_id, aspect, outcome.cells_x, outcome.cells_y));
            }
            let (low, high) = terrain.height_range();
            let relief = high - low;
            if relief.is_finite() && widest_relief.is_none_or(|(_, held)| relief > held) {
                widest_relief = Some((file_id, relief));
            }
            // The block-seam statistic over the WHOLE corpus, so the
            // named-map test below has a population behind its
            // threshold instead of one map's number.
            let ratio = seam_ratio(
                terrain.heights(),
                terrain.columns() as usize,
                terrain.rows() as usize,
            );
            if ratio.is_finite() && worst_seam.is_none_or(|(_, held)| ratio > held) {
                worst_seam = Some((file_id, ratio));
            }
            if ratio.is_finite() && ratio >= 1.5 {
                seam_outliers.push((file_id, ratio));
            }
            seam_ratios.push(ratio);
            if terrain.mod2x() {
                doubled = doubled.saturating_add(1);
            }
        }
    }

    println!("swept {swept} directory records");
    println!("mod2x lighting (MapParameters flags & 0x20): {doubled} of {decoded} decoded maps");
    println!("map containers (ffna, type 3): {containers}");
    println!("terrain decoded: {decoded} of {containers}");
    println!("refusals: {refused:?}");
    println!("placements: {placements:?}");
    println!("distinct dimension pairs: {}", dimensions.len());
    println!("dimensions: {dimensions:?}");
    println!("largest grid: {biggest:?}");
    println!("smallest grid: {smallest:?}");
    println!("most elongated: {most_elongated:?}");
    println!("widest relief: {widest_relief:?}");
    seam_ratios.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    println!("worst block-seam ratio: {worst_seam:?}");
    println!(
        "block-seam ratio: median {:.3}, p99 {:.3}, >= 1.5: {} of {decoded}",
        seam_ratios[seam_ratios.len() / 2],
        seam_ratios[seam_ratios.len() * 99 / 100],
        seam_outliers.len()
    );
    println!("block-seam outliers: {seam_outliers:?}");

    // A directory sweep reaches the first-stream heads, so this counts SLOTS
    // reached by a file id. The range is wide enough to survive a game patch,
    // and narrow enough to fail a sweep that found the wrong thing.
    assert!(
        (300..=800).contains(&containers),
        "expected the retail map corpus to be a few hundred containers \
         (known: 370 maps / 740 containers), found {containers}"
    );
    assert_eq!(
        decoded, containers,
        "every FFNA type-3 container must decode its terrain; refusals: {refused:?}"
    );
    // **The block-seam statistic, over its own population.** A row-major
    // read of the block-tiled heightmap moves EVERY map's ratio, so the
    // median is what is asserted; the maximum cannot be, because maps whose
    // relief is aligned to the 32-cell block grid legitimately exceed 1.5 on a
    // correct read.
    let median = seam_ratios[seam_ratios.len() / 2];
    assert!(
        median < 1.1,
        "the median block-seam ratio over {decoded} maps is {median}; a              correct de-tiling gives column 32 no special status, so a median              away from 1 is the block-tiled misread applied to the whole corpus"
    );
    assert!(
        dimensions.len() > 20,
        "the corpus spans ~104 dimension pairs; {} is too \
         few to be the whole set, and a verdict earned on one shape is not \
         a verdict about the format",
        dimensions.len()
    );
}

/// Five maps chosen by CONTENT, end to end: fetch, decode, place, check
/// the border ring, and check the heightfield is the surface the file
/// describes rather than a permutation of it.
///
/// # Why five and why these five
///
/// Every id here is the answer to a question the survey above asks of the whole
/// corpus:
///
/// - `10682`: the largest grid, 768 x 384.
/// - `127718`: the smallest, one storage block (32 x 32), so no block seam,
///   and perfectly flat, so the control has no power on it.
/// - `12244`: the most elongated, 256 x 1024, where a `dim_x`/`dim_y`
///   transposition cannot hide.
/// - `292251`: the widest relief.
/// - `325404`: the **worst** block-seam ratio, relief authored on the 32-cell
///   block grid, so the instrument has no power (576 x 192). Included so that
///   is on the record.
///
/// # What it asserts, and the control that gates it
///
/// Fails on a decode with the right *shape* and the wrong *content* -- a
/// row-major read of the block-tiled heightmap, which returns a scrambled
/// surface with exactly the right byte count: it looks like a working parser
/// and fails only visually. Every statistic over the whole grid -- min, max,
/// mean, histogram -- is **identical** under that defect, because it is a
/// permutation. What differs is *where* the discontinuities are, which
/// [`seam_ratio`] measures.
///
/// A bound on neighbouring steps would fail a correct decode, because there
/// are cliffs. So this check is gated by its own control: the same heights are
/// re-permuted into the defect, and the seam assertion is made **only on the maps
/// where the control reproduces it**. Where it does not, the test says so and
/// asserts nothing.
///
/// The vacuity guard is the last assertion: at least three of the five must
/// be discriminated, so a control that silently stopped working fails here
/// instead of turning every case into a pass.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn a_spread_of_retail_maps_decodes_the_surface_and_not_a_permutation_of_it() {
    let Some(mut archive) = open() else {
        return;
    };

    let mut discriminated = 0_usize;
    let mut without_power: Vec<u32> = Vec::new();
    for file_id in chosen_maps() {
        let bytes = archive
            .read_plain(file_id)
            .unwrap_or_else(|error| panic!("map {file_id} would not read: {error}"));
        let map = load_map(&FakeSource::default().with(file_id, bytes), file_id);
        assert_eq!(map.outcome().skipped, None, "map {file_id} must decode");
        assert_eq!(map.outcome().placement, Placement::MapRect);

        let terrain = map.terrain().expect("terrain decoded");
        let columns = terrain.columns() as usize;
        let rows = terrain.rows() as usize;
        assert_eq!(
            columns,
            map.outcome().cells_x as usize + 1,
            "map {file_id}: the grid is one vertex column wider than its cells"
        );
        assert_eq!(rows, map.outcome().cells_y as usize + 1);
        assert_eq!(terrain.heights().len(), columns * rows);

        // The border ring, on real data. A zero-filled ring is the *"wall
        // dropping to z = 0 around every map"* the decoder's docs name, and
        // it is invisible on any map whose edge happens to be at zero.
        let heights = terrain.heights();
        for column in 0..columns {
            assert_eq!(
                heights[(rows - 1) * columns + column],
                heights[(rows - 2) * columns + column],
                "map {file_id}: ring row {} must replicate row {}",
                rows - 1,
                rows - 2
            );
        }
        for row in 0..rows {
            assert_eq!(
                heights[row * columns + columns - 1],
                heights[row * columns + columns - 2],
                "map {file_id}: ring column {} must replicate column {}",
                columns - 1,
                columns - 2
            );
        }

        let (low, high) = terrain.height_range();
        let relief = high - low;
        let read = seam_ratio(heights, columns, rows);
        let scrambled = scramble_as_row_major(heights, columns, rows);
        let control = seam_ratio(&scrambled, columns, rows);
        let has_power = control > 2.0 && control > read * 2.0;
        println!(
            "map {file_id}: {}x{} cells, relief {relief}, seam ratio {read:.3}, \
             row-major control {control:.3}, instrument {}",
            map.outcome().cells_x,
            map.outcome().cells_y,
            if has_power {
                "discriminates"
            } else {
                "HAS NO POWER"
            }
        );

        if has_power {
            discriminated = discriminated.saturating_add(1);
            assert!(
                read < 1.5,
                "map {file_id}: a step across a 32-cell block boundary is \
                 {read}x a step inside a block, while the row-major control \
                 of the same heights gives {control}. That ordering is the \
                 block-tiled misread"
            );
        } else {
            without_power.push(file_id);
        }
    }

    println!("the check had no power on: {without_power:?}");
    assert!(
        discriminated >= 3,
        "the row-major control discriminated on only {discriminated} of the five \
         maps; below that this test is passing because it is testing \
         nothing, not because the decode is right"
    );
}

/// Mean absolute neighbour step **across** a 32-cell block boundary,
/// divided by the mean **inside** a block. Both axes, pooled.
///
/// The denominator is the map's own roughness, so the statistic is
/// dimensionless and needs no threshold tuned per map.
fn seam_ratio(heights: &[f32], columns: usize, rows: usize) -> f64 {
    let mut seam = (0.0_f64, 0_u64);
    let mut inside = (0.0_f64, 0_u64);
    let add = |bucket: &mut (f64, u64), step: f32| {
        bucket.0 += f64::from(step.abs());
        bucket.1 += 1;
    };
    for row in 0..rows {
        for column in 1..columns {
            let step = heights[row * columns + column] - heights[row * columns + column - 1];
            if column % 32 == 0 {
                add(&mut seam, step);
            } else {
                add(&mut inside, step);
            }
        }
    }
    for row in 1..rows {
        for column in 0..columns {
            let step = heights[row * columns + column] - heights[(row - 1) * columns + column];
            if row % 32 == 0 {
                add(&mut seam, step);
            } else {
                add(&mut inside, step);
            }
        }
    }
    assert!(seam.1 > 0 && inside.1 > 0, "both buckets must be populated");
    let seam_mean = seam.0 / seam.1 as f64;
    let inside_mean = inside.0 / inside.1 as f64;
    if inside_mean <= 0.0 {
        return f64::INFINITY;
    }
    seam_mean / inside_mean
}

/// The defect, applied to a correct grid: re-tile it into the file's own
/// `block * 1024 + within` order, then read that order row-major.
///
/// The bordered ring is dropped from the tiling — it is not in the file —
/// and re-appended by clamping, so the result is the same shape as the
/// input and differs from it only by the permutation under test.
fn scramble_as_row_major(heights: &[f32], columns: usize, rows: usize) -> Vec<f32> {
    let dim_x = columns - 1;
    let dim_y = rows - 1;
    let blocks_x = dim_x / 32;
    let mut raw = vec![0.0_f32; dim_x * dim_y];
    for y in 0..dim_y {
        for x in 0..dim_x {
            let block = (y / 32) * blocks_x + (x / 32);
            let within = (y % 32) * 32 + (x % 32);
            raw[block * 1024 + within] = heights[y * columns + x];
        }
    }
    let mut out = vec![0.0_f32; columns * rows];
    for row in 0..rows {
        for column in 0..columns {
            let x = column.min(dim_x - 1);
            let y = row.min(dim_y - 1);
            out[row * columns + column] = raw[y * dim_x + x];
        }
    }
    out
}
