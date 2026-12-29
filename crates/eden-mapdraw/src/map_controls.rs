//! Steering a map camera from egui's input: the pose conventions, the wheel
//! mapping, and the drag-button mapping.
//!
//! # Why this is its own module rather than part of a surface
//!
//! It began inside the explorer's offscreen path. **The offscreen path is
//! being retired** — the map viewer draws into the
//! window the way the game does, one renderer and one path — and every value
//! here outlives that decision, because none of it is about *where* the
//! picture goes. `eden_render::controls` holds the pose maths and has no
//! vulkano on its surface; this holds the two things that crate deliberately
//! does not: **what egui's numbers mean**, and **what the game's axes are**.
//!
//! So the consumer changes from a `view_proj` handed to an offscreen call to a
//! scene camera in a windowed viewer, and nothing in this file changes with
//! it. `crate::explorer` and `MapView` can both read it.
//!
//! # Reading `egui::InputState` is here too
//!
//! The field accesses that turn a live frame into [`input_frame`]'s arguments
//! need a real `Context`, but they can be unit-tested: `egui::Context::default()`
//! and `run_ui` over a synthetic `RawInput` route hover, drag and keyboard
//! focus with **no window and no backend**. Kept at the call sites, the reading
//! would be two copies, one reading raw platform events, and a dead drag in the
//! viewer would pass every test here.
//!
//! So the reading is in [`steer_orbit`], with five tests that drive a real
//! `Context`. **Everything else in this file is a pure function or a
//! constant**, and the conventions are tested rather than asserted, the wiring
//! included.

use eden_base::run_env::MAP_GAME_UP;
use eden_render::controls::{ControlError, Drag, InputFrame, Orbit, OrbitBasis, Tuning, Viewport};

/// The vertical field of view a map is drawn with, in radians: **the game
/// camera's**, at the *Camera field of view* option's default.
///
/// The option (whole degrees, default 75) is a diagonal field of view on a 4:3
/// frame, which is converted to the vertical one and then projected
/// fit-height — the aspect ratio plays no part. Eden's
/// [`eden_render::camera::perspective`] is fit-height too, so the converted
/// angle is used as it is: `2 * atan(0.6 * tan(75° / 2))` = 0.863 rad (49.4°),
/// a literal because `tan` is not `const`;
/// `the_viewer_field_of_view_is_the_game_cameras` holds the literal to the
/// formula. The far plane and the x/y mapping are the game's as well
/// ([`eden_render::camera::CLIENT_Z_FAR`],
/// [`eden_render::camera::PerspectiveType`]), so the whole frustum is.
///
/// It replaced Eden's own 30°. A shot replaying a client camera can still pass
/// another angle (`EDEN_CAMERA_EYE`'s seventh value, [`viewport_at`]).
pub const FOV_Y: f32 = 0.862_931_4;

/// The game's world up, `−Z`.
const GAME_WORLD_UP: [f32; 3] = [0.0, 0.0, -1.0];

/// North, the game's `+y`. Yaw is measured from here.
const NORTH: [f32; 3] = [0.0, 1.0, 0.0];

/// Yaw a map opens at: `π`, putting the eye due **south** and looking north.
///
/// North-up is the orientation every atlas has, and it is what makes a picture
/// comparable with the game's own map.
pub const OPENING_YAW: f32 = std::f32::consts::PI;

/// Pitch a map opens at, in radians: about 51°.
///
/// # NOT a plan view, and the reason is numerical rather than aesthetic
///
/// [`eden_render::controls::PITCH_LIMIT`] is `π/2 − 0.01`, so a "straight
/// down" orbit puts the view direction **0.57° away from `basis.up`** — and
/// `Orbit::camera` passes that same `up` to `look_at`. A view direction almost
/// parallel to the up vector is the ill-conditioned case `look_at` cannot
/// resolve stably: the screen-up axis is the cross product of two
/// nearly-parallel vectors, so it swings wildly for a sub-degree change of
/// pitch and **the picture spins on its own**.
///
/// A three-quarter view has no such problem and shows relief a plan view
/// flattens away. **The camera can still be dragged to the limit** — the clamp
/// is `Orbit`'s and this is only where it opens.
///
/// **Do not set this to `PITCH_LIMIT`.** That is the obvious edit, it reads as
/// "top-down, obviously", and it produces a viewer that rotates when nothing
/// is touching it.
pub const OPENING_PITCH: f32 = 0.9;

/// The opening pitch must stay clear of the limit, checked at **compile time**.
///
/// A `const` assertion rather than a test, because both operands are
/// constants: clippy names a runtime `assert!` over two constants as having a
/// constant value, and it is right. This fails the build instead. 0.2 rad is
/// about 11°, which is ample.
const _: () = assert!(
    OPENING_PITCH < eden_render::controls::PITCH_LIMIT - 0.2,
    "the opening pitch is too close to PITCH_LIMIT: look_at goes ill-conditioned"
);

/// And above the map rather than below it: a positive pitch puts the eye along
/// `+up`, and the game's up is `−Z`.
const _: () = assert!(OPENING_PITCH > 0.0, "the eye must open ABOVE the map");

/// egui points per wheel notch, when the backend reports points.
///
/// **Eden's number**, and it applies only to the `Point` unit — a backend
/// reporting `Line` gives notches directly. A trackpad reports points and a
/// mouse wheel usually reports lines, so this affects trackpads, and it is
/// stated rather than hidden so it can be argued with. 50 is egui's own
/// points-per-line figure.
pub const POINTS_PER_NOTCH: f32 = 50.0;

