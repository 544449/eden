//! The prop fade decision's tests.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "fixture texel indices"
)]
#![allow(clippy::float_cmp, reason = "exact where the client is exact")]
#![allow(clippy::indexing_slicing, reason = "fixtures index chunks they built")]

use super::{
    CameraSegment, FadeState, FoliageModelDef, FoliageOccluder, FoliageZone, PropOccluder,
    mesh_triangles, model_def_top, posed_triangles, ray_hits, segment_circle,
    skeleton_cylinder_records,
};

/// `1/16` s: the timings land on whole steps.
const DT: f32 = 0.0625;

fn run(state: &mut FadeState, occluding: bool, seconds: f32) {
    let steps = (seconds / DT).round() as usize;
    for _ in 0..steps {
        let _ = state.step(occluding, DT);
    }
}

/// **The fade's timing**: a fully opaque prop that occludes holds 1.5 s (still
/// 255 at 1.4375 s), then reaches 51 within 0.4 s more; released, it holds 0.5
/// s, comes back to 255 within 0.2 s and latches, so the next occlusion waits
/// 1.5 s again; an occlusion during the release hold fades again as soon as the
/// timer is back at 0. Fails on the hold taken as 0.5 s from opaque
/// (GWToolbox's text), the rates or the latch lost.
#[test]
fn the_fade_holds_fades_and_latches_as_the_client() {
    let mut s = FadeState::default();
    assert_eq!(s.gate(), 255);
    run(&mut s, true, 1.4375);
    assert_eq!(s.gate(), 255, "1.5 s latch from opaque");
    run(&mut s, true, 0.0625);
    assert_eq!((s.timer, s.gate()), (0.0, 255), "the timer ran out");
    run(&mut s, true, 0.4375);
    assert_eq!(s.gate(), 51, "0.2 at 2/s");
    // Released: 0.5 s hold, then 4/s.
    run(&mut s, false, 0.5);
    assert_eq!(s.gate(), 51, "the hold");
    run(&mut s, false, 0.25);
    assert_eq!((s.gate(), s.timer), (255, 1.5), "back up and latched");
    run(&mut s, true, 1.4375);
    assert_eq!(s.gate(), 255, "the latch holds the next occlusion");
    // A fresh fade, released for 0.25 s (timer 0.25), occluded again: the
    // timer counts back to 0 first, then it fades.
    let mut s = FadeState::default();
    run(&mut s, true, 2.0);
    run(&mut s, false, 0.25);
    assert_eq!(s.gate(), 51);
    run(&mut s, true, 0.25);
    assert_eq!(s.timer, 0.0);
    let before = s.opacity;
    let _ = s.step(true, DT);
    assert_eq!(s.opacity, before, "already at the floor");
    // Not occluding (a cinematic, a gated model): back to 1.
    run(&mut s, false, 1.0);
    assert_eq!(s.gate(), 255);
}

/// The client's float-to-unsigned rounds: 0.2 → 51, and a half step goes up.
#[test]
fn the_gate_rounds() {
    let gate = |opacity| {
        FadeState {
            opacity,
            timer: 0.0,
        }
        .gate()
    };
    assert_eq!(gate(0.2), 51);
    assert_eq!(gate(100.5 / 255.0), 101);
    assert_eq!(gate(100.4 / 255.0), 100);
}

/// **The model gates**: `top` must be above 36 (strict); a model with
/// `model_flags & 0x40` never fades. Fails on: `>=`, or the flag ignored.
#[test]
fn only_tall_fade_capable_models_are_tested() {
    let cylinder = |top| eden_assets::model::collision::BoundingCylinder {
        radius: 50.0,
        top,
        bottom: 0.0,
    };
    assert!(!PropOccluder::of(cylinder(36.0), None).tested());
    assert!(PropOccluder::of(cylinder(36.5), None).tested());
    assert!(PropOccluder::of(cylinder(400.0), Some(0x3)).tested());
    assert!(!PropOccluder::of(cylinder(400.0), Some(0x40)).tested());
}

