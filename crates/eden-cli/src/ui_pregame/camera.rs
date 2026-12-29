//! The pregame orbit camera: its modes, the height fit, the springs every
//! channel glides on, and the mouse that turns, tilts and zooms it.

use eden_math::v3::dot;
use eden_render::ScenePose;
use eden_ui::game::screens::BACKDROP;

use crate::pregame_scene::GAME_UP;

/// The pregame camera modes the shell uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CameraMode {
    /// Mode 0: the login screen, orbiting; also the first creation pages.
    Login,
    /// Mode 3: character select (and the Play stub behind it); creation's
    /// Name page, and its first pages once the Appearance page was seen.
    CharSelect,
    /// Mode 1: creation's Body page, full body.
    Body,
    /// Mode 2: creation's Appearance page, the close-up.
    CloseUp,
}

impl CameraMode {
    /// The creation screen's mode `0x62`.
    pub(super) const fn create(mode: u8) -> Self {
        match mode {
            0 => Self::Login,
            1 => Self::Body,
            2 => Self::CloseUp,
            _ => Self::CharSelect,
        }
    }

    /// `(pitch, ox, oz, distance, fov)` targets and the yaw target (`None`:
    /// the login orbit). `(ox, oz)` is `(−50, 75)` in mode 0, else `(0, 35)`
    /// before the height fit ([`fit_offset`]).
    const fn targets(self) -> ([f32; 5], Option<f32>) {
        match self {
            Self::Login => ([0.0, -50.0, 75.0, 100.0, PREGAME_FOV_Y], None),
            Self::CharSelect => ([0.019, 0.0, FIT_START_OZ, 100.0, PREGAME_FOV_Y], Some(0.0)),
            Self::Body => ([0.019, 0.0, FIT_START_OZ, 120.0, PREGAME_FOV_Y], Some(0.0)),
            Self::CloseUp => ([0.019, 0.0, FIT_START_OZ, 85.0, CLOSE_UP_FOV_Y], Some(0.0)),
        }
    }

    /// The client's flag table by camera mode, `{0, 2, 7, 7}`: [`INPUT_TILT`] |
    /// [`INPUT_TURN`] | [`INPUT_ZOOM`]. The login takes no input; the Body page
    /// only turns.
    const fn input_flags(self) -> u32 {
        match self {
            Self::Login => 0,
            Self::Body => INPUT_TURN,
            Self::CloseUp | Self::CharSelect => INPUT_TILT | INPUT_TURN | INPUT_ZOOM,
        }
    }

    /// Which of `(yaw, pitch, distance)` a switch from `from` to `self` writes:
    /// mode 0 all (its yaw orbits), 1 pitch and distance (the yaw is kept), 2
    /// all; 3 all from the login, else only the field of view, so a turn, tilt
    /// or zoom made in creation carries into select.
    const fn switch_writes(self, from: Self) -> [bool; 3] {
        match (self, from) {
            (Self::Body, _) => [false, true, true],
            (Self::CharSelect, Self::Login) | (Self::Login | Self::CloseUp, _) => [true; 3],
            (Self::CharSelect, _) => [false; 3],
        }
    }
}

/// The `oz` the fit is measured from.
const FIT_START_OZ: f32 = 35.0;
/// Every height before a character was measured, and the fallback for a model
/// that measures none.
const DEFAULT_CHAR_HEIGHT: f32 = 70.0;
/// The scale a roster character stands at in Eden (the client applies its
/// appearance scale; Eden's roster load does not).
pub(super) const ROSTER_SCALE: f32 = 1.0;
/// The camera offset update in mode 1: the share of the view the tallest figure
/// may fill before its head is held under the top.
const BODY_FIT_SHARE: f32 = 0.8;

/// The heights the character model's height range measures, world
/// units: the model's bounding-cylinder height as drawn, and that height at
/// the shortest (−8) and the tallest (7) appearance height. The scene keeps the
/// last measured (70 each until one is).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CharHeights {
    current: f32,
    range: [f32; 2],
}

impl Default for CharHeights {
    fn default() -> Self {
        Self {
            current: DEFAULT_CHAR_HEIGHT,
            range: [DEFAULT_CHAR_HEIGHT; 2],
        }
    }
}

