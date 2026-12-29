//! The compass canvas: other players' strokes (`StoC 145 MinimapDraw`) and pings
//! (`StoC 146 MinimapPing`, a one-knot new stroke), their timing and fade,
//! and the ribbon and ping geometry the compass draws; and the local pen
//! ([`StrokeCanvas::pen_down`] / [`StrokeCanvas::pen_move`] /
//! [`StrokeCanvas::pen_up`] / [`StrokeCanvas::pen_flush`]), whose
//! [`DrawOrder`]s are `CtoS 43`'s — the host sends them.
//!
//! | Send rule | Source | Status |
//! |---|---|---|
//! | Mouse down: refused while knots are queued; the session id pops a FIFO seeded `7, 6, …, 0`, else a counter from 8; a `{0, session}` stroke, white, with **two** identical knots at the point | | |
//! | Mouse move while drawing: within 25 ms of the last knot the tail follows the point; else a knot is appended and queued (`round(world / 96)`), the stroke's origin queued first the first time | | |
//! | Mouse up: the tail goes to the point, which is queued; fewer than 3 knots and nothing queued before is a click: a local red ping and the stroke freed | | |
//! | The flush: `dt` against a timer, reset to `250 − timer` when it runs out, then the queue goes as one `CtoS 43 {session, n, n knots}` | | |
//! | A local stroke whose last knot expired is freed and its id goes back to the FIFO | | Assumed: a freed click's id goes back too |
//! | More than 16 queued knots (the message's bound) go as several messages | — | OURS: a frame slower than 400 ms |
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | Received points: find `{player, session}`; one knot and no stroke → a red ping at `knot·96`; else append knots `showAt = now + 25·(i+1)` ms, `pos = knot·96` | | |
//! | Strokes are white (`0xFFFFFFFF`) | | |
//! | A knot lives 5 s; intensity `1 − (showAt − now)/25` before it is due (remote), else `1 − (age/5)²`, floored at 0; alpha `floor(intensity·255)` | | |
//! | World → canvas per knot, clamped onto radius `0.375` (not culled) | | |
//! | Uniform Catmull-Rom, tension ½; `t = 0.25, 0.5, 0.75` per segment; endpoints repeat; a one-knot stroke draws nothing | | |
//! | Ribbon: half-width `1.92` canvas units along the normalised derivative's perpendicular, flipped when it reverses; `u ∈ {0, 0.5}` across, `v` = 0 at the first knot, 0.5 at the last, 0.25 between, on the dot sheet 50465 with op 4 | | |
//! | Pings: ≤ 8; 3 s; `t = fmod(age, 1)`; ring alpha `a·(1 − t²)`, ring texture scale `k/t2` with `t2 = max(age > 1 ? 0.4t : t, 0.001)`, `k` 2 for an agent's ping, else 1; dot (50468, op 4) at the ping clamped to 0.375, scale 19.2, alpha `a` until 2 s then `a·(1 − t²)`; ring 49225 over the 16-gon disc | | |
//! | The ring's mapping: the disc maps the whole texture over its square; the ring texture is transformed by `T(½)·S(k/t2)·T(−½)·T(off)` with `off` = half the ping's **unclamped** rim-normalised offset, so the texture is centred on the ping at full size across the disc's diameter; `k = 2` for an agent's ping | — | |

// The spline and ribbon arithmetic is the client's; indices bounded by 16 knots a message and the 5
// s life.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    reason = "the client's arithmetic, operation for operation"
)]

use crate::maps::transform::{CompassBasis, GamePos, KnotPos};

