//! The retail bench harness and its seeded endpoint pairs.
//!
//! Retail runs are `#[ignore]`d and read the five bench maps from the archive:
//!
//! ```text
//! cargo test -p eden-pathing --release --lib -- --ignored --nocapture milepath::bench
//! ```
//!
//! `EDEN_GAME_DAT` names the archive; it may list several paths separated by
//! `;`, tried in order, so a locked archive falls through to a copy.
//! `EDEN_REQUIRE_GAME_DAT=1` turns a skip into a failure (`crate::retail`'s
//! pattern). Each metric prints one line per map:
//! `bench <file id> <metric> n=.. p50=.. p99=.. max=..`.
//!
//! The GWToolbox reference is not here: it is run by hand.
//! [`export_reference_inputs`] writes what it reads (the seeded pairs) and what it
//! is compared against (Eden's points, portals and rows, floats as bit
//! patterns) into the directory `EDEN_MILEPATH_REFERENCE` names.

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
    reason = "test statistics"
)]

use std::time::{Duration, Instant};

use eden_container::legacy::LegacyArchive;

use super::route::{
    Connections, MapRoute, Meshes, NoRoute, RouteQuery, RouteStats, Walk, find_route,
};
use super::service::MapId;
use super::teleports::{PROPHETS_PATH, THE_SCAR};
use super::{
    BuildLimits, End, MileGraph, MileOutcome, MileRoute, PointSet, Scratch, Teleport, find,
    teleports_for,
};
use crate::{BlockedPlanes, MapPoint, PathMap, TrapId, find_trapezoid};

/// The archive, opened from a path.
type Archive = LegacyArchive<std::fs::File>;

/// The bench map set, by file id: largest, second, densest graph, the p90 map,
/// and ≈ the median.
pub(super) const BENCH_MAPS: [u32; 5] = [380_825, 291_861, 292_090, 292_319, 13_105];

/// The bench pair seed.
pub(super) const PAIR_SEED: u32 = 0x1234_5678;

/// Pairs per map.
pub(super) const PAIRS_PER_MAP: usize = 1_000;

/// Runs per metric (the median of three p50s, the largest p99).
const RUNS: usize = 3;

/// Timed builds per run for a build metric.
const BUILDS_PER_RUN: usize = 11;

/// The bench maps from `EDEN_GAME_DAT`, as `(file id, map)`; empty when the
/// archive is not configured (a skip, unless `EDEN_REQUIRE_GAME_DAT=1`).
pub(super) fn bench_maps() -> Vec<(u32, PathMap)> {
    maps_from_dat(&BENCH_MAPS)
}

/// The maps `file_ids` from `EDEN_GAME_DAT`, as for [`bench_maps`].
fn maps_from_dat(file_ids: &[u32]) -> Vec<(u32, PathMap)> {
    let Some(mut archive) = open_archive() else {
        return Vec::new();
    };
    file_ids
        .iter()
        .map(|&file_id| (file_id, read_map(&mut archive, file_id)))
        .collect()
}

/// One map from an open archive; panics when it does not read or load.
fn read_map(archive: &mut Archive, file_id: u32) -> PathMap {
    let bytes = archive
        .read_plain(file_id)
        .unwrap_or_else(|e| panic!("map {file_id} would not read: {e}"));
    crate::navmesh::path_map_from_container(&bytes)
        .unwrap_or_else(|e| panic!("map {file_id} would not load: {e}"))
}

/// The first archive of `EDEN_GAME_DAT` that opens; `None` (a skip, unless
/// `EDEN_REQUIRE_GAME_DAT=1`) when none is configured or none opens.
fn open_archive() -> Option<Archive> {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(paths) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is unset"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
        return None;
    };
    let paths = paths.to_string_lossy().into_owned();
    let mut archive = None;
    for path in paths.split(';').filter(|p| !p.is_empty()) {
        match LegacyArchive::open_path(std::path::Path::new(path)) {
            Ok(a) => {
                println!("bench archive {path}");
                archive = Some(a);
                break;
            }
            Err(error) => println!("bench archive {path} would not open: {error}"),
        }
    }
    if archive.is_none() {
        assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 and no archive opened");
        println!("SKIPPED -- NOT A PASS: no archive opened");
    }
    archive
}

/// xorshift32 (Marsaglia's 13/17/5).
fn xorshift(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

/// The ground cells (plane 0) taller and wider than a sliver whose centre
/// locates exactly back to the cell, as points.
fn ground_centres(map: &PathMap) -> Vec<MapPoint> {
    /// Cells thinner than this are slivers (`crate::retail`'s `THIN`).
    const THIN: f32 = 0.05;
    let Some(plane) = map.plane(0) else {
        return Vec::new();
    };
    plane
        .trapezoids
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let tall = t.y_top - t.y_bottom > THIN;
            let wide =
                t.x_top_right - t.x_top_left > THIN && t.x_bottom_right - t.x_bottom_left > THIN;
            if !(tall && wide) {
                return None;
            }
            let x = (t.x_top_left + t.x_top_right + t.x_bottom_left + t.x_bottom_right) / 4.0;
            let y = f32::midpoint(t.y_top, t.y_bottom);
            let own = map.trap_id(0, u32::try_from(i).ok()?)?;
            (find_trapezoid(map, x, y, 0) == Some(own)).then_some(MapPoint::new(x, y, 0))
        })
        .collect()
}

