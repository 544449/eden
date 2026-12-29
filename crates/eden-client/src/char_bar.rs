//! The health bar and selection arrow over a living agent
//! (the character bar): which agents show
//! them and when, the bar's fill and the arrow's bob, and both models'
//! vertices in world space. **Renderer-neutral**: `eden-render` draws each
//! [`MarkerMesh`] (two layers of one texture), and the arrow joins its
//! agent's pickable parts — the bar never does.
//!
//! | here | the client | status |
//! |---|---|---|
//! | [`BarState::update`] | the fill | The min of the two health values (a NaN keeps the first). Not highlighted: skips at full health or NaN. Then clamps to `[0, 1]` (NaN kept); a change of `0.005` or more is stored and rebuilds; a smaller one only when the fill reaches exactly 0. A NaN fill is never stored |
//! | [`BarState::vertices`] | the vertices | `f32` per step. `c = f < 2/63 ? f·0.5 : 1/63`; a NaN `f` takes `f·0.5`. Quads `(t, u, w)`: A `(0, 0, c)`, B `(c, c, f − (c + c))`, C `(tB + wB, 1 − c, c)`, D `(tC + c, tD, 1 − tD)`; rows 2, 2, 2, 3. Per quad: `y0 = t·27 − 13.5`, `y1 = w·27 + y0`, `u0 = (u·252 + 2)/256`, `u1 = (t·252 + 2)/256`, each `+ (w·252)/256` on the far side; `v = (row·32 + 2)/128`, `vf = (highlighted·32 + 2)/128`, `+ 0.21875` at `z = −1.5` |
//! | [`gate`] | whether it draws | Not dead or the own character; not in an outpost; distance in `[100, 3000]`, **NaN passes**; not highlighted: health under 1, **NaN health shows**; the UI is visible. The top's `z` is the position's less the height |
//! | [`camera_distance`] | the camera's distance from a point | `(dx² + dy²) + dz²` in `f32`, **table** square root |
//! | [`camera_direction_2d`] | the camera's look along the ground | `(target − eye).xy` in `f32`, **table** inverse square root of `dx² + dy²`, each times it |
//! | [`advance_phase`] | the bob phase | `fmod(dt·8 + phase, 2π)` in `f32` |
//! | [`bar_mesh`], [`arrow_mesh`] | the models | basis `(−d.x, d.y, 0 \| p.x)`, `(−d.y, −d.x, 0 \| p.y)`, `(0, 0, −1 \| z')`; bar `z' = p.z − 16`, scale `2.25` iff highlighted; arrow `z' = (p.z − 29) + sin(phase)·2.5`, scale `1.5`; rebuilt when the highlight changes |
//!
//! **The world transform is the GPU's in the client**: here each vertex is placed on the
//! CPU, `p + k·(ly·(d.y, −d.x), −lz)`, in `f32` (OURS precision; Assumed: the scale is
//! on the local axes, the only reading that keeps the model on the agent).
//!
//! Eden orders the models far to near, the bar then its arrow (OURS).

use std::collections::BTreeMap;

use eden_compat::table_math::{table_inv_sqrt, table_sqrt};

use crate::agent_text::filter::MissionMap;
use crate::agent_text::name_flag;
use crate::options::{EdenPref, OptionsPrefs, PrefId};

/// The bar's texture, 256 × 128.
pub const BAR_TEXTURE: u32 = 95_099;
/// The arrow's texture, 64 × 32.
pub const ARROW_TEXTURE: u32 = 104_587;

/// Name flags that show the bar at any health and widen it: hovered,
/// evaluated target, manual target (`400`).
pub const HIGHLIGHT_FLAGS: u32 =
    name_flag::HIGHLIGHTED | name_flag::EVALUATED_TARGET | name_flag::MANUAL_TARGET;

/// Type bit: dead.
pub const TYPE_DEAD: u32 = 0x8;
/// Type bit: the player's own character (Assumed).
pub const TYPE_OWN_CHARACTER: u32 = 0x4;

