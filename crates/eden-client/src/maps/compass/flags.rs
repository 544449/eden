//! Hero and party flags on the compass: the eight flag slots the server's echoes fill, the
//! hero-command buttons, the flagging mode and the orders a placement or a cancel gives
//! (`CtoS 26` / `27`). Pure: the host draws the buttons and the flag icons from [`button_cells`]
//! and [`FlagSlots`], and sends the [`FlagOrder`]s.
//! | Rule | Source | Status |
//! |---|---|---|
//! | 8 slots: 0 the party flag, 1–7 the active heroes in their active order; a slot shows unless its point is `(+∞, +∞)` | | |
//! | Buttons: an annulus `0.12915039 < r² < 0.23461914` about the button area's centre, `dy < 0` (y up: the lower half), split by `dx/r` at `−0.520667, −0.251113, 0.0528229, 0.337979, 0.619561, 0.887481` into party, hero 1–3, cancel; each bound strict | | |
//! | Flag button `0` enabled: the map type `!= 0` and (a leader with henchmen or heroes, or an active hero); button `n`: the map type `!= 0` and an `n`-th active hero | | Eden has no henchmen state: heroes only |
//! | Cancel enabled: any of the 8 slots placed | | |
//! | Button art: sheet 256681 (64 × 64 cells, 4 a row); cell `20 + i` disabled, else hovered: `12 + i` when active or placed, `4 + i` otherwise; not hovered: `16 + i` active, `8 + i` placed, `i` otherwise; the cancel 24, hovered 25, 26 when none of slots 0–3 is placed | | |
//! | Button rects (`s = side/256` of the button area, y up from the frame's bottom): flag `i` at `x = 53s + 32s·i`, `y = −s`, `64s` square; the cancel at `x = 165s, y = 14s`, under the flag buttons; the background 256680 over the `side` square | | Assumed: the background's texture mapping (the rose's) |
//! | A press-release on a button: an enabled flag button enters flagging for it; the cancel clears every flag and leaves flagging; anything else leaves it | | |
//! | While flagging, the next press is the drop: on a button as above, the same button again leaves flagging; on a marker the flag goes to the marker; inside the disc (`r² < 0.16503906`) to the point under it; the mode then returns to none | | Assumed: flagging is a drag the next press ends |
//! | While flagging, a drop press that is the second of a double click: on a disabled button it only leaves flagging; else it clears the hit flag button's flag, anywhere else (the cancel, off the buttons) every flag, and leaves flagging. It is tested before the cancel, the buttons and the placement | | |
//! | Clearing every flag: `27 (+∞, +∞)` if slot 0 is placed, then `26 {hero, (+∞, +∞)}` for each placed hero slot; clearing one flag: that slot only | | |
//! | A placement is sent with plane 0 | | |
//! | Flag icon: sheet 256682 (32 × 32), cell `slot > 3 ? 1 : slot`, `+4` within 519 game units of a marker, chosen when the slot's icon is made; placed like a dot, clamped to the `0.40625` rim, side `min(w, h)·32/256` | No tint: heroes 4–7 wear hero 1's flag | Eden tests every stored marker (the compass's own marker gate is not applied) |
//!
//! The world's flags are `crate::agent_model::world_flags`, fed from
//! [`FlagSlots::points`].
//!
//! **Not built:** the button tips, the drag cursor's "refused" overlay, the double-tap keys (no key
//! action is bound to them in Eden).

use crate::maps::transform::{
    COMPASS_INV_SPAN, COMPASS_RIM, COMPASS_RIM_SQ, CompassBasis, CompassCanvas, GamePos,
    compass_to_world,
};