/// **The XY circle**: through, short of and past the circle; the radius is the
/// caller's (unscaled). Fails on a missed circle passed, or the strict `t1 < 1`
/// end lost.
#[test]
fn the_segment_meets_the_circle_as_the_client() {
    let p = [0.0, 0.0];
    let d = [100.0, 0.0];
    assert!(segment_circle([50.0, 0.0], 10.0, p, d), "through");
    assert!(segment_circle([50.0, 9.0], 10.0, p, d), "grazing inside");
    assert!(!segment_circle([50.0, 11.0], 10.0, p, d), "beside");
    assert!(!segment_circle([150.0, 0.0], 10.0, p, d), "past the end");
    assert!(segment_circle([0.0, 0.0], 10.0, p, d), "around the eye");
    // A ×2 instance whose doubled radius would reach: the unscaled one does
    // not.
    assert!(!segment_circle([50.0, 15.0], 10.0, p, d));
    assert!(segment_circle([50.0, 15.0], 20.0, p, d));
    assert!(
        !segment_circle([50.0, 0.0], 10.0, p, [0.0, 0.0]),
        "no segment"
    );
}

/// A quad in the plane `x = at` across the ray, front face to the eye (or
/// its back with `back`).
fn quad(at: f32, back: bool) -> Vec<[[f32; 3]; 3]> {
    let (a, b, c, d) = (
        [at, -10.0, -10.0],
        [at, -10.0, 10.0],
        [at, 10.0, 10.0],
        [at, 10.0, -10.0],
    );
    if back {
        vec![[a, c, b], [a, d, c]]
    } else {
        vec![[a, b, c], [a, c, d]]
    }
}

/// **The triangle test**: a quad facing the eye on the segment occludes; its
/// back face does not; one beyond the look-at point does not; one straddling
/// the eye plane does. Fails on: Two-sided, or `len` ignored.
#[test]
fn only_front_faces_on_the_segment_occlude() {
    let seg = CameraSegment::new([0.0, 0.0, 0.0], [100.0, 0.0, 0.0]).expect("a segment");
    let hits = |tris: Vec<[[f32; 3]; 3]>| {
        let mut t = seg.len;
        ray_hits(&seg, tris, &mut t)
    };
    assert!(hits(quad(50.0, false)), "a front face on the segment");
    assert!(!hits(quad(50.0, true)), "its back face");
    assert!(!hits(quad(150.0, false)), "beyond the look-at point");
    let beside: Vec<_> = quad(50.0, false)
        .into_iter()
        .map(|tri| tri.map(|[x, y, z]| [x, y + 25.0, z]))
        .collect();
    assert!(!hits(beside), "a front face beside the ray");
    // Its box spans the ray but the triangle passes above it.
    let near_miss = vec![[[50.0, -10.0, 10.0], [50.0, 10.0, 10.0], [50.0, 10.0, -2.0]]];
    assert!(!hits(near_miss), "a front face whose box spans the ray");
    let straddle = vec![[[-5.0, -10.0, -10.0], [5.0, -10.0, 10.0], [5.0, 10.0, 0.0]]];
    assert!(hits(straddle), "across the eye plane");
    assert!(!hits(Vec::new()));
}

/// The triangles of a `u16` mesh: positions read at the offset, a bad index
/// skipped.
#[test]
fn a_meshs_triangles_are_read_in_index_order() {
    let mut vertices = Vec::new();
    for p in [[1.0_f32, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]] {
        vertices.extend_from_slice(&[0u8; 4]);
        for v in p {
            vertices.extend_from_slice(&v.to_le_bytes());
        }
    }
    let indices: Vec<u8> = [0_u16, 1, 2, 0, 1, 9]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let tris: Vec<_> = mesh_triangles(&vertices, &indices, (16, 4)).collect();
    assert_eq!(
        tris,
        vec![[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]]
    );
}

