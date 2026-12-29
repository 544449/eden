//! The keyboard walk against a packet log: each `CtoS 61` sent in it is
//! replayed through Eden's prediction (`World::order_move_dir`) from the
//! position it carries, and the predicted drawn position at the next `CtoS
//! 61`/`71`'s time is compared with the position that one carries.
//!
//! The test reads a packet log (tab-separated, `src=wire` `CtoS` rows) named by
//! `EDEN_MOVE_LOG` at run time and is `#[ignore]`d; it prints the numbers.
//!
//! ```text
//! EDEN_MOVE_LOG=<…\packets.log>
//! cargo test -p eden-client --lib -- --ignored --nocapture walk::log_replay
//! ```
//!
//! The navmesh is the log's map read from `EDEN_GAME_DAT` when it opens
//! (`EDEN_MOVE_MAP`, a map file id); else the straight line.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    clippy::integer_division,
    reason = "test statistics"
)]

use eden_pathing::navmesh::Navmesh;
use eden_pathing::{MapPoint, StraightLine};

use crate::map_content::path::load_path_map;
use crate::world::control::{
    MOVE_BACK, MOVE_BACK_LEFT, MOVE_BACK_RIGHT, MOVE_FORWARD, MOVE_FORWARD_LEFT,
    MOVE_FORWARD_RIGHT, MOVE_LEFT, MOVE_RIGHT,
};
use crate::world::{AgentId, MovePaths, Replica, Spawn, World, WorldEvent};

use super::{MOUSE_WALK_LEFT, WALK_REACH, WalkKeys, WalkSend, Walker};

/// The packet log (`EDEN_MOVE_LOG`), the map (`EDEN_MOVE_MAP`) and the tick
/// window on it (`EDEN_MOVE_WINDOW=<first>..<last>`).
const LOG_ENV: &str = "EDEN_MOVE_LOG";
const MAP_ENV: &str = "EDEN_MOVE_MAP";
const WINDOW_ENV: &str = "EDEN_MOVE_WINDOW";
/// Turns a skip into a failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// The `CtoS` opcodes replayed.
const OP_MOVE_DIR: &str = "0x003D";
const OP_STOP: &str = "0x0047";

/// The player's run speed (`AGENT_UPDATE_SPEED_BASE`), units per second.
const RUN_SPEED: f32 = 288.0;

/// Pairs further apart than this are not one walk (a pause, a load).
const MAX_GAP_MS: u32 = 3_000;

/// Two directions within this squared distance are "no turn between"
/// (the client's own move threshold).
const SAME_DIRECTION_SQ: f32 = 0.000_3;

const PLAYER: AgentId = AgentId(1);
/// The log's tick resolution, ms (`GetTickCount64`, ~16 ms).
const TICK_MS: u32 = 16;

/// One logged send.
#[derive(Clone, Copy, Debug)]
struct Row {
    tick: u32,
    point: MapPoint,
    /// `61` only.
    delta: Option<[f32; 2]>,
    move_type: u32,
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok())
        .collect()
}

/// The `CtoS 61`/`71` rows of a packet log, in order.
fn rows(text: &str) -> Vec<Row> {
    let mut out = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 9 || cols[2] != "PKT" || cols[3] != "CtoS" {
            continue;
        }
        let (op, flags, hex) = (cols[4], cols[7], cols[8]);
        if (op != OP_MOVE_DIR && op != OP_STOP) || !flags.contains("src=wire") {
            continue;
        }
        let (Ok(tick), Some(b)) = (cols[1].parse::<u64>(), unhex(hex)) else {
            continue;
        };
        let f = |at| f32::from_bits(le32(&b, at));
        let (Some(_), true) = (b.get(13), b.len() >= 14) else {
            continue;
        };
        let point = MapPoint::new(f(2), f(6), le32(&b, 10));
        let (delta, move_type) = if op == OP_MOVE_DIR && b.len() >= 26 {
            (Some([f(14), f(18)]), le32(&b, 22))
        } else {
            (None, 0)
        };
        out.push(Row {
            tick: tick as u32,
            point,
            delta,
            move_type,
        });
    }
    out
}

