//! The collision leaves against hand-worked values.

use super::{
    AGENT_DEF_SPACING, CollisionAssert, ReachAgent, cell_rect, path_around_candidate, reach_sq,
    team_radius_min, time_to_contact,
};

/// Defs: a living agent and a gadget.
const LIVING: u32 = 1;
const GADGET: u32 = 2;
/// A team token.
const TEAM: u32 = 5;
/// Radii: `play`, `nonc`, a gadget.
const PLAY: f32 = 12.0;
const NONC: f32 = 42.0;
const GADGET_RADIUS: f32 = 72.0;

fn agent(id: u32, def: u32, radius: f32) -> ReachAgent {
    ReachAgent {
        id,
        def,
        move_target: 0,
        radius,
        team: 0,
        team_radius: 0.0,
    }
}

fn teammate(id: u32, team_radius: f32) -> ReachAgent {
    ReachAgent {
        team: TEAM,
        team_radius,
        ..agent(id, LIVING, PLAY)
    }
}

/// Different defs touch at the radii (no spacing); one def keeps 56 between
/// them, each agent's own radius read (12 + 42 + 56 = 110, not 2 · 12 + 56); a
/// shared team token touches at twice the smaller team radius; party members
/// (team radius 0) pass through.
///
/// Fails when spacing is applied to every pair (the gadget reaches 140).
#[test]
fn reach_follows_def_radii_and_team() {
    let me = agent(1, LIVING, PLAY);
    let gadget = agent(2, GADGET, GADGET_RADIUS);
    assert_eq!(reach_sq(&me, &gadget, AGENT_DEF_SPACING), 84.0 * 84.0);
    assert_eq!(
        reach_sq(&me, &agent(3, LIVING, PLAY), AGENT_DEF_SPACING),
        80.0 * 80.0
    );
    assert_eq!(
        reach_sq(&me, &agent(3, LIVING, NONC), AGENT_DEF_SPACING),
        110.0 * 110.0
    );
    assert_eq!(
        reach_sq(&teammate(1, PLAY), &teammate(2, PLAY), AGENT_DEF_SPACING),
        24.0 * 24.0
    );
    assert_eq!(
        reach_sq(&teammate(1, 0.0), &teammate(2, PLAY), AGENT_DEF_SPACING),
        0.0
    );
}

/// The team rule needs a non-zero token on both, and neither walking to the
/// other: token 0, a different token, `this → other` and `other → this`
/// each fall back to the spacing.
///
/// Fails when any of the four tests is dropped (its case touches at 24).
#[test]
fn the_team_rule_has_four_exits() {
    let spaced = 80.0 * 80.0;
    let a = teammate(1, PLAY);
    let b = teammate(2, PLAY);
    let untokened = ReachAgent { team: 0, ..a };
    assert_eq!(reach_sq(&untokened, &untokened, AGENT_DEF_SPACING), spaced);
    let other_team = ReachAgent {
        team: TEAM + 1,
        ..b
    };
    assert_eq!(reach_sq(&a, &other_team, AGENT_DEF_SPACING), spaced);
    let walks_to_b = ReachAgent {
        move_target: b.id,
        ..a
    };
    assert_eq!(reach_sq(&walks_to_b, &b, AGENT_DEF_SPACING), spaced);
    let walks_to_a = ReachAgent {
        move_target: a.id,
        ..b
    };
    assert_eq!(reach_sq(&a, &walks_to_a, AGENT_DEF_SPACING), spaced);
}