/// **A posed part occludes where its PALETTE puts it** (`palette[k] · v`): a
/// model-space quad at `x = 0` whose vertices are group 1, slot 1 moving it to
/// `x = 50` on the segment, slot 0 to 1,000 beside it. Group 1 hits; a group
/// past the palette clamps to its last slot (`mesh.vert`) and hits; a geoset
/// with no group field is group 0 and misses. Fails on the group ignored (slot
/// 0 for all), the template's own positions tested, or the row order
/// transposed.
#[test]
fn a_posed_part_is_tested_under_its_palette() {
    let shift = |x: f32, y: f32| [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, 0.0]];
    let palette = [shift(0.0, 1000.0), shift(50.0, 0.0)];
    let mesh = |group: u32| {
        let mut vertices = Vec::new();
        for [_, b, c] in [
            [0.0_f32, -10.0, -10.0],
            [0.0, -10.0, 10.0],
            [0.0, 10.0, 10.0],
            [0.0, 10.0, -10.0],
        ] {
            for v in [0.0_f32, b, c] {
                vertices.extend_from_slice(&v.to_le_bytes());
            }
            vertices.extend_from_slice(&group.to_le_bytes());
        }
        vertices
    };
    let indices: Vec<u8> = [0_u16, 1, 2, 0, 2, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let seg = CameraSegment::new([0.0, 0.0, 0.0], [100.0, 0.0, 0.0]).expect("a segment");
    let hits = |vertices: &[u8], group_at| {
        let mut t = seg.len;
        let hit = ray_hits(
            &seg,
            posed_triangles((vertices, &indices), (16, 0, group_at), &palette),
            &mut t,
        );
        (hit, t)
    };
    let (hit, t) = hits(&mesh(1), Some(12));
    assert!(hit && (t - 50.0).abs() < 1e-3, "group 1 at x = 50: {t}");
    assert!(hits(&mesh(7), Some(12)).0, "clamped to the last slot");
    assert!(
        !hits(&mesh(1), None).0,
        "no group field: slot 0, beside the ray"
    );
    assert!(
        posed_triangles((&mesh(1), &indices), (16, 0, Some(12)), &[])
            .next()
            .is_none(),
        "no palette, no triangles"
    );
}

// The prop fade step.

/// A runtime-form `0x0FA1` chunk: the `0x58`-byte header (version `0x26`,
/// count at `+0x14`), then `{kind, radius, top, bottom}` per record.
fn skeleton(records: &[(u32, f32, f32)]) -> Vec<u8> {
    let mut chunk = vec![0_u8; eden_assets::model::SKELETON_HEADER_LEN];
    chunk[..4].copy_from_slice(&eden_assets::model::SKELETON_VERSION.to_le_bytes());
    let count = u32::try_from(records.len()).expect("a small fixture");
    chunk[0x14..0x18].copy_from_slice(&count.to_le_bytes());
    for &(kind, radius, top) in records {
        chunk.extend_from_slice(&kind.to_le_bytes());
        chunk.extend_from_slice(&radius.to_le_bytes());
        chunk.extend_from_slice(&top.to_le_bytes());
        chunk.extend_from_slice(&0.0_f32.to_le_bytes());
    }
    chunk
}

/// A tall, fade-capable plant's model def (one kind-1 cylinder of radius 5,
/// top 120) placed by a layer of radius `radius` at `mip`.
fn plant(radius: f32, mip: u32) -> FoliageOccluder {
    let records = skeleton_cylinder_records(&skeleton(&[(1, 5.0, 120.0)]));
    FoliageOccluder {
        radius,
        mip,
        model: FoliageModelDef::of(records, Some(0)),
    }
}

/// **The never-fade bit is bit 6 alone**: `0xBF` (every other bit) is tested, `0x40`
/// never fades. **Fails if** the gate reads the whole flags word (`0xBF` refused).
#[test]
fn the_never_fade_bit_is_bit_six_alone() {
    let records = || skeleton_cylinder_records(&skeleton(&[(1, 5.0, 120.0)]));
    let with = |flags| FoliageOccluder {
        radius: 30.0,
        mip: 3,
        model: FoliageModelDef::of(records(), flags),
    };
    assert!(with(Some(0xBF)).tested(), "every bit but 0x40");
    assert!(with(None).tested(), "flags unread: 0");
    assert!(!with(Some(0x40)).tested(), "never fades");
    assert!(!with(Some(0xFFFF_FFFF)).tested());
}

