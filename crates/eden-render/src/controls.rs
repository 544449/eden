//! Moving the camera: orbit, pan, dolly and fly, as arithmetic over an
//! accumulated input state.
//!
//! [`crate::camera`] *derives* a camera from a bounding box — one framing,
//! computed once, with nothing to steer. This module is the other half: an
//! [`Orbit`] the caller carries between frames, fed an [`InputFrame`] and asked
//! for a [`Camera`].
//!
//! # This is an explorer's camera, and deliberately NOT the client's
//!
//! The retail client's camera collides with the map, so the view does not enter
//! a wall. None of its behaviour is reproduced here — no collision, no follow,
//! no spring, no agent-relative framing.
//!
//! That is a decision rather than an omission. A behaviour-compatible camera is
//! a separate and much larger question, answerable only against the client; a
//! tool for looking at a decoded map is answerable against arithmetic. Putting
//! the first inside the second would bake a game quirk into a general-purpose
//! type and give a wrong picture two candidate causes instead of one.
//!
//! # Input state in, view matrix out — no input library, no window
//!
//! Nothing here names `winit`, an event loop, a key code or a mouse button.
//! [`InputFrame`] is an *accumulated* state — pointer delta, wheel notches,
//! which drag is in progress, three movement axes and a frame time — so the
//! whole module is exercisable with literals, which is what every test below
//! does. The composition root decides that some particular button means
//! [`Drag::Orbit`]; this module never learns which one.
//!
//! # Where the coordinate convention lives: in the CALLER, as data
//!
//! Eden's world space **is** the game's, and no crate re-bases the
//! data. This module knows no axis. [`OrbitBasis`] takes two vectors,
//! `up` and `azimuth_zero`, exactly as
//! [`GridPlacement`](crate::terrain::GridPlacement) takes four step vectors and
//! [`SceneCamera::up`](crate::SceneCamera) is a parameter: the fact that the game's
//! world up is `(0, 0, −1)` is the composition root's to state.
//!
//! **And the rotation direction is stated as a map between those two supplied
//! vectors, never as "clockwise".** At yaw `0` the eye sits along
//! `azimuth_zero`; at yaw `π/2` it sits along
//! `azimuth_quarter = cross(up, azimuth_zero)`. A
//! mirrored render is *plausible* on symmetric geometry, so a handedness error
//! here would not announce itself — a sentence like "increasing yaw turns the
//! camera clockwise" is unfalsifiable without first fixing a handedness this
//! project has deliberately not fixed, whereas
//! [`yaw_moves_the_eye_from_the_zero_axis_toward_the_quarter_axis`] is a test.
//!
//! [`yaw_moves_the_eye_from_the_zero_axis_toward_the_quarter_axis`]: #
//!
//! # TWO principles govern the pointer gestures, and which one applies is the
//! whole difference between [`Drag::Look`] and [`Drag::Orbit`]
//!
//! **Pan and orbit GRAB the world**: the point under the cursor follows the
//! cursor. That single rule fixes every sign below, which is why they are not
//! independent choices:
//!
//! | gesture | the world does | so the camera does |
//! |---|---|---|
//! | pan right | slides right | moves to its own left, `focus −= right · Δx` |
//! | pan down | slides down | rises, `focus += up_view · Δy` |
//! | orbit right | its near face turns right | swings left around the focus, `yaw += Δx` |
//! | orbit down | its top tips toward you | rises, `pitch += Δy` |
//!
//! **Look AIMS THE CAMERA**, which is the opposite principle and has to be
//! stated as such rather than folded into the table: the world does not follow
//! the cursor, the *view* does. Drag right and the camera turns right, so the
//! world slides left under it.
//!
//! **The arithmetic is nevertheless identical** — `yaw += Δx`, `pitch += Δy`,
//! the same two lines with the same two signs — because rotating the eye about
//! the focus and rotating the view about the eye are one rotation seen from its
//! two ends. **All that differs is which end is held still**, and
//! [`Orbit::apply`]'s [`Drag::Look`] arm is exactly the [`Drag::Orbit`] arm plus
//! one restatement of the focus. Working the signs out twice would be inventing
//! a second chance to get them opposite.
//!
//! Pointer deltas are `+x` right and **`+y` down**, which is the near-universal
//! convention for pointer devices and is stated because it is the one input
//! contract a caller can get silently backwards.
//!
//! # What is NOT in here
//!
//! No easing, no inertia, no smoothing, no key repeat, no gesture recognition.
//! Those need a clock and a policy, and both belong to whoever owns the event
//! loop. This module is a pure function of `(state, input) → state` plus the
//! projection it already shares with [`crate::camera`].

use eden_math::v3::{cross, dot};

use crate::camera::{Camera, ProjectionError, framing_distance, unit};

/// The pitch clamp: `π/2 − 0.01` radians, about **89.43°** from the horizon.
///
/// # Why the pole itself is excluded — this half is not a preference
///
/// At the pole the eye axis is parallel to `up`, so `cross(up, forward)` is the
/// zero vector, the view has no `+X` axis, and `eden_math::look_at` returns
/// `UpParallelToView`. There is no camera there to clamp *to*: the domain ends.
///
/// # Why the clamp is 0.01 rad short of it, and not 1e-6 or 5°
///
/// `look_at` normalises `cross(up, forward)`, whose length is `cos(pitch)`. Its
/// three components are differences of products of unit-magnitude numbers, so
/// each carries an absolute error of order `f32::EPSILON ≈ 1.2e−7`; the
/// resulting **angular** error in the view's `right` axis — a roll of the whole
/// picture — is therefore about `1.2e−7 / cos(pitch)`.
///
/// So `cos(pitch)` is the conditioning number of the view basis, and the clamp
/// is a floor under it. At `π/2 − 0.01` it is `0.0099998`, giving a roll error
/// near `1.2e−5` rad — **a hundred times inside the `1e−3` rad tolerance
/// [`crate::camera::frame_bounding_box`] already treats as "a caller
/// normalising in `f32`"**, which is the only other angular threshold in this
/// crate and is therefore the one worth agreeing with.
///
/// Read the other way: a clamp at `1e−6` rad from the pole would leave
/// `cos(pitch) = 1e−6` and a roll error of `0.12` rad — seven degrees of
/// picture roll from rounding alone, arriving as a mysterious tilt rather than
/// as an error. `the_pitch_clamp_keeps_the_view_basis_well_conditioned` is the
/// test that pins the floor rather than the angle, so a later change to the
/// constant is checked against the reason instead of against itself.
pub const PITCH_LIMIT: f32 = std::f32::consts::FRAC_PI_2 - 0.01;

