use super::{
    ControlError, Drag, InputFrame, Orbit, OrbitBasis, PITCH_LIMIT, Tuning, Viewport, cross, dot,
};

/// The game's world up, as the composition root supplies it: `(0, 0, −1)`. A
/// **test** literal, not a module constant: this module names no axis, and
/// putting one in it would be the defect the module docs describe.
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];
/// Game north, `+y`. Yaw `0` therefore puts the eye north of the focus.
const GAME_NORTH: [f32; 3] = [0.0, 1.0, 0.0];

/// Not one of these tests reads an asset byte — every input is a literal — so
/// they are claims about this module's arithmetic and nothing else. Each test's
/// own comment says what defect it fails on.
fn basis() -> OrbitBasis {
    OrbitBasis::new(GAME_UP, GAME_NORTH).expect("The game's up and north are not parallel")
}

/// Any positive distance, for a fixture whose assertion does not read one.
///
/// Named rather than written inline so a reader can tell at the call site
/// that the value carries no meaning. `1.0` also happens to be
/// `Tuning::min_distance`, which is exactly the coincidence that made the
/// bare literal misread as "the distance at the clamp".
const ANY_POSITIVE_DISTANCE: f32 = 1.0;

fn orbit(yaw: f32, pitch: f32, distance: f32) -> Orbit {
    Orbit::new(basis(), [0.0, 0.0, 0.0], yaw, pitch, distance).expect("a finite pose is buildable")
}

fn viewport() -> Viewport {
    Viewport::new(1600.0, 900.0, std::f32::consts::FRAC_PI_3).expect("a usable viewport")
}

fn drag(mode: Drag, delta: [f32; 2]) -> InputFrame {
    InputFrame {
        pointer_delta: delta,
        drag: mode,
        ..InputFrame::default()
    }
}

/// One frame of `input` under the default tuning.
fn step(orbit: &mut Orbit, input: &InputFrame) {
    orbit
        .apply(input, &viewport(), &Tuning::default())
        .expect("a finite step is applicable");
}

fn distance_between(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    dot(d, d).sqrt()
}

// ---- orbit -----------------------------------------------------------

/// A pose another camera computed comes back as the same eye and focus. Fails
/// on a swapped `atan2` argument, a sign on the pitch or a dropped distance
/// each moves the eye.
#[test]
fn an_orbit_from_an_eye_and_a_focus_has_that_eye() {
    const TOLERANCE: f32 = 1e-2;
    let focus = [1000.0, 2000.0, -192.0];
    for eye in [
        [600.0, 2000.0, -350.0],
        [1000.0, 2400.0, -100.0],
        [1300.0, 1700.0, -400.0],
    ] {
        let pose = Orbit::from_eye(basis(), eye, focus).expect("a pose");
        assert!(distance_between(pose.focus(), focus) < TOLERANCE);
        assert!(
            distance_between(pose.eye(), eye) < TOLERANCE,
            "{eye:?} → {:?}",
            pose.eye()
        );
    }
    assert!(
        Orbit::from_eye(basis(), focus, focus).is_err(),
        "eye on the focus"
    );
}

/// Fails on a yaw that does not wrap, an accumulation that drops or doubles a
/// step, and a `sin_cos` used with swapped arguments — all of which leave the
/// eye somewhere else after a full turn.
///
/// It steps 360 times rather than adding `τ` once, because a single add is
/// also passed by a control that ignores its input entirely.
#[test]
fn a_full_turn_of_yaw_returns_the_eye_to_where_it_started() {
    let mut subject = orbit(0.7, 0.3, 500.0);
    let start = subject.eye();
    let tuning = Tuning::default();
    // One degree of yaw per frame, in pointer units.
    let turn = (std::f32::consts::TAU / 360.0) / tuning.orbit_radians_per_pointer_unit;
    for _ in 0..360 {
        step(&mut subject, &drag(Drag::Orbit, [turn, 0.0]));
    }
    let end = subject.eye();
    assert!(
        distance_between(start, end) < 0.5,
        "a full turn moved the eye from {start:?} to {end:?}"
    );
    assert!(
        subject.yaw() >= 0.0 && subject.yaw() < std::f32::consts::TAU,
        "yaw left its documented range: {}",
        subject.yaw()
    );
}