/// The map type of an explorable instance, the only one a flag order is sent
/// in.
const EXPLORABLE: u32 = crate::instance::EXPLORABLE;
/// No flag being placed.
pub const NO_FLAG: u8 = 8;
/// The compass's flag slots: the party and seven heroes.
pub const FLAG_SLOTS: usize = 8;
/// The buttons drawn: the party and heroes 1–3.
pub const BUTTONS: usize = 4;
/// The button sheet: 64 × 64 cells, 4 a row, 27 frames.
pub const BUTTON_SHEET: u32 = 256_681;
/// Cells a row on [`BUTTON_SHEET`].
pub const BUTTON_COLUMNS: u32 = 4;
/// Rows on [`BUTTON_SHEET`] (256 × 512).
pub const BUTTON_ROWS: u32 = 8;
/// The buttons' background quad.
pub const BUTTON_BACKGROUND: u32 = 256_680;
/// The flag icons: 32 × 32 cells on 128 × 64.
pub const FLAG_SHEET: u32 = 256_682;
/// The annulus, `r²` bounds.
pub const RING_IN_SQ: f32 = 0.129_150_39;
/// See [`RING_IN_SQ`].
pub const RING_OUT_SQ: f32 = 0.234_619_14;
/// The sector bounds on `dx / r`: party, hero 1, 2, 3, cancel.
pub const SECTOR_BOUNDS: [f32; 6] = [
    -0.520_667,
    -0.251_113,
    0.052_822_9,
    0.337_979,
    0.619_561,
    0.887_481,
];
/// "On a marker" for a compass flag icon, game units.
pub const ON_MARKER: f32 = 519.0;
/// The cursor while placing: the party's.
pub const CURSOR_PARTY: u32 = 265_536;
/// Heroes 1 and 4–7.
pub const CURSOR_HERO_1: u32 = 265_538;
/// Hero 2.
pub const CURSOR_HERO_2: u32 = 265_540;
/// Hero 3.
pub const CURSOR_HERO_3: u32 = 265_542;

/// The screen-to-world transform's origin and rotation
/// (`crate::maps::transform::compass_to_world`): rotation locked, `(0, 1)`
/// about the viewpoint agent; no viewpoint agent, `(1, 0)` about `(0, 0)`;
/// else the camera vector `(x, y)·table_inv_sqrt(x² + y²)`, with no threshold.
#[must_use]
pub fn drawing_frame(
    locked: bool,
    agent: Option<GamePos>,
    camera: [f32; 2],
) -> (GamePos, CompassBasis) {
    let zero = GamePos { x: 0.0, y: 0.0 };
    match agent {
        _ if locked => (agent.unwrap_or(zero), CompassBasis::LOCKED),
        None => (zero, CompassBasis { x: 1.0, y: 0.0 }),
        Some(at) => {
            let len2 = camera[0] * camera[0] + camera[1] * camera[1];
            let k = if len2 > 0.0 {
                eden_compat::table_inv_sqrt(len2)
            } else {
                0.0
            };
            (
                at,
                CompassBasis {
                    x: camera[0] * k,
                    y: k * camera[1],
                },
            )
        }
    }
}

/// What a point on the button annulus is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonHit {
    /// A flag button, `0` the party.
    Flag(u8),
    /// The cancel button.
    Cancel,
}

/// The button under `p`, normalised to the button area (`pos / side − 0.5`, y up), whether or not
/// it is enabled.
#[must_use]
pub fn button_at(p: [f32; 2]) -> Option<ButtonHit> {
    let [dx, dy] = p;
    let r2 = dx * dx + dy * dy;
    if !(RING_IN_SQ < r2 && r2 < RING_OUT_SQ && dy < 0.0) {
        return None;
    }
    let c = dx / r2.sqrt();
    let between = |i: usize| {
        let lo = SECTOR_BOUNDS.get(i).copied().unwrap_or(f32::NAN);
        let hi = SECTOR_BOUNDS
            .get(i.saturating_add(1))
            .copied()
            .unwrap_or(f32::NAN);
        lo < c && c < hi
    };
    (0..BUTTONS)
        .find(|&i| between(i))
        .and_then(|i| u8::try_from(i).ok())
        .map(ButtonHit::Flag)
        .or_else(|| between(BUTTONS).then_some(ButtonHit::Cancel))
}

/// A flag order: the party's (`CtoS 27 {x, y, plane}`, 14 bytes) or a hero's (`CtoS 26 {hero, x, y,
/// plane}`, 18 bytes). `(+∞, +∞)` removes the flag. The plane is 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlagOrder {
    /// The party flag.
    Party {
        /// The point.
        pos: GamePos,
    },
    /// One hero's flag.
    Hero {
        /// The hero's agent.
        agent: u32,
        /// The point.
        pos: GamePos,
    },
}

