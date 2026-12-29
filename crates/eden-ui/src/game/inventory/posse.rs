//! The posse roster: the row of dolls in the Inventory dialog that picks whose
//! equipment the pane shows.
//!
//! - [`PosseView::agents`]: the player's agent, then each hero of the party the
//!   player owns, one doll each.
//! - [`CELLS`]: empty dolls (background `0xff000000`) until eight.
//! - [`cell_width`], [`size`]: each doll `min(45, width / count)` wide, 1.5
//!   times as tall, placed left to right.
//! - [`PosseView::selected`]: the dialog hands the agent to the equipment pane;
//!   the player is selected when the selection is gone.
//! - The cell: background `0xff100060` (a filler `0xff000000`), a box
//!   ([`DOLL_BOX_ART`]) over the doll, a head camera with no zoom input
//!   (Eden's `ui_viewport_scene::portrait_camera`); the selected doll's
//!   highlight [`HIGHLIGHT_ART`] as a template 4 units outside the doll.
//!
//! Eden's divergences: with no heroes the roster is hidden and takes no height
//! ([`COLLAPSE_WITHOUT_HEROES`], [`shown`]). This is Eden's choice: the game
//! keeps the player's doll and fills to eight. The portraits: a roster given a
//! viewport base ([`PosseRoster::set_dolls`], the Skills window's and the
//! Inventory's) draws scene `base + cell` over each doll's background. The
//! hovered doll draws [`HOVER_ART`].
//!
//! **The background** ([`DollBackground`]). A cylinder of radius 184.36874,
//! height ±131.26, 32 segments, behind the doll, seen from `(0, 220.22, 0)`
//! looking at the origin, up `−Z`, with a 52° perspective. Its textures are
//! [`GRADIENT_ART`] and [`NOISE_ART`] twice; the colour eases toward its target
//! with a critically damped step of time constant [`COLOUR_SMOOTH_TIME`] (an
//! immediate set jumps), and the two noise stages scroll (`time += dt / 10`,
//! mod 4096; one `translate(time · 0.4, 0)`, scale 6.141414; the other
//! `translate(time · −0.6, 0)`, scale 3.878788). A doll starts at `0xff100060`
//! and a filler at `0xff000000`, both at once; selecting eases the old
//! selection back to `0xff100060` and the new one to [`SELECTED`]
//! (`0xfff0d050`). The gradient is loaded untinted. What the camera sees is
//! [`wall_uv`]: the cylinder's far wall through a diagonal 52° frustum over the
//! device's aspect, so a cell shows only the middle of the gradient (which
//! faces are seen is assumed there). **Assumed**: each noise stage adds
//! `noise · 2 · colour` weighted by the noise's alpha.

use std::cell::Cell;

use super::super::skills_window::parts::DOLL_BOX_ART;
use super::super::skin;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, Unit, ViewportId,
};

/// Dolls and fillers together.
pub const CELLS: usize = 8;
/// A doll's widest (desktop).
pub const DOLL_WIDTH: Unit = 45.0;
/// A doll's height over its width (`w · 1.5`).
pub const DOLL_ASPECT: Unit = 1.5;
/// A doll's background.
pub const BACKGROUND: [u8; 4] = [0x10, 0x00, 0x60, 0xff];
/// A filler's background.
pub const FILLER: [u8; 4] = [0x00, 0x00, 0x00, 0xff];
/// The selected doll's background.
pub const SELECTED: [u8; 4] = [0xf0, 0xd0, 0x50, 0xff];
/// The background's first texture (path units `0xe12c 0x0101`): a grey band
/// on black, top to bottom.
pub const GRADIENT_ART: u32 = 122_669;
/// Its noise texture (`0xe12d 0x0101`): grey noise with alpha.
pub const NOISE_ART: u32 = 122_670;
/// The background's colour time constant.
pub const COLOUR_SMOOTH_TIME: f32 = 0.25;
/// The noise stages' texture scale and scroll rate (per unit of the
/// background's clock).
const NOISE_STAGES: [(f32, f32); 2] = [(6.141_414, 0.4), (3.878_788, -0.6)];
/// The background's clock runs at a tenth of real time, wrapped at 4096.
const CLOCK_RATE: f32 = 0.1;
const CLOCK_WRAP: f32 = 4096.0;
/// How often a settled background still steps its noise (seconds).
pub(crate) const SCROLL_TICK: f32 = 0.1;
/// The doll's background cylinder (32 segments): its radius and half height.
pub const CYLINDER_RADIUS: f32 = 184.368_74;
/// See [`CYLINDER_RADIUS`].
pub const CYLINDER_HALF_HEIGHT: f32 = 131.26;
/// The background camera's eye, `(0, 220.22, 0)` looking at the origin, up
/// `−Z`: outside the cylinder.
pub const BACKGROUND_EYE_Y: f32 = 220.22;
/// The perspective's field of view: the frustum's DIAGONAL over the
/// device's aspect.
pub const BACKGROUND_FOV: f32 = 0.907_571_26;
/// The device's aspect is clamped to this.
const MAX_ASPECT: f32 = 1.777_778;
/// The cell is drawn as this many columns and rows of quads, each with its
/// own texture coordinates (the wall is not a plane).
const GRID: [usize; 2] = [8, 12];