/// The map viewer's control tuning: [`Tuning::default`] with the arm bounded by
/// **the frustum the viewer actually draws with**.
///
/// # Why a low floor is a wall
///
/// Every speed here is a fraction of the arm — [`translate_along_view`] moves
/// the eye `0.2 · distance` per notch and
/// `Tuning::fly_distance_fraction_per_second` walks `0.5 · distance` per second
/// — and the wheel **shrinks the arm by 10 % a notch**. `Tuning::default`
/// floors it at `1.0` world unit, so about 70 notches from the opening arm the
/// clamp engages and a notch then moves the eye **0.2 world units**. The camera
/// has not hit an obstacle; its step size has gone to nothing, and the wheel
/// stops appearing to do anything. Zooming out has the same wall at `1.0e6`.
///
/// `Tuning::min_distance`'s own docs call it *"a hygiene bound, not a
/// control"* — against `f32` denormals — and that is exactly what makes `1.0`
/// the wrong number once something reads it as a speed.
///
/// # The bounds are the game's planes, and that is not a coincidence
///
/// - **Floor: [`eden_render::camera::CLIENT_Z_NEAR`]** (46.875). An arm shorter
///   than the near plane puts the focus in front of it, where nothing is drawn
///   — so there is nothing to approach and no reason to keep shrinking. One
///   notch there still moves the eye about 9 units and a second of `W` about
///   23, against a 96-unit terrain cell: slow, deliberate, and never zero.
/// - **Ceiling: [`eden_render::camera::CLIENT_Z_FAR`]** (48,000). Beyond it the
///   focus is past the far plane. One second of `W` then crosses 24,000 units,
///   which is a retail map in about two seconds.
///
/// **This became available only when the planes became constants.** While
/// `near` was fitted as `distance · 1e−3`, the arm was also setting the depth
/// range, so widening its bounds would have made the depth artefact worse — the
/// two really were one problem.
pub fn map_tuning() -> Tuning {
    Tuning {
        min_distance: eden_render::camera::CLIENT_Z_NEAR,
        max_distance: eden_render::camera::CLIENT_Z_FAR,
        ..Tuning::default()
    }
}

/// The orbit basis for a game map: yaw about the world up, azimuth from north.
///
/// # Both vectors are data about the game, not a rendering convention
///
/// `up` is the game's world up, `−Z`. `azimuth_zero` is `+y`, north,
/// which makes yaw `0` mean *the eye is due north of the focus* and yaw `π`
/// *due south*. Any horizontal vector would give a valid basis; north is
/// chosen so a yaw a developer reads in a log line means a compass direction
/// rather than an arbitrary offset.
///
/// # Errors
///
/// [`ControlError`] never, in practice: the two constants are perpendicular
/// and non-zero. Propagated rather than asserted away, because a constructor
/// that cannot fail today is not a contract.
pub fn map_basis() -> Result<OrbitBasis, ControlError> {
    OrbitBasis::new(GAME_WORLD_UP, NORTH)
}

/// A camera framed on one map's bounds, at the opening pose.
///
/// **Recomputed per map rather than carried between them.** A map two orders
/// of magnitude smaller than the last would open inside its own ground if it
/// inherited the previous distance, and `Orbit::framing` is documented as *"the
/// entry point a map explorer opens with"*.
///
/// # Errors
///
/// [`ControlError`] for a box that is empty or not finite, or a pose
/// [`Orbit::new`] refuses.
///
/// Test-only since the old explorer (its one caller) was removed.
#[cfg(any(test, feature = "test-support"))]
pub fn frame_on(min: [f32; 3], max: [f32; 3]) -> Result<Orbit, ControlError> {
    Orbit::framing(map_basis()?, min, max, FOV_Y, OPENING_YAW, OPENING_PITCH)
}

/// The map scene's framing, shared by the window and `run_shot`.
pub fn map_scene_camera() -> eden_render::SceneCamera {
    eden_render::SceneCamera {
        up: MAP_GAME_UP,
        // Unused on the map path and required by the type: every frame sets a
        // pose, and `Scene` reads `axis` only when deriving. North, which is
        // perpendicular to the game's up, so the value is valid rather than merely
        // accepted.
        axis: [0.0, 1.0, 0.0],
        fov_y_radians: FOV_Y,
    }
}

/// A viewport for a pixel extent, at [`FOV_Y`].
///
/// # Errors
///
/// [`ControlError::Viewport`] for an extent or a field of view that is not
/// usable. Test-only since the old explorer was removed.
#[cfg(any(test, feature = "test-support"))]
pub fn viewport(extent: [u32; 2]) -> Result<Viewport, ControlError> {
    viewport_at(extent, FOV_Y)
}

/// A viewport for a pixel extent at a vertical field of view other than
/// [`FOV_Y`]: a shot replaying a client camera (`EDEN_CAMERA_EYE`).
///
/// # Errors
///
/// [`ControlError::Viewport`] for an extent or a field of view that is not
/// usable.
pub fn viewport_at(extent: [u32; 2], fov_y: f32) -> Result<Viewport, ControlError> {
    Viewport::new(pixels(extent[0]), pixels(extent[1]), fov_y)
}

/// A pixel extent as an `f32`. Exact: an extent is far below the 2^24 an `f32`
/// represents exactly.
pub fn pixels(extent: u32) -> f32 {
    f32::from(u16::try_from(extent).unwrap_or(u16::MAX))
}

