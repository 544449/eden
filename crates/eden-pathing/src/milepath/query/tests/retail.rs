//! The one-shot query against retail maps (`#[ignore]`, `EDEN_GAME_DAT`): its
//! reference checks and the timing, on the bench's seeded pairs.
//!
//! - **GWToolbox**: its `AStar::Search` on the same pairs, from the hand-run
//!   reference's `<file id>.astar.txt` in the directory `EDEN_MILEPATH_REFERENCE`
//!   names (skipped, and said so, when unset): the outcome agrees except for
//!   line-of-sight routes GWToolbox refuses, the cost within 1e-3 relative, the
//!   points within 0.01 units on ≥ 99%.
//! - **The client**: Eden's client `find_path` with no cost cap: the pairs
//!   connected differently, and those where the `MilePath` cost passes the
//!   client's path length × 1.001, counted and printed. A connectivity
//!   difference must be GWToolbox's too (its DFS caps) when the
//!   reference is there; without it every one fails.
//!
//! ```text
//! cargo test -p eden-pathing --release --lib -- --ignored --nocapture milepath::query
//! ```

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division,
    reason = "test statistics"
)]

use crate::{PathOutcome, SearchLimits, find_path};

use super::*;
use crate::milepath::bench::{PAIR_SEED, PAIRS_PER_MAP, bench_maps, pairs};

/// The GWToolbox check's cost tolerance, relative.
const COST_TOLERANCE: f32 = 1.0e-3;

/// The GWToolbox check's point tolerance, game units.
const POINT_TOLERANCE: f32 = 0.01;

/// The GWToolbox check: the share of pairs whose points must agree.
const POINTS_AGREE_SHARE: f64 = 0.99;

/// The slack over the game's path length.
const LENGTH_SLACK: f32 = 1.001;

/// GWToolbox's `Pathing::Error::OK` and `FailedToFinializePath`.
const ERROR_OK: u32 = 0;

/// Mismatches printed per map and kind.
const SHOWN: usize = 12;

/// One line of the reference's `astar.txt`: `a i err cost ready n x:y:z...`.
#[derive(Debug)]
struct ReferenceRow {
    err: u32,
    cost: f32,
    ready: bool,
    points: Vec<MapPoint>,
}

fn bits(hex: &str) -> f32 {
    f32::from_bits(u32::from_str_radix(hex, 16).unwrap())
}

fn read_reference(file_id: u32) -> Option<Vec<ReferenceRow>> {
    let dir = std::env::var_os("EDEN_MILEPATH_REFERENCE")?;
    let path = std::path::Path::new(&dir).join(format!("{file_id}.astar.txt"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} would not read: {e}", path.display()));
    let rows = text
        .lines()
        .filter(|l| l.starts_with("a "))
        .map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let points = f[6..]
                .iter()
                .map(|p| {
                    let c: Vec<&str> = p.split(':').collect();
                    MapPoint::new(bits(c[0]), bits(c[1]), c[2].parse().unwrap())
                })
                .collect();
            ReferenceRow {
                err: f[2].parse().unwrap(),
                cost: bits(f[3]),
                ready: f[4] == "1",
                points,
            }
        })
        .collect();
    Some(rows)
}

fn near(a: &[MapPoint], b: &[MapPoint]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(p, q)| {
            (p.x - q.x).abs() <= POINT_TOLERANCE && (p.y - q.y).abs() <= POINT_TOLERANCE
        })
}

fn client_length(map: &PathMap, from: MapPoint, to: MapPoint) -> Option<f32> {
    let limits = SearchLimits {
        max_cost: f32::INFINITY,
        max_count: usize::MAX,
    };
    let PathOutcome::Found(w) = find_path(map, &BlockedPlanes::default(), from, to, limits) else {
        return None;
    };
    let mut at = [from.x, from.y];
    let mut len = 0.0_f32;
    for p in &w {
        let q = [p.point.x, p.point.y];
        len += distance(at, q);
        at = q;
    }
    Some(len)
}

