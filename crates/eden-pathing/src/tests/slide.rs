//! Four slide behaviours: the barrier cycle's tie sides, the `1e-4`
//! barrier-length threshold, the side crossing's cell pick by `YB`, and the
//! 21-call next-barrier limit. Each value is derived from the algorithm, not
//! read back from the code; the constants are spelled as literals on purpose,
//! so a changed constant fails.

use eden_math::Vec2;

use super::*;

/// A slide-mode walk from `from` by `delta`, as `(x, y, plane, cell)`.
fn slide(m: &PathMap, from: (f32, f32), delta: (f32, f32)) -> Vec<(f32, f32, u32, Option<u32>)> {
    path_along(
        m,
        &NONE,
        pt(from.0, from.1, 0),
        Vec2 {
            x: delta.0,
            y: delta.1,
        },
        WalkMode::Slide,
        9,
    )
    .iter()
    .map(|w| {
        (
            w.point.x,
            w.point.y,
            w.point.plane,
            w.trapezoid.map(|t| t.0),
        )
    })
    .collect()
}

/// `got` has `want`'s points, within `1e-3`, and its planes and cells exact.
#[track_caller]
fn assert_walk(got: &[(f32, f32, u32, Option<u32>)], want: &[(f32, f32, u32, Option<u32>)]) {
    assert_eq!(got.len(), want.len(), "{got:?} vs {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g.0 - w.0).abs() < 1e-3 && (g.1 - w.1).abs() < 1e-3 && g.2 == w.2 && g.3 == w.3,
            "{got:?} vs {want:?}"
        );
    }
}

/// The barrier cycle's ties: a wall along `T0`'s edge ends exactly where a
/// neighbour begins, and which neighbour the walker steps into depends on the
/// side of the wall, `lo_side` / `hi_side` of the barrier cycle above / below.
///
/// `T0` spans `x 0..200`, `y 0..100`. Two cells share an edge with it, `A`
/// over `x 0..80` and `B` over `x 120..200`, so `T0`'s edge has a wall
/// between 80 and 120. A walker pressed into that wall slides to its end and
/// the cell it steps into carries on along that cell's side:
///
/// * BOTTOM edge, sliding left (side 0): at x = 80 = `hi1`, step into `A`;
/// * BOTTOM edge, sliding right (side 1): at x = 120 = `lo2`, step into `B`;
/// * TOP edge: the same two, mirrored in `y`.
///
/// Each walk travels 25 units to the wall, 15 along it to the tie, and the
/// last half unit (the distance carries `0.5` extra) on into the cell it
/// stepped into, along the original direction (the wall ended and the travel
/// points away from the cell's side).
///
/// Fails when the `(lo_side, hi_side)` pair of the BOTTOM branch is swapped
/// (both BOTTOM rows: the walker re-takes the wall it just finished and slides
/// 0.5 past its end), or the TOP pair (both TOP rows).
#[test]
fn the_barrier_cycle_ties_step_into_the_cell_on_the_travel_side() {
    let below = map(vec![plane(
        &[
            rect(0.0, 200.0, 0.0, 100.0),
            rect(0.0, 80.0, -100.0, 0.0),
            rect(120.0, 200.0, -100.0, 0.0),
        ],
        &[],
    )]);
    let a = Some(1);
    let b = Some(2);
    assert_walk(
        &slide(&below, (110.0, 20.0), (-24.0, -32.0)),
        &[
            (95.0, 0.0, 0, Some(0)),
            (80.0, 0.0, 0, a),
            (79.7, -0.4, 0, a),
        ],
    );
    assert_walk(
        &slide(&below, (90.0, 20.0), (24.0, -32.0)),
        &[
            (105.0, 0.0, 0, Some(0)),
            (120.0, 0.0, 0, b),
            (120.3, -0.4, 0, b),
        ],
    );
    let above = map(vec![plane(
        &[
            rect(0.0, 200.0, 0.0, 100.0),
            rect(0.0, 80.0, 100.0, 200.0),
            rect(120.0, 200.0, 100.0, 200.0),
        ],
        &[],
    )]);
    assert_walk(
        &slide(&above, (110.0, 80.0), (-24.0, 32.0)),
        &[
            (95.0, 100.0, 0, Some(0)),
            (80.0, 100.0, 0, a),
            (79.7, 100.4, 0, a),
        ],
    );
    assert_walk(
        &slide(&above, (90.0, 80.0), (24.0, 32.0)),
        &[
            (105.0, 100.0, 0, Some(0)),
            (120.0, 100.0, 0, b),
            (120.3, 100.4, 0, b),
        ],
    );
}