/// Game units per knot unit.
pub const KNOT_UNIT: f32 = 96.0;
/// Milliseconds between received knots.
pub const KNOT_STEP_MS: u64 = 25;
/// A knot's life, seconds.
pub const KNOT_LIFE: f32 = 5.0;
/// The clamp ring, normalised canvas radius.
pub const CLAMP_RING: f32 = 0.375;
/// The ribbon's half-width, canvas units.
pub const RIBBON_HALF: f32 = 1.92;
/// The stroke colour (`0xFFFFFFFF`).
pub const STROKE_RGB: [u8; 3] = [0xff, 0xff, 0xff];
/// The stroke texture (the dot sheet) and op.
pub const STROKE_TEXTURE: u32 = 50_465;
/// Texture op 4.
pub const STROKE_OP: u32 = 4;
/// Pings at most.
pub const MAX_PINGS: usize = 8;
/// A ping's life, seconds.
pub const PING_LIFE: f32 = 3.0;
/// The ping dot (op 4) and ring.
pub const PING_DOT: u32 = 50_468;
/// The ring texture.
pub const PING_RING: u32 = 49_225;
/// The dot's fixed scale, canvas units.
pub const PING_DOT_SCALE: f32 = 19.2;
/// An agent ping's ring scale factor (2 for an agent's ping).
pub const AGENT_RING_FACTOR: f32 = 2.0;
/// The received one-knot ping's colour (opaque red).
pub const PING_RED: u32 = 0xFFFF_0000;
/// The canvas: `0.40625 / 4500`.
const CANVAS_PER_UNIT: f32 = 0.406_25 / 4500.0;

/// One knot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knot {
    /// When it shows, the session clock's milliseconds.
    pub show_at: u64,
    /// Age, seconds.
    pub age: f32,
    /// World position.
    pub pos: GamePos,
}

/// One stroke: a player and a session, and its knots.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// Player number (0 is the local stroke).
    pub player: u32,
    /// Session id.
    pub session: u32,
    /// Knots, oldest first.
    pub knots: Vec<Knot>,
}

/// One location ping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ping {
    /// Seconds since it began.
    pub age: f32,
    /// `0xAARRGGBB`.
    pub colour: u32,
    /// World position.
    pub pos: GamePos,
    /// The agent the ping follows (a call's ring); `None` for a fixed point.
    pub agent: Option<u32>,
    /// The age it goes at ([`PING_LIFE`], longer
    /// when a "Reduce agent ping spam" repeat extended it).
    pub life: f32,
}

/// The canvas model's strokes (received and the local one) and pings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StrokeCanvas {
    strokes: Vec<Stroke>,
    pings: Vec<Ping>,
    pen: Pen,
    /// GWToolbox's "Reduce agent ping spam"
    /// (`PingsLinesRenderer::reduce_ping_spam`, off): a repeat on an agent
    /// already pinged extends that ping instead of adding one.
    pub reduce_ping_spam: bool,
}

/// Milliseconds a knot is committed after the last.
pub const KNOT_GATE_MS: u64 = 25;
/// The flush period.
pub const FLUSH_MS: u64 = 250;
/// Knots one `CtoS 43` carries at most.
pub const MAX_SEND_KNOTS: usize = 16;
/// The first session ids (the FIFO's seed).
const SESSION_SEED: [u32; 8] = [7, 6, 5, 4, 3, 2, 1, 0];
/// The local stroke's player number.
const LOCAL_PLAYER: u32 = 0;

/// The local pen.
#[derive(Clone, Debug, PartialEq)]
struct Pen {
    free: std::collections::VecDeque<u32>,
    next: u32,
    drawing: bool,
    session: u32,
    last_knot_ms: u64,
    queue: Vec<KnotPos>,
    send_timer: u64,
    last_update_ms: Option<u64>,
}

impl Default for Pen {
    fn default() -> Self {
        Self {
            free: SESSION_SEED.into_iter().collect(),
            next: 8,
            drawing: false,
            session: 0,
            last_knot_ms: 0,
            queue: Vec::new(),
            send_timer: 0,
            last_update_ms: None,
        }
    }
}

/// `CtoS 43 {u32 session, u16 n, n × (s16 x, s16 y)}`: one flush.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawOrder {
    /// Session id.
    pub session: u32,
    /// The knots, game units over 96.
    pub knots: Vec<KnotPos>,
}

impl DrawOrder {
    /// The wire length: `u16` opcode, `u32` session, `u16` count, 4 a knot.
    #[must_use]
    pub fn wire_len(&self) -> usize {
        self.knots.len().saturating_mul(4).saturating_add(8)
    }
}

