#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "fixtures; the compared values are exact"
)]

use eden_assets::model::cloth_record::{ClothObstacle, ClothRecord, ObstacleKind};

use super::{ClothSim, IDENTITY, PaletteRows, vertex_palette};

/// A bone matrix that only translates, so a wrong frame lands off target.
const BONE: PaletteRows = [
    [1.0, 0.0, 0.0, 10.0],
    [0.0, 1.0, 0.0, 20.0],
    [0.0, 0.0, 1.0, 30.0],
];

/// The client cloth's push factor for a particle `d2` squared units from the
/// centre of a radius-`r` obstacle: one Newton step toward the surface.
fn push(r: f32, d2: f32) -> f32 {
    r / ((r * r + d2) / (r + r) + super::EPS)
}

fn obstacle(kind: ObstacleKind, a: [f32; 3], b: [f32; 3], radius: f32) -> ClothObstacle {
    ClothObstacle {
        kind,
        bone: 3,
        a,
        b,
        radius,
    }
}

fn close(got: [f32; 3], want: [f32; 3]) {
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 1e-5, "{got:?} vs {want:?}");
    }
}

/// A two-particle pendulum: vertex 0 locked to group 0 at the origin,
/// vertex 1 free one unit along `+x`, one constraint of length 1.
fn pendulum() -> ClothRecord {
    ClothRecord {
        material_index: 0,
        flags: 0,
        scale: 1.0,
        rigidness: 8,
        transforms: vec![1],
        table_b: vec![0],
        groups: vec![0],
        lock_count: 1,
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
        uvs: vec![[0.0; 2]; 2],
        uv_sets: 1,
        indices: vec![0, 1, 1],
        obstacles: Vec::new(),
        soft_locks: vec![0.0],
        constraints: vec![(0, 1, 1.0)],
        lod: None,
    }
}

/// [`pendulum`] with a third vertex the LOD 1 drops, rebuilt as
/// `0.25 * v0 + 0.75 * v1`.
fn reduced_pendulum() -> ClothRecord {
    let mut r = pendulum();
    r.positions.push([0.75, 0.0, 0.0]);
    r.uvs.push([0.0; 2]);
    r.soft_locks.push(0.0);
    r.indices = vec![0, 1, 2];
    r.constraints.push((1, 2, 0.25));
    r.lod = Some(Box::new(eden_assets::model::cloth_record::ClothLod {
        vertex_count: 2,
        indices: vec![0, 1, 1],
        constraints: vec![(0, 1, 1.0)],
        transitions: vec![([0.25, 0.75, 0.0], [0, 1, 0])],
    }));
    r
}

/// **Cloth LOD 1 simulates the reduced prefix; back at LOD 0 the dropped
/// vertex is rebuilt from the barycentric table in both steps (no velocity),
/// `w0 * a + w1 * b + w2 * c` in `f32`** (the client's change of LOD); the part
/// palette keeps one row per vertex. A record without a LOD 1 stays at 0.
/// Fails on a rebuild from the rest pose instead of the simulated prefix, or a
/// previous step left stale (the vertex jumps).
#[test]
fn cloth_lod_1_runs_the_prefix_and_rebuilds_on_return() {
    let record = reduced_pendulum();
    let mut sim = ClothSim::new(&record);
    sim.set_lod(&record, 1);
    assert_eq!((sim.lod(), sim.cur.len(), sim.prev.len()), (1, 2, 2));
    for _ in 0..30 {
        sim.advance(&record, (1.0 / 30.0, [0.0; 3]), &[IDENTITY], &|_| None);
    }
    assert_eq!(sim.output(&record, &[IDENTITY]).len(), 2);
    assert_eq!(sim.part_palette(&record, &[IDENTITY]).len(), 3);
    let [a, b] = [sim.cur[0], sim.cur[1]];
    sim.set_lod(&record, 0);
    let want: [f32; 3] = std::array::from_fn(|k| 0.25 * a[k] + 0.75 * b[k] + 0.0 * a[k]);
    assert_eq!((sim.cur[2], sim.prev[2]), (want, want));
    assert_eq!(sim.lod(), 0);
    let mut plain = ClothSim::new(&pendulum());
    plain.set_lod(&pendulum(), 1);
    assert_eq!(plain.lod(), 0, "no LOD 1 in the record");
}