/// Why a control could not be built, or why an input frame was refused.
///
/// Every variant means the arguments do not describe a control. Returning them
/// is what keeps a `NaN` out of the orbit state, where it is unrecoverable:
/// once `focus` is `NaN` every subsequent frame is `NaN` too, and the symptom
/// is an empty picture with no diagnostic — the failure
/// [`crate::camera`] already records as the one that gets misattributed to the
/// decoder.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ControlError {
    /// A component of a vector, an input or a tuning value is `NaN` or
    /// infinite. `what` names the input, not the caller.
    #[error("the control input `{what}` is not finite")]
    NotFinite {
        /// Which input: `"up"`, `"focus"`, `"pointer_delta"`, `"seconds"`, …
        what: &'static str,
    },
    /// `up` and `azimuth_zero` are parallel, or one of them is zero, so the
    /// orbit has no azimuth to measure yaw from.
    #[error("`up` and `azimuth_zero` are parallel, or one of them is zero")]
    BasisDegenerate,
    /// The orbit distance is not a positive finite number. Zero is refused as
    /// well as negative: an eye at the focus has no view direction.
    #[error("the orbit distance {0} is not positive and finite")]
    Distance(f32),
    /// A [`Viewport`] argument is not usable. `what` names the argument.
    #[error("the viewport argument `{what}` is not usable")]
    Viewport {
        /// Which argument: `"width_px"`, `"height_px"` or `"fov_y_radians"`.
        what: &'static str,
    },
    /// A [`Tuning`] field is not usable. `what` names the field.
    #[error("the tuning field `{what}` is not usable")]
    Tuning {
        /// Which field: `"zoom_per_notch"`, `"min_distance"`, ….
        what: &'static str,
    },
    /// The bounding box is empty, not finite, or `min` is not below `max`.
    #[error("the bounding box does not describe a subject to frame")]
    EmptyBoundingBox,
}

/// The two vectors an orbit measures its angles against, orthonormalised once.
///
/// **This is where the coordinate convention enters, and it enters as data.**
/// The caller supplies the game's world up and whichever horizontal direction it
/// wants yaw `0` to mean; this type names neither.
///
/// - the eye sits along [`azimuth_zero`](Self::azimuth_zero) at yaw `0`,
/// - and along [`azimuth_quarter`](Self::azimuth_quarter) at yaw `π/2`,
///
/// both measured **from the focus**, with pitch `0`. That pair of sentences is
/// the whole definition of the yaw direction, and it is deliberately expressed
/// as a map between the caller's own vectors rather than as a handedness label
/// (`eden_math::matrix`'s argument that a handedness label
/// describes the space you view the world *from*).
///
/// # `azimuth_zero` need not be perpendicular to `up`
///
/// Only its perpendicular component is used, so a caller may hand over any
/// convenient direction — a map's north edge, a spawn point's facing — without
/// first projecting it. This mirrors `eden_math::look_at`, which uses only the
/// perpendicular component of its `up`, and it exists for the same reason: the
/// alternative is a caller writing its own projection and getting it wrong once.
#[derive(Debug, Clone, Copy)]
pub struct OrbitBasis {
    /// Unit.
    up: [f32; 3],
    /// Unit, perpendicular to `up`.
    azimuth_zero: [f32; 3],
    /// `cross(up, azimuth_zero)`; unit, perpendicular to both.
    azimuth_quarter: [f32; 3],
}

impl OrbitBasis {
    /// Orthonormalises `up` and `azimuth_zero` into an orbit basis.
    ///
    /// # Errors
    ///
    /// [`ControlError::NotFinite`] if any component is `NaN` or infinite, and
    /// [`ControlError::BasisDegenerate`] if the two are parallel or either is
    /// the zero vector — in which case there is no azimuth plane and no angle
    /// to measure.
    pub fn new(up: [f32; 3], azimuth_zero: [f32; 3]) -> Result<Self, ControlError> {
        if !up.iter().all(|v| v.is_finite()) {
            return Err(ControlError::NotFinite { what: "up" });
        }
        if !azimuth_zero.iter().all(|v| v.is_finite()) {
            return Err(ControlError::NotFinite {
                what: "azimuth_zero",
            });
        }
        let up = unit(up).ok_or(ControlError::BasisDegenerate)?;
        // Gram-Schmidt: keep only the part of `azimuth_zero` in the plane
        // perpendicular to `up`. Parallel inputs leave nothing, which is the
        // degenerate case.
        let along = dot(azimuth_zero, up);
        let flattened = [
            azimuth_zero[0] - along * up[0],
            azimuth_zero[1] - along * up[1],
            azimuth_zero[2] - along * up[2],
        ];
        let azimuth_zero = unit(flattened).ok_or(ControlError::BasisDegenerate)?;
        Ok(Self {
            up,
            azimuth_zero,
            azimuth_quarter: cross(up, azimuth_zero),
        })
    }

    /// The orbit's up axis, normalised. Yaw is measured about it and pitch
    /// toward it.
    #[must_use]
    pub const fn up(&self) -> [f32; 3] {
        self.up
    }

    /// The direction from the focus toward the eye at yaw `0`, pitch `0`.
    #[must_use]
    pub const fn azimuth_zero(&self) -> [f32; 3] {
        self.azimuth_zero
    }

    /// The direction from the focus toward the eye at yaw `π/2`, pitch `0`:
    /// `cross(up, azimuth_zero)`.
    #[must_use]
    pub const fn azimuth_quarter(&self) -> [f32; 3] {
        self.azimuth_quarter
    }
}

/// The frame the picture is drawn into: its size in pixels and its vertical
/// field of view.
///
/// Two of the four controls need it, for different reasons. **Pan needs it to
/// track the cursor**: a drag of one pixel must move the world by exactly the
/// world distance one pixel covers at the focus, and that number is
/// [`world_per_pixel`](Self::world_per_pixel). The projection needs the aspect
/// ratio and the field of view.
///
/// It is a per-frame fact rather than a tuning value because a window is
/// resized while the program runs, which is also why it is a separate argument
/// from [`Tuning`] rather than a field in it.
#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    width_px: f32,
    height_px: f32,
    fov_y_radians: f32,
}