/// Which drag three button states mean.
///
/// | button | gesture | holds still |
/// |---|---|---|
/// | primary (left) | [`Drag::Pan`] — slide sideways | the view direction |
/// | middle | [`Drag::Orbit`] — swing around the subject | the **focus** |
/// | secondary (right) | [`Drag::Look`] — turn the camera | the **eye** |
///
/// # LOOK IS ON THE RIGHT BUTTON AND PAN ON THE LEFT
///
/// **This reverses the assignment the section below
/// argues for**, and that section is kept because its reasoning about the
/// gestures themselves still holds — look is the gesture a world is explored
/// with, orbit is for inspecting a prop — and only the button it sits on
/// changed. Right-drag-to-look is also the game's own mapping; the earlier
/// argument reached for *"the button a user reaches for without deciding to"*
/// without asking which button the game had trained that user on.
///
/// **Priority follows the gesture, not the button.** Look now wins over pan
/// when both are held, which is the same rule as before — the more deliberate
/// gesture wins — so the tie-break moved with the assignment rather than
/// staying on `primary`.
///
/// # Why look is the default and orbit is on the middle button
///
/// On a map 40,000 units across the focus is tens of thousands of units away,
/// and every orbit gesture is then a turntable pointed at a distant object.
/// Turning the camera is the gesture a world is explored with, so it gets the
/// button a user reaches for without deciding to.
///
/// **Orbit is kept rather than replaced** — it is the right gesture for
/// inspecting a prop, where the focus is on the thing being looked at — and it
/// is kept on the **middle button** rather than a modifier. That is the same
/// reason the previous mapping gave for using two buttons: a modifier is a
/// keyboard state the surface would have to read, and the map surface's
/// no-text-input rule is easier to keep true when a map surface reads no keys
/// for its pointer gestures at all. Middle-drag is also the tumble gesture in
/// every DCC tool, so it is the one a user already has a hand shape for.
///
/// **This changes `crate::explorer` too, and that is deliberate rather than
/// overlooked.** Both surfaces steer through [`steer_orbit`], which exists
/// precisely so there are not two button maps to drift apart, and the
/// explorer's map path has the same distant focus for the same reason. The
/// explorer's models are framed, so orbit is genuinely useful there — and it is
/// one button away rather than gone.
///
/// **Look wins when several are held**, then orbit, then pan: a user pressing
/// two buttons is mid-way between gestures, and the camera-turning one is what
/// they are most likely mid-way *into*. Before the swap this read
/// "primary wins"; it is the same rule — look first — expressed against the
/// button look now sits on, so the swap did not quietly also change which
/// gesture a two-button press resolves to.
pub const fn drag_for(primary: bool, secondary: bool, middle: bool) -> Drag {
    if secondary {
        Drag::Look
    } else if middle {
        Drag::Orbit
    } else if primary {
        Drag::Pan
    } else {
        Drag::None
    }
}

/// Wheel notches from one egui frame's raw wheel events, sign-corrected.
///
/// # The sign flip is the whole function
///
/// egui's `delta` says **how to move the content**: a positive `y` means the
/// content moves down, which is the gesture for scrolling *away* — zooming
/// **out**. `InputFrame::wheel_notches` is documented the other way round:
/// *"Positive zooms in."* So this negates, once, here, where the two
/// conventions meet. Getting it wrong inverts the wheel and reads as a
/// preference rather than a defect, so nobody reports it.
///
/// **Raw events rather than `smooth_scroll_delta`**: egui smooths that for
/// scroll areas, and `Tuning` is where the decision about how far a notch
/// moves the camera is documented. Smoothing before `Tuning` sees it would put
/// half that decision somewhere nobody looks.
pub fn wheel_notches(events: &[egui::Event]) -> f32 {
    let mut notches = 0.0_f32;
    for event in events {
        if let egui::Event::MouseWheel { unit, delta, .. } = event {
            let lines = match unit {
                egui::MouseWheelUnit::Line => delta.y,
                egui::MouseWheelUnit::Point => delta.y / POINTS_PER_NOTCH,
                // A page is a coarse gesture and there is no measured
                // conversion; one notch is the conservative reading, and it
                // errs toward moving the camera too little.
                egui::MouseWheelUnit::Page => delta.y.signum(),
            };
            notches -= lines;
        }
    }
    notches
}

/// One frame of camera input, assembled from a surface's own readings.
///
/// **Every argument is what the caller measured**, unscaled and unsmoothed:
/// `eden_render::controls::Tuning` is where how-far-per-input is decided, and
/// scaling here would put half that decision out of reach of the place that
/// documents it.
///
/// `fly` comes from [`fly_from`] and `seconds` scales it and nothing else —
/// pointer and wheel deltas are already per-frame totals, so multiplying them
/// by a frame time would make one physical gesture do different things at
/// different frame rates.
pub const fn input_frame(
    drag: Drag,
    pointer_delta: [f32; 2],
    fly: [f32; 3],
    fly_boost: bool,
    wheel_notches: f32,
    seconds: f32,
) -> InputFrame {
    InputFrame {
        pointer_delta,
        drag,
        wheel_notches,
        fly,
        fly_boost,
        seconds,
    }
}

/// How far one wheel notch translates the eye, as a fraction of the arm.
///
/// # Why translation replaced the multiplicative dolly
///
/// `Orbit::apply`'s wheel divides `distance` by `zoom_per_notch`, so it
/// **approaches the focus and never passes it**; `Tuning::min_distance` is
/// described in its own docs as a hygiene bound against denormals rather than a
/// control, and the effect is a camera that asymptotes onto a point it can
/// never fly through.
///
/// `0.1` because `zoom_per_notch` is `1.1`, so `distance / 1.1` and
/// `distance − 0.1 · distance` differ by under one percent on the first
/// notch: **the gesture feels unchanged at the moment it is changed**, and
/// only its behaviour far in diverges.
pub const TRANSLATE_FRACTION_PER_NOTCH: f32 = 0.1;