/// `(+∞, +∞)`.
pub const NO_POINT: GamePos = GamePos {
    x: f32::INFINITY,
    y: f32::INFINITY,
};

/// Whether `p` is a placed flag (not `(+∞, +∞)`).
#[must_use]
pub fn placed(p: GamePos) -> bool {
    p.x != f32::INFINITY && p.y != f32::INFINITY
}

/// The session state the buttons read.
#[derive(Clone, Copy, Debug)]
pub struct FlagContext<'a> {
    /// The map type.
    pub map: u32,
    /// The active heroes' agents in their active order.
    pub heroes: &'a [u32],
    /// The party flag point.
    pub party: GamePos,
    /// Each active hero's flag point, in `heroes` order.
    pub hero_points: &'a [GamePos],
}

impl FlagContext<'_> {
    /// Slot `n`'s point: the party's for 0, else the `n`-th hero's.
    #[must_use]
    pub fn point(&self, slot: u8) -> GamePos {
        match slot {
            0 => self.party,
            n => self
                .hero_points
                .get(usize::from(n).saturating_sub(1))
                .copied()
                .unwrap_or(NO_POINT),
        }
    }

    /// Whether flag button `slot` is enabled.
    #[must_use]
    pub fn flag_enabled(&self, slot: u8) -> bool {
        self.map != 0
            && match slot {
                0 => !self.heroes.is_empty(),
                n => usize::from(n) <= self.heroes.len().min(FLAG_SLOTS - 1),
            }
    }

    /// Cancel enabled: any slot placed.
    #[must_use]
    pub fn cancel_enabled(&self) -> bool {
        (0..8u8).any(|s| placed(self.point(s)))
    }

    /// The agent of a hero slot.
    #[must_use]
    pub fn agent(&self, slot: u8) -> Option<u32> {
        let n = usize::from(slot).checked_sub(1)?;
        self.heroes.get(n).copied()
    }

    /// The order placing `slot`'s flag at `pos` (plane 0); `None` for a hero slot with no hero (the
    /// client refuses it), and outside an explorable instance: a flag order is sent only when the
    /// map type is 1.
    #[must_use]
    pub fn order(&self, slot: u8, pos: GamePos) -> Option<FlagOrder> {
        if self.map != EXPLORABLE {
            return None;
        }
        match slot {
            0 => Some(FlagOrder::Party { pos }),
            n if usize::from(n) < FLAG_SLOTS => {
                self.agent(n).map(|agent| FlagOrder::Hero { agent, pos })
            }
            _ => None,
        }
    }

    /// Clears flags: [`NO_FLAG`] clears every placed slot, party first; another value that slot
    /// alone, if placed.
    #[must_use]
    pub fn clear(&self, flag: u8) -> Vec<FlagOrder> {
        let slots: Vec<u8> = if flag == NO_FLAG {
            (0..8).collect()
        } else {
            vec![flag]
        };
        slots
            .into_iter()
            .filter(|&s| placed(self.point(s)))
            .filter_map(|s| self.order(s, NO_POINT))
            .collect()
    }
}

/// The flagging state and the hovered button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flagging {
    /// The flag being placed, or [`NO_FLAG`].
    pub mode: u8,
    /// The button under the pointer.
    pub hover: Option<ButtonHit>,
}

impl Default for Flagging {
    fn default() -> Self {
        Self {
            mode: NO_FLAG,
            hover: None,
        }
    }
}

impl Flagging {
    /// Whether a flag is being placed.
    #[must_use]
    pub fn active(&self) -> bool {
        self.mode != NO_FLAG
    }

    /// The mouse move: the hovered button, enabled ones only.
    pub fn hover(&mut self, hit: Option<ButtonHit>, ctx: &FlagContext<'_>) {
        self.hover = hit.filter(|h| match *h {
            ButtonHit::Flag(i) => ctx.flag_enabled(i),
            ButtonHit::Cancel => ctx.cancel_enabled(),
        });
    }

