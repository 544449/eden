//! Ground cells: instances gathered, culled and counted.

use super::super::placeholder::{PLACEHOLDER_MAX, PLACEHOLDER_MIN, placeholder_prism};
use super::super::types::{PartAppearance, PartGeometry, Subject};
use super::super::{DepthAttachment, Scene, Transform};
use super::{QUAD_HALF, framing, inked_fraction, load_quad, quad_at, quad_scene};
use crate::gpu_tests::device_or_skip;
use crate::light::{PART_COLOURS, rig_uniform};
use crate::offscreen::OffscreenTarget;

/// Two subjects are held separately, both draw, and framing selects between
/// them.
///
/// Fails on a `Scene` that keeps one bounding box for everything, so `frame_on`
/// has nothing to select between; a `load` that merges the two subjects boxes;
/// a framing selection that draws only the selected subject; a fallback that
/// draws nothing when the named subject is empty.
///
/// The placeholder prism framed at the origin, plus a copy of it loaded 50,000
/// units along `+x` with its box moved with it -- far outside the framed view.
/// Fails on: Culling removed (culled 0, recorded 2); the box ignored in favour
/// of the mesh's own local bounds (the copy would be kept, its vertices being
/// at the origin); a test that culls on-screen parts (recorded 0, and nothing
/// inks).
#[test]
fn a_part_outside_the_view_is_culled_and_one_inside_is_drawn() {
    let Some(device) = device_or_skip("scene frustum culling") else {
        return;
    };
    let extent = [128, 128];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    scene.load_placeholder().expect("the placeholder uploads");
    let (desc, vertices, indices) = placeholder_prism();
    let shift = |v: [f32; 3]| [v[0] + 50_000.0, v[1], v[2]];
    scene
        .load(
            Subject::Environment,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: shift(PLACEHOLDER_MIN),
                max: shift(PLACEHOLDER_MAX),
            },
            Transform::from_rows([
                [1.0, 0.0, 0.0, 50_000.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ]),
            PartAppearance {
                base_colour: PART_COLOURS[0],
                atlas: None,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the far part uploads");
    scene.frame_on(Some(Subject::Character));
    assert!(
        inked_fraction(&target, &mut scene, extent) > 0.0,
        "the framed placeholder must still draw"
    );
    let stats = scene.last_record_stats();
    assert_eq!(
        (stats.culled, stats.recorded),
        (1, 1),
        "the far part is culled and the framed one recorded: {stats:?}"
    );
}

#[test]
fn the_frustum_test_keeps_what_is_in_view_and_drops_what_is_not() {
    // Eye at the origin looking along +y, game up -Z, 60 degrees, square.
    let cam = crate::camera::camera(
        [0.0, 0.0, 0.0],
        [0.0, 100.0, 0.0],
        [0.0, 0.0, -1.0],
        std::f32::consts::FRAC_PI_3,
        1.0,
        1.0,
        48_000.0,
    )
    .expect("a camera");
    let m = cam.to_col_major_array();
    let at = |c: [f32; 3], r: f32| {
        super::super::record::outside_frustum(
            &m,
            [c[0] - r, c[1] - r, c[2] - r],
            [c[0] + r, c[1] + r, c[2] + r],
        )
    };
    assert!(!at([0.0, 100.0, 0.0], 1.0), "dead ahead");
    assert!(at([0.0, -100.0, 0.0], 1.0), "behind the eye");
    assert!(at([-1_000.0, 100.0, 0.0], 1.0), "far off to the side");
    assert!(at([0.0, 100.0, 1_000.0], 1.0), "far below");
    // Tan(30 deg) * 100 = 57.7: a box centred at x = 60 with radius 5
    // straddles the side plane and must be kept.
    assert!(!at([60.0, 100.0, 0.0], 5.0), "straddling the edge");
    assert!(!at([0.0, 0.0, 0.0], 10.0), "around the eye");
}

/// A box's centre's ground cell, as `PlaceCells::of` keys it (1024 units).
fn cell_key((lo, hi): super::super::Bounds) -> [f32; 2] {
    [0, 1].map(|k| (lo[k].midpoint(hi[k]) / 1024.0).floor())
}

/// **Every placement of an instanced part comes out of exactly one ground
/// cell, grouped by its centre's 1024-unit cell, in load order inside a cell,
/// and the cell box is its members' union** (`scene/cells.rs` module doc:
/// "a cell it refuses holds no member the member test would keep" rests on
/// the union). Covers a centre exactly on a cell edge (1024 -> cell 1), just
/// below 0 (cell -1), a later load returning to cell 0, and a NaN box (placed
/// once, in a cell of its own).
#[test]
fn every_instanced_placement_comes_out_of_exactly_one_ground_cell() {
    let Some((_target, mut scene)) = quad_scene("ground cells") else {
        return;
    };
    let part = load_quad(&mut scene, Subject::Props, (10.0, 10.0), PART_COLOURS[0]);
    let spots = [
        (100.0, 100.0),
        (1000.0, 5.0),
        (1024.0, 5.0),
        (-0.5, 3.0),
        (-1024.0, -2048.0),
        (5000.0, -5000.0),
        (200.0, 300.0),
    ];
    for (x, y) in spots {
        let (transform, (min, max)) = quad_at(x, y);
        assert!(scene.add_instance(part, transform, min, max));
    }
    let nan = ([f32::NAN; 3], [f32::NAN; 3]);
    assert!(scene.add_instance(part, Transform::IDENTITY, nan.0, nan.1));

    let held = &scene.parts[0];
    let cells = std::cell::RefCell::new(Vec::<super::super::Bounds>::new());
    let members: Vec<(usize, super::super::Bounds)> = held
        .places_in(
            |bounds| {
                cells.borrow_mut().push(bounds);
                true
            },
            |_| panic!("nothing is refused"),
        )
        .map(|(_, bounds)| (cells.borrow().len() - 1, bounds))
        .collect();
    let cells = cells.into_inner();

    // Exactly once each: the part itself, the seven spots, the NaN box.
    let mut expected: Vec<u32> = std::iter::once((10.0, 10.0))
        .chain(spots)
        .map(|(x, y)| quad_at(x, y).1.0[0].to_bits())
        .chain(std::iter::once(f32::NAN.to_bits()))
        .collect();
    let mut got: Vec<u32> = members.iter().map(|(_, b)| b.0[0].to_bits()).collect();
    expected.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, expected, "each placement once");

    // (0,0) x4, (1,0), (-1,0), (-1,-2), (4,-5), NaN: six cells.
    assert_eq!(cells.len(), 6, "one test per occupied cell: {cells:?}");
    for (index, cell) in cells.iter().enumerate() {
        let inside: Vec<super::super::Bounds> = members
            .iter()
            .filter(|(at, _)| *at == index)
            .map(|(_, b)| *b)
            .collect();
        assert!(!inside.is_empty(), "cell {index} has members");
        let key = cell_key(inside[0]);
        if key[0].is_nan() {
            assert_eq!(inside.len(), 1, "the NaN box is alone in its cell");
            continue;
        }
        for member in &inside {
            assert_eq!(cell_key(*member), key, "one cell key per cell");
        }
        let union = inside.iter().skip(1).fold(inside[0], |(lo, hi), (a, b)| {
            (
                std::array::from_fn(|k| lo[k].min(a[k])),
                std::array::from_fn(|k| hi[k].max(b[k])),
            )
        });
        assert_eq!(*cell, union, "cell {index}'s box is its members' union");
    }
    let mut keys: Vec<[f32; 2]> = cells
        .iter()
        .enumerate()
        .filter_map(|(index, _)| members.iter().find(|(at, _)| *at == index))
        .map(|(_, b)| cell_key(*b))
        .filter(|key| !key[0].is_nan())
        .collect();
    keys.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    keys.dedup();
    assert_eq!(keys.len(), 5, "no cell key twice");
    let origin: Vec<f32> = members
        .iter()
        .filter(|(_, b)| cell_key(*b) == [0.0, 0.0])
        .map(|(_, b)| b.0[0] + QUAD_HALF)
        .collect();
    assert_eq!(
        origin,
        [10.0, 100.0, 1000.0, 200.0],
        "load order inside a cell"
    );
}

/// **A part without instances yields its own placement and never asks
/// `keep_cell`** (`places_in` doc: "its own placement, untested").
#[test]
fn a_part_without_instances_yields_itself_untested() {
    let Some((_target, mut scene)) = quad_scene("a part without cells") else {
        return;
    };
    let _ = load_quad(
        &mut scene,
        Subject::Props,
        (3000.0, 3000.0),
        PART_COLOURS[1],
    );
    let mut asked = 0_usize;
    let own: Vec<super::super::Bounds> = scene.parts[0]
        .places_in(
            |_| {
                asked += 1;
                false
            },
            |_| {},
        )
        .map(|(_, b)| b)
        .collect();
    assert_eq!(own, [quad_at(3000.0, 3000.0).1]);
    assert_eq!(asked, 0, "a part without instances is not cell-tested");
}

/// **A refused cell is reported with its member count and yields none of
/// them** (`places_in`'s `refused`); the rest still come out once each, and
/// a placement added after a walk is in the next walk (`add_instance` drops
/// the cells).
#[test]
fn a_refused_cell_reports_its_members_and_yields_none_of_them() {
    let Some((_target, mut scene)) = quad_scene("refused cells") else {
        return;
    };
    let part = load_quad(&mut scene, Subject::Props, (10.0, 10.0), PART_COLOURS[0]);
    for (x, y) in [(100.0, 100.0), (1500.0, 0.0), (1600.0, 50.0), (-700.0, 0.0)] {
        let (transform, (min, max)) = quad_at(x, y);
        assert!(scene.add_instance(part, transform, min, max));
    }
    let east = |(lo, _): super::super::Bounds| lo[0] < 1024.0;
    let walk = |scene: &Scene| {
        let mut refused = Vec::new();
        let kept: Vec<f32> = scene.parts[0]
            .places_in(east, |count| refused.push(count))
            .map(|(_, b)| b.0[0] + QUAD_HALF)
            .collect();
        (kept, refused)
    };
    let (kept, refused) = walk(&scene);
    assert_eq!(refused, [2], "cell (1, 0) holds two placements");
    let mut kept = kept;
    kept.sort_by(f32::total_cmp);
    assert_eq!(kept, [-700.0, 10.0, 100.0]);

    let (transform, (min, max)) = quad_at(1700.0, 0.0);
    assert!(scene.add_instance(part, transform, min, max));
    let (_, refused) = walk(&scene);
    assert_eq!(refused, [3], "the new placement joins its cell");
}

/// **`keep_reaches` never refuses a cell holding a member `within_keep`
/// keeps** (`scene/cells.rs` module doc), over a fixed
/// pseudo-random sweep of eyes, radii, cells and member boxes inside them,
/// including members whose centre sits exactly at the radius (strict `<` on
/// both sides) and a cell the eye stands in. No radius: always reaches.
#[test]
fn keep_reaches_never_refuses_a_cell_holding_a_kept_member() {
    use super::super::{cells::keep_reaches, record::within_keep};
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1_u64 << 24) as f32
    };
    let mut kept_members = 0_usize;
    for _ in 0..20_000 {
        let lo = [next() * 4000.0 - 2000.0, next() * 4000.0 - 2000.0, -50.0];
        let size = [next() * 1024.0, next() * 1024.0];
        let hi = [lo[0] + size[0], lo[1] + size[1], 0.0];
        let a = [lo[0] + next() * size[0], lo[1] + next() * size[1]];
        let b = [lo[0] + next() * size[0], lo[1] + next() * size[1]];
        let member = (
            [a[0].min(b[0]), a[1].min(b[1]), -50.0],
            [a[0].max(b[0]), a[1].max(b[1]), 0.0],
        );
        let eye = [next() * 6000.0 - 3000.0, next() * 6000.0 - 3000.0, -100.0];
        let radius = next() * 3000.0;
        if within_keep(eye, Some(radius), member) {
            kept_members += 1;
            assert!(
                keep_reaches(eye, Some(radius), (lo, hi)),
                "eye {eye:?} radius {radius} member {member:?} cell {:?}",
                (lo, hi)
            );
        }
        assert!(keep_reaches(eye, None, (lo, hi)));
    }
    assert!(
        kept_members > 1000,
        "the sweep keeps members: {kept_members}"
    );

    // The radius exactly at a member centre on the cell's near edge: neither
    // keeps (strict), a hair more: both do.
    let cell = ([100.0, -50.0, -10.0], [600.0, 50.0, 0.0]);
    let member = ([100.0, -10.0, -10.0], [100.0, 10.0, 0.0]);
    let eye = [0.0, 0.0, 0.0];
    assert!(!within_keep(eye, Some(100.0), member));
    assert!(!keep_reaches(eye, Some(100.0), cell));
    assert!(within_keep(eye, Some(100.01), member));
    assert!(keep_reaches(eye, Some(100.01), cell));
    // The eye inside the cell: any positive radius reaches it.
    assert!(keep_reaches([300.0, 0.0, -500.0], Some(0.001), cell));
}

