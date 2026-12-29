#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "tests"
)]

use std::collections::{BTreeMap, BTreeSet, HashSet};

use eden_pathing::testing::{map, plane, rect};

use super::*;
use crate::maps::cartography::bake::ContinentSquares;
use crate::maps::world_map::{Rect4f, Rect4u};

/// A 64 × 64 fog grid with `explored` set (via `140`'s unconditional 3 × 3).
fn grid(explored: &[Square]) -> Cartography {
    let mut g = Cartography::default();
    g.init_start([64, 64], 0).unwrap();
    for &(x, y) in explored {
        // Radius 0: just the square.
        let cell = [u32::try_from(x).unwrap(), u32::try_from(y).unwrap()];
        g.update(cell, 0, [0, 0, 64 * 32, 64 * 32]);
    }
    g
}

/// GWToolbox's point text round-trips; a token without the flag was placed
/// on fog; malformed tokens are skipped; declined squares likewise.
#[test]
fn custom_points_keep_gwtoolboxs_format() {
    let points = vec![
        CustomPoint {
            wm: [16.0, 48.0],
            was_fog: true,
        },
        CustomPoint {
            wm: [-80.5, 3.25],
            was_fog: false,
        },
    ];
    let text = serialize_points(&points);
    assert_eq!(text, "16.0:48.0:1,-80.5:3.2:0");
    let back = parse_points(&text);
    assert_eq!(back[0], points[0]);
    assert!(!back[1].was_fog);
    assert_eq!(
        parse_points("1:2"),
        [CustomPoint {
            wm: [1.0, 2.0],
            was_fog: true
        }]
    );
    assert_eq!(
        parse_points("x:2,3:4:0,,"),
        [CustomPoint {
            wm: [3.0, 4.0],
            was_fog: false
        }]
    );
    let declined: BTreeSet<Square> = [(3, -4), (10, 2)].into();
    assert_eq!(parse_declined(&serialize_declined(&declined)), declined);
}

/// A point snaps to its square's centre and replaces one on the same
/// square; a fog point goes once its square is explored; removal takes the
/// nearest point in range.
#[test]
fn custom_points_snap_replace_and_retire() {
    let mut g = grid(&[]);
    let mut points = Vec::new();
    let p = add_point(&mut points, &g, [100.0, 70.0]);
    assert_eq!(p.wm, [112.0, 80.0]);
    assert!(p.was_fog);
    add_point(&mut points, &g, [127.0, 64.0]);
    assert_eq!(points.len(), 1, "same square");
    add_point(&mut points, &g, [500.0, 500.0]);
    assert_eq!(prune_points(&mut points, &g), 0);
    g.update([3, 2], 0, [0, 0, 2048, 2048]);
    assert_eq!(prune_points(&mut points, &g), 1);
    assert_eq!(points.len(), 1);
    assert!(!remove_point_near(&mut points, [0.0, 0.0], 10.0));
    assert!(remove_point_near(&mut points, [500.0, 500.0], 20.0));
    assert_eq!(points, []);
}

fn masks(credit: &[Square], glitch: &[Square], raw: &[Square], any: &[Square]) -> ContinentMasks {
    let set = |s: &[Square]| s.iter().copied().collect::<BTreeSet<_>>();
    let squares = ContinentSquares {
        standable: set(raw),
        creditable: set(credit),
        standable_glitched: set(raw),
        creditable_glitched: set(glitch),
        standable_any: set(any),
        creditable_any: set(any),
        maps: 1,
    };
    ContinentMasks::new(0, &squares)
}

/// The fog: unexplored ∩ creditable; the glitch setting widens it; an
/// uncoverable square carries its reason; explored and off-grid squares are
/// not fog. **Fails if** the explored test or the glitch pair is ignored.
#[test]
fn the_fog_is_unexplored_and_creditable() {
    let m = masks(
        &[(5, 5), (6, 5)],
        &[(5, 5), (6, 5), (7, 5)],
        &[(6, 5)],
        &[(6, 5), (20, 20)],
    );
    let g = grid(&[(6, 5)]);
    let normal = ContinentView {
        masks: &m,
        glitch: false,
    };
    let f = fog(&g, &normal, [0, 0, 30, 30], REVEAL_RADIUS);
    assert!(f.coverable.contains(&(5, 5)));
    assert!(!f.coverable.contains(&(6, 5)), "explored");
    assert!(!f.coverable.contains(&(7, 5)));
    assert!(f.uncoverable.contains(&((7, 5), FogSkip::GlitchOnly)));
    assert!(f.uncoverable.contains(&((21, 21), FogSkip::Unreachable)));
    assert!(
        !f.uncoverable.iter().any(|(s, _)| *s == (40, 40)),
        "no ground near"
    );
    let glitched = ContinentView {
        masks: &m,
        glitch: true,
    };
    assert!(
        fog(&g, &glitched, [0, 0, 30, 30], 1)
            .coverable
            .contains(&(7, 5))
    );
    assert_eq!(
        fog(&g, &normal, [60, 60, 70, 70], 1).coverable,
        [],
        "off the grid"
    );
}

/// One map: a 3-square-wide strip at world-map row 10, squares 10..13,
/// all reachable but the last.
fn strip_map() -> (eden_pathing::PathMap, HashSet<TrapId>, Placement) {
    // Game x = (wm.x − 320) · 96, y = (wm.y top 1600 ...) through the rect.
    let at = Placement {
        zone: Rect4u {
            x0: 320,
            y0: 320,
            x1: 448,
            y1: 448,
        },
        game: Rect4f {
            x0: 0.0,
            y0: 0.0,
            x1: 12288.0,
            y1: 12288.0,
        },
    };
    // World-map row 10 (wm.y 320..352) is game y 9216..12288.
    let cells = [
        rect(100.0, 2972.0, 9300.0, 12200.0),
        rect(2972.0, 6044.0, 9300.0, 12200.0),
        rect(9300.0, 12200.0, 9300.0, 12200.0),
    ];
    let path = map(vec![plane(&cells, &[])]);
    let reachable: HashSet<TrapId> = [TrapId(0), TrapId(1)].into();
    (path, reachable, at)
}