/// `n` seeded `(start, goal)` pairs of distinct exact-located ground-cell
/// centres. A map with fewer than two such cells yields none.
pub(super) fn pairs(map: &PathMap, n: usize, seed: u32) -> Vec<(MapPoint, MapPoint)> {
    let cells = ground_centres(map);
    if cells.len() < 2 {
        return Vec::new();
    }
    // xorshift has a fixed point at 0.
    let mut state = if seed == 0 { 1 } else { seed };
    let len = cells.len();
    (0..n)
        .map(|_| {
            let s = xorshift(&mut state) as usize % len;
            let mut g = xorshift(&mut state) as usize % len;
            if g == s {
                g = (g + 1) % len;
            }
            (cells[s], cells[g])
        })
        .collect()
}

/// Percentiles of one metric's samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stats {
    pub(super) p50: Duration,
    pub(super) p99: Duration,
    pub(super) max: Duration,
    pub(super) n: usize,
}

impl Stats {
    /// Nearest-rank percentiles; all zero for no samples.
    pub(super) fn of(samples: &mut [Duration]) -> Self {
        samples.sort_unstable();
        let rank = |q: usize| -> Duration {
            if samples.is_empty() {
                return Duration::ZERO;
            }
            let i = (samples.len() * q).div_ceil(100).max(1) - 1;
            samples[i.min(samples.len() - 1)]
        };
        Self {
            p50: rank(50),
            p99: rank(99),
            max: samples.last().copied().unwrap_or(Duration::ZERO),
            n: samples.len(),
        }
    }

    fn line(&self, file_id: u32, metric: &str) -> String {
        format!(
            "bench {file_id} {metric} n={} p50={:?} p99={:?} max={:?}",
            self.n, self.p50, self.p99, self.max
        )
    }
}

fn machine() -> String {
    let cores = std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get);
    format!("machine logical_cores={cores} (record the CPU model and that the machine was idle)")
}

// ---- synthetic -----------------------------------------------------------------

// ---- retail --------------------------------------------------------------------

/// The graph's counts for the reference: points, viable points, portals,
/// non-finite cells and neighbour density per map, then the build time.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn bench_points() {
    let maps = bench_maps();
    if maps.is_empty() {
        return;
    }
    println!("{}", machine());
    for (file_id, map) in &maps {
        let non_finite = (0..map.trapezoid_count())
            .filter_map(|id| map.trapezoid(TrapId(id)))
            .filter(|(_, t)| {
                ![
                    t.x_top_left,
                    t.x_top_right,
                    t.y_top,
                    t.x_bottom_left,
                    t.x_bottom_right,
                    t.y_bottom,
                ]
                .iter()
                .all(|v| v.is_finite())
            })
            .count();
        let set = PointSet::build(map).unwrap();
        println!(
            "bench {file_id} points trapezoids={} planes={} points={} viable={} portals={} \
             non_finite_cells={non_finite} heap_bytes={} pairs={}",
            map.trapezoid_count(),
            map.chunk().planes.len(),
            set.len(),
            set.viable_count(),
            set.portal_count(),
            set.heap_bytes(),
            pairs(map, PAIRS_PER_MAP, PAIR_SEED).len(),
        );
        assert_eq!(non_finite, 0, "the finite guard is not exercised by retail");
        let mut p50s = Vec::new();
        let mut worst = Duration::ZERO;
        for run in 0..RUNS {
            let mut samples: Vec<Duration> = (0..BUILDS_PER_RUN)
                .map(|_| {
                    let t = Instant::now();
                    let again = PointSet::build(map).unwrap();
                    let d = t.elapsed();
                    assert_eq!(again.len(), set.len(), "the build is deterministic");
                    d
                })
                .collect();
            let st = Stats::of(&mut samples);
            println!("{} run={run}", st.line(*file_id, "B1_points_build"));
            p50s.push(st.p50);
            worst = worst.max(st.p99);
        }
        p50s.sort_unstable();
        println!(
            "bench {file_id} B1_points_build median_p50={:?} largest_p99={worst:?}",
            p50s[p50s.len() / 2]
        );
    }
}

/// Visgraph builds per run.
const GRAPH_BUILDS_PER_RUN: usize = 11;