impl CharHeights {
    /// Whether the range is not the height range's `(0, 0)`.
    fn measured(&self) -> bool {
        self.range.iter().any(|v| v.abs() > 0.0)
    }

    /// The height range on `geometry` drawn at `scale` for appearance `word`:
    /// The bounds' height (the bounding cylinder's z range; Eden's part
    /// bounds), and that height over the scale times the scale at −8 and 7.
    pub(super) fn measure(
        geometry: &eden_client::CharacterGeometry,
        word: u32,
        scale: f32,
    ) -> Self {
        use eden_client::ui_creation::{HEIGHT_MAX, HEIGHT_MIN, appearance_scale_at};
        let unscaled = geometry
            .union_bounds()
            .map_or(0.0, |(min, max)| (max[2] - min[2]).abs());
        Self {
            current: unscaled * scale,
            range: [HEIGHT_MIN, HEIGHT_MAX].map(|h| unscaled * appearance_scale_at(word, h)),
        }
    }
}

/// The scene's camera offset update's height fit: the
/// camera at `targets` (`oz` [`FIT_START_OZ`]) on `anchor`, the view's span
/// at the anchor's distance, then `oz`. Mode 1 holds the tallest figure
/// ([`BODY_FIT_SHARE`]); the others the current height. The frustum's top
/// and bottom points are taken at the eye (the client's sit 1/1024 along
/// the rays).
fn fit_offset(
    mode: CameraMode,
    targets: [f32; 5],
    yaw: f32,
    anchor: [f32; 3],
    heights: CharHeights,
) -> f32 {
    let [pitch, _, _, dist, fov] = targets;
    let pose = orbit_pose(anchor, yaw, pitch, [0.0, FIT_START_OZ], dist);
    let (forward, up) = view_basis(&pose);
    let t = (crate::options::fov_y_of_diagonal(fov) * 0.5).tan();
    let ray_z = |s: f32| {
        let [_, _, z] = unit(add_scaled(forward, s * t, up));
        z
    };
    let reach = (pose.eye[0] - anchor[0]).hypot(pose.eye[1] - anchor[1]);
    let span = reach * (ray_z(-1.0) - ray_z(1.0));
    let (height, share) = match mode {
        CameraMode::Body => (heights.range[1], BODY_FIT_SHARE),
        _ => (heights.current, 1.0),
    };
    if span * share < height {
        height - span * share * 0.5
    } else {
        height * 0.5
    }
}

/// The orbit camera's eye and target.
fn orbit_pose(anchor: [f32; 3], yaw: f32, pitch: f32, [ox, oz]: [f32; 2], d: f32) -> ScenePose {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let a = anchor;
    let target = [a[0] + ox * sy, a[1] + ox * cy, a[2] - oz];
    let eye = [
        target[0] + d * cp * sy,
        target[1] + d * cp * cy,
        target[2] - d * sp,
    ];
    ScenePose { eye, target }
}

/// The look-at transform's forward and up (`(0, 0, −1)` made orthogonal) for
/// `pose`, both unit.
fn view_basis(pose: &ScenePose) -> ([f32; 3], [f32; 3]) {
    let forward = unit(add_scaled(pose.target, -1.0, pose.eye));
    let up = unit(add_scaled(GAME_UP, -dot(GAME_UP, forward), forward));
    (forward, up)
}

/// `p`'s projected `y` (−1 bottom, 1 top) through `pose` and the client
/// field of view `fov`, converted as the projection converts it (projection kind
/// 2, the pregame's; [`crate::options::fov_y_of_diagonal`]).
fn ndc_y(pose: &ScenePose, fov: f32, p: [f32; 3]) -> f32 {
    let (forward, up) = view_basis(pose);
    let v = add_scaled(p, -1.0, pose.eye);
    dot(v, up) / (dot(v, forward) * (crate::options::fov_y_of_diagonal(fov) * 0.5).tan())
}