/// **The mirror pin.** Fails on a swapped `sin`/`cos`, a negated
/// `azimuth_quarter`, or a `cross(azimuth_zero, up)` in [`OrbitBasis::new`] —
/// every one of which spins the orbit the other way and would look perfectly
/// plausible on a map.
///
/// The assertion is stated as the module's own definition — yaw `0` is
/// `azimuth_zero`, yaw `π/2` is `azimuth_quarter` — so it pins a **choice**
/// and claims nothing about the game's handedness, which must not be
/// settled by picking one.
#[test]
fn yaw_moves_the_eye_from_the_zero_axis_toward_the_quarter_axis() {
    let quarter = basis().azimuth_quarter();
    // cross((0,0,-1), (0,1,0)) = (1,0,0): with the game's up and north, the
    // quarter axis is east. Stated so a change to `cross`'s argument order
    // is caught here and not only downstream.
    assert!(
        (quarter[0] - 1.0).abs() < 1e-6 && quarter[1].abs() < 1e-6 && quarter[2].abs() < 1e-6,
        "cross(up, north) should be east (1,0,0); got {quarter:?}"
    );
    for (yaw, expected) in [
        (0.0, basis().azimuth_zero()),
        (std::f32::consts::FRAC_PI_2, quarter),
    ] {
        let direction = orbit(yaw, 0.0, 100.0).eye_direction();
        assert!(
            distance_between(direction, expected) < 1e-6,
            "yaw {yaw} put the eye along {direction:?}, want {expected:?}"
        );
    }
}

/// Fails on an orbit drag that also translates — a `focus` written where an
/// angle was meant, or a pan applied on the wrong `Drag` arm.
#[test]
fn orbiting_keeps_the_focus_and_the_distance_fixed() {
    let mut subject = orbit(0.2, -0.4, 800.0);
    step(&mut subject, &drag(Drag::Orbit, [130.0, -70.0]));
    assert!(
        distance_between(subject.focus(), [0.0, 0.0, 0.0]) < 1e-4,
        "the focus moved to {:?}",
        subject.focus()
    );
    assert!(
        (subject.distance() - 800.0).abs() < 1e-3,
        "the distance changed to {}",
        subject.distance()
    );
    assert!(
        (distance_between(subject.eye(), subject.focus()) - 800.0).abs() < 1e-2,
        "the eye is no longer `distance` from the focus"
    );
}

// ---- look ------------------------------------------------------------

/// **The one invariant that makes mouse-look mouse-look, and the one that
/// would silently regress.**
///
/// Fails on any [`Drag::Look`] arm that leaves the focus alone — i.e. that is
/// still an orbit. **A still frame cannot tell the two apart**: both turn the
/// picture, so the defect is invisible in a screenshot and only shows up as the
/// camera swinging around a point tens of thousands of units away. It also
/// catches a focus rewritten with `+distance` instead of `−distance`, which
/// puts the focus behind the eye and mirrors the view.
///
/// The focus is deliberately **not** at the origin — a `focus − eye`
/// arithmetic slip cancels there — and the drag is large enough on both
/// axes to swing the eye a long way if it were free to move.
#[test]
fn a_look_drag_turns_the_view_without_moving_the_eye() {
    let far_from_the_origin = [8_000.0, -12_500.0, -3_200.0];
    let arm = 1_536.0_f32;
    let mut subject = Orbit::new(basis(), far_from_the_origin, 2.4, -0.35, arm)
        .expect("a finite pose is buildable");
    let eye_before = subject.eye();
    let forward_before = subject.view_axes()[2];

    step(&mut subject, &drag(Drag::Look, [220.0, -95.0]));

    let travelled = distance_between(subject.eye(), eye_before);
    assert!(
        travelled < arm * 1e-3,
        "the look drag moved the eye {travelled} units, from {eye_before:?} \
         to {:?} — it is orbiting, not looking",
        subject.eye()
    );
    // ...and it did turn: an eye that stays put while the view also stays
    // put is a dead control, which the assertion above passes.
    let forward_after = subject.view_axes()[2];
    assert!(
        distance_between(forward_before, forward_after) > 0.1,
        "the look drag turned the view by nothing: {forward_before:?}"
    );
    // The arm is the invariant every speed in this module is scaled by, so
    // a look that changes it would silently change how far WASD walks.
    assert!(
        (subject.distance() - arm).abs() < 1e-3,
        "the look drag changed the arm to {}",
        subject.distance()
    );

    // **Positive control.** The identical drag as an `Orbit` must move the eye
    // a long way — otherwise the assertion above could be passing because 220
    // pointer units turn nothing, and the whole test would be vacuous. It is
    // the rejected alternative run beside the chosen one, not a second claim
    // about `Look`.
    let mut turntable = Orbit::new(basis(), far_from_the_origin, 2.4, -0.35, arm)
        .expect("a finite pose is buildable");
    step(&mut turntable, &drag(Drag::Orbit, [220.0, -95.0]));
    let swung = distance_between(turntable.eye(), eye_before);
    assert!(
        swung > arm * 0.5,
        "the control did not reproduce the defect: the same drag as an \
         orbit moved the eye only {swung} units of a {arm}-unit arm"
    );
}

