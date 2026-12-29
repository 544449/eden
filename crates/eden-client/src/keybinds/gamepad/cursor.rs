//! The virtual cursor, pure (the gamepad's update).
//!
//! | Client | Here |
//! |---|---|
//! | the flick detector: `s ← s + (\|stick\| − s)·min(55·dt, 1)`; idle → pushing at `s ≥ 0.01`; armed at `s ≥ 0.8` (the stick kept while ≥ 0.8); released (`s < 0.01`) within 0.3 s with the hover unchanged (or none at the push) → the focus flick `(dir)`; a flick that lands ends the frame | [`Cursor::update`], [`CursorHost::flick`] |
//! | a release whose hover changed: the snap to frame if the frame is small (`≤ 10000 px²`) and flagged (`0x11`); a snap ends the frame | [`CursorStep::snap_candidate`], [`snaps`], [`CursorHost::snap`] |
//! | the motion: per-axis dead zone, cubic speed `m³·max`, an optional ramp `+accel·dt`, `speed·dt` along the stick, clamped to the root | [`CursorStep::moved`] |
//! | the right stick scrolls `1.2·dt·stick` | [`CursorStep::scroll`] |
//! | the hover search under a circle `(pos, 20)` | [`HOVER_RADIUS`] (the host's) |
//!
//! Units: `dt` in ms; the speed in px per ms (Assumed: it is multiplied by `dt`
//! in ms).
//!
//! The default max speed and dead zone are not known; the focus flick's anchor
//! search is the host's frames'.

/// The smoothed magnitude's rate (`55·dt`, `dt` in s).
pub const SMOOTH_RATE: f32 = 55.0;
/// A stick this far from centre is moving.
pub const MOVING: f32 = 0.01;
/// A stick this far arms a flick.
pub const FLICK_ARM: f32 = 0.8;
/// A flick's longest push, seconds.
pub const FLICK_MAX_S: f32 = 0.3;
/// A frame smaller than this (px²) is snapped to.
pub const SNAP_AREA: f32 = 10_000.0;
/// The flags a snapped frame needs (`& 0x11`).
pub const SNAP_FLAGS: u32 = 0x11;
/// The right stick's scroll scale.
pub const SCROLL_SCALE: f32 = 1.2;
/// The hover search radius, px.
pub const HOVER_RADIUS: f32 = 20.0;
/// Below this squared magnitude the stick does not move the cursor.
const STILL_SQ: f32 = 0.0001;

/// A flick direction (the focus flick's argument).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flick {
    /// 0.
    Left,
    /// 1.
    Right,
    /// 2.
    Up,
    /// 3.
    Down,
}

impl Flick {
    /// The kept vector's larger axis: x ≥ 0 right, x < 0 left, y ≥ 0 up,
    /// y < 0 down.
    #[must_use]
    pub fn of(v: [f32; 2]) -> Self {
        if v[0].abs() < v[1].abs() {
            if v[1] >= 0.0 { Self::Up } else { Self::Down }
        } else if v[0] >= 0.0 {
            Self::Right
        } else {
            Self::Left
        }
    }
}

/// The cursor's setters (the max speed and the dead zone).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorParams {
    /// px per ms at full deflection (the options' `(pref − 1) / 100`).
    pub max_speed: f32,
    /// px per ms gained per second; 0 = no ramp (the options pass 0).
    pub accel: f32,
    /// The per-axis dead zone, each below 1.
    pub dead_zone: [f32; 2],
}

/// The flick detector's state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    /// Moving, not yet armed.
    Pushing,
    /// Past [`FLICK_ARM`].
    Armed,
}

/// What one frame asks of the host.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CursorStep {
    /// Try a focus flick this way; if it lands, call
    /// `Cursor::flick_landed` and skip the rest of this frame's step.
    pub flick: Option<Flick>,
    /// The stick was released over a different frame: snap there if
    /// [`snaps`] says so (the host knows the frame's rect and flags).
    pub snap_candidate: bool,
    /// The cursor's new position, px, when it moved.
    pub moved: Option<[f32; 2]>,
    /// A scroll by the right stick.
    pub scroll: Option<[f32; 2]>,
}

/// Whether a frame of `area` px² with `flags` takes the cursor
/// (the snap to frame's condition).
#[must_use]
pub fn snaps(area: f32, flags: u32) -> bool {
    area <= SNAP_AREA && flags & SNAP_FLAGS != 0
}

/// The virtual cursor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cursor {
    /// The cursor, px in the root frame.
    pub pos: [f32; 2],
    params: CursorParams,
    smoothed: f32,
    phase: Phase,
    timer: f32,
    /// The hovered frame when the push began (the host's id).
    start_hover: Option<u64>,
    kept: [f32; 2],
    speed: f32,
}