/// Translates the whole rig along the view direction by `notches`.
///
/// # What moves, and what happens at the degenerate cases
///
/// **The focus moves and the eye follows**, because the eye is
/// `focus + distance · eye_direction` and `distance` is untouched. So:
///
/// - **The eye never reaches the focus**, and cannot: they translate together
///   and their separation is invariant. That is the whole point — the old
///   dolly could only approach.
/// - **Flying through the ground happens and is correct.** A map viewer has no
///   collision and should not grow one; the ground is geometry, not a wall.
/// - **Flying outside the map** leaves `Orbit::near_far_containing` looking at
///   a box behind the camera, which `eden_render::controls` documents as
///   yielding a valid but empty frustum rather than an error — *"the camera is
///   legitimately looking away from it"*.
///
/// # The arm shrinks too, and that is a correction the measurement forced
///
/// **Translation alone is unusable.** Every speed in this system is a fraction
/// of the arm — `Tuning::fly_distance_fraction_per_second` is *"half a framing
/// distance per second"* and this constant is a tenth of one — so an arm that
/// never changes is a camera whose every control stays scaled to the whole map
/// forever. On the game's maps, one notch then moves **0.23 to 0.32 of a
/// map's long side at every zoom**, so four notches cross the map and no
/// number of them ever approaches anything. The old multiplicative dolly
/// avoided this by shrinking the arm, which is what made later notches finer.
///
/// So the wheel does **both**: the rig translates forward by a fraction of the
/// arm, and the arm scales by that same fraction. Approaching something makes
/// the next notch, and every WASD step, proportionally finer — while the
/// translation is what lets the camera pass through what it approaches, which
/// a dolly alone never could.
///
/// # The EYE moves twice as far as the focus, and the doc above does not say so
///
/// Stated because *"the rig translates forward by a fraction of the arm"* reads
/// as though everything moves by `step`, and the eye does not. Substituting:
///
/// ```text
/// eye' = focus' + distance' · dir
///      = (focus − step · dir) + distance · (1 − k·n) · dir      k = 0.1
///      = eye − 2 · (k·n·distance) · dir       = eye + 2 · step · forward
/// ```
///
/// One notch therefore moves the **eye** forward by `0.2 · distance` while
/// shrinking the arm to `0.9 · distance`. **That is the behaviour, not a
/// defect** — the ratio `eye travel / arm` is `0.2` at every scale, which is
/// what makes one notch feel the same on a `32 × 32` map and a `768 × 384` one,
/// and it is the property `Tuning::zoom_per_notch` is multiplicative for. It
/// matters more now that [`Drag::Look`] is the default gesture, because with
/// mouse-look the wheel reads as *"fly forward"* rather than as *"zoom"*, and
/// how far forward is exactly this number.
///
/// # Errors
///
/// [`ControlError`] if the translated pose is not one [`Orbit::new`] accepts —
/// a non-finite focus, which needs a non-finite `notches` to produce.
///
/// **Takes no [`Tuning`], and that is the point.** It did, for the arm clamp
/// the shrink needed; the arm no longer moves, so there is nothing here for a
/// bound to bound. A parameter nothing reads would suggest the wheel respects
/// `min_distance`/`max_distance`, which only the middle-drag arm does now.
pub fn translate_along_view(orbit: &Orbit, notches: f32) -> Result<Orbit, ControlError> {
    // `eye_direction` points focus -> eye, so forward is its negation.
    let direction = orbit.eye_direction();
    let step = notches * orbit.distance() * TRANSLATE_FRACTION_PER_NOTCH;
    let focus = orbit.focus();
    let mut moved = [0.0_f32; 3];
    for axis in 0..3 {
        let from = focus.get(axis).copied().unwrap_or(0.0);
        let along = direction.get(axis).copied().unwrap_or(0.0);
        if let Some(slot) = moved.get_mut(axis) {
            *slot = along.mul_add(-step, from);
        }
    }
    // ==== THE ARM IS KEPT. ====
    //
    // The arm is not also scaled by `1 - notches * 0.2`: `step` above is
    // already `notches * distance * fraction`, so the dolly is proportional to
    // the arm whether or not the arm moves.
    //
    // A shrinking arm would move the eye further than the focus, closing the two
    // together multiplicatively -- so the wheel would decelerate into a point it
    // cannot reach in any number of steps and could never pass; wider arm
    // bounds only move that wall.
    //
    // **The arm is invariant under the wheel**, so a notch is a constant step
    // at a given distance, the camera flies through what it points at, and only
    // middle-drag changes the arm. `Orbit::new` validates the pose; there is no
    // clamp to apply because nothing here changes the distance.
    Orbit::new(
        orbit.basis(),
        moved,
        orbit.yaw(),
        orbit.pitch(),
        orbit.distance(),
    )
}

/// The held movement keys as `InputFrame::fly`: `[right, up, forward]`.
///
/// # The axes are the ones `Orbit::apply` documents, not the ones they look like
///
/// **`forward` is the VIEW DIRECTION, pitch included** — look up and `W`
/// climbs. **`up` is WORLD up**, so `Space` rises whatever the camera is
/// looking at rather than tumbling with it. That pair is what makes WASD behave
/// the way every fly camera does, and it is `eden-render`'s decision rather
/// than this file's.
///
/// Opposed keys cancel, which is what a player holding both expects; the result
/// is not normalised, so a diagonal moves `√2` times as fast as a cardinal.
/// **That is deliberate and it is `Tuning`'s to change if it should not be**:
/// normalising here would put half of a speed decision in a file that does not
/// document speed.
pub const fn fly_from(keys: MoveKeys) -> [f32; 3] {
    [
        axis(keys.right, keys.left),
        axis(keys.up, keys.down),
        axis(keys.forward, keys.back),
    ]
}

/// One opposed pair of keys as `-1`, `0` or `+1`.
///
/// A free function rather than a closure so [`fly_from`] can stay `const`.
const fn axis(positive: bool, negative: bool) -> f32 {
    match (positive, negative) {
        (true, false) => 1.0,
        (false, true) => -1.0,
        _ => 0.0,
    }
}

