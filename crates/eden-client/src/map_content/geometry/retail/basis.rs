//! The prop basis convention, measured against the stored footprint.

use std::collections::BTreeMap;

use super::{archive_source, deduplicated_records, open};

/// **The shipped basis, measured against the file's own footprints.**
///
/// # The question
///
/// [`super::super::prop_rotation`] builds the model-to-world rotation from a
/// prop's stored `A` and `B`. Two alternatives put a correctly sized prop
/// in the correct place facing differently, and nothing about the frame
/// looks wrong under either:
///
/// - **the transpose** (rows instead of columns): a yaw of `-θ` for every
///   yaw-only prop;
/// - **the half turn** `(-c, -b, -a)`, which the principal-axis test in
///   `which_column_the_horizontal_basis_vector_belongs_in`
///   cannot separate from what ships.
///
/// # The instrument
///
/// The footprint polygon is **world space**. For each instance carrying one,
/// the model's own local box is placed by **the rotation `prop_rotation`
/// returns** and by each alternative derived from it, and each placed XY
/// extent is scored against the footprint's extent.
///
/// **Where it has no power:** a box centred on the model origin has the
/// same axis-aligned extent under `θ`, `-θ` and `θ + 180°`, and so does
/// any prop at a multiple of 90 degrees. Those are ties, counted and
/// excluded.
///
/// # A report
///
/// No margin is asserted: the convention is not the footprints' to decide.
/// What is left is the survey, printed, and one guard: it fails when the
/// footprints lean AGAINST what ships (the alternative wins more decided
/// instances than the shipped basis), or decide fewer than 20.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and walks every map (~80 s); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_prop_basis_convention_fits_the_stored_footprint() {
    const NAMES: [&str; 2] = ["transpose (rows)", "half turn (-c, -b, -a)"];

    let (Some(source), Some(archive)) = (archive_source(), open()) else {
        return;
    };
    // Per alternative: [shipped wins, alternative wins, ties].
    let mut tally = [[0_usize; 3]; 2];
    let mut no_model = 0_usize;
    let mut considered = 0_usize;

    // The whole corpus, not the five-map spread: a verdict about a
    // convention is a verdict about the population.
    for file_id in deduplicated_records(&archive) {
        let Ok((props, table)) = super::super::props_and_table(&source, file_id) else {
            continue;
        };
        let mut boxes: BTreeMap<u32, Option<([f32; 3], [f32; 3])>> = BTreeMap::new();
        for prop in &props.props {
            // A polygon needs three points to have an extent at all.
            if prop.footprint.len() < 3 {
                continue;
            }
            let Some(Some(model_id)) = table.get(usize::from(prop.filename_index)).copied() else {
                continue;
            };
            let local = *boxes.entry(model_id).or_insert_with(|| {
                let mut parts = Vec::new();
                if crate::geometry::load_model_parts(&source, model_id, None, &mut parts).is_err() {
                    return None;
                }
                let mut min = [f32::INFINITY; 3];
                let mut max = [f32::NEG_INFINITY; 3];
                for part in &parts {
                    for axis in 0..3 {
                        min[axis] = min[axis].min(part.min[axis]);
                        max[axis] = max[axis].max(part.max[axis]);
                    }
                }
                min[0].is_finite().then_some((min, max))
            });
            let Some((lo, hi)) = local else {
                no_model += 1;
                continue;
            };

            let mut fmin = [f32::INFINITY; 2];
            let mut fmax = [f32::NEG_INFINITY; 2];
            for v in &prop.footprint {
                for axis in 0..2 {
                    fmin[axis] = fmin[axis].min(v[axis]);
                    fmax[axis] = fmax[axis].max(v[axis]);
                }
            }

            // THE SHIPPED FUNCTION. `r[k]` is column `k`.
            let r = super::super::prop_rotation(prop);
            let shipped = |v: [f32; 3]| {
                [
                    r[0][0] * v[0] + r[1][0] * v[1] + r[2][0] * v[2],
                    r[0][1] * v[0] + r[1][1] * v[1] + r[2][1] * v[2],
                ]
            };
            let transposed = |v: [f32; 3]| {
                [
                    r[0][0] * v[0] + r[0][1] * v[1] + r[0][2] * v[2],
                    r[1][0] * v[0] + r[1][1] * v[1] + r[1][2] * v[2],
                ]
            };
            // Columns 0 and 1 negated: a half turn about the prop's own up.
            let half_turn = |v: [f32; 3]| {
                [
                    -r[0][0] * v[0] - r[1][0] * v[1] + r[2][0] * v[2],
                    -r[0][1] * v[0] - r[1][1] * v[1] + r[2][1] * v[2],
                ]
            };
            let score = |f: &dyn Fn([f32; 3]) -> [f32; 2]| {
                let mut min = [f32::INFINITY; 2];
                let mut max = [f32::NEG_INFINITY; 2];
                for corner in 0..8_usize {
                    let v = [
                        if corner & 1 == 0 { lo[0] } else { hi[0] },
                        if corner & 2 == 0 { lo[1] } else { hi[1] },
                        if corner & 4 == 0 { lo[2] } else { hi[2] },
                    ];
                    let w = f(v);
                    for axis in 0..2 {
                        let world = prop.position[axis] + prop.scale * w[axis];
                        min[axis] = min[axis].min(world);
                        max[axis] = max[axis].max(world);
                    }
                }
                (min[0] - fmin[0]).abs()
                    + (min[1] - fmin[1]).abs()
                    + (max[0] - fmax[0]).abs()
                    + (max[1] - fmax[1]).abs()
            };
            let s = score(&shipped);
            let alternatives = [score(&transposed), score(&half_turn)];
            if !s.is_finite() || alternatives.iter().any(|a| !a.is_finite()) {
                continue;
            }
            considered += 1;
            for (slot, other) in alternatives.into_iter().enumerate() {
                // A 1 % relative margin, so a pair differing only by f32
                // rounding is a tie rather than a vote.
                let margin = 0.01 * s.max(other).max(1.0);
                let bucket = if (s - other).abs() <= margin {
                    2
                } else {
                    usize::from(s >= other)
                };
                tally[slot][bucket] += 1;
            }
        }
    }

    println!(
        "basis footprint survey: {considered} footprinted instances, model \
         undecodable {no_model}"
    );
    let mut failures = Vec::new();
    for (slot, [wins, losses, ties]) in tally.into_iter().enumerate() {
        let decided = wins + losses;
        let share = if decided == 0 {
            0.0
        } else {
            wins.max(losses) as f64 / decided as f64
        };
        println!(
            "  shipped vs {}: shipped {wins}, alternative {losses}, ties {ties}, \
             leader share {share:.3}",
            NAMES[slot]
        );
        // See the doc: this only guards against a lean the wrong way.
        if decided < 20 {
            failures.push(format!(
                "the survey found nothing against the {}: {decided} decided",
                NAMES[slot]
            ));
        } else if losses > wins {
            failures.push(format!(
                "the footprints lean AGAINST `prop_rotation`: the {} scores \
                 {losses} to the shipped {wins}. `prop_rotation` should be the \
                 client's `prop_world`; check that \
                 first",
                NAMES[slot]
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// **Which column the horizontal basis vector belongs in**, measured
/// against the file's own footprint polygons.
///
/// # The question
///
/// Whether `b` is the model's `+x` or its `+y`. The two readings differ by **a
/// quarter turn about the prop's own up axis**, so every prop stands up
/// correctly under both and faces 90 degrees apart, and the up-axis statistic,
/// the determinant and the bounding boxes cannot tell them apart.
///
/// # The instrument
///
/// The `Props` chunk stores, for some instances, a **footprint polygon in
/// world space** — the prop's outline already placed and already rotated. So
/// rotate the model by a candidate, and the outline it produces must be the
/// outline the file recorded.
///
/// Both are reduced to a **principal axis** — the major axis of the 2-D
/// covariance, `0.5 * atan2(2*Sxy, Sxx - Syy)` — and the test scores the
/// angle between them.
///
/// # Where this instrument has NO power
///
/// **A principal axis is undirected**, so this settles the 90-degree
/// question and says nothing about a **180-degree** one: a half turn in
/// `prop_rotation` is not caught.
///
/// It is also blind on anything round: a square or circular footprint has
/// no major axis, and its principal angle is noise. Hence the elongation
/// filter, whose floor and surviving population are both printed.
///
/// Fails on a quarter-turn error in [`super::super::prop_rotation`]'s columns 0
/// and 1. It asserts a margin before it asserts a winner, and fails UNDECIDED
/// when the two candidates score alike.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn which_column_the_horizontal_basis_vector_belongs_in() {
    // A footprint whose long side is less than this times its short side
    // has no major axis worth reading, and its principal angle is noise.
    const ELONGATION: f64 = 2.0;

    let (Some(source), Some(archive)) = (archive_source(), open()) else {
        return;
    };

    let mut considered = 0_u64;
    let mut rejected_round = 0_u64;
    // Mean |angle| to the footprint's axis, per candidate, in degrees.
    let mut score = [0.0_f64; 2];
    // How often each candidate came within 15 degrees.
    let mut agreed = [0_u64; 2];

    // **The whole corpus, not the five-map spread**: a subset is not a
    // population.
    for file_id in deduplicated_records(&archive) {
        let Ok((props, table)) = super::super::props_and_table(&source, file_id) else {
            continue;
        };
        let mut cache: std::collections::BTreeMap<u32, Vec<[f32; 3]>> =
            std::collections::BTreeMap::new();

        for prop in &props.props {
            if prop.footprint.len() < 3 {
                continue;
            }
            let Some(Some(model_id)) = table.get(usize::from(prop.filename_index)).copied() else {
                continue;
            };

            let local = match cache.entry(model_id) {
                std::collections::btree_map::Entry::Occupied(held) => held.into_mut(),
                std::collections::btree_map::Entry::Vacant(slot) => {
                    let mut parts = Vec::new();
                    if crate::geometry::load_model_parts(&source, model_id, None, &mut parts)
                        .is_err()
                    {
                        slot.insert(Vec::new())
                    } else {
                        slot.insert(model_points(&parts))
                    }
                }
            };
            if local.len() < 3 {
                continue;
            }

            // The footprint, centred. It is world space, so the centroid
            // carries the position and only the shape is wanted.
            let outline: Vec<[f64; 2]> = prop
                .footprint
                .iter()
                .map(|v| [f64::from(v[0]), f64::from(v[1])])
                .collect();
            let Some((footprint_angle, footprint_ratio)) = principal(&outline) else {
                continue;
            };
            if footprint_ratio < ELONGATION {
                rejected_round = rejected_round.saturating_add(1);
                continue;
            }

            // The two candidates, applied to the model's own points. Only
            // x and y matter: both differ by a rotation about up, which
            // leaves z alone.
            //
            // Candidate 0 is THE SHIPPED FUNCTION's columns 0 and 1, so a
            // change to `prop_rotation` changes what is scored. Candidate 1
            // is derived from it, a quarter turn away: `(col1, -col0)`,
            // which for today's `(c, b, -a)` is the `(b, -c, -a)` reading.
            let r = super::super::prop_rotation(prop);
            let candidates = [[r[0], r[1]], [r[1], [-r[0][0], -r[0][1], -r[0][2]]]];

            let mut ratio_ok = false;
            let mut this = [0.0_f64; 2];
            for (slot, columns) in candidates.into_iter().enumerate() {
                let turned: Vec<[f64; 2]> = local
                    .iter()
                    .map(|v| {
                        [
                            f64::from(columns[0][0] * v[0] + columns[1][0] * v[1]),
                            f64::from(columns[0][1] * v[0] + columns[1][1] * v[1]),
                        ]
                    })
                    .collect();
                let Some((angle, ratio)) = principal(&turned) else {
                    continue;
                };
                if ratio >= ELONGATION {
                    ratio_ok = true;
                }
                // Folded into [0, 90]: a principal axis is undirected, so
                // 170 degrees apart is 10 degrees apart.
                let mut diff = (angle - footprint_angle).abs() % 180.0;
                if diff > 90.0 {
                    diff = 180.0 - diff;
                }
                this[slot] = diff;
            }
            if !ratio_ok {
                rejected_round = rejected_round.saturating_add(1);
                continue;
            }

            considered = considered.saturating_add(1);
            for slot in 0..2 {
                score[slot] += this[slot];
                if this[slot] < 15.0 {
                    agreed[slot] = agreed[slot].saturating_add(1);
                }
            }
        }
    }

    println!(
        "footprint yaw survey: {considered} elongated instances (ratio >= \
         {ELONGATION}), {rejected_round} rejected as round"
    );
    assert!(
        considered > 500,
        "only {considered} instances are long enough: too few to check the direction"
    );

    let total = considered as f64;
    let names = [
        "prop_rotation's columns 0, 1  [shipped]",
        "a quarter turn from them",
    ];
    for slot in 0..2 {
        println!(
            "  {}: mean {:.3} deg, within 15 deg on {} of {considered}",
            names[slot],
            score[slot] / total,
            agreed[slot]
        );
    }

    let shipped = score[0] / total;
    let alternative = score[1] / total;
    // **The margin, asserted before the winner.** Two candidates a quarter
    // turn apart must not score alike; if they do, the footprints are not
    // the outlines this test assumes and the convention stays undecided.
    let margin = (shipped - alternative).abs();
    assert!(
        margin > 10.0,
        "UNDECIDED: the two column orders score {shipped:.3} and \
         {alternative:.3} degrees, a margin of {margin:.3}. This check \
         cannot separate them, so the convention stays unknown -- do NOT \
         read this as agreement"
    );

    let winner = usize::from(shipped >= alternative);
    println!("  WINNER: {}", names[winner]);
    assert_eq!(
        winner, 0,
        "the footprints do not agree with the shipped column order: the \
         other order scores {alternative:.3} degrees against the shipped \
         {shipped:.3}. Every prop in the viewer is yawed a quarter turn"
    );
}

/// Every model vertex's local position, for the principal-axis read.
fn model_points(parts: &[super::super::GeometryPart]) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for part in parts {
        let stride = usize::from(part.desc.stride.get());
        let at = usize::from(part.desc.position_offset);
        let mut base = 0_usize;
        while let Some(vertex) = part.vertices.get(base..base.saturating_add(stride)) {
            if let Some(slot) = vertex.get(at..at.saturating_add(12)) {
                out.push(super::super::read_vec3(slot));
            }
            base = base.saturating_add(stride);
        }
    }
    out
}

/// The major-axis direction of a 2-D point set, in degrees, with the ratio
/// of the two principal extents.
///
/// `None` when the set is degenerate. The angle is modulo 180 degrees,
/// which is the whole of why this test cannot see a half turn.
fn principal(points: &[[f64; 2]]) -> Option<(f64, f64)> {
    let n = points.len() as f64;
    if points.len() < 3 {
        return None;
    }
    let (mut cx, mut cy) = (0.0, 0.0);
    for p in points {
        cx += p[0];
        cy += p[1];
    }
    cx /= n;
    cy /= n;
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for p in points {
        let (dx, dy) = (p[0] - cx, p[1] - cy);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    sxx /= n;
    syy /= n;
    sxy /= n;
    if !(sxx.is_finite() && syy.is_finite() && sxy.is_finite()) {
        return None;
    }
    let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    // The two eigenvalues of the covariance, whose ratio is the elongation.
    let mean = f64::midpoint(sxx, syy);
    let diff = (((sxx - syy) / 2.0).powi(2) + sxy * sxy).sqrt();
    let (major, minor) = (mean + diff, mean - diff);
    if major <= 0.0 {
        return None;
    }
    if minor <= 0.0 {
        return Some((angle.to_degrees(), f64::INFINITY));
    }
    Some((angle.to_degrees(), (major / minor).sqrt()))
}
