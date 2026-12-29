//! Retail smoke tests over the real archive, `#[ignore]`d.
//!
//! **Map geometry comes from the archive (`EDEN_GAME_DAT`), not the Eden
//! container**: the container does not serve map containers. Read-only,
//! no socket, no network fallback.
//!
//! ```text
//! cargo test -p eden-pathing --lib -- --ignored --nocapture retail
//! ```
//!
//! Point `EDEN_GAME_DAT` at a copy when the game runs; `EDEN_REQUIRE_GAME_DAT=1`
//! turns a skip into a failure.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::too_many_lines,
    reason = "test statistics"
)]

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use eden_assets::map::{MapChunks, Trapezoid};
use eden_container::legacy::LegacyArchive;

use super::*;

/// What the archive sweep met. Every failure class is counted, not skipped:
/// a sweep that drops what it cannot parse reports the parsable remainder as
/// the whole archive.
#[derive(Debug, Default)]
struct Survey {
    /// `ffna` type-3 containers that parsed.
    containers: u32,
    /// Directory records `read_plain` would not read (any kind of file).
    unreadable: u32,
    /// Type-3 `ffna` files whose container walk failed.
    container_errors: u32,
    /// Containers with no usable `Path` record.
    no_path: u32,
    /// Containers whose selected `Path` record would not decode.
    decode_errors: Vec<u32>,
    /// Chunks `PathMap::new` refused.
    refused: Vec<u32>,
}

/// Every map's `Path` chunk (stage 2, the head stream), as `(file id, map)`,
/// with the survey of what was not a map.
fn retail_scan() -> Option<(Vec<(u32, PathMap)>, Survey)> {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(path) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is unset"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
        return None;
    };
    let mut archive = match LegacyArchive::open_path(std::path::Path::new(&path)) {
        Ok(a) => a,
        Err(error) => {
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 and the archive would not open: {error}"
            );
            println!("SKIPPED -- NOT A PASS: the archive would not open ({error})");
            return None;
        }
    };
    let mut seen = BTreeSet::new();
    let records: Vec<u32> = archive
        .directory_records()
        .filter(|r| seen.insert(r.mft_index))
        .map(|r| r.file_id)
        .collect();
    let mut maps = Vec::new();
    let mut survey = Survey::default();
    for file_id in records {
        let Ok(bytes) = archive.read_plain(file_id) else {
            survey.unreadable += 1;
            continue;
        };
        if bytes.get(..4) != Some(&b"ffna"[..]) || bytes.get(4) != Some(&3) {
            continue;
        }
        let Ok(chunks) = MapChunks::parse(&bytes) else {
            survey.container_errors += 1;
            continue;
        };
        survey.containers += 1;
        // The navmesh's own selection: a map whose last record will not
        // decode is counted, not read from an earlier one.
        let chunk = match crate::navmesh::path_chunk(&chunks) {
            Ok(chunk) => chunk,
            Err(crate::navmesh::NavmeshError::NoPathChunk) => {
                survey.no_path += 1;
                continue;
            }
            Err(_) => {
                survey.decode_errors.push(file_id);
                continue;
            }
        };
        let rect = crate::navmesh::map_parameters(&chunks).map(|p| p.rect);
        // A refused map is a failure: retail has no ambiguous pairing.
        let Ok(map) = PathMap::new(chunk) else {
            survey.refused.push(file_id);
            continue;
        };
        let map = match rect {
            Some(r) => map.with_rect(r),
            None => map,
        };
        maps.push((file_id, map));
    }
    Some((maps, survey))
}

/// Every map's `Path` chunk, as `(file id, map)`; a decode failure or a
/// refusal fails the test here too.
fn retail_maps() -> Option<Vec<(u32, PathMap)>> {
    let (maps, survey) = retail_scan()?;
    assert!(
        survey.decode_errors.is_empty() && survey.refused.is_empty(),
        "{survey:?}"
    );
    Some(maps)
}

/// Population bounds on maps with a `Path` chunk. The ceiling leaves room for a
/// newer archive, not for a doubled sweep.
const MAPS_FLOOR: usize = 370;
const MAPS_CEILING: usize = 380;

/// Every retail `Path` chunk the navmesh selects decodes and pairs, and the
/// population is the archive's: a sweep that quietly drops a failing map
/// (`.ok`, `filter_map`, `continue`) leaves `maps` short and goes red on the
/// floor or on the failure lists.
///
/// Fails when `navmesh::path_chunk` fails for a map with more than five planes:
/// `decode_errors` is non-empty.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn every_retail_path_chunk_parses() {
    let Some((maps, survey)) = retail_scan() else {
        return;
    };
    println!("maps {} {survey:?}", maps.len());
    assert!(survey.decode_errors.is_empty(), "{survey:?}");
    assert!(survey.refused.is_empty(), "{survey:?}");
    assert_eq!(survey.container_errors, 0, "{survey:?}");
    assert_eq!(survey.unreadable, 0, "{survey:?}");
    assert_eq!(
        usize::try_from(survey.containers).unwrap(),
        maps.len() + usize::try_from(survey.no_path).unwrap(),
        "every container is a map with a navmesh or counted without one"
    );
    assert!(
        (MAPS_FLOOR..=MAPS_CEILING).contains(&maps.len()),
        "population {} outside {MAPS_FLOOR}..={MAPS_CEILING}",
        maps.len()
    );
}

