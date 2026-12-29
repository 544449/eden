use super::{
    CLIENT_NEAR_FAR, Camera, PerspectiveType, ProjectionError, camera, frame_bounding_box,
    perspective, perspective_typed,
};

/// The game's world up, as the composition root supplies it.
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];
/// A level camera looking north, 300 units back from the origin.
const EYE: [f32; 3] = [0.0, -300.0, 0.0];
const TARGET: [f32; 3] = [0.0, 0.0, 0.0];
const FOV: f32 = std::f32::consts::FRAC_PI_6;
const NEAR: f32 = 100.0;
const FAR: f32 = 500.0;

fn level_camera() -> Camera {
    camera(EYE, TARGET, GAME_UP, FOV, 1.0, NEAR, FAR).expect("a level camera is buildable")
}

/// **The important one.** Fails on: a perspective row written
/// `(0, 0, −1, 0)` — the OpenGL/right-handed form — which puts the whole scene
/// behind the camera; a GL-shaped `−1..1` depth range, which clips everything
/// nearer than the frustum midpoint; and a half-done reversed-Z. **This is the
/// empty-frame test**, and an empty frame is the failure that reads as
/// *"nothing decoded"* and sends the reader into 40,000 lines of decoder.
///
/// **It must use a POINT (`w = 1`) and not a direction**, because a
/// direction never exercises the perspective divide, which is the whole
/// mechanism under test. Both clauses are asserted together — `w > 0`
/// alone would pass a matrix with a broken depth remap.
/// **The projection reproduces the client's far-plane half-extents, at
/// every perspective type.**
///
/// Fails on the whole of `PerspectiveType`: a `k` applied as a divisor instead
/// of a multiplier, `FitWidth` and `FitDiagonal` transposed, and — the one that
/// only ultrawide hardware would ever show — **a missing `min(aspect, 16/9)`
/// clamp in `FitDiagonal`**, which widens the field of view on a monitor the
/// author does not own.
///
/// **The method is the one thing a plausible-looking frame cannot
/// satisfy.** With the far plane's half-width `w` and half-height `h`, the
/// view-space point `(w, h, zFar)` is **the far plane's top-right corner**
/// and must land exactly on the corner of clip space. Asserting that is
/// asserting the two projections agree on where every world point goes.
///
/// **The expected extents are written out longhand here**,
/// including the literal `1.777778`, rather than taken from
/// [`PerspectiveType::focal_scale`] — a test that calls the code it is
/// checking asserts nothing.
#[test]
fn the_projection_reproduces_the_clients_far_plane_half_extents() {
    const Z_FAR: f32 = 48_000.0;
    const Z_NEAR: f32 = 46.875;
    let fov = std::f32::consts::FRAC_PI_3;

    // 4:3, 16:9, and 21:9 -- the last is past the client's clamp, which is
    // the only aspect at which `FitDiagonal` and an unclamped version
    // differ at all.
    for aspect in [4.0 / 3.0, 16.0 / 9.0, 21.0 / 9.0] {
        for perspective_type in [
            PerspectiveType::FitDiagonal,
            PerspectiveType::FitWidth,
            PerspectiveType::FitHeight,
        ] {
            // The client's rule, written out.
            let tan_half = (fov * 0.5).tan();
            let k = match perspective_type {
                PerspectiveType::FitDiagonal => {
                    // The 16:9 clamp.
                    let clamped: f32 = if aspect <= 1.777_778 {
                        aspect
                    } else {
                        1.777_778
                    };
                    (clamped * clamped + 1.0).sqrt()
                }
                PerspectiveType::FitWidth => aspect,
                PerspectiveType::FitHeight => 1.0,
            };
            let half_height = Z_FAR * tan_half / k;
            let half_width = aspect * half_height;

            let projection = perspective_typed(fov, aspect, Z_NEAR, Z_FAR, perspective_type)
                .expect("the client's planes build a projection");

            // View space: `look_at` looks along +Z, so the far plane's
            // top-right corner is (w, h, zFar).
            let clip = projection.mul_vec4([half_width, half_height, Z_FAR, 1.0]);
            assert!(
                clip[3] > 0.0,
                "{perspective_type:?} at {aspect}: w = {}",
                clip[3]
            );
            let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];

            // x = +1 at the right edge; y = **−1**, because `perspective`
            // negates the y row for Vulkan's downward NDC.
            assert!(
                (ndc[0] - 1.0).abs() < 2e-4,
                "{perspective_type:?} at aspect {aspect}: the far plane's right edge \
                 landed at x = {}, want 1",
                ndc[0]
            );
            assert!(
                (ndc[1] + 1.0).abs() < 2e-4,
                "{perspective_type:?} at aspect {aspect}: the far plane's top edge \
                 landed at y = {}, want -1",
                ndc[1]
            );
            // ...and it is the FAR plane, so depth is 1.
            assert!(
                (ndc[2] - 1.0).abs() < 2e-4,
                "{perspective_type:?} at aspect {aspect}: depth {} at zFar",
                ndc[2]
            );
        }
    }

    // **The clamp fires**, which the loop above cannot show on its own:
    // every arm there is checked against its own formula, so a
    // `FitDiagonal` without the clamp would agree with an expectation that
    // also lacked it. 21:9 must therefore give the SAME scale as 16:9.
    let wide = PerspectiveType::FitDiagonal
        .focal_scale(21.0 / 9.0)
        .expect("a usable aspect");
    let at_clamp = PerspectiveType::FitDiagonal
        .focal_scale(16.0 / 9.0)
        .expect("a usable aspect");
    assert!(
        (wide - at_clamp).abs() < 1e-6,
        "21:9 scaled by {wide} and 16:9 by {at_clamp}: the 16/9 clamp is missing, so an \
         ultrawide display gains field of view the client would not give it"
    );
    // ...and below the clamp it does vary, or the "clamp" is a constant.
    let narrow = PerspectiveType::FitDiagonal
        .focal_scale(4.0 / 3.0)
        .expect("a usable aspect");
    assert!(
        narrow < at_clamp - 1e-3,
        "4:3 scaled by {narrow} and 16:9 by {at_clamp}: FitDiagonal ignores the aspect"
    );
}