/// The texture coordinate (`u` in turns, `v`) of the background where the
/// doll camera's ray through the cell point `x`, `y` (0..1, right and down)
/// leaves the closed cylinder, on a device `aspect` wide.
///
/// The perspective: `tan(fov_v / 2) = tan(fov / 2) / √(a² + 1)` with `a` the
/// device aspect clamped to 1.777778 (1 without metrics), `tan(fov_h / 2) =
/// a · tan(fov_v / 2)`; the frustum fills the doll's viewport. The look-at is
/// left-handed: screen right is world `−X`, screen up `−Z`. The cylinder maps
/// the wall's angle `θ` (`x = r cos θ`, `y = r sin θ`) to `u = θ / 2π`, its
/// `z = −131.26` rim to `v = 0.5 + f` and `z = +131.26` to `0.5 − f` with
/// `f = atan2(131.26, r) / π`; the caps fan from a centre at `(0.5, 1)`
/// (`z < 0`) and `(0.5, 0)` (`z > 0`). **Assumed**: the camera sees the inside
/// faces (the far wall, then the caps): the near outside wall would show one
/// texture row, and the game's filler is dark on top with the band's peak
/// about two-thirds down.
#[must_use]
#[allow(clippy::many_single_char_names, reason = "texture coordinates")]
pub fn wall_uv(aspect: f32, x: f32, y: f32) -> [f32; 2] {
    use std::f32::consts::{PI, TAU};
    let a = if aspect > 0.0 {
        aspect.min(MAX_ASPECT)
    } else {
        1.0
    };
    let tan_v = (BACKGROUND_FOV * 0.5).tan() / (a * a + 1.0).sqrt();
    let tan_h = a * tan_v;
    // The ray `(dx, −1, dz)` from `(0, eye, 0)`.
    let dx = -(2.0 * x - 1.0) * tan_h;
    let dz = (2.0 * y - 1.0) * tan_v;
    let (eye, r, hh) = (BACKGROUND_EYE_Y, CYLINDER_RADIUS, CYLINDER_HALF_HEIGHT);
    let f = hh.atan2(r) / PI;
    let turns = |px: f32, py: f32| py.atan2(px).rem_euclid(TAU) / TAU;
    // The wall's far root: `(dx t)² + (eye − t)² = r²`.
    let qa = dx * dx + 1.0;
    let disc = (eye * eye - qa * (eye * eye - r * r)).max(0.0);
    let t_wall = (eye + disc.sqrt()) / qa;
    let z = dz * t_wall;
    if z.abs() <= hh {
        return [turns(dx * t_wall, eye - t_wall), 0.5 - f * z / hh];
    }
    // The cap it leaves through, fanned from its centre.
    let t_cap = hh / dz.abs();
    let (px, py) = (dx * t_cap, eye - t_cap);
    let rho = (px.hypot(py) / r).min(1.0);
    let u = 0.5 + (turns(px, py) - 0.5) * rho;
    let v = if dz < 0.0 {
        1.0 - (0.5 - f) * rho
    } else {
        (0.5 - f) * rho
    };
    [u, v]
}