/// The vertical field of view Chapter 1's director camera draws
/// with: its fov `radians`, projected as projection kind 1 at the
/// backdrop slot's aspect (4:3 when `slots` has no backdrop).
///
/// The client projects Chapter 1, which has a fixed camera, with type 1, and
/// Chapters 2-4 with type 2. The angle converts from type 0 to type 1 at `a =
/// 4/3` as `2·atan(a·tan(fov/2) / sqrt(a² + 1))`, so `tan(fov_x / 2) = 0.8 ·
/// tan(fov / 2)`; type 1 keeps that horizontal angle and the vertical one
/// follows the frame's `w / h`. Not ported here: Chapter 1's character-select
/// orbit and its height fit are type 1 too.
pub(super) fn fixed_camera_fov_y(radians: f32, slots: &[eden_ui::game::GameViewport]) -> f32 {
    /// A 4:3 frame's width over its diagonal.
    const WIDTH_OVER_DIAGONAL: f32 = 0.8;
    let aspect = slots
        .iter()
        .find(|slot| slot.id == BACKDROP)
        .map(|slot| slot.rect.w / slot.rect.h)
        .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
        .unwrap_or(4.0 / 3.0);
    let tan_half_x = WIDTH_OVER_DIAGONAL * (radians / 2.0).tan();
    2.0 * (tan_half_x / aspect).atan()
}

/// `a + s·b`.
fn add_scaled([ax, ay, az]: [f32; 3], s: f32, [bx, by, bz]: [f32; 3]) -> [f32; 3] {
    [ax + s * bx, ay + s * by, az + s * bz]
}

/// `v` normalised (a zero vector stays near zero).
fn unit(v: [f32; 3]) -> [f32; 3] {
    let n = dot(v, v).sqrt().max(f32::EPSILON);
    v.map(|c| c / n)
}

/// Mode 2's field of view: 0.873 rad (50°).
pub(super) const CLOSE_UP_FOV_Y: f32 = 0.873;

/// Both modes' field of view: 1.309 rad (75°).
pub(super) const PREGAME_FOV_Y: f32 = 1.309;

/// The login orbit, radians per second (`0.01 × dt`; Assumed: `dt` in seconds).
const ORBIT_RATE: f32 = 0.01;

/// Every camera channel's smooth time, seconds (`SmoothCD`).
const SMOOTH_TIME: f32 = 1.0;

/// One critically damped camera channel (`SmoothCD`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Spring {
    pub(super) cur: f32,
    vel: f32,
}

impl Spring {
    const fn at(value: f32) -> Self {
        Self {
            cur: value,
            vel: 0.0,
        }
    }

    /// One step of `dt` seconds toward `target`; `diff` is `cur - target`
    /// (the yaw passes the shortest angle).
    fn step_by(&mut self, target: f32, diff: f32, dt: f32) {
        let w = 2.0 / SMOOTH_TIME;
        let x = w * dt;
        let e = 1.0 / (1.0 + x + x * x / 2.0 + x * x * x / 6.0);
        let t = dt * (self.vel + w * diff);
        self.vel = (self.vel - w * t) * e;
        self.cur = target + (diff + t) * e;
    }

    fn step(&mut self, target: f32, dt: f32) {
        self.step_by(target, self.cur - target, dt);
    }
}

/// `angle` wrapped into `(-π, π]`.
pub(super) fn wrap(angle: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let a = angle.rem_euclid(tau);
    if a > std::f32::consts::PI { a - tau } else { a }
}

/// The pregame orbit camera (Ch2–Ch4 in every mode):
/// `T = A + (ox·sin yaw, ox·cos yaw, −oz)`,
/// `E = T + d·(cos p·sin yaw, cos p·cos yaw, −sin p)`, looking at `T` with
/// `−Z` up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OrbitCamera {
    anchor: [f32; 3],
    pub(super) yaw: Spring,
    pub(super) pitch: Spring,
    ox: Spring,
    pub(super) oz: Spring,
    pub(super) dist: Spring,
    pub(super) fov: Spring,
    /// The drag and wheel: `(yaw, pitch, distance)` over the mode's targets. In
    /// every mode the client's flag table lets the camera turn (select too),
    /// kept across a mode switch as the camera set keeps a channel.
    pub(super) user: [f32; 3],
    /// The mode [`Self::user`] was last taken in.
    user_mode: Option<CameraMode>,
    /// The last measured heights.
    heights: CharHeights,
    /// [`fit_offset`]'s `oz` and the mode and heights it was fitted for
    /// (the camera offset update runs on a mode or character change, not per
    /// frame).
    fit: Option<(CameraMode, CharHeights, f32)>,
}

