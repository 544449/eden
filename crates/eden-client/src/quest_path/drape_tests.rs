//! The drape and line on synthetic ground: every expected value is worked from the rules in
//! the module docs.
#![allow(
    clippy::many_single_char_names,
    clippy::arithmetic_side_effects,
    reason = "fixture vectors and indices"
)]
#![allow(
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    reason = "test fixtures with exact expected values"
)]

use eden_pathing::MapPoint;

use super::{
    DASH_ON, DASH_PERIOD, Drape, LERP_STEPS, Lattice, LineStyle, LineView, MAX_FILL_CELLS,
    MAX_SEGMENT_STEPS, RENDER_MAX_DISTANCE, Z_LIFT, centre_line, clip_to_lattice, drape_height_at,
    fade, heights, line_triangles, samples, samples_stepped,
};
use crate::maps::overlay::{Polyline, Space};

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn line(points: Vec<[f32; 2]>) -> Polyline {
    Polyline {
        planes: vec![0; points.len()],
        points,
        space: Space::Game,
        width: crate::maps::line_width::LineWidth::pixels(1.5),
        rgba: 0xFF22_EF22,
    }
}

/// The plane-only height source: `alt` on the point's own plane, the previous height unused.
fn on_plane(
    alt: impl Fn(MapPoint) -> Option<f32>,
) -> impl FnMut(MapPoint, Option<f32>) -> Option<f32> {
    move |p, _| alt(p)
}

/// `sample_spacing` 50 with `lerp_steps_per_line` 10 as the floor: a 1000-unit segment is 20
/// steps of 50, a 100-unit one 10 steps of 10; the last point closes the line. **Fails if**
/// either the spacing or the floor is lost.
#[test]
fn samples_are_50_units_apart_with_ten_steps_at_least() {
    let s = samples(&[[0.0, 0.0], [1000.0, 0.0], [1000.0, 100.0]], &[], None);
    assert_eq!(s.len(), 20 + 10 + 1);
    for w in s[..21].windows(2) {
        assert!((dist(w[0].at, w[1].at) - 50.0).abs() < 1e-3, "{w:?}");
    }
    for w in s[20..].windows(2) {
        assert!((dist(w[0].at, w[1].at) - 10.0).abs() < 1e-3, "{w:?}");
    }
    assert_eq!(s.last().unwrap().at, [1000.0, 100.0]);
    // A repeated point adds no zero-length segment.
    let twice = samples(&[[0.0, 0.0], [0.0, 0.0], [100.0, 0.0]], &[], None);
    assert_eq!(twice.len(), 11);
}

/// Each sample carries its segment's START waypoint's plane; the last point its own.
/// **Fails if** a segment's samples take the end waypoint's plane.
#[test]
fn each_sample_carries_its_segments_start_plane() {
    let s = samples(
        &[[0.0, 0.0], [1000.0, 0.0], [1000.0, 100.0]],
        &[0, 7, 3],
        None,
    );
    let planes: Vec<u32> = s.iter().map(|s| s.plane).collect();
    let mut want = vec![0; 20];
    want.extend([7; 10]);
    want.push(3);
    assert_eq!(planes, want);
    let mut asked = Vec::new();
    heights(&s, None, &mut |p, _| {
        asked.push(p.plane);
        Some(0.0)
    });
    assert_eq!(asked, want);
}

/// An unknown height holds the previous one; every height is lifted by `z_lift` (up is −z);
/// each query is handed the height before it. **Fails if** an unknown reads as 0, the lift is
/// dropped, or `prev` is not passed on.
#[test]
fn an_unknown_height_holds_the_previous_one() {
    let s = samples(&[[0.0, 0.0], [1000.0, 0.0]], &[], None);
    let mut prevs = Vec::new();
    let z = heights(&s, None, &mut |p, prev| {
        prevs.push(prev);
        (!(300.0..600.0).contains(&p.x)).then_some(-p.x * 0.1)
    })
    .unwrap();
    // Sample k is at x = 50 k.
    assert_eq!(z[5], -25.0 - Z_LIFT);
    for (k, &h) in z.iter().enumerate().take(12).skip(6) {
        assert_eq!(h, -25.0 - Z_LIFT, "x {} holds x 250's height", k * 50);
    }
    assert_eq!(z[12], -60.0 - Z_LIFT);
    assert_eq!(prevs[0], None);
    assert_eq!(prevs[7], Some(-25.0), "the held height, unlifted");
}