/// The worker counts the build is timed at; the
/// first is the 1-worker row.
const BENCH_THREADS: [usize; 4] = [1, 2, 4, 8];

/// The build time per worker count, the 1-worker time and the heap bytes, plus the work
/// counters and the edge count the reference check needs; asserts the 1-worker
/// graph equals the default one.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn bench_visgraph() {
    let maps = bench_maps();
    if maps.is_empty() {
        return;
    }
    println!("{}", machine());
    let never = std::sync::atomic::AtomicBool::new(false);
    let one = BuildLimits {
        threads: std::num::NonZeroUsize::MIN,
        ..BuildLimits::default()
    };
    for (file_id, map) in &maps {
        let g = MileGraph::build(map, BuildLimits::default(), &never).unwrap();
        let s = g.stats();
        println!(
            "bench {file_id} visgraph points={} viable={} edges={} own_edges={} sets={} pops={} \
             heap_bytes={} threads={}",
            g.points().len(),
            g.points().viable_count(),
            g.edge_count(),
            s.own_edges,
            g.set_count(),
            s.pops,
            g.heap_bytes(),
            BuildLimits::default().threads,
        );
        let single = MileGraph::build(map, one, &never).unwrap();
        assert_eq!(single.stats(), s, "the graph depends on the worker count");
        assert_eq!(single.edge_count(), g.edge_count());
        for threads in BENCH_THREADS {
            let metric = format!("B2_visgraph_build_{threads}t");
            let limits = BuildLimits {
                threads: std::num::NonZeroUsize::new(threads).unwrap(),
                ..BuildLimits::default()
            };
            let mut p50s = Vec::new();
            let mut worst = Duration::ZERO;
            for run in 0..RUNS {
                let mut samples: Vec<Duration> = (0..GRAPH_BUILDS_PER_RUN)
                    .map(|_| {
                        let t = Instant::now();
                        let again = MileGraph::build(map, limits, &never).unwrap();
                        let d = t.elapsed();
                        assert_eq!(again.edge_count(), g.edge_count());
                        d
                    })
                    .collect();
                let st = Stats::of(&mut samples);
                println!("{} run={run}", st.line(*file_id, &metric));
                p50s.push(st.p50);
                worst = worst.max(st.p99);
            }
            p50s.sort_unstable();
            println!(
                "bench {file_id} {metric} median_p50={:?} largest_p99={worst:?}",
                p50s[p50s.len() / 2]
            );
        }
    }
}

// ---- reference inputs -------------------------------------------------------------

/// One map's pairs, one per line: `start.x start.y start.plane goal.x
/// goal.y goal.plane`, floats as `f32` bit patterns in hex (what the C++
/// reference's `ReadPairs` parses).
fn pairs_text(pairs: &[(MapPoint, MapPoint)]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (s, g) in pairs {
        writeln!(
            out,
            "{:08x} {:08x} {} {:08x} {:08x} {}",
            s.x.to_bits(),
            s.y.to_bits(),
            s.plane,
            g.x.to_bits(),
            g.y.to_bits(),
            g.plane
        )
        .unwrap();
    }
    out
}

/// The dump the GWToolbox reference writes for the same map (`WriteDump`): `p` point
/// (`id x y viable portal0 portal1`), `q` portal (`id other point0 point1
/// trap layer`), `r` row (`id count` then `to:length:planes` in row order,
/// planes `.`-joined or `-`). Floats are bit patterns in hex.
fn dump_text(file_id: u32, g: &MileGraph) -> String {
    use std::fmt::Write as _;
    let ps = g.points();
    let n = u32::try_from(ps.len()).unwrap();
    let mut out = String::new();
    writeln!(out, "map {file_id}").unwrap();
    writeln!(
        out,
        "counts points={} viable={} portals={} edges={} teleports={}",
        ps.len(),
        ps.viable_count(),
        ps.portal_count(),
        g.edge_count(),
        g.teleports().len()
    )
    .unwrap();
    for p in 0..n {
        let [x, y] = ps.pos(p).unwrap();
        let [q0, q1] = ps.point_portals(p).unwrap();
        writeln!(
            out,
            "p {p} {:08x} {:08x} {} {q0} {q1}",
            x.to_bits(),
            y.to_bits(),
            u8::from(ps.is_viable(p))
        )
        .unwrap();
    }
    for q in 0..u32::try_from(ps.portal_count()).unwrap() {
        let [a, b] = ps.portal_points(q).unwrap();
        writeln!(
            out,
            "q {q} {} {a} {b} {} {}",
            ps.portal_other(q).unwrap(),
            ps.portal_trap(q).map_or(u32::MAX, |t| t.0),
            ps.portal_layer(q).unwrap()
        )
        .unwrap();
    }
    for p in 0..n {
        let row: Vec<_> = g.edges(p).collect();
        write!(out, "r {p} {}", row.len()).unwrap();
        for (to, len, set) in row {
            let planes = g.set(set);
            let planes = if planes.is_empty() {
                "-".to_owned()
            } else {
                planes
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(".")
            };
            write!(out, " {to}:{:08x}:{planes}", len.to_bits()).unwrap();
        }
        out.push('\n');
    }
    out
}

