//! The screen shake (`StoC` 69–71) and GWToolbox's switch that stops it.
//!
//! - `69 CameraShake(m, s)` shakes with magnitude `m` for `s` seconds; a new
//!   shake replaces the old one.
//! - `70 …Agent(m, s, agent)`: needs the viewpoint agent and `agent` (both
//!   valid); `m' = max(0, m − 0.0032·d)`, `d` the 3D distance between their
//!   positions; shake only when `m' > 0`.
//! - `71 …Point(m, s, MapPoint)`: the same, `d` the 2D distance from the
//!   viewpoint agent to the point.
//! - Each frame the timer `= max(0, timer − dt)`. While it is not 0, each of
//!   x, y, z gets `m·(rand − 0.5)`, the same offset added to the eye and the
//!   look-at point (shaky cam off).
//! - GWToolbox's "Stop screen shake from skills or effects" drops `StoC 70`
//!   only (`GW::Packet::StoC::ScreenShake` is `GAME_SMSG 0x46`), default off
//!   (`GameSettings.cpp` 1945 (UI), 2344-2349, `GameSettings.h:149`; GWCA
//!   `StoC.h:302`, `Opcodes.h:228`, `origin/dev` `090f4ef59`).
//!
//! **OURS:** Eden's offsets come from a [`ClientRandom`] of their own (range
//! `[0, 1)`), so the jitter is not the client's sample for sample.
//!
//! **The shaky cam** `(a, b, s)` (a cinematic's; no `StoC` reaches it):
//!
//! - It starts three points `P0, P1, P2`, each axis `a·(rand − 0.5)`, drawn in
//!   that order, with `t = 0` and a timer of `s` seconds.
//! - While the timer runs, `t += dt · (1 / b)`; while `t ≥ 1`: `P0 = P1`,
//!   `P1 = P2`, `P2` drawn again, `t −= 1`. When the timer is at 0 the shaky
//!   cam ends.
//! - The offset is the spline `w0·P0 + w1·P1 + w2·P2` with
//!   `s = 0.75·t² − 0.25·t³`, `h = t/2`, `w0 = s − h`, `w1 = 1 − 2s`,
//!   `w2 = h + s` (P1 at `t = 0`, P2 at `t = 1`), the same on the eye and the
//!   look-at.
//!
//! A plain shake that starts during the shaky cam keeps the shaky motion, as in
//! the client.
//!
//! Source: the switch's rule from GWToolbox++ (MIT). GWCA names are labels only.

use eden_compat::client_random::ClientRandom;

/// GWToolbox's `forward_fix_z` default (`CameraUnlockModule.h:29`).
pub const KEEP_HEIGHT_DEFAULT: bool = true;
/// The agent/point shake's fall-off, magnitude per unit of distance.
pub const FALLOFF: f32 = 0.0032;
/// The offsets' generator seed (OURS, module docs).
const SEED: u32 = 1;

/// Where a shake comes from (`StoC` 69, 70, 71).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// `69`: the camera itself.
    Camera,
    /// `70`: at an agent, whose position is `at` (`None`: not valid).
    Agent {
        /// The agent's position.
        at: Option<[f32; 3]>,
    },
    /// `71`: at a map point `(x, y)`.
    Point([f32; 2]),
}

/// One shake as the server sent it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShakeMessage {
    /// The first float: the magnitude, world units.
    pub magnitude: f32,
    /// The second: the seconds it lasts.
    pub seconds: f32,
    /// Its source.
    pub source: Source,
}

/// GWToolbox's `stop_screen_shake` switch: whether `message` is dropped (only `70`'s).
#[must_use]
pub const fn stopped(message: &ShakeMessage, stop_screen_shake: bool) -> bool {
    stop_screen_shake && matches!(message.source, Source::Agent { .. })
}