impl Viewport {
    /// Validates a viewport.
    ///
    /// # Errors
    ///
    /// [`ControlError::Viewport`] naming the first argument that is not finite
    /// and positive, or a field of view that is not below `π`.
    pub fn new(width_px: f32, height_px: f32, fov_y_radians: f32) -> Result<Self, ControlError> {
        for (what, value) in [
            ("width_px", width_px),
            ("height_px", height_px),
            ("fov_y_radians", fov_y_radians),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(ControlError::Viewport { what });
            }
        }
        if fov_y_radians >= std::f32::consts::PI {
            return Err(ControlError::Viewport {
                what: "fov_y_radians",
            });
        }
        Ok(Self {
            width_px,
            height_px,
            fov_y_radians,
        })
    }

    /// Width in pixels.
    #[must_use]
    pub const fn width_px(&self) -> f32 {
        self.width_px
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height_px(&self) -> f32 {
        self.height_px
    }

    /// Vertical field of view, in radians.
    #[must_use]
    pub const fn fov_y_radians(&self) -> f32 {
        self.fov_y_radians
    }

    /// Width over height, for [`crate::camera::perspective`].
    #[must_use]
    pub fn aspect(&self) -> f32 {
        self.width_px / self.height_px
    }

    /// World units covered by one pixel, in the plane through a point
    /// `distance` in front of the camera.
    ///
    /// The view plane at `distance` is `2 · distance · tan(fov/2)` tall and is
    /// drawn into `height_px` pixels, so one pixel is that quotient. It is the
    /// entire content of "the pan tracks the cursor", and it is public because
    /// anything else measuring screen distances in world units — a picker, a
    /// gizmo, a scale bar — needs the same number and must not derive a second
    /// copy of it.
    #[must_use]
    pub fn world_per_pixel(&self, distance: f32) -> f32 {
        2.0 * distance * (self.fov_y_radians / 2.0).tan() / self.height_px
    }
}

/// Which pointer drag is in progress, named by what it DOES.
///
/// Not by which button is held: a button is the composition root's business,
/// and naming one here would put a mouse in a crate that must not know about
/// input devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Drag {
    /// The pointer is not dragging; `pointer_delta` is ignored.
    #[default]
    None,
    /// Swing the eye around the focus. **The focus is held**; the eye moves.
    ///
    /// This is the turntable: useful for inspecting a prop, wrong for flying
    /// around a world, because nothing about it can turn the camera in place.
    Orbit,
    /// Turn the view about the eye. **The eye is held**; the focus moves.
    ///
    /// The same rotation as [`Orbit`](Self::Orbit) with the invariant swapped —
    /// see the module docs — and the reason `Orbit` is not the only rotation
    /// here. A camera whose only rotation is about a focus tens of thousands of
    /// units away is a turntable pointed at a distant object, which is what the
    /// map viewer was before this variant existed.
    Look,
    /// Slide the focus in the camera's own plane.
    Pan,
}

/// Everything that happened to the input devices since the last frame,
/// accumulated.
///
/// **Accumulated, not eventwise**, which is what makes this module testable
/// with literals: whoever owns the event loop sums the pointer motion and the
/// wheel notches over the frame and hands over the totals. A frame in which
/// nothing happened is [`InputFrame::default`] plus a `seconds`, and applying
/// it is a no-op.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct InputFrame {
    /// Pointer motion since the last frame, in pointer units (pixels):
    /// **`+x` right, `+y` down**. Ignored unless `drag` is
    /// [`Drag::Look`], [`Drag::Orbit`] or [`Drag::Pan`].
    pub pointer_delta: [f32; 2],
    /// Which drag the pointer motion means.
    pub drag: Drag,
    /// Wheel notches since the last frame. **Positive zooms in** — the
    /// direction a wheel is pushed to bring a subject closer on every desktop
    /// this will run on.
    pub wheel_notches: f32,
    /// Free movement, camera-relative and held-key shaped:
    /// `[right, up, forward]`, each conventionally in `-1..=1`. See
    /// [`Orbit::apply`] for the axes.
    ///
    /// **`forward` is the VIEW direction, pitch included** — look up and it
    /// climbs. **`up` is WORLD up**, so vertical thrust does not tumble with
    /// the camera. `right` is horizontal at every pitch by construction.
    pub fly: [f32; 3],
    /// Whether the "move faster" modifier is held — conventionally `Shift`.
    ///
    /// Scales `fly` by [`Tuning::fly_boost_multiplier`] and **nothing else**:
    /// not the pointer drags, which are per-frame totals a modifier has no
    /// business rescaling, and not the wheel, whose notch is already a fixed
    /// proportion of the arm.
    ///
    /// A separate `bool` rather than a fourth `fly` component because it is not
    /// an axis: it has no direction and does not cancel against anything.
    pub fly_boost: bool,
    /// Seconds since the previous frame. Scales `fly` and nothing else —
    /// pointer and wheel deltas are already per-frame totals, so multiplying
    /// them by a frame time would make the same physical gesture do different
    /// things at different frame rates.
    pub seconds: f32,
}