/// Fails on: `perspective` quietly ceasing to be the client's default type —
/// the shape Eden already had, and the reason the picture looked acceptable
/// while the frustum was wrong in other ways.
#[test]
fn the_plain_perspective_is_the_clients_default_type() {
    let fov = std::f32::consts::FRAC_PI_4;
    let plain = perspective(fov, 16.0 / 9.0, 1.0, 100.0).expect("builds");
    let typed =
        perspective_typed(fov, 16.0 / 9.0, 1.0, 100.0, PerspectiveType::FitHeight).expect("builds");
    // **Bit-identical is the claim**, not "close": `perspective` delegates
    // to `perspective_typed`, so any difference at all means it has
    // acquired a second derivation.
    #[allow(
        clippy::float_cmp,
        reason = "two matrices from one code path must agree exactly; a tolerance here would pass the defect this asserts against"
    )]
    {
        assert_eq!(plain.to_col_major_array(), typed.to_col_major_array());
    }
    assert_eq!(PerspectiveType::default(), PerspectiveType::FitHeight);
}

/// A point between the near and far planes is inside the frustum, one behind
/// the camera is outside it by both clauses: the pair pins the sign in both
/// directions.
#[test]
fn a_point_in_front_is_inside_the_frustum_and_one_behind_is_not() {
    let clip_of = |[x, y, z]: [f32; 3]| level_camera().view_projection().mul_vec4([x, y, z, 1.0]);
    let clip = clip_of([TARGET[0], TARGET[1], TARGET[2]]);
    assert!(clip[3] > 0.0, "w = {} for a point in front", clip[3]);
    let depth = clip[2] / clip[3];
    assert!(
        (0.0..=1.0).contains(&depth),
        "a point between the near and far planes has ndc depth {depth}, \
         outside Vulkan's 0..=1 range"
    );

    let clip = clip_of([0.0, -600.0, 0.0]);
    assert!(clip[3] <= 0.0, "w = {} for a point behind", clip[3]);
    let inside = clip[3] > 0.0 && (0.0..=1.0).contains(&(clip[2] / clip[3]));
    assert!(
        !inside,
        "a point behind the camera passed the inside-the-frustum test"
    );
}

/// Fails on a GL `[-1, 1]` depth matrix, which gives `−1` at the near plane —
/// everything nearer than the frustum midpoint is then clipped and the rest
/// z-fights, which reads as *"half the character is missing"*. Also a swapped
/// near/far.
#[test]
fn the_near_plane_maps_to_depth_zero_and_the_far_plane_to_one() {
    let projection = perspective(FOV, 1.0, NEAR, FAR).expect("a usable frustum");
    for (view_z, expected) in [(NEAR, 0.0), (FAR, 1.0)] {
        let clip = projection.mul_vec4([0.0, 0.0, view_z, 1.0]);
        let ndc = clip[2] / clip[3];
        assert!(
            (ndc - expected).abs() <= 1e-5,
            "view z {view_z} maps to depth {ndc}, want {expected}"
        );
    }
}