/// Writes, per bench map, `<id>.pairs.txt` (the GWToolbox reference's input) and
/// `<id>.eden.dump.txt` (what its `.dump.txt` is compared against)
/// into `EDEN_MILEPATH_REFERENCE`.
#[test]
#[ignore = "requires the real Gw.dat and EDEN_MILEPATH_REFERENCE (the reference's work directory)"]
fn export_reference_inputs() {
    let Some(dir) = std::env::var_os("EDEN_MILEPATH_REFERENCE") else {
        println!("SKIPPED -- NOT A PASS: EDEN_MILEPATH_REFERENCE unset");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let never = std::sync::atomic::AtomicBool::new(false);
    for (file_id, map) in &bench_maps() {
        let pairs = pairs(map, PAIRS_PER_MAP, PAIR_SEED);
        std::fs::write(dir.join(format!("{file_id}.pairs.txt")), pairs_text(&pairs)).unwrap();
        let g = MileGraph::build(map, BuildLimits::default(), &never).unwrap();
        std::fs::write(
            dir.join(format!("{file_id}.eden.dump.txt")),
            dump_text(*file_id, &g),
        )
        .unwrap();
        println!(
            "reference input {file_id}: pairs={} points={} edges={}",
            pairs.len(),
            g.points().len(),
            g.edge_count()
        );
    }
}

/// The teleporter maps the reference checks: the file id and the GWCA
/// `MapID` whose table GWToolbox loads for it (`constant_maps_info` lists
/// both maps under these files).
const TELEPORT_MAPS: [(u32, MapId); 2] = [(52_835, PROPHETS_PATH), (52_166, THE_SCAR)];

/// GWToolbox's `Pathing::Error` value for an outcome, as the reference writes it
/// (`OK`, `Unknown`, `FailedToFindStart/GoalPathingTrapezoid`,
/// `FailedToFinializePath`, `BuildPathLengthExceeded`).
fn error_code(o: &MileOutcome) -> u32 {
    match o {
        MileOutcome::Found(_) => 0,
        MileOutcome::Cancelled => 1,
        MileOutcome::OffMesh(End::Start) => 2,
        MileOutcome::OffMesh(End::Goal) => 3,
        MileOutcome::Unreachable => 4,
        MileOutcome::TooLong => 6,
    }
}

/// One `a` line per pair, in the reference's `.astar.txt` format: `a index error
/// cost found count` then `x:y:plane` per point (floats as bit patterns).
fn astar_text(outcomes: &[MileOutcome]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (i, o) in outcomes.iter().enumerate() {
        let (cost, points) = match o {
            MileOutcome::Found(r) => (r.cost, &r.points[..]),
            _ => (0.0, &[][..]),
        };
        write!(
            out,
            "a {i} {} {:08x} {} {}",
            error_code(o),
            cost.to_bits(),
            u8::from(matches!(o, MileOutcome::Found(_))),
            points.len()
        )
        .unwrap();
        for p in points {
            write!(
                out,
                " {:08x}:{:08x}:{}",
                p.x.to_bits(),
                p.y.to_bits(),
                p.plane
            )
            .unwrap();
        }
        out.push('\n');
    }
    out
}

/// Per teleporter map, the seeded pairs, Eden's dump and Eden's `find`
/// per pair (`<id>.eden.astar.txt`), into `EDEN_MILEPATH_REFERENCE`, for the
/// reference's `AStar::Search` on the same pairs.
#[test]
#[ignore = "requires the real Gw.dat and EDEN_MILEPATH_REFERENCE (the reference's work directory)"]
fn export_teleport_inputs() {
    let Some(dir) = std::env::var_os("EDEN_MILEPATH_REFERENCE") else {
        println!("SKIPPED -- NOT A PASS: EDEN_MILEPATH_REFERENCE unset");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let never = std::sync::atomic::AtomicBool::new(false);
    let ids: Vec<u32> = TELEPORT_MAPS.iter().map(|&(f, _)| f).collect();
    let mut s = Scratch::new();
    for ((file_id, map), &(_, map_id)) in maps_from_dat(&ids).iter().zip(&TELEPORT_MAPS) {
        let pairs = pairs(map, PAIRS_PER_MAP, PAIR_SEED);
        let tps = teleports_for(map_id);
        let g = MileGraph::build_with(map, tps, BuildLimits::default(), &never).unwrap();
        let outcomes: Vec<MileOutcome> = pairs
            .iter()
            .map(|&(a, b)| find(&g, map, &BlockedPlanes::default(), a, b, &mut s))
            .collect();
        std::fs::write(dir.join(format!("{file_id}.pairs.txt")), pairs_text(&pairs)).unwrap();
        std::fs::write(
            dir.join(format!("{file_id}.eden.dump.txt")),
            dump_text(*file_id, &g),
        )
        .unwrap();
        std::fs::write(
            dir.join(format!("{file_id}.eden.astar.txt")),
            astar_text(&outcomes),
        )
        .unwrap();
        println!(
            "teleport input {file_id} (map {}): teleports={} pairs={} points={} found={}",
            map_id.0,
            tps.len(),
            pairs.len(),
            g.points().len(),
            outcomes
                .iter()
                .filter(|o| matches!(o, MileOutcome::Found(_)))
                .count()
        );
    }
}

// ---- multi-map routes -------------------------------------------------------

/// The reference's map table (`<dir>/route/maps.txt`, never committed): `m map file` per
/// `MapID` (GWToolbox's `GetMapFileId`, 0 = none) and `f file maps..` per file (the
/// `MapID`s sharing it, in GWToolbox's order).
#[derive(Debug, Default)]
struct MapTable {
    files: std::collections::HashMap<MapId, u32>,
    sharing: std::collections::HashMap<u32, Vec<MapId>>,
}

impl MapTable {
    fn parse(text: &str) -> Self {
        let mut t = Self::default();
        for line in text.lines() {
            let mut it = line.split(' ');
            let tag = it.next();
            let mut nums = it.map(|v| v.parse::<u32>().unwrap());
            match tag {
                Some("m") => {
                    let (map, file) = (nums.next().unwrap(), nums.next().unwrap());
                    if file != 0 {
                        t.files.insert(MapId(map), file);
                    }
                }
                Some("f") => {
                    let file = nums.next().unwrap();
                    t.sharing.insert(file, nums.map(MapId).collect());
                }
                _ => {}
            }
        }
        t
    }
}

/// [`Meshes`] over the archive and the reference's map table, as GWToolbox's router
/// sees maps: one graph per file, with the teleporters of every `MapID`
/// sharing the file; no continent (the reference has no area table either).
struct DatMeshes {
    archive: Archive,
    table: MapTable,
    graphs: std::collections::HashMap<u32, Option<(PathMap, MileGraph)>>,
    scratch: Scratch,
}

impl Meshes for DatMeshes {
    fn file_id(&self, map: MapId) -> Option<u32> {
        self.table.files.get(&map).copied()
    }

    fn continent(&self, _map: MapId) -> Option<u32> {
        None
    }

    fn walk(&mut self, map: MapId, from: MapPoint, to: MapPoint) -> Walk {
        let Some(&file) = self.table.files.get(&map) else {
            return Walk::Unavailable;
        };
        let archive = &mut self.archive;
        let table = &self.table;
        let entry = self.graphs.entry(file).or_insert_with(|| {
            let bytes = archive.read_plain(file).ok()?;
            let map = crate::navmesh::path_map_from_container(&bytes).ok()?;
            let tps: Vec<_> = table
                .sharing
                .get(&file)
                .into_iter()
                .flatten()
                .flat_map(|&id| teleports_for(id).iter().copied())
                .collect();
            let never = std::sync::atomic::AtomicBool::new(false);
            let g = MileGraph::build_with(&map, &tps, BuildLimits::default(), &never).ok()?;
            Some((map, g))
        });
        let Some((path_map, g)) = entry.as_ref() else {
            return Walk::NoData;
        };
        if path_map.trapezoid_count() == 0 {
            return Walk::NoData;
        }
        match find(
            g,
            path_map,
            &BlockedPlanes::default(),
            from,
            to,
            &mut self.scratch,
        ) {
            MileOutcome::Found(r) => Walk::Route(r),
            _ => Walk::Unreachable,
        }
    }
}

/// One route pair line (`pair index src x y dst x y`, floats as bit patterns).
fn route_pair(line: &str) -> Option<(u32, RouteQuery)> {
    let v: Vec<&str> = line.split(' ').collect();
    if v.first() != Some(&"pair") || v.len() < 8 {
        return None;
    }
    let num = |i: usize| v[i].parse::<u32>().ok();
    let bits = |i: usize| u32::from_str_radix(v[i], 16).ok().map(f32::from_bits);
    Some((
        num(1)?,
        RouteQuery {
            src: MapId(num(2)?),
            start: MapPoint::new(bits(3)?, bits(4)?, 0),
            dst: MapId(num(5)?),
            goal: Some(MapPoint::new(bits(6)?, bits(7)?, 0)),
        },
    ))
}

/// One `r` line: `r index count maps..` (the reference's format; count 0 = no
/// route), then Eden's outcome and work: `ok` or the `NoRoute` kind,
/// attempts, refinements.
fn route_line(index: u32, r: &Result<MapRoute, NoRoute>, stats: RouteStats) -> String {
    let maps: Vec<String> = r
        .as_ref()
        .map_or_default(|m| m.maps.iter().map(|id| id.0.to_string()).collect());
    let kind = match r {
        Ok(_) => "ok".to_owned(),
        Err(e) => format!("{e:?}"),
    };
    let mut line = format!("r {index} {}", maps.len());
    for m in &maps {
        line.push(' ');
        line.push_str(m);
    }
    format!(
        "{line} # {kind} attempts={} refinements={}",
        stats.attempts, stats.refinements
    )
}

/// Eden's `find_route` on the reference's route pairs
/// (`<dir>/route/pairs.txt`) over the default connections, with the reference's
/// map table; writes `<dir>/route/eden.routes.txt`.
#[test]
#[ignore = "requires the real Gw.dat and EDEN_MILEPATH_REFERENCE with the reference's route/maps.txt"]
fn export_routes() {
    let Some(dir) = std::env::var_os("EDEN_MILEPATH_REFERENCE") else {
        println!("SKIPPED -- NOT A PASS: EDEN_MILEPATH_REFERENCE unset");
        return;
    };
    let dir = std::path::PathBuf::from(dir).join("route");
    let (Ok(maps), Ok(pairs)) = (
        std::fs::read_to_string(dir.join("maps.txt")),
        std::fs::read_to_string(dir.join("pairs.txt")),
    ) else {
        println!(
            "SKIPPED -- NOT A PASS: no route/maps.txt or route/pairs.txt (run the reference's route mode)"
        );
        return;
    };
    let Some(archive) = open_archive() else {
        return;
    };
    let mut meshes = DatMeshes {
        archive,
        table: MapTable::parse(&maps),
        graphs: std::collections::HashMap::new(),
        scratch: Scratch::new(),
    };
    let conns = Connections::default_set();
    let mut out = String::new();
    let mut found = 0;
    for (index, q) in pairs.lines().filter_map(route_pair) {
        let mut stats = RouteStats::default();
        let r = find_route(&conns, &mut meshes, &q, &mut stats);
        found += usize::from(r.is_ok());
        out.push_str(&route_line(index, &r, stats));
        out.push('\n');
    }
    std::fs::write(dir.join("eden.routes.txt"), out).unwrap();
    println!(
        "eden routes: found={found} maps_loaded={}",
        meshes.graphs.len()
    );
}

/// The query's bit-identity record: per map, `find` on every seeded pair as `a`
/// lines ([`astar_text`]) followed by one `s` line per pair with its
/// [`QueryStats`](super::QueryStats), into
/// `EDEN_MILEPATH_REFERENCE/find/<id>.find.txt`. Two builds of the query must
/// write identical files.
#[test]
#[ignore = "requires the real Gw.dat and EDEN_MILEPATH_REFERENCE"]
fn export_find_results() {
    use std::fmt::Write as _;
    let Some(dir) = std::env::var_os("EDEN_MILEPATH_REFERENCE") else {
        println!("SKIPPED -- NOT A PASS: EDEN_MILEPATH_REFERENCE unset");
        return;
    };
    let dir = std::path::PathBuf::from(dir).join("find");
    std::fs::create_dir_all(&dir).unwrap();
    let never = std::sync::atomic::AtomicBool::new(false);
    let mut ids: Vec<(u32, Option<MapId>)> = BENCH_MAPS.iter().map(|&f| (f, None)).collect();
    ids.extend(TELEPORT_MAPS.iter().map(|&(f, m)| (f, Some(m))));
    let files: Vec<u32> = ids.iter().map(|&(f, _)| f).collect();
    let mut s = Scratch::new();
    for ((file_id, map), &(_, map_id)) in maps_from_dat(&files).iter().zip(&ids) {
        let tps = map_id.map_or(&[][..], teleports_for);
        let g = MileGraph::build_with(map, tps, BuildLimits::default(), &never).unwrap();
        let mut outcomes = Vec::new();
        let mut stats = String::new();
        for (i, (a, b)) in pairs(map, PAIRS_PER_MAP, PAIR_SEED).into_iter().enumerate() {
            outcomes.push(find(&g, map, &BlockedPlanes::default(), a, b, &mut s));
            writeln!(stats, "s {i} {:?}", s.stats()).unwrap();
        }
        let text = astar_text(&outcomes) + &stats;
        std::fs::write(dir.join(format!("{file_id}.find.txt")), &text).unwrap();
        println!("find {file_id}: fnv1a64 {:016x}", fnv1a64(text.as_bytes()));
    }
}

// ---- the committed reference fixture --------------------------------------------------

/// GWToolbox's answers on the bench maps, from a hand-run GWToolbox build: counts, a
/// hash of its dump (the text [`dump_text`] writes), its `VisGraphWorker`
/// counters and its `AStar::Search` cost per seeded pair. No point lists.
const REFERENCE: &str = include_str!("bench/reference.txt");

/// One `map` line of [`REFERENCE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReferenceMap {
    file_id: u32,
    points: usize,
    viable: usize,
    portals: usize,
    edges: usize,
    dump_hash: u64,
    stats: super::BuildStats,
}

fn reference_maps() -> Vec<ReferenceMap> {
    REFERENCE
        .lines()
        .filter_map(|l| l.strip_prefix("map "))
        .map(|l| {
            let v: Vec<&str> = l.split(' ').collect();
            let n = |i: usize| v[i].parse::<usize>().unwrap();
            let w = |i: usize| v[i].parse::<u64>().unwrap();
            ReferenceMap {
                file_id: v[0].parse().unwrap(),
                points: n(1),
                viable: n(2),
                portals: n(3),
                edges: n(4),
                dump_hash: u64::from_str_radix(v[5], 16).unwrap(),
                stats: super::BuildStats {
                    sources: w(6),
                    pops: w(7),
                    own_edges: w(8),
                },
            }
        })
        .collect()
}

/// GWToolbox's cost per seeded pair of `file_id` (`None`: it found no path),
/// for the query's check against GWToolbox.
fn reference_costs(file_id: u32) -> Vec<Option<f32>> {
    let prefix = format!("cost {file_id} ");
    REFERENCE
        .lines()
        .find_map(|l| l.strip_prefix(&prefix))
        .map_or_default(|l| {
            l.split(' ')
                .map(|t| (t != "-").then(|| f32::from_bits(u32::from_str_radix(t, 16).unwrap())))
                .collect()
        })
}

/// One `tmap` line of [`REFERENCE`]: a teleporter map, GWToolbox's counts and
/// how many seeded pairs differ from Eden's (all from zero-length edges).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReferenceTeleportMap {
    file_id: u32,
    map: MapId,
    points: usize,
    viable: usize,
    portals: usize,
    edges: usize,
    linked_pairs: usize,
}