/// `(world / 96)`: round half away from zero, to `s16`.
#[must_use]
pub fn quantize(p: GamePos) -> KnotPos {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "clamped to i16's range first"
    )]
    let q = |v: f32| (v / KNOT_UNIT).round().clamp(-32_768.0, 32_767.0) as i16;
    KnotPos {
        x: q(p.x),
        y: q(p.y),
    }
}

impl StrokeCanvas {
    /// The local stroke, while it lives.
    fn local_mut(&mut self) -> Option<&mut Stroke> {
        let session = self.pen.session;
        self.strokes
            .iter_mut()
            .find(|s| s.player == LOCAL_PLAYER && s.session == session)
    }

    /// The mouse down at the world point `world`.
    pub fn pen_down(&mut self, world: GamePos, now_ms: u64) {
        if !self.pen.queue.is_empty() {
            return;
        }
        let session = self.pen.free.pop_front().unwrap_or_else(|| {
            let s = self.pen.next;
            self.pen.next = s.wrapping_add(1);
            s
        });
        self.pen.session = session;
        let knot = Knot {
            show_at: 0,
            age: 0.0,
            pos: world,
        };
        self.strokes.push(Stroke {
            player: LOCAL_PLAYER,
            session,
            knots: vec![knot, knot],
        });
        self.pen.drawing = true;
        self.pen.last_knot_ms = now_ms;
    }

    /// The mouse move while drawing.
    pub fn pen_move(&mut self, world: GamePos, now_ms: u64) {
        if !self.pen.drawing {
            return;
        }
        let gate = now_ms.saturating_sub(self.pen.last_knot_ms) <= KNOT_GATE_MS;
        let queued = !self.pen.queue.is_empty();
        let knot = Knot {
            show_at: 0,
            age: 0.0,
            pos: world,
        };
        let Some(stroke) = self.local_mut() else {
            return;
        };
        if gate {
            if let Some(tail) = stroke.knots.last_mut() {
                *tail = knot;
            }
            return;
        }
        let origin = (!queued && stroke.knots.len() == 2)
            .then(|| stroke.knots.first().map(|k| quantize(k.pos)))
            .flatten();
        stroke.knots.push(knot);
        self.pen.last_knot_ms = now_ms;
        self.pen.queue.extend(origin);
        self.pen.queue.push(quantize(world));
    }

    /// The mouse up: the stroke ends at `world`; a click is a local ping.
    pub fn pen_up(&mut self, world: GamePos) {
        if !self.pen.drawing {
            return;
        }
        let before = self.pen.queue.len();
        let Some(stroke) = self.local_mut() else {
            self.pen.drawing = false;
            return;
        };
        if let Some(tail) = stroke.knots.last_mut() {
            *tail = Knot {
                show_at: 0,
                age: 0.0,
                pos: world,
            };
        }
        let click = stroke.knots.len() < 3 && before == 0;
        self.pen.queue.push(quantize(world));
        if click {
            self.add_ping(world, PING_RED);
            let session = self.pen.session;
            self.strokes
                .retain(|s| !(s.player == LOCAL_PLAYER && s.session == session));
            self.pen.free.push_back(session);
        }
        self.pen.drawing = false;
    }

    /// The flush at `now_ms`: the queue as `CtoS 43`s when the 250 ms timer runs out.
    pub fn pen_flush(&mut self, now_ms: u64) -> Vec<DrawOrder> {
        let last = self.pen.last_update_ms.replace(now_ms).unwrap_or(now_ms);
        let dt = now_ms.saturating_sub(last);
        if dt < self.pen.send_timer {
            self.pen.send_timer -= dt;
            return Vec::new();
        }
        self.pen.send_timer = FLUSH_MS.saturating_sub(self.pen.send_timer);
        let session = self.pen.session;
        std::mem::take(&mut self.pen.queue)
            .chunks(MAX_SEND_KNOTS)
            .map(|knots| DrawOrder {
                session,
                knots: knots.to_vec(),
            })
            .collect()
    }
}