/// **`places_near` keeps every placement `within_keep` keeps** while walking
/// only the cell columns near the eye: over a spread of placements across many
/// columns (one exactly on a column edge, one a hair inside the radius) and
/// several eyes and radii, the members it yields that pass `within_keep` are
/// exactly those `places_in` yields that pass it, and with no radius it walks
/// every cell. Fails on a column window one cell too narrow, or the cells out
/// of column order.
#[test]
fn places_near_keeps_every_member_within_keep() {
    use super::super::record::within_keep;
    let Some((_target, mut scene)) = quad_scene("cell columns") else {
        return;
    };
    let part = load_quad(&mut scene, Subject::Props, (10.0, 10.0), PART_COLOURS[0]);
    let mut spots: Vec<(f32, f32)> = (-12..=12)
        .flat_map(|i| [(i as f32 * 700.0, 30.0), (i as f32 * 700.0 + 350.0, -900.0)])
        .collect();
    spots.extend([(1024.0, 0.0), (2047.9, 5.0), (-3072.0, 100.0)]);
    for &(x, y) in &spots {
        let (transform, (min, max)) = quad_at(x, y);
        assert!(scene.add_instance(part, transform, min, max));
    }
    let held = &scene.parts[0];
    let bits = |it: &mut dyn Iterator<Item = super::super::casters::CasterPlace>, eye, r| {
        let mut v: Vec<u32> = it
            .filter(|&(_, b)| within_keep(eye, r, b))
            .map(|(_, b)| b.0[0].to_bits())
            .collect();
        v.sort_unstable();
        v
    };
    let mut compared = 0_usize;
    for eye_x in [-5000.0_f32, -1024.0, 0.0, 1023.9, 2048.0, 4321.0] {
        for radius in [1.0_f32, 500.0, 1024.0, 2600.0, 9000.0] {
            let eye = [eye_x, 0.0, -100.0];
            let r = Some(radius);
            let all = bits(&mut held.places_in(|_| true, |_| {}), eye, r);
            let near = bits(&mut held.places_near(eye, r, |_| true), eye, r);
            assert_eq!(near, all, "eye x {eye_x} radius {radius}");
            compared += all.len();
        }
    }
    assert!(compared > 50, "the sweep keeps members: {compared}");
    let every = held.places_in(|_| true, |_| {}).count();
    assert_eq!(held.places_near([0.0; 3], None, |_| true).count(), every);
}