/// The key signs a move type stands for (`move_dir_type`'s inverse).
const fn keys_of(move_type: u32) -> (i32, i32) {
    match move_type {
        MOVE_FORWARD_LEFT => (1, -1),
        MOVE_FORWARD_RIGHT => (1, 1),
        MOVE_BACK => (-1, 0),
        MOVE_BACK_LEFT => (-1, -1),
        MOVE_BACK_RIGHT => (-1, 1),
        MOVE_LEFT => (0, -1),
        MOVE_RIGHT => (0, 1),
        _ => (1, 0),
    }
}

/// A view world with the player standing at `at`, facing `dir`.
fn world_at(at: MapPoint, dir: [f32; 2]) -> World {
    let mut w = World::new(Replica::View);
    w.apply(WorldEvent::Connect { instance_ms: 1000 }).unwrap();
    w.apply(WorldEvent::Create(Spawn {
        direction: dir,
        max_speed: RUN_SPEED,
        ..Spawn::standing(PLAYER, 0x3000_0001, at)
    }))
    .unwrap();
    w.set_local_player(PLAYER);
    w
}

/// Replays `a` for `ms`; the drawn copy's point then.
fn predict(a: &Row, delta: [f32; 2], ms: u32, paths: &dyn MovePaths) -> MapPoint {
    let dir = crate::world::agent::normalised(delta[0], delta[1]);
    let mut w = world_at(a.point, dir);
    let (forward, strafe) = keys_of(a.move_type);
    w.order_move_dir(dir, WALK_REACH, forward, strafe, false, paths)
        .unwrap();
    let mut left = ms;
    while left > 0 {
        let step = left.min(TICK_MS);
        w.apply(WorldEvent::Advance { delta_ms: step }).unwrap();
        w.advance_view(step).unwrap();
        left -= step;
    }
    w.drawn_point(PLAYER).unwrap()
}

/// Units in the last place of `v`.
fn ulps(error: f32, at: f32) -> f32 {
    let ulp = f32::from_bits(at.abs().to_bits() + 1) - at.abs();
    error / ulp
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return f32::NAN;
    }
    sorted[((sorted.len() - 1) as f32 * p).round() as usize]
}

/// Floor on the hold replay's population.
const MIN_HOLD_SENDS: usize = 20;
const HOLD_ENV: &str = "EDEN_HOLD_LOG";

/// The click-hold stream: the first `CtoS 61` 0.75-0.77 s after the press, then
/// one every 93-125 ms (frame-quantised), `|dir|` 765-768 (the table normalise
/// of a 768 reach). Spelled as literals so that a changed `WALK_REACH` or
/// repeat gate fails.
const HOLD_FIRST_MS: std::ops::RangeInclusive<u32> = 750..=770;
const HOLD_PERIOD_MS: std::ops::RangeInclusive<u32> = 93..=125;
const HOLD_DIR_LEN: std::ops::RangeInclusive<f32> = 765.0..=768.0;

/// A hold's sends are one run: forward `61`s (`MOVE_FORWARD`) of a reach's
/// `|dir|`, each within 200 ms of the one before. Separate holds are separate
/// runs, so the gap between two holds is not a period.
fn hold_runs(rows: &[Row]) -> Vec<Vec<(u32, f32)>> {
    let mut runs: Vec<Vec<(u32, f32)>> = Vec::new();
    for r in rows {
        let Some(d) = r.delta else { continue };
        let len = d[0].hypot(d[1]);
        if r.move_type != MOVE_FORWARD || !HOLD_DIR_LEN.contains(&len) {
            continue;
        }
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|l| r.tick.wrapping_sub(l.0) <= 200) => {
                run.push((r.tick, len));
            }
            _ => runs.push(vec![(r.tick, len)]),
        }
    }
    runs
}