/// A knot's wire value: `(u16)x | y << 16`, both halves signed.
#[must_use]
pub fn knot_pos(word: u32) -> GamePos {
    let [a, b, c, d] = word.to_le_bytes();
    GamePos {
        x: f32::from(i16::from_le_bytes([a, b])) * KNOT_UNIT,
        y: f32::from(i16::from_le_bytes([c, d])) * KNOT_UNIT,
    }
}

impl StrokeCanvas {
    /// Adds received points (`StoC 145`).
    pub fn add_points(&mut self, player: u32, session: u32, knots: &[u32], now_ms: u64) {
        let found = self
            .strokes
            .iter()
            .position(|s| s.player == player && s.session == session);
        if let ([one], None) = (knots, found) {
            self.add_ping(knot_pos(*one), PING_RED);
            return;
        }
        let index = found.unwrap_or_else(|| {
            self.strokes.push(Stroke {
                player,
                session,
                knots: Vec::new(),
            });
            self.strokes.len().saturating_sub(1)
        });
        let Some(stroke) = self.strokes.get_mut(index) else {
            return;
        };
        let mut t = now_ms;
        for &k in knots {
            t = t.saturating_add(KNOT_STEP_MS);
            stroke.knots.push(Knot {
                show_at: t,
                age: 0.0,
                pos: knot_pos(k),
            });
        }
    }

    /// Adds a ping `(pos, colour)`: a ninth is dropped.
    pub fn add_ping(&mut self, pos: GamePos, colour: u32) {
        if self.pings.len() < MAX_PINGS {
            self.pings.push(Ping {
                age: 0.0,
                colour,
                pos,
                agent: None,
                life: PING_LIFE,
            });
        }
    }

    /// Adds a ping `(agentId, colour)` (from the party assist request on `StoC 52`): a ping that
    /// follows `agent` ([`Self::follow_agents`]); agent 0 adds nothing; a ninth is dropped. The
    /// client also plays a sound when the compass is visible: **not built** (its file id is not
    /// known).
    ///
    /// With [`Self::reduce_ping_spam`], a ping on
    /// an agent already pinged makes that ping last [`PING_LIFE`] from now
    /// (`P046Callback`: `duration = 3000 + elapsed`) and adds none.
    pub fn add_agent_ping(&mut self, agent: u32, colour: u32) {
        if agent == 0 {
            return;
        }
        if self.reduce_ping_spam
            && let Some(p) = self.pings.iter_mut().find(|p| p.agent == Some(agent))
        {
            p.life = p.age + PING_LIFE;
            return;
        }
        if self.pings.len() < MAX_PINGS {
            self.pings.push(Ping {
                age: 0.0,
                colour,
                pos: GamePos { x: 0.0, y: 0.0 },
                agent: Some(agent),
                life: PING_LIFE,
            });
        }
    }

    /// Moves each agent ping to its agent's position (`at`; `None` keeps
    /// the last one). Assumed: the client reads the agent each frame (the ping
    /// keeps the id).
    pub fn follow_agents(&mut self, at: impl Fn(u32) -> Option<GamePos>) {
        for p in &mut self.pings {
            if let Some(pos) = p.agent.and_then(&at) {
                p.pos = pos;
            }
        }
    }

    /// One frame: knots and pings age; knots past 5 s and pings past 3 s go;
    /// an empty stroke is freed (a local one's id back to the FIFO).
    pub fn advance(&mut self, dt: f32) {
        for s in &mut self.strokes {
            for k in &mut s.knots {
                k.age += dt;
            }
            s.knots.retain(|k| k.age <= KNOT_LIFE);
        }
        let free = &mut self.pen.free;
        self.strokes.retain(|s| {
            let live = !s.knots.is_empty();
            if !live && s.player == LOCAL_PLAYER {
                free.push_back(s.session);
            }
            live
        });
        for p in &mut self.pings {
            p.age += dt;
        }
        self.pings.retain(|p| p.age <= p.life);
    }