/// Leading unknowns take the first known height; with the player's height as the seed they
/// hold it instead; with nothing known at all there is no drape.
#[test]
fn leading_unknowns_are_backfilled_or_take_the_seed() {
    let s = samples(&[[0.0, 0.0], [1000.0, 0.0]], &[], None);
    let mut alt = on_plane(|p| (p.x >= 200.0).then_some(-p.x * 0.1));
    let z = heights(&s, None, &mut alt).unwrap();
    assert_eq!(z[..4], [-20.0 - Z_LIFT; 4], "backfilled from x 200");
    let z = heights(&s, Some(-7.0), &mut alt).unwrap();
    assert_eq!(z[..4], [-7.0 - Z_LIFT; 4], "the player's height");
    assert_eq!(heights(&s, None, &mut |_, _| None), None);
}

/// A bridge over a gully: the terrain plane 0
/// is the gully's floor (+100, below: up is −z) except under the ramps, where only the deck's
/// plane 1 holds the point; the deck rises 0 → −50 over x 300..400, stays −50 to 600 and comes
/// down by 700. Both waypoints are on the terrain plane. `DrapeHeightAt` keeps to the surface
/// nearest the last height, so the line climbs the ramp and stays on the deck above the
/// gully. **Fails if** every sample is asked on its waypoint's plane (the line drops into the
/// gully at 500).
#[test]
fn a_path_across_a_bridge_lies_on_the_deck() {
    let deck = |x: f32| -((x - 300.0).min(100.0).min(700.0 - x).max(0.0)) * 0.5;
    let planes_at = |x: f32| -> Vec<u32> {
        let ramp = (300.0..400.0).contains(&x) || (600.0..=700.0).contains(&x);
        let on_deck = (300.0..=700.0).contains(&x);
        [(!ramp).then_some(0), on_deck.then_some(1)]
            .into_iter()
            .flatten()
            .collect()
    };
    let mut alt = |p: MapPoint| match p.plane {
        0 => Some(if (350.0..650.0).contains(&p.x) {
            100.0
        } else {
            0.0
        }),
        1 => (300.0..=700.0).contains(&p.x).then(|| deck(p.x)),
        _ => None,
    };
    let mut surface = |p: MapPoint, prev| drape_height_at(p, prev, planes_at(p.x), &mut alt);
    let l = centre_line(
        &[[0.0, 0.0], [1000.0, 0.0]],
        &[0, 0],
        None,
        None,
        &mut surface,
    );
    let z_at = |x: f32| l.iter().find(|v| (v[0] - x).abs() < 1e-2).unwrap()[2];
    let near = |x: f32, want: f32| (z_at(x) - want).abs() < 1e-2;
    assert!(near(500.0, -50.0 - Z_LIFT), "on the deck: {}", z_at(500.0));
    assert!(near(350.0, -25.0 - Z_LIFT), "up the ramp: {}", z_at(350.0));
    assert!(near(100.0, -Z_LIFT));
    assert!(near(900.0, -Z_LIFT), "back on the ground");
}