/// Which movement keys are held this frame.
///
/// A struct rather than six `bool` arguments, because six positional booleans
/// at a call site is a transposition that compiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "six keys are six independent booleans, and the lint's own hazard -- a positional transposition at construction -- is what NAMED fields prevent. Packing them into flags would trade a readable call site for a bit pattern nobody can check by eye"
)]
pub struct MoveKeys {
    /// `W`.
    pub forward: bool,
    /// `S`.
    pub back: bool,
    /// `A`.
    pub left: bool,
    /// `D`.
    pub right: bool,
    /// `Space`.
    pub up: bool,
    /// `Ctrl`.
    pub down: bool,
    /// `Shift` -- move faster. **Not a direction**, so it is deliberately
    /// absent from [`fly_from`] and from [`MoveKeys::any`]: Shift alone must
    /// not make a frame count as movement, or holding it would keep the camera
    /// reporting motion while standing still.
    pub boost: bool,
}

impl MoveKeys {
    /// Whether any movement key is held.
    /// Whether any *direction* key is held. **`boost` is excluded on
    /// purpose** -- see its field docs.
    pub const fn any(self) -> bool {
        self.forward || self.back || self.left || self.right || self.up || self.down
    }
}

/// One frame of camera steering, taken from **egui's routing** rather than
/// from raw platform events.
///
/// Returns the moved orbit, or `None` when this frame moved nothing.
///
/// # Why this is the only steering path, and why it lives here
///
/// **It began as two.** `MapView` read `egui::RawInput` directly:
/// `Event::MouseMoved` for the drag delta and `wheel_notches(&input.events)`
/// for the wheel, asking *the platform* what happened instead of asking *egui
/// who owns the pointer*. Both halves were wrong:
///
/// - **Drag was dead.** egui-winit emits `MouseMoved` from
///   `DeviceEvent::MouseMotion`, which this platform does not forward, so the
///   accumulated delta was always `[0, 0]` and no drag could ever reach
///   `Orbit::apply`.
/// - **The wheel worked everywhere, including where it must not.** Reading the
///   raw events means scrolling the *map list* dollied the camera.
///
/// One cause, two symptoms: a surface that asks the OS what happened cannot
/// know whether a widget already claimed it. `response.drag_delta()` and
/// `response.hovered()` are that question, and they are correct by
/// construction rather than by remembering to check.
///
/// So the reading lives here, once, and `MapView` and `crate::explorer` both
/// call it — two steerers that must agree is *two copies of one
/// fact, and the copyable one drifts*.
/// The drag delta a gesture turns by, in points.
///
/// **The look and the orbit read raw motion only**.
/// Their press captures the pointer at once (`SurfaceHandler::camera_press`),
/// and the platform forwards device motion as `Event::MouseMoved` for the
/// whole gesture. That motion is unaccelerated, and it keeps arriving when the
/// hidden cursor sits at a screen edge. The accelerated cursor delta is never
/// mixed in: a frame with no raw motion turns by nothing. Raw motion is in
/// physical units, so it is divided by `pixels_per_point` to keep the look's
/// rate. The pan (the left button, which is also the world's click) keeps the
/// cursor delta.
fn gesture_delta(
    drag: Drag,
    cursor: egui::Vec2,
    events: &[egui::Event],
    pixels_per_point: f32,
) -> egui::Vec2 {
    if !matches!(drag, Drag::Look | Drag::Orbit) {
        return cursor;
    }
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    for event in events {
        if let egui::Event::MouseMoved(delta) = event {
            x += delta.x;
            y += delta.y;
        }
    }
    if pixels_per_point <= 0.0 {
        egui::Vec2::ZERO
    } else {
        egui::vec2(x / pixels_per_point, y / pixels_per_point)
    }
}

pub fn steer_orbit(
    ctx: &egui::Context,
    response: &egui::Response,
    orbit: &Orbit,
    viewport: &Viewport,
    tuning: &Tuning,
) -> Option<Orbit> {
    // SECONDARY looks, middle orbits, PRIMARY pans -- the
    // swap; `drag_for` owns the mapping and this must not restate it. **Asked of
    // the response,
    // not of the event stream**: this is the question that makes the whole
    // function correct, because egui answers it having already given the
    // gesture to whatever widget owns the pointer.
    let drag = drag_for(
        response.dragged_by(egui::PointerButton::Primary),
        response.dragged_by(egui::PointerButton::Secondary),
        response.dragged_by(egui::PointerButton::Middle),
    );
    // Read OUTSIDE `ctx.input`: `drag_delta` locks the input itself, and a
    // nested lock is what egui's deadlock detector panics on.
    let cursor = response.drag_delta();
    let delta =
        ctx.input(|input| gesture_delta(drag, cursor, &input.events, input.pixels_per_point));

    // The wheel counts only while the pointer is over the picture, so
    // scrolling the map list does not dolly a camera nobody is aiming at.
    let notches = if response.hovered() {
        ctx.input(|input| wheel_notches(&input.events))
    } else {
        0.0
    };

    // **Read whenever the keyboard is not spoken for, rather than only while
    // hovered.** A key is a global state and the pointer is somewhere else
    // while the other hand is on the keyboard, so requiring hover would stop
    // WASD whenever the cursor drifted off the picture.
    //
    // `wants_keyboard_input` is the guard, and it is not the explorer's.
    // `crate::explorer` reads keys unconditionally and says in its own docs
    // that this is *"safe only because this panel takes no keyboard focus"* --
    // a stated dependency, and the map viewer breaks it, because it has a
    // filter box. Typing `w` into it would otherwise walk the camera. Asking
    // egui who owns the keyboard is the same question the hover test asks
    // about the pointer, so both surfaces get the same answer for the same
    // reason.
    let keys = if ctx.egui_wants_keyboard_input() {
        MoveKeys::default()
    } else {
        ctx.input(|input| MoveKeys {
            forward: input.key_down(egui::Key::W),
            back: input.key_down(egui::Key::S),
            left: input.key_down(egui::Key::A),
            right: input.key_down(egui::Key::D),
            up: input.key_down(egui::Key::Space),
            down: input.modifiers.ctrl,
            boost: input.modifiers.shift,
        })
    };

    let dragging =
        matches!(drag, Drag::Look | Drag::Orbit | Drag::Pan) && (delta.x != 0.0 || delta.y != 0.0);
    if !dragging && notches == 0.0 && !keys.any() {
        return None;
    }

    let mut moved = *orbit;
    // **The wheel is handled OUTSIDE `apply`, and that is the rule
    // made concrete.** `Orbit::apply`'s wheel divides the arm length, so it
    // approaches the focus and can never pass it; translating flies through.
    // It is done first so the drag and the keys act on the pose the wheel
    // produced, which is the order the user performed them in.
    if notches != 0.0 {
        match translate_along_view(&moved, notches) {
            Ok(flown) => moved = flown,
            Err(error) => {
                tracing::warn!(%error, "map camera: the wheel was refused");
            }
        }
    }
    let frame = input_frame(
        drag,
        [delta.x, delta.y],
        fly_from(keys),
        keys.boost,
        // Zero: the wheel has already been spent as a translation above, and
        // passing it here as well would dolly AND fly on one notch.
        0.0,
        frame_seconds(ctx),
    );
    if let Err(error) = moved.apply(&frame, viewport, tuning) {
        // `apply` leaves the orbit untouched on error, so one bad frame cannot
        // poison the next.
        tracing::warn!(%error, "map camera: this frame's input was refused");
    }
    Some(moved)
}