// ---- the pitch clamp -------------------------------------------------

/// Fails on a missing clamp, a clamp on only one side, or a clamp applied
/// before the delta instead of after. Both ends are driven with a delta large
/// enough to pass the pole several times over.
#[test]
fn pitch_is_clamped_short_of_both_poles() {
    for direction in [1.0_f32, -1.0] {
        let mut subject = orbit(0.0, 0.0, 100.0);
        for _ in 0..5 {
            step(
                &mut subject,
                &drag(Drag::Orbit, [0.0, direction * 10_000.0]),
            );
        }
        assert!(
            (subject.pitch() - direction * PITCH_LIMIT).abs() < 1e-6,
            "pitch settled at {} rather than at the {direction:+} limit",
            subject.pitch()
        );
    }
}

/// **This is the test that pins the clamp's REASON rather than its value.**
///
/// [`PITCH_LIMIT`] is placed where the view basis is still well
/// conditioned, `cos(pitch)` being the length of the cross product
/// `look_at` normalises. So the assertion is on that length and on the
/// resulting camera, not on the number 0.01 — a later change to the
/// constant is then checked against the argument for it.
///
/// Fails on a clamp moved to within `1e-6` of the pole (`cos = 1e-6`, roll
/// error ~0.12 rad), or removed altogether, in which case `look_at` fails and
/// there is no camera at all.
#[test]
fn the_pitch_clamp_keeps_the_view_basis_well_conditioned() {
    for pitch in [PITCH_LIMIT, -PITCH_LIMIT] {
        let subject = orbit(1.1, pitch, 400.0);
        let [_right, _up, forward] = subject.view_axes();
        let length = {
            let c = cross(subject.basis().up(), forward);
            dot(c, c).sqrt()
        };
        // The floor the constant was chosen to hold: `cos(PITCH_LIMIT)`.
        assert!(
            length > 0.0099,
            "the view basis is conditioned at {length}, below the 0.0099 \
             floor PITCH_LIMIT was chosen to hold"
        );
        // And the camera it feeds is buildable, which is the half that
        // would fail outright at the pole itself.
        assert!(
            subject.camera(&viewport(), 1.0, 10_000.0).is_ok(),
            "no camera at the clamp, so the clamp is not short enough"
        );
    }
}

// ---- pan -------------------------------------------------------------

