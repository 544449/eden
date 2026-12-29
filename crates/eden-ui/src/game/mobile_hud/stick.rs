//! The mobile interface's two free areas: the movement stick on the left
//! ([`Stick`]) and the camera swipe zone on the rest ([`Swipe`]). Pure: the
//! caller says which finger did what, where, and when.
//!
//! Positions are in any one unit with `y` down; the caller's sizes in inches
//! turn into it.

/// A full tilt of the stick, inches.
pub const STICK_RADIUS_INCHES: f32 = 0.75;
/// The walk vector is the tilt times its own length to this power.
const STICK_POWER: i32 = 3;
/// A tilt whose squared length is no more than this is none.
const STICK_STILL: f32 = 1e-5;
/// The walk vector pulled back further than this (the cosine of 45 degrees)
/// ends autorun.
const AUTORUN_CANCEL: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Two presses, and the second one's release, within this make autorun.
const DOUBLE_TAP_MS: f64 = 300.0;

/// What a finger is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finger {
    /// A touch, by its id.
    Touch(u64),
    /// A held mouse button, by its number.
    Mouse(u8),
}

/// The stick: it stands where the finger came down until the finger is up.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stick {
    held: Option<Held>,
    /// The last touch, ms.
    last: Option<f64>,
    /// The held touch came soon after the one before.
    second: bool,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    finger: Finger,
    origin: [f32; 2],
    radius: f32,
    /// In `-1..=1`, `y` up, at most 1 long.
    tilt: [f32; 2],
    /// When it came down, ms.
    since: f64,
    /// The furthest it has been from `origin`.
    far: f32,
}

impl Stick {
    /// `finger` came down at `at`; `false` while another holds the stick.
    pub fn press(&mut self, finger: Finger, at: [f32; 2], radius: f32, now_ms: f64) -> bool {
        if self.held.is_some() {
            return false;
        }
        if let Finger::Touch(_) = finger {
            self.second = self.last.is_some_and(|t| now_ms - t < DOUBLE_TAP_MS);
            self.last = Some(now_ms);
        }
        self.held = Some(Held {
            finger,
            origin: at,
            radius: radius.max(1.0),
            tilt: [0.0; 2],
            since: now_ms,
            far: 0.0,
        });
        true
    }

    /// Where `finger` came down, if it was a tap until now: as short and as
    /// still as the swipe zone's, with `unit` the size of one interface unit.
    #[must_use]
    pub fn tap(&self, finger: Finger, unit: f32, now_ms: f64) -> Option<[f32; 2]> {
        let h = self.held.filter(|h| h.finger == finger)?;
        let short = now_ms - h.since < f64::from(SWIPE_HOLD) * 1000.0;
        (short && h.far < SWIPE_DISTANCE * unit).then_some(h.origin)
    }

    /// Whether `finger` holds the stick.
    #[must_use]
    pub fn holds(&self, finger: Finger) -> bool {
        self.held.is_some_and(|h| h.finger == finger)
    }

    /// The holding finger is at `at`: anywhere, also outside the stick's
    /// area; past the radius the tilt stays at full.
    pub fn moved(&mut self, finger: Finger, at: [f32; 2]) {
        let Some(h) = self.held.as_mut().filter(|h| h.finger == finger) else {
            return;
        };
        let x = (at[0] - h.origin[0]) / h.radius;
        let y = (h.origin[1] - at[1]) / h.radius;
        h.far = h.far.max(x.hypot(y) * h.radius);
        let long = x.hypot(y).max(1.0);
        h.tilt = [x / long, y / long];
    }

    /// The finger is up (or the window lost it, `lifted` false): the stick
    /// goes. `true`: the second of two quick taps, autorun goes on.
    pub fn release(&mut self, finger: Finger, lifted: bool, now_ms: f64) -> bool {
        if !self.holds(finger) {
            return false;
        }
        self.held = None;
        let quick = self.last.is_some_and(|t| now_ms - t < DOUBLE_TAP_MS);
        let tap = matches!(finger, Finger::Touch(_)) && lifted;
        std::mem::take(&mut self.second) && quick && tap
    }

    /// The walk vector, `y` forward; zero while nothing holds the stick or
    /// it is not tilted.
    #[must_use]
    pub fn walk(&self) -> [f32; 2] {
        let [x, y] = self.held.map_or([0.0; 2], |h| h.tilt);
        let long = x * x + y * y;
        if long <= STICK_STILL {
            return [0.0; 2];
        }
        let k = long.sqrt().powi(STICK_POWER);
        [x * k, y * k]
    }