    /// The strokes.
    #[must_use]
    pub fn strokes(&self) -> &[Stroke] {
        &self.strokes
    }

    /// The pings.
    #[must_use]
    pub fn pings(&self) -> &[Ping] {
        &self.pings
    }

    /// The ribbons for this frame, in canvas units (`size` the canvas `w,
    /// h`; `y` up, origin the canvas's bottom-left).
    #[must_use]
    pub fn ribbons(
        &self,
        origin: GamePos,
        basis: CompassBasis,
        size: [f32; 2],
        now_ms: u64,
    ) -> RibbonMesh {
        let mut mesh = RibbonMesh::default();
        for s in &self.strokes {
            let pts: Vec<([f32; 2], u8)> = s
                .knots
                .iter()
                .map(|k| {
                    (
                        to_canvas(k.pos, origin, basis, size),
                        knot_alpha(k, s.player, now_ms),
                    )
                })
                .collect();
            if pts.len() >= 2 {
                ribbon(&mut mesh, &pts);
            }
        }
        mesh
    }

    /// The pings for this frame, canvas units.
    #[must_use]
    pub fn ping_draws(
        &self,
        origin: GamePos,
        basis: CompassBasis,
        size: [f32; 2],
    ) -> Vec<PingDraw> {
        self.pings
            .iter()
            .map(|p| {
                let [ux, uy] = rotate(p.pos, origin, basis);
                let (ring_alpha, ring_scale, dot_alpha) = p.fade();
                PingDraw {
                    at: to_canvas(p.pos, origin, basis, size),
                    ring_at: [size[0] * (ux + 0.5), size[1] * (uy + 0.5)],
                    colour: p.colour,
                    ring_alpha,
                    ring_scale,
                    dot_alpha,
                }
            })
            .collect()
    }
}

impl Ping {
    /// The fades at its age: the ring's opacity and scale, the dot's opacity (shared with the
    /// mission map).
    #[must_use]
    pub fn fade(&self) -> (f32, f32, f32) {
        let t = self.age.rem_euclid(1.0);
        let a = f32::from(self.colour.to_be_bytes()[0]) / 255.0;
        let t2 = (if self.age > 1.0 { 0.4 * t } else { t }).max(0.001);
        let k = if self.agent.is_some() {
            AGENT_RING_FACTOR
        } else {
            1.0
        };
        let dot = if self.age <= 2.0 {
            a
        } else {
            a * (1.0 - t * t)
        };
        (a * (1.0 - t * t), k * (1.0 / t2), dot)
    }
}

/// One ping's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PingDraw {
    /// Canvas position (clamped onto the 0.375 ring), canvas units, y up:
    /// the dot's.
    pub at: [f32; 2],
    /// The ring's centre: the same position unclamped (the ring texture is translated by the raw
    /// offset).
    pub ring_at: [f32; 2],
    /// `0xAARRGGBB`.
    pub colour: u32,
    /// Ring opacity `0..=1`.
    pub ring_alpha: f32,
    /// The ring texture's scale about the ping.
    pub ring_scale: f32,
    /// Dot opacity `0..=1`.
    pub dot_alpha: f32,
}

/// The ribbons: positions (canvas units, y up), UVs on the dot sheet, alpha.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RibbonMesh {
    /// Positions.
    pub positions: Vec<[f32; 2]>,
    /// UVs.
    pub uvs: Vec<[f32; 2]>,
    /// Per-vertex alpha.
    pub alpha: Vec<u8>,
    /// Triangle list.
    pub indices: Vec<u32>,
}

/// A knot's intensity → alpha (the mission map's strokes too).
#[must_use]
pub fn knot_alpha(k: &Knot, player: u32, now_ms: u64) -> u8 {
    let f = if now_ms < k.show_at && player != 0 {
        #[allow(clippy::cast_precision_loss, reason = "ms below 2^24")]
        let d = (k.show_at - now_ms) as f32;
        d / 25.0
    } else {
        (k.age / KNOT_LIFE) * (k.age / KNOT_LIFE)
    };
    let i = (1.0 - f).max(0.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "floor of 0..=255"
    )]
    let a = (i * 255.0).floor() as u8;
    a
}