fn reference_teleport_maps() -> Vec<ReferenceTeleportMap> {
    REFERENCE
        .lines()
        .filter_map(|l| l.strip_prefix("tmap "))
        .map(|l| {
            let v: Vec<usize> = l.split(' ').map(|t| t.parse().unwrap()).collect();
            ReferenceTeleportMap {
                file_id: u32::try_from(v[0]).unwrap(),
                map: MapId(u32::try_from(v[1]).unwrap()),
                points: v[2],
                viable: v[3],
                portals: v[4],
                edges: v[5],
                linked_pairs: v[6],
            }
        })
        .collect()
}

/// The `route` lines of [`REFERENCE`]: per route pair, `FindMapRoute`'s map count
/// and the FNV-1a 64 of its sequence written `a,b,c`.
fn reference_routes() -> Vec<(u32, usize, u64)> {
    REFERENCE
        .lines()
        .filter_map(|l| l.strip_prefix("route "))
        .map(|l| {
            let v: Vec<&str> = l.split(' ').collect();
            (
                v[0].parse().unwrap(),
                v[1].parse().unwrap(),
                u64::from_str_radix(v[2], 16).unwrap(),
            )
        })
        .collect()
}

/// The hash a `route` line carries for a sequence.
fn route_hash(maps: &[MapId]) -> u64 {
    let text: Vec<String> = maps.iter().map(|m| m.0.to_string()).collect();
    fnv1a64(text.join(",").as_bytes())
}

