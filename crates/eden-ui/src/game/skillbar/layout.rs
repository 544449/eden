//! The bar's geometry: the slot grid from the
//! frame's aspect ratio, slot placement, the edge from the bar's screen
//! quadrant, and the mode record per `(type, edge)` — background art and
//! outset, and where a slot's tooltip goes.
//!
//! Eden's frame space is top-down (y down); the client's is y-up. The record's
//! outsets and tooltip offset are kept as the client stores them and turned
//! at the use site.

use super::super::widgets::tooltip::{TipPlacement, side};
use super::super::{Rect, Unit};

/// The slots of a bar.
pub const SLOTS: usize = 8;
/// The HUD bar's default size at the 1024 × 768 reference
/// (row `0x72 SkillBar`): 56-unit slots in one row.
pub const HUD_DEFAULT: [Unit; 2] = [448.0, 56.0];
/// The gap a gamepad adds between slots 3 and 4 of a 1×8 / 8×1 bar.
pub const GAMEPAD_GAP: Unit = 6.0;

/// Which side of the screen the bar sits on, 0..=3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// 0: bottom; tips above.
    Bottom,
    /// 1: left; tips to the right.
    Left,
    /// 2: right; tips to the left.
    Right,
    /// 3: top; tips below.
    Top,
}

impl Edge {
    /// The record index.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Bottom => 0,
            Self::Left => 1,
            Self::Right => 2,
            Self::Top => 3,
        }
    }

    /// Edges 1 and 2 take the vertical art.
    #[must_use]
    pub const fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// `modeType`: fixed at create — Unlocked (1) in an outpost, Locked (0) in
/// an instance; purely visual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeType {
    /// 0, an instance.
    Locked,
    /// 1, an outpost.
    Unlocked,
}

/// One mode record, per type and edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModeRecord {
    /// The background art's file id (64 × 64).
    pub art: u32,
    /// Background outset `{left, bottom, right, top}`, y-up as stored.
    pub outset: [Unit; 4],
    /// The tooltip anchor ([`side`] bits).
    pub tip_anchor: u32,
    /// The tooltip pivot.
    pub tip_pivot: u32,
    /// The tooltip offset, y-up.
    pub tip_offset: [Unit; 2],
}

/// The bar's background art.
pub mod art {
    /// Locked, horizontal edges.
    pub const LOCKED_HORZ: u32 = 143_021;
    /// Locked, vertical edges.
    pub const LOCKED_VERT: u32 = 143_022;
    /// Unlocked, horizontal edges.
    pub const UNLOCKED_HORZ: u32 = 143_023;
    /// Unlocked, vertical edges.
    pub const UNLOCKED_VERT: u32 = 143_024;
}

/// The tooltip's distance from the slot.
const TIP_GAP: Unit = 18.0;
/// The outset per edge (y-up `{l, b, r, t}`).
const fn outset(edge: Edge) -> [Unit; 4] {
    match edge {
        Edge::Bottom => [16.0, 11.0, 16.0, 7.0],
        Edge::Left => [11.0, 16.0, 7.0, 16.0],
        Edge::Right => [7.0, 16.0, 11.0, 16.0],
        Edge::Top => [16.0, 7.0, 16.0, 11.0],
    }
}

/// The skill bar's mode data `(type, edge)`.
#[must_use]
pub const fn mode_record(kind: ModeType, edge: Edge) -> ModeRecord {
    let art = match (kind, edge.vertical()) {
        (ModeType::Locked, false) => art::LOCKED_HORZ,
        (ModeType::Locked, true) => art::LOCKED_VERT,
        (ModeType::Unlocked, false) => art::UNLOCKED_HORZ,
        (ModeType::Unlocked, true) => art::UNLOCKED_VERT,
    };
    let (tip_anchor, tip_pivot, tip_offset) = match edge {
        Edge::Bottom => (
            side::LEFT | side::TOP,
            side::BOTTOM | side::LEFT,
            [0.0, TIP_GAP],
        ),
        Edge::Left => (
            side::RIGHT | side::TOP,
            side::LEFT | side::TOP,
            [TIP_GAP, 0.0],
        ),
        Edge::Right => (
            side::LEFT | side::TOP,
            side::RIGHT | side::TOP,
            [-TIP_GAP, 0.0],
        ),
        Edge::Top => (
            side::BOTTOM | side::LEFT,
            side::LEFT | side::TOP,
            [0.0, -TIP_GAP],
        ),
    };
    ModeRecord {
        art,
        outset: outset(edge),
        tip_anchor,
        tip_pivot,
        tip_offset,
    }
}