/// The second argument when it is `<=` the first or either is NaN; so a NaN
/// team radius counts only as `other` (the two callers pass the agents in
/// opposite orders).
///
/// Fails with `f32::min` (NaN-ignoring): both orders give 12.
#[test]
fn team_radius_min_takes_the_second_on_nan() {
    assert_eq!(team_radius_min(5.0, 3.0), 3.0);
    assert_eq!(team_radius_min(3.0, 5.0), 3.0);
    assert!(team_radius_min(PLAY, f32::NAN).is_nan());
    assert_eq!(team_radius_min(f32::NAN, PLAY), PLAY);
    let nan = teammate(1, f32::NAN);
    let twelve = teammate(2, PLAY);
    assert_eq!(reach_sq(&nan, &twelve, AGENT_DEF_SPACING), 24.0 * 24.0);
    assert!(reach_sq(&twelve, &nan, AGENT_DEF_SPACING).is_nan());
}

/// 100 apart closing at 10/s with reach 20 meet in 8 s; moving apart (the root
/// behind) and a tangent never meet.
///
/// Fails with `disc < 0` (the tangent meets at 10), with the negative root kept
/// (−12) or with `+ sqrt` (12).
#[test]
fn time_to_contact_head_on_tangent_and_behind() {
    let reach2 = 20.0 * 20.0;
    assert_eq!(time_to_contact(10_000.0, 100.0, -1000.0, reach2), Ok(8.0));
    assert_eq!(
        time_to_contact(10_400.0, 100.0, -1000.0, reach2),
        Ok(f32::INFINITY),
        "tangent: passes at exactly the reach"
    );
    assert_eq!(
        time_to_contact(10_000.0, 100.0, 1000.0, reach2),
        Ok(f32::INFINITY),
        "behind"
    );
}

/// No relative motion (`a == 0`, exact) never meets — tested before the
/// root, which would divide by zero; a NaN `a` goes on to a NaN time, which
/// the client returns.
///
/// Fails without the `a == 0` test (`0/0`, NaN).
#[test]
fn time_to_contact_without_relative_motion() {
    assert_eq!(
        time_to_contact(10_000.0, 0.0, -5.0, 400.0),
        Ok(f32::INFINITY)
    );
    assert!(
        time_to_contact(10_000.0, f32::NAN, -1000.0, 400.0)
            .expect("goes on")
            .is_nan()
    );
    assert!(
        time_to_contact(10_000.0, 100.0, f32::NAN, 400.0)
            .expect("goes on")
            .is_nan()
    );
}

/// The client's non-negative-distance check: already inside the reach, or a NaN
/// distance.
///
/// Fails with `c < 0` alone (the NaN distance answers).
#[test]
fn time_to_contact_asserts_on_overlap_and_nan() {
    assert_eq!(
        time_to_contact(100.0, 100.0, -1000.0, 400.0),
        Err(CollisionAssert::NegativeC { c: -300.0 })
    );
    assert!(matches!(
        time_to_contact(f32::NAN, 100.0, -1000.0, 400.0),
        Err(CollisionAssert::NegativeC { .. })
    ));
}

/// The mover at the origin bound east at 100/s; reach 20.
const FROM: [f32; 2] = [0.0, 0.0];
const EAST_TARGET: [f32; 2] = [1000.0, 0.0];
const EAST_VELOCITY: [f32; 2] = [100.0, 0.0];
const REACH2: f32 = 400.0;
/// The table (inverse) square roots carry up to ~0.5 % here (no Newton
/// step); compared relative to the step.
const NEAR: f32 = 0.01;

fn sidestep(blocker: [f32; 2]) -> Result<Option<[f32; 2]>, CollisionAssert> {
    path_around_candidate(FROM, EAST_TARGET, blocker, REACH2, EAST_VELOCITY)
}

fn assert_near(got: [f32; 2], want: [f32; 2]) {
    let tolerance = NEAR * want[0].abs().max(want[1].abs());
    assert!(
        (got[0] - want[0]).abs() <= tolerance && (got[1] - want[1]).abs() <= tolerance,
        "{got:?} vs {want:?}"
    );
}