/// Where each piece of the grid looks at the wall, column by column from the
/// top: `u` at its left and right, `v` at its top and bottom.
type Wall = [[f32; 4]; GRID[0] * GRID[1]];

/// The fraction of the way across at line `i` of `n`.
#[allow(clippy::cast_precision_loss, reason = "a small grid")]
fn at(i: usize, n: usize) -> f32 {
    i as f32 / n as f32
}

/// The [`Wall`] of a device `aspect` wide. It depends on nothing else and
/// every doll of every picture asks for it, so the last one is kept.
fn wall(aspect: f32) -> Wall {
    thread_local! {
        static KEPT: Cell<Option<(u32, Wall)>> = const { Cell::new(None) };
    }
    if let Some((of, wall)) = KEPT.get()
        && of == aspect.to_bits()
    {
        return wall;
    }
    let [cols, rows] = GRID;
    let mut wall = [[0.0; 4]; GRID[0] * GRID[1]];
    for (i, column) in wall.chunks_exact_mut(rows).enumerate() {
        let (x0, x1) = (at(i, cols), at(i.saturating_add(1), cols));
        let xm = f32::midpoint(x0, x1);
        for (j, uv) in column.iter_mut().enumerate() {
            let (y0, y1) = (at(j, rows), at(j.saturating_add(1), rows));
            let ym = f32::midpoint(y0, y1);
            let u = [wall_uv(aspect, x0, ym)[0], wall_uv(aspect, x1, ym)[0]];
            let v = [wall_uv(aspect, xm, y0)[1], wall_uv(aspect, xm, y1)[1]];
            *uv = [u[0], u[1], v[0], v[1]];
        }
    }
    KEPT.set(Some((aspect.to_bits(), wall)));
    wall
}

/// A doll's background: the colour easing toward its target and the
/// noise clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct DollBackground {
    colour: [f32; 3],
    velocity: [f32; 3],
    target: [f32; 3],
    clock: f32,
}

impl DollBackground {
    /// Sets the target colour; `immediate` jumps to it.
    pub fn set(&mut self, colour: [u8; 4], immediate: bool) {
        let [r, g, b, _] = colour;
        self.target = [f32::from(r), f32::from(g), f32::from(b)];
        if immediate {
            self.colour = self.target;
            self.velocity = [0.0; 3];
        }
    }

    /// Whether the colour is still moving.
    #[must_use]
    pub fn easing(&self) -> bool {
        self.colour
            .iter()
            .zip(&self.target)
            .any(|(c, t)| (c - t).abs() > 0.5)
    }

    /// The critically damped step over `dt`, then the clock.
    pub fn advance(&mut self, dt: f32) {
        let omega = 2.0 / COLOUR_SMOOTH_TIME;
        let x = dt * omega;
        let decay = 1.0 / (x * (x * (x * (1.0 / 6.0) + 0.5) + 1.0) + 1.0);
        for ((c, v), t) in self
            .colour
            .iter_mut()
            .zip(self.velocity.iter_mut())
            .zip(self.target)
        {
            let change = *c - t;
            let temp = dt * (*v + omega * change);
            *v = decay * (*v - omega * temp);
            *c = t + decay * (change + temp);
        }
        self.clock = (self.clock + dt * CLOCK_RATE) % CLOCK_WRAP;
    }