/// **No collision data: top 0, never tested.** A skeleton with no cylinder
/// record (and a malformed one: too short, or a count its records overrun)
/// gives the loaded model no top. **Fails if** the top is the props' slot-0
/// `bounding_cylinders`, whose no-record default is `(36, 72, 0)`: 72 > 36 and
/// the plant would be tested.
#[test]
fn a_plant_with_no_collision_data_is_never_tested() {
    let none = skeleton(&[]);
    assert!(skeleton_cylinder_records(&none).is_empty(), "no records");
    let occ = FoliageOccluder {
        radius: 30.0,
        mip: 4,
        model: FoliageModelDef::of(skeleton_cylinder_records(&none), Some(0)),
    };
    assert_eq!(occ.model.top, 0.0);
    assert!(!occ.tested());
    let props_slot0 = eden_assets::model::collision::bounding_cylinders(&none)
        .expect("a valid empty skeleton")[0];
    assert!(props_slot0.top > 36.0, "the props' default would test it");
    // Malformed: short of the count word, and a count past the records.
    assert!(
        skeleton_cylinder_records(&none[..0x10]).is_empty(),
        "a short skeleton"
    );
    let mut overrun = skeleton(&[(1, 5.0, 120.0)]);
    overrun[0x14..0x18].copy_from_slice(&3_u32.to_le_bytes());
    assert!(
        skeleton_cylinder_records(&overrun).is_empty(),
        "all or none"
    );
    assert!(skeleton_cylinder_records(&[]).is_empty(), "no bytes");
}

/// **The model top's walk**: the last kind-1's top, else the first non-zero kind-0's;
/// other kinds skipped. Read through the chunk reader for the first case. **Fails if**
/// it is the first record's top (the props' slot 0): the first case gives 80, the
/// kind-2 case 99.
#[test]
fn the_model_top_walks_the_cylinder_records() {
    let read = skeleton_cylinder_records(&skeleton(&[(0, 9.0, 80.0), (1, 5.0, 50.0)]));
    assert_eq!(read, vec![(0, 80.0), (1, 50.0)]);
    assert_eq!(model_def_top(read), 50.0, "kind 1 overwrites");
    assert_eq!(
        model_def_top([(1, 50.0), (0, 80.0)]),
        50.0,
        "kind 0 only fills a 0"
    );
    assert_eq!(
        model_def_top([(0, 0.0), (0, 80.0)]),
        80.0,
        "a zero top is refilled"
    );
    assert_eq!(model_def_top([(2, 99.0)]), 0.0, "kind 2 is not read");
    assert_eq!(
        model_def_top([(0, 30.0), (0, 80.0)]),
        30.0,
        "the first kind 0"
    );
    assert_eq!(
        model_def_top([(1, 70.0), (1, 40.0)]),
        40.0,
        "the last kind 1"
    );
    assert_eq!(model_def_top([]), 0.0);
}

/// **Only mip 2..4, taller than 36, are tested** (`lvl <= 1` → opacity 1
/// inside the start; `lvl ≥ 2` is a layer radius of 19.2 or more,
/// `ZoneLayer::mip`). **Fails if** mip 1 is tested (`>= 1`), or the top gate
/// is `>=`.
#[test]
fn only_mip_two_and_up_are_tested() {
    assert!(!plant(19.1, 1).tested(), "mip 1");
    assert!(plant(19.2, 2).tested(), "mip 2");
    let at = |top| FoliageOccluder {
        radius: 30.0,
        mip: 2,
        model: FoliageModelDef { top, never: false },
    };
    assert!(!at(36.0).tested(), "strict");
    assert!(at(36.5).tested());
    let (start, end) = (13_592.0, 14_592.0);
    assert_eq!(FoliageZone::of(100.0, (start, end), 1), FoliageZone::Opaque);
    assert_eq!(FoliageZone::of(100.0, (start, end), 2), FoliageZone::Inside);
}