/// **The cursor-tracking claim, asserted through the real projection.**
///
/// After dragging by `(dx, dy)` pointer units, the point that *was* at the
/// focus must appear exactly `(dx, dy)` pixels from the centre of the
/// frame — that is what "the world follows the cursor" means, and it is
/// checked by projecting the old focus with the new camera rather than by
/// re-deriving `world_per_pixel`.
///
/// Fails on a wrong `world_per_pixel` (a missing factor of two, `width` where
/// `height` belongs, a half-angle taken twice), and **the sign of either pan
/// axis** — which the perpendicularity test above cannot see.
#[test]
fn a_pan_puts_the_dragged_point_exactly_where_the_cursor_went() {
    let view = viewport();
    let mut subject = orbit(0.35, 0.25, 2_500.0);
    let old_focus = subject.focus();
    let (dx, dy) = (64.0_f32, -40.0_f32);
    step(&mut subject, &drag(Drag::Pan, [dx, dy]));

    let clip = subject
        .camera(&view, 1.0, 100_000.0)
        .expect("the panned pose still builds a camera")
        .view_projection()
        .mul_vec4([old_focus[0], old_focus[1], old_focus[2], 1.0]);
    assert!(
        clip[3] > 0.0,
        "the dragged point ended up behind the camera"
    );
    let ndc = [clip[0] / clip[3], clip[1] / clip[3]];
    // NDC spans -1..1 across the frame, and Vulkan's +Y is down, so a
    // pointer that moved `dy` down puts the point `dy` down: both signs
    // are positive here.
    let want = [2.0 * dx / view.width_px(), 2.0 * dy / view.height_px()];
    assert!(
        (ndc[0] - want[0]).abs() < 1e-4 && (ndc[1] - want[1]).abs() < 1e-4,
        "the dragged point landed at ndc {ndc:?}, want {want:?} — the world \
         did not follow the cursor"
    );
}

/// Fails on a pan in fixed world units per pixel, which is unusable on either
/// the smallest or the largest maps.
#[test]
fn pan_and_fly_scale_with_the_distance() {
    let travel = |distance: f32, input: &InputFrame| {
        let mut subject = orbit(0.4, 0.2, distance);
        step(&mut subject, input);
        distance_between(subject.focus(), [0.0, 0.0, 0.0])
    };
    let pan = drag(Drag::Pan, [50.0, 25.0]);
    let fly = InputFrame {
        fly: [1.0, 0.0, 1.0],
        seconds: 0.25,
        ..InputFrame::default()
    };
    for input in [&pan, &fly] {
        let near = travel(100.0, input);
        let far = travel(1_000.0, input);
        assert!(near > 0.0, "the control did not move the focus");
        assert!(
            (far / near - 10.0).abs() < 1e-3,
            "ten times the distance moved {:.4} times as far, want 10",
            far / near
        );
    }
}

// ---- dolly -----------------------------------------------------------

/// Fails on a dolly that subtracts a step in world units, or one that clamps at
/// zero and then divides by it.
///
/// Ten thousand notches is far past any plausible session, and the point is
/// that the property is **structural**: a positive number divided by a
/// positive factor stays positive at any count.
#[test]
fn zooming_in_can_never_reach_the_focus() {
    let mut subject = orbit(0.0, 0.3, 5_000.0);
    let tuning = Tuning::default();
    let zoom = |notches: f32| InputFrame {
        wheel_notches: notches,
        ..InputFrame::default()
    };
    for _ in 0..10_000 {
        step(&mut subject, &zoom(1.0));
        assert!(
            subject.distance() > 0.0 && subject.distance().is_finite(),
            "the distance reached {}",
            subject.distance()
        );
    }
    assert!(
        (subject.distance() - tuning.min_distance).abs() < 1e-6,
        "the hygiene clamp did not hold the distance at min_distance: {}",
        subject.distance()
    );
    // And the eye is still on the correct side of the focus.
    //
    // **The distance below is arbitrary and inert**, deliberately not
    // `tuning.min_distance`. `eye_direction` is a unit vector and does not
    // read the distance at all, so any positive value builds the same
    // reference — writing the clamp value there would read as "the pose at
    // the limit" and quietly imply this checks something it does not. What
    // is being compared is the yaw/pitch pair surviving 10,000 notches.
    let direction = subject.eye_direction();
    let expected = orbit(0.0, 0.3, ANY_POSITIVE_DISTANCE).eye_direction();
    assert!(
        distance_between(direction, expected) < 1e-6,
        "the eye direction changed while dollying: {direction:?}"
    );
}

/// Fails on a dolly whose two directions are not inverses — a factor applied as
/// `1 - k` in one direction, or a clamp that bites in ordinary use.
#[test]
fn zooming_out_undoes_zooming_in() {
    let mut subject = orbit(0.0, 0.0, 4_000.0);
    for (notches, count) in [(3.0, 7), (-3.0, 7)] {
        for _ in 0..count {
            step(
                &mut subject,
                &InputFrame {
                    wheel_notches: notches,
                    ..InputFrame::default()
                },
            );
        }
    }
    assert!(
        (subject.distance() - 4_000.0).abs() < 1.0,
        "a round trip left the distance at {}",
        subject.distance()
    );
}

