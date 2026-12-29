//! The environment probe's pure logic: the six face cameras, where the probe
//! sits, and which faces to redraw each frame. No Vulkan.
//!
//! **OURS.** The client draws no dynamic probe; its env-mapped materials
//! sample static, authored cubes. This is Eden's own probe, not a client
//! behaviour.
//!
//! # The faces, and why D3D's table is also Vulkan's
//!
//! [`CubeFace`] carries the face table: D3D's cube order
//! (+X, −X, +Y, −Y, +Z, −Z) with D3D's up vectors, in the game's world coordinates
//! unchanged (up is −Z), so the cube is **world-space**: a sample along a world
//! direction returns what the probe saw that way.
//!
//! [`face_camera`] feeds a face's forward and up to [`crate::camera::camera`]
//! with a 90° frustum and aspect 1. That camera's `look_at` sends
//! `cross(up, forward)` to view `+X` (image right) and `up` to view `+Y`, and the
//! projection's one `y` flip puts view `+Y` at the image's top row (row 0 under
//! a positive-height viewport). Vulkan's cube sampling (the spec's *cube map
//! face selection* table) reads layer `k` with `s` along that same right and
//! `t` down along `−up`, for all six faces. So a face drawn with the main
//! pass's own camera code lands where `textureLod(samplerCube, dir)` reads it,
//! with no per-face flip. `each_face_draws_where_the_cube_sampler_reads` is
//! the test. The view is a proper rotation like the main camera's, so the
//! winding and the cull mode are unchanged in the faces.
//!
//! # The schedule
//!
//! [`Schedule::plan`]: all six faces on
//! the first capture, a map change or a teleport (a move of more than
//! [`TELEPORT_DISTANCE`] in one frame); while moving, one face at a time, round
//! robin over the stale faces; standing still, one face every `idle_frames`
//! frames ([`DEFAULT_IDLE_FRAMES`]; 0 is never). [`Schedule::captured`]: a face
//! counts only once its draw is recorded, so a frame whose draws did not happen
//! is planned again.
//!
//! **OURS (a full refresh is expensive):** a face is stale only once the probe
//! is [`PROBE_MOVE_REFRESH`] from where that face was captured, and moving
//! draws at most one face every [`PROBE_MOVE_FRAMES`] frames. Wet reflections
//! are blurred, so a face a few steps old is still right.
//!
//! **No down face, OURS:** wet ground reflects only
//! the upper hemisphere, so [`SKIPPED_FACE`] (+Z, the game's down) is never planned:
//! a full capture is [`DRAWN_FACES`] faces, and the round robin and the idle
//! refresh pass over it. Its layer stays "uncovered" (cleared by the target),
//! so a stray lookup falls to the live sky.
//!
//! # The fade (OURS)
//!
//! A refreshed face does not replace what the consumers sample at once:
//! [`Fade`] blends the shown face toward the capture over
//! [`PROBE_FADE_SECONDS`], linear in time and frame-rate independent, so
//! moving foliage, a lightning flash or a new viewpoint ramps in instead of
//! stepping. A full capture ([`Reason::snaps`]) still replaces it at once.
//!
//! # Which props a face draws (OURS)
//!
//! [`probe_draws_part`]: none whose bounding sphere subtends less than
//! [`PROBE_MIN_DEGREES`] from the probe, and none farther than
//! [`PROBE_PROP_RADIUS`]. Small and far things vanish in a blurred
//! reflection.
//!
//! Nothing here invalidates on a loading screen: a caller that reloads a map keeping its id, or
//! recreates the
//! target, starts a new [`Schedule`].
//!
//! # Placement
//!
//! The player, or the map explorer's orbit focus, raised by
//! [`PROBE_HEAD_HEIGHT`] ([`probe_position`]). **OURS**.
//!
//! The probe and its near plane are Eden's own, not the client's.

use crate::camera::{self, Camera, ProjectionError};