    /// The mouse up on the compass while not placing: a button click.
    pub fn click(&mut self, hit: Option<ButtonHit>, ctx: &FlagContext<'_>) -> Vec<FlagOrder> {
        match hit {
            Some(ButtonHit::Flag(i)) if ctx.flag_enabled(i) => {
                self.mode = i;
                Vec::new()
            }
            Some(ButtonHit::Cancel) if ctx.cancel_enabled() => {
                self.mode = NO_FLAG;
                ctx.clear(NO_FLAG)
            }
            _ => {
                self.mode = NO_FLAG;
                Vec::new()
            }
        }
    }

    /// The drop on the compass: at a button (`hit`), on a marker (`marker`, its game position) or
    /// at the canvas point `canvas` (normalised, y up), the compass drawn about `origin` with the
    /// drawing path's `basis`.
    pub fn drop_on_compass(
        &mut self,
        hit: Option<ButtonHit>,
        marker: Option<GamePos>,
        canvas: CompassCanvas,
        origin: GamePos,
        basis: CompassBasis,
        ctx: &FlagContext<'_>,
    ) -> Vec<FlagOrder> {
        let mode = self.mode;
        match hit {
            Some(ButtonHit::Flag(i)) if !ctx.flag_enabled(i) => {
                self.mode = NO_FLAG;
                return Vec::new();
            }
            Some(ButtonHit::Cancel) if !ctx.cancel_enabled() => {
                self.mode = NO_FLAG;
                return Vec::new();
            }
            Some(ButtonHit::Cancel) => {
                self.mode = NO_FLAG;
                return ctx.clear(NO_FLAG);
            }
            Some(ButtonHit::Flag(i)) => {
                self.mode = if mode == i { NO_FLAG } else { i };
                return Vec::new();
            }
            None => {}
        }
        self.mode = NO_FLAG;
        if mode == NO_FLAG {
            return Vec::new();
        }
        let pos = if let Some(p) = marker {
            p
        } else {
            let (u, v) = (canvas.u - 0.5, canvas.v - 0.5);
            if u * u + v * v >= COMPASS_RIM_SQ {
                return Vec::new();
            }
            compass_to_world(origin, basis, canvas)
        };
        ctx.order(mode, pos).into_iter().collect()
    }

    /// The drop press on the compass that is the second of a double click
    /// (`hit`: the button under it): a disabled button only leaves flagging;
    /// else the hit flag button's flag is cleared, or every flag on the
    /// cancel or off the buttons, and flagging ends. Taken before
    /// [`Self::drop_on_compass`]'s cases: a double press places nothing.
    pub fn drop_double(&mut self, hit: Option<ButtonHit>, ctx: &FlagContext<'_>) -> Vec<FlagOrder> {
        self.mode = NO_FLAG;
        match hit {
            Some(ButtonHit::Flag(i)) if !ctx.flag_enabled(i) => Vec::new(),
            Some(ButtonHit::Cancel) if !ctx.cancel_enabled() => Vec::new(),
            Some(ButtonHit::Flag(i)) => ctx.clear(i),
            Some(ButtonHit::Cancel) | None => ctx.clear(NO_FLAG),
        }
    }

    /// A drop anywhere else at a game point (the mission map or the world map); `None`: refused
    /// there, the mode is kept.
    pub fn drop_at(&mut self, pos: Option<GamePos>, ctx: &FlagContext<'_>) -> Vec<FlagOrder> {
        let mode = self.mode;
        let Some(pos) = pos else {
            return Vec::new();
        };
        self.mode = NO_FLAG;
        ctx.order(mode, pos).into_iter().collect()
    }

    /// A click on Eden's button row ([`row_buttons`]): while placing, as
    /// the client's drop on that button ([`Self::drop_on_compass`]: the same
    /// button again leaves flagging, the cancel clears every flag); else as
    /// its button click ([`Self::click`]).
    pub fn row_click(&mut self, hit: ButtonHit, ctx: &FlagContext<'_>) -> Vec<FlagOrder> {
        if !self.active() {
            return self.click(Some(hit), ctx);
        }
        let mode = self.mode;
        match hit {
            ButtonHit::Flag(i) if ctx.flag_enabled(i) => {
                self.mode = if mode == i { NO_FLAG } else { i };
                Vec::new()
            }
            ButtonHit::Cancel if ctx.cancel_enabled() => {
                self.mode = NO_FLAG;
                ctx.clear(NO_FLAG)
            }
            _ => {
                self.mode = NO_FLAG;
                Vec::new()
            }
        }
    }

