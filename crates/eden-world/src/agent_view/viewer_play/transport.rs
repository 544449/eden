//! The Effect viewer's transport: pause, one-frame steps, speed, and seek as
//! restart plus fast-forward. While a play is up the agent view's frame time
//! goes through [`Transport::frame_dt`], so the whole stage (the ghosts, their
//! particles, and anything else on it) runs on the viewer's clock; with no play
//! it is the wall clock.
//!
//! A seek plays the effect again from its start and runs it forward
//! [`SEEK_CHUNK`] seconds a frame (a particle step of that size, never one
//! long jump) until it reaches the asked time, then holds there paused or
//! runs on.

/// One step's seconds (a 30 frames a second step).
pub const STEP: f32 = 1.0 / 30.0;
/// The seconds a seek runs forward each frame.
pub const SEEK_CHUNK: f32 = 1.0 / 30.0;
/// The speeds offered.
pub const SPEEDS: [f32; 6] = [0.1, 0.25, 0.5, 1.0, 2.0, 4.0];

/// What the window asks of the clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransportCommand {
    /// Hold (`true`) or run.
    Pause(bool),
    /// Run at this speed (a multiple of the wall clock).
    Speed(f32),
    /// Run one [`STEP`] while held.
    Step,
    /// Play again from the start and run forward to this many seconds.
    Seek(f32),
}

/// The viewer's clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transport {
    /// Held.
    pub paused: bool,
    /// The wall clock's multiple.
    pub speed: f32,
    /// Steps asked while held, not run yet.
    steps: u32,
    /// The seconds a seek still has to run forward.
    seek: Option<f32>,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            paused: false,
            speed: 1.0,
            steps: 0,
            seek: None,
        }
    }
}

impl Transport {
    /// Takes `command` (a seek's restart is the caller's).
    pub fn apply(&mut self, command: TransportCommand) {
        match command {
            TransportCommand::Pause(paused) => {
                self.paused = paused;
                self.steps = 0;
            }
            TransportCommand::Speed(speed) if speed.is_finite() && speed > 0.0 => {
                self.speed = speed;
            }
            TransportCommand::Speed(_) => {}
            TransportCommand::Step => {
                self.paused = true;
                self.steps = self.steps.saturating_add(1);
            }
            TransportCommand::Seek(to) => {
                self.steps = 0;
                self.seek = (to.is_finite() && to > 0.0).then_some(to);
            }
        }
    }

    /// A seek is running forward.
    pub const fn seeking(&self) -> bool {
        self.seek.is_some()
    }

    /// This frame's play seconds for `wall` seconds of the wall clock;
    /// `placed`: the play's ghosts stand (a seek waits for them, the clock
    /// held, then runs forward).
    pub fn frame_dt(&mut self, wall: f32, placed: bool) -> f32 {
        if let Some(left) = self.seek {
            if !placed {
                return 0.0;
            }
            let dt = left.min(SEEK_CHUNK);
            let rest = left - dt;
            self.seek = (rest > 1e-4).then_some(rest);
            return dt;
        }
        if self.paused {
            if self.steps > 0 {
                self.steps = self.steps.saturating_sub(1);
                return STEP;
            }
            return 0.0;
        }
        wall.max(0.0) * self.speed
    }
}

/// The play's clock as the window shows it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PlayClock {
    /// Seconds since its ghost was placed (since the last loop).
    pub elapsed: f32,
    /// Its sequence's length, seconds (0: none; an aura or a model runs on).
    pub length: f32,
    /// The transport.
    pub paused: bool,
    /// The wall clock's multiple.
    pub speed: f32,
    /// A seek runs forward.
    pub seeking: bool,
}

impl PlayClock {
    /// The readout: `t / length s, frame n` (30 a second).
    pub fn readout(&self) -> String {
        let frame = (self.elapsed / STEP).round();
        let length = if self.length > 0.0 {
            format!(" / {:.2}", self.length)
        } else {
            String::new()
        };
        let state = if self.seeking {
            ", seeking"
        } else if self.paused {
            ", paused"
        } else {
            ""
        };
        format!("{:.2}{length} s, frame {frame:.0}{state}", self.elapsed)
    }
}