/// World → canvas units, clamped onto the 0.375 ring.
fn to_canvas(p: GamePos, origin: GamePos, basis: CompassBasis, [w, h]: [f32; 2]) -> [f32; 2] {
    let fx = (p.x - origin.x) * CANVAS_PER_UNIT;
    let fy = (p.y - origin.y) * CANVAS_PER_UNIT;
    let [mut ux, mut uy] = rotate(p, origin, basis);
    if fx * fx + fy * fy > CLAMP_RING * CLAMP_RING {
        let k = eden_compat::table_inv_sqrt(ux * ux + uy * uy);
        ux = ux * k * CLAMP_RING;
        uy = uy * k * CLAMP_RING;
    }
    [w * (ux + 0.5), h * (uy + 0.5)]
}

/// The rotation, unclamped: the centred canvas offset `[ux, uy]` of `p`.
fn rotate(p: GamePos, origin: GamePos, basis: CompassBasis) -> [f32; 2] {
    let fx = (p.x - origin.x) * CANVAS_PER_UNIT;
    let fy = (p.y - origin.y) * CANVAS_PER_UNIT;
    let (c, s) = (basis.x, basis.y);
    [s * fx - fy * c, c * fx + fy * s]
}

/// The uniform Catmull-Rom (tension ½) coefficients `[a1, a2, a3]`.
fn coefficients(p0: f32, p1: f32, p2: f32, p3: f32) -> [f32; 3] {
    [
        (p2 - p0) * 0.5,
        (p0 + p2 + p2) - f32::midpoint(p1 * 5.0, p3),
        (((p1 * 3.0 + p3) - p0) - p2 * 3.0) * 0.5,
    ]
}