/// The GWToolbox and client checks on the five bench maps.
#[test]
#[ignore = "retail: reads EDEN_GAME_DAT (EDEN_REQUIRE_GAME_DAT=1 makes its skip a failure, `bench::open_archive`) and EDEN_MILEPATH_REFERENCE for the GWToolbox check"]
#[allow(
    clippy::too_many_lines,
    reason = "three reference checks over one pass of the pairs"
)]
fn query_matches_the_references() {
    let mut s = Scratch::new();
    for (file_id, map) in bench_maps() {
        let g = graph(&map);
        let list = pairs(&map, PAIRS_PER_MAP, PAIR_SEED);
        let reference = read_reference(file_id);
        let (mut found, mut both, mut sight, mut outcome_miss, mut cost_miss, mut point_miss) =
            (0, 0, 0, 0, 0, 0);
        let (mut connect_miss, mut connect_unshared, mut length_over, mut client_none) =
            (0, 0, 0, 0);
        for (i, &(a, b)) in list.iter().enumerate() {
            let o = find(&g, &map, &BlockedPlanes::default(), a, b, &mut s);
            let eden = match &o {
                MileOutcome::Found(r) => Some(r),
                _ => None,
            };
            found += usize::from(eden.is_some());
            // Against the client.
            let client = client_length(&map, a, b);
            client_none += usize::from(client.is_none());
            if eden.is_some() != client.is_some() {
                connect_miss += 1;
                // Shared: GWToolbox answers as Eden does (its caps).
                let shared = reference.as_ref().is_some_and(|rows| {
                    (rows[i].err == ERROR_OK && rows[i].ready) == eden.is_some()
                });
                connect_unshared += usize::from(!shared);
                if connect_miss <= SHOWN {
                    println!(
                        "connectivity {file_id} pair {i}: eden {o:?} client {client:?} shared_with_gwtb={shared}"
                    );
                }
            }
            if let (Some(r), Some(len)) = (eden, client)
                && r.cost > len * LENGTH_SLACK
            {
                length_over += 1;
                if length_over <= SHOWN {
                    println!("length {file_id} pair {i}: eden {} client {len}", r.cost);
                }
            }
            // Against GWToolbox.
            let Some(rows) = &reference else {
                continue;
            };
            let row = &rows[i];
            let gwtb = row.err == ERROR_OK && row.ready;
            match (eden, gwtb) {
                (Some(r), true) => {
                    both += 1;
                    let rel = (r.cost - row.cost).abs() / row.cost.max(f32::MIN_POSITIVE);
                    if rel > COST_TOLERANCE {
                        cost_miss += 1;
                        println!(
                            "gwtb cost {file_id} pair {i}: eden {} gwtb {} ({} vs {} points)",
                            r.cost,
                            row.cost,
                            r.points.len(),
                            row.points.len()
                        );
                    }
                    if !near(&r.points, &row.points) {
                        point_miss += 1;
                        if point_miss <= SHOWN {
                            println!(
                                "gwtb points {file_id} pair {i}: eden {:?} gwtb {:?}",
                                r.points, row.points
                            );
                        }
                    }
                }
                (Some(r), false) if r.points.len() == 2 => {
                    // Line of sight where GWToolbox's empty-edge test fires.
                    sight += 1;
                    println!(
                        "gwtb sight {file_id} pair {i}: eden {r:?} gwtb err {}",
                        row.err
                    );
                }
                (None, false) => {}
                _ => {
                    outcome_miss += 1;
                    println!(
                        "gwtb outcome {file_id} pair {i}: eden {o:?} gwtb err {} ready {} cost {}",
                        row.err, row.ready, row.cost
                    );
                }
            }
        }
        println!(
            "query {file_id} pairs={} found={found} client_unconnected={client_none} \
             connectivity_miss={connect_miss} connectivity_unshared={connect_unshared} \
             length_over={length_over}",
            list.len()
        );
        if reference.is_some() {
            println!(
                "gwtb {file_id} both_found={both} sight={sight} outcome_miss={outcome_miss} \
                 cost_miss={cost_miss} point_miss={point_miss}"
            );
            assert_eq!(outcome_miss, 0, "gwtb outcome, map {file_id}");
            assert_eq!(cost_miss, 0, "gwtb cost, map {file_id}");
            assert!(
                (both - point_miss) as f64 >= POINTS_AGREE_SHARE * both as f64,
                "gwtb points, map {file_id}"
            );
        } else {
            println!("gwtb {file_id} SKIPPED -- NOT A PASS: EDEN_MILEPATH_REFERENCE unset");
        }
        assert_eq!(
            connect_unshared, 0,
            "connectivity not shared with GWToolbox, map {file_id}"
        );
    }
}
