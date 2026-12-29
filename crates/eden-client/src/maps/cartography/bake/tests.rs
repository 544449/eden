#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    reason = "tests"
)]

use std::collections::BTreeSet;

use eden_assets::map::Trapezoid;
use eden_pathing::testing::{map, plane, rect};

use super::*;

fn trap(x0: f32, x1: f32, y0: f32, y1: f32) -> Trapezoid {
    Trapezoid {
        neighbours: [Trapezoid::NO_NEIGHBOUR; 4],
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: x0,
        x_top_right: x1,
        y_top: y1,
        x_bottom_left: x0,
        x_bottom_right: x1,
        y_bottom: y0,
    }
}

/// `TrapezoidOverlapsBox(.., include_edges = true)`: an interior overlap;
/// a touch on the box's min side counts (an edge point below its max), a
/// touch on its max side does not; apart, no. **Fails if** the edge rule
/// is dropped either way.
#[test]
fn a_trapezoid_overlaps_a_box_by_area_or_a_min_side_edge() {
    let t = trap(0.0, 10.0, 0.0, 10.0);
    assert!(overlaps_box(&t, [5.0, 5.0], [20.0, 20.0]), "interior");
    assert!(
        overlaps_box(&t, [10.0, 0.0], [20.0, 10.0]),
        "t's right side on the box's min x"
    );
    assert!(
        !overlaps_box(&t, [-10.0, 0.0], [0.0, 10.0]),
        "t's left side on the box's max x"
    );
    assert!(!overlaps_box(&t, [11.0, 0.0], [20.0, 10.0]), "apart");
}

/// A column of five cells with a gate on the edge between cells 1 and 2
/// (no centre within its radius: it seeds nothing) and an island cell: the
/// playable ground is the largest gated component (cells 2..4); the
/// glitched walk adds 0 and 1; the island is in neither. **Fails if** a gate
/// stops blocking, or the glitched walk keeps the gates.
#[test]
fn gates_split_the_playable_ground_from_the_glitched() {
    let side = 3072.0;
    let mut cells: Vec<_> = (0..5)
        .map(|k| {
            let y = side * k as f32;
            rect(1000.0, 2000.0, y, y + side)
        })
        .collect();
    cells.push(rect(9000.0, 9500.0, 0.0, 500.0));
    let path = map(vec![plane(&cells, &[])]);
    let gate = Gate {
        pos: [1500.0, 2.0 * side],
        radius_sq: 30.0 * 30.0,
    };
    let play = playable(&path, &[gate]);
    let ids = |set: &HashSet<TrapId>| {
        let mut v: Vec<u32> = set.iter().map(|t| t.0).collect();
        v.sort_unstable();
        v
    };
    assert_eq!(ids(&play.gated), [2, 3, 4]);
    assert_eq!(ids(&play.open), [0, 1, 2, 3, 4]);

    let ground = MapGround {
        path,
        gates: vec![gate],
        rect: Rect4f {
            x0: 0.0,
            y0: 0.0,
            x1: 5.0 * side,
            y1: 5.0 * side,
        },
    };
    let at = Placement {
        zone: Rect4u {
            x0: 320,
            y0: 640,
            x1: 480,
            y1: 800,
        },
        game: ground.rect,
    };
    let mut c = ContinentSquares::default();
    bake_map(&ground, &at, &mut c);
    assert!(c.standable.is_subset(&c.standable_glitched));
    assert!(c.standable_glitched.len() > c.standable.len());
    assert!(c.standable_glitched.is_subset(&c.standable_any));
    assert!(
        c.standable_any.len() > c.standable_glitched.len(),
        "the island"
    );
    // World map x = 320 + x / 96: cells in column 10, the island in 13.
    assert!(c.standable.iter().all(|s| s.0 == 10), "{:?}", c.standable);
    assert!(c.standable_any.contains(&(13, 24)), "{:?}", c.standable_any);
    assert_eq!(c.maps, 1);
}