/// **The chunked gathers return each part's own verdicts in part order**: over
/// 576 single quads (more than two worker chunks), keep radii of none and
/// several sizes, several eyes and two cascade boxes, `shadow_casters_split`
/// returns exactly the parts `within_keep` and inside some box, in part order,
/// and counts every other part as left out; and `gather_casters` returns the
/// same parts for the camera's same test, and in one walk for the camera and
/// the boxes marks each with who takes it. Fails on: Chunks concatenated out of
/// order, a chunk's count dropped, a part gathered twice or lost at a chunk
/// edge, or marked for another's.
#[test]
fn the_chunked_gathers_keep_and_count_as_the_part_tests() {
    use super::super::record::within_keep;
    use crate::shadow::caster::{IN_VIEW, SunWalk, ViewWalk, box_bit};
    use crate::shadow::uniform::ShadowFrame;
    let Some((_target, mut scene)) = quad_scene("chunked gathers") else {
        return;
    };
    let mut n = 0_usize;
    for i in -12_i32..12 {
        for j in -12_i32..12 {
            let (x, y) = (i as f32 * 410.0 + 13.0, j as f32 * 395.0 - 7.0);
            let part = load_quad(&mut scene, Subject::Props, (x, y), PART_COLOURS[0]);
            let radius = match (i + j).rem_euclid(4) {
                0 => None,
                1 => Some(900.0),
                2 => Some(2500.0),
                _ => Some(5000.0),
            };
            assert!(scene.set_keep_radius(part, radius));
            n += 1;
        }
    }
    assert!(
        n > 2 * super::super::casters::GATHER_CHUNK,
        "more than two chunks"
    );
    let frame = |origin: [f32; 3], radius: f32| ShadowFrame {
        view_proj: [[0.0; 4]; 4],
        origin,
        radius,
        texel_world: 1.0,
        axes: [[0.8, 0.6, 0.0], [-0.6, 0.8, 0.0], [0.0, 0.0, 1.0]],
        depth: [-3000.0, 3000.0],
        pancake: false,
        seen: None,
    };
    let frames = [
        frame([500.0, -300.0, 0.0], 1500.0),
        frame([-2500.0, 2200.0, 0.0], 3000.0),
    ];
    let bits = |b: super::super::Bounds| [b.0[0].to_bits(), b.0[1].to_bits()];
    let mut compared = 0_usize;
    for eye in [
        [0.0_f32, 0.0, -100.0],
        [-4000.0, 3000.0, 0.0],
        [5800.0, -5800.0, 0.0],
    ] {
        let seen = |(min, max): super::super::Bounds| frames.iter().any(|f| f.overlaps(min, max));
        let expected: Vec<[u32; 2]> = scene
            .caster_parts()
            .filter(|part| within_keep(eye, part.keep_radius, part.bounds) && seen(part.bounds))
            .map(|part| bits(part.bounds))
            .collect();
        let (casters, culled) = scene.shadow_casters_split(&frames, (Some(eye), None), false);
        let got: Vec<[u32; 2]> = casters.iter().map(|c| bits(c.bounds)).collect();
        assert_eq!(got, expected, "split, eye {eye:?}");
        assert_eq!(
            culled,
            [u32::try_from(n - expected.len()).expect("small"), 0],
            "eye {eye:?}"
        );
        let view = |seen| ViewWalk {
            posed_only: false,
            seen,
        };
        let posed = scene.gather_casters(Some(eye), Some(view(&seen)), None);
        let got: Vec<[u32; 2]> = posed.casters.iter().map(|c| bits(c.bounds)).collect();
        assert_eq!(got, expected, "in view, eye {eye:?}");
        // One walk for both: who takes each is what two walks gathered.
        let right = |(min, _): super::super::Bounds| min[0] > 0.0;
        let sun = SunWalk {
            posed_only: false,
            frames: &frames,
            agents: None,
        };
        let both = scene.gather_casters(Some(eye), Some(view(&right)), Some(sun));
        assert_eq!(both.culled, culled, "eye {eye:?}");
        let taken = |bit: u8| -> Vec<[u32; 2]> {
            let all = both.casters.iter().zip(&both.takers);
            all.filter(|(_, takers)| *takers & bit != 0)
                .map(|(c, _)| bits(c.bounds))
                .collect()
        };
        let alone = |keeps: &dyn Fn(super::super::Bounds) -> bool| -> Vec<[u32; 2]> {
            let parts = scene.caster_parts();
            parts
                .filter(|part| within_keep(eye, part.keep_radius, part.bounds))
                .map(|part| part.bounds)
                .filter(|&bounds| keeps(bounds))
                .map(bits)
                .collect()
        };
        assert_eq!(taken(IN_VIEW), alone(&right), "the camera's, eye {eye:?}");
        for (c, frame) in frames.iter().enumerate() {
            let boxed = alone(&|(min, max)| frame.overlaps(min, max));
            assert_eq!(taken(box_bit(c)), boxed, "box {c}, eye {eye:?}");
        }
        assert!(both.takers.iter().all(|&takers| takers != 0));
        compared += expected.len();
    }
    assert!(compared > 20, "the sweep keeps parts: {compared}");
}