/// The longest frame a camera step may cover, in seconds. The viewer sleeps
/// between gestures, so the first frame after a pause measures the pause.
pub const MAX_FRAME_SECONDS: f32 = 0.1;

/// This frame's real duration, capped at [`MAX_FRAME_SECONDS`].
///
/// `unstable_dt`, the gap between egui-winit's `RawInput::time` stamps, and
/// not `stable_dt`: that is egui's `predicted_dt` (a constant 1/60) unless the
/// previous frame requested an immediate repaint, which Eden never does, so
/// fly and glide speed scaled with frame rate.
pub fn frame_seconds(ctx: &egui::Context) -> f32 {
    let seconds = ctx.input(|input| input.unstable_dt);
    if seconds.is_finite() {
        seconds.clamp(0.0, MAX_FRAME_SECONDS)
    } else {
        0.0
    }
}

/// How long a double-click glide takes, in seconds.
///
/// Eden's number: long enough to read as travel rather than a cut, short
/// enough not to be waited on.
pub const GLIDE_SECONDS: f32 = 0.4;

/// The arm a glide ends on, as a fraction of the eye's distance to the point
/// clicked: `0.5` closes half the gap, so repeated double-clicks home in.
pub const GLIDE_DOLLY_FRACTION: f32 = 0.5;

/// The arm at which a sphere of `radius` fills a vertical
/// field of view `fov_y` (`radius / sin(fov_y / 2)`), within the viewer's arm
/// bounds. **OURS** (the explorer's prop focus).
#[must_use]
pub fn fit_distance(radius: f32, fov_y: f32) -> f32 {
    let tuning = map_tuning();
    let half = (fov_y * 0.5).sin();
    let fit = if half > 0.0 && radius.is_finite() {
        radius.max(0.0) / half
    } else {
        tuning.min_distance
    };
    fit.clamp(tuning.min_distance, tuning.max_distance)
}

/// A click glide's ask: the pixel, the pose and vertical field of view, and the
/// extent of the frame it was asked of.
type GlideAsk = ([u32; 2], (Orbit, f32), [u32; 2]);

/// The map explorer's double-click camera aid: **double-click anything drawn and
/// the camera glides there** — the focus becomes the world point under the
/// pointer and the arm closes by [`GLIDE_DOLLY_FRACTION`], at the same yaw and
/// pitch, so the point lands in the middle of the screen.
///
/// # An explorer aid, NOT gameplay picking
///
/// The point comes from a depth texel read back from the frame
/// (`eden_render::depth_pick`) and unprojected through EDEN's projection
/// (`eden_render::camera::unproject_depth`). The gameplay pick stays exact and on the
/// game's own matrices; nothing here may feed it.
///
/// # The three calls, per frame
///
/// 1. [`ClickGlide::on_input`] after steering: a double-click returns the pixel
///    to ask the renderer's depth for, and remembers the pose that frame was
///    drawn with — the result comes back a frame or two later, and must be
///    unprojected through the camera that drew it, not the current one.
/// 2. [`ClickGlide::on_depth`] when the sample arrives.
/// 3. [`ClickGlide::advance`] every frame: the pose for this frame while a
///    glide runs. Any steering cancels it — the user took the camera back.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClickGlide {
    /// The pixel asked for, and the pose, vertical field of view and extent
    /// the frame it was asked of was drawn with.
    awaiting: Option<GlideAsk>,
    glide: Option<Glide>,
}

/// One running glide. A function of elapsed time only, so the path does not
/// depend on the frame rate.
#[derive(Debug, Clone, Copy)]
pub struct Glide {
    from: Orbit,
    to_focus: [f32; 3],
    to_distance: f32,
    elapsed: f32,
}