impl Cursor {
    /// A cursor at `pos` with `params`.
    #[must_use]
    pub const fn new(pos: [f32; 2], params: CursorParams) -> Self {
        Self {
            pos,
            params,
            smoothed: 0.0,
            phase: Phase::Idle,
            timer: 0.0,
            start_hover: None,
            kept: [0.0, 0.0],
            speed: 0.0,
        }
    }

    /// New setters (the options' speed).
    pub fn set_params(&mut self, params: CursorParams) {
        self.params = params;
    }

    /// One frame: `dt_ms`, the sticks (`left` moves, `right` scrolls), the
    /// root's `size`, the hovered frame now (`hover`). `host.flick` tries a
    /// focus flick (`true`: it landed, the frame's cursor work ends);
    /// `host.snap` snaps to the newly hovered frame when [`snaps`] allows
    /// (`Some(pos)`: the cursor is there, the frame's work ends).
    #[allow(clippy::similar_names, reason = "the frame time in ms and s")]
    pub fn update(
        &mut self,
        dt_ms: f32,
        [left, right]: [[f32; 2]; 2],
        size: [f32; 2],
        hover: Option<u64>,
        host: &mut dyn CursorHost,
    ) -> CursorStep {
        let mut step = CursorStep::default();
        let dt_s = dt_ms / 1000.0;
        let mag = (left[0] * left[0] + left[1] * left[1]).sqrt();
        self.smoothed += (mag - self.smoothed) * (dt_s * SMOOTH_RATE).min(1.0);
        let s = self.smoothed;
        match self.phase {
            Phase::Idle => {
                if s >= MOVING {
                    self.phase = Phase::Pushing;
                    self.timer = 0.0;
                    self.start_hover = hover;
                }
            }
            Phase::Pushing => {
                if s < MOVING {
                    self.phase = Phase::Idle;
                    step.snap_candidate = hover.is_some() && hover != self.start_hover;
                    self.start_hover = None;
                } else {
                    self.timer += dt_s;
                    if s >= FLICK_ARM {
                        self.phase = Phase::Armed;
                        self.kept = left;
                    }
                }
            }
            Phase::Armed => {
                if s < MOVING {
                    self.phase = Phase::Idle;
                    let changed = hover != self.start_hover;
                    step.snap_candidate = hover.is_some() && changed;
                    if self.timer <= FLICK_MAX_S && (self.start_hover.is_none() || !changed) {
                        step.flick = Some(Flick::of(self.kept));
                    }
                    self.start_hover = None;
                } else {
                    self.timer += dt_s;
                    if s >= FLICK_ARM {
                        self.kept = left;
                    }
                }
            }
        }
        if let Some(dir) = step.flick
            && host.flick(dir)
        {
            return step;
        }
        if step.snap_candidate
            && let Some(at) = host.snap()
        {
            self.pos = at;
            step.moved = Some(at);
            return step;
        }
        step.moved = self.motion(dt_ms, left, size);
        if right != [0.0, 0.0] {
            step.scroll = Some([
                SCROLL_SCALE * dt_ms * right[0],
                SCROLL_SCALE * dt_ms * right[1],
            ]);
        }
        step
    }

    /// The stick's motion for one frame.
    #[allow(clippy::many_single_char_names, reason = "stick vector terms")]
    fn motion(&mut self, dt_ms: f32, stick: [f32; 2], size: [f32; 2]) -> Option<[f32; 2]> {
        let dz = self.params.dead_zone;
        let axis = |v: f32, dz: f32| {
            let a = v.abs();
            if a < dz || dz >= 1.0 {
                0.0
            } else {
                (a - dz) / (1.0 - dz) * v.signum()
            }
        };
        let v = [axis(stick[0], dz[0]), axis(stick[1], dz[1])];
        let m2 = v[0] * v[0] + v[1] * v[1];
        if m2 <= STILL_SQ {
            self.speed = 0.0;
            return None;
        }
        let m = m2.sqrt();
        let mut target = m2 * m * self.params.max_speed;
        if target <= 0.0 {
            self.speed = 0.0;
            return None;
        }
        if self.speed < target && self.params.accel > 0.0 {
            target = target.min(self.speed + self.params.accel * dt_ms / 1000.0);
        }
        self.speed = target;
        let k = target * dt_ms / m;
        // OURS: Eden's screen y grows downward, so a stick up (y > 0) moves the
        // cursor up by subtracting; the client adds in its own frame space.
        let x = (self.pos[0] + v[0] * k).clamp(0.0, size[0].max(0.0));
        let y = (self.pos[1] - v[1] * k).clamp(0.0, size[1].max(0.0));
        self.pos = [x, y];
        Some(self.pos)
    }
}

/// The frames the cursor works with (the host's UI).
pub trait CursorHost {
    /// The focus flick `(dir)`: whether the cursor jumped to an anchor.
    fn flick(&mut self, dir: Flick) -> bool;
    /// The newly hovered frame, if [`snaps`] holds for it: its centre.
    fn snap(&mut self) -> Option<[f32; 2]>;
}

#[cfg(test)]
mod tests;