/// Turn and tilt per drag unit (0.08°).
const DRAG_RADIANS: f32 = 0.001_396_263_4;
/// The pitch clamp.
const PITCH_RANGE: [f32; 2] = [-0.245_044_23, 0.942_477_9];
/// The distance clamp.
const DIST_RANGE: [f32; 2] = [85.0, 250.0];
/// The distance per wheel notch (`(delta / 120) × 13.75`): 12 notches cross
/// [`DIST_RANGE`]. One notch is one Eden wheel unit — winit 0.30's
/// `WM_MOUSEWHEEL` is `LineDelta(delta / 120)`, egui-winit 0.37 passes it as
/// `MouseWheelUnit::Line`, and `ui_demo`'s `wheel_notches` takes a line as a
/// notch (a point as 1/40 of one).
const WHEEL_DIST: f32 = 13.75;
/// The device pixels of middle drag per wheel notch's distance
/// ([`MIDDLE_ZOOM`]).
const MIDDLE_PX_PER_NOTCH: f32 = 10.0;
/// Eden's own: the middle drag zooms a wheel notch's [`WHEEL_DIST`] per
/// [`MIDDLE_PX_PER_NOTCH`] device pixels, so about 120 px cross [`DIST_RANGE`].
/// The client's is `−dy·750` per pixel, which saturates within a pixel.
const MIDDLE_ZOOM: f32 = WHEEL_DIST / MIDDLE_PX_PER_NOTCH;

/// What the window's buttons do on the backdrop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PregameMouse {
    /// Pref flag `0x71` (`MobileHud`, "Use Mobile Interface (Beta)",
    /// default 0): the left button turns as well.
    pub(super) left_turns: bool,
}

/// The flag table's bits: `1` tilts, `2` turns, `4` zooms
/// ([`CameraMode::input_flags`]).
const INPUT_TILT: u32 = 1;
/// See [`INPUT_TILT`].
const INPUT_TURN: u32 = 2;
/// See [`INPUT_TILT`].
const INPUT_ZOOM: u32 = 4;

impl OrbitCamera {
    pub(super) fn new(anchor: [f32; 3]) -> Self {
        let mut camera = Self {
            anchor,
            yaw: Spring::at(0.0),
            pitch: Spring::default(),
            ox: Spring::default(),
            oz: Spring::default(),
            dist: Spring::default(),
            fov: Spring::default(),
            user: [0.0; 3],
            user_mode: None,
            heights: CharHeights::default(),
            fit: None,
        };
        camera.snap(CameraMode::Login);
        camera
    }

    /// A character was measured; the next step refits.
    pub(super) fn set_heights(&mut self, heights: CharHeights) {
        // The camera offset update: a model that measures nothing takes 70.
        self.heights = if heights.measured() {
            heights
        } else {
            CharHeights::default()
        };
    }

    /// The camera offset update when the mode or the heights changed since the
    /// last fit.
    fn refit(&mut self, mode: CameraMode) {
        if mode == CameraMode::Login {
            self.fit = None;
            return;
        }
        if matches!(self.fit, Some((m, h, _)) if m == mode && h == self.heights) {
            return;
        }
        let (targets, yaw) = self.unfitted_targets(mode);
        let oz = fit_offset(
            mode,
            targets,
            yaw.unwrap_or(self.yaw.cur),
            self.anchor,
            self.heights,
        );
        self.fit = Some((mode, self.heights, oz));
    }