    /// The colour, floored and clamped at 0.
    #[must_use]
    pub fn colour(&self) -> [u8; 4] {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255 first"
        )]
        let byte = |v: f32| v.clamp(0.0, 255.0).floor() as u8;
        let [r, g, b] = self.colour;
        [byte(r), byte(g), byte(b), 0xff]
    }

    /// Draws the background over `rect`.
    pub fn draw(
        &self,
        rect: Rect,
        scale: &super::super::UiScale,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        // Each piece of the cell shows the cylinder where the
        // camera sees it ([`wall_uv`]): on 16:9 the gradient's `v` runs from
        // 0.645 at the top to 0.355 at the bottom, not the whole texture.
        let [w, h] = scale.device;
        #[allow(clippy::cast_precision_loss, reason = "window sizes")]
        let aspect = if h > 0 { w as f32 / h as f32 } else { 0.0 };
        let [cols, rows] = GRID;
        // (piece, u at its left and right, v at its top and bottom).
        let cells = (0..cols).flat_map(|i| (0..rows).map(move |j| (i, j)));
        let pieces: Vec<_> = cells
            .zip(wall(aspect))
            .map(|((i, j), [u0, u1, v0, v1])| {
                let (x0, x1) = (at(i, cols), at(i.saturating_add(1), cols));
                let (y0, y1) = (at(j, rows), at(j.saturating_add(1), rows));
                let piece = Rect::new(
                    rect.x + x0 * rect.w,
                    rect.y + y0 * rect.h,
                    (x1 - x0) * rect.w,
                    (y1 - y0) * rect.h,
                );
                (piece, [u0, u1], [v0, v1])
            })
            .collect();
        // The gradient loaded as it is, untinted. It is one row per `v`: `u` is the
        // middle.
        if let Some((tex, _)) = res.image(GRADIENT_ART) {
            for &(piece, _, [v0, v1]) in &pieces {
                let uv = [0.5, v0, 0.5, v1];
                wrapped(out, scale, tex, piece, uv, [0xff; 4], Blend::Alpha);
            }
        }
        let Some((noise, _)) = res.image(NOISE_ART) else {
            return;
        };
        // **Assumed**: each stage adds `2 · noise · colour` weighted by the noise's
        // alpha, drawn twice (a vertex colour cannot exceed 1). The stage
        // transform is `uv · scale + scroll`.
        let tint = self.colour();
        for (scale_uv, rate) in NOISE_STAGES {
            let scroll = self.clock * rate;
            for &(piece, [u0, u1], [v0, v1]) in &pieces {
                let uv = [
                    u0 * scale_uv + scroll,
                    v0 * scale_uv,
                    u1 * scale_uv + scroll,
                    v1 * scale_uv,
                ];
                for _ in 0..2 {
                    wrapped(out, scale, noise, piece, uv, tint, Blend::AddAlpha);
                }
            }
        }
    }
}

/// `tex` over `rect` with the texture coordinates `uv` (`[u at the left, v
/// at the top, u at the right, v at the bottom]`, any order and range),
/// wrapped: the UI sampler clamps, so the rect is cut at every whole
/// texture coordinate.
fn wrapped(
    out: &mut DrawList,
    scale: &super::super::UiScale,
    tex: super::super::TextureRef,
    rect: Rect,
    uv: [f32; 4],
    colour: [u8; 4],
    blend: Blend,
) {
    /// More cuts than this per axis are not made (a degenerate rate).
    const MAX_CUTS: usize = 16;
    // The fractions of the way from `a` to `b` where the coordinate is
    // whole, with both ends; on the stack (thousands of pieces a frame).
    let cuts = |a: f32, b: f32| -> ([f32; MAX_CUTS + 1], usize) {
        let mut out = [0.0; MAX_CUTS + 1];
        let mut n = 1;
        let (lo, hi) = (a.min(b), a.max(b));
        let mut k = lo.floor() + 1.0;
        while k < hi && n < MAX_CUTS {
            if let Some(slot) = out.get_mut(n) {
                *slot = (k - a) / (b - a);
            }
            n = n.saturating_add(1);
            k += 1.0;
        }
        if let Some(slot) = out.get_mut(n) {
            *slot = 1.0;
        }
        n = n.saturating_add(1);
        if let Some(used) = out.get_mut(..n) {
            used.sort_by(f32::total_cmp);
        }
        (out, n)
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let [ua, va, ub, vb] = uv;
    let (across, n_across) = cuts(ua, ub);
    let (downs, n_downs) = cuts(va, vb);
    let across = across.get(..n_across).unwrap_or_default();
    let downs = downs.get(..n_downs).unwrap_or_default();
    for (&s0, &s1) in downs.iter().zip(downs.iter().skip(1)) {
        let (v0, v1) = (lerp(va, vb, s0), lerp(va, vb, s1));
        let fv = f32::midpoint(v0, v1).floor();
        for (&t0, &t1) in across.iter().zip(across.iter().skip(1)) {
            if t1 <= t0 || s1 <= s0 {
                continue;
            }
            let (u0, u1) = (lerp(ua, ub, t0), lerp(ua, ub, t1));
            let fu = f32::midpoint(u0, u1).floor();
            let piece = Rect::new(
                rect.x + t0 * rect.w,
                rect.y + s0 * rect.h,
                (t1 - t0) * rect.w,
                (s1 - s0) * rect.h,
            );
            out.push_quad(
                scale.to_device(piece),
                [u0 - fu, v0 - fv, u1 - fu, v1 - fv],
                tex,
                colour,
                blend,
            );
        }
    }
}
/// The selected doll's highlight, a 32 × 32 template (path units
/// `0xf08a 0x0103`).
pub const HIGHLIGHT_ART: u32 = 257_163;
/// How far the highlight reaches outside the doll.
pub const HIGHLIGHT_OUTSET: Unit = 4.0;
/// The hovered doll's highlight: a 32 × 32 template (path units
/// `0x1247 0x0104`), layer 5, the same [`HIGHLIGHT_OUTSET`].
pub const HOVER_ART: u32 = 265_544;

/// What the roster shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PosseView {
    /// The player's agent, then the heroes', in party order; at most
    /// [`CELLS`] are shown.
    pub agents: Vec<u32>,
    /// The doll whose equipment the pane shows.
    pub selected: Option<u32>,
}

