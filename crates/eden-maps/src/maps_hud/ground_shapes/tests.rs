use super::*;

fn flat_pick() -> MapPick {
    let rect = [0.0, 0.0, 6144.0, 6144.0];
    MapPick::new(rect).with_terrain(vec![-100.0; 33 * 33], 33, 33, rect, false)
}

fn view() -> LineView {
    LineView {
        eye: [3000.0, 3000.0, -1500.0],
        target: [3000.0, 3000.0, -100.0],
        px_per_distance: 0.001,
    }
}

fn shape(points: Vec<[f32; 2]>, filled: bool) -> GroundShape {
    GroundShape {
        points,
        argb: 0xFF00_FF00,
        filled,
        width: None,
    }
}

/// A line is draped and drawn in its own colour; a filled square is its
/// triangles on the ground, lifted by `z_lift`, inside its outline; no pick
/// or no shape draws nothing. Fails when the lift is not taken off the fill's
/// height.
#[test]
fn the_terrain_shapes_lie_on_the_ground() {
    let pick = flat_pick();
    let prefs = eden_client::options::OptionsPrefs::new().quest_path();
    #[allow(clippy::cast_precision_loss, reason = "0..=200")]
    let lift = prefs.line_lift as f32;
    let mut g = GroundShapes::default();
    let line = shape(vec![[2900.0, 3000.0], [3100.0, 3000.0]], false);
    let v = g
        .frame(
            prefs,
            vec![line.clone()],
            (Some(&pick), None),
            None,
            Some(&view()),
        )
        .to_vec();
    assert_ne!(v, []);
    assert!(
        v.iter().all(|p| p.colour[1] > 0 && p.colour[0] == 0),
        "green"
    );
    let square = vec![
        [2950.0, 2950.0],
        [3050.0, 2950.0],
        [3050.0, 3050.0],
        [2950.0, 3050.0],
    ];
    let v = g
        .frame(
            prefs,
            vec![shape(square, true)],
            (Some(&pick), None),
            None,
            Some(&view()),
        )
        .to_vec();
    assert_eq!(v.len() % 3, 0);
    assert_ne!(v, []);
    for p in &v {
        assert!((p.position[2] - (-100.0 - lift)).abs() < 1e-3, "lifted");
        assert!((2950.0 - 1e-2..=3050.0 + 1e-2).contains(&p.position[0]));
    }
    assert_eq!(
        g.frame(prefs, vec![line], (None, None), None, Some(&view())),
        []
    );
    assert_eq!(
        g.frame(prefs, Vec::new(), (Some(&pick), None), None, Some(&view())),
        []
    );
}

/// Ground bumping 60 units from vertex to vertex of its 96-unit cells.
fn bumpy_pick() -> MapPick {
    let rect = [0.0, 0.0, 3072.0, 3072.0];
    let heights = (0..33 * 33)
        .map(|i: u32| {
            if (i.div_euclid(33) ^ i.rem_euclid(33)) & 1 == 0 {
                -100.0
            } else {
                -160.0
            }
        })
        .collect();
    MapPick::new(rect).with_terrain(heights, 33, 33, rect, false)
}

/// The worst gap, over the triangles' centres, between the fill (the mean of
/// its corners) and `lift` above the ground there.
fn worst_gap(corners: &[[f32; 3]], pick: &MapPick, lift: f32) -> f32 {
    corners
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let c = t.iter().fold([0.0; 3], |s, p| {
                [s[0] + p[0] / 3.0, s[1] + p[1] / 3.0, s[2] + p[2] / 3.0]
            });
            let ground = super::super::ribbon::highest(None, pick, MapPoint::new(c[0], c[1], 0))
                .unwrap_or(f32::NAN);
            (c[2] - (ground - lift)).abs()
        })
        .fold(0.0, f32::max)
}