    /// A click on Eden's button row whose press was the second of a double
    /// click: while placing, the client's double-click drop on that button
    /// ([`Self::drop_double`]: its flag cleared); else as [`Self::row_click`].
    pub fn row_double_click(&mut self, hit: ButtonHit, ctx: &FlagContext<'_>) -> Vec<FlagOrder> {
        if self.active() {
            self.drop_double(Some(hit), ctx)
        } else {
            self.row_click(hit, ctx)
        }
    }

    /// The drag cursor's art for the mode, if placing.
    #[must_use]
    pub fn cursor(&self) -> Option<u32> {
        match self.mode {
            NO_FLAG => None,
            2 => Some(CURSOR_HERO_2),
            3 => Some(CURSOR_HERO_3),
            1..=7 => Some(CURSOR_HERO_1),
            // 0, the party, and anything past the heroes.
            _ => Some(CURSOR_PARTY),
        }
    }
}

/// One button's sheet cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonCell {
    /// The button.
    pub button: ButtonHit,
    /// The cell on [`BUTTON_SHEET`].
    pub cell: u32,
}

/// The cell for flag button `i` on the sheet's column `c` (its own for the party and heroes 1–3).
fn flag_cell(state: Flagging, ctx: &FlagContext<'_>, i: u8, c: u32) -> u32 {
    let placed = placed(ctx.point(i));
    if !ctx.flag_enabled(i) {
        c.saturating_add(20)
    } else if state.hover == Some(ButtonHit::Flag(i)) {
        if state.mode == i || placed {
            c.saturating_add(12)
        } else {
            c.saturating_add(4)
        }
    } else if state.mode == i {
        c.saturating_add(16)
    } else if placed {
        c.saturating_add(8)
    } else {
        c
    }
}

/// The cancel's cell: 26 when none of `slots` is placed, else 25 hovered,
/// else 24.
fn cancel_cell(state: Flagging, ctx: &FlagContext<'_>, slots: std::ops::Range<u8>) -> u32 {
    if !slots.into_iter().any(|i| placed(ctx.point(i))) {
        26
    } else if state.hover == Some(ButtonHit::Cancel) {
        25
    } else {
        24
    }
}

/// The frame's cells: the four flag buttons, then the cancel.
#[must_use]
pub fn button_cells(state: &Flagging, ctx: &FlagContext<'_>) -> [ButtonCell; 5] {
    let flag = |i: u8| ButtonCell {
        button: ButtonHit::Flag(i),
        cell: flag_cell(*state, ctx, i, u32::from(i)),
    };
    [
        flag(0),
        flag(1),
        flag(2),
        flag(3),
        ButtonCell {
            button: ButtonHit::Cancel,
            cell: cancel_cell(*state, ctx, 0..4),
        },
    ]
}

/// A button's rect in button-area units (`side` its side), y up from the frame's bottom-left: `[x0,
/// y0, x1, y1]`.
#[must_use]
pub fn button_rect(button: ButtonHit, side: f32) -> [f32; 4] {
    let s = side * (1.0 / 256.0);
    let cell = s * 64.0;
    let (x0, y0) = match button {
        ButtonHit::Flag(i) => (s * 53.0 + cell * f32::from(i) * 0.5, -s),
        ButtonHit::Cancel => (s * 37.0 + cell * 4.0 * 0.5, s * 14.0),
    };
    [x0, y0, x0 + cell, y0 + cell]
}