// ---- fly -------------------------------------------------------------

/// Flying forward goes where the view looks, pitch included.
///
/// Fails on a `forward` axis flattened into the ground plane and a `forward`
/// taken as `eye_direction` without negating it, which flies backwards.
/// Asserted at several pitches, including the clamp, because **at pitch 0 the
/// two definitions agree exactly** and the defect is invisible there.
#[test]
fn flying_forward_follows_the_view_direction_including_pitch() {
    for pitch in [0.0, 0.4, -0.4, PITCH_LIMIT, -PITCH_LIMIT] {
        let mut subject = orbit(1.3, pitch, 900.0);
        let [_right, _up, forward] = subject.view_axes();
        step(
            &mut subject,
            &InputFrame {
                fly: [0.0, 0.0, 1.0],
                seconds: 0.5,
                ..InputFrame::default()
            },
        );
        let moved = subject.focus();
        let travelled = dot(moved, moved).sqrt();
        assert!(travelled > 1.0, "the fly did not move the focus");
        // The travel is exactly along the view direction: the cosine
        // between them is 1, so a flattened forward (which loses the `up`
        // component) or a negated one both fail.
        let cosine = dot(moved, forward) / travelled;
        assert!(
            (cosine - 1.0).abs() < 1e-5,
            "at pitch {pitch} the focus travelled at cosine {cosine} to the \
             view direction {forward:?}, want 1"
        );
        // ...and at a non-zero pitch it genuinely left the ground plane.
        if pitch.abs() > 0.1 {
            let along_up = dot(moved, subject.basis().up());
            assert!(
                along_up.abs() / travelled > 0.05,
                "at pitch {pitch} the focus stayed in the ground plane"
            );
        }
    }
}

/// **Forward covers the same ground as strafe**,
/// until [`Tuning::fly_forward_max_scale`] caps it.
///
/// Fails on: Forward left unscaled (its horizontal travel is `cos(pitch)` of
/// strafe's, 0.92 at 0.4 rad); the scale applied to strafe too (the ratio stays
/// `cos`); the cap ignored (at the pitch clamp forward would travel ~100× a
/// strafe).
#[test]
fn forward_covers_the_same_ground_as_strafe_until_the_cap() {
    let tuning = Tuning::default();
    let travel = |pitch: f32, fly: [f32; 3]| {
        let mut subject = orbit(1.3, pitch, 900.0);
        step(
            &mut subject,
            &InputFrame {
                fly,
                seconds: 0.5,
                ..InputFrame::default()
            },
        );
        let moved = subject.focus();
        let along_up = dot(moved, subject.basis().up());
        let total = dot(moved, moved).sqrt();
        // Horizontal travel, and total travel.
        ((total * total - along_up * along_up).max(0.0).sqrt(), total)
    };
    for pitch in [0.0, 0.4, -0.4, 1.0] {
        let (strafe, _) = travel(pitch, [1.0, 0.0, 0.0]);
        let (forward, _) = travel(pitch, [0.0, 0.0, 1.0]);
        assert!(
            (forward / strafe - 1.0).abs() < 1e-3,
            "at pitch {pitch} forward covered {forward} of ground against strafe's {strafe}"
        );
    }
    // At the clamp the uncapped factor is ~100; the cap holds total
    // forward travel to `fly_forward_max_scale` strafe steps.
    let (_, strafe) = travel(PITCH_LIMIT, [1.0, 0.0, 0.0]);
    let (_, forward) = travel(PITCH_LIMIT, [0.0, 0.0, 1.0]);
    assert!(
        (forward / strafe - tuning.fly_forward_max_scale).abs() < 1e-3,
        "at the pitch clamp forward travelled {} strafe steps, want the cap {}",
        forward / strafe,
        tuning.fly_forward_max_scale
    );
}