/// The gate's camera distance, `[100, 3000]`.
pub const MIN_CAMERA_DISTANCE: f32 = 100.0;
/// See [`MIN_CAMERA_DISTANCE`].
pub const MAX_CAMERA_DISTANCE: f32 = 3000.0;

/// The fraction is rebuilt from this change on (`0.005f`).
pub const FRACTION_STEP: f32 = 0.005;

/// The bar sits this far above the cylinder's top.
pub const BAR_LIFT: f32 = 16.0;
/// A highlighted bar's scale.
pub const BAR_SCALE_HIGHLIGHTED: f32 = 2.25;
/// The arrow sits this far above the cylinder's top...
pub const ARROW_LIFT: f32 = 29.0;
/// ...bobbing this much...
pub const ARROW_BOB: f32 = 2.5;
/// ...at this scale.
pub const ARROW_SCALE: f32 = 1.5;
/// The bob's phase rate, radians per second.
pub const PHASE_RATE: f32 = 8.0;
/// The phase wraps at `2π`.
pub const PHASE_WRAP: f32 = std::f32::consts::TAU;

/// The vertex build's end cap: `1/63` of the width ...
pub const CAP: f32 = 1.0 / 63.0;
/// ...unless the fill is under `2/63`: then half the fill.
pub const CAP_SPLIT: f32 = 2.0 / 63.0;
/// The bar's local width: `y = t·27 − 13.5`.
pub const BAR_WIDTH: f32 = 27.0;
/// See [`BAR_WIDTH`].
pub const BAR_HALF_WIDTH: f32 = 13.5;
/// The bar's local half height: `z = ±1.5`.
pub const BAR_HALF_HEIGHT: f32 = 1.5;
/// `u = (t·252 + 2)/256`: the texels across...
pub const BAR_TEXELS: f32 = 252.0;
/// ...after this left inset...
pub const BAR_TEXEL_INSET: f32 = 2.0;
/// ...of this many.
pub const BAR_TEXTURE_WIDTH: f32 = 256.0;
/// `v = (row·32 + 2)/128`: a texture row band's stride...
pub const ROW_STRIDE: f32 = 32.0;
/// ...its top inset...
pub const ROW_INSET: f32 = 2.0;
/// ...the texture's height...
pub const BAR_TEXTURE_HEIGHT: f32 = 128.0;
/// ...and a band's height in `v` (28 rows).
pub const ROW_SPAN: f32 = 0.218_75;
/// The fill rows (quads A–C, layer 0).
pub const ROW_FILL: u8 = 2;
/// The transparent rows (quad D, layer 0).
pub const ROW_EMPTY: u8 = 3;

/// The bar's indices: `0,2,1, 1,2,3` per quad.
pub const BAR_INDICES: [u16; 24] = [
    0, 2, 1, 1, 2, 3, 4, 6, 5, 5, 6, 7, 8, 10, 9, 9, 10, 11, 12, 14, 13, 13, 14, 15,
];

/// The size rows' default, least and most, percent (OURS).
pub const SIZE_PERCENT_ROW: [u32; 3] = [100, 50, 300];

/// How large the player has the bars, times the client's (OURS): on top of a
/// highlighted bar's scale. The lower edge stays, so a higher bar keeps off
/// the head. The caps and the frame's sides stretch with the width, as the
/// highlighted bar's do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSize {
    /// Across.
    pub width: f32,
    /// Up.
    pub height: f32,
}

impl Default for BarSize {
    fn default() -> Self {
        Self {
            width: 1.0,
            height: 1.0,
        }
    }
}

impl BarSize {
    /// The player's.
    #[must_use]
    pub fn of(prefs: &OptionsPrefs) -> Self {
        let share = |pref| {
            let percent = u16::try_from(prefs.get(PrefId::Eden(pref))).unwrap_or(100);
            f32::from(percent) / 100.0
        };
        Self {
            width: share(EdenPref::HealthBarWidth),
            height: share(EdenPref::HealthBarHeight),
        }
    }

    /// How much higher than the client's a bar of `scale` ends.
    fn added(self, scale: f32) -> f32 {
        2.0 * BAR_HALF_HEIGHT * scale * (self.height - 1.0)
    }
}