/// The UV rect of a [`BUTTON_SHEET`] cell, `[u0, v0, u1, v1]`, `v0` at the
/// top.
#[must_use]
pub fn button_uv(cell: u32) -> [f32; 4] {
    #[allow(clippy::cast_precision_loss, reason = "cells below 32")]
    let (col, row) = (
        (cell % BUTTON_COLUMNS) as f32,
        cell.checked_div(BUTTON_COLUMNS).unwrap_or(0) as f32,
    );
    #[allow(clippy::cast_precision_loss, reason = "4 and 8")]
    let (w, h) = (1.0 / BUTTON_COLUMNS as f32, 1.0 / BUTTON_ROWS as f32);
    [col * w, row * h, (col + 1.0) * w, (row + 1.0) * h]
}

/// "Hero Flag Circles" thickness, tenths of a
/// px: default, least, most (`DragFloat(…, 1.f, 20.f)`, 1.0).
pub const CIRCLE_THICKNESS: [u32; 3] = [10, 10, 200];

/// One placed flag icon: its slot (0 the party, 1–7 the heroes), its cell
/// on [`FLAG_SHEET`] and its canvas position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlagDraw {
    /// 0 the party flag, 1–7 the heroes.
    pub slot: u8,
    /// The client's cell (`slot < 4 ? slot : 1`, `+4` on a marker).
    pub cell: u8,
    /// Where, on the canvas.
    pub pos: CompassCanvas,
}

/// The eight slots' icons: the cell chosen when a slot's icon was made and the
/// slot's point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlagSlots {
    slots: [Option<(u8, GamePos)>; FLAG_SLOTS],
}

impl FlagSlots {
    /// Sets `slot`'s point: `(+∞, +∞)` destroys the icon; else the icon is made if absent (its cell
    /// from `markers` within 519 game units) and moved.
    pub fn set(&mut self, slot: usize, pos: GamePos, markers: &[GamePos]) {
        let Some(s) = self.slots.get_mut(slot) else {
            return;
        };
        if !placed(pos) {
            *s = None;
            return;
        }
        let cell = if let Some((cell, _)) = s {
            *cell
        } else {
            let base = if slot > 3 {
                1
            } else {
                u8::try_from(slot).unwrap_or(1)
            };
            let near = markers.iter().any(|m| {
                let (dx, dy) = (m.x - pos.x, m.y - pos.y);
                dx * dx + dy * dy < ON_MARKER * ON_MARKER
            });
            base.saturating_add(if near { 4 } else { 0 })
        };
        *s = Some((cell, pos));
    }

    /// GWToolbox's hero flag circles
    /// (`CustomRenderer::Render` 924-933, `HeroCircles` 768-783): radius 200
    /// around each placed hero flag and 300 around the party's (slot 0), in
    /// `colour` (`0xAARRGGBB`); none while it has no alpha. Game units.
    #[must_use]
    pub fn circles(&self, colour: u32) -> Vec<(Vec<[f32; 2]>, u32)> {
        if colour >> 24 == 0 {
            return Vec::new();
        }
        (0u8..)
            .zip(&self.slots)
            .filter_map(|(slot, s)| {
                let (_, pos) = (*s)?;
                let radius = if slot == 0 { 300.0 } else { 200.0 };
                Some((super::ranges::circle([pos.x, pos.y], radius), colour))
            })
            .collect()
    }

    /// Each slot's placed point, `None` where no flag shows.
    #[must_use]
    pub fn points(&self) -> [Option<[f32; 2]>; FLAG_SLOTS] {
        self.slots.map(|s| s.map(|(_, pos)| [pos.x, pos.y]))
    }

    /// Every slot's icon off (a new instance).
    pub fn clear(&mut self) {
        self.slots = [None; FLAG_SLOTS];
    }

    /// The placed icons: slot, cell on [`FLAG_SHEET`] and canvas position, clamped onto the rim.
    #[must_use]
    pub fn draws(&self, origin: GamePos, basis: CompassBasis) -> Vec<FlagDraw> {
        (0u8..)
            .zip(&self.slots)
            .filter_map(|(slot, s)| {
                s.map(|(cell, pos)| FlagDraw {
                    slot,
                    cell,
                    pos: clamped(origin, basis, pos),
                })
            })
            .collect()
    }
}