/// Fails on a boost that is applied to the pointer drags or the wheel rather
/// than to `fly` alone, and one applied additively in world units — which would
/// break the property `fly_distance_fraction_per_second` exists for, invisibly,
/// on every map but the one it was tuned on.
#[test]
fn the_fly_boost_multiplies_the_fly_speed_and_nothing_else() {
    let tuning = Tuning::default();
    let travel = |boost: bool| {
        let mut subject = orbit(0.4, 0.2, 700.0);
        step(
            &mut subject,
            &InputFrame {
                fly: [0.0, 0.0, 1.0],
                fly_boost: boost,
                seconds: 0.25,
                ..InputFrame::default()
            },
        );
        distance_between(subject.focus(), [0.0, 0.0, 0.0])
    };
    let plain = travel(false);
    let boosted = travel(true);
    assert!(plain > 0.0, "the unboosted fly did not move the focus");
    assert!(
        (boosted / plain - tuning.fly_boost_multiplier).abs() < 1e-3,
        "the boost multiplied travel by {}, want {}",
        boosted / plain,
        tuning.fly_boost_multiplier
    );

    // **It is a fraction of the arm, boosted or not.** Ten times the arm
    // must move ten times as far, or the boost has smuggled in a
    // world-unit term and the scale-independence is gone.
    let at = |distance: f32| {
        let mut subject = orbit(0.4, 0.2, distance);
        step(
            &mut subject,
            &InputFrame {
                fly: [0.0, 0.0, 1.0],
                fly_boost: true,
                seconds: 0.25,
                ..InputFrame::default()
            },
        );
        distance_between(subject.focus(), [0.0, 0.0, 0.0])
    };
    let ratio = at(1_000.0) / at(100.0);
    assert!(
        (ratio - 10.0).abs() < 1e-3,
        "ten times the arm moved {ratio} times as far while boosted, want 10"
    );

    // And the wheel is untouched by it: a boosted frame with no `fly`
    // dollies exactly as an unboosted one does.
    let dolly = |boost: bool| {
        let mut subject = orbit(0.0, 0.3, 5_000.0);
        step(
            &mut subject,
            &InputFrame {
                wheel_notches: 3.0,
                fly_boost: boost,
                seconds: 0.25,
                ..InputFrame::default()
            },
        );
        subject.distance()
    };
    assert!(
        (dolly(true) - dolly(false)).abs() < 1e-4,
        "the boost reached the wheel"
    );
}

/// Fails on a `fly[1]` that uses the view's up axis instead of the world's, so
/// that "up" is a different direction at every pitch.
#[test]
fn flying_up_follows_the_supplied_up_axis() {
    for pitch in [0.0, 0.5, -PITCH_LIMIT] {
        let mut subject = orbit(2.0, pitch, 600.0);
        step(
            &mut subject,
            &InputFrame {
                fly: [0.0, 1.0, 0.0],
                seconds: 1.0,
                ..InputFrame::default()
            },
        );
        let moved = subject.focus();
        let expected = subject.basis().up();
        let travelled = dot(moved, moved).sqrt();
        let unit_moved = [
            moved[0] / travelled,
            moved[1] / travelled,
            moved[2] / travelled,
        ];
        assert!(
            distance_between(unit_moved, expected) < 1e-5,
            "at pitch {pitch} flying up went {unit_moved:?}, want {expected:?}"
        );
    }
}

// ---- refusals and framing -------------------------------------------

/// Fails on: Removing a finiteness guard. A `NaN` in the orbit state is
/// unrecoverable — every later frame is `NaN` too — and the symptom is an empty
/// picture, which is the failure that gets blamed on the decoder.
#[test]
fn a_non_finite_input_leaves_the_state_untouched() {
    let poisons = [
        InputFrame {
            pointer_delta: [f32::NAN, 0.0],
            drag: Drag::Pan,
            ..InputFrame::default()
        },
        InputFrame {
            pointer_delta: [0.0, f32::INFINITY],
            drag: Drag::Orbit,
            ..InputFrame::default()
        },
        InputFrame {
            wheel_notches: f32::NAN,
            ..InputFrame::default()
        },
        InputFrame {
            fly: [0.0, f32::NAN, 0.0],
            seconds: 1.0,
            ..InputFrame::default()
        },
        InputFrame {
            fly: [1.0, 0.0, 0.0],
            seconds: f32::NAN,
            ..InputFrame::default()
        },
    ];
    for poison in poisons {
        let mut subject = orbit(0.5, 0.25, 700.0);
        let before = (
            subject.focus(),
            subject.yaw(),
            subject.pitch(),
            subject.distance(),
        );
        let refused = subject.apply(&poison, &viewport(), &Tuning::default());
        assert!(
            matches!(refused, Err(ControlError::NotFinite { .. })),
            "{poison:?} was accepted"
        );
        let after = (
            subject.focus(),
            subject.yaw(),
            subject.pitch(),
            subject.distance(),
        );
        assert!(
            before == after,
            "{poison:?} was refused but the state moved: {before:?} -> {after:?}"
        );
    }
}