/// Stand cells: touched squares have navmesh; reachable ones a footing
/// inside the square; the unreachable trapezoid's square is navmesh only.
#[test]
fn stand_cells_come_from_the_reachable_navmesh() {
    let (path, reachable, at) = strip_map();
    let cells = stand_cells(&path, &reachable, &at, map_squares(&at));
    let c10 = cells[&(10, 10)];
    assert!(c10.reachable && c10.navmesh);
    assert_eq!(square_at(at.to_world_map(c10.pos)), (10, 10));
    assert!(cells[&(11, 10)].reachable);
    let c13 = cells[&(13, 10)];
    assert!(c13.navmesh && !c13.reachable);
    assert!(!cells.contains_key(&(10, 11)), "no ground below");
}

/// The suggestion: reveals / (distance + 2); a declined square is passed
/// over; the current target is kept unless a candidate is clearly nearer;
/// a custom point that resolves comes first. **Fails if** the order or
/// the hysteresis is dropped.
#[test]
fn the_suggestion_order() {
    let (path, reachable, at) = strip_map();
    let cells = stand_cells(&path, &reachable, &at, map_squares(&at));
    let g = grid(&[]);
    let strict = BTreeSet::new();
    let scope = MapScope {
        rect: map_squares(&at),
        cells: &cells,
        strict: &strict,
    };
    assert_eq!(score(&g, &scope, (10, 10), 1), 9);
    assert_eq!(score(&g, &scope, (13, 10), 1), 0, "unreachable");
    let none = BTreeSet::new();
    let base = Choice {
        grid: &g,
        scope,
        at: &at,
        player: [332.0, 336.0],
        radius: 1,
        points: &[],
        declined: &none,
        skipped: &none,
    };
    let Some(Target::Stand { cell, reveals, .. }) = choose(&base, None) else {
        panic!("a stand target");
    };
    assert_eq!(
        (cell, reveals),
        ((10, 10), 9),
        "the nearest of equal scores"
    );
    let declined: BTreeSet<Square> = [(10, 10)].into();
    let Some(Target::Stand { cell, .. }) = choose(
        &Choice {
            declined: &declined,
            ..base
        },
        None,
    ) else {
        panic!();
    };
    assert_eq!(cell, (11, 10));
    // Kept: (11, 10) stays the target from a player a little nearer
    // (10, 10)'s footing (14.5 vs 16.5 squares·32: 0.77 ≥ 0.7).
    let current = choose(
        &Choice {
            declined: &declined,
            ..base
        },
        None,
    );
    let near_10 = Choice {
        player: [351.0, 336.0],
        ..base
    };
    let Some(Target::Stand { cell, .. }) = choose(&near_10, None) else {
        panic!();
    };
    assert_eq!(cell, (10, 10), "fresh, the nearer square wins");
    assert_eq!(choose(&near_10, current), current, "hysteresis");
    // A custom point on fog near (11, 10) takes over.
    let points = [CustomPoint {
        wm: square_centre((12, 11)),
        was_fog: true,
    }];
    let Some(Target::Custom {
        goal: Goal::Stand { cell, .. },
        ..
    }) = choose(
        &Choice {
            points: &points,
            ..base
        },
        current,
    )
    else {
        panic!("the custom point");
    };
    assert_eq!(cell, (11, 10));
    // A point off the map: travel toward it.
    let far = [CustomPoint {
        wm: [5000.0, 5000.0],
        was_fog: true,
    }];
    let goal = resolve_goal(&g, &scope, &at, far[0].wm, base.player, 1);
    assert_eq!(goal, Goal::Elsewhere);
    let _ = BTreeMap::<Square, StandCell>::new();
}

/// The Cartographer takes the same settings as
/// GWTB: **each Options row reaches the Cartographer**. At their defaults
/// the prefs give GWToolbox's defaults (`Settings::default`: off, fog on,
/// whole continent on, uncoverable on, the rest off), and turning one pref
/// changes exactly its own setting. Fails on a pref wired to the wrong field or
/// a default that differs from GWToolbox's.
#[test]
fn each_cartographer_pref_reaches_its_setting() {
    use crate::options::{EdenPref as P, OptionsPrefs, PrefId};
    let prefs = OptionsPrefs::new();
    let base = super::Settings::from_prefs(|p| prefs.get(PrefId::Eden(p)));
    assert_eq!(base, super::Settings::default(), "GWToolbox's defaults");
    let fields = |s: super::Settings| {
        [
            s.enabled,
            s.show_fog,
            s.whole_continent,
            s.show_uncoverable,
            s.gate_glitch,
            s.show_unexpected,
            s.birds_eye,
        ]
    };
    let order = [
        P::CartoEnabled,
        P::CartoShowFog,
        P::CartoWholeContinent,
        P::CartoShowUncoverable,
        P::CartoGateGlitch,
        P::CartoShowUnexpected,
        P::CartoBirdsEye,
    ];
    for (i, flipped) in order.into_iter().enumerate() {
        let get = |p: P| {
            let v = prefs.get(PrefId::Eden(p));
            if p == flipped { u32::from(v == 0) } else { v }
        };
        let s = fields(super::Settings::from_prefs(get));
        let b = fields(base);
        for (k, (now, was)) in s.iter().zip(b).enumerate() {
            assert_eq!(*now != was, k == i, "{flipped:?} moved field {k}");
        }
    }
}