/// **`places_in_near` yields the members `within_keep` keeps in `places_in`'s
/// order and counts the same left-out members**, as the shadow gathers use
/// them: the cell test `keep_reaches`, every refused or skipped cell's members
/// told to `refused`, each yielded member failing `within_keep` counted once.
/// Over placements spread across columns AND rows and several eyes and radii,
/// both walks give the same kept list (in order) and the same count; with no
/// eye it walks every cell. Fails on a window one column or row too narrow, the
/// cells out of column order, or a skipped cell's members left uncounted.
#[test]
fn places_in_near_keeps_and_counts_as_places_in() {
    use super::super::{cells::keep_reaches, record::within_keep};
    let Some((_target, mut scene)) = quad_scene("cell windows") else {
        return;
    };
    let part = load_quad(&mut scene, Subject::Props, (10.0, 10.0), PART_COLOURS[0]);
    let mut spots: Vec<(f32, f32)> = (-9..=9)
        .flat_map(|i| (-6..=6).map(move |j| (i as f32 * 900.0 + 37.0, j as f32 * 1100.0 - 15.0)))
        .collect();
    spots.extend([(1024.0, 1024.0), (2047.9, -2048.0), (-3072.0, 3071.9)]);
    for &(x, y) in &spots {
        let (transform, (min, max)) = quad_at(x, y);
        assert!(scene.add_instance(part, transform, min, max));
    }
    // (kept boxes in walk order, members counted as left out)
    let walk = |it: &mut dyn Iterator<Item = super::super::casters::CasterPlace>,
                refused: &std::cell::Cell<usize>,
                eye,
                r| {
        let kept: Vec<[u32; 2]> = it
            .filter(|&(_, b)| {
                let keep = within_keep(eye, r, b);
                if !keep {
                    refused.set(refused.get() + 1);
                }
                keep
            })
            .map(|(_, b)| [b.0[0].to_bits(), b.0[1].to_bits()])
            .collect();
        (kept, refused.get())
    };
    let mut compared = 0_usize;
    let mut skipped_some = false;
    for eye in [
        [-5000.0_f32, 2000.0, -100.0],
        [0.0, 0.0, 0.0],
        [1023.9, -4321.0, 5.0],
        [4321.0, 6000.0, 0.0],
    ] {
        for radius in [1.0_f32, 500.0, 1024.0, 2600.0, 9000.0] {
            let r = Some(radius);
            assert!(scene.set_keep_radius(part, r));
            let held = &scene.parts[0];
            let (a, b) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
            let all_walked = std::cell::Cell::new(0_usize);
            let all = walk(
                &mut held.places_in(
                    |c| {
                        all_walked.set(all_walked.get() + 1);
                        keep_reaches(eye, r, c)
                    },
                    |n| a.set(a.get() + n),
                ),
                &a,
                eye,
                r,
            );
            let near_walked = std::cell::Cell::new(0_usize);
            let near = walk(
                &mut held.places_in_near(
                    Some(eye),
                    |c| {
                        near_walked.set(near_walked.get() + 1);
                        keep_reaches(eye, r, c)
                    },
                    |n| b.set(b.get() + n),
                ),
                &b,
                eye,
                r,
            );
            assert_eq!(near, all, "eye {eye:?} radius {radius}");
            assert_eq!(all.1 + all.0.len(), spots.len() + 1, "every placement once");
            skipped_some |= near_walked.get() < all_walked.get();
            compared += all.0.len();
        }
    }
    assert!(compared > 50, "the sweep keeps members: {compared}");
    assert!(skipped_some, "the window skipped cells somewhere");
    let held = &scene.parts[0];
    let every = held.places_in(|_| true, |_| {}).count();
    assert_eq!(held.places_in_near(None, |_| true, |_| {}).count(), every);
}