/// **The assertion that catches a double basis change**, and the reason it is a
/// direction rather than a point: `w = 0`, so it is independent of where any
/// point sits, of the translation column and of the perspective divide.
///
/// **NECESSARY AND NOT SUFFICIENT, and here is exactly what it does not
/// read.** `look_at` maps game up to view `(0, 1, 0, 0)`, whose `x`, `z`
/// and `w` are all zero. So `clip.y` reduces to `m11` and this assertion
/// **never touches the projection's `z` column or its perspective row** —
/// which is precisely where a `−Z` view direction, a GL-shaped `−1..1`
/// depth range and a half-done reversed-Z all live. It is invariant under
/// every change to those, so `a_point_in_front_is_inside_the_frustum_and_one_behind_is_not`
/// is not an extra test, it is the other half.
///
/// **This catches a WRONG picture; that one catches NO picture — and only the
/// second gets misattributed to the parser.**
///
/// Fails on a missing Y negation (row 1 written `+focal`); a caller passing `up
/// = (0, 0, +1)`; and the composed `B · B = (x, −y, −z)`, which is upside down
/// and facing away, has `det = +1`, and is **green on every other assertion**.
#[test]
fn game_world_up_maps_to_negative_clip_y_as_a_direction() {
    let clip = level_camera()
        .view_projection()
        .mul_vec4([GAME_UP[0], GAME_UP[1], GAME_UP[2], 0.0]);
    assert!(
        clip[1] < 0.0,
        "game world up maps to clip y = {}; Vulkan's NDC +Y is down, so up \
         must be negative",
        clip[1]
    );
}

/// **Game east maps to the `clip.x` sign Eden CHOSE.**
///
/// This is a **pin, not a discovery**: a bilaterally symmetric humanoid renders
/// identically under either. **So this test says "Eden chose this sign" and never
/// "the game's convention is this sign."** Its value is that a later silent flip
/// becomes a red test instead of a mirrored picture nobody notices.
///
/// Fails on any change to the projection's `x` column or to `look_at`'s `right`
/// vector.
#[test]
fn game_east_maps_to_the_clip_x_sign_eden_chose() {
    let clip = level_camera()
        .view_projection()
        .mul_vec4([1.0, 0.0, 0.0, 0.0]);
    assert!(
        clip[0] > 0.0,
        "game east maps to clip x = {}; Eden's chosen sign is POSITIVE, and \
         this test exists so that changing it is visible rather than a \
         silently mirrored picture",
        clip[0]
    );
}

/// **Game up's clip `y` through the shipped `perspective`** (`fov_y = π/3`,
/// `aspect = 1`, `near = 1`, `far = 1000`): a level camera gives `−sqrt(3)`
/// looking north or east.
///
/// What generalises is what is asserted: **a tilted camera still gives
/// `y < 0`, with a smaller magnitude than a level one**, because only the
/// component of world up along the view's up axis survives.
///
/// Fails on any change to the projection's `y` row or to `look_at`'s up axis.
#[test]
fn game_up_clip_y_holds_through_the_shipped_projection() {
    const FOV_SIXTY: f32 = std::f32::consts::FRAC_PI_3;
    let level = |target: [f32; 3]| {
        camera(
            [0.0, 0.0, 0.0],
            target,
            GAME_UP,
            FOV_SIXTY,
            1.0,
            1.0,
            1000.0,
        )
        .expect("a level camera is buildable")
        .view_projection()
        .mul_vec4([GAME_UP[0], GAME_UP[1], GAME_UP[2], 0.0])[1]
    };

    let north = level([0.0, 100.0, 0.0]);
    let east = level([100.0, 0.0, 0.0]);
    for (name, clip_y) in [("north", north), ("east", east)] {
        assert!(
            (clip_y - -3.0_f32.sqrt()).abs() < 1e-4,
            "{name}: clip y = {clip_y}, want -sqrt(3) = -1.7320508"
        );
    }

    // A tilted camera.
    let tilted = camera(
        [0.0, 0.0, 0.0],
        [0.0, 100.0, -34.0],
        GAME_UP,
        FOV_SIXTY,
        1.0,
        1.0,
        1000.0,
    )
    .expect("a tilted camera is buildable")
    .view_projection()
    .mul_vec4([GAME_UP[0], GAME_UP[1], GAME_UP[2], 0.0])[1];
    println!("clip y: north {north}, east {east}, tilted {tilted}");
    assert!(tilted < 0.0, "a tilted camera still renders game up as up");
    assert!(
        tilted.abs() < north.abs(),
        "only the component of world up along the view's up axis survives, \
         so a tilted camera must give a SMALLER magnitude: {tilted} vs {north}"
    );
}