/// **A locked vertex naming a group past the palette takes the last matrix.**
/// Fails if the raw rest position is returned (model space: a strip to the
/// map's origin).
#[test]
fn an_out_of_range_lock_takes_the_last_palette_entry() {
    let mut record = pendulum();
    record.groups = vec![5];
    let sim = ClothSim::new(&record);
    let moved = [
        [1.0, 0.0, 0.0, 100.0],
        [0.0, 1.0, 0.0, 200.0],
        [0.0, 0.0, 1.0, 300.0],
    ];
    let out = sim.output(&record, &[moved]);
    close(out[0].0, [100.0, 200.0, 300.0]);
}

/// **The free particle falls on `+Z` (the game's down) and the constraint holds
/// it near its rest length; the locked one stays on its group.** Fails on
/// gravity on `-Z`, a lock not re-stamped (both particles fall) or no
/// relaxation (the free one falls unbounded).
#[test]
fn a_pendulum_swings_down_on_its_lock() {
    let record = pendulum();
    let mut sim = ClothSim::new(&record);
    for _ in 0..60 {
        sim.advance(&record, (1.0 / 30.0, [0.0; 3]), &[IDENTITY], &|_| None);
    }
    let out = sim.output(&record, &[IDENTITY]);
    let (locked, free) = (out[0].0, out[1].0);
    assert_eq!(locked, [0.0, 0.0, 0.0]);
    assert!(free[2] > 0.5, "it fell: {free:?}");
    let len = (free[0] * free[0] + free[1] * free[1] + free[2] * free[2]).sqrt();
    assert!((len - 1.0).abs() < 0.1, "the constraint holds: {len}");
}

/// A frame whose anchor is scaled to 0 (a bone hidden by scale) holds the
/// cloth rigid, and the next frame at scale 1 simulates on: every position
/// stays finite, at the first frame and after. **Fails if** the zero scale is
/// stored (the rest lengths go to 0, then `0 * inf` = NaN for good).
#[test]
fn a_zero_scale_anchor_frame_leaves_the_cloth_finite() {
    const ZERO: PaletteRows = [[0.0; 4]; 3];
    let record = pendulum();
    for first in [IDENTITY, ZERO] {
        let mut sim = ClothSim::new(&record);
        let frames = [first, ZERO, IDENTITY, IDENTITY, IDENTITY];
        for anchor in frames {
            sim.advance(&record, (1.0 / 30.0, [0.0; 3]), &[anchor], &|_| None);
            let finite = sim.cur.iter().flatten().all(|v| v.is_finite());
            assert!(finite, "first {first:?}: {:?}", sim.cur);
        }
        let edges_finite = sim
            .edges
            .iter()
            .flatten()
            .all(|e| e.2.is_finite() && e.2 > 0.0);
        assert!(edges_finite, "the rest lengths survive");
    }
}

/// **A step runs at most once per 1/30 s**: two 10 ms frames do not step
/// the second time. Fails on a step every frame.
#[test]
fn the_step_is_fixed_at_thirty_hertz() {
    let record = pendulum();
    let mut sim = ClothSim::new(&record);
    sim.advance(&record, (0.01, [0.0; 3]), &[IDENTITY], &|_| None);
    let first = sim.cur.clone();
    sim.advance(&record, (0.01, [0.0; 3]), &[IDENTITY], &|_| None);
    assert_eq!(sim.cur, first);
}