/// Fails on a basis that does not orthogonalise its reference, so yaw `0` is
/// not perpendicular to `up` and the eye drifts vertically as it orbits.
#[test]
fn the_basis_orthonormalises_a_reference_that_is_not_perpendicular() {
    // North, tilted well out of the horizontal plane.
    let tilted = OrbitBasis::new(GAME_UP, [0.0, 1.0, -3.0]).expect("not parallel to up");
    assert!(
        dot(tilted.azimuth_zero(), tilted.up()).abs() < 1e-6,
        "azimuth_zero kept a component along up: {:?}",
        tilted.azimuth_zero()
    );
    assert!(
        (dot(tilted.azimuth_zero(), tilted.azimuth_zero()) - 1.0).abs() < 1e-6,
        "azimuth_zero is not unit"
    );
    // And it is the same plane direction as plain north.
    assert!(
        distance_between(tilted.azimuth_zero(), GAME_NORTH) < 1e-6,
        "the flattened reference is {:?}, want north",
        tilted.azimuth_zero()
    );
}

/// Fails on: Accepting a degenerate basis, which gives an orbit with no azimuth
/// and a `NaN` eye.
#[test]
fn a_degenerate_basis_is_refused() {
    for reference in [GAME_UP, [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]] {
        assert!(
            matches!(
                OrbitBasis::new(GAME_UP, reference),
                Err(ControlError::BasisDegenerate)
            ),
            "{reference:?} was accepted as an azimuth reference for up"
        );
    }
    assert!(matches!(
        OrbitBasis::new([f32::NAN, 0.0, 0.0], GAME_NORTH),
        Err(ControlError::NotFinite { .. })
    ));
}

/// Fails on a `framing` that does not share
/// [`crate::camera::framing_distance`]'s derivation, so the two entry points
/// frame the same box differently — the "two copies of one fact" failure, here
/// in arithmetic rather than in prose.
///
/// The box is character-shaped in game space: 50 × 50 wide and 150 tall along
/// `−z`, origin at the feet.
#[test]
fn framing_contains_the_whole_box_and_agrees_with_frame_bounding_box() {
    let min = [-25.0, -25.0, -150.0];
    let max = [25.0, 25.0, 0.0];
    let view = viewport();
    let subject = Orbit::framing(basis(), min, max, view.fov_y_radians(), 0.0, 0.0)
        .expect("a character-shaped box frames");

    // The same subject, framed by the derived path in `camera`.
    let derived = crate::camera::frame_bounding_box(
        min,
        max,
        GAME_UP,
        subject.eye_direction(),
        view.fov_y_radians(),
        view.aspect(),
    )
    .expect("the derived camera builds");
    assert!(
        distance_between(subject.eye(), derived.eye()) < 1e-2,
        "the orbit put the eye at {:?} and frame_bounding_box at {:?}",
        subject.eye(),
        derived.eye()
    );

    let [near, far] = subject
        .near_far_containing(min, max)
        .expect("the box is framable");
    assert!(near > 0.0 && far > near, "near {near}, far {far}");
    let camera = subject
        .camera(&view, near, far)
        .expect("the framed pose builds a camera");
    for corner in super::corners(min, max) {
        let clip = camera
            .view_projection()
            .mul_vec4([corner[0], corner[1], corner[2], 1.0]);
        let w = clip[3];
        assert!(w > 0.0, "corner {corner:?} is behind the camera");
        let ndc = [clip[0] / w, clip[1] / w, clip[2] / w];
        assert!(
            ndc[0].abs() <= 1.0 && ndc[1].abs() <= 1.0,
            "corner {corner:?} is outside the frame at {ndc:?}"
        );
        assert!(
            (0.0..=1.0).contains(&ndc[2]),
            "corner {corner:?} is outside the depth range at {}",
            ndc[2]
        );
    }
}