/// `creditable` is the squares dilated by 1, clipped to the map's rect
/// plus one square: a square on the rect's edge credits one past it, not
/// two. **Fails if** the clip or the slack is dropped.
#[test]
fn credit_reaches_one_square_past_the_rect() {
    let at = Placement {
        zone: Rect4u {
            x0: 64,
            y0: 64,
            x1: 128,
            y1: 128,
        },
        game: Rect4f {
            x0: 0.0,
            y0: 0.0,
            x1: 6144.0,
            y1: 6144.0,
        },
    };
    assert!(at.creditable((1, 1)), "the slack square");
    assert!(!at.creditable((0, 2)));
    assert!(at.creditable((4, 4)), "⌈128/32⌉ + 1 = 5, exclusive");
    assert!(!at.creditable((5, 4)));
    // One trapezoid filling the rect's top-left square (2, 2).
    let path = map(vec![plane(&[rect(100.0, 3000.0, 3200.0, 6000.0)], &[])]);
    let ground = MapGround {
        path,
        gates: Vec::new(),
        rect: at.game,
    };
    let mut c = ContinentSquares::default();
    bake_map(&ground, &at, &mut c);
    assert_eq!(c.standable, BTreeSet::from([(2, 2)]));
    let expect: BTreeSet<Square> = (1..=3).flat_map(|y| (1..=3).map(move |x| (x, y))).collect();
    assert_eq!(c.creditable, expect);
}

/// A trapezoid with an infinite or huge corner returns at once: a
/// non-finite one has no squares, a huge one is walked only near the map's
/// rect. **Fails if** the square range is unclamped (about 2^31 squares a
/// row, or an overflow at `-inf`).
#[test]
fn an_infinite_or_huge_trapezoid_returns_at_once() {
    /// Far more squares than the rect and its margin hold.
    const MOST: usize = 10_000;
    let at = Placement {
        zone: Rect4u {
            x0: 64,
            y0: 64,
            x1: 128,
            y1: 128,
        },
        game: Rect4f {
            x0: 0.0,
            y0: 0.0,
            x1: 6144.0,
            y1: 6144.0,
        },
    };
    for (t, finite) in [
        (trap(0.0, f32::INFINITY, 0.0, 100.0), false),
        (trap(f32::NEG_INFINITY, 100.0, 0.0, 100.0), false),
        (trap(0.0, 100.0, f32::NAN, 100.0), false),
        (trap(0.0, 1.0e30, 0.0, 100.0), true),
        (trap(-1.0e30, 1.0e30, -1.0e30, 1.0e30), true),
    ] {
        let mut seen = 0_usize;
        trapezoid_squares(&t, &at, |_| {
            seen += 1;
            assert!(seen <= MOST, "{t:?}: past {MOST} squares");
        });
        assert_eq!(seen > 0, finite, "{t:?}: {seen} squares");
    }
}

/// A square set wider than the cache reads back, or spanning the `i32`
/// range, makes no mask (the first's cache would never load and the second
/// would overflow its width).
#[test]
fn a_mask_past_the_cache_side_is_dropped() {
    let wide: BTreeSet<Square> = [(0, 0), (MAX_MASK_SIDE, 0)].into();
    assert_eq!(Mask::from_squares(&wide), Mask::default());
    let ends: BTreeSet<Square> = [(i32::MIN, 0), (i32::MAX, 0)].into();
    assert_eq!(Mask::from_squares(&ends), Mask::default());
    let widest: BTreeSet<Square> = [(0, 0), (MAX_MASK_SIDE - 1, 0)].into();
    assert_eq!(Mask::from_squares(&widest).width, MAX_MASK_SIDE);
}

/// The mask round trip and the cache file: `get` matches the set; a wrong
/// key, magic or a truncation decodes to nothing.
#[test]
fn masks_and_the_cache_round_trip() {
    let set: BTreeSet<Square> = [(-1, 3), (5, 3), (2, 7), (0, 0)].into();
    let m = Mask::from_squares(&set);
    assert_eq!((m.x0, m.y0, m.width, m.height), (-1, 0, 7, 8));
    assert_eq!(m.squares(), set);
    assert!(m.get((5, 3)) && !m.get((4, 3)) && !m.get((99, 99)));
    let squares = ContinentSquares {
        standable: set.clone(),
        creditable: set,
        ..ContinentSquares::default()
    };
    let masks = vec![ContinentMasks::new(2, &squares)];
    let bytes = encode(7, &masks);
    assert_eq!(decode(&bytes, 7), Some(masks));
    assert_eq!(decode(&bytes, 8), None, "another Gw.dat");
    assert_eq!(decode(&bytes[..bytes.len() - 1], 7), None, "truncated");
    let mut bad = bytes.clone();
    bad[0] = b'X';
    assert_eq!(decode(&bad, 7), None);
    let mut huge = bytes;
    // Continent 2's first mask width → past MAX_MASK_SIDE.
    huge[28..32].copy_from_slice(&(MAX_MASK_SIDE + 1).to_le_bytes());
    assert_eq!(decode(&huge, 7), None);
}