/// A blocker 10 left of the path (north) is passed on the right by `sqrt(400) +
/// 10 − 10 = 20`; mirrored, on the left; on the line itself (`perp == 0`) the
/// `>= 0` side, by 30.
///
/// Fails with the side test `<=` (the on-line case steps south) or `perp` not
/// `abs`'d (the north case steps 40).
#[test]
fn the_sidestep_turns_away_from_the_blocker() {
    assert_near(
        sidestep([100.0, 10.0]).expect("ok").expect("a step"),
        [0.0, -20.0],
    );
    assert_near(
        sidestep([100.0, -10.0]).expect("ok").expect("a step"),
        [0.0, 20.0],
    );
    assert_near(
        sidestep([100.0, 0.0]).expect("ok").expect("a step"),
        [0.0, 30.0],
    );
}

/// The sentinel: the target itself within the blocker's reach (strict;
/// exactly at the reach goes on).
///
/// Fails with `>=` (the boundary case is refused).
#[test]
fn a_target_inside_the_reach_is_no_sidestep() {
    assert_eq!(sidestep([995.0, 0.0]), Ok(None));
    assert!(
        sidestep([980.0, 0.0]).expect("ok").is_some(),
        "|t − b|² == reach²"
    );
}

/// No sign check on the step length: a blocker 100 to the left (north) is
/// beyond the reach but on the side the assert does not test, so
/// `k = 30 − 100 = −70` and the "sidestep" goes 70 north, toward it.
#[test]
fn a_far_left_blocker_gives_a_negative_step() {
    assert_near(
        sidestep([100.0, 100.0]).expect("ok").expect("a step"),
        [0.0, 70.0],
    );
}

/// The asserts: an invalid target, the target at `from`, and the blocker beyond
/// `sqrt(reach²) + 1` on the right or NaN.
///
/// Fails when any check is dropped.
#[test]
fn the_sidestep_asserts() {
    let invalid = [f32::INFINITY, f32::INFINITY];
    assert_eq!(
        path_around_candidate(FROM, invalid, [100.0, 0.0], REACH2, EAST_VELOCITY),
        Err(CollisionAssert::InvalidTarget)
    );
    assert_eq!(
        path_around_candidate(FROM, FROM, [100.0, 0.0], REACH2, EAST_VELOCITY),
        Err(CollisionAssert::TargetIsFrom)
    );
    assert!(matches!(
        sidestep([100.0, -100.0]),
        Err(CollisionAssert::BeyondReach { dist_from_line }) if dist_from_line > 21.0
    ));
    assert!(matches!(
        sidestep([f32::NAN, 0.0]),
        Err(CollisionAssert::BeyondReach { .. })
    ));
}

/// `ceil(lo/2048) − 1` and `floor(hi/2048) + 1`. A disk inside cell 0 gets `[0,
/// 1)` on each axis; across zero `[-1, 0)`; a side on a boundary gets the cell
/// beyond.
///
/// Fails with floor and ceil the other way round (the first disk gets `[-1,
/// 2)`).
#[test]
fn cell_rect_covers_the_disks_cells() {
    assert_eq!(cell_rect([100.0, 100.0], 20.0), [0, 0, 1, 1]);
    assert_eq!(cell_rect([-100.0, 3000.0], 20.0), [-1, 1, 0, 2]);
    assert_eq!(cell_rect([3072.0, 3072.0], 1024.0), [0, 0, 3, 3]);
}

/// The `int8` fields wrap; NaN and out-of-range sides are
/// `i32::MIN` (low byte 0), so `-1` / `1`.
///
/// Fails with a saturating conversion (the far side gives `-2`) or a clamped
/// byte (127).
#[test]
fn cell_rect_wraps_and_takes_the_indefinite() {
    /// 200 cells east: past `i8`.
    const FAR: f32 = 200.0 * 2048.0;
    assert_eq!(cell_rect([FAR, 0.0], 0.0), [-57, -1, -55, 1]);
    assert_eq!(cell_rect([f32::NAN, 0.0], 20.0), [-1, -1, 1, 1]);
    assert_eq!(cell_rect([1e30, 0.0], 20.0), [-1, -1, 1, 1]);
}