/// The test terrain: corner heights on the 96-unit lattice from `(0, 960)`, each cell split
/// NE-SW (`chunk_altitude`'s two triangles), linear inside each triangle.
fn terrain(x: f32, y: f32) -> f32 {
    let corner = |i: i32, j: i32| -(((i * 7 + j * 13).rem_euclid(5)) as f32) * 30.0;
    let (u, v) = (x / 96.0, (960.0 - y) / 96.0);
    #[allow(clippy::cast_possible_truncation, reason = "small cell indices")]
    let (i, j) = (u.floor() as i32, v.floor() as i32);
    let (fu, fv) = (u - u.floor(), v - v.floor());
    let (nw, ne, sw, se) = (
        corner(i, j),
        corner(i + 1, j),
        corner(i, j + 1),
        corner(i + 1, j + 1),
    );
    if fu + fv <= 1.0 {
        nw + fu * (ne - nw) + fv * (sw - nw)
    } else {
        se + (1.0 - fu) * (sw - se) + (1.0 - fv) * (ne - se)
    }
}

/// Over a terrain of
/// ridges and folds the line lies `Z_LIFT` above the ground everywhere, not only at the
/// 50-unit samples, because it is also sampled where it crosses a triangle edge. **Fails if**
/// the lattice samples are dropped: a chord cuts under a ridge between two samples.
#[test]
fn the_line_stays_above_the_ground_between_samples() {
    let lattice = Lattice {
        min_x: 0.0,
        max_y: 960.0,
    };
    let (a, b) = ([10.0, 500.0], [900.0, 620.0]);
    let mut alt = on_plane(|p| Some(terrain(p.x, p.y)));
    let l = centre_line(&[a, b], &[0, 0], Some(lattice), None, &mut alt);
    let mut worst = 0.0_f32;
    for w in l.windows(2) {
        for k in 0..=20 {
            let t = k as f32 / 20.0;
            let p = [0, 1, 2].map(|c| w[0][c] + (w[1][c] - w[0][c]) * t);
            worst = worst.max((p[2] - (terrain(p[0], p[1]) - Z_LIFT)).abs());
        }
    }
    assert!(worst < 1e-2, "{worst} off the lifted ground");
}