impl ModeRecord {
    /// The tooltip placement for a slot.
    #[must_use]
    pub const fn tip_placement(&self) -> TipPlacement {
        TipPlacement {
            anchor: self.tip_anchor,
            pivot: self.tip_pivot,
            offset: self.tip_offset,
        }
    }

    /// The background rect: the bar's rect grown by the outset (y-up
    /// `{l, b, r, t}` → top-down).
    #[must_use]
    pub const fn background(&self, bar: Rect) -> Rect {
        let [l, b, r, t] = self.outset;
        Rect::new(bar.x - l, bar.y - t, bar.w + l + r, bar.h + t + b)
    }
}

/// The slot layout calculation's answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotLayout {
    /// Columns: 1, 2, 4 or 8.
    pub cols: usize,
    /// Rows: `8 / cols`.
    pub rows: usize,
    /// One slot's side.
    pub slot: Unit,
    /// The slot pitch the size query reports.
    pub pitch: Unit,
    /// The gamepad gap (0 without a gamepad).
    pub extra: Unit,
}

/// The four grids and the aspect ratio each is chosen at.
const GRIDS: [(usize, f32); 4] = [(1, 0.125), (2, 0.5), (4, 2.0), (8, 8.0)];

/// The grid from the frame's aspect ratio (or one row with `single_row`, bar style
/// `0x10000`), the slot side, the pitch.
#[must_use]
pub fn slot_layout_for(size: [Unit; 2], single_row: bool, gamepad: bool) -> SlotLayout {
    /// One full row.
    const ROW: usize = 8;
    let [w, h] = size;
    let extra = if gamepad { GAMEPAD_GAP } else { 0.0 };
    let count = |n: usize| u16::try_from(n).map_or(1.0, f32::from);
    if single_row || h == 0.0 {
        let slot = if h == 0.0 {
            0.0
        } else {
            h.min((w - extra) / count(ROW))
        };
        return SlotLayout {
            cols: ROW,
            rows: 1,
            slot,
            pitch: slot,
            extra,
        };
    }
    let aspect = w / h;
    let cols = GRIDS
        .iter()
        .min_by(|a, b| (aspect - a.1).abs().total_cmp(&(aspect - b.1).abs()))
        .map_or(ROW, |&(c, _)| c);
    let rows = ROW.checked_div(cols).unwrap_or(1);
    let col_extra = if cols == ROW { extra } else { 0.0 };
    let row_extra = if cols == 1 { extra } else { 0.0 };
    let slot = ((w - col_extra) / count(cols)).min((h - row_extra) / count(rows));
    let pitch = (w / count(cols)).max(h / count(rows));
    SlotLayout {
        cols,
        rows,
        slot,
        pitch,
        extra,
    }
}

/// Each slot's rect inside the bar, packed edge to edge, row-major from the
/// top-left; the gamepad gap only for 1×8 / 8×1.
#[must_use]
pub fn slot_rects(bar: Rect, l: &SlotLayout) -> [Rect; SLOTS] {
    /// The slot the gamepad gap precedes.
    const GAP_BEFORE: usize = 4;
    let mut out = [Rect::default(); SLOTS];
    let cols = l.cols.max(1);
    let units = |n: usize| u16::try_from(n).map_or(0.0, f32::from);
    for (i, r) in out.iter_mut().enumerate() {
        let (col, row) = (
            i.checked_rem(cols).unwrap_or(0),
            i.checked_div(cols).unwrap_or(0),
        );
        let gap = if i >= GAP_BEFORE { l.extra } else { 0.0 };
        let (gx, gy) = match (l.cols == SLOTS, l.rows == SLOTS) {
            (true, _) => (gap, 0.0),
            (_, true) => (0.0, gap),
            _ => (0.0, 0.0),
        };
        *r = Rect::new(
            bar.x + units(col) * l.slot + gx,
            bar.y + units(row) * l.slot + gy,
            l.slot,
            l.slot,
        );
    }
    out
}

/// The edge from the bar's rect in its parent (top-down here; the client's
/// "bottom half" test is y-up, so it flips). A tall bar goes to the left or
/// right, a wide one to the bottom or top.
#[must_use]
pub fn edge_from_position(bar: Rect, parent: [Unit; 2]) -> Edge {
    if bar.w < bar.h {
        if bar.x + bar.w / 2.0 <= parent[0] / 2.0 {
            Edge::Left
        } else {
            Edge::Right
        }
    } else if parent[1] - (bar.y + bar.h / 2.0) <= parent[1] / 2.0 {
        Edge::Bottom
    } else {
        Edge::Top
    }
}