impl ClickGlide {
    /// Reads this frame's double-click and cancels a glide the user steered
    /// out of. Returns the pixel to request the depth of, in physical pixels
    /// from the window's top-left — the 3D is drawn across the whole window,
    /// so window coordinates are framebuffer coordinates.
    ///
    /// `orbit` and `fov_y` are the pose and vertical field of view this
    /// frame is drawn with; `extent` the window's physical size.
    pub fn on_input(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        (orbit, fov_y): (&Orbit, f32),
        extent: [u32; 2],
        steered: bool,
    ) -> Option<[u32; 2]> {
        if steered {
            self.glide = None;
        }
        if !response.double_clicked_by(egui::PointerButton::Primary) {
            return None;
        }
        let pos = response
            .interact_pointer_pos()
            .or_else(|| ctx.input(|input| input.pointer.interact_pos()))?;
        let pixel = pointer_pixel(pos, ctx.pixels_per_point(), extent)?;
        self.awaiting = Some((pixel, (*orbit, fov_y), extent));
        Some(pixel)
    }

    /// The depth for the pixel [`ClickGlide::on_input`] asked for arrived.
    /// Starts a glide from `current` to the point, or does nothing when the
    /// pixel showed nothing: the sky, or a sample for a request that was not
    /// this one.
    ///
    /// `water_z` is the sea's world `z` when the map has water. Water writes
    /// no depth, so a ray that crosses the surface before it reaches what the
    /// depth says it hit is a click on the water.
    pub fn on_depth(
        &mut self,
        pixel: [u32; 2],
        extent: [u32; 2],
        depth: f32,
        water_z: Option<f32>,
        current: &Orbit,
    ) {
        let Some((asked, drawn_with, drawn_extent)) = self.awaiting else {
            return;
        };
        if asked != pixel || drawn_extent != extent {
            return;
        }
        self.awaiting = None;
        let (pose, fov_y) = drawn_with;
        let point = pick_point_at((&pose, fov_y), pixel, extent, depth, water_z);
        // What each glide aimed at, for a report of one that lands
        // wrong (the live depth is the one input a headless check lacks).
        tracing::info!(
            ?pixel,
            ?extent,
            depth,
            fov_y,
            ?water_z,
            ?point,
            eye = ?pose.eye(),
            "map camera: double-click glide target"
        );
        if let Some(point) = point {
            self.glide = Some(Glide::toward(current, point));
        }
    }

    /// This frame's pose while a glide runs, advanced by `seconds`; `None`
    /// when nothing is gliding. The glide ends itself on its last frame.
    pub fn advance(&mut self, seconds: f32) -> Option<Orbit> {
        let glide = self.glide.as_mut()?;
        glide.elapsed += seconds.max(0.0);
        let pose = glide.pose();
        if glide.finished() {
            self.glide = None;
        }
        pose
    }

    /// Eases the focus onto a selected prop's box centre
    /// `centre` (radius `radius`, the box's half-diagonal), the arm fitted so
    /// the box fills the `fov_y` view ([`fit_distance`]), or kept when it
    /// already fits. Yaw and pitch are kept. Cancels a pending depth glide.
    pub fn focus_on(&mut self, from: &Orbit, centre: [f32; 3], radius: f32, fov_y: f32) {
        self.awaiting = None;
        let fit = fit_distance(radius, fov_y);
        let to_distance = if from.distance() >= fit {
            from.distance()
        } else {
            fit
        };
        self.glide = Some(Glide {
            from: *from,
            to_focus: centre,
            to_distance,
            elapsed: 0.0,
        });
    }

    /// Whether a depth is awaited or a glide is running: the window must keep
    /// drawing while this holds, or it sleeps on a half-finished glide.
    pub const fn is_busy(&self) -> bool {
        self.awaiting.is_some() || self.glide.is_some()
    }
}

impl Glide {
    /// From `from` to focus on `point`, the arm closed to
    /// [`GLIDE_DOLLY_FRACTION`] of the eye's distance to it, clamped to the
    /// viewer's arm bounds. Yaw and pitch are kept, so the point ends centred.
    pub fn toward(from: &Orbit, point: [f32; 3]) -> Self {
        let reach = distance(from.eye(), point);
        let tuning = map_tuning();
        let to_distance =
            (reach * GLIDE_DOLLY_FRACTION).clamp(tuning.min_distance, tuning.max_distance);
        Self {
            from: *from,
            to_focus: point,
            to_distance,
            elapsed: 0.0,
        }
    }

    fn finished(&self) -> bool {
        self.elapsed >= GLIDE_SECONDS
    }

    /// The pose at `elapsed`: focus eased linearly, the arm eased
    /// geometrically — a dolly that halves the distance should look the same
    /// at every scale.
    pub fn pose(&self) -> Option<Orbit> {
        let s = ease_out((self.elapsed / GLIDE_SECONDS).clamp(0.0, 1.0));
        let [fx, fy, fz] = self.from.focus();
        let [tx, ty, tz] = self.to_focus;
        let focus = [
            (tx - fx).mul_add(s, fx),
            (ty - fy).mul_add(s, fy),
            (tz - fz).mul_add(s, fz),
        ];
        let distance = self.from.distance() * (self.to_distance / self.from.distance()).powf(s);
        Orbit::new(
            self.from.basis(),
            focus,
            self.from.yaw(),
            self.from.pitch(),
            distance,
        )
        .ok()
    }
}