/// `load_or_bake` bakes once, writes the cache, and reads it back without
/// baking under the same key; another key bakes again.
#[test]
fn the_bake_is_cached_per_key() {
    let dir = std::env::temp_dir().join(format!("eden-carto-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let one = || {
        let mut b = Bake::default();
        b.continents.entry(1).or_default().standable.insert((3, 4));
        b
    };
    let (first, took) = load_or_bake(&dir, 11, one);
    assert!(took.is_some());
    let (again, took) = load_or_bake(&dir, 11, || panic!("baked twice"));
    assert!(took.is_none());
    assert_eq!(first, again);
    let (_, took) = load_or_bake(&dir, 12, one);
    assert!(took.is_some(), "a new key bakes");
    let _ = std::fs::remove_dir_all(&dir);
}

/// One `CartographyData.h` mask (reference for this test only).
fn reference_masks(text: &str) -> BTreeMap<(u32, usize), BTreeSet<Square>> {
    let mut arrays: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let l = line.trim();
        let Some(rest) = l.strip_prefix("inline constexpr uint8_t ") else {
            continue;
        };
        let name = rest.split('[').next().unwrap().to_string();
        let mut bytes = Vec::new();
        for body in lines.by_ref() {
            let body = body.trim();
            if body.starts_with("};") {
                break;
            }
            bytes.extend(
                body.split(',')
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(|t| t.parse::<u8>().unwrap()),
            );
        }
        arrays.insert(name, bytes);
    }
    let mut out = BTreeMap::new();
    let start = text.find("kContinents[] = {").unwrap();
    for line in text[start..].lines().skip(1) {
        let l = line.trim();
        if !l.starts_with('{') {
            break;
        }
        let tok: Vec<&str> = l
            .split(|c: char| c == '{' || c == '}' || c == ',' || c.is_whitespace())
            .filter(|t| !t.is_empty())
            .collect();
        let id: u32 = tok[0].parse().unwrap();
        for (k, m) in tok[1..].chunks(6).enumerate() {
            let [x0, y0, w, h] = [0, 1, 2, 3].map(|i| m[i].parse::<i32>().unwrap());
            let mask = Mask {
                x0,
                y0,
                width: w,
                height: h,
                bits: arrays[m[4]].clone(),
            };
            out.insert((id, k), mask.squares());
        }
    }
    out
}