/// Cells shorter than this are slivers: their centre is not reliably inside.
const THIN: f32 = 0.05;

/// How far `(x, y)` lies outside `t`, in world units, by exact `f64`
/// geometry: `0` inside or on the boundary; else the larger of the vertical
/// and the horizontal (at the clamped `y`) overshoot.
fn exact_off(x: f32, y: f32, t: &Trapezoid) -> f64 {
    let (x, y) = (f64::from(x), f64::from(y));
    let (yb, yt) = (f64::from(t.y_bottom), f64::from(t.y_top));
    let dy = (yb - y).max(y - yt).max(0.0);
    let yc = y.clamp(yb.min(yt), yt.max(yb));
    let (xl, xr) = if yt > yb {
        let k = (yc - yb) / (yt - yb);
        (
            f64::from(t.x_bottom_left) + k * f64::from(t.x_top_left - t.x_bottom_left),
            f64::from(t.x_bottom_right) + k * f64::from(t.x_top_right - t.x_bottom_right),
        )
    } else {
        // A flat cell is its two edges on one line: their union.
        (
            f64::from(t.x_bottom_left.min(t.x_top_left)),
            f64::from(t.x_bottom_right.max(t.x_top_right)),
        )
    };
    let dx = (xl - x).max(x - xr).max(0.0);
    dx.max(dy)
}

/// A point strictly inside `t`: the midpoint of its mid-height segment.
fn centre(t: &Trapezoid) -> (f32, f32) {
    let y = f32::midpoint(t.y_top, t.y_bottom);
    let xl = f32::midpoint(t.x_top_left, t.x_bottom_left);
    let xr = f32::midpoint(t.x_top_right, t.x_bottom_right);
    (f32::midpoint(xl, xr), y)
}