/// The double-click glide end to end on the CPU, for a pixel whose true world
/// point is `truth`. The depth the frame would hold there comes from the DRAWN
/// camera (`orbit` at the viewer's `fov_y`), the glide unprojects it at
/// `pick_fov` ([`pick_point_at`]; live, the drawn one, before the fix
/// [`FOV_Y`]), and the glide runs to its end. Returns how far the picked point
/// is from `truth` and where `truth` lands on screen after the glide, in NDC
/// (`(0, 0)` is the centre the glide promises).
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn glide_check(
    (orbit, fov_y, pick_fov): (&Orbit, f32, f32),
    extent: [u32; 2],
    pixel: [u32; 2],
    truth: [f32; 3],
) -> Option<(f32, [f32; 2])> {
    let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
    let aspect = pixels(extent[0]) / pixels(extent[1]);
    let clip = |o: &Orbit| -> Option<[f32; 4]> {
        let m = eden_render::camera::camera(
            o.eye(),
            o.focus(),
            o.basis().up(),
            fov_y,
            aspect,
            near,
            far,
        )
        .ok()?
        .to_col_major_array();
        let v = [truth[0], truth[1], truth[2], 1.0];
        // Column-major: column `c`'s row `r` times `v[c]`, summed over `c`.
        let row = |r: usize| {
            m.as_chunks::<4>()
                .0
                .iter()
                .zip(v)
                .map(|(col, x)| col.get(r).copied().unwrap_or(0.0) * x)
                .sum::<f32>()
        };
        Some([row(0), row(1), row(2), row(3)])
    };
    let before = clip(orbit)?;
    let depth = before[2] / before[3];
    let picked = pick_point_at((orbit, pick_fov), pixel, extent, depth, None)?;
    let mut glide = Glide::toward(orbit, picked);
    glide.elapsed = GLIDE_SECONDS;
    let after = clip(&glide.pose()?)?;
    Some((
        distance(picked, truth),
        [after[0] / after[3], after[1] / after[3]],
    ))
}

/// `1 - (1 - t)^3`: fast off the mark, settling onto the target.
fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// A pointer position in egui points as a framebuffer pixel, or `None` off the
/// window.
pub fn pointer_pixel(pos: egui::Pos2, pixels_per_point: f32, extent: [u32; 2]) -> Option<[u32; 2]> {
    let x = (pos.x * pixels_per_point).floor();
    let y = (pos.y * pixels_per_point).floor();
    let inside = x >= 0.0 && y >= 0.0 && x < pixels(extent[0]) && y < pixels(extent[1]);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "floored, non-negative and below a u16-sized extent, checked just above"
    )]
    inside.then_some([x as u32, y as u32])
}

/// The world point a depth sample shows, through the pose it was drawn with,
/// or the water surface where the ray crosses it first.
///
/// `None` for the sky: nothing wrote depth and no water was crossed.
///
/// At the viewer's default field of view ([`FOV_Y`]); [`pick_point_at`]
/// takes the one the frame was drawn with. Test-only since triage moved to
/// `pick_point_at`.
#[cfg(test)]
pub fn pick_point(
    drawn_with: &Orbit,
    pixel: [u32; 2],
    extent: [u32; 2],
    depth: f32,
    water_z: Option<f32>,
) -> Option<[f32; 3]> {
    pick_point_at((drawn_with, FOV_Y), pixel, extent, depth, water_z)
}

/// `pick_point` through the pose AND the vertical field of view the frame
/// was drawn with (else double-click-to-move lands the camera at the
/// wrong position): the frame draws at the viewer's
/// `MapView::fov_y` (the Options *Camera field of view*, a cinematic's),
/// and an unprojection at the default [`FOV_Y`] put the glide's point up to
/// 3506 units off on Kamadan at a 90° camera FOV, 223 px from the centre
/// after the glide (the test-only `glide_check`'s measure).
pub fn pick_point_at(
    (drawn_with, fov_y): (&Orbit, f32),
    pixel: [u32; 2],
    extent: [u32; 2],
    depth: f32,
    water_z: Option<f32>,
) -> Option<[f32; 3]> {
    let view = pick_view_at(drawn_with, extent, fov_y);
    let size = [pixels(extent[0]), pixels(extent[1])];
    let at = [pixels(pixel[0]), pixels(pixel[1])];
    let hit = eden_render::camera::unproject_depth(&view, at, size, depth);
    let water = water_z.and_then(|z| {
        let (eye, dir) = eden_render::camera::view_ray(&view, at, size)?;
        water_crossing(eye, dir, z)
    });
    match (hit, water) {
        (Some(hit), Some((surface, t))) => {
            let range = distance(hit, view.eye);
            Some(if t < range { surface } else { hit })
        }
        (hit, water) => hit.or(water.map(|(surface, _)| surface)),
    }
}

/// The camera `drawn_with` as `eden_render::camera`'s picking view, at the
/// window `extent` and the vertical field of view `fov_y` the frame was drawn
/// with. (The default-FOV `pick_view` went with its last caller, triage.)
pub fn pick_view_at(
    drawn_with: &Orbit,
    extent: [u32; 2],
    fov_y: f32,
) -> eden_render::camera::PickView {
    let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
    eden_render::camera::PickView {
        eye: drawn_with.eye(),
        target: drawn_with.focus(),
        up: drawn_with.basis().up(),
        fov_y_radians: fov_y,
        aspect: pixels(extent[0]) / pixels(extent[1]),
        near,
        far,
    }
}

/// Where a ray from an eye ABOVE the water crosses the surface at world `z`,
/// with the distance along the ray; `None` from below it or looking up.
/// The game's up is `-Z`, so "above" is `eye.z < z` and "down" is `dir.z > 0`.
fn water_crossing(eye: [f32; 3], dir: [f32; 3], z: f32) -> Option<([f32; 3], f32)> {
    let ([ex, ey, ez], [dx, dy, dz]) = (eye, dir);
    if ez >= z || dz <= 0.0 {
        return None;
    }
    let t = (z - ez) / dz;
    (t.is_finite() && t <= eden_render::camera::CLIENT_Z_FAR)
        .then_some(([dx.mul_add(t, ex), dy.mul_add(t, ey), z], t))
}

/// The distance between two points.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    (ax - bx).hypot(ay - by).hypot(az - bz)
}

#[cfg(test)]
mod tests;