/// Fails on: Removing a guard, which would put a `NaN` or an inverted frustum
/// into a vertex shader — an empty frame with no diagnostic.
#[test]
fn an_unusable_frustum_is_refused_rather_than_producing_nan() {
    for (fov, aspect, near, far) in [
        (0.0, 1.0, 1.0, 2.0),
        (f32::NAN, 1.0, 1.0, 2.0),
        (std::f32::consts::PI, 1.0, 1.0, 2.0),
        (FOV, 0.0, 1.0, 2.0),
        (FOV, 1.0, 0.0, 2.0),
        (FOV, 1.0, -1.0, 2.0),
        (FOV, 1.0, 2.0, 2.0),
        (FOV, 1.0, 3.0, 2.0),
        (FOV, 1.0, 1.0, f32::INFINITY),
    ] {
        assert!(
            perspective(fov, aspect, near, far).is_err(),
            "perspective({fov}, {aspect}, {near}, {far}) should be refused"
        );
    }
}

/// Fails on: Dropping the perpendicularity check. A top-down camera renders a
/// correctly decoded standing figure wider than tall, which is how a silhouette
/// assertion reddens on a correct decode.
#[test]
fn an_eye_axis_along_the_up_axis_is_refused() {
    let refused = frame_bounding_box([-1.0; 3], [1.0; 3], GAME_UP, GAME_UP, FOV, 1.0);
    assert!(matches!(
        refused,
        Err(ProjectionError::EyeAxisNotPerpendicular { .. })
    ));
    // And the perpendicular one is accepted, so the check is not simply
    // refusing everything.
    assert!(frame_bounding_box([-1.0; 3], [1.0; 3], GAME_UP, [0.0, -1.0, 0.0], FOV, 1.0).is_ok());
}

/// The framing derivation must actually contain the subject: every corner
/// of the box inside the frustum, in depth and across the frame.
///
/// Fails on a margin that does not cover the box's corners (the derivation fits
/// a *sphere*, and a box's corner is its furthest point); a near plane that
/// clips the front of the subject; a `distance` that does not scale with
/// `1/tan(fov/2)`.
#[test]
fn the_derived_frustum_contains_the_whole_bounding_box() {
    // A character-shaped box in game space: 50 x 50 wide, 150 tall along
    // -Z, with the origin at the feet.
    let min = [-25.0, -25.0, -150.0];
    let max = [25.0, 25.0, 0.0];
    let framed = frame_bounding_box(min, max, GAME_UP, [0.0, -1.0, 0.0], FOV, 1.0)
        .expect("a character-shaped box frames");
    let [near, far] = framed.near_far();
    assert!(near > 0.0 && far > near, "near {near}, far {far}");

    for corner in corners(min, max) {
        let clip = framed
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

fn corners(min: [f32; 3], max: [f32; 3]) -> [[f32; 3]; 8] {
    let mut out = [[0.0; 3]; 8];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ];
    }
    out
}

/// A camera the tests unproject through, with the [`super::PickView`] of
/// the same arguments.
fn pick_pair(eye: [f32; 3], target: [f32; 3], aspect: f32) -> (Camera, super::PickView) {
    let [near, far] = CLIENT_NEAR_FAR;
    let fov = std::f32::consts::FRAC_PI_6;
    let cam = camera(eye, target, GAME_UP, fov, aspect, near, far).expect("a camera");
    let view = super::PickView {
        eye,
        target,
        up: GAME_UP,
        fov_y_radians: fov,
        aspect,
        near,
        far,
    };
    (cam, view)
}