/// No hero rows, and no space for them, when the party has no heroes.
/// `false` restores the game's row (player doll and seven fillers, module
/// docs).
pub const COLLAPSE_WITHOUT_HEROES: bool = true;

/// Whether the roster is shown for `view`: in Eden only with a hero beside
/// the player ([`COLLAPSE_WITHOUT_HEROES`]).
#[must_use]
pub fn shown(view: &PosseView) -> bool {
    !COLLAPSE_WITHOUT_HEROES || view.agents.len() > 1
}

/// A doll's width in a roster `width` wide.
#[must_use]
pub fn cell_width(width: Unit) -> Unit {
    #[allow(clippy::cast_precision_loss, reason = "eight cells")]
    let per = width / CELLS as Unit;
    DOLL_WIDTH.min(per).max(0.0)
}

/// The roster's size in a dialog `width` wide: the dolls side by side.
#[must_use]
pub fn size(width: Unit) -> [Unit; 2] {
    let w = cell_width(width);
    #[allow(clippy::cast_precision_loss, reason = "eight cells")]
    let total = w * CELLS as Unit;
    [total, w * DOLL_ASPECT]
}

/// The width of a roster whose cells fill `height` one under another.
#[must_use]
pub fn column_width(height: Unit) -> Unit {
    #[allow(clippy::cast_precision_loss, reason = "eight cells")]
    let cell = height / CELLS as Unit;
    (cell / DOLL_ASPECT).max(0.0)
}

/// Cell `index`'s doll scene under a roster whose dolls draw from `base`
/// ([`PosseRoster::set_dolls`]).
#[must_use]
pub fn doll_viewport(base: ViewportId, index: usize) -> ViewportId {
    ViewportId(base.0.saturating_add(u32::try_from(index).unwrap_or(0)))
}

/// One doll or filler.
#[derive(Debug, Default)]
struct PosseCell {
    agent: Option<u32>,
    selected: bool,
    /// The doll's scene, drawn over the background when the composition root
    /// has loaded one.
    doll: Option<ViewportId>,
    /// The doll's background.
    background: DollBackground,
}

impl PosseCell {
    /// A new occupant takes its colour at once; a selection change eases.
    fn set(&mut self, agent: Option<u32>, selected: bool) {
        let fresh = agent != self.agent;
        self.agent = agent;
        self.selected = selected;
        let colour = match (agent, selected) {
            (None, _) => FILLER,
            (Some(_), false) => BACKGROUND,
            (Some(_), true) => SELECTED,
        };
        self.background.set(colour, fresh);
    }
}