/// GWToolbox's dotted shader, cut on the CPU: along a line straight out from the target,
/// pieces are drawn only where `dist mod 200 ≤ 100`, nothing at 5000 or past it, the colour
/// whole to 2500 and half gone at 3750; undotted, one unbroken line to 5000; each piece the
/// style's pixels wide at its distance from the eye. **Fails if** a dash, the far limit, the
/// fade or the width is lost.
#[test]
fn the_line_is_dashed_faded_and_pixel_wide() {
    let line: Vec<[f32; 3]> = (0..=120).map(|k| [k as f32 * 50.0, 0.0, 0.0]).collect();
    let view = LineView {
        eye: [0.0, -1000.0, -1000.0],
        target: [0.0, 0.0, 0.0],
        px_per_distance: 0.001,
    };
    let dotted = LineStyle {
        thickness_px: 2.0,
        dotted: true,
        max_distance: RENDER_MAX_DISTANCE,
        fog_factor: super::FOG_FACTOR,
    };
    let t = line_triangles(&line, &view, &dotted);
    assert!(!t.is_empty(), "the line draws triangles");
    for tri in t.chunks(3) {
        let x = (tri[0].0[0] + tri[1].0[0] + tri[2].0[0]) / 3.0;
        assert!(x < RENDER_MAX_DISTANCE, "{x}");
        assert!(
            x.rem_euclid(DASH_PERIOD) <= DASH_ON + 1e-2,
            "a gap drawn at {x}"
        );
    }
    let covered = |x: f32, t: &[([f32; 3], f32)]| {
        t.chunks(3).any(|tri| {
            let xs = tri.iter().map(|v| v.0[0]);
            let (lo, hi) = xs
                .clone()
                .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
            (lo..=hi).contains(&x)
        })
    };
    assert!(covered(50.0, &t) && !covered(150.0, &t) && covered(250.0, &t));
    assert_eq!(fade(2000.0, &dotted), 1.0);
    assert!((fade(3750.0, &dotted) - 0.5).abs() < 1e-5);
    let near = t
        .iter()
        .find(|v| (v.0[0] - 1050.0).abs() < 1.0)
        .unwrap_or_else(|| panic!("{:?}", t.iter().map(|v| v.0[0]).collect::<Vec<_>>()));
    assert!((near.1 - 1.0).abs() < 1e-6);
    // 3650 is on a dash: 1 − 1150 / 2500.
    let mid = t.iter().find(|v| (v.0[0] - 3650.0).abs() < 1.0).unwrap();
    assert!((mid.1 - 0.54).abs() < 1e-2, "{}", mid.1);
    // The width: 2 px at 0.001 per unit of eye distance.
    let p = [50.0_f32, 0.0, 0.0];
    let eye_dist = (50.0_f32 * 50.0 + 2.0 * 1000.0 * 1000.0).sqrt();
    let off = t
        .iter()
        .filter(|v| (v.0[0] - p[0]).abs() < 1e-3)
        .map(|v| (v.0[1] * v.0[1] + v.0[2] * v.0[2]).sqrt())
        .fold(0.0_f32, f32::max);
    assert!((off - eye_dist * 0.001).abs() < 1e-3, "{off}");
    let solid = LineStyle {
        dotted: false,
        ..dotted
    };
    let s = line_triangles(&line, &view, &solid);
    assert!([150.0, 2550.0, 4950.0].iter().all(|&x| covered(x, &s)));
    assert!(!covered(5050.0, &s));
    // The Options' distance and fog (`render_max_distance` 2000, `fog_factor`
    // 0): nothing past 2000 and no fade before it. **Fails if** the style's limits are not
    // read (the constants' 5000 / 0.5 back).
    let short = LineStyle {
        max_distance: 2000.0,
        fog_factor: 0.0,
        ..solid
    };
    let s = line_triangles(&line, &view, &short);
    assert!(covered(1950.0, &s) && !covered(2050.0, &s));
    assert!(s.iter().all(|v| v.1 == 1.0), "no fog at factor 0");
    assert_eq!(fade(1999.0, &short), 1.0);
}

/// GWToolbox's `from_player_pos`: the line's head is the player, so a move re-drapes it from
/// there, seeded with the player's height; an unchanged line is not re-asked. **Fails if** a
/// move is not re-draped or a still player re-asks every frame.
#[test]
fn a_player_move_re_anchors_the_line() {
    let mut drape = Drape::default();
    let asked = std::cell::Cell::new(0_u32);
    let mut alt = |p: MapPoint, _: Option<f32>| {
        asked.set(asked.get() + 1);
        (p.x >= 300.0).then_some(-10.0)
    };
    let from = |x: f32| line(vec![[x, 0.0], [1000.0, 0.0]]);
    assert!(drape.update(&from(0.0), None, Some(-4.0), &mut alt));
    let first = asked.get();
    assert!(!drape.update(&from(0.0), None, Some(-4.0), &mut alt));
    assert_eq!(asked.get(), first, "not re-asked");
    let head = drape.line()[0];
    assert_eq!(
        [head[0], head[2]],
        [0.0, -4.0 - Z_LIFT],
        "the player's height"
    );
    // The player walked 100 east: the line starts there now.
    assert!(drape.update(&from(100.0), None, Some(-4.0), &mut alt));
    assert!(asked.get() > first);
    assert_eq!(drape.line()[0][0], 100.0);
}