/// How far each input moves the camera, and the range the dolly is held in.
///
/// Every default below is stated with its derivation, because a sensitivity
/// nobody can argue with is a sensitivity nobody can correct.
#[derive(Debug, Clone, Copy)]
pub struct Tuning {
    /// Radians of yaw or pitch per pointer unit. Default `0.005`.
    ///
    /// A full turn is then `2π / 0.005 ≈ 1,257` pixels — about one screen
    /// width on the displays this runs on, so a full orbit is one comfortable
    /// drag. Deliberately **not** derived from [`Viewport::width_px`]: pan is
    /// resolution-dependent because tracking the cursor *requires* it, and
    /// making orbit resolution-dependent as well would mean a window resize
    /// silently changed how far a drag turns.
    pub orbit_radians_per_pointer_unit: f32,
    /// Radians of yaw or pitch per pointer unit for [`Drag::Look`].
    /// Default `0.001` — a revolution in `2π / 0.001 ≈ 6,283` pointer units,
    /// about **five screen widths** at 1,280, and a fifth of orbit's gain.
    ///
    /// **Separate from [`Tuning::orbit_radians_per_pointer_unit`], and the
    /// difference is not taste.** Orbiting sweeps the eye *around* something
    /// being watched, so one screen width per revolution is a comfortable
    /// sweep. Looking rotates the view *about* the eye, so the same gain is a
    /// full 360° head-turn per screen width and every small movement whips the
    /// world past. `Drag::Look` is the `Drag::Orbit` arm plus one line, and
    /// sharing the arm is correct; sharing the gain is not.
    ///
    /// This number is Eden's, not the client's.
    pub look_radians_per_pointer_unit: f32,
    /// The factor the distance is **divided** by per notch of zoom-in.
    /// Default `1.1`.
    ///
    /// Ten notches then change the framing by `1.1¹⁰ ≈ 2.6×`, which is roughly
    /// one comfortable scroll per doubling. See [`Orbit::apply`] for why the
    /// dolly is multiplicative rather than a step in world units.
    pub zoom_per_notch: f32,
    /// How far one second of held [`InputFrame::fly`] moves the focus, as a
    /// fraction of the current distance. Default `0.5`.
    ///
    /// A fraction rather than a speed, for the same reason the dolly is
    /// multiplicative: the useful unit is the framed extent, not world units.
    /// Half a framing distance per second reads the same on a 32 × 32 map and
    /// on a 768 × 384 one, where a fixed speed would be a crawl on one and a
    /// teleport on the other.
    pub fly_distance_fraction_per_second: f32,
    /// What [`InputFrame::fly_boost`] multiplies the fly speed by. Default
    /// `4.0`.
    ///
    /// # A multiplier on the FRACTION, not a world-unit term
    ///
    /// Deliberate, and it is the whole reason this is a factor rather than an
    /// added speed. [`fly_distance_fraction_per_second`](Self::fly_distance_fraction_per_second)
    /// is a fraction of the arm precisely so that *"half a framing distance per
    /// second reads the same on a 32 × 32 map and on a 768 × 384 one, where a
    /// fixed speed would be a crawl on one and a teleport on the other."*
    /// **An additive world-unit boost would destroy exactly that property** —
    /// it would be a sprint on the small map and imperceptible on the large
    /// one, which is the defect the fraction exists to prevent. A multiplier
    /// preserves it: boosted travel is `2.0` framing distances per second
    /// everywhere.
    ///
    /// # Where `4.0` comes from
    ///
    /// Eden's own, not the client's: the middle of the conventional 3–5× range for a
    /// fly camera's boost.
    pub fly_boost_multiplier: f32,
    /// The most forward/back fly may be sped up to match strafe. Default
    /// `3.0`; at least `1.0`.
    ///
    /// **Why forward is scaled at all**: forward flies along the VIEW direction,
    /// pitch included, so with the camera pitched down most of a `W` step goes toward the ground,
    /// which
    /// barely moves the picture, while a strafe sweeps the whole scene across
    /// it. Forward is multiplied by `1 / cos(pitch)`, which makes its
    /// horizontal part equal a strafe step exactly; this caps that factor,
    /// which grows without bound toward straight down (`1/cos` is `~100` at
    /// [`PITCH_LIMIT`]). `3.0` binds at about 70.5° of pitch. Eden's choice,
    /// not the client's.
    pub fly_forward_max_scale: f32,
    /// The closest the eye may come to the focus. Default `1.0` world unit.
    ///
    /// A hygiene bound, not a control: the multiplicative dolly cannot reach
    /// the focus in any number of steps (see [`Orbit::apply`]), but a few
    /// thousand notches would drive an `f32` into the denormals, where it
    /// eventually rounds to zero and the view direction is lost. One world unit
    /// is `1/96` of a terrain cell, which is closer than anything in a map is
    /// worth looking at.
    ///
    /// # It is NOT a precision bound, and it was briefly raised as one
    ///
    /// **Recorded because the reasoning was wrong in a way that reads
    /// right.** This was once raised to `96.0` to stop a camera
    /// reaching the range where the picture visibly wobbles, on a measurement
    /// that was real: at a dolly distance of `1.0` and a 512-pixel viewport,
    /// **9 of 40 tenth-of-a-pixel pans produced a byte-identical frame** — the
    /// camera moved and the picture did not — against **0 of 40** at `96.0`.
    ///
    /// **The measurement stands and the inference from it did not.** This
    /// clamps the orbit **arm**, and a control that *translates* the focus
    /// reaches the same eye-to-geometry distance with the arm untouched, so
    /// the bound never engages — it closed a door beside an open one. The
    /// wobble's actual cause is the transform: a terrain vertex is an exact
    /// `f32` (grid coordinates are multiples of 96, and every such integer is
    /// exact far beyond the largest map), so the rounding is in
    /// `pos · view_proj` as the translation term slides, which is why it moves
    /// with the camera rather than sitting still. **The fix is camera-relative
    /// rendering**, not a floor on this value.
    pub min_distance: f32,
    /// The furthest the eye may go. Default `1.0e6` world units.
    ///
    /// Retail's largest map is `768 × 384` cells at 96 units a cell — `73,728 ×
    /// 36,864` world units, half-diagonal about `41,200`, framed from about
    /// `85,700` at a 60° field of view. A million is an order of magnitude
    /// beyond that and is there to stop an overflow to infinity, not to stop a
    /// user.
    pub max_distance: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            orbit_radians_per_pointer_unit: 0.005,
            look_radians_per_pointer_unit: 0.001,
            zoom_per_notch: 1.1,
            fly_distance_fraction_per_second: 0.5,
            fly_boost_multiplier: 4.0,
            fly_forward_max_scale: 3.0,
            min_distance: 1.0,
            max_distance: 1.0e6,
        }
    }
}

impl Tuning {
    /// # Errors
    ///
    /// [`ControlError::Tuning`] naming the first unusable field.
    fn validate(&self) -> Result<(), ControlError> {
        for (what, value) in [
            (
                "orbit_radians_per_pointer_unit",
                self.orbit_radians_per_pointer_unit,
            ),
            (
                "look_radians_per_pointer_unit",
                self.look_radians_per_pointer_unit,
            ),
            ("zoom_per_notch", self.zoom_per_notch),
            (
                "fly_distance_fraction_per_second",
                self.fly_distance_fraction_per_second,
            ),
            ("fly_boost_multiplier", self.fly_boost_multiplier),
            ("fly_forward_max_scale", self.fly_forward_max_scale),
            ("min_distance", self.min_distance),
            ("max_distance", self.max_distance),
        ] {
            if !value.is_finite() {
                return Err(ControlError::Tuning { what });
            }
        }
        // A zoom factor of exactly 1 is inert rather than wrong, but one below
        // it inverts the wheel silently, and one at or below zero produces a
        // negative or zero distance from a positive one.
        if self.zoom_per_notch <= 0.0 {
            return Err(ControlError::Tuning {
                what: "zoom_per_notch",
            });
        }
        // A boost of zero or below would stop or reverse the camera while a
        // modifier is held, which reads as a stuck key rather than as a
        // setting. Exactly 1.0 is inert and allowed.
        if self.fly_boost_multiplier <= 0.0 {
            return Err(ControlError::Tuning {
                what: "fly_boost_multiplier",
            });
        }
        // Below 1 would SLOW forward below strafe, the opposite of its purpose.
        if self.fly_forward_max_scale < 1.0 {
            return Err(ControlError::Tuning {
                what: "fly_forward_max_scale",
            });
        }
        if self.min_distance <= 0.0 {
            return Err(ControlError::Tuning {
                what: "min_distance",
            });
        }
        if self.max_distance < self.min_distance {
            return Err(ControlError::Tuning {
                what: "max_distance",
            });
        }
        Ok(())
    }
}