/// **The vertex palette carries each rest vertex to its output, turning
/// its rest normal to the output one.** Fails if the rotation is applied after
/// the translation (the vertex lands off its output).
#[test]
fn the_vertex_palette_places_each_vertex() {
    let rest = [[1.0, 2.0, 3.0]];
    let rows = vertex_palette(
        &rest,
        &[[0.0, 0.0, 1.0]],
        &[([5.0, 5.0, 5.0], [1.0, 0.0, 0.0])],
    );
    let m = rows[0];
    let p = super::point(&m, rest[0]);
    for (a, b) in p.iter().zip([5.0, 5.0, 5.0]) {
        assert!((a - b).abs() < 1e-5, "{p:?}");
    }
    let n = super::direction(&m, [0.0, 0.0, 1.0]);
    assert!((n[0] - 1.0).abs() < 1e-5, "{n:?}");
}

/// **A sphere pushes a free particle out along its own offset, a locked one
/// and one outside stay.** The particle is 1.5 from the centre of a radius-2
/// sphere, off every axis (`0.9, 1.2`), and 1.5² = 2.25 lies between `r`
/// and `r²`; the sphere rides bone 3's matrix. Fails on `d2 < r` for `d2 < r *
/// r` (no push), the push along an axis, the bone matrix ignored or the locked
/// prefix collided. The expected point is the client's push factor on literals.
#[test]
fn a_sphere_pushes_a_particle_out_along_its_offset() {
    let mut sim = ClothSim::new(&pendulum());
    let inside = [11.9, 23.2, 33.0];
    let outside = [11.0, 24.5, 33.0];
    sim.cur = vec![inside, inside, outside];
    let o = obstacle(ObstacleKind::Sphere, [1.0, 2.0, 3.0], [0.0; 3], 2.0);
    sim.collide(&BONE, &o, 1);
    assert_eq!(sim.cur[0], inside, "the locked prefix is not collided");
    let k = push(2.0, 2.25);
    close(sim.cur[1], [11.0 + 0.9 * k, 22.0 + 1.2 * k, 33.0]);
    assert!(k > 1.0, "outward: {k}");
    assert_eq!(sim.cur[2], outside);
}

/// **A capsule pushes a particle out radially at its own height along the
/// axis, and leaves one behind its start (`t < 0`) alone.** The axis is
/// `b = (0, 0, 3)`, not unit length; the particle sits 2 along it and 1.5
/// off it on `x` and `y`. Fails on an axis not normalised (the height scaled by
/// 3), the radial push replaced by the sphere's, or `t < 0` not skipped.
#[test]
fn a_capsule_pushes_a_particle_out_radially() {
    let mut sim = ClothSim::new(&pendulum());
    let beside = [10.9, 21.2, 32.0];
    let behind = [10.9, 21.2, 29.0];
    sim.cur = vec![[0.0; 3], beside, behind];
    let o = obstacle(ObstacleKind::Capsule, [0.0; 3], [0.0, 0.0, 3.0], 2.0);
    sim.collide(&BONE, &o, 1);
    let k = push(2.0, 2.25);
    close(sim.cur[1], [10.0 + 0.9 * k, 20.0 + 1.2 * k, 32.0]);
    assert_eq!(sim.cur[2], behind);
}

/// **A plane lifts a particle behind it onto it along its normal, and
/// leaves one in front alone.** The normal is `b = (3, 4, 0)` (unit
/// `(0.6, 0.8, 0)`), the plane passes through `(1, 1, 0)` in the bone's
/// space. Fails on a normal not normalised, the particle snapped along an axis,
/// or the inequality reversed.
#[test]
fn a_plane_lifts_a_particle_onto_it_along_its_normal() {
    let mut sim = ClothSim::new(&pendulum());
    let behind = [10.0, 20.0, 35.0];
    let front = [20.0, 30.0, 35.0];
    sim.cur = vec![[0.0; 3], behind, front];
    let o = obstacle(ObstacleKind::Plane, [1.0, 1.0, 0.0], [3.0, 4.0, 0.0], 0.0);
    sim.collide(&BONE, &o, 1);
    // The plane's offset is `(11, 21, 30) . n = 23.4`; the particle's 22.
    close(sim.cur[1], [10.0 + 0.6 * 1.4, 20.0 + 0.8 * 1.4, 35.0]);
    assert_eq!(sim.cur[2], front);
}