/// Retail: the whole bake from the archive + the game executable, timed; with
/// `EDEN_GWTB_CARTOGRAPHY` (a `CartographyData.h` path) each continent's
/// sets are compared with GWToolbox's table, as a reference in this test only.
#[test]
#[ignore = "requires the real Gw.dat (+ Gw.exe beside it); EDEN_GWTB_CARTOGRAPHY for the reference"]
fn retail_bake_against_the_gwtoolbox_table() {
    use eden_container::legacy::LegacyArchive;
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let tables = crate::maps::world_map::tables::MapTables::open(&exe).expect("map tables");
    let mut archive = LegacyArchive::open_path(&dat).expect("archive");
    let files: BTreeMap<u32, u32> = eden_pathing::milepath::service::default_map_files()
        .into_iter()
        .map(|(m, f)| (m.0, f))
        .collect();
    let started = std::time::Instant::now();
    let mut fetch = |id: u32| archive.read_plain(id).ok();
    let b = bake(&tables.zones, &files, &mut fetch);
    let took = started.elapsed();
    println!("bake: {took:?}, {:?}", b.stats);
    for (c, s) in &b.continents {
        println!(
            "  continent {c}: {} maps, standable {}, creditable {}, glitched {}/{}, any {}/{}",
            s.maps,
            s.standable.len(),
            s.creditable.len(),
            s.standable_glitched.len(),
            s.creditable_glitched.len(),
            s.standable_any.len(),
            s.creditable_any.len()
        );
    }
    assert!(b.stats.baked > 200, "{:?}", b.stats);
    // The cache: written once under the archive's key, then read back.
    let key = dat_key(&dat).expect("key");
    let dir = std::env::temp_dir().join(format!("eden-carto-retail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (masks, first) = load_or_bake(&dir, key, || b.clone());
    let started = std::time::Instant::now();
    let (again, second) = load_or_bake(&dir, key, || panic!("baked twice"));
    let read = started.elapsed();
    let size = std::fs::metadata(cache_path(&dir)).map_or(0, |m| m.len());
    println!("cache: {size} bytes, read back in {read:?} (first {first:?}, second {second:?})");
    assert!(first.is_some() && second.is_none());
    assert_eq!(masks, again);
    for m in &masks {
        let s = &b.continents[&m.continent];
        assert_eq!(m.creditable.squares(), s.creditable);
        assert_eq!(m.standable_glitched.squares(), s.standable_glitched);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let Some(path) = std::env::var_os("EDEN_GWTB_CARTOGRAPHY") else {
        println!("reference SKIPPED -- NOT A PASS: EDEN_GWTB_CARTOGRAPHY unset");
        return;
    };
    let reference = reference_masks(&std::fs::read_to_string(path).expect("reference"));
    let names = [
        "standable",
        "creditable",
        "standable_glitched",
        "creditable_glitched",
        "standable_any",
        "creditable_any",
    ];
    let mut worst = 1.0_f64;
    for (c, s) in &b.continents {
        let ours = [
            &s.standable,
            &s.creditable,
            &s.standable_glitched,
            &s.creditable_glitched,
            &s.standable_any,
            &s.creditable_any,
        ];
        for (k, set) in ours.iter().enumerate() {
            let Some(theirs) = reference.get(&(*c, k)) else {
                println!("  continent {c} {}: not in the table", names[k]);
                continue;
            };
            let both = set.intersection(theirs).count();
            let union = set.union(theirs).count().max(1);
            let jaccard = both as f64 / union as f64;
            println!(
                "  continent {c} {}: ours {} theirs {} both {} only-ours {} only-theirs {} jaccard {jaccard:.4}",
                names[k],
                set.len(),
                theirs.len(),
                both,
                set.len() - both,
                theirs.len() - both
            );
            let sample = |a: &BTreeSet<Square>, b: &BTreeSet<Square>| {
                a.difference(b).take(8).copied().collect::<Vec<_>>()
            };
            if both < set.len().max(theirs.len()) {
                println!(
                    "    only ours {:?} only theirs {:?}",
                    sample(set, theirs),
                    sample(theirs, set)
                );
            }
            // Creditable everywhere; standable where it is not the table's
            // column-0 ground of unplaced maps (continent 3, module docs).
            if k % 2 == 1 || *c != 3 {
                worst = worst.min(jaccard);
            }
        }
    }
    println!("worst jaccard {worst:.4}");
    assert!(worst > 0.97, "the bake departs from GWToolbox's table");
}

/// **The world-map rect as an outpost observes it**: rect A unless all
/// four sides are 0 (then rect B); a rect A on the map's left edge (`x0` 0,
/// the rest not) is kept. Fails when B is taken for `x0` 0 alone, or when an
/// all-zero A is used.
#[test]
fn the_world_map_rect_takes_b_only_for_an_empty_a() {
    let r = |x0, y0, x1, y1| Rect4u { x0, y0, x1, y1 };
    let b = r(10, 20, 30, 40);
    let zone = |a| ZoneMapData {
        rect_a: a,
        rect_b: b,
        ..ZoneMapData::default()
    };
    let edge = r(0, 5, 100, 50);
    assert_eq!(world_map_bounds(&zone(edge)), edge);
    assert_eq!(world_map_bounds(&zone(r(0, 0, 0, 0))), b);
    let inner = r(7, 8, 9, 10);
    assert_eq!(world_map_bounds(&zone(inner)), inner);
}