/// Whether `route` takes a teleporter link: two consecutive points at one
/// teleporter's enter and exit (either order), within a unit.
fn takes_teleporter(route: &MileRoute, tps: &[Teleport]) -> bool {
    let near = |p: &MapPoint, q: &MapPoint| (p.x - q.x).abs() <= 1.0 && (p.y - q.y).abs() <= 1.0;
    route.points.windows(2).any(|w| {
        tps.iter().any(|t| {
            (near(&w[0], &t.enter) && near(&w[1], &t.exit))
                || (near(&w[0], &t.exit) && near(&w[1], &t.enter))
        })
    })
}

/// The teleporters against GWToolbox on Prophet's Path and The Scar: the counts that do
/// not depend on where a teleporter's exit point sits are equal; every pair
/// whose route takes no teleporter link is equal (cost within 1e-3
/// relative, both found or both not); and the pairs that take one number
/// the fixture's zero-length-edge count: GWToolbox puts the exit's point at the enter
/// and Eden at the exit, so no such route can match.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn eden_matches_the_reference_on_teleport_maps() {
    let want = reference_teleport_maps();
    let ids: Vec<u32> = want.iter().map(|m| m.file_id).collect();
    let maps = maps_from_dat(&ids);
    if maps.is_empty() {
        return;
    }
    let never = std::sync::atomic::AtomicBool::new(false);
    let mut scratch = Scratch::new();
    for (want_map, (file_id, map)) in want.iter().zip(&maps) {
        let tps = teleports_for(want_map.map);
        let graph = MileGraph::build_with(map, tps, BuildLimits::default(), &never).unwrap();
        let ps = graph.points();
        assert_eq!(
            (ps.len(), ps.viable_count(), ps.portal_count()),
            (want_map.points, want_map.viable, want_map.portals),
            "map {file_id}"
        );
        let costs = reference_costs(*file_id);
        let mut linked = 0;
        for ((from, to), want_cost) in pairs(map, PAIRS_PER_MAP, PAIR_SEED).into_iter().zip(costs) {
            let got = find(
                &graph,
                map,
                &BlockedPlanes::default(),
                from,
                to,
                &mut scratch,
            );
            let equal = match (&got, want_cost) {
                (MileOutcome::Found(r), Some(c)) => (r.cost - c).abs() <= 1e-3 * r.cost.max(c),
                (MileOutcome::Found(_), None) | (_, Some(_)) => false,
                (_, None) => true,
            };
            // A route over a link always differs from GWToolbox's, whose
            // exit point is not at the exit, even when the costs agree.
            let link = matches!(&got, MileOutcome::Found(r) if takes_teleporter(r, tps));
            assert!(
                equal || link,
                "map {file_id} {from:?} -> {to:?}: {got:?} vs GWToolbox {want_cost:?}, no teleporter"
            );
            linked += usize::from(link);
        }
        println!(
            "reference {file_id}: {linked} teleporter pairs (fixture {}), edges eden {} gwtoolbox {}",
            want_map.linked_pairs,
            graph.edge_count(),
            want_map.edges
        );
        assert_eq!(linked, want_map.linked_pairs, "map {file_id}");
    }
}

