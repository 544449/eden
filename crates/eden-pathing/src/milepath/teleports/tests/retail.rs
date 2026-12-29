//! The teleporters against retail maps (`#[ignore]`, `EDEN_GAME_DAT`): Prophet's Path and
//! The Scar. Every table end must locate exactly on its own plane (the table
//! and the file ids belong together), the graph gets two points per
//! teleporter, and on seeded pairs the goal tree agrees with `find` with
//! some routes taking a teleporter. GWToolbox reference costs would need a
//! GWToolbox build run on these maps; there are none here.
//!
//! ```text
//! cargo test -p eden-pathing --release --lib -- --ignored --nocapture milepath::teleports
//! ```

#![allow(
    clippy::many_single_char_names,
    reason = "graph g, map m, scratch s, ends a b, tree t as in query.rs"
)]

use eden_container::legacy::LegacyArchive;

use super::*;
use crate::find_trapezoid;
use crate::milepath::bench::{PAIR_SEED, pairs};

/// The two maps' navmesh files (GWToolbox `maps_constant_data.h` file hashes
/// 0xce63 and 0xcbc6).
const MAPS: [(MapId, u32); 2] = [(PROPHETS_PATH, 0xce63), (THE_SCAR, 0xcbc6)];

/// Seeded pairs per map.
const PAIRS: usize = 300;

fn load(file_id: u32) -> Option<PathMap> {
    let paths = std::env::var_os("EDEN_GAME_DAT")?;
    let paths = paths.to_string_lossy().into_owned();
    let mut archive = paths
        .split(';')
        .filter(|p| !p.is_empty())
        .find_map(|p| LegacyArchive::open_path(std::path::Path::new(p)).ok())?;
    let bytes = archive.read_plain(file_id).ok()?;
    crate::navmesh::path_map_from_container(&bytes).ok()
}

#[test]
#[ignore = "retail: reads EDEN_GAME_DAT"]
fn teleporter_maps_locate_and_agree() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let none = BlockedPlanes::default();
    let mut s = Scratch::new();
    for (map_id, file_id) in MAPS {
        let Some(m) = load(file_id) else {
            assert!(!required, "map {file_id} would not load");
            println!("SKIPPED -- NOT A PASS: map {file_id} would not load");
            continue;
        };
        let table = teleports_for(map_id);
        for t in table {
            for end in [t.enter, t.exit] {
                assert!(
                    find_trapezoid(&m, end.x, end.y, end.plane).is_some(),
                    "map {file_id}: {end:?} is not on its plane"
                );
            }
        }
        let plain = graph(&m, &[]);
        let g = graph(&m, table);
        assert_eq!(g.points().len(), plain.points().len() + 2 * table.len());
        let first = u32::try_from(plain.points().len()).unwrap();
        let is_tp = |p: &MapPoint| {
            table
                .iter()
                .any(|t| [t.enter, t.exit].iter().any(|e| e.x == p.x && e.y == p.y))
        };
        let (mut found, mut via, mut miss, mut cheaper) = (0, 0, 0, 0);
        for (i, &(a, b)) in pairs(&m, PAIRS, PAIR_SEED).iter().enumerate() {
            let want = find(&g, &m, &none, a, b, &mut s);
            let t = GoalTree::build(&g, &m, &none, b, &mut s).unwrap();
            let got = t.route_from(&g, &m, &none, a, b, &mut s).unwrap();
            if !crate::milepath::tree::tests::agree(&got, &want) {
                miss += 1;
                println!("tree {file_id} pair {i}: tree {got:?} find {want:?}");
            }
            if let MileOutcome::Found(r) = &want {
                found += 1;
                if r.points.windows(2).any(|w| is_tp(&w[0]) && is_tp(&w[1])) {
                    via += 1;
                }
                let walk = find(&plain, &m, &none, a, b, &mut s);
                if !matches!(&walk, MileOutcome::Found(w) if w.cost <= r.cost) {
                    cheaper += 1;
                }
            }
        }
        println!(
            "teleports {file_id} map_id={} points+{} pairs={PAIRS} found={found} via_teleporter={via} \
             cheaper_than_walking={cheaper} tree_miss={miss} first_teleport_point={first}",
            map_id.0,
            2 * table.len()
        );
        assert_eq!(miss, 0, "tree with teleporters, map {file_id}");
        assert!(via > 0, "map {file_id}: no route took a teleporter");
    }
}