/// `T0` (`x -100..0`) with a cell `T1` under it that ends `w` short of `T0`'s
/// right wall, so sliding down the wall meets a bottom ledge `w` wide. The
/// walk heads down and right: 16.67 units to the wall, 36.67 down it to the
/// corner (0, 0), 47.17 spare.
///
/// A ledge whose squared length is not below `1e-4f` (`0x38D1B717`) takes the
/// leave-or-stop decision: travel is pressed into it, the walk stops at the
/// corner. A shorter one is stepped over: the corner is emitted, the walker
/// slides the `w` along the ledge, steps into `T1` and goes on down `T1`'s
/// right wall for what is left, `47.17 - w`.
fn ledge(w: f32) -> Vec<(f32, f32, u32, Option<u32>)> {
    let m = map(vec![plane(
        &[rect(-100.0, 0.0, 0.0, 100.0), rect(-100.0, -w, -100.0, 0.0)],
        &[],
    )]);
    slide(&m, (-10.0, 50.0), (60.0, -80.0))
}

/// The `1e-4f` barrier-length threshold. `0.01f` squared is exactly the
/// threshold's bits (`0x38D1B717`) and decides; the `f32` below it squares to
/// `0x38D1B714` and does not.
///
/// Fails with the constant one bit higher (`0x38D1B718`): the `0.01f` row's
/// ledge is stepped over. Raised or lowered by a factor of two, the rows at
/// 0.0025 / 0.02 fail. The constant one bit lower is caught by
/// [`a_sloped_sliver_side_at_the_threshold_is_stepped_over`]: no horizontal
/// ledge squares to `0x38D1B715..=0x38D1B716` (the squares of adjacent `f32`
/// widths jump from `0x38D1B714` to `0x38D1B717`), a sloped side does.
#[test]
fn a_barrier_shorter_than_the_threshold_takes_no_decision() {
    let wall = (0.0, 36.666_668, 0, Some(0));
    let corner = (0.0, 0.0, 0, Some(0));
    let spare = 100.5 - 10.0 / 0.6 - 36.666_668;
    for w in [f32::from_bits(0x3C23_D70A), 0.02] {
        assert_walk(&ledge(w), &[wall, corner]);
    }
    for w in [f32::from_bits(0x3C23_D709), 0.0025] {
        assert_walk(
            &ledge(w),
            &[
                wall,
                corner,
                (-w, 0.0, 0, Some(1)),
                (-w, w - spare, 0, Some(1)),
            ],
        );
    }
}

/// Plane 0's `T0` (`x 0..100`, `y 0..100`) with a portal on `right` into
/// plane 1, whose partner portal lists `cells` in order. The portal sits on
/// the side the walker reaches by sliding along `T0`'s top wall to the right
/// (RIGHT, side 0: form A) or along its bottom wall to the left (LEFT,
/// side 0: form B).
fn portal_cross(right: bool, cells: &[Cell], run: Vec<u32>) -> Option<u32> {
    let spec = |right, to, cells, run| PortalSpec {
        cells,
        right,
        run,
        neighbour_plane: to,
        shared_id: 1,
        flags: 0,
    };
    let all: Vec<u32> = (0..u32::try_from(cells.len()).unwrap()).collect();
    let m = map(vec![
        plane(
            &[rect(0.0, 100.0, 0.0, 100.0)],
            &[spec(right, 1, vec![0], vec![0])],
        ),
        plane(cells, &[spec(!right, 0, all, run)]),
    ]);
    // Up and to the right to the top wall, then along it to the corner; down
    // and to the left to the bottom wall, then along it.
    let got = if right {
        slide(&m, (80.0, 80.0), (24.0, 32.0))
    } else {
        slide(&m, (20.0, 20.0), (-24.0, -32.0))
    };
    // The wall hit, then the crossing: emitted on plane 1 in the picked cell.
    assert!(got.len() >= 2, "{got:?}");
    assert_eq!(got[1].2, 1, "{got:?}");
    got[1].3
}

/// The side crossing's cell pick. The slide stands on the side's end point at
/// height `py`, and the partner portal lists the cells of the other plane:
///
/// * form A (RIGHT with side 0): the first cell with `YB <= py`;
/// * form B (LEFT with side 0): the first with `YB < py`, else the last with
///   `YB <= py`.
///
/// Plane 1's cells are `TrapId` 1, 2: `level` has `YB == py`, `low` `YB < py`.
///
/// Fails with form A for form B (`nb.side == Against` for `Along` in the LEFT
/// arm, or the RIGHT arm's `Along`) — the form-B rows pick `level`; the `<` in
/// form B made `<=` — the `[level, low]` row picks `level`; the "last level"
/// fallback made "first" — the two-level row picks the first.
#[test]
fn a_side_crossing_picks_its_cell_by_yb() {
    let id = |n: u32| Some(1 + n);
    // Form A at the top wall's right end (py = 100).
    let level = rect(100.0, 200.0, 100.0, 200.0);
    let low = rect(300.0, 400.0, 0.0, 100.0);
    assert_eq!(portal_cross(true, &[level, low], vec![0, 1]), id(0));
    assert_eq!(portal_cross(true, &[level, low], vec![1, 0]), id(1));
    let level2 = rect(300.0, 400.0, 100.0, 200.0);
    assert_eq!(portal_cross(true, &[level, level2], vec![0, 1]), id(0));
    assert_eq!(portal_cross(true, &[level, level2], vec![1, 0]), id(1));
    // Form B at the bottom wall's left end (py = 0).
    let level = rect(-500.0, -300.0, 0.0, 100.0);
    let low = rect(-100.0, 0.0, -100.0, 0.0);
    assert_eq!(portal_cross(false, &[level, low], vec![0, 1]), id(1));
    assert_eq!(portal_cross(false, &[level, low], vec![1, 0]), id(1));
    // Two level cells and nothing lower: the last of them.
    let level2 = rect(-100.0, 0.0, 0.0, 100.0);
    assert_eq!(portal_cross(false, &[level, level2], vec![0, 1]), id(1));
    assert_eq!(portal_cross(false, &[level, level2], vec![1, 0]), id(0));
}