impl Control for PosseCell {
    fn kind(&self) -> &'static str {
        "posse_cell"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::solid(out, view.rect, view.scale, FILLER);
        self.background.draw(view.rect, view.scale, out, res);
        if let (Some(id), Some(_)) = (self.doll, self.agent) {
            out.push_viewport(id, view.scale.to_device(view.rect));
        }
        // Every cell has a box ([`DOLL_BOX_ART`]) over the doll.
        // **Assumed**: it covers the cell.
        skin::nine_slice(
            out,
            res,
            DOLL_BOX_ART,
            view.rect,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
        let r = view.rect;
        let o = HIGHLIGHT_OUTSET;
        let outset = Rect::new(r.x - o, r.y - o, r.w + 2.0 * o, r.h + 2.0 * o);
        if self.selected {
            skin::nine_slice(
                out,
                res,
                HIGHLIGHT_ART,
                outset,
                view.scale,
                [255; 4],
                Blend::Alpha,
            );
        }
        // The hover highlight [`HOVER_ART`], over the selection's; a filler has
        // none. **Assumed**: it shows while the pointer is over the doll.
        if view.hovered && self.agent.is_some() {
            skin::nine_slice(
                out,
                res,
                HOVER_ART,
                outset,
                view.scale,
                [255; 4],
                Blend::Mod2x,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        // A doll takes a click; a filler does not.
        match ev {
            FrameEvent::Release { inside: true } if self.agent.is_some() => {
                Some(Notify::Activated(view.id))
            }
            _ => None,
        }
    }

    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.background.advance(dt);
        None
    }

    fn next_tick(&self) -> Option<f32> {
        Some(if self.background.easing() {
            0.0
        } else {
            SCROLL_TICK
        })
    }
}

/// A shot page's pointer over doll `index` of the first
/// shown roster (OURS, for the hover highlight's shot). `false` when there
/// is none.
pub fn hover_doll(tree: &mut Tree, index: usize) -> bool {
    let mut stack = vec![tree.root()];
    while let Some(id) = stack.pop() {
        if tree.name(id) == Some("PosseRoster") && tree.visible(id) {
            let Some(cell) = tree.children(id).get(index).copied() else {
                return false;
            };
            let Some(r) = tree.abs_rect(cell) else {
                return false;
            };
            let k = tree.scale().px_per_unit;
            let centre = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
            let _ = tree.input(super::super::GameInput::PointerMoved(centre));
            return true;
        }
        stack.extend(tree.children(id).iter().rev());
    }
    false
}

/// The roster's frames.
#[derive(Debug)]
pub struct PosseRoster {
    /// The roster.
    pub frame: FrameId,
    cells: Vec<FrameId>,
    agents: Vec<Option<u32>>,
}

impl PosseRoster {
    /// Adds the roster under `parent` with [`CELLS`] empty cells.
    pub fn open(tree: &mut Tree, parent: FrameId) -> Self {
        let frame = tree.add(
            parent,
            FrameSpec::new(Rect::default(), Box::new(super::equipment::Group)),
        );
        tree.set_identity(frame, Some(9), Some("PosseRoster"));
        let cells = (0..CELLS)
            .map(|_| {
                tree.add(
                    frame,
                    FrameSpec::new(Rect::default(), Box::new(PosseCell::default())),
                )
            })
            .collect();
        Self {
            frame,
            cells,
            agents: vec![None; CELLS],
        }
    }

    /// Re-projects `view`: each cell's agent and the selection.
    pub fn update(&mut self, tree: &mut Tree, view: &PosseView) {
        for (i, &id) in self.cells.iter().enumerate() {
            let agent = view.agents.get(i).copied();
            if let Some(slot) = self.agents.get_mut(i) {
                *slot = agent;
            }
            if let Some(cell) = tree.control_mut::<PosseCell>(id) {
                cell.set(agent, agent.is_some() && agent == view.selected);
            }
        }
    }

    /// Draws each doll's 3D scene from viewport `base + cell` (the
    /// composition root loads the agents into them, [`doll_viewport`]);
    /// `None` draws the backgrounds only.
    pub fn set_dolls(&self, tree: &mut Tree, base: Option<ViewportId>) {
        for (i, &id) in self.cells.iter().enumerate() {
            if let Some(cell) = tree.control_mut::<PosseCell>(id) {
                cell.doll = base.map(|b| doll_viewport(b, i));
            }
        }
    }