/// Against GWToolbox's `FindMapRoute` on the route pairs: the same `MapID`
/// sequence (or no route) for every pair. Needs the reference's map table
/// (`EDEN_MILEPATH_REFERENCE/route/maps.txt`, never committed).
#[test]
#[ignore = "requires the real Gw.dat and EDEN_MILEPATH_REFERENCE with the reference's route/maps.txt"]
fn eden_routes_match_the_reference() {
    let Some(dir) = std::env::var_os("EDEN_MILEPATH_REFERENCE") else {
        println!("SKIPPED -- NOT A PASS: EDEN_MILEPATH_REFERENCE unset");
        return;
    };
    let dir = std::path::PathBuf::from(dir).join("route");
    let (Ok(maps), Ok(pairs)) = (
        std::fs::read_to_string(dir.join("maps.txt")),
        std::fs::read_to_string(dir.join("pairs.txt")),
    ) else {
        println!("SKIPPED -- NOT A PASS: no route/maps.txt or route/pairs.txt");
        return;
    };
    let Some(archive) = open_archive() else {
        return;
    };
    let mut meshes = DatMeshes {
        archive,
        table: MapTable::parse(&maps),
        graphs: std::collections::HashMap::new(),
        scratch: Scratch::new(),
    };
    let conns = Connections::default_set();
    let want = reference_routes();
    let got: Vec<(u32, usize, u64)> = pairs
        .lines()
        .filter_map(route_pair)
        .map(|(i, q)| {
            let mut stats = RouteStats::default();
            let maps = find_route(&conns, &mut meshes, &q, &mut stats).map_or_default(|r| r.maps);
            (i, maps.len(), route_hash(&maps))
        })
        .collect();
    let routed = got.iter().filter(|g| g.1 > 0).count();
    println!("routes: {routed} routes, {} pairs", got.len());
    assert_eq!(got, want);
}

/// FNV-1a, 64 bits (the fixture's dump hash).
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The graph against the fixture: every count, the whole dump (points bit for
/// bit, viability, portals, rows in order with their lengths and blocked
/// sets, via its hash) and the DFS work counters equal GWToolbox's.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn eden_matches_the_reference() {
    let maps = bench_maps();
    if maps.is_empty() {
        return;
    }
    let never = std::sync::atomic::AtomicBool::new(false);
    for (want, (file_id, map)) in reference_maps().iter().zip(&maps) {
        assert_eq!(want.file_id, *file_id);
        let g = MileGraph::build(map, BuildLimits::default(), &never).unwrap();
        let ps = g.points();
        let got = ReferenceMap {
            file_id: *file_id,
            points: ps.len(),
            viable: ps.viable_count(),
            portals: ps.portal_count(),
            edges: g.edge_count(),
            dump_hash: fnv1a64(dump_text(*file_id, &g).as_bytes()),
            stats: g.stats(),
        };
        println!(
            "reference {file_id}: {}",
            if got == *want { "equal" } else { "DIFFERENT" }
        );
        assert_eq!(got, *want, "map {file_id} differs from GWToolbox");
    }
}
