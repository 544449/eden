//! The goal tree against retail maps (`#[ignore]`, `EDEN_GAME_DAT`): the tree
//! equals `find`, and the build / re-plan timings, on the bench's seeded pairs.
//! Per pair: build the goal's tree, re-plan from the start, compare with `find`.
//!
//! ```text
//! cargo test -p eden-pathing --release --lib -- --ignored --nocapture milepath::tree
//! ```

#![allow(
    clippy::cast_precision_loss,
    clippy::integer_division,
    reason = "test statistics"
)]

use std::time::{Duration, Instant};

use super::*;
use crate::milepath::bench::{PAIR_SEED, PAIRS_PER_MAP, Stats, bench_maps, pairs};

/// Runs per timing (the median of three p50s, the largest p99).
const RUNS: usize = 3;

/// Mismatches printed per map.
const SHOWN: usize = 12;

fn line(file_id: u32, metric: &str, st: &Stats) {
    println!(
        "bench {file_id} {metric} n={} p50={:?} p99={:?} max={:?}",
        st.n, st.p50, st.p99, st.max
    );
}

/// 0 mismatches over 1,000 pairs per map; the build and the re-plan timed per pair.
#[test]
#[ignore = "retail: reads EDEN_GAME_DAT; run with --release for the timings"]
fn tree_equals_find_and_bench() {
    println!(
        "machine logical_cores={}",
        std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get)
    );
    let mut s = Scratch::new();
    let none = BlockedPlanes::default();
    for (file_id, map) in bench_maps() {
        let g = graph(&map);
        let list = pairs(&map, PAIRS_PER_MAP, PAIR_SEED);
        let (mut builds_p50, mut routes_p50) = (Vec::new(), Vec::new());
        let (mut builds_p99, mut routes_p99) = (Duration::ZERO, Duration::ZERO);
        let mut miss = 0_usize;
        let mut work = (0_u64, 0_u64);
        for run in 0..RUNS {
            let mut builds = Vec::with_capacity(list.len());
            let mut routes = Vec::with_capacity(list.len());
            work = (0, 0);
            for (i, &(a, b)) in list.iter().enumerate() {
                let t0 = Instant::now();
                let t = GoalTree::build(&g, &map, &none, b, &mut s);
                builds.push(t0.elapsed());
                let Ok(t) = t else {
                    panic!("map {file_id} pair {i}: no tree for an exact-located goal");
                };
                work.0 += u64::from(t.stats().settled);
                work.1 += u64::from(t.stats().relaxed);
                let t1 = Instant::now();
                let got = t.route_from(&g, &map, &none, a, b, &mut s).unwrap();
                routes.push(t1.elapsed());
                if run == 0 {
                    let want = find(&g, &map, &none, a, b, &mut s);
                    if !agree(&got, &want) {
                        miss += 1;
                        if miss <= SHOWN {
                            println!("tree {file_id} pair {i}: tree {got:?} find {want:?}");
                        }
                    }
                }
            }
            let (bs, rs) = (Stats::of(&mut builds), Stats::of(&mut routes));
            line(file_id, "tree_build", &bs);
            line(file_id, "route_from", &rs);
            builds_p50.push(bs.p50);
            routes_p50.push(rs.p50);
            builds_p99 = builds_p99.max(bs.p99);
            routes_p99 = routes_p99.max(rs.p99);
        }
        builds_p50.sort_unstable();
        routes_p50.sort_unstable();
        println!(
            "bench {file_id} tree_build median_p50={:?} largest_p99={builds_p99:?} \
             route_from median_p50={:?} largest_p99={routes_p99:?} settled={} relaxed={}",
            builds_p50[builds_p50.len() / 2],
            routes_p50[routes_p50.len() / 2],
            work.0,
            work.1
        );
        println!("tree {file_id} pairs={} mismatches={miss}", list.len());
        assert_eq!(miss, 0, "tree, map {file_id}");
    }
}