/// Every retail trapezoid's centre locates to that trapezoid; the pairing
/// pass meets no refused case; and a spread of real queries
/// run, with timings.
///
/// Fails when a descent picks the wrong child, a wrong X-node side sign, or a
/// runtime id numbering that drifts from the loader's. Degenerate cells —
/// zero-width, or a sliver under [`THIN`] units tall whose `f32` centre rounds
/// onto its own edge — are counted and printed, not asserted.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn retail_point_location_and_query_smoke() {
    let Some(maps) = retail_maps() else {
        return;
    };
    assert!(!maps.is_empty(), "no map carried a parsable Path chunk");
    let (mut cells, mut located, mut degenerate, mut elsewhere) = (0_u64, 0_u64, 0_u64, 0_u64);
    let mut pairing = PairingStats::default();
    let mut with_rect = 0_u32;
    let started = Instant::now();
    for (_, map) in &maps {
        let s = map.pairing();
        pairing.paired += s.paired;
        pairing.unpaired += s.unpaired;
        with_rect += u32::from(map.rect().is_some());
        for id in 0..map.trapezoid_count() {
            let (plane, t) = map.trapezoid(TrapId(id)).unwrap();
            cells += 1;
            let (x, y) = centre(t);
            // Every miss that is not flat is a sliver under 0.01 units tall,
            // whose f32 centre sits within rounding of its edge.
            let flat = t.y_top - t.y_bottom < THIN
                || t.x_top_right <= t.x_top_left && t.x_bottom_right <= t.x_bottom_left;
            match find_trapezoid(map, x, y, plane) {
                Some(TrapId(got)) if got == id => located += 1,
                _ if flat => degenerate += 1,
                got => {
                    elsewhere += 1;
                    if elsewhere <= 12 {
                        let other = got.and_then(|g| map.trapezoid(g)).map(|(_, t)| *t);
                        println!(
                            "ELSEWHERE {id} plane {plane} centre ({x}, {y}) cell {t:?} -> {got:?} {other:?}"
                        );
                    }
                }
            }
        }
    }
    println!(
        "maps {} ({with_rect} with a rect) cells {cells} located {located} degenerate \
         {degenerate} elsewhere {elsewhere} ({:?}); pairing {pairing:?}",
        maps.len(),
        started.elapsed()
    );
    assert_eq!(
        elsewhere, 0,
        "a non-degenerate cell's centre located elsewhere"
    );

    // Queries: on the five maps with the most cells, from each ground cell's
    // centre to cells spread across the plane, plus the 25-unit range.
    let mut by_size: Vec<&(u32, PathMap)> = maps.iter().collect();
    by_size.sort_by_key(|(_, m)| std::cmp::Reverse(m.trapezoid_count()));
    let none = BlockedPlanes::default();
    for (file_id, map) in by_size.into_iter().take(5) {
        let ground = map.plane(0).map_or(0, |p| p.trapezoids.len());
        let step = (ground / 40).max(1);
        let centres: Vec<(f32, f32)> = map.chunk().planes[0]
            .trapezoids
            .iter()
            .step_by(step)
            .map(centre)
            .collect();
        let (mut found, mut partial, mut walked, mut none_found) = (0, 0, 0, 0);
        let mut worst = Duration::ZERO;
        let mut reasons = std::collections::BTreeMap::new();
        let (mut off_cell, mut worst_off) = (0_u32, (0.0_f64, String::new()));
        let mut total = Duration::ZERO;
        let mut queries = 0_u32;
        for (i, &(ax, ay)) in centres.iter().enumerate() {
            for &(bx, by) in centres.iter().skip(i + 1).step_by(3) {
                let t = Instant::now();
                let out = find_path(
                    map,
                    &none,
                    MapPoint::new(ax, ay, 0),
                    MapPoint::new(bx, by, 0),
                    SearchLimits::MOVEMENT,
                );
                let took = t.elapsed();
                total += took;
                worst = worst.max(took);
                queries += 1;
                match out {
                    PathOutcome::Found(w) => {
                        found += 1;
                        let last = w.last().unwrap().point;
                        assert_eq!(
                            (last.x, last.y),
                            (bx, by),
                            "map {file_id}: path ends off target"
                        );
                        // Each waypoint names a cell on its own plane; how far
                        // off that cell it lies (exact geometry, not the
                        // table-approximate distance) is measured.
                        for wp in &w {
                            let (plane, t) = map.trapezoid(wp.trapezoid.unwrap()).unwrap();
                            assert_eq!(plane, wp.point.plane, "map {file_id}: {wp:?}");
                            let d = exact_off(wp.point.x, wp.point.y, t);
                            if d > 0.05 {
                                off_cell += 1;
                            }
                            if d > worst_off.0 {
                                worst_off = (d, format!("{wp:?} in {t:?}"));
                            }
                        }
                    }
                    PathOutcome::Partial(_) => partial += 1,
                    PathOutcome::Walked(_) => walked += 1,
                    PathOutcome::NoPath(why) => {
                        none_found += 1;
                        *reasons.entry(format!("{why:?}")).or_insert(0_u32) += 1;
                    }
                }
            }
        }
        assert!(
            !reasons.contains_key("WorkCap"),
            "map {file_id}: Eden's caps bit"
        );
        println!(
            "map {file_id}: {off_cell} waypoints more than 0.05 off their cell; worst {:.3}: {}",
            worst_off.0, worst_off.1
        );
        // A portal point on a one-unit-tall cell can be 0.042 off.
        assert_eq!(off_cell, 0, "map {file_id}: a waypoint is off its cell");
        let q = PathQuery {
            map,
            blocked: &none,
        };
        let t = Instant::now();
        let mut in_range = 0;
        for &(ax, ay) in &centres {
            let d = q.path_distance(
                MapPoint::new(ax, ay, 0),
                MapPoint::new(ax + 20.0, ay, 0),
                25.0,
            );
            assert!(d <= 26.0 && !d.is_nan());
            in_range += u32::from(d <= 25.0);
        }
        let range_took = t.elapsed();
        // Walk-and-slide from each centre in eight directions, 500 units
        // (the keyboard walk, max 9); each point's named cell is on
        // its plane. Measured, not asserted: a point the slide ends on names
        // the cell the walker last took (set only
        // on a corner or an exit), up to ~200 units away.
        let t = Instant::now();
        let (mut walks, mut empty, mut walk_off, mut walk_worst) = (0_u32, 0_u32, 0_u32, 0.0_f64);
        for &(ax, ay) in &centres {
            for k in 0..8_u8 {
                let angle = f32::from(k) * std::f32::consts::FRAC_PI_4;
                let delta = eden_math::Vec2 {
                    x: 500.0 * angle.cos(),
                    y: 500.0 * angle.sin(),
                };
                let pts = path_along(
                    map,
                    &none,
                    MapPoint::new(ax, ay, 0),
                    delta,
                    WalkMode::Slide,
                    9,
                );
                walks += 1;
                empty += u32::from(pts.is_empty());
                for wp in &pts {
                    let (plane, t) = map.trapezoid(wp.trapezoid.unwrap()).unwrap();
                    assert_eq!(plane, wp.point.plane, "map {file_id}: {wp:?}");
                    let d = exact_off(wp.point.x, wp.point.y, t);
                    walk_off += u32::from(d > 0.05);
                    walk_worst = walk_worst.max(d);
                }
            }
        }
        println!(
            "map {file_id}: {walks} walks ({empty} count 0) in {:?}; {walk_off} points more than \
             0.05 off their cell, worst {walk_worst:.3}",
            t.elapsed()
        );
        println!(
            "map {file_id}: {} cells, {} planes; {queries} paths: found {found} partial {partial} \
             walked {walked} none {none_found} {reasons:?}, mean {:?} worst {worst:?} (debug build); {} range(25) \
             queries in {range_took:?}, {in_range} within",
            map.trapezoid_count(),
            map.chunk().planes.len(),
            total / queries.max(1),
            centres.len()
        );
    }
}