/// **A cell judged whole passes every member it holds**: over a pseudo-random
/// sweep of view-projections, eyes, radii, cells and member boxes inside them,
/// `inside_frustum(cell)` implies the member is not `outside_frustum`, and
/// `all_within_keep(cell)` implies `within_keep(member)` (the walk skips the
/// member tests of a whole cell). Fails on a corner taken on the wrong side, or
/// the keep measured to the cell's nearest point.
#[test]
fn a_whole_cell_passes_every_member() {
    use super::super::record::{all_within_keep, inside_frustum, outside_frustum, within_keep};
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1_u64 << 24) as f32
    };
    let (mut whole_frustum, mut whole_keep) = (0_usize, 0_usize);
    for _ in 0..20_000 {
        let view_proj: [f32; 16] = std::array::from_fn(|_| next() * 2.0 - 1.0);
        let lo = [
            next() * 400.0 - 200.0,
            next() * 400.0 - 200.0,
            next() * 40.0 - 20.0,
        ];
        let size = [next() * 100.0, next() * 100.0, next() * 20.0];
        let hi = [lo[0] + size[0], lo[1] + size[1], lo[2] + size[2]];
        let pick = |k: usize, t: f32| lo[k] + t * size[k];
        let (a, b) = (
            [0, 1, 2].map(|k| pick(k, next())),
            [0, 1, 2].map(|k| pick(k, next())),
        );
        let member = (
            [0, 1, 2].map(|k| a[k].min(b[k])),
            [0, 1, 2].map(|k| a[k].max(b[k])),
        );
        if inside_frustum(&view_proj, lo, hi) {
            whole_frustum += 1;
            assert!(
                !outside_frustum(&view_proj, member.0, member.1),
                "{view_proj:?} {lo:?} {hi:?} {member:?}"
            );
        }
        let eye = [next() * 600.0 - 300.0, next() * 600.0 - 300.0, 0.0];
        let radius = Some(next() * 500.0);
        if all_within_keep(eye, radius, (lo, hi)) {
            whole_keep += 1;
            assert!(
                within_keep(eye, radius, member),
                "{eye:?} {radius:?} {lo:?} {hi:?} {member:?}"
            );
        }
    }
    assert!(
        whole_frustum > 100 && whole_keep > 100,
        "{whole_frustum} {whole_keep}"
    );
}
