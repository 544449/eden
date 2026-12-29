use super::{
    CubeFace, DEFAULT_IDLE_FRAMES, FACE_COUNT, Fade, PROBE_FADE_SECONDS, Plan, Reason, Schedule,
    face_camera, probe_draws_part, probe_position,
};

// ---- The faces ------------------------------------------------------

/// What `textureLod(samplerCube, dir)` reads: the layer, and `s`, `t` in
/// that layer (`t` = 0 is row 0). Written from the Vulkan specification's
/// cube map face selection table, not from [`CubeFace`]:
///
/// | major axis | layer | sc | tc | rc |
/// |---|---|---|---|---|
/// | +rx | 0 | −rz | −ry | rx |
/// | −rx | 1 | +rz | −ry | rx |
/// | +ry | 2 | +rx | +rz | ry |
/// | −ry | 3 | +rx | −rz | ry |
/// | +rz | 4 | +rx | −ry | rz |
/// | −rz | 5 | −rx | −ry | rz |
///
/// `s = (sc / |rc| + 1) / 2`, `t = (tc / |rc| + 1) / 2`. The fixtures
/// below have a strict major axis, so ties do not arise.
fn vk_cube_select(d: [f32; 3]) -> (u32, f32, f32) {
    let [x, y, z] = d;
    let (layer, sc, tc, rc) = if x.abs() >= y.abs() && x.abs() >= z.abs() {
        if x > 0.0 {
            (0, -z, -y, x)
        } else {
            (1, z, -y, x)
        }
    } else if y.abs() >= z.abs() {
        if y > 0.0 { (2, x, z, y) } else { (3, x, -z, y) }
    } else if z > 0.0 {
        (4, x, -y, z)
    } else {
        (5, -x, -y, z)
    };
    (
        layer,
        f32::midpoint(sc / rc.abs(), 1.0),
        f32::midpoint(tc / rc.abs(), 1.0),
    )
}

/// The handedness and roll: a world direction inside face `k`, projected
/// through face `k`'s camera, lands at the `(s, t)` the sampler reads for
/// it. Fixture: off-axis offsets of unequal size and opposite sign on the
/// two minor axes, so each of the square's seven other symmetries (a
/// mirror, a transpose, a 90° or 180° turn) moves the point; an eye away
/// from the origin, so the eye offset is exercised.
#[test]
fn each_face_draws_where_the_cube_sampler_reads() {
    let eye = [1234.5, -678.25, -85.0];
    for face in CubeFace::ALL {
        let cam = face_camera(face, eye, super::PROBE_FAR).expect("a finite eye gives a camera");
        let vp = cam.view_projection();
        let major = face.forward();
        for (a, b) in [(0.3, -0.6), (-0.45, 0.2)] {
            // The two minor axes, in increasing index order, take a, b.
            let mut d = major;
            let mut minor = d.iter_mut().filter(|c| **c == 0.0);
            if let Some(c) = minor.next() {
                *c = a;
            }
            if let Some(c) = minor.next() {
                *c = b;
            }
            let (layer, s, t) = vk_cube_select(d);
            assert_eq!(layer, face.layer(), "{face:?} {d:?} selects its own face");

            let [ex, ey, ez] = eye;
            let [dx, dy, dz] = d;
            let p = [ex + 100.0 * dx, ey + 100.0 * dy, ez + 100.0 * dz, 1.0];
            let [cx, cy, _, cw] = vp.mul_vec4(p);
            assert!(cw > 0.0, "{face:?} {d:?} in front");
            let (ds, dt) = (f32::midpoint(cx / cw, 1.0), f32::midpoint(cy / cw, 1.0));
            assert!(
                (ds - s).abs() < 1e-4 && (dt - t).abs() < 1e-4,
                "{face:?} {d:?}: drawn at ({ds}, {dt}), sampled at ({s}, {t})"
            );
        }
    }
}

// ---- Placement ------------------------------------------------------