/// A point projected like a dot (`world_to_compass`'s rows), clamped onto
/// the [`COMPASS_RIM`] when it lies outside (Assumed: radially, as the strokes'
/// clamp, `maps/canvas.rs`).
fn clamped(origin: GamePos, basis: CompassBasis, p: GamePos) -> CompassCanvas {
    let mut dx = (p.x - origin.x) * COMPASS_INV_SPAN;
    let mut dy = (p.y - origin.y) * COMPASS_INV_SPAN;
    let r2 = dx * dx + dy * dy;
    if r2 > COMPASS_RIM_SQ {
        let k = COMPASS_RIM / r2.sqrt();
        dx *= k;
        dy *= k;
    }
    let (c, s) = (basis.x, basis.y);
    CompassCanvas {
        u: (s * dx - c * dy) + 0.5,
        v: (s * dy + c * dx) + 0.5,
    }
}

/// The sheet cell's UV on [`FLAG_SHEET`] (4 × 2 cells).
#[must_use]
pub fn flag_uv(cell: u8) -> [f32; 4] {
    let (col, row) = (f32::from(cell % 4), f32::from(cell >> 2));
    [
        col * 0.25,
        row * 0.5,
        (col + 1.0) * 0.25,
        f32::midpoint(row, 1.0),
    ]
}

/// A flag icon's side over the canvas side (`32 / 256`).
pub const FLAG_ICON_SCALE: f32 = 32.0 / 256.0;

/// **OURS**: the button row Eden puts under the compass and on the mission map's bottom-right
/// border, left to right: flag all (the party flag, slot 0), one per active hero (up to seven: the
/// client's compass has three), the cancel (clears every flag). Each is clicked as the client's
/// compass buttons ([`Flagging::row_click`]). None with no hero, as the client then has no
/// hero-command buttons.
#[must_use]
pub fn row_buttons(heroes: usize) -> Vec<ButtonHit> {
    if heroes == 0 {
        return Vec::new();
    }
    let n = u8::try_from(heroes.min(FLAG_SLOTS - 1)).unwrap_or(7);
    std::iter::once(ButtonHit::Flag(0))
        .chain((1..=n).map(ButtonHit::Flag))
        .chain([ButtonHit::Cancel])
        .collect()
}

/// **OURS** ([`crate::options::EdenPref::CompassFlagLayout`]): where the compass's
/// hero-command buttons are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlagLayout {
    /// The client's own five on the compass ([`button_cells`]).
    Client,
    /// Eden's row ([`row_buttons`]) under the compass.
    #[default]
    Row,
    /// Eden's row's buttons along the compass's lower rim.
    Arc,
    /// None on or under the compass, GWToolbox's
    /// "Hide GW compass flagging controls" (`Minimap.cpp` 1057,
    /// `hide_flagging_controls`); the mission map's row stays.
    Hidden,
}