/// What is off in one hold's sends, given their times and `|dir|`s: the cadence between sends and the
/// reach. Empty = nothing off.
fn hold_stream_problems(times: &[u32], lens: &[f32]) -> Vec<String> {
    let mut out = Vec::new();
    let gaps: Vec<u32> = times.windows(2).map(|w| w[1].wrapping_sub(w[0])).collect();
    let in_range = gaps.iter().filter(|g| HOLD_PERIOD_MS.contains(g)).count();
    // Frame quantisation puts an occasional gap outside the range (a hitch, a
    // hold's end): 90 % inside, not all.
    if in_range * 10 < gaps.len() * 9 {
        out.push(format!(
            "period: {in_range} of {} gaps in 93-125 ms",
            gaps.len()
        ));
    }
    let long = lens.iter().filter(|l| !HOLD_DIR_LEN.contains(l)).count();
    if long > 0 {
        out.push(format!(
            "reach: {long} of {} sends outside 765-768",
            lens.len()
        ));
    }
    out
}

/// Eden's own click-hold stream against those numbers, no log needed: 60 fps,
/// the left button held over ground for 3 s.
#[test]
fn eden_hold_stream_keeps_the_cadence_and_reach() {
    let mut w = super::tests::world();
    let mut walker = Walker::default();
    let mut t = 0;
    walker.on_mouse_down(t);
    walker.set_pointer_ground(Some([300.0, 400.0]));
    let keys = WalkKeys {
        mouse: MOUSE_WALK_LEFT,
        ..WalkKeys::default()
    };
    let sends = super::tests::run(&mut w, &mut walker, keys, 180, &mut t);
    let (times, lens): (Vec<u32>, Vec<f32>) = sends
        .iter()
        .filter_map(|&(at, s)| match s {
            WalkSend::MoveDir(o) => Some((at, o.delta[0].hypot(o.delta[1]))),
            _ => None,
        })
        .unzip();
    assert!(times.len() >= 20, "{times:?}");
    assert!(
        HOLD_FIRST_MS.contains(&times[0]),
        "first send at {}",
        times[0]
    );
    assert_eq!(hold_stream_problems(&times, &lens), Vec::<String>::new());
}

/// The checker itself: a cadence or reach off those numbers is reported.
#[test]
fn the_hold_stream_check_refuses_a_wrong_cadence_or_reach() {
    let times: Vec<u32> = (0..30).map(|i| 760 + 105 * i).collect();
    let good = vec![768.0; 30];
    assert_eq!(
        hold_stream_problems(&times, &good),
        <[std::string::String; 0]>::default()
    );
    assert_eq!(hold_stream_problems(&times, &[700.0; 30]).len(), 1);
    let slow: Vec<u32> = (0..30).map(|i| 760 + 210 * i).collect();
    assert_eq!(hold_stream_problems(&slow, &good).len(), 1);
}