/// A camera that swings around a point: yaw, pitch, distance and a focus.
///
/// This is the state a map explorer carries between frames. It is plain
/// numbers — no handle, no device, no window — so a caller may store it,
/// serialise it, or step it in a test.
///
/// # Why an orbit rather than a free camera
///
/// A map is a subject you look *at*. An orbit keeps the subject in frame by
/// construction: yaw and pitch cannot lose it, and the dolly cannot pass
/// through it. A free camera makes "where did the map go" reachable in one
/// gesture, and recovering from it needs the framing operation anyway — which
/// is [`Orbit::framing`], so the orbit is the free camera's recovery path as
/// well as its alternative. Free movement is still available, as
/// [`InputFrame::fly`], but it moves the **focus**: the subject travels with
/// the camera instead of being left behind.
///
/// # …and why this representation is a free camera too, unchanged
///
/// The paragraph above argues for a *representation*, not for offering only one
/// *gesture*. A map big enough to fly around is not a subject you look at from
/// outside — 40,000 × 43,800 world units on map `214476` — and framing one puts
/// the focus tens of thousands of units away, where every orbit gesture is a
/// turntable and the dolly walks a fifty-thousand unit arm.
///
/// `(focus, distance, yaw, pitch)` was never the problem, and replacing it was
/// never the fix. **The eye is a function of those four, so holding the eye and
/// solving for the focus is one line of arithmetic** ([`Drag::Look`]), and it
/// keeps [`PITCH_LIMIT`], [`Orbit::view_axes`]'s closed form, [`Orbit::camera`]
/// and every consumer exactly as they are.
#[derive(Debug, Clone, Copy)]
pub struct Orbit {
    basis: OrbitBasis,
    focus: [f32; 3],
    /// Wrapped into `0..τ` on every write; see [`Orbit::apply`].
    yaw: f32,
    /// Clamped to `±`[`PITCH_LIMIT`] on every write.
    pitch: f32,
    /// Positive and finite, in `[Tuning::min_distance, Tuning::max_distance]`
    /// after any [`Orbit::apply`].
    distance: f32,
}

