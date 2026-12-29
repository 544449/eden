//! The `FlagHero` hotkey's orders.

use super::*;
use crate::maps::compass::flags::FlagContext;
use crate::maps::transform::GamePos;

const EXPLORABLE: u32 = crate::instance::EXPLORABLE;

fn ctx<'a>(heroes: &'a [u32], points: &'a [GamePos], party: GamePos) -> FlagContext<'a> {
    FlagContext {
        map: EXPLORABLE,
        heroes,
        party,
        hero_points: points,
    }
}

/// A placed hero flag is removed; an unplaced one is placed `distance`
/// ahead at `degree` off the facing; past the heroes nothing; outside an
/// explorable area nothing. Fails when the placed test is dropped (a second
/// flag instead of the removal).
#[test]
fn a_hero_flag_toggles_as_hotkey_flag_hero() {
    let heroes = [0x50, 0x51];
    let points = [GamePos { x: 10.0, y: 20.0 }, NO_POINT];
    let c = ctx(&heroes, &points, NO_POINT);
    let player = ([0.0, 0.0], 0.0, None);
    assert_eq!(
        orders(&c, 1, player, 0.0, 100.0),
        vec![FlagOrder::Hero {
            agent: 0x50,
            pos: NO_POINT
        }]
    );
    let placed = orders(&c, 2, player, 90.0, 100.0);
    let [FlagOrder::Hero { agent: 0x51, pos }] = placed.as_slice() else {
        panic!("{placed:?}");
    };
    // `cos(0 − π/2)`, `sin(0 − π/2)`: 100 to the −y side.
    assert!(
        pos.x.abs() < 1e-3 && (pos.y + 100.0).abs() < 1e-3,
        "{pos:?}"
    );
    assert!(
        orders(&c, 3, player, 0.0, 100.0).is_empty(),
        "no third hero"
    );
    let mut outpost = c;
    outpost.map = 0;
    assert!(
        orders(&outpost, 2, player, 0.0, 100.0).is_empty(),
        "expected none"
    );
}

/// The party flag: placed only with both coordinates non-zero (GWToolbox's
/// test), then removed; else placed toward the target.
#[test]
fn the_party_flag_follows_the_all_flag_test() {
    let c = ctx(&[0x50], &[NO_POINT], GamePos { x: 5.0, y: 6.0 });
    assert_eq!(
        orders(&c, 0, ([0.0, 0.0], 0.0, None), 0.0, 10.0),
        vec![FlagOrder::Party { pos: NO_POINT }]
    );
    let zero_x = ctx(&[0x50], &[NO_POINT], GamePos { x: 0.0, y: 6.0 });
    let toward = orders(&zero_x, 0, ([0.0, 0.0], 0.0, Some([0.0, 50.0])), 0.0, 10.0);
    let [FlagOrder::Party { pos }] = toward.as_slice() else {
        panic!("{toward:?}");
    };
    // `dx == 0`: `atan(dy)` = atan(50), not π/2 (as written).
    let r = 50.0f32.atan();
    assert!((pos.x - 10.0 * r.cos()).abs() < 1e-3 && (pos.y - 10.0 * r.sin()).abs() < 1e-3);
}