/// Fixture: three distinct, non-zero components, so a swapped axis or
/// the height added the wrong way shows.
#[test]
fn the_probe_sits_head_height_above_the_anchor_up_being_minus_z() {
    assert_eq!(
        probe_position([1234.5, -678.25, 40.0]),
        Some([1234.5, -678.25, -85.0])
    );
    assert_eq!(probe_position([0.0, f32::NAN, 0.0]), None);

    let mut s = Schedule::default();
    let p = s.plan(MAP, [f32::INFINITY, 0.0, 0.0], DEFAULT_IDLE_FRAMES);
    assert_eq!((p.faces, p.reason), (NONE, Reason::NotFinite));
    let p = s.plan(MAP, A, DEFAULT_IDLE_FRAMES);
    assert_eq!(
        p.reason,
        Reason::FirstCapture,
        "a non-finite frame changes nothing"
    );
}

// ---- The schedule ---------------------------------------------------

const MAP: u32 = 7;
const OTHER_MAP: u32 = 8;
/// The anchor the tests start at; exact in `f32` under every offset used.
const A: [f32; 3] = [500.0, -250.0, 40.0];
/// A full capture: every face but +Z (the skipped down face).
const FULL: [bool; FACE_COUNT] = [true, true, true, true, false, true];
const NONE: [bool; FACE_COUNT] = [false; FACE_COUNT];

fn only(face: CubeFace) -> [bool; FACE_COUNT] {
    let mut faces = NONE;
    if let Some(flag) = faces.get_mut(face.index()) {
        *flag = true;
    }
    faces
}

fn at(dx: f32, dy: f32, dz: f32) -> [f32; 3] {
    let [x, y, z] = A;
    [x + dx, y + dy, z + dz]
}

/// One frame: plan, draw, record every face drawn.
fn frame(s: &mut Schedule, map: u32, anchor: [f32; 3], idle: u32) -> Plan {
    let p = s.plan(map, anchor, idle);
    for face in p.drawn() {
        s.captured(face, p.eye);
    }
    p
}

/// A schedule after its first full capture at [`A`].
fn ready() -> Schedule {
    let mut s = Schedule::default();
    let p = frame(&mut s, MAP, A, DEFAULT_IDLE_FRAMES);
    assert_eq!((p.faces, p.reason), (FULL, Reason::FirstCapture));
    s
}

/// Fixture: the same map and eye every frame, so neither a map change, a
/// teleport nor a move can explain a full plan; only the missing captures
/// can.
#[test]
fn the_first_frame_draws_a_full_capture_until_all_five_are_recorded() {
    let mut s = Schedule::default();
    let p = s.plan(MAP, A, DEFAULT_IDLE_FRAMES);
    assert_eq!((p.faces, p.reason), (FULL, Reason::FirstCapture));
    assert_eq!(Some(p.eye), probe_position(A));

    // Nothing recorded (the draws did not happen): all six again.
    let p = s.plan(MAP, A, DEFAULT_IDLE_FRAMES);
    assert_eq!(
        (p.faces, p.reason),
        (FULL, Reason::FirstCapture),
        "unrecorded"
    );

    // Five recorded, +Z among them and -Z not: still a full capture.
    for face in CubeFace::ALL.into_iter().take(5) {
        s.captured(face, p.eye);
    }
    let p = s.plan(MAP, A, DEFAULT_IDLE_FRAMES);
    assert_eq!(
        (p.faces, p.reason),
        (FULL, Reason::FirstCapture),
        "-Z missing"
    );

    s.captured(CubeFace::NegZ, p.eye);
    let p = s.plan(MAP, A, DEFAULT_IDLE_FRAMES);
    assert_eq!(
        (p.faces, p.reason),
        (NONE, Reason::StandingStill),
        "complete"
    );
}