/// Fails on a near plane derived as a fixed fraction of `far`, or one that goes
/// non-positive when the camera is inside the box — both of which clip the
/// subject, and the second of which produces no picture at all.
#[test]
fn near_far_stays_positive_with_the_camera_inside_the_box() {
    let min = [-5_000.0, -5_000.0, -5_000.0];
    let max = [5_000.0, 5_000.0, 5_000.0];
    let subject = orbit(0.6, 0.3, 100.0);
    let [near, far] = subject
        .near_far_containing(min, max)
        .expect("the box is framable");
    assert!(
        near > 0.0,
        "near went to {near} with the eye inside the box"
    );
    assert!(far > near, "near {near}, far {far}");
    assert!(
        subject.camera(&viewport(), near, far).is_ok(),
        "the derived pair does not build a projection"
    );
}

/// Fails on: Dropping a viewport or tuning guard, either of which puts a `NaN`
/// or an inverted range into the arithmetic above.
#[test]
fn unusable_viewports_and_tunings_are_refused() {
    for (w, h, fov) in [
        (0.0, 900.0, 1.0),
        (1600.0, 0.0, 1.0),
        (1600.0, 900.0, 0.0),
        (1600.0, 900.0, std::f32::consts::PI),
        (f32::NAN, 900.0, 1.0),
    ] {
        assert!(
            Viewport::new(w, h, fov).is_err(),
            "Viewport::new({w}, {h}, {fov}) should be refused"
        );
    }
    let bad = [
        Tuning {
            zoom_per_notch: 0.0,
            ..Tuning::default()
        },
        Tuning {
            min_distance: 0.0,
            ..Tuning::default()
        },
        Tuning {
            min_distance: 10.0,
            max_distance: 1.0,
            ..Tuning::default()
        },
        Tuning {
            orbit_radians_per_pointer_unit: f32::NAN,
            ..Tuning::default()
        },
    ];
    for tuning in bad {
        let mut subject = orbit(0.0, 0.0, 100.0);
        assert!(
            matches!(
                subject.apply(&InputFrame::default(), &viewport(), &tuning),
                Err(ControlError::Tuning { .. })
            ),
            "{tuning:?} was accepted"
        );
    }
}

/// Fails on a non-positive or non-finite distance reaching `look_at`, where the
/// eye and the target coincide and there is no view direction.
#[test]
fn a_degenerate_pose_is_refused() {
    for distance in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(
            matches!(
                Orbit::new(basis(), [0.0; 3], 0.0, 0.0, distance),
                Err(ControlError::Distance(_))
            ),
            "distance {distance} was accepted"
        );
    }
    assert!(matches!(
        Orbit::new(basis(), [f32::NAN, 0.0, 0.0], 0.0, 0.0, 10.0),
        Err(ControlError::NotFinite { what: "focus" })
    ));
    for (min, max) in [
        ([0.0; 3], [0.0; 3]),
        ([1.0; 3], [0.0; 3]),
        ([f32::NAN, 0.0, 0.0], [1.0; 3]),
    ] {
        assert!(
            matches!(
                Orbit::framing(basis(), min, max, 1.0, 0.0, 0.0),
                Err(ControlError::EmptyBoundingBox)
            ),
            "the box {min:?}..{max:?} was accepted"
        );
    }
}

/// Fails on: `%` where `rem_euclid` belongs: a camera orbited to the left then
/// carries a negative yaw, and [`Orbit::yaw`]'s documented range is wrong in
/// exactly the half of cases a right-handed drag never reaches.
#[test]
fn yaw_stays_in_its_documented_range_in_both_directions() {
    for sign in [1.0_f32, -1.0] {
        let mut subject = orbit(0.0, 0.0, 100.0);
        for _ in 0..50 {
            step(&mut subject, &drag(Drag::Orbit, [sign * 500.0, 0.0]));
            assert!(
                subject.yaw() >= 0.0 && subject.yaw() < std::f32::consts::TAU,
                "yaw left 0..tau at {} going {sign:+}",
                subject.yaw()
            );
        }
    }
}