/// How far above the anchor the probe sits, in world units: head
/// height, about 100–150, to tune. **OURS.**
pub const PROBE_HEAD_HEIGHT: f32 = 125.0;

/// The faces of a cube.
pub const FACE_COUNT: usize = 6;

/// The face no plan draws: +Z, the game's down (wet ground reflects the upper
/// hemisphere only). **OURS.**
pub const SKIPPED_FACE: CubeFace = CubeFace::PosZ;

/// The faces a full capture draws: all but [`SKIPPED_FACE`].
pub const DRAWN_FACES: usize = FACE_COUNT - 1;

/// The faces' near plane (OURS: the ground is ~130 units under the eye).
pub const PROBE_NEAR: f32 = 16.0;

/// The faces' far plane: the client's 48,000. A far plane of 8000 saves
/// nothing: the terrain cost and the prop draws were unchanged (the props are
/// already capped at [`PROBE_PROP_RADIUS`]), so it stays.
pub const PROBE_FAR: f32 = camera::CLIENT_Z_FAR;

/// A move longer than this in one frame is a teleport, and all six faces are
/// redrawn; the comparison is strict.
pub const TELEPORT_DISTANCE: f32 = 1000.0;

/// A face captured within this distance of the eye is current; farther, it is
/// stale and moving redraws it. **OURS** (~150 to start). The comparison is
/// strict.
pub const PROBE_MOVE_REFRESH: f32 = 150.0;

/// While moving, at most one face every this many frames. **OURS** (2 to start).
pub const PROBE_MOVE_FRAMES: u32 = 2;

/// A face draws no prop whose bounding sphere subtends less than this many
/// degrees from the probe. **OURS** (~2 to start).
pub const PROBE_MIN_DEGREES: f32 = 2.0;

/// A face draws no prop whose bounding sphere is farther than this from the
/// probe: the faces' cap on the props' own keep radius. **OURS**.
pub const PROBE_PROP_RADIUS: f32 = 5000.0;

/// Standing still, one face every this many frames; 0 is never.
pub const DEFAULT_IDLE_FRAMES: u32 = 30;

/// How long a refreshed face takes to replace what the consumers sample, in
/// seconds ([`Fade`]). **OURS** (so a refresh does not show
/// as a step); `untuned`.
pub const PROBE_FADE_SECONDS: f32 = 0.5;

/// A cube face, in D3D's order, which is Vulkan's layer order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum CubeFace {
    /// Layer 0, looking along world `+X`.
    #[default]
    PosX,
    /// Layer 1, looking along world `−X`.
    NegX,
    /// Layer 2, looking along world `+Y`.
    PosY,
    /// Layer 3, looking along world `−Y`.
    NegY,
    /// Layer 4, looking along world `+Z` (the game's down).
    PosZ,
    /// Layer 5, looking along world `−Z` (the game's up).
    NegZ,
}

impl CubeFace {
    /// The six, in layer order.
    pub const ALL: [Self; FACE_COUNT] = [
        Self::PosX,
        Self::NegX,
        Self::PosY,
        Self::NegY,
        Self::PosZ,
        Self::NegZ,
    ];

    /// The array layer of the cube image this face is drawn into.
    #[must_use]
    pub const fn layer(self) -> u32 {
        self as u32
    }

    /// The face's view direction in game world coordinates.
    #[must_use]
    pub const fn forward(self) -> [f32; 3] {
        match self {
            Self::PosX => [1.0, 0.0, 0.0],
            Self::NegX => [-1.0, 0.0, 0.0],
            Self::PosY => [0.0, 1.0, 0.0],
            Self::NegY => [0.0, -1.0, 0.0],
            Self::PosZ => [0.0, 0.0, 1.0],
            Self::NegZ => [0.0, 0.0, -1.0],
        }
    }