    /// The scene's doll height range: the projected
    /// `y` of the head's top at the shortest and the tallest height, lowest
    /// first, through the camera's targets; `[0, 0]` for no measure.
    pub(super) fn doll_height_range(
        &self,
        mode: CameraMode,
        standing: Option<CharHeights>,
    ) -> [f32; 2] {
        let Some(h) = standing.filter(CharHeights::measured) else {
            return [0.0; 2];
        };
        let (targets, yaw) = self.targets(mode);
        let [pitch, ox, oz, dist, fov] = targets;
        let pose = orbit_pose(
            self.anchor,
            yaw.unwrap_or(self.yaw.cur),
            pitch,
            [ox, oz],
            dist,
        );
        let a = self.anchor;
        let [lo, hi] = h
            .range
            .map(|top| ndc_y(&pose, fov, [a[0], a[1], a[2] - top]));
        [lo.min(hi), lo.max(hi)]
    }

    // The input in every mode the client's table allows (select
    // too, not creation only), applied as the client applies it.

    /// The input in `mode`, per its flag table ([`CameraMode::input_flags`]):
    /// - a drag turns `yaw += dx·0.0013962634`, wrapped to ±π, and tilts
    ///   `pitch −= dy·0.0013962634`, clamped to [`PITCH_RANGE`]; `dy` is frame
    ///   space, y up, so Eden's device `y` down
    ///   adds;
    /// - the wheel zooms `distance −= notches·13.75`,
    ///   clamped to [`DIST_RANGE`];
    /// - each writes the channel's current AND target: it moves at once and
    ///   holds, no spring.
    ///
    /// A mode switch first carries the offsets over ([`Self::switch_user`]).
    ///
    /// The buttons, by the held mask (left 1, middle 2, right 4): the right button turns and tilts,
    /// the left too under pref `0x71` ([`PregameMouse::left_turns`]); with neither, a middle drag
    /// zooms by `−dy·750` ([`MIDDLE_ZOOM`]) through the zoom the wheel uses, gated by the mode's
    /// zoom bit.
    pub(super) fn user_input(
        &mut self,
        mode: CameraMode,
        events: &[eden_ui::game::ViewportEvent],
        mouse: PregameMouse,
    ) {
        use eden_ui::game::{DRAG_LEFT, DRAG_MIDDLE, DRAG_RIGHT, ViewportEvent};
        if self.user_mode != Some(mode) {
            self.switch_user(self.user_mode, mode);
            self.user_mode = Some(mode);
        }
        let flags = mode.input_flags();
        let (targets, yaw_target) = mode.targets();
        for e in events {
            match *e {
                ViewportEvent::Drag { id, delta, buttons } if id == BACKDROP => {
                    let turns = DRAG_RIGHT | if mouse.left_turns { DRAG_LEFT } else { 0 };
                    if buttons & turns == 0 {
                        if buttons & DRAG_MIDDLE != 0 && flags & INPUT_ZOOM != 0 && delta[1] != 0.0
                        {
                            // Device `y` down: a drag up (y-up `dy > 0`) zooms in.
                            self.zoom(delta[1] * MIDDLE_ZOOM, targets[3]);
                        }
                        continue;
                    }
                    if flags & INPUT_TURN != 0 && delta[0] != 0.0 {
                        let yaw = wrap(self.yaw.cur + delta[0] * DRAG_RADIANS);
                        self.yaw.cur = yaw;
                        self.user[0] = wrap(yaw - yaw_target.unwrap_or(0.0));
                    }
                    if flags & INPUT_TILT != 0 && delta[1] != 0.0 {
                        let pitch = (self.pitch.cur + delta[1] * DRAG_RADIANS)
                            .clamp(PITCH_RANGE[0], PITCH_RANGE[1]);
                        self.pitch.cur = pitch;
                        self.user[1] = pitch - targets[0];
                    }
                }
                ViewportEvent::Wheel { id, delta }
                    if id == BACKDROP && flags & INPUT_ZOOM != 0 && delta != 0.0 =>
                {
                    self.zoom(-delta * WHEEL_DIST, targets[3]);
                }
                _ => {}
            }
        }
    }

    /// The zoom: `distance += by`, clamped to
    /// [`DIST_RANGE`], current and target at once; `target` is the mode's
    /// distance target the offset is kept over.
    fn zoom(&mut self, by: f32, target: f32) {
        let dist = (self.dist.cur + by).clamp(DIST_RANGE[0], DIST_RANGE[1]);
        self.dist.cur = dist;
        self.user[2] = dist - target;
    }