/// The `CameraShake(m, s)` call a message makes, or `None` (no viewpoint, an
/// invalid agent, or a magnitude spent by the distance). `viewpoint`: the
/// viewpoint agent's position.
#[must_use]
pub fn resolve(message: &ShakeMessage, viewpoint: Option<[f32; 3]>) -> Option<(f32, f32)> {
    let distance = match message.source {
        Source::Camera => return Some((message.magnitude, message.seconds)),
        Source::Agent { at } => {
            let (v, a) = (viewpoint?, at?);
            let d = [a[0] - v[0], a[1] - v[1], a[2] - v[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        }
        Source::Point([x, y]) => {
            let v = viewpoint?;
            ((x - v[0]) * (x - v[0]) + (y - v[1]) * (y - v[1])).sqrt()
        }
    };
    let magnitude = (message.magnitude + distance * -FALLOFF).max(0.0);
    (magnitude > 0.0).then_some((magnitude, message.seconds))
}

/// The camera's shake: seconds left and magnitude.
#[derive(Clone, Debug, PartialEq)]
pub struct Shake {
    seconds: f32,
    magnitude: f32,
    /// The shaky cam's flag (its `b`; 0 off).
    shaky: f32,
    /// The shaky point.
    point: ShakyPoint,
    /// The offset the last [`Shake::offset`] gave (the one added this frame),
    /// for a second view over the same manager.
    last: Option<[f32; 3]>,
    rng: ClientRandom,
}

/// The shaky cam's spline state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ShakyPoint {
    /// `a`: each axis is `a·(r − 0.5)`.
    magnitude: f32,
    /// `b`: seconds per spline segment.
    period: f32,
    /// `t` in `[0, 1)` along `P1 → P2`.
    t: f32,
    points: [[f32; 3]; 3],
}

impl Default for Shake {
    fn default() -> Self {
        Self {
            seconds: 0.0,
            magnitude: 0.0,
            shaky: 0.0,
            point: ShakyPoint::default(),
            last: None,
            rng: ClientRandom::new(SEED),
        }
    }
}

/// `0.75` and `−0.25`: the spline's `s = 0.75·t² − 0.25·t³`.
const SPLINE_T2: f32 = 0.75;
const SPLINE_T3: f32 = -0.25;

impl Shake {
    /// `CameraShake(m, s)`.
    pub const fn start(&mut self, magnitude: f32, seconds: f32) {
        self.magnitude = magnitude;
        self.seconds = seconds;
    }

    /// The shaky camera `(a, b, s)`: three points drawn with magnitude `a`,
    /// period `b`, the timer `s`.
    pub fn start_shaky(&mut self, a: f32, b: f32, seconds: f32) {
        self.point = ShakyPoint {
            magnitude: a,
            period: b,
            t: 0.0,
            points: [[0.0; 3]; 3],
        };
        for i in 0..3 {
            let p = self.draw(a);
            if let Some(slot) = self.point.points.get_mut(i) {
                *slot = p;
            }
        }
        self.shaky = b;
        self.seconds = seconds;
        self.magnitude = 0.0;
    }

    /// One point, `a·(rand − 0.5)` per axis.
    fn draw(&mut self, a: f32) -> [f32; 3] {
        [0; 3].map(|_| a * (self.rng.next_f32() - 0.5))
    }

    /// The advance step. While the timer runs it counts down to 0 and the shaky
    /// point moves on by `dt / b`; each whole segment shifts `P0 ← P1 ← P2` and
    /// draws `P2` again. Once the timer is at 0 the shaky state is cleared.
    pub fn advance(&mut self, dt: f32) {
        if self.seconds == 0.0 {
            if self.shaky != 0.0 {
                self.shaky = 0.0;
                self.point = ShakyPoint::default();
            }
            return;
        }
        self.seconds = (self.seconds - dt).max(0.0);
        if self.shaky == 0.0 {
            return;
        }
        self.point.t += dt * (1.0 / self.point.period);
        while self.point.t >= 1.0 {
            let [_, p1, p2] = self.point.points;
            let p3 = self.draw(self.point.magnitude);
            self.point.points = [p1, p2, p3];
            self.point.t -= 1.0;
        }
    }

    /// Whether it is shaking.
    #[must_use]
    pub fn active(&self) -> bool {
        self.seconds != 0.0
    }

    /// The offset this call while the timer runs: the shaky spline when the
    /// flag is set, else `m·(r − 0.5)` per axis.
    pub fn offset(&mut self) -> Option<[f32; 3]> {
        let offset = if !self.active() {
            None
        } else if self.shaky != 0.0 {
            Some(self.point.spline())
        } else {
            let m = self.magnitude;
            Some([0; 3].map(|_| m * (self.rng.next_f32() - 0.5)))
        };
        self.last = offset;
        offset
    }

    /// The offset the last [`Self::offset`] gave. The client shakes whichever
    /// view is drawn, so another view (the cinematic's) adds the same offset
    /// instead of drawing its own. `None` once the timer has run out.
    #[must_use]
    pub fn last_offset(&self) -> Option<[f32; 3]> {
        if self.active() { self.last } else { None }
    }
}

impl ShakyPoint {
    /// The spline at `t`.
    #[allow(clippy::many_single_char_names, reason = "the spline's own terms")]
    fn spline(&self) -> [f32; 3] {
        let t = self.t;
        let t2 = t * t;
        let s = t2 * SPLINE_T2 + t * t2 * SPLINE_T3;
        let h = t * 0.5;
        let w = [s - h, 1.0 - (s + s), h + s];
        let [p0, p1, p2] = self.points;
        [0, 1, 2].map(|i| {
            let (a, b, c) = (
                p0.get(i).copied().unwrap_or(0.0),
                p1.get(i).copied().unwrap_or(0.0),
                p2.get(i).copied().unwrap_or(0.0),
            );
            a * w[0] + w[1] * b + w[2] * c
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp, reason = "exact values from the rules")]

    use super::*;

    fn agent(at: Option<[f32; 3]>) -> ShakeMessage {
        ShakeMessage {
            magnitude: 10.0,
            seconds: 0.5,
            source: Source::Agent { at },
        }
    }

    /// The agent/point shake: the magnitude falls by 0.0032 a unit of
    /// distance (3D to an agent, 2D to a point) and a spent one does not
    /// shake; `69` is never attenuated; no viewpoint, no shake. **Fails if**
    /// the fall-off or a distance rule is lost.
    #[test]
    fn a_shake_falls_off_with_the_distance_from_the_viewpoint() {
        let me = Some([0.0, 0.0, 0.0]);
        let (m, s) = resolve(&agent(Some([1000.0, 0.0, 0.0])), me).unwrap();
        assert!((m - 6.8).abs() < 1e-4, "{m}");
        assert_eq!(s, 0.5);
        // 3D: the height counts toward an agent.
        let (m3, _) = resolve(&agent(Some([0.0, 600.0, 800.0])), me).unwrap();
        assert!((m3 - 6.8).abs() < 1e-4, "{m3}");
        // 2D to a point, whatever the viewpoint's height.
        let point = ShakeMessage {
            source: Source::Point([1000.0, 0.0]),
            ..agent(None)
        };
        let (mp, _) = resolve(&point, Some([0.0, 0.0, 500.0])).unwrap();
        assert!((mp - 6.8).abs() < 1e-4, "{mp}");
        assert_eq!(resolve(&agent(Some([4000.0, 0.0, 0.0])), me), None, "spent");
        assert_eq!(resolve(&agent(None), me), None, "an invalid agent");
        assert_eq!(resolve(&agent(Some([1.0, 0.0, 0.0])), None), None);
        let camera = ShakeMessage {
            source: Source::Camera,
            ..agent(None)
        };
        assert_eq!(resolve(&camera, None), Some((10.0, 0.5)));
    }

    /// GWToolbox's switch drops `70` only, and only when on (default off).
    #[test]
    fn the_switch_stops_the_agent_shake_only() {
        let camera = ShakeMessage {
            source: Source::Camera,
            ..agent(None)
        };
        let point = ShakeMessage {
            source: Source::Point([0.0, 0.0]),
            ..agent(None)
        };
        assert!(stopped(&agent(None), true));
        assert!(!stopped(&agent(None), false));
        assert!(!stopped(&camera, true));
        assert!(!stopped(&point, true));
    }

    /// The timer runs down by `dt` to 0; while it runs each offset is within
    /// `±m/2` per axis; then none. **Fails if** the timer never ends.
    #[test]
    fn the_shake_lasts_its_seconds_and_stays_within_half_its_magnitude() {
        let mut s = Shake::default();
        assert_eq!(s.offset(), None);
        s.start(8.0, 0.25);
        for _ in 0..3 {
            let d = s.offset().expect("shaking");
            assert!(d.iter().all(|v| v.abs() <= 4.0), "{d:?}");
            s.advance(0.1);
        }
        assert!(!s.active());
        assert_eq!(s.offset(), None);
    }

    /// `last_offset` is the offset the last `offset`
    /// drew, so a second view over the same manager adds the same jitter.
    /// It is none once the timer has run out.
    #[test]
    fn a_second_view_reads_the_same_offset() {
        let mut s = Shake::default();
        assert_eq!(s.last_offset(), None);
        s.start(10.0, 0.5);
        let o = s.offset();
        assert!(o.is_some());
        assert_eq!(s.last_offset(), o);
        assert_eq!(s.last_offset(), o, "reading does not draw");
        s.advance(1.0);
        assert_eq!(s.last_offset(), None);
    }

    /// The shaky cam starts
    /// at `P1` (`t = 0`). Half a period on, it is the spline's mid weights.
    /// A whole segment shifts `P0 ← P1 ← P2` and draws a new `P2`. A plain
    /// shake started meanwhile keeps the shaky arm. When the timer reaches 0
    /// the offset ends, and the next step clears the shaky state.
    #[test]
    fn the_shaky_cam_follows_its_spline_and_shifts_its_points() {
        let mut s = Shake::default();
        s.start_shaky(20.0, 0.5, 1.0);
        let [p0, p1, p2] = s.point.points;
        for p in [p0, p1, p2] {
            assert!(p.iter().all(|v| v.abs() <= 10.0));
        }
        assert_eq!(s.offset(), Some(p1), "t = 0 is P1");
        s.advance(0.25);
        assert!((s.point.t - 0.5).abs() < 1e-6);
        let (t, t2) = (0.5_f32, 0.25_f32);
        let sp = 0.75 * t2 - 0.25 * t * t2;
        let w = [sp - 0.25, 1.0 - 2.0 * sp, 0.25 + sp];
        let o = s.offset().expect("running");
        for i in 0..3 {
            let want = p0[i] * w[0] + p1[i] * w[1] + p2[i] * w[2];
            assert!((o[i] - want).abs() < 1e-4);
        }
        s.advance(0.3);
        assert_eq!(s.point.points[0], p1);
        assert_eq!(s.point.points[1], p2);
        assert!((s.point.t - 0.1).abs() < 1e-4);
        s.start(5.0, 0.4);
        assert_eq!(s.offset(), Some(s.point.spline()), "the shaky arm stays");
        s.advance(1.0);
        assert_eq!(s.offset(), None);
        s.advance(0.01);
        assert_eq!(s.shaky, 0.0);
        assert_eq!(s.point, ShakyPoint::default());
    }
}