    /// The face's up (the image's top) in game world coordinates, D3D's cube
    /// convention.
    #[must_use]
    pub const fn up(self) -> [f32; 3] {
        match self {
            Self::PosX | Self::NegX | Self::PosZ | Self::NegZ => [0.0, 1.0, 0.0],
            Self::PosY => [0.0, 0.0, -1.0],
            Self::NegY => [0.0, 0.0, 1.0],
        }
    }

    /// Whether plans draw this face (all but [`SKIPPED_FACE`]).
    #[must_use]
    pub const fn is_drawn(self) -> bool {
        !matches!(self, Self::PosZ)
    }

    /// The next face plans draw, after this one (passing over
    /// [`SKIPPED_FACE`]).
    #[must_use]
    pub const fn next_drawn(self) -> Self {
        let next = self.next();
        if next.is_drawn() { next } else { next.next() }
    }

    /// The next face in the round robin, wrapping from −Z to +X.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::PosX => Self::NegX,
            Self::NegX => Self::PosY,
            Self::PosY => Self::NegY,
            Self::NegY => Self::PosZ,
            Self::PosZ => Self::NegZ,
            Self::NegZ => Self::PosX,
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// Face `face`'s camera from `eye`: 90° vertical field of view, aspect 1,
/// [`PROBE_NEAR`] to `far` (the probe passes [`PROBE_FAR`]). See the
/// module docs for why no face needs a flip.
///
/// # Errors
///
/// [`ProjectionError::NoView`] when `eye` is not finite;
/// [`ProjectionError::Frustum`] when `far` is not beyond [`PROBE_NEAR`].
pub fn face_camera(face: CubeFace, eye: [f32; 3], far: f32) -> Result<Camera, ProjectionError> {
    let [fx, fy, fz] = face.forward();
    let [ex, ey, ez] = eye;
    camera::camera(
        eye,
        [ex + fx, ey + fy, ez + fz],
        face.up(),
        std::f32::consts::FRAC_PI_2,
        1.0,
        PROBE_NEAR,
        far,
    )
}

/// Where the probe sits for an anchor (the player, or the map explorer's
/// orbit focus): raised by [`PROBE_HEAD_HEIGHT`], up being −Z. `None` when the
/// anchor is not finite.
#[must_use]
pub fn probe_position(anchor: [f32; 3]) -> Option<[f32; 3]> {
    let [x, y, z] = anchor;
    let eye = [x, y, z - PROBE_HEAD_HEIGHT];
    eye.iter().all(|c| c.is_finite()).then_some(eye)
}

/// Why a [`Plan`] draws what it draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// All six: the probe has never had all six faces recorded.
    FirstCapture,
    /// All six: the map id changed.
    MapChange,
    /// All six: the eye moved more than [`TELEPORT_DISTANCE`] in one frame.
    Teleport,
    /// One face: the next stale face, in round robin.
    Moving,
    /// None: a face is stale, but the last one moving drew was fewer than
    /// [`PROBE_MOVE_FRAMES`] frames ago.
    MoveWait,
    /// One face: standing still, and `idle_frames` frames have passed.
    IdleRefresh,
    /// None: every face is current and no idle refresh is due.
    StandingStill,
    /// None: the anchor is not finite. The schedule is left unchanged.
    NotFinite,
}

impl Reason {
    /// Whether the plan's faces replace what the consumers sample at once
    /// rather than fade in ([`Fade`]): a full capture (the first, a map
    /// change, a teleport), whose old faces show another place.
    #[must_use]
    pub const fn snaps(self) -> bool {
        matches!(self, Self::FirstCapture | Self::MapChange | Self::Teleport)
    }
}

/// One face's state in a [`Fade`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum FaceFade {
    /// What the consumers sample is the face's latest capture.
    #[default]
    Settled,
    /// Replace it at the next step.
    Snap,
    /// Fading in, this share of the way through.
    Ramp(f32),
}