    /// Places the roster at `rect` (its [`size`], already centred) and its
    /// cells left to right.
    pub fn layout(&self, tree: &mut Tree, rect: Rect) {
        tree.set_rect(self.frame, rect);
        let w = cell_width(rect.w);
        let mut x = 0.0;
        for &id in &self.cells {
            tree.set_rect(id, Rect::new(x, 0.0, w, rect.h));
            x += w;
        }
    }

    /// Places the roster at `rect` and its cells top to bottom, the mobile
    /// pages' column ([`column_width`]).
    pub fn layout_column(&self, tree: &mut Tree, rect: Rect) {
        tree.set_rect(self.frame, rect);
        let h = rect.w * DOLL_ASPECT;
        let mut y = 0.0;
        for &id in &self.cells {
            tree.set_rect(id, Rect::new(0.0, y, rect.w, h));
            y += h;
        }
    }

    /// The agent of the doll a notify clicked.
    #[must_use]
    pub fn pressed(&self, notify: Notify) -> Option<u32> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        let i = self.cells.iter().position(|&c| c == id)?;
        self.agents.get(i).copied().flatten()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use std::sync::Arc;

    use super::*;
    use crate::game::{GameInput, ScaleInputs, UiImage, UiScale, UiScaleLevel};

    /// The doll under the pointer draws [`HOVER_ART`] 4 units outside it; no
    /// doll hovered, or a filler, draws none. Fails without the hover arm.
    #[test]
    fn the_hovered_doll_draws_the_hover_highlight() {
        let mut t = crate::game::test_support::tree([1024, 768]);
        let mut res = crate::game::test_support::resources();
        res.insert_image(UiImage {
            file_id: HOVER_ART,
            width: 32,
            height: 32,
            rgba: Arc::from(vec![255_u8; 32 * 32 * 4]),
        });
        let root = t.root();
        let mut roster = PosseRoster::open(&mut t, root);
        roster.layout(&mut t, Rect::new(100.0, 100.0, 360.0, 67.5));
        roster.update(
            &mut t,
            &PosseView {
                agents: vec![1, 2],
                selected: Some(1),
            },
        );
        let hover = |t: &mut Tree, res: &mut Resources| -> Vec<Rect> {
            let frame = t.frame(res);
            let (tex, _) = res.image(HOVER_ART).expect("inserted");
            let mut out = Vec::new();
            for d in frame
                .draws
                .iter()
                .filter(|d| d.mesh.texture_id == tex.texture_id())
            {
                assert_eq!(d.blend, Blend::Mod2x);
                let v = &d.mesh.vertices;
                let x0 = v.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
                let y0 = v.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
                let x1 = v.iter().map(|v| v.pos.x).fold(f32::NEG_INFINITY, f32::max);
                let y1 = v.iter().map(|v| v.pos.y).fold(f32::NEG_INFINITY, f32::max);
                out.push(Rect::new(x0, y0, x1 - x0, y1 - y0));
            }
            out
        };
        assert!(hover(&mut t, &mut res).is_empty(), "nothing hovered");
        // Cell 1 (agent 2): x 145..190.
        t.input(GameInput::PointerMoved([160.0, 130.0]));
        let drawn = hover(&mut t, &mut res);
        assert!(!drawn.is_empty(), "the hovered doll");
        let x0 = drawn.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
        assert!((x0 - (145.0 - HIGHLIGHT_OUTSET)).abs() < 1.0, "{x0}");
        // Cell 5 is a filler.
        t.input(GameInput::PointerMoved([340.0, 130.0]));
        assert!(hover(&mut t, &mut res).is_empty(), "a filler");
    }