/// **The foliage machine's two guards**: an opaque plant past its hold
/// keeps its timer (no latch to 1.5), and an occluded plant already at or
/// under the floor (a ramp value) stays there; otherwise the props' timing.
/// **Fails if** `step_foliage` is the props' `step` (the timer latches to
/// 1.5; 0.1 jumps to 0.2).
#[test]
fn the_foliage_machine_keeps_the_clients_guards() {
    let mut s = FadeState {
        opacity: 1.0,
        timer: 0.5,
    };
    assert_eq!(s.step_foliage(false, DT), None);
    assert_eq!(s.timer, 0.5, "no latch at 1.0");
    let mut props = s;
    let _ = props.step(false, DT);
    assert_eq!(
        props.timer, 1.5,
        "the props' machine latches, unlike the foliage one"
    );

    let mut s = FadeState {
        opacity: 0.1,
        timer: 0.0,
    };
    assert_eq!(s.step_foliage(true, DT), None);
    assert_eq!(s.opacity, 0.1, "under the floor: unchanged");

    // From creation (opacity 1, timer 1.5): the props' timings.
    let run_foliage = |s: &mut FadeState, occluding, seconds: f32| {
        for _ in 0..(seconds / DT).round() as usize {
            let _ = s.step_foliage(occluding, DT);
        }
    };
    let mut s = FadeState::default();
    run_foliage(&mut s, true, 1.5);
    assert_eq!((s.timer, s.gate()), (0.0, 255), "1.5 s hold");
    run_foliage(&mut s, true, 0.4375);
    assert_eq!(s.gate(), 51, "0.2 at 2/s");
    run_foliage(&mut s, false, 0.5);
    assert_eq!(s.gate(), 51, "the hold");
    run_foliage(&mut s, false, 0.25);
    assert_eq!((s.gate(), s.timer), (255, 1.5), "back up and latched");
}

/// **The occlusion machine runs only inside the fade start**: on the
/// distance ramp the state takes the ramp and the parts stay at 1 (the
/// renderer's ramp is the whole opacity), the test is not asked and the
/// timer is kept; at `start` exactly and inside it the machine runs; beyond
/// the keep radius nothing runs; mip 1 inside the start is opaque. **Fails
/// if** the machine also runs on the ramp (the test asked, the timer moved),
/// or the ramp is not written into the state.
#[test]
fn the_foliage_occlusion_runs_only_inside_the_start() {
    let (start, end) = (13_592.0_f32, 14_592.0_f32);
    let zone = |d: f32, mip| FoliageZone::of(d * d, (start, end), mip);
    let asked = std::cell::Cell::new(false);
    let occluding = || {
        asked.set(true);
        true
    };

    let mut s = FadeState::default();
    let FoliageZone::Ramp(ramp) = zone(start + 100.0, 2) else {
        panic!("on the ramp");
    };
    assert!((ramp - 0.9).abs() < 1e-3, "{ramp}");
    assert_eq!(
        s.step_foliage_frame(zone(start + 100.0, 2), occluding, DT),
        Some(1.0)
    );
    assert!(!asked.get(), "the test is not asked on the ramp");
    assert_eq!(
        (s.opacity, s.timer),
        (ramp, 1.5),
        "the ramp, the timer kept"
    );

    assert_eq!(zone(start, 2), FoliageZone::Inside, "start² < d² is strict");
    let mut s = FadeState::default();
    let mut last = None;
    for _ in 0..32 {
        last = s.step_foliage_frame(zone(start - 100.0, 2), occluding, DT);
    }
    assert!(asked.get());
    assert_eq!(last, Some(51.0 / 255.0), "2 s occluded inside the start");

    let before = s;
    assert_eq!(
        s.step_foliage_frame(zone(end, 2), || true, DT),
        None,
        "beyond"
    );
    assert_eq!(s, before, "not animated: the state kept");
    assert_eq!(
        FoliageZone::of(f32::NAN, (start, end), 2),
        FoliageZone::Beyond,
        "NaN is not animated"
    );

    let mut s = FadeState {
        opacity: 0.5,
        timer: 0.0,
    };
    assert_eq!(s.step_foliage_frame(zone(100.0, 1), || true, DT), Some(1.0));
    assert_eq!(s.opacity, 1.0, "mip 1 inside the start: 1");
}