/// Each face's fade from what the consumers sample (the shown cube) toward
/// its latest capture. **OURS**: a refreshed face written straight into the
/// sampled cube would show every change as a step.
///
/// The fade is linear in time and needs no copy of where it started: with the
/// shown face at `A + (B − A)·p`, `mix(shown, B, (p′ − p) / (1 − p))` is
/// `A + (B − A)·p′`. So any split of the same time into frames gives the same
/// result (frame-rate independent), and the last step's weight is exactly 1,
/// which ends the fade on the capture bit for bit however the 8-bit steps
/// rounded. A face captured again mid-fade starts a new fade from what is
/// shown.
#[derive(Debug, Clone, Default)]
pub struct Fade {
    faces: [FaceFade; FACE_COUNT],
}

impl Fade {
    /// `face` was captured this frame: it fades in from the next
    /// [`Fade::step`], or with `snap` ([`Reason::snaps`]) replaces the shown
    /// face at once.
    pub fn captured(&mut self, face: CubeFace, snap: bool) {
        if let Some(state) = self.faces.get_mut(face.index()) {
            *state = if snap || *state == FaceFade::Snap {
                FaceFade::Snap
            } else {
                FaceFade::Ramp(0.0)
            };
        }
    }

    /// Advances every fade by `dt` seconds of a fade lasting `seconds` (0 or
    /// less: none, every capture snaps), and returns each layer's weight for
    /// this frame, `shown = mix(shown, captured, weight)`: 0 leaves the layer
    /// as it is, 1 replaces it.
    pub fn step(&mut self, dt: f32, seconds: f32) -> [f32; FACE_COUNT] {
        let mut weights = [0.0; FACE_COUNT];
        for (state, weight) in self.faces.iter_mut().zip(&mut weights) {
            let from = match *state {
                FaceFade::Settled => continue,
                FaceFade::Snap => 1.0,
                FaceFade::Ramp(p) => p,
            };
            let to = if seconds > 0.0 && dt.is_finite() {
                (from + dt.max(0.0) / seconds).min(1.0)
            } else {
                1.0
            };
            if to >= 1.0 {
                *weight = 1.0;
                *state = FaceFade::Settled;
            } else {
                *weight = (to - from) / (1.0 - from);
                *state = FaceFade::Ramp(to);
            }
        }
        weights
    }
}

/// The faces to draw this frame, and from where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    /// One flag per face, in layer order.
    pub faces: [bool; FACE_COUNT],
    /// The probe's position this frame. The anchor itself under
    /// [`Reason::NotFinite`].
    pub eye: [f32; 3],
    /// Why.
    pub reason: Reason,
}

impl Plan {
    fn all(eye: [f32; 3], reason: Reason) -> Self {
        Self {
            faces: CubeFace::ALL.map(CubeFace::is_drawn),
            eye,
            reason,
        }
    }

    fn one(face: CubeFace, eye: [f32; 3], reason: Reason) -> Self {
        let mut faces = [false; FACE_COUNT];
        if let Some(flag) = faces.get_mut(face.index()) {
            *flag = true;
        }
        Self { faces, eye, reason }
    }

    fn none(eye: [f32; 3], reason: Reason) -> Self {
        Self {
            faces: [false; FACE_COUNT],
            eye,
            reason,
        }
    }

    /// The faces to draw, in layer order.
    pub fn drawn(&self) -> impl Iterator<Item = CubeFace> + '_ {
        CubeFace::ALL
            .into_iter()
            .zip(self.faces)
            .filter_map(|(face, on)| on.then_some(face))
    }
}

/// The refresh schedule's state across frames; see the module docs.
#[derive(Debug, Clone, Default)]
pub struct Schedule {
    /// The map of the last plan; `None` before the first.
    map: Option<u32>,
    /// Which faces are recorded since the first capture or the map change.
    captured: [bool; FACE_COUNT],
    /// Where each face was last recorded from.
    face_eye: [[f32; 3]; FACE_COUNT],
    /// The round robin's next face.
    next_face: CubeFace,
    /// Still frames since the last face drawn by moving or idling.
    idle: u32,
    /// Frames left before moving may draw a face again (0: it may now).
    move_wait: u32,
    /// The last plan's eye.
    prev_eye: Option<[f32; 3]>,
}