/// One arrow vertex: local `(y, z)` (`x` is 0), layer 0's `uv` (the right
/// half: the solid grey triangle) and layer 1's (the left half: the
/// gold-rimmed glass).
const fn arrow_vertex(y: f32, z: f32, uv0: [f32; 2], uv1: [f32; 2]) -> ArrowVertex {
    ([y, z], uv0, uv1)
}
/// `(local (y, z), layer 0 uv, layer 1 uv)`.
type ArrowVertex = ([f32; 2], [f32; 2], [f32; 2]);

/// The arrow geoset: an 8 x 8 square, the two layers side by side in the
/// texture.
const ARROW_VERTICES: [ArrowVertex; 4] = [
    arrow_vertex(-4.0, 4.0, [0.5, 0.0], [0.0, 0.0]),
    arrow_vertex(4.0, 4.0, [1.0, 0.0], [0.5, 0.0]),
    arrow_vertex(-4.0, -4.0, [0.5, 1.0], [0.0, 1.0]),
    arrow_vertex(4.0, -4.0, [1.0, 1.0], [0.5, 1.0]),
];
/// The arrow's two triangles over `ARROW_VERTICES`.
pub const ARROW_INDICES: [u16; 6] = [0, 1, 2, 2, 1, 3];

/// One vertex of a marker model, world space (the game's `−Z` up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkerVertex {
    /// World position.
    pub position: [f32; 3],
    /// Layer 0's texture coordinate (the fill, the arrow's solid half).
    pub uv0: [f32; 2],
    /// Layer 1's (the frame, the arrow's rim).
    pub uv1: [f32; 2],
}

/// One model to draw: its texture's file id, its submodel colour
/// (ARGB: layer 0's colour factor), and a triangle list.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkerMesh {
    /// The agent.
    pub agent: u32,
    /// [`BAR_TEXTURE`] or [`ARROW_TEXTURE`].
    pub texture_file_id: u32,
    /// The submodel colour, `0xAARRGGBB`.
    pub argb: u32,
    /// The vertices.
    pub vertices: Vec<MarkerVertex>,
    /// Triangles into [`Self::vertices`].
    pub indices: Vec<u16>,
}

/// The character bar's state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarState {
    /// The fill, `[0, 1]`.
    pub fraction: f32,
    /// Hovered or targeted at the last render.
    pub highlighted: bool,
}

impl Default for BarState {
    /// The constructor's: full, not highlighted.
    fn default() -> Self {
        Self {
            fraction: 1.0,
            highlighted: false,
        }
    }
}

/// The lower of the two health values: the first unless the second is lower (a
/// NaN keeps the first).
#[must_use]
pub fn min_health(health: [f32; 2]) -> f32 {
    let [first, second] = health;
    if second < first { second } else { first }
}

impl BarState {
    /// The model's scale.
    const fn scale(self) -> f32 {
        if self.highlighted {
            BAR_SCALE_HIGHLIGHTED
        } else {
            1.0
        }
    }

    /// The fill (module table): `true` when the bar was rebuilt. `flags` are the
    /// agent's name flags, `health` the two health values.
    pub fn update(&mut self, flags: u32, health: [f32; 2]) -> bool {
        let m = min_health(health);
        // `1 <= m`, or NaN, skips.
        if flags & HIGHLIGHT_FLAGS == 0 && (m >= 1.0 || m.is_nan()) {
            return false;
        }
        let f = if m < 0.0 { 0.0 } else { m };
        let f = if f > 1.0 { 1.0 } else { f };
        let d = (f - self.fraction).abs();
        #[allow(clippy::float_cmp, reason = "the client's exact equality")]
        let store = if d >= FRACTION_STEP {
            true
        } else {
            // Only an exact 0 goes on, stored unless equal.
            f == 0.0 && f != self.fraction
        };
        if store {
            self.fraction = f;
        }
        store
    }