/// Fixture: the eye does not move, so only the map id explains the plan.
#[test]
fn a_map_change_draws_a_full_capture() {
    let mut s = ready();
    for _ in 0..3 {
        let p = frame(&mut s, MAP, A, DEFAULT_IDLE_FRAMES);
        assert_eq!(p.reason, Reason::StandingStill);
    }
    let p = frame(&mut s, OTHER_MAP, A, DEFAULT_IDLE_FRAMES);
    assert_eq!((p.faces, p.reason), (FULL, Reason::MapChange));
    let p = frame(&mut s, OTHER_MAP, A, DEFAULT_IDLE_FRAMES);
    assert_eq!((p.faces, p.reason), (NONE, Reason::StandingStill));
}

/// Fixture: a move of exactly the threshold (not a teleport; the
/// comparison is strict), one just over it (a teleport), then a steady
/// walk whose total from the last full capture passes the threshold while
/// no single frame does (not a teleport: moving, one face every second
/// frame).
#[test]
fn a_teleport_is_a_move_over_1000_in_one_frame_and_draws_a_full_capture() {
    let mut s = ready();
    let p = frame(&mut s, MAP, at(1000.0, 0.0, 0.0), DEFAULT_IDLE_FRAMES);
    assert_eq!(
        (p.faces, p.reason),
        (only(CubeFace::PosX), Reason::Moving),
        "exactly 1000"
    );

    let p = frame(&mut s, MAP, at(1000.0, 1001.0, 0.0), DEFAULT_IDLE_FRAMES);
    assert_eq!((p.faces, p.reason), (FULL, Reason::Teleport), "1001");

    let mut reasons = Vec::new();
    for step in 1..=2_u8 {
        let walked = 600.0 * f32::from(step);
        let p = frame(
            &mut s,
            MAP,
            at(1000.0 + walked, 1001.0, 0.0),
            DEFAULT_IDLE_FRAMES,
        );
        reasons.push(p.reason);
    }
    // The face at exactly 1000 was one frame before the teleport.
    assert_eq!(reasons, [Reason::MoveWait, Reason::Moving], "600 a frame");
}

/// Fixture: thirteen frames of steady movement at 200 a frame (over
/// `PROBE_MOVE_REFRESH`, so every face is stale every frame): a face on
/// every second frame, seven in all, two more than the five drawn faces,
/// so the sequence must cycle through them, pass over +Z, and wrap.
#[test]
fn moving_draws_one_face_every_second_frame_round_robin() {
    let mut s = ready();
    let mut drawn = Vec::new();
    for step in 1..=13_u8 {
        let p = frame(
            &mut s,
            MAP,
            at(200.0 * f32::from(step), 0.0, 0.0),
            DEFAULT_IDLE_FRAMES,
        );
        let (count, reason) = if step % 2 == 1 {
            (1, Reason::Moving)
        } else {
            (0, Reason::MoveWait)
        };
        assert_eq!(
            (p.drawn().count(), p.reason),
            (count, reason),
            "frame {step}"
        );
        drawn.extend(p.drawn());
    }
    assert_eq!(
        drawn,
        [
            CubeFace::PosX,
            CubeFace::NegX,
            CubeFace::PosY,
            CubeFace::NegY,
            CubeFace::NegZ,
            CubeFace::PosX,
            CubeFace::NegX,
        ]
    );
}