impl Orbit {
    /// An orbit from explicit angles.
    ///
    /// `pitch` is clamped to `±`[`PITCH_LIMIT`] and `yaw` is wrapped into
    /// `0..τ`, both silently: they are control values, and the clamp is the
    /// documented behaviour of the control rather than a caller error.
    /// `distance` is **not** clamped here — [`Tuning`]'s bounds belong to
    /// [`Orbit::apply`], and a caller that has deliberately framed a subject
    /// further out than `max_distance` should get the camera it asked for.
    ///
    /// # Errors
    ///
    /// [`ControlError::NotFinite`] for a non-finite `focus`, `yaw` or `pitch`,
    /// and [`ControlError::Distance`] for a distance that is not positive and
    /// finite.
    pub fn new(
        basis: OrbitBasis,
        focus: [f32; 3],
        yaw: f32,
        pitch: f32,
        distance: f32,
    ) -> Result<Self, ControlError> {
        if !focus.iter().all(|v| v.is_finite()) {
            return Err(ControlError::NotFinite { what: "focus" });
        }
        if !yaw.is_finite() {
            return Err(ControlError::NotFinite { what: "yaw" });
        }
        if !pitch.is_finite() {
            return Err(ControlError::NotFinite { what: "pitch" });
        }
        if !distance.is_finite() || distance <= 0.0 {
            return Err(ControlError::Distance(distance));
        }
        Ok(Self {
            basis,
            focus,
            yaw: wrap_turn(yaw),
            pitch: pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT),
            distance,
        })
    }

    /// An orbit already framing a bounding box: focus at its centre, distance
    /// from [`framing_distance`].
    ///
    /// This is the entry point a map explorer opens with, and it shares its
    /// derivation — including the 20 % margin — with
    /// [`crate::camera::frame_bounding_box`] rather than restating it. The
    /// difference between the two is only that this one can then be moved.
    ///
    /// # Errors
    ///
    /// [`ControlError::EmptyBoundingBox`] for a box that is empty or not
    /// finite or whose framing distance is not positive,
    /// [`ControlError::Viewport`] for a field of view that is not usable, and
    /// whatever [`Orbit::new`] refuses.
    pub fn framing(
        basis: OrbitBasis,
        min: [f32; 3],
        max: [f32; 3],
        fov_y_radians: f32,
        yaw: f32,
        pitch: f32,
    ) -> Result<Self, ControlError> {
        let (centre, radius) = centre_and_radius(min, max)?;
        if !(fov_y_radians.is_finite()
            && fov_y_radians > 0.0
            && fov_y_radians < std::f32::consts::PI)
        {
            return Err(ControlError::Viewport {
                what: "fov_y_radians",
            });
        }
        let distance =
            framing_distance(radius, fov_y_radians).ok_or(ControlError::EmptyBoundingBox)?;
        Self::new(basis, centre, yaw, pitch, distance)
    }

    /// The orbit whose eye is `eye` looking at `focus`: a pose another camera
    /// computed (the client's follow camera), in this basis. Its pitch is
    /// clamped to `±`[`PITCH_LIMIT`] as [`Orbit::new`] does.
    ///
    /// # Errors
    ///
    /// What [`Orbit::new`] refuses: a non-finite point, or an eye on the
    /// focus.
    pub fn from_eye(
        basis: OrbitBasis,
        eye: [f32; 3],
        focus: [f32; 3],
    ) -> Result<Self, ControlError> {
        let arm = [eye[0] - focus[0], eye[1] - focus[1], eye[2] - focus[2]];
        let distance = (arm[0] * arm[0] + arm[1] * arm[1] + arm[2] * arm[2]).sqrt();
        let dot = |a: [f32; 3]| (arm[0] * a[0] + arm[1] * a[1] + arm[2] * a[2]) / distance;
        let up = dot(basis.up).clamp(-1.0, 1.0);
        let yaw = dot(basis.azimuth_quarter).atan2(dot(basis.azimuth_zero));
        Self::new(basis, focus, yaw, up.asin(), distance)
    }

    /// The point the camera looks at and swings around, in game world space.
    #[must_use]
    pub const fn focus(&self) -> [f32; 3] {
        self.focus
    }

    /// Where the camera is, in game world space: `focus + distance · direction`.
    #[must_use]
    pub fn eye(&self) -> [f32; 3] {
        let direction = self.eye_direction();
        [
            self.focus[0] + self.distance * direction[0],
            self.focus[1] + self.distance * direction[1],
            self.focus[2] + self.distance * direction[2],
        ]
    }

    /// The unit direction from the focus **toward the eye**.
    ///
    /// ```text
    /// cos(pitch) * (cos(yaw) * azimuth_zero + sin(yaw) * azimuth_quarter)
    ///   + sin(pitch) * up
    /// ```
    ///
    /// That expression is the *definition* of the two angles rather than a
    /// consequence of it.
    #[must_use]
    pub fn eye_direction(&self) -> [f32; 3] {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let basis = &self.basis;
        let mut out = [0.0_f32; 3];
        for axis in 0..3 {
            let zero = basis.azimuth_zero.get(axis).copied().unwrap_or(0.0);
            let quarter = basis.azimuth_quarter.get(axis).copied().unwrap_or(0.0);
            let up = basis.up.get(axis).copied().unwrap_or(0.0);
            if let Some(slot) = out.get_mut(axis) {
                *slot = cos_pitch * (cos_yaw * zero + sin_yaw * quarter) + sin_pitch * up;
            }
        }
        out
    }

    /// Yaw, in radians, in `0..τ`.
    #[must_use]
    pub const fn yaw(&self) -> f32 {
        self.yaw
    }

    /// Pitch, in radians, in `±`[`PITCH_LIMIT`]. Positive lifts the eye toward
    /// [`OrbitBasis::up`].
    #[must_use]
    pub const fn pitch(&self) -> f32 {
        self.pitch
    }

    /// How far the eye is from the focus, in world units.
    #[must_use]
    pub const fn distance(&self) -> f32 {
        self.distance
    }

    /// The basis the angles are measured against.
    #[must_use]
    pub const fn basis(&self) -> OrbitBasis {
        self.basis
    }

    /// The view's own axes in world space: `[right, up, forward]`, orthonormal,
    /// with `forward` pointing **from the eye toward the focus**.
    ///
    /// These are `eden_math::look_at`'s three rows for this pose, computed in
    /// closed form from the two angles instead of by normalising a cross
    /// product. That is not an optimisation: `right` works out to
    /// `sin(yaw) · azimuth_zero − cos(yaw) · azimuth_quarter`, which is
    /// **independent of pitch and exactly unit at every pose**, so the pole
    /// conditioning discussed on [`PITCH_LIMIT`] never enters the pan and fly
    /// arithmetic at all. It still enters `look_at`, which is where the clamp
    /// earns its keep.
    #[must_use]
    pub fn view_axes(&self) -> [[f32; 3]; 3] {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let eye_direction = self.eye_direction();
        let forward = [-eye_direction[0], -eye_direction[1], -eye_direction[2]];
        let basis = &self.basis;
        let mut right = [0.0_f32; 3];
        for axis in 0..3 {
            let zero = basis.azimuth_zero.get(axis).copied().unwrap_or(0.0);
            let quarter = basis.azimuth_quarter.get(axis).copied().unwrap_or(0.0);
            if let Some(slot) = right.get_mut(axis) {
                *slot = sin_yaw * zero - cos_yaw * quarter;
            }
        }
        [right, cross(forward, right), forward]
    }

    /// Steps the orbit by one frame of input.
    ///
    /// # The five controls, and the one decision in each
    ///
    /// **Orbit** adds the pointer delta to the two angles, scaled by
    /// [`Tuning::orbit_radians_per_pointer_unit`]. Both axes *add*, which is
    /// the grab rule in the module docs: drag right and the near face of the
    /// world turns right, so the camera swings the other way around it.
    /// The yaw is wrapped into `0..τ` on every frame — not tidiness: an
    /// unwrapped angle after a long session reaches `1e6` radians, where an
    /// `f32` ULP is `0.06` rad, and the orbit would visibly quantise.
    ///
    /// **Look** is that same pair of lines with the eye held instead of the
    /// focus: after the angles move, the focus is rewritten to
    /// `eye − distance · eye_direction`. `distance` never changes, so the arm —
    /// and therefore every speed derived from it — is invariant under a look
    /// drag; only the direction it points changes.
    ///
    /// **The one thing that can silently regress is the invariant itself.** A
    /// look that moves the eye is a look that orbits, and on a still frame the
    /// two are indistinguishable: the picture turns either way.
    /// `a_look_drag_turns_the_view_without_moving_the_eye` is the assertion,
    /// and it is the only test this variant needs.
    ///
    /// **Pan** slides the focus in the plane the camera is looking through,
    /// by `world_per_pixel(distance)` per pointer unit — so the point under
    /// the cursor stays under the cursor, exactly, not approximately.
    /// `a_pan_puts_the_dragged_point_exactly_where_the_cursor_went` asserts
    /// that through the real projection rather than against the formula.
    ///
    /// **Dolly** is **multiplicative**: `distance /= zoom_per_notch^notches`.
    /// Two reasons, and the second is the one that matters.
    ///
    /// 1. *Scale.* Retail maps run from `32 × 32` cells to `768 × 384`
    ///    at 96 units a cell — a 24-fold
    ///    span of linear extent, so a step in world units that is one
    ///    comfortable notch on the smallest map is an imperceptible nudge on
    ///    the largest. A multiplicative step changes the framing by the same
    ///    *proportion* everywhere, which is the thing a viewer actually
    ///    perceives.
    /// 2. *It cannot pass through the focus.* A positive distance divided by a
    ///    positive factor is positive for any number of notches, so "zoomed in
    ///    so far the camera came out the other side" — the classic
    ///    linear-dolly failure, which turns into an inside-out view of the
    ///    subject and reads as a decoder bug — **is unreachable rather than
    ///    guarded against**.
    ///
    ///    [`Tuning::min_distance`] and [`Tuning::max_distance`] are still
    ///    applied, for `f32` hygiene at a few thousand notches, but they are
    ///    not what makes the property hold.
    ///
    /// **Fly** moves the focus — and therefore the whole rig — along the view's
    /// own axes at `fly_distance_fraction_per_second · distance` per second,
    /// multiplied by [`Tuning::fly_boost_multiplier`] while
    /// [`InputFrame::fly_boost`] is set.
    ///
    /// `forward` is the **view direction, pitch included**: look up and `W`
    /// climbs. `fly[1]` stays on the **world** up axis, so `Space` and `Ctrl`
    /// rise and sink whatever the camera is looking at — see
    /// `flying_up_follows_the_supplied_up_axis`, which is testing a different
    /// property and is unaffected.
    ///
    /// # The view forward, not the horizontal forward
    ///
    /// **`W` moves the camera toward its looking direction**, the same vector
    /// the map viewer's wheel translates the rig along. The wheel passes
    /// through whatever it approaches, so descending into terrain costs one
    /// scroll to undo.
    ///
    /// A horizontal forward (the view direction flattened into the ground
    /// plane) suits [`Drag::Orbit`]'s idiom — a camera inspecting a prop from
    /// above wants `W` to truck across the ground — but `fly` has no mode and
    /// deliberately does not read [`InputFrame::drag`], because `W` is pressed
    /// while no button is held; that would need a new input.
    ///
    /// # Order within the frame
    ///
    /// Pointer drag, then fly, then wheel; and **the pan and fly distances are
    /// both taken from the distance the frame started at**, not from the
    /// post-zoom one. The gesture was made against a picture that had already
    /// been drawn, and that picture was drawn at the old distance.
    ///
    /// # Errors
    ///
    /// [`ControlError::NotFinite`] for a non-finite input component and
    /// [`ControlError::Tuning`] for an unusable tuning field. **The state is
    /// not partially updated**: on either error the orbit is exactly as it was,
    /// which is what stops one bad frame from poisoning every later one.
    pub fn apply(
        &mut self,
        input: &InputFrame,
        viewport: &Viewport,
        tuning: &Tuning,
    ) -> Result<(), ControlError> {
        tuning.validate()?;
        for (what, value) in [
            ("pointer_delta", input.pointer_delta[0]),
            ("pointer_delta", input.pointer_delta[1]),
            ("wheel_notches", input.wheel_notches),
            ("fly", input.fly[0]),
            ("fly", input.fly[1]),
            ("fly", input.fly[2]),
            ("seconds", input.seconds),
        ] {
            if !value.is_finite() {
                return Err(ControlError::NotFinite { what });
            }
        }

        // Every translation this frame is measured against the distance the
        // picture the user was looking at was drawn at.
        let reference_distance = self.distance;
        let [right, up_view, _forward] = self.view_axes();
        let [dx, dy] = input.pointer_delta;

        match input.drag {
            Drag::None => {}
            Drag::Orbit => {
                let gain = tuning.orbit_radians_per_pointer_unit;
                self.yaw = wrap_turn(self.yaw + dx * gain);
                self.pitch = (self.pitch + dy * gain).clamp(-PITCH_LIMIT, PITCH_LIMIT);
            }
            Drag::Look => {
                // Read the eye BEFORE the angles move: it is the invariant, and
                // `eye()` is derived from them.
                let eye = self.eye();
                // **`look_`, not `orbit_`.** The two arms share their
                // arithmetic and must not share their sensitivity: one screen
                // width per revolution is a comfortable sweep around a subject
                // and a violent head-turn. See
                // [`Tuning::look_radians_per_pointer_unit`].
                let gain = tuning.look_radians_per_pointer_unit;
                self.yaw = wrap_turn(self.yaw + dx * gain);
                self.pitch = (self.pitch + dy * gain).clamp(-PITCH_LIMIT, PITCH_LIMIT);
                // Put the focus at the far end of the new arm, so the eye lands
                // back where it was. `distance` is untouched, so this is a
                // rotation of the rig about the eye and nothing else.
                let direction = self.eye_direction();
                for axis in 0..3 {
                    let from = eye.get(axis).copied().unwrap_or(0.0);
                    let along = direction.get(axis).copied().unwrap_or(0.0);
                    if let Some(slot) = self.focus.get_mut(axis) {
                        *slot = along.mul_add(-self.distance, from);
                    }
                }
            }
            Drag::Pan => {
                let per_pixel = viewport.world_per_pixel(reference_distance);
                // Grab: the world follows the cursor, so the camera goes the
                // other way across the screen and the same way up it.
                for axis in 0..3 {
                    let r = right.get(axis).copied().unwrap_or(0.0);
                    let u = up_view.get(axis).copied().unwrap_or(0.0);
                    if let Some(slot) = self.focus.get_mut(axis) {
                        *slot += (u * dy - r * dx) * per_pixel;
                    }
                }
            }
        }

        // No test for a zero `fly`: adding `0.0 * axis` is exactly a no-op on
        // the finite values this point is reached with, and an array `!=` on
        // floats is the comparison `float_cmp` exists to refuse.
        if input.seconds > 0.0 {
            let boost = if input.fly_boost {
                tuning.fly_boost_multiplier
            } else {
                1.0
            };
            let speed = tuning.fly_distance_fraction_per_second * reference_distance * boost;
            let step = speed * input.seconds;
            // **`forward` is the VIEW direction, pitch included** -- the same
            // vector the eye looks along, and the same one the caller's wheel
            // translates the rig along. `right` stays horizontal, because it is
            // `cross(up, forward)` and independent of pitch by construction
            // (see `view_axes`), so rolling is unreachable.
            let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
            let eye_direction = self.eye_direction();
            // Forward's horizontal part matches a strafe step: see
            // `Tuning::fly_forward_max_scale`. `cos(pitch) > 0` everywhere
            // inside `PITCH_LIMIT`, and the cap bounds the quotient.
            let forward_scale = (1.0 / self.pitch.cos()).min(tuning.fly_forward_max_scale);
            let forward = input.fly[2] * forward_scale;
            for axis in 0..3 {
                let zero = self.basis.azimuth_zero.get(axis).copied().unwrap_or(0.0);
                let quarter = self.basis.azimuth_quarter.get(axis).copied().unwrap_or(0.0);
                let up = self.basis.up.get(axis).copied().unwrap_or(0.0);
                let right_axis = sin_yaw * zero - cos_yaw * quarter;
                // `eye_direction` points focus -> eye; forward is its negation.
                let forward_axis = -eye_direction.get(axis).copied().unwrap_or(0.0);
                if let Some(slot) = self.focus.get_mut(axis) {
                    *slot += step
                        * (input.fly[0] * right_axis + input.fly[1] * up + forward * forward_axis);
                }
            }
        }

        if input.wheel_notches != 0.0 {
            let factor = tuning.zoom_per_notch.powf(input.wheel_notches);
            if factor.is_finite() && factor > 0.0 {
                let zoomed = self.distance / factor;
                if zoomed.is_finite() {
                    self.distance = zoomed.clamp(tuning.min_distance, tuning.max_distance);
                }
            }
        }

        Ok(())
    }

    /// The camera for this pose: `projection · view`, built by
    /// [`crate::camera::camera`] so that Eden's one coordinate conversion
    /// stays in one place.
    ///
    /// Every frustum number is still a parameter — `near` and `far` here, the
    /// field of view and aspect from `viewport` — matching
    /// [`crate::camera`]'s own rule that this module does not invent one.
    /// [`Orbit::near_far_containing`] derives a usable pair from a scene's
    /// bounds if the caller has no better idea.
    ///
    /// # Errors
    ///
    /// [`ProjectionError::Frustum`] for an unusable `near` or `far`.
    /// [`ProjectionError::NoView`] is unreachable while the pitch clamp holds
    /// — that is what it is for — but is still propagated rather than
    /// asserted away.
    pub fn camera(
        &self,
        viewport: &Viewport,
        near: f32,
        far: f32,
    ) -> Result<Camera, ProjectionError> {
        crate::camera::camera(
            self.eye(),
            self.focus,
            self.basis.up,
            viewport.fov_y_radians,
            viewport.aspect(),
            near,
            far,
        )
    }

    /// A near/far pair that contains a bounding box from the current eye.
    ///
    /// Every corner is projected onto the view direction; the near plane is the
    /// closest, floored at `distance · 1e−3` so it stays strictly positive, and
    /// the far plane is the furthest. **This exists because the alternative is
    /// each caller inventing a pair**, and the symptom of a wrong one is an
    /// empty frame — the failure [`crate::camera`]'s docs record as the one
    /// that gets misattributed to the decoder.
    ///
    /// A box entirely behind the camera yields a valid but empty frustum rather
    /// than an error: the camera is legitimately looking away from it, and
    /// refusing would turn a normal orbit position into a failure.
    ///
    /// # The ratio is what matters, and the obvious fix is already the cause
    ///
    /// `near` is floored at `distance · 1e−3` — **a fraction of the current
    /// distance** — so *"clamp `near` to a fraction of the distance rather
    /// than a constant"* is not a repair: it is what this already does, and it
    /// is the mechanism by which the ratio grows. Once the eye is inside the
    /// box, `nearest` goes negative, the floor takes over, and `near` tracks
    /// the distance down while `far` stays pinned to the far corners.
    /// Measured on a `768 × 384` map: `far/near` runs **1** when framed,
    /// **35,860** at a distance of 416, and **14,497,425** at a dolly limit
    /// of one unit. The version that would bound it is
    /// `near.max(far / MAX_RATIO)` — **the ratio, not the fraction.**
    ///
    /// # What the ratio does
    ///
    /// - *A terrain heightfield alone*: the ratio changes nothing in the
    ///   picture, even at the dolly limit. Z-fighting needs **two surfaces
    ///   competing at one depth**, and a heightfield is single-layered.
    /// - *Props with the terrain*: props near-coplanar with the ground sink
    ///   into it when the two passes use **two frusta over one depth
    ///   attachment**; both passes take the same box (`Scene::declare_bounds`
    ///   for `Subject::Environment`, in `crates/eden-cli/src/main.rs`) rather
    ///   than bounding `far/near`.
    ///
    /// **With both, the ratio is not capped, and it matters at the OPENING
    /// pose.** A camera that opens a short arm above the ground (`crates/eden-cli
    /// /src/replay.rs`'s `opening_orbit`) has its eye outside the scene box, so
    /// `nearest` is negative, the `distance · 1e−3` floor takes over, and
    /// `far/near` is of order **10⁴ on the first frame** (about **1** when the
    /// whole box is framed).
    ///
    /// **This is stated and not repaired.** Widening the near plane here would
    /// clip the ground the camera is standing over; a render of
    /// terrain-and-props at the opening pose with the cap instrumented would
    /// settle it.
    ///
    /// # Errors
    ///
    /// [`ControlError::EmptyBoundingBox`] if the box is empty or not finite.
    pub fn near_far_containing(
        &self,
        min: [f32; 3],
        max: [f32; 3],
    ) -> Result<[f32; 2], ControlError> {
        centre_and_radius(min, max)?;
        let eye = self.eye();
        let [_right, _up, forward] = self.view_axes();
        let mut nearest = f32::INFINITY;
        let mut furthest = f32::NEG_INFINITY;
        for corner in corners(min, max) {
            let depth = dot(
                [corner[0] - eye[0], corner[1] - eye[1], corner[2] - eye[2]],
                forward,
            );
            nearest = nearest.min(depth);
            furthest = furthest.max(depth);
        }
        // The 0.1 % slack is not padding for taste. A plane placed EXACTLY on
        // the extreme corner clips it: that corner's remapped depth is 1.0 (or
        // 0.0) to within a rounding step, and half those steps fall outside
        // `0..=1`. Measured while writing
        // `framing_contains_the_whole_box_and_agrees_with_frame_bounding_box`,
        // which saw `1.0000001` on the far corner with no slack at all.
        //
        // Relative rather than additive because `near` spans six orders of
        // magnitude across maps, so a fixed increment is below an
        // ULP at one end and a visible gap at the other.
        let near = (nearest * (1.0 - PLANE_SLACK)).max(self.distance * 1e-3);
        let far = (furthest * (1.0 + PLANE_SLACK)).max(near * 1.001);
        Ok([near, far])
    }
}