/// A filled circle on bumpy ground stays at the lift above the ground inside
/// its outline, not only at the outline: its triangles are cut along the
/// terrain's, where the ground is linear. The uncut triangles (the outline's
/// corners only, as GWToolbox draws) sink tens of units between them.
/// Fails when `clip_to_lattice` is skipped: the cut fill's gap is then the
/// uncut one's.
#[test]
fn a_filled_shape_follows_bumpy_ground_inside_its_outline() {
    let pick = bumpy_pick();
    let lift = 2.0;
    let circle: Vec<[f32; 2]> = (0..48)
        .map(|k| {
            let (s, c) =
                (f32::from(u8::try_from(k).unwrap_or(0)) * std::f32::consts::TAU / 48.0).sin_cos();
            [1500.0 + 600.0 * c, 1500.0 + 600.0 * s]
        })
        .collect();
    let draped = drape_fill(&circle, (lift, 10), (&pick, None));
    assert!(draped.len() > 3 * 200, "{} corners", draped.len());
    let gap = worst_gap(&draped, &pick, lift);
    assert!(gap < 1.0, "cut fill {gap} units off the ground");
    let uncut: Vec<[f32; 3]> = fill_triangles_stepped(&circle, 10)
        .into_iter()
        .flatten()
        .map(|p| {
            let h = super::super::ribbon::highest(None, &pick, MapPoint::new(p[0], p[1], 0))
                .unwrap_or(0.0);
            [p[0], p[1], h - lift]
        })
        .collect();
    assert!(worst_gap(&uncut, &pick, lift) > 10.0, "the ground is bumpy");
}

/// An outline with a width in game units is that wide on the ground, whatever
/// the quest line's width and the camera's distance; where it is under a pixel
/// wide, the centre line shows as much as it falls short, down to a width of 0
/// (the line alone). Walking to another height drapes nothing again. Fails when
/// the width is not handed to the strip (the quest line's is drawn).
#[test]
fn an_outline_with_a_width_is_that_wide_on_the_ground() {
    let pick = flat_pick();
    let prefs = eden_client::options::OptionsPrefs::new().quest_path();
    let wide_quest = QuestPathPrefs {
        width_bits: 9.0_f32.to_bits(),
        ..prefs
    };
    #[allow(clippy::cast_precision_loss, reason = "0..=200")]
    let lift = prefs.line_lift as f32;
    let line = |width| GroundShape {
        width: Some(width),
        ..shape(vec![[2900.0, 3000.0], [3100.0, 3000.0]], false)
    };
    let mut g = GroundShapes::default();
    let mut draw = |prefs, width, seed, view: &LineView| {
        g.frame(
            prefs,
            vec![line(width)],
            (Some(&pick), None),
            seed,
            Some(view),
        )
        .to_vec()
    };
    let near = view();
    let v = draw(prefs, 40.0, None, &near);
    let across = |v: &[ParticleVertex]| {
        let y = v.iter().map(|p| p.position[1]);
        y.clone().fold(f32::MIN, f32::max) - y.fold(f32::MAX, f32::min)
    };
    assert!((across(&v) - 40.0).abs() < 1e-2, "{}", across(&v));
    assert!(
        v.iter()
            .all(|p| (p.position[2] - (-100.0 - lift)).abs() < 1e-3)
    );
    assert!(v.iter().all(|p| p.colour == [0, 0xFF, 0, 0xFF]));
    assert_eq!(draw(wide_quest, 40.0, Some(-500.0), &near), v);

    // A pixel is 1.4 units at the line's middle: half a unit is .36 of one.
    let strip = |v: &[ParticleVertex]| v.iter().filter(|p| p.colour[3] == 0xFF).count();
    let thin = draw(prefs, 0.5, None, &near);
    assert!(strip(&thin) > 0, "the strip itself");
    let line_alpha: Vec<u8> = thin
        .iter()
        .map(|p| p.colour[3])
        .filter(|&a| a != 0xFF)
        .collect();
    assert_ne!(line_alpha, []);
    assert!(line_alpha.iter().all(|a| (160..=170).contains(a)));
    let none = draw(prefs, 0.0, None, &near);
    assert!((across(&none) - 1.4).abs() < 0.02, "{}", across(&none));
}

/// A wide outline on bumpy ground lies on it all across, not only at the
/// centre. Fails when the strip is not cut along the terrain.
#[test]
fn a_wide_outline_follows_bumpy_ground() {
    let pick = bumpy_pick();
    let lift = 2.0;
    let points = [[500.0, 700.0], [2200.0, 1500.0], [900.0, 2400.0]];
    let strip = drape_strip((&points, &[]), 200.0, (None, lift, 10), (&pick, None));
    assert!(strip.corners.len() > 3 * 200, "{}", strip.corners.len());
    let gap = worst_gap(&strip.corners, &pick, lift);
    assert!(gap < 1.0, "{gap} units off the ground");
}