/// Fixture: two idle cycles at the default (the face advances between
/// them); then 20 still frames, a move of 200 and its catch-up (five faces
/// over nine frames), so a counter not reset by the move would fire
/// early; and `idle_frames` 0.
#[test]
fn standing_still_refreshes_one_face_every_idle_frames() {
    let mut s = ready();
    let mut refreshes = Vec::new();
    for n in 1..=60_u32 {
        let p = frame(&mut s, MAP, A, DEFAULT_IDLE_FRAMES);
        if p.reason == Reason::IdleRefresh {
            refreshes.push((n, p.faces));
        } else {
            assert_eq!(
                (p.faces, p.reason),
                (NONE, Reason::StandingStill),
                "frame {n}"
            );
        }
    }
    assert_eq!(
        refreshes,
        [(30, only(CubeFace::PosX)), (60, only(CubeFace::NegX))]
    );

    let mut s = ready();
    for _ in 0..20 {
        assert_eq!(
            frame(&mut s, MAP, A, DEFAULT_IDLE_FRAMES).reason,
            Reason::StandingStill
        );
    }
    let moved = at(200.0, 0.0, 0.0);
    for n in 0..9_u8 {
        let p = frame(&mut s, MAP, moved, DEFAULT_IDLE_FRAMES);
        let want = if n % 2 == 0 {
            (1, Reason::Moving)
        } else {
            (0, Reason::MoveWait)
        };
        assert_eq!((p.drawn().count(), p.reason), want, "catch-up {n}");
    }
    let first_refresh = (1..=40_u32)
        .find(|_| frame(&mut s, MAP, moved, DEFAULT_IDLE_FRAMES).reason == Reason::IdleRefresh);
    assert_eq!(first_refresh, Some(30), "the move restarted the count");

    let mut s = ready();
    for n in 0..200 {
        let p = frame(&mut s, MAP, A, 0);
        assert_eq!(
            (p.faces, p.reason),
            (NONE, Reason::StandingStill),
            "never, frame {n}"
        );
    }
}

/// Fixture: the eye alternates between two points each within 150 of the
/// capture but 199 apart, so a comparison with the previous frame rather
/// than with the capture would read movement; then exactly 150 (still; the
/// comparison is strict); then 151 (moving).
#[test]
fn standing_still_between_refreshes_draws_nothing() {
    let mut s = ready();
    for n in 1..DEFAULT_IDLE_FRAMES {
        let anchor = if n.is_multiple_of(2) {
            at(140.0, 0.0, 0.0)
        } else {
            at(0.0, -100.0, 100.0)
        };
        let p = frame(&mut s, MAP, anchor, DEFAULT_IDLE_FRAMES);
        assert_eq!(
            (p.faces, p.reason),
            (NONE, Reason::StandingStill),
            "jitter frame {n}"
        );
    }
    let mut s = ready();
    let p = frame(&mut s, MAP, at(150.0, 0.0, 0.0), DEFAULT_IDLE_FRAMES);
    assert_eq!(
        (p.faces, p.reason),
        (NONE, Reason::StandingStill),
        "exactly 150"
    );
    let p = frame(&mut s, MAP, at(151.0, 0.0, 0.0), DEFAULT_IDLE_FRAMES);
    assert_eq!((p.drawn().count(), p.reason), (1, Reason::Moving), "151");
}

// ---- The fade ---------------------------------------------------------

/// The shown value of a face that was at 0 when a capture of 1 arrived,
/// stepped by `dts` over a fade of `seconds`: the weights applied as the
/// shader applies them, `mix(shown, 1, w)`.
fn faded(dts: &[f32], seconds: f32) -> Vec<f32> {
    let mut fade = Fade::default();
    fade.captured(CubeFace::PosY, false);
    let mut shown = 0.0_f32;
    dts.iter()
        .map(|&dt| {
            let w = fade.step(dt, seconds)[CubeFace::PosY.layer() as usize];
            shown += (1.0 - shown) * w;
            shown
        })
        .collect()
}

/// Fixture: one second of frames at 30, 144 and an uneven 17/33 ms
/// alternation, over the 0.5 s fade. Frame-rate independence: wherever
/// a frame ends, the shown value is that time over 0.5 (a fade that
/// moved a fixed share a frame, or a fixed weight a frame, would be ahead
/// at 144 and behind at 30). The fade ends exactly on the capture, at
/// 0.5 s, and stays there.
#[test]
fn a_fade_is_linear_in_time_whatever_the_frame_rate() {
    for dts in [
        vec![1.0 / 30.0; 30],
        vec![1.0 / 144.0; 144],
        [0.013_f32, 0.029].repeat(24),
    ] {
        let mut t = 0.0_f32;
        for (shown, dt) in faded(&dts, PROBE_FADE_SECONDS).into_iter().zip(&dts) {
            t += dt;
            let want = (t / PROBE_FADE_SECONDS).min(1.0);
            assert!((shown - want).abs() < 1e-4, "at {t} s: {shown}, not {want}");
            if t > PROBE_FADE_SECONDS + 1e-3 {
                assert_eq!(shown, 1.0, "at {t} s: settled exactly on the capture");
            }
        }
    }
}