/// GWToolbox's `z_lift` from the Options: a new lift re-drapes the same line
/// that far above the ground; the same lift again does not. **Fails if** the lift is not read
/// or a changed lift keeps the old drape.
#[test]
fn the_options_lift_re_drapes_the_line() {
    let mut drape = Drape::default();
    let mut alt = |_: MapPoint, _: Option<f32>| Some(-10.0);
    let l = line(vec![[0.0, 0.0], [1000.0, 0.0]]);
    assert!(drape.update(&l, None, None, &mut alt));
    assert!(
        drape.line().iter().all(|p| p[2] == -10.0 - Z_LIFT),
        "the default"
    );
    drape.set_lift(50.0);
    assert!(
        drape.update(&l, None, None, &mut alt),
        "a new lift re-drapes"
    );
    assert!(drape.line().iter().all(|p| p[2] == -60.0));
    drape.set_lift(50.0);
    assert!(
        !drape.update(&l, None, None, &mut alt),
        "the same lift: kept"
    );
}

/// "Interpolation granularity": the floor of a short segment's steps (25 → a 100-unit segment
/// in 25), never below the 50-unit spacing (0: that segment in 2; a 1000-unit one stays 20)
/// nor one step (a 10-unit one at 0: 2 points); a new count re-drapes. **Fails if** the
/// Options' count is not the floor.
#[test]
fn the_options_granularity_sets_the_fewest_steps() {
    let short = [[0.0, 0.0], [100.0, 0.0]];
    assert_eq!(samples_stepped(&short, &[], None, 25).len(), 26);
    assert_eq!(samples_stepped(&short, &[], None, 0).len(), 3);
    assert_eq!(
        samples_stepped(&[[0.0, 0.0], [10.0, 0.0]], &[], None, 0).len(),
        2
    );
    let long = [[0.0, 0.0], [1000.0, 0.0]];
    assert_eq!(samples_stepped(&long, &[], None, 5).len(), 21);
    let mut drape = Drape::default();
    let mut alt = |_: MapPoint, _: Option<f32>| Some(-10.0);
    let l = line(short.to_vec());
    assert!(drape.update(&l, None, None, &mut alt));
    assert_eq!(drape.line().len(), 11, "the default 10");
    drape.set_lerp_steps(40);
    assert!(
        drape.update(&l, None, None, &mut alt),
        "a new count re-drapes"
    );
    assert_eq!(drape.line().len(), 41);
    drape.set_lerp_steps(40);
    assert!(!drape.update(&l, None, None, &mut alt), "the same: kept");
}

/// A segment far longer than any map, huge or infinite, is cut into at most
/// [`MAX_SEGMENT_STEPS`] steps and its lattice crossings stay bounded, so the
/// drape returns at once. **Fails if** the step count saturates (about 4·10⁹
/// samples) or the lattice walk runs where `k + 1 == k`.
#[test]
fn a_huge_or_infinite_segment_is_cut_into_bounded_steps() {
    let lattice = Some(Lattice {
        min_x: 0.0,
        max_y: 0.0,
    });
    for far in [1.0e8, 1.0e30, f32::INFINITY] {
        let s = samples_stepped(&[[0.0, 0.0], [far, 0.0]], &[], lattice, LERP_STEPS);
        assert!(
            s.len() <= 2 * MAX_SEGMENT_STEPS as usize + 1,
            "{far}: {} samples",
            s.len()
        );
    }
}

fn area(t: &[[f32; 2]; 3]) -> f32 {
    let [a, b, c] = *t;
    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) * 0.5
}