impl Schedule {
    /// The faces to draw this frame, for the probe anchored at `anchor` on map
    /// `map`, refreshing one face every `idle_frames` still frames (0 = never).
    pub fn plan(&mut self, map: u32, anchor: [f32; 3], idle_frames: u32) -> Plan {
        let Some(eye) = probe_position(anchor) else {
            return Plan::none(anchor, Reason::NotFinite);
        };
        let full = if self.map != Some(map) {
            let first = self.map.is_none();
            self.map = Some(map);
            self.captured = [false; FACE_COUNT];
            Some(if first {
                Reason::FirstCapture
            } else {
                Reason::MapChange
            })
        } else if !CubeFace::ALL
            .into_iter()
            .zip(self.captured)
            .all(|(face, captured)| captured || !face.is_drawn())
        {
            Some(Reason::FirstCapture)
        } else if self
            .prev_eye
            .is_some_and(|prev| distance(prev, eye) > TELEPORT_DISTANCE)
        {
            Some(Reason::Teleport)
        } else {
            None
        };
        self.prev_eye = Some(eye);
        if let Some(reason) = full {
            return Plan::all(eye, reason);
        }

        let wait = self.move_wait;
        self.move_wait = wait.saturating_sub(1);
        let mut face = self.next_face;
        for _ in 0..FACE_COUNT {
            let stale = self
                .face_eye
                .get(face.index())
                .is_none_or(|&at| distance(at, eye) > PROBE_MOVE_REFRESH);
            if face.is_drawn() && stale {
                self.idle = 0;
                if wait > 0 {
                    return Plan::none(eye, Reason::MoveWait);
                }
                self.move_wait = PROBE_MOVE_FRAMES.saturating_sub(1);
                self.next_face = face.next_drawn();
                return Plan::one(face, eye, Reason::Moving);
            }
            face = face.next();
        }
        if idle_frames > 0 {
            self.idle = self.idle.saturating_add(1);
            if self.idle >= idle_frames {
                self.idle = 0;
                self.next_face = face.next_drawn();
                return Plan::one(face, eye, Reason::IdleRefresh);
            }
        }
        Plan::none(eye, Reason::StandingStill)
    }

    /// Whether every drawn face has been recorded since the first capture or
    /// the map change.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.map.is_some()
            && CubeFace::ALL
                .into_iter()
                .zip(self.captured)
                .all(|(face, captured)| captured || !face.is_drawn())
    }

    /// Records that `face` was drawn from `eye` (the plan's). Call it once per
    /// face drawn, after its draws are recorded.
    pub fn captured(&mut self, face: CubeFace, eye: [f32; 3]) {
        if let Some(at) = self.face_eye.get_mut(face.index()) {
            *at = eye;
        }
        if let Some(flag) = self.captured.get_mut(face.index()) {
            *flag = true;
        }
    }
}

/// Whether a face drawn from `eye` draws a prop of world bounds
/// `(min, max)`: its bounding sphere subtends at least [`PROBE_MIN_DEGREES`]
/// and is no farther than [`PROBE_PROP_RADIUS`]. An eye inside the sphere
/// always draws it.
#[must_use]
pub fn probe_draws_part(eye: [f32; 3], (min, max): ([f32; 3], [f32; 3])) -> bool {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    let centre = [
        f32::midpoint(x0, x1),
        f32::midpoint(y0, y1),
        f32::midpoint(z0, z1),
    ];
    let radius = distance(min, max) / 2.0;
    let d = distance(eye, centre);
    if d <= radius {
        return true;
    }
    d - radius <= PROBE_PROP_RADIUS && 2.0 * (radius / d).asin() >= PROBE_MIN_DEGREES.to_radians()
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    let (dx, dy, dz) = (ax - bx, ay - by, az - bz);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

#[cfg(test)]
mod tests;