/// How far outside the extreme corners [`Orbit::near_far_containing`] places
/// its planes, as a fraction. See the comment at its use for the measurement
/// that fixed it.
const PLANE_SLACK: f32 = 1.0e-3;

/// Wraps an angle into `0..τ`.
///
/// `rem_euclid` rather than `%`: the remainder operator keeps the sign of the
/// dividend, so a camera orbited to the left would carry a negative yaw and
/// [`Orbit::yaw`]'s documented range would be a lie in exactly the half of
/// cases nobody tests.
fn wrap_turn(radians: f32) -> f32 {
    let wrapped = radians.rem_euclid(std::f32::consts::TAU);
    if wrapped.is_finite() { wrapped } else { 0.0 }
}

/// The centre and bounding-sphere radius of a box.
///
/// # Errors
///
/// [`ControlError::EmptyBoundingBox`] for a non-finite box, one with a negative
/// extent, or one with no extent at all.
fn centre_and_radius(min: [f32; 3], max: [f32; 3]) -> Result<([f32; 3], f32), ControlError> {
    if !min.iter().chain(&max).all(|v| v.is_finite()) {
        return Err(ControlError::EmptyBoundingBox);
    }
    let extent = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    if extent.iter().any(|v| *v < 0.0) || extent.iter().all(|v| *v <= 0.0) {
        return Err(ControlError::EmptyBoundingBox);
    }
    let centre = [
        f32::midpoint(min[0], max[0]),
        f32::midpoint(min[1], max[1]),
        f32::midpoint(min[2], max[2]),
    ];
    let radius =
        (extent[0] * extent[0] + extent[1] * extent[1] + extent[2] * extent[2]).sqrt() / 2.0;
    Ok((centre, radius))
}

/// The eight corners of a box, in the bit order of the axis flags.
fn corners(min: [f32; 3], max: [f32; 3]) -> [[f32; 3]; 8] {
    let mut out = [[0.0_f32; 3]; 8];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ];
    }
    out
}

#[cfg(test)]
mod tests;