    /// A filler's background is the gradient as the camera sees the cylinder's
    /// far wall: on a 16:9 screen the cell spans `v` 0.645 (top) to 0.355
    /// (bottom), so the band's peak (row 56 of 128) sits about 69 % down and the
    /// cell's top is dark; on 4:3 the span is wider. Fails with the whole texture
    /// (`v` 1 to 0) over the cell.
    #[test]
    fn a_filler_shows_the_far_wall_of_the_cylinder() {
        let heights = crate::game::test_support::heights();
        for (device, top) in [([1920, 1080], 0.645), ([1024, 768], 0.680)] {
            let scale = UiScale::new(ScaleInputs::desktop(UiScaleLevel::Normal), &heights, device);
            let mut res = crate::game::test_support::resources();
            res.insert_image(UiImage {
                file_id: GRADIENT_ART,
                width: 128,
                height: 128,
                rgba: Arc::from(vec![255_u8; 128 * 128 * 4]),
            });
            let mut bg = DollBackground::default();
            bg.set(FILLER, true);
            let rect = Rect::new(10.0, 20.0, 45.0, 67.5);
            let mut out = DrawList::new(scale.to_device(Rect::new(0.0, 0.0, 2000.0, 2000.0)));
            bg.draw(rect, &scale, &mut out, &mut res);
            let (tex, _) = res.image(GRADIENT_ART).expect("inserted");
            let dev = scale.to_device(rect);
            // (x from the middle, y within the cell 0..1, v) of every vertex,
            // then those of the column nearest the cell's middle.
            let all: Vec<(f32, f32, f32)> = out
                .draws()
                .iter()
                .filter(|d| d.mesh.texture_id == tex.texture_id())
                .flat_map(|d| d.mesh.vertices.iter())
                .map(|v| {
                    let x = ((v.pos.x - dev.x) / dev.w - 0.5).abs();
                    (x, (v.pos.y - dev.y) / dev.h, v.uv.y)
                })
                .collect();
            let near = all.iter().map(|v| v.0).fold(f32::INFINITY, f32::min);
            let mut column: Vec<(f32, f32)> = all
                .iter()
                .filter(|v| v.0 <= near + 1e-3)
                .map(|v| (v.1, v.2))
                .collect();
            column.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(!column.is_empty(), "{device:?}: drawn");
            let (first, last) = (column[0], column[column.len() - 1]);
            assert!(
                first.0 < 0.01 && last.0 > 0.99,
                "{device:?}: the whole cell"
            );
            assert!(
                (first.1 - top).abs() < 0.01,
                "{device:?}: top v {}",
                first.1
            );
            assert!(
                (last.1 - (1.0 - top)).abs() < 0.01,
                "{device:?}: bottom v {}",
                last.1
            );
            // The band's peak, `v` 56/128, lands below the middle.
            let peak = column
                .windows(2)
                .find(|w| (w[0].1 - 0.4375) * (w[1].1 - 0.4375) <= 0.0)
                .map(|w| w[0].0)
                .expect("the peak row is in view");
            assert!(peak > 0.6 && peak < 0.75, "{device:?}: peak at {peak}");
        }
    }

    /// The kept table is the one worked out piece by piece, bit for bit, also
    /// after the aspect changed and changed back.
    ///
    /// Fails when `wall` returns the kept table whatever its aspect.
    #[test]
    fn the_kept_wall_is_the_worked_out_one_at_every_aspect() {
        let [cols, rows] = super::GRID;
        for aspect in [1280.0 / 720.0, 1024.0 / 768.0, 0.0, 1280.0 / 720.0] {
            let cells = (0..cols).flat_map(|i| (0..rows).map(move |j| (i, j)));
            for ((i, j), uv) in cells.zip(super::wall(aspect)) {
                let (x0, x1) = (super::at(i, cols), super::at(i + 1, cols));
                let (y0, y1) = (super::at(j, rows), super::at(j + 1, rows));
                let (xm, ym) = (f32::midpoint(x0, x1), f32::midpoint(y0, y1));
                let want = [
                    super::wall_uv(aspect, x0, ym)[0],
                    super::wall_uv(aspect, x1, ym)[0],
                    super::wall_uv(aspect, xm, y0)[1],
                    super::wall_uv(aspect, xm, y1)[1],
                ];
                assert_eq!(
                    uv.map(f32::to_bits),
                    want.map(f32::to_bits),
                    "{aspect} {i} {j}"
                );
            }
        }
    }
}