    /// The scene's camera set on the offsets, from
    /// `from` to `mode`: a channel the switch writes returns to the mode's
    /// target (the offset clears and the spring carries it there); a channel
    /// it does not write keeps its absolute target
    /// ([`CameraMode::switch_writes`]).
    fn switch_user(&mut self, from: Option<CameraMode>, mode: CameraMode) {
        let Some(from) = from else {
            self.user = [0.0; 3];
            return;
        };
        let [yaw, pitch, dist] = mode.switch_writes(from);
        let (old, old_yaw) = from.targets();
        let (new, new_yaw) = mode.targets();
        self.user[0] = match (yaw, old_yaw, new_yaw) {
            (false, Some(o), Some(n)) => wrap(o + self.user[0] - n),
            // From the login's orbit, which writes the yaw every frame, a mode
            // that keeps the yaw (the Body page) keeps it where the orbit left
            // it, not back at 0.
            (false, None, Some(n)) => wrap(self.yaw.cur - n),
            _ => 0.0,
        };
        self.user[1] = if pitch {
            0.0
        } else {
            old[0] + self.user[1] - new[0]
        };
        self.user[2] = if dist {
            0.0
        } else {
            old[3] + self.user[2] - new[3]
        };
    }

    /// `mode`'s targets with the user's offsets and the height fit.
    fn targets(&self, mode: CameraMode) -> ([f32; 5], Option<f32>) {
        let (mut targets, yaw) = self.unfitted_targets(mode);
        if let Some((m, _, oz)) = self.fit
            && m == mode
        {
            targets[2] = oz;
        }
        (targets, yaw)
    }

    /// `mode`'s targets with the user's offsets.
    fn unfitted_targets(&self, mode: CameraMode) -> ([f32; 5], Option<f32>) {
        let (mut targets, yaw) = mode.targets();
        targets[0] += self.user[1];
        targets[3] += self.user[2];
        (targets, yaw.map(|y| wrap(y + self.user[0])))
    }

    fn channels(&mut self) -> [&mut Spring; 5] {
        [
            &mut self.pitch,
            &mut self.ox,
            &mut self.oz,
            &mut self.dist,
            &mut self.fov,
        ]
    }

    /// At rest in `mode`: every channel on its target; the login yaw at 0.
    pub(super) fn snap(&mut self, mode: CameraMode) {
        self.refit(mode);
        let (targets, yaw) = self.targets(mode);
        for (channel, target) in self.channels().into_iter().zip(targets) {
            *channel = Spring::at(target);
        }
        self.yaw = Spring::at(yaw.unwrap_or(0.0));
    }

    /// One frame of `dt` seconds toward `mode`: the login yaw orbits (set,
    /// not sprung), every other channel springs.
    pub(super) fn step(&mut self, mode: CameraMode, dt: f32) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.refit(mode);
        let (targets, yaw) = self.targets(mode);
        for (channel, target) in self.channels().into_iter().zip(targets) {
            channel.step(target, dt);
        }
        match yaw {
            None => self.yaw = Spring::at(wrap(self.yaw.cur + ORBIT_RATE * dt)),
            Some(target) => {
                let diff = wrap(self.yaw.cur - target);
                self.yaw.step_by(target, diff, dt);
                self.yaw.cur = wrap(self.yaw.cur);
            }
        }
    }

    /// The vertical field of view the scene projects with: the spring (1.309 or
    /// 0.873) through the projection's conversion. With no environment camera
    /// (Chapters 2-4) the angle is of the 4:3 diagonal: 75° draws as 49.4°
    /// vertical.
    pub(super) fn fov_y(&self) -> f32 {
        crate::options::fov_y_of_diagonal(self.fov.cur)
    }

    pub(super) fn pose(&self) -> ScenePose {
        self.pose_about(self.anchor)
    }

    /// [`Self::pose`] about `anchor` instead of the camera's own.
    pub(super) fn pose_about(&self, anchor: [f32; 3]) -> ScenePose {
        orbit_pose(
            anchor,
            self.yaw.cur,
            self.pitch.cur,
            [self.ox.cur, self.oz.cur],
            self.dist.cur,
        )
    }
}