/// One stroke's ribbon into `mesh`.
fn ribbon(mesh: &mut RibbonMesh, pts: &[([f32; 2], u8)]) {
    let n = pts.len();
    let at = |i: usize| pts.get(i).map_or([0.0, 0.0], |p| p.0);
    let mut prev = [0.0f32, 0.0];
    let mut emit = |mesh: &mut RibbonMesh, p: [f32; 2], d: [f32; 2], v: f32, a: u8, first: bool| {
        let len2 = d[0] * d[0] + d[1] * d[1];
        let k = if len2 > 0.0 {
            eden_compat::table_inv_sqrt(len2)
        } else {
            0.0
        };
        let mut dir = [d[0] * k, d[1] * k];
        if dir[1] * prev[1] + prev[0] * dir[0] < 0.0 {
            dir = [-dir[0], -dir[1]];
        }
        prev = dir;
        let off = [-dir[1] * RIBBON_HALF, dir[0] * RIBBON_HALF];
        let base = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
        mesh.positions.push([p[0] - off[0], p[1] - off[1]]);
        mesh.uvs.push([0.0, v]);
        mesh.positions.push([p[0] + off[0], p[1] + off[1]]);
        mesh.uvs.push([0.5, v]);
        mesh.alpha.extend([a, a]);
        if !first {
            let b = base.saturating_sub(2);
            mesh.indices.extend([b, b + 2, b + 1, b + 1, b + 2, b + 3]);
        }
    };
    let mut first = true;
    for i in 0..n {
        let p0 = at(i.saturating_sub(1));
        let p1 = at(i);
        let p2 = at(if i + 1 < n { i + 1 } else { i });
        let p3 = at(if i + 2 < n { i + 2 } else { (i + 1).min(n - 1) });
        let cx = coefficients(p0[0], p1[0], p2[0], p3[0]);
        let cy = coefficients(p0[1], p1[1], p2[1], p3[1]);
        let deriv = |c: [f32; 3], t: f32| c[0] + t * (2.0 * c[1] + 3.0 * c[2] * t);
        let point = |p: f32, c: [f32; 3], t: f32| p + t * (c[0] + t * (c[1] + c[2] * t));
        let v = if i == 0 {
            0.0
        } else if i + 1 < n {
            0.25
        } else {
            0.5
        };
        let a = pts.get(i).map_or(0, |p| p.1);
        emit(mesh, p1, [deriv(cx, 0.0), deriv(cy, 0.0)], v, a, first);
        first = false;
        if i + 1 < n {
            for step in 1..4u8 {
                let t = f32::from(step) * 0.25;
                emit(
                    mesh,
                    [point(p1[0], cx, t), point(p1[1], cy, t)],
                    [deriv(cx, t), deriv(cy, t)],
                    0.25,
                    a,
                    false,
                );
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exact in f32")]
mod tests {
    use super::*;

    const ORIGIN: GamePos = GamePos { x: 0.0, y: 0.0 };
    const NORTH: CompassBasis = CompassBasis { x: 0.0, y: 1.0 };

    #[test]
    fn a_one_knot_new_session_is_a_red_ping() {
        let mut c = StrokeCanvas::default();
        c.add_points(3, 7, &[0x0002_FFFF], 1000);
        assert_eq!(c.strokes(), []);
        assert_eq!(c.pings().len(), 1);
        assert_eq!(c.pings()[0].colour, PING_RED);
        assert_eq!(c.pings()[0].pos, GamePos { x: -96.0, y: 192.0 });
    }

    /// Knots are re-timed 25 ms apart and fade in; they age out at 5 s.
    #[test]
    fn received_knots_play_back_and_fade() {
        let mut c = StrokeCanvas::default();
        c.add_points(3, 7, &[0, 0x0001_0001, 0x0002_0002], 1000);
        let s = &c.strokes()[0];
        assert_eq!(
            s.knots.iter().map(|k| k.show_at).collect::<Vec<_>>(),
            [1025, 1050, 1075]
        );
        // At 1000 ms the first knot is 25 ms early: fully transparent.
        assert_eq!(knot_alpha(&s.knots[0], 3, 1000), 0);
        assert_eq!(knot_alpha(&s.knots[0], 3, 1025), 255);
        let mesh = c.ribbons(ORIGIN, NORTH, [100.0, 100.0], 2000);
        // 3 knots: 2 segments × 4 samples + the last = 9 samples, 2 verts each.
        assert_eq!(mesh.positions.len(), 18);
        assert_eq!(mesh.indices.len(), 8 * 6);
        c.advance(5.1);
        assert_eq!(c.strokes(), []);
    }

    #[test]
    fn a_far_knot_is_clamped_onto_the_ring_and_pings_cap_at_eight() {
        let p = to_canvas(
            GamePos {
                x: 99_999.0,
                y: 0.0,
            },
            ORIGIN,
            NORTH,
            [100.0, 100.0],
        );
        assert!((p[0] - 87.5).abs() < 0.01 && (p[1] - 50.0).abs() < 0.01);
        let mut c = StrokeCanvas::default();
        for _ in 0..9 {
            c.add_ping(ORIGIN, PING_RED);
        }
        assert_eq!(c.pings().len(), MAX_PINGS);
    }

    /// Catches a repeat ping on the same agent adding a second ring with
    /// "Reduce agent ping spam" on, or not lasting 3 s from the repeat; or the
    /// switch off changing anything.
    #[test]
    fn reduce_ping_spam_extends_the_agents_ping() {
        let mut c = StrokeCanvas::default();
        c.add_agent_ping(5, 1);
        c.advance(2.0);
        c.add_agent_ping(5, 1);
        assert_eq!(c.pings().len(), 2, "off: a second ring");
        let mut c = StrokeCanvas {
            reduce_ping_spam: true,
            ..StrokeCanvas::default()
        };
        c.add_agent_ping(5, 1);
        c.advance(2.0);
        c.add_agent_ping(5, 1);
        assert_eq!(c.pings().len(), 1, "on: the same ring");
        c.advance(2.5);
        assert_eq!(c.pings().len(), 1, "still there 4.5 s after it began");
        c.advance(0.6);
        assert!(c.pings().is_empty(), "3 s after the repeat");
    }
}