/// A chain of `hops` planes, each holding one cell whose right side meets the
/// next plane's at the walker's corner, (100, 100). The walker slides right
/// along plane 0's top wall to that corner; each right-hand portal then costs
/// one barrier step and the last plane's wall one more.
fn portal_chain(hops: usize) -> PathMap {
    let spec = |right: bool, to: usize, id: usize| PortalSpec {
        cells: vec![0],
        right,
        run: vec![0],
        neighbour_plane: u16::try_from(to).unwrap(),
        shared_id: u16::try_from(id).unwrap(),
        flags: 0,
    };
    let planes = (0..=hops)
        .map(|j| {
            let mut portals = Vec::new();
            if j > 0 {
                portals.push(spec(false, j - 1, j));
            }
            if j < hops {
                portals.push(spec(true, j + 1, j + 1));
            }
            let cell = if j == 0 {
                rect(0.0, 100.0, 0.0, 100.0)
            } else {
                rect(0.0, 100.0, 100.0, 200.0)
            };
            plane(&[cell], &portals)
        })
        .collect();
    map(planes)
}

/// The next barrier makes at most 21 barrier steps and
/// otherwise fails the walk (no points). A chain of 20 portals needs 21
/// (20 crossings and the wall), a chain of 21 needs 22.
///
/// The 21-call walk ends pressed into the last plane's wall: the wall hit on
/// plane 0, then the corner on the last plane.
///
/// Fails with `NEXT_BARRIER_CALLS = 20` (the 20-portal walk answers nothing) or
/// `= 22` (the 21-portal walk answers its two points).
#[test]
fn next_barrier_gives_up_after_21_handler_calls() {
    let walk = |hops| slide(&portal_chain(hops), (80.0, 80.0), (24.0, 32.0));
    assert_walk(
        &walk(20),
        &[(95.0, 100.0, 0, Some(0)), (100.0, 100.0, 20, Some(20))],
    );
    assert_eq!(walk(21), vec![], "22 calls are one past the limit");
}

/// The −1-bit witness: a sliver cell whose right side is
/// `d = (-w, -h)`, `w = 0x3C23D709` (`≈ 0.01`, squares to `0x38D1B714`) and
/// `h = 2^-18`, so `d.x² + d.y²` rounds to exactly `0x38D1B716` — one bit
/// under the threshold, which only a sloped side can reach.
///
/// `T0` (`x -100..0`) has the sliver `S` right under its whole width. The walk
/// slides down `T0`'s right wall to the corner (0, 0) and steps into `S`, whose
/// right side starts there: that side is shorter than the threshold, so it
/// takes no decision. The corner is emitted, the walker slides the side's
/// `(-w, -h)` and meets `S`'s bottom wall, where travel is pressed in and the
/// walk stops: `[wall hit, (0, 0) in S, (-w, -h) in S]`. With the decision taken
/// (the threshold one bit lower), the walk stops at the side: the third point
/// is missing.
///
/// Fails with `MIN_BARRIER_LEN_SQ = 0x38D1B716`: the third point is missing.
/// `0x38D1B718` leaves this row alone (the side stays under) and is caught by
/// the ledge test instead.
#[test]
fn a_sloped_sliver_side_at_the_threshold_is_stepped_over() {
    let w = f32::from_bits(0x3C23_D709);
    let h = f32::from_bits(0x3680_0000); // 2^-18
    assert_eq!((w * w + h * h).to_bits(), 0x38D1_B716, "the witness");
    let m = map(vec![plane(
        &[
            rect(-100.0, 0.0, 0.0, 100.0),
            (-100.0, -w, -h, -100.0, 0.0, 0.0),
        ],
        &[],
    )]);
    assert_walk(
        &slide(&m, (-10.0, 50.0), (60.0, -80.0)),
        &[
            (0.0, 36.666_668, 0, Some(0)),
            (0.0, 0.0, 0, Some(1)),
            (-w, -h, 0, Some(1)),
        ],
    );
}