/// **A zero scale holds the piece rigid, never NaN.** The cloth animate divides
/// the wind by the scale unguarded (0/0 in the client); Eden keeps the rest
/// pose on the skin. Fails if the guard is dropped (NaN positions), or the held
/// pose is integrated or left off the anchor.
#[test]
fn a_zero_scale_holds_the_cloth_rigid() {
    let mut record = pendulum();
    record.scale = 0.0;
    let mut sim = ClothSim::new(&record);
    for _ in 0..3 {
        sim.advance(&record, (1.0 / 30.0, [0.0; 3]), &[IDENTITY], &|_| None);
    }
    assert_eq!(sim.cur, record.positions);
    assert_eq!(sim.prev, record.positions);
}

#[test]
fn a_step_pushes_a_free_particle_out_of_a_sphere() {
    let mut record = pendulum();
    record.scale = f32::MIN_POSITIVE;
    record.constraints.clear();
    record.positions[1] = [0.9, 1.2, 0.0];
    record.obstacles = vec![obstacle(ObstacleKind::Sphere, [0.0; 3], [0.0; 3], 2.0)];
    let mut sim = ClothSim::new(&record);
    sim.advance(&record, (1.0 / 30.0, [0.0; 3]), &[IDENTITY], &|bone| {
        (bone == 3).then_some(IDENTITY)
    });
    let p = sim.cur[1];
    let d = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    assert!(
        (1.99..=2.0 + 1e-5).contains(&d),
        "out to the surface: {p:?} at {d}"
    );
    assert!(
        (p[1] / p[0] - 1.2 / 0.9).abs() < 1e-4,
        "along its offset: {p:?}"
    );
}

/// **A piece not due reads no palette** (`ClothSim::due`): over uneven
/// frame times, a sim given an empty palette whenever it is not due ends
/// bit-equal to one given the moving anchor every frame, its first step the
/// reseed. Fails if `due` says no on a frame that steps (the empty palette
/// skips that step) or yes on one that does not.
#[test]
fn a_piece_not_due_ends_the_same_without_its_palette() {
    let record = pendulum();
    let mut every = ClothSim::new(&record);
    let mut when_due = ClothSim::new(&record);
    let dts = [
        0.0,
        0.007,
        0.0,
        0.016,
        0.004,
        0.05,
        0.0001,
        0.011,
        0.033_333_33,
        0.02,
        0.0,
        0.09,
        0.005,
        0.013,
    ];
    let mut steps = 0_usize;
    for (frame, dt) in (0_u8..).zip(dts) {
        let x = f32::from(frame) * 0.3;
        let anchor = [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        every.advance(&record, (dt, [0.5, 0.0, 0.0]), &[anchor], &|_| None);
        let palette: &[PaletteRows] = if when_due.due(dt) {
            steps += 1;
            &[anchor]
        } else {
            &[]
        };
        when_due.advance(&record, (dt, [0.5, 0.0, 0.0]), palette, &|_| None);
    }
    assert!(
        (2..dts.len()).contains(&steps),
        "some frames step, some do not"
    );
    let bits = |sim: &ClothSim| {
        let points = sim
            .cur
            .iter()
            .chain(&sim.prev)
            .flatten()
            .map(|v| v.to_bits());
        points
            .chain([sim.accum.to_bits(), sim.scale.to_bits()])
            .collect::<Vec<_>>()
    };
    assert_eq!(bits(&every), bits(&when_due));
    assert_eq!(every.reseed, when_due.reseed);
}