/// Fixture: a snapping capture, a fading one and an untouched face in
/// one frame; a zero-length fade; a capture mid-fade (restarts from what
/// is shown, so it takes the full time again); a zero `dt` (no progress).
#[test]
fn a_full_capture_snaps_and_a_refresh_fades() {
    let mut fade = Fade::default();
    fade.captured(CubeFace::PosX, true);
    fade.captured(CubeFace::NegX, false);
    let w = fade.step(0.1, PROBE_FADE_SECONDS);
    assert_eq!(w[CubeFace::PosX.layer() as usize], 1.0, "snap");
    assert!(
        (w[CubeFace::NegX.layer() as usize] - 0.2).abs() < 1e-6,
        "fade: {w:?}"
    );
    assert_eq!(w[CubeFace::PosY.layer() as usize], 0.0, "untouched");
    let w = fade.step(0.1, PROBE_FADE_SECONDS);
    assert_eq!(
        w[CubeFace::PosX.layer() as usize],
        0.0,
        "a snap is one frame"
    );
    assert!(w[CubeFace::NegX.layer() as usize] > 0.0);

    let mut fade = Fade::default();
    fade.captured(CubeFace::NegY, false);
    assert_eq!(
        fade.step(1.0 / 60.0, 0.0)[CubeFace::NegY.layer() as usize],
        1.0,
        "no fade"
    );

    // Restart: 0.3 s in, captured again; 0.4 s later it is still fading.
    let mut fade = Fade::default();
    fade.captured(CubeFace::NegZ, false);
    let _ = fade.step(0.3, PROBE_FADE_SECONDS);
    fade.captured(CubeFace::NegZ, false);
    assert_eq!(
        fade.step(0.0, PROBE_FADE_SECONDS),
        [0.0; FACE_COUNT],
        "dt 0"
    );
    let w = fade.step(0.4, PROBE_FADE_SECONDS)[CubeFace::NegZ.layer() as usize];
    assert!((w - 0.8).abs() < 1e-6, "restarted: {w}");
    assert_eq!(
        fade.step(0.2, PROBE_FADE_SECONDS)[CubeFace::NegZ.layer() as usize],
        1.0
    );
    assert_eq!(
        fade.step(0.2, PROBE_FADE_SECONDS),
        [0.0; FACE_COUNT],
        "settled"
    );

    assert!(Reason::FirstCapture.snaps() && Reason::MapChange.snaps() && Reason::Teleport.snaps());
    assert!(!Reason::Moving.snaps() && !Reason::IdleRefresh.snaps());
}

// ---- Which props a face draws -----------------------------------------

/// Fixture: a box of half-side 10 (sphere radius 17.32, 2 degrees at
/// 992.4) seen from 400 (4.96 degrees, drawn), 980 (drawn) and 1005 (not
/// drawn); a box of sphere radius 1000 whose nearest point is 4900 away
/// (drawn) and 5100 away (not: the cap, though it subtends over 18
/// degrees); and an eye inside a box (drawn).
#[test]
fn a_face_draws_props_that_subtend_two_degrees_within_the_cap() {
    let small = ([-10.0, -10.0, -10.0], [10.0, 10.0, 10.0]);
    assert!(probe_draws_part([400.0, 0.0, 0.0], small), "400");
    assert!(probe_draws_part([980.0, 0.0, 0.0], small), "980");
    assert!(!probe_draws_part([1005.0, 0.0, 0.0], small), "1005");

    let h = 1000.0 / 3.0_f32.sqrt();
    let big = ([-h, -h, -h], [h, h, h]);
    assert!(probe_draws_part([5900.0, 0.0, 0.0], big), "nearest 4900");
    assert!(!probe_draws_part([6100.0, 0.0, 0.0], big), "nearest 5100");

    assert!(probe_draws_part([5.0, 0.0, 0.0], small), "inside");
}