    /// The vertex build: the 16 local vertices (x = 0, `(y, z)` across and up),
    /// four quads A–D in order, each `(y0, +1.5)`, `(y0, −1.5)`, `(y1, +1.5)`,
    /// `(y1, −1.5)`.
    #[must_use]
    pub fn vertices(&self) -> [MarkerVertex; 16] {
        let f = self.fraction;
        let c = if f < CAP_SPLIT || f.is_nan() {
            f * 0.5
        } else {
            CAP
        };
        let t_b = c + 0.0;
        let w_b = f - (c + c);
        let t_c = w_b + t_b;
        let u_c = 1.0 - c;
        let t_d = t_c + c;
        let w_d = 1.0 - t_d;
        let quads = [
            (0.0, 0.0, c, ROW_FILL),
            (t_b, t_b, w_b, ROW_FILL),
            (t_c, u_c, c, ROW_FILL),
            (t_d, t_d, w_d, ROW_EMPTY),
        ];
        let mut out = [MarkerVertex {
            position: [0.0; 3],
            uv0: [0.0; 2],
            uv1: [0.0; 2],
        }; 16];
        for (quad, (t, u, w, row)) in out.as_chunks_mut::<4>().0.iter_mut().zip(quads) {
            quad.copy_from_slice(&bar_quad(t, u, w, row, self.highlighted));
        }
        out
    }
}

/// `v` of a row band's top: `(row·32 + 2)/128` (exact in `f32`).
fn row_v(row: u8) -> f32 {
    (f32::from(row) * ROW_STRIDE + ROW_INSET) * (1.0 / BAR_TEXTURE_HEIGHT)
}

/// One quad: `t` along the bar, layer 0 from `u`, `w` wide.
fn bar_quad(t: f32, u: f32, w: f32, row: u8, highlighted: bool) -> [MarkerVertex; 4] {
    let y0 = t * BAR_WIDTH - BAR_HALF_WIDTH;
    let u0 = (u * BAR_TEXELS + BAR_TEXEL_INSET) * (1.0 / BAR_TEXTURE_WIDTH);
    let u1 = (t * BAR_TEXELS + BAR_TEXEL_INSET) * (1.0 / BAR_TEXTURE_WIDTH);
    let v0 = row_v(row);
    let vf = row_v(u8::from(highlighted));
    let y1 = w * BAR_WIDTH + y0;
    let du = (w * BAR_TEXELS) * (1.0 / BAR_TEXTURE_WIDTH);
    let (u0b, u1b) = (u0 + du, du + u1);
    let vertex = |y: f32, z: f32, uv0: [f32; 2], uv1: [f32; 2]| MarkerVertex {
        position: [0.0, y, z],
        uv0,
        uv1,
    };
    [
        vertex(y0, BAR_HALF_HEIGHT, [u0, v0], [u1, vf]),
        vertex(
            y0,
            -BAR_HALF_HEIGHT,
            [u0, v0 + ROW_SPAN],
            [u1, vf + ROW_SPAN],
        ),
        vertex(y1, BAR_HALF_HEIGHT, [u0b, v0], [u1b, vf]),
        vertex(
            y1,
            -BAR_HALF_HEIGHT,
            [u0b, v0 + ROW_SPAN],
            [u1b, vf + ROW_SPAN],
        ),
    ]
}

/// The camera's distance from a point `(p)` from `eye`.
#[must_use]
pub fn camera_distance(eye: [f32; 3], p: [f32; 3]) -> f32 {
    let dy = p[1] - eye[1];
    let dx = p[0] - eye[0];
    let dz = p[2] - eye[2];
    table_sqrt((dx * dx + dy * dy) + dz * dz)
}

/// The camera's 2-D direction: the camera's look along the ground, as
/// the camera's position set `(eye, target)` stores it.
#[must_use]
pub fn camera_direction_2d(eye: [f32; 3], target: [f32; 3]) -> [f32; 2] {
    let dx = target[0] - eye[0];
    let dy = target[1] - eye[1];
    let inv = table_inv_sqrt(dx * dx + dy * dy);
    [dx * inv, dy * inv]
}

/// The character view's render start: the arrow's bob phase after `dt` seconds.
#[must_use]
pub fn advance_phase(phase: f32, dt: f32) -> f32 {
    (dt * PHASE_RATE + phase) % PHASE_WRAP
}