/// **A POINT THE CAMERA PROJECTED UNPROJECTS BACK TO ITSELF.**
///
/// The forward path is the real `view_projection` matrix; the inverse is
/// the closed form. A basis sign, a swapped `x`/`y`, a missing `y`
/// negation, a dropped aspect or an inverted depth solve each move the
/// point by hundreds of units, far outside the tolerance. Three cameras
/// (level, pitched down, oblique and non-square) and points near and far.
#[test]
fn the_unprojection_returns_the_point_the_camera_projected() {
    let cameras = [
        ([0.0, -300.0, 0.0], [0.0, 0.0, 0.0], 1.0),
        (
            [4000.0, -9000.0, -2500.0],
            [4000.0, -8000.0, 0.0],
            16.0 / 9.0,
        ),
        ([-1200.0, 700.0, -600.0], [300.0, 900.0, 150.0], 21.0 / 9.0),
    ];
    for (eye, target, aspect) in cameras {
        let (cam, view) = pick_pair(eye, target, aspect);
        let extent = [720.0 * aspect, 720.0];
        for world in [
            target,
            [target[0] + 40.0, target[1] - 25.0, target[2] + 10.0],
            [target[0] - 900.0, target[1] + 3000.0, target[2] - 200.0],
        ] {
            let clip = cam
                .view_projection()
                .mul_vec4([world[0], world[1], world[2], 1.0]);
            let ndc = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
            assert!(ndc[2] > 0.0 && ndc[2] < 1.0, "{world:?} is in the frustum");
            let pixel = [
                f32::midpoint(ndc[0], 1.0) * extent[0] - 0.5,
                f32::midpoint(ndc[1], 1.0) * extent[1] - 0.5,
            ];
            let back = super::unproject_depth(&view, pixel, extent, ndc[2])
                .expect("a depth inside the frustum unprojects");
            let error = (0..3)
                .map(|i| (back[i] - world[i]).abs())
                .fold(0.0_f32, f32::max);
            let range = (0..3)
                .map(|i| (world[i] - eye[i]).powi(2))
                .sum::<f32>()
                .sqrt();
            assert!(
                error < range * 1e-3,
                "eye {eye:?} world {world:?} came back {back:?} ({error} off at range {range})"
            );

            let (origin, dir) = super::view_ray(&view, pixel, extent).expect("a ray");
            let to_world = super::unit([
                world[0] - origin[0],
                world[1] - origin[1],
                world[2] - origin[2],
            ])
            .expect("distinct");
            let dot: f32 = (0..3).map(|i| dir[i] * to_world[i]).sum();
            assert!(dot > 0.999_99, "the ray points at {world:?}: cos {dot}");
        }
    }
}

/// **NOTHING DRAWN IS NO POINT.** The depth buffer clears to `1.0`, and
/// the sky and water write no depth, so `1.0` must not unproject to the
/// far plane and send the camera 48,000 units away.
#[test]
fn a_cleared_depth_is_no_point() {
    let (_, view) = pick_pair([0.0, -300.0, 0.0], [0.0; 3], 1.0);
    let extent = [64.0, 64.0];
    assert_eq!(
        super::unproject_depth(&view, [32.0, 32.0], extent, 1.0),
        None
    );
    assert_eq!(
        super::unproject_depth(&view, [32.0, 32.0], extent, -0.1),
        None
    );
    assert_eq!(
        super::unproject_depth(&view, [32.0, 32.0], extent, f32::NAN),
        None
    );
    assert!(super::unproject_depth(&view, [32.0, 32.0], extent, 0.5).is_some());
}

/// The mirrored camera's oblique near plane: a point on the water plane `z =
/// sea + 1` projects to depth 0, one above it (game up is -Z: a smaller z) to a
/// depth in `(0, 1]`, one under it to a negative depth (clipped); the view
/// depth `w` is unchanged. Catches a flipped plane or a scaled `w` (the fog's
/// input).
#[test]
fn the_reflection_camera_clips_at_the_water_plane() {
    let sea = 0.0_f32;
    // The mirrored eye under the water, looking up and across.
    let cam = super::camera(
        [0.0, -500.0, 300.0],
        [0.0, 500.0, -200.0],
        [0.0, 0.0, -1.0],
        0.9,
        1.5,
        1.0,
        48_000.0,
    )
    .expect("a camera");
    let clipped = cam
        .with_clip_plane([0.0, 0.0, -1.0, sea + 1.0])
        .expect("the eye is under the plane");
    let project = |m: &[f32; 16], p: [f32; 3]| {
        let at = |r: usize| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
        [at(2), at(3)]
    };
    let (m, plain) = (clipped.to_col_major_array(), cam.to_col_major_array());
    let on = project(&m, [0.0, 300.0, 1.0]);
    assert!(on[0].abs() < 1e-3, "{on:?}");
    let above = project(&m, [0.0, 300.0, -100.0]);
    assert!(above[0] > 0.0 && above[0] <= above[1], "{above:?}");
    let under = project(&m, [0.0, 300.0, 100.0]);
    assert!(under[0] < 0.0, "{under:?}");
    assert_eq!(
        above[1],
        project(&plain, [0.0, 300.0, -100.0])[1],
        "w unchanged"
    );
    // An eye above the plane takes no oblique plane.
    assert!(cam.with_clip_plane([0.0, 0.0, 1.0, -(sea + 1.0)]).is_none());
}