#[test]
#[allow(clippy::too_many_lines, reason = "a replay report")]
#[ignore = "requires a packet log (EDEN_MOVE_LOG); nothing from it is committed"]
fn the_keyboard_walk_replays_against_a_log() {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|v| v == "1");
    let Some(path) = std::env::var_os(LOG_ENV) else {
        assert!(!required, "{REQUIRE_ENV}=1 and {LOG_ENV} is unset");
        println!("SKIPPED -- NOT A PASS: {LOG_ENV} unset");
        return;
    };
    let text = std::fs::read_to_string(&path).expect("the log reads");
    let window = std::env::var(WINDOW_ENV).ok().and_then(|w| {
        let (a, b) = w.split_once("..")?;
        Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))
    });
    let rows: Vec<Row> = rows(&text)
        .into_iter()
        .filter(|r| window.is_none_or(|(a, b)| (a..=b).contains(&r.tick)))
        .collect();
    let nav = std::env::var(MAP_ENV)
        .ok()
        .and_then(|id| id.parse::<u32>().ok())
        .zip(std::env::var_os("EDEN_GAME_DAT"))
        .and_then(|(id, dat)| {
            let chain = eden_store::bootstrap_legacy_archive(std::path::Path::new(&dat)).ok()?;
            load_path_map(chain.source().as_ref(), id).ok()
        })
        .map(Navmesh::new);
    println!(
        "rows {} (61: {}, 71: {}); navmesh {}",
        rows.len(),
        rows.iter().filter(|r| r.delta.is_some()).count(),
        rows.iter().filter(|r| r.delta.is_none()).count(),
        nav.is_some()
    );
    let (mut straight, mut turned) = (Vec::new(), Vec::new());
    let mut worst = (0.0_f32, 0.0_f32, None);
    for pair in rows.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let Some(delta) = a.delta else { continue };
        let gap = b.tick.wrapping_sub(a.tick);
        if gap == 0 || gap > MAX_GAP_MS || a.point.plane != b.point.plane {
            continue;
        }
        let at = match nav.as_ref() {
            Some(n) => predict(&a, delta, gap, &n.query()),
            None => predict(&a, delta, gap, &StraightLine),
        };
        let error = (at.x - b.point.x).hypot(at.y - b.point.y);
        let same = b.delta.is_none_or(|d| {
            let (u, v) = (
                crate::world::agent::normalised(delta[0], delta[1]),
                crate::world::agent::normalised(d[0], d[1]),
            );
            (u[0] - v[0]).powi(2) + (u[1] - v[1]).powi(2) < SAME_DIRECTION_SQ
        });
        if same {
            straight.push(error);
            if error > worst.0 {
                worst = (
                    error,
                    ulps(error, b.point.x.abs().max(b.point.y.abs())),
                    Some((a, b, at)),
                );
            }
        } else {
            turned.push(error);
        }
    }
    straight.sort_by(f32::total_cmp);
    turned.sort_by(f32::total_cmp);
    for (name, set) in [("no turn between", &straight), ("turned between", &turned)] {
        println!(
            "{name}: {} pairs; error units median {:.2} p90 {:.2} max {:.2}",
            set.len(),
            percentile(set, 0.5),
            percentile(set, 0.9),
            set.last().copied().unwrap_or(f32::NAN)
        );
    }
    println!(
        "worst no-turn pair: {:.2} units = {:.0} ulps; {:?}",
        worst.0, worst.1, worst.2
    );
    assert!(!straight.is_empty(), "no comparable pair in the log");
    // The log's clock moves in ~16 ms steps: at 288 u/s a pair's two timestamps
    // alone account for ±2 × 4.6 units.
    let tick_slack = RUN_SPEED * 2.0 * TICK_MS as f32 / 1_000.0;
    assert!(
        percentile(&straight, 0.5) <= tick_slack,
        "median error past the tick resolution"
    );
}

/// The click-hold stream of a packet log with holds (a held left button on the
/// ground), named by `EDEN_HOLD_LOG`: every hold's forward `61`s are 93-125
/// ms apart (90 % of the gaps inside a hold) and 765-768 long. A keyboard log
/// has no holds and fails the floor, which is why this is not part of the
/// keyboard replay.
#[test]
#[ignore = "requires a hold packet log (EDEN_HOLD_LOG); nothing from it is committed"]
fn the_click_hold_stream_replays_against_a_log() {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|v| v == "1");
    let Some(path) = std::env::var_os(HOLD_ENV) else {
        assert!(!required, "{REQUIRE_ENV}=1 and {HOLD_ENV} is unset");
        println!("SKIPPED -- NOT A PASS: {HOLD_ENV} unset");
        return;
    };
    let text = std::fs::read_to_string(&path).expect("the log reads");
    let runs: Vec<Vec<(u32, f32)>> = hold_runs(&rows(&text))
        .into_iter()
        .filter(|run| run.len() >= 2)
        .collect();
    let sends: usize = runs.iter().map(Vec::len).sum();
    println!("holds {}, sends {sends}", runs.len());
    assert!(
        sends >= MIN_HOLD_SENDS,
        "{sends} hold sends, floor {MIN_HOLD_SENDS}"
    );
    for run in &runs {
        let (times, lens): (Vec<u32>, Vec<f32>) = run.iter().copied().unzip();
        let problems = hold_stream_problems(&times, &lens);
        assert!(
            problems.is_empty(),
            "hold at tick {}: {problems:?}",
            times[0]
        );
    }
}