/// What the character view's render's gate reads of one agent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateInput {
    /// The dead and own-character type bits ([`TYPE_DEAD`],
    /// [`TYPE_OWN_CHARACTER`]).
    pub type_bits: u32,
    /// The map type, the instance type.
    pub map: MissionMap,
    /// The camera's distance from a point to the agent.
    pub distance: f32,
    /// The name flags.
    pub flags: u32,
    /// The two health values.
    pub health: [f32; 2],
    /// The UI is visible.
    pub ui_visible: bool,
    /// The gamepad is active.
    pub gamepad: bool,
}

/// What shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The arrow too (the evaluated target, no gamepad).
    pub arrow: bool,
}

/// The character view's render's gate (module table): `None` draws nothing.
#[must_use]
#[allow(
    clippy::manual_range_contains,
    reason = "a NaN distance passes both compares, as in the client; `contains` would refuse it"
)]
pub fn gate(input: &GateInput) -> Option<Shown> {
    if input.type_bits & (TYPE_DEAD | TYPE_OWN_CHARACTER) != 0 || input.map == MissionMap::Outpost {
        return None;
    }
    // NaN passes both compares.
    let d = input.distance;
    if d < MIN_CAMERA_DISTANCE || d > MAX_CAMERA_DISTANCE {
        return None;
    }
    // Skips when `1 < m` or `1 == m`; a NaN health shows.
    let m = min_health(input.health);
    if input.flags & HIGHLIGHT_FLAGS == 0 && m >= 1.0 {
        return None;
    }
    input.ui_visible.then_some(Shown {
        arrow: input.flags & name_flag::EVALUATED_TARGET != 0 && !input.gamepad,
    })
}

/// The character bar's render's basis and scale on a local `(0, y, z)`: `p` with its
/// lifted `z'`, `d` the camera's 2-D direction, `k` the scale.
fn place(p: [f32; 3], d: [f32; 2], k: f32, local: [f32; 2]) -> [f32; 3] {
    let [ly, lz] = [k * local[0], k * local[1]];
    [p[0] + d[1] * ly, p[1] - d[0] * ly, p[2] - lz]
}

/// The bar over an agent whose cylinder top is `top`, seen along `d`, `size`
/// large.
#[must_use]
pub fn bar_mesh(
    agent: u32,
    state: &BarState,
    size: BarSize,
    top: [f32; 3],
    d: [f32; 2],
    argb: u32,
) -> MarkerMesh {
    let p = [top[0], top[1], top[2] - BAR_LIFT];
    let scale = state.scale();
    let vertices = state
        .vertices()
        .iter()
        .map(|v| {
            let [_, y, z] = v.position;
            let mut position = place(p, d, scale, [y * size.width, z]);
            if z > 0.0 {
                position[2] -= size.added(scale);
            }
            MarkerVertex { position, ..*v }
        })
        .collect();
    MarkerMesh {
        agent,
        texture_file_id: BAR_TEXTURE,
        argb,
        vertices,
        indices: BAR_INDICES.to_vec(),
    }
}

/// The arrow's centre height: `f32(f32(p.z − 29) + f32(sin(phase)·2.5))`.
#[must_use]
pub fn arrow_z(top_z: f32, phase: f32) -> f32 {
    #[allow(clippy::cast_possible_truncation, reason = "the sine is stored as f32")]
    let s = f64::from(phase).sin() as f32;
    (top_z - ARROW_LIFT) + s * ARROW_BOB
}

/// The arrow over `top` at `phase`, seen along `d`.
#[must_use]
pub fn arrow_mesh(agent: u32, top: [f32; 3], d: [f32; 2], phase: f32, argb: u32) -> MarkerMesh {
    let p = [top[0], top[1], arrow_z(top[2], phase)];
    let vertices = ARROW_VERTICES
        .iter()
        .map(|&(local, uv0, uv1)| MarkerVertex {
            position: place(p, d, ARROW_SCALE, local),
            uv0,
            uv1,
        })
        .collect();
    MarkerMesh {
        agent,
        texture_file_id: ARROW_TEXTURE,
        argb,
        vertices,
        indices: ARROW_INDICES.to_vec(),
    }
}