impl FlagLayout {
    /// The pref's value: 0 the client's, 2 the arc, 3 hidden, anything else
    /// the row (the older on / off switch saved 0 / 1 under the same key).
    #[must_use]
    pub const fn from_pref(value: u32) -> Self {
        match value {
            0 => Self::Client,
            2 => Self::Arc,
            3 => Self::Hidden,
            _ => Self::Row,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (OURS): N heroes give N + 2 row buttons (all, 1..N,
    /// cancel; N capped at 7), none without a hero; a hero button enters
    /// flagging for its slot, the same button again leaves it, the cancel
    /// clears the placed flags. Fails when `row_buttons` lacks the cancel, or
    /// `row_click` is always `click`.
    #[test]
    fn the_flag_row_has_all_each_hero_and_clear() {
        assert_eq!(row_buttons(0), []);
        for n in 1..=7 {
            assert_eq!(row_buttons(n).len(), n + 2, "{n} heroes");
        }
        assert_eq!(row_buttons(9).len(), 9, "seven heroes at most");
        assert_eq!(
            row_buttons(2),
            [
                ButtonHit::Flag(0),
                ButtonHit::Flag(1),
                ButtonHit::Flag(2),
                ButtonHit::Cancel
            ]
        );
        let heroes: Vec<u32> = (10..17).collect();
        let mut points = vec![NO_POINT; 7];
        if let Some(p) = points.get_mut(4) {
            *p = GamePos { x: 1.0, y: 2.0 };
        }
        let ctx = FlagContext {
            map: 1,
            heroes: &heroes,
            party: NO_POINT,
            hero_points: &points,
        };
        let mut state = Flagging::default();
        assert_eq!(state.row_click(ButtonHit::Flag(6), &ctx), []);
        assert_eq!(state.mode, 6);
        assert_eq!(state.row_click(ButtonHit::Flag(6), &ctx), []);
        assert_eq!(state.mode, NO_FLAG, "the same button again");
        state.row_click(ButtonHit::Flag(0), &ctx);
        assert_eq!(
            state.row_click(ButtonHit::Cancel, &ctx),
            [FlagOrder::Hero {
                agent: 14,
                pos: NO_POINT
            }]
        );
        assert_eq!(state.mode, NO_FLAG);
    }

    /// A double click on a flag button clears that button's flag: the
    /// second press, a drop while flagging, clears the hit button's slot only,
    /// the cancel or a press off the buttons every placed flag, a disabled
    /// button nothing; each ends flagging. Fails when `row_double_click` is
    /// `row_click` (the second press only leaves flagging).
    #[test]
    fn a_double_click_on_a_flag_button_clears_its_flag() {
        let heroes = [10_u32, 11];
        let points = [GamePos { x: 1.0, y: 2.0 }, GamePos { x: 3.0, y: 4.0 }];
        let ctx = FlagContext {
            map: 1,
            heroes: &heroes,
            party: GamePos { x: 5.0, y: 6.0 },
            hero_points: &points,
        };
        let cleared = |agent| FlagOrder::Hero {
            agent,
            pos: NO_POINT,
        };
        let mut state = Flagging::default();
        assert_eq!(state.row_click(ButtonHit::Flag(2), &ctx), []);
        assert_eq!(state.mode, 2, "the first click enters flagging");
        assert_eq!(
            state.row_double_click(ButtonHit::Flag(2), &ctx),
            [cleared(11)],
            "the second clears hero 2's flag alone"
        );
        assert_eq!(state.mode, NO_FLAG);
        state.row_click(ButtonHit::Flag(1), &ctx);
        let all = [FlagOrder::Party { pos: NO_POINT }, cleared(10), cleared(11)];
        assert_eq!(state.drop_double(None, &ctx), all, "off the buttons");
        assert_eq!(state.mode, NO_FLAG);
        state.row_click(ButtonHit::Flag(1), &ctx);
        assert_eq!(state.drop_double(Some(ButtonHit::Cancel), &ctx), all);
        state.row_click(ButtonHit::Flag(1), &ctx);
        assert_eq!(
            state.drop_double(Some(ButtonHit::Flag(3)), &ctx),
            [],
            "hero 3's button is disabled"
        );
        assert_eq!(state.mode, NO_FLAG);
    }

    /// Catches a circle not around a placed flag, the party's not 300 or a
    /// hero's not 200, or circles drawn without an alpha.
    #[test]
    fn hero_flag_circles_ring_each_placed_flag() {
        let mut s = super::FlagSlots::default();
        s.set(0, super::GamePos { x: 100.0, y: 0.0 }, &[]);
        s.set(2, super::GamePos { x: -50.0, y: 10.0 }, &[]);
        let c = s.circles(0xFF66_6677);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0.first(), Some(&[400.0, 0.0]), "the party's, 300");
        assert_eq!(c[1].0.first(), Some(&[150.0, 10.0]), "a hero's, 200");
        assert!(s.circles(0x0066_6677).is_empty(), "no alpha");
    }

    /// The circles' thickness is never under a pixel, a stored 0.1 px too.
    /// **Fails if** the option takes less again.
    #[test]
    fn hero_flag_circles_are_a_pixel_or_more() {
        use crate::options::{EdenPref, PrefId, clamp, spec};
        let spec = spec(PrefId::Eden(EdenPref::MinimapHeroFlagThickness)).expect("a pref");
        assert_eq!(
            [1, 9, 10, 25].map(|v| clamp(spec.domain, v)),
            [10, 10, 10, 25]
        );
    }
}