    /// Whether the stick is pulled back far enough to end autorun.
    #[must_use]
    pub fn cancels_autorun(&self) -> bool {
        -self.walk()[1] > AUTORUN_CANCEL
    }

    /// The stick to draw: its middle, its radius and its tilt (`y` up).
    #[must_use]
    pub fn shown(&self) -> Option<([f32; 2], f32, [f32; 2])> {
        self.held.map(|h| (h.origin, h.radius, h.tilt))
    }
}

/// A finger still this long is no tap: on the swipe zone it is the held left
/// button, seconds.
const SWIPE_HOLD: f32 = 0.2;
/// A finger on the stick that moved this far is no tap, interface units.
const SWIPE_DISTANCE: f32 = 3.0;
/// The look of one swipe length, across and up, in the mouse look's units.
const SWIPE_LOOK: [f32; 2] = [1000.0, 500.0];
/// A swipe length by the screen's shorter side, both in inches: the first
/// pair's at that size and below, the second's at that size and above, in
/// between in proportion.
const SWIPE_LENGTH: [[f32; 2]; 2] = [[3.0, 0.75], [6.0, 1.25]];

/// The length of one swipe on a screen whose shorter side is `side` inches.
#[must_use]
pub fn swipe_length(side: f32) -> f32 {
    let [[small, short], [large, long]] = SWIPE_LENGTH;
    let t = ((side - small) / (large - small)).clamp(0.0, 1.0);
    short + (long - short) * t
}

/// The swipe zone's finger: a short still touch is a click into the world, a
/// still one held past [`SWIPE_HOLD`] is the held left button
/// ([`Swipe::advance`]), one moved past the slop first turns the camera.
#[derive(Clone, Copy, Debug, Default)]
pub struct Swipe {
    held: Option<Drag>,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    id: u64,
    start: [f32; 2],
    at: [f32; 2],
    seconds: f32,
    swiping: bool,
}

impl Swipe {
    /// Touch `id` came down at `at`; `false` while another holds the zone.
    pub fn press(&mut self, id: u64, at: [f32; 2]) -> bool {
        if self.held.is_some() {
            return false;
        }
        self.held = Some(Drag {
            id,
            start: at,
            at,
            seconds: 0.0,
            swiping: false,
        });
        true
    }

    /// Whether touch `id` holds the zone.
    #[must_use]
    pub fn holds(&self, id: u64) -> bool {
        self.held.is_some_and(|d| d.id == id)
    }

    /// Whether the zone's touch moved past the slop: the camera's look.
    #[must_use]
    pub fn swiping(&self) -> bool {
        self.held.is_some_and(|d| d.swiping)
    }

    /// `dt` seconds passed: the touch that is now held past [`SWIPE_HOLD`]
    /// without a swipe, and where it is. It leaves the zone (it is the held
    /// left button from now).
    pub fn advance(&mut self, dt: f32) -> Option<(u64, [f32; 2])> {
        let d = self.held.as_mut()?;
        d.seconds += dt;
        if d.swiping || d.seconds < SWIPE_HOLD {
            return None;
        }
        self.held.take().map(|d| (d.id, d.at))
    }

    /// Touch `id` is at `at`, with `slop` how far it moves before it is a
    /// swipe and `length` that of one swipe ([`swipe_length`]): the look it
    /// makes, `y` up. The move that makes it a swipe turns nothing yet.
    pub fn moved(&mut self, id: u64, at: [f32; 2], slop: f32, length: f32) -> [f32; 2] {
        let Some(d) = self.held.as_mut().filter(|d| d.id == id) else {
            return [0.0; 2];
        };
        let [dx, dy] = [at[0] - d.at[0], d.at[1] - at[1]];
        d.at = at;
        if d.swiping {
            let length = length.max(1.0);
            return [dx / length * SWIPE_LOOK[0], dy / length * SWIPE_LOOK[1]];
        }
        let far = (at[0] - d.start[0]).hypot(at[1] - d.start[1]);
        d.swiping = far > slop;
        [0.0; 2]
    }

    /// Touch `id` is up (or lost, `lifted` false): where it clicks, if it
    /// was no swipe.
    pub fn release(&mut self, id: u64, lifted: bool) -> Option<[f32; 2]> {
        let d = self.held.take_if(|d| d.id == id)?;
        (lifted && !d.swiping).then_some(d.start)
    }
}

#[cfg(test)]
mod tests;