/// One living agent as the bar sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharAgent {
    /// The agent.
    pub id: u32,
    /// The drawn position (feet, one unit up).
    pub position: [f32; 3],
    /// Scale × the pick cylinder's height.
    pub height: f32,
    /// The name flags.
    pub flags: u32,
    /// The dead and own-character type bits.
    pub type_bits: u32,
    /// The two health values.
    pub health: [f32; 2],
    /// The models' colour (the consider colour), ARGB.
    pub argb: u32,
}

/// The viewer's side of one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharBarView {
    /// The camera's position set's eye and target.
    pub eye: [f32; 3],
    /// See [`Self::eye`].
    pub target: [f32; 3],
    /// The map type.
    pub map: MissionMap,
    /// The UI is visible.
    pub ui_visible: bool,
}

/// One frame's markers: far to near, each bar then its arrow; and each
/// drawn arrow's world quad for the pick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharBarFrame {
    /// What to draw.
    pub meshes: Vec<MarkerMesh>,
    /// `(agent, the arrow's four corners)`, [`ARROW_INDICES`] over them.
    pub arrows: Vec<(u32, [[f32; 3]; 4])>,
}

/// Every agent's character bar and the shared bob phase.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharBars {
    /// The character view's render start's phase (global in the client).
    phase: f32,
    /// Each living's bar.
    bars: BTreeMap<u32, BarState>,
    /// How large they are drawn.
    size: BarSize,
}

impl CharBars {
    /// The bob phase.
    #[must_use]
    pub const fn phase(&self) -> f32 {
        self.phase
    }

    /// Draws the bars `size` large from the next frame on.
    pub const fn set_size(&mut self, size: BarSize) {
        self.size = size;
    }

    /// An agent's bar, if it has had one.
    #[must_use]
    pub fn bar(&self, agent: u32) -> Option<&BarState> {
        self.bars.get(&agent)
    }

    /// One frame of `dt` seconds: the phase, each living's fraction (dead ones
    /// skipped), then the gate and the models. Agents not in `agents` lose
    /// their bars.
    pub fn frame(&mut self, view: &CharBarView, agents: &[CharAgent], dt: f32) -> CharBarFrame {
        self.phase = advance_phase(self.phase, dt);
        self.bars
            .retain(|id, _| agents.iter().any(|agent| agent.id == *id));
        let d = camera_direction_2d(view.eye, view.target);
        let mut shown = Vec::new();
        for agent in agents {
            let bar = self.bars.entry(agent.id).or_default();
            if agent.type_bits & TYPE_DEAD == 0 {
                bar.update(agent.flags, agent.health);
            }
            let distance = camera_distance(view.eye, agent.position);
            let input = GateInput {
                type_bits: agent.type_bits,
                map: view.map,
                distance,
                flags: agent.flags,
                health: agent.health,
                ui_visible: view.ui_visible,
                gamepad: false,
            };
            let Some(show) = gate(&input) else {
                continue;
            };
            // The highlight follows the flags.
            bar.highlighted = agent.flags & HIGHLIGHT_FLAGS != 0;
            shown.push((distance, agent, *bar, show));
        }
        // Far to near; a NaN distance first.
        shown.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out = CharBarFrame::default();
        for (_, agent, bar, show) in shown {
            let top = [
                agent.position[0],
                agent.position[1],
                agent.position[2] - agent.height,
            ];
            out.meshes
                .push(bar_mesh(agent.id, &bar, self.size, top, d, agent.argb));
            if show.arrow {
                // As far over the bar's upper edge as the client's.
                let over = [top[0], top[1], top[2] - self.size.added(bar.scale())];
                let arrow = arrow_mesh(agent.id, over, d, self.phase, agent.argb);
                let corners: [[f32; 3]; 4] =
                    std::array::from_fn(|i| arrow.vertices.get(i).map_or([0.0; 3], |v| v.position));
                out.arrows.push((agent.id, corners));
                out.meshes.push(arrow);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