/// A fill cut along the terrain lattice keeps its area and winding, and every piece lies in
/// ONE terrain triangle (one 96-unit cell, one side of its NE-SW diagonal), so corners on
/// the heightfield hold the whole piece on it. A shape past [`MAX_FILL_CELLS`] keeps its own
/// triangles. **Fails if** the diagonal cut (or a cell edge) is skipped: a piece then
/// straddles two terrain triangles.
#[test]
fn a_fill_is_cut_into_pieces_inside_single_terrain_triangles() {
    let lattice = Lattice {
        min_x: -1000.0,
        max_y: 2000.0,
    };
    // A big triangle and a thin one across several cells, counter-clockwise.
    let tris = [
        [[-950.0, 1900.0], [-880.0, 1200.0], [-500.0, 1550.0]],
        [[-700.0, 1990.0], [-610.0, 1300.0], [-690.0, 1980.0]],
    ];
    let cut = clip_to_lattice(&tris, lattice);
    assert!(cut.len() > tris.len() * 4, "{} pieces", cut.len());
    let before: f32 = tris.iter().map(area).sum();
    let after: f32 = cut.iter().map(area).sum();
    assert!((after / before - 1.0).abs() < 1e-3, "{after} vs {before}");
    assert!(cut.iter().all(|t| area(t) > 0.0), "winding kept");
    let uv = |p: [f32; 2]| [(p[0] + 1000.0) / 96.0, (2000.0 - p[1]) / 96.0];
    for t in &cut {
        let c = t.iter().fold([0.0, 0.0], |s, &p| {
            let q = uv(p);
            [s[0] + q[0] / 3.0, s[1] + q[1] / 3.0]
        });
        let (col, row) = (c[0].floor(), c[1].floor());
        let below = c[0] + c[1] < col + row + 1.0;
        for &p in t {
            let q = uv(p);
            let eps = 1e-3;
            assert!(
                q[0] >= col - eps && q[0] <= col + 1.0 + eps,
                "{t:?} leaves its column"
            );
            assert!(
                q[1] >= row - eps && q[1] <= row + 1.0 + eps,
                "{t:?} leaves its row"
            );
            let d = q[0] + q[1] - (col + row + 1.0);
            assert!(
                if below { d <= eps } else { d >= -eps },
                "{t:?} crosses the diagonal"
            );
        }
    }
    let huge = [[[0.0, 0.0], [1.0e7, 0.0], [0.0, 1.0e7]]];
    assert!(area(&huge[0]) / (96.0 * 96.0) > MAX_FILL_CELLS);
    assert_eq!(clip_to_lattice(&huge, lattice), huge.to_vec());
}

/// A wide strip's dashes and far limit are the pixel shader's circles round the target: the
/// share of its area drawn is the shader's, point by point, and no piece lies in a gap.
/// **Fails if** a triangle is shown or dropped whole.
#[test]
fn a_wide_strip_is_dashed_as_the_pixel_shader() {
    let strip = [
        [[0.0, -150.0], [0.0, 150.0], [1000.0, 150.0]],
        [[0.0, -150.0], [1000.0, 150.0], [1000.0, -150.0]],
    ];
    let corners: Vec<[f32; 3]> = strip.iter().flatten().map(|p| [p[0], p[1], 0.0]).collect();
    let target = [20.0, 10.0, -60.0];
    let off = |x: f32, y: f32| ((x - 20.0).powi(2) + (y - 10.0).powi(2) + 3600.0).sqrt();
    for dotted in [true, false] {
        let style = LineStyle {
            thickness_px: 1.0,
            dotted,
            max_distance: 750.0,
            fog_factor: 0.0,
        };
        let on = |d: f32| d < 750.0 && (!dotted || d.rem_euclid(DASH_PERIOD) <= DASH_ON);
        let shown = super::shown_triangles(&corners, target, &style);
        let mut drawn = 0.0;
        for t in shown.as_chunks::<3>().0 {
            let at = t.map(|(p, _)| [p[0], p[1]]);
            drawn += area(&at).abs();
            let centre = |k: usize| (at[0][k] + at[1][k] + at[2][k]) / 3.0;
            let d = off(centre(0), centre(1));
            assert!(on(d) || on(d - 1.0) || on(d + 1.0), "drawn at {d}");
        }
        let grid = (0..500).flat_map(|i| (0..150).map(move |j| (i, j)));
        let shader = grid
            .filter(|&(i, j)| on(off(i as f32 * 2.0 + 1.0, j as f32 * 2.0 - 149.0)))
            .count() as f32
            * 4.0;
        assert!(
            (drawn - shader).abs() < shader * 0.01,
            "{drawn}, the shader {shader}"
        );
    }
}
