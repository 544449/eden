//! Window placement: the window pref record, its anchor rule, its
//! restore rule, and Eden's local layout file.
//!
//! The anchor bits (left and right are not swapped):
//!
//! - A placement is four integer edges in **frame units**, so a UI-scale change
//!   keeps it in units and grows it on screen.
//! - `edges` holds the four. For a left/top anchor they are
//!   `{left, top, right, bottom}` measured from the left and the top. For a
//!   right/bottom anchor they are measured from the right/bottom edge, and for
//!   a centre anchor from the screen centre, as the client's.
//! - [`save_anchor`] is the client's lock-flag rule: the nearer edge per axis,
//!   and the centre only when it is strictly nearer than both edges.
//! - [`resolve`] never clamps position.
//! - [`LayoutFile`] is Eden's own local text file, one line per window key and
//!   nothing else (local only, never uploaded). `decode` treats the
//!   file as untrusted: values are bounded, **positions are not pulled onto the
//!   screen**.
//!
//! # Parsing (`LayoutFile::decode`)
//!
//! - **Minimum valid input:** the empty string (no windows), or the header
//!   line `eden-ui-layout 1`.
//! - **Maximum allocation:** one `BTreeMap` row per distinct `u16` key, so at
//!   most 65 536 rows; a repeated key is an error, not a second row.
//! - **Truncation / unknown version / invalid value:** a missing field or a
//!   non-number is [`LayoutError::Malformed`]; another header version is
//!   `Malformed(1)`; an edge beyond [`EDGE_LIMIT`], an unknown flag bit or a
//!   stretch anchor (both edges of one axis) is [`LayoutError::Range`].

use std::collections::BTreeMap;
use std::fmt::Write as _;

use eden_client::options::wire;

use super::scale::{Rect, Unit};

/// A window's identity: the window pref serial id. The demo uses its own
/// range `0xE000..`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowKey(pub u16);

/// Horizontal anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HAnchor {
    /// Offsets from the left edge.
    Left,
    /// Offsets from the right edge.
    Right,
    /// Offsets from the horizontal centre.
    Centre,
}

/// Vertical anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VAnchor {
    /// Offsets from the top edge.
    Top,
    /// Offsets from the bottom edge.
    Bottom,
    /// Offsets from the vertical centre.
    Centre,
}

/// `PrefWindow.flags` bits.
pub mod pref_flags {
    /// Visible.
    pub const VISIBLE: u32 = 0x01;
    /// At defaults: placed from the form, edges ignored.
    pub const AT_DEFAULTS: u32 = 0x02;
    /// Anchor left.
    pub const LEFT: u32 = 0x04;
    /// Anchor top.
    pub const TOP: u32 = 0x08;
    /// Anchor right.
    pub const RIGHT: u32 = 0x10;
    /// Anchor bottom.
    pub const BOTTOM: u32 = 0x20;
    /// Pinned.
    pub const PINNED: u32 = 0x40;
}

/// `FramePosition.flags` bits.
pub mod frame_flags {
    /// At defaults.
    pub const AT_DEFAULTS: u32 = 0x01;
    /// Anchor left.
    pub const LEFT: u32 = 0x02;
    /// Anchor bottom (frame space is y-up).
    pub const BOTTOM: u32 = 0x04;
    /// Anchor right.
    pub const RIGHT: u32 = 0x08;
    /// Anchor top.
    pub const TOP: u32 = 0x10;
    /// Pinned.
    pub const PINNED: u32 = 0x20;
}

/// The largest edge magnitude a layout file may hold, in frame units. The
/// retail wire record is an `s16` anchored offset plus a `u16` span,
/// so no retail edge reaches past `32767 + 65535`.
pub const EDGE_LIMIT: i32 = 32_767 + 65_535;

/// One window's placement: the window pref `{flags, left, top, right, bottom}`
/// with the flags split into fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPlacement {
    /// Horizontal anchor.
    pub h: HAnchor,
    /// Vertical anchor.
    pub v: VAnchor,
    /// `PrefWindow 0x01`.
    pub visible: bool,
    /// `PrefWindow 0x40`.
    pub pinned: bool,
    /// `PrefWindow 0x02`: place from the default, ignore `edges`.
    pub at_default: bool,
    /// Integer frame units; meaning per anchor (module docs).
    pub edges: [i32; 4],
}

impl WindowPlacement {
    /// A reset window: the record zeroed, flags `= visible-by-default |
    /// at-defaults`.
    pub const fn reset(visible_by_default: bool) -> Self {
        Self {
            h: HAnchor::Centre,
            v: VAnchor::Centre,
            visible: visible_by_default,
            pinned: false,
            at_default: true,
            edges: [0; 4],
        }
    }

    /// The `PrefWindow.flags` word.
    pub const fn pref_flags(&self) -> u32 {
        use pref_flags as f;
        let h = match self.h {
            HAnchor::Left => f::LEFT,
            HAnchor::Right => f::RIGHT,
            HAnchor::Centre => 0,
        };
        let v = match self.v {
            VAnchor::Top => f::TOP,
            VAnchor::Bottom => f::BOTTOM,
            VAnchor::Centre => 0,
        };
        h | v
            | if self.visible { f::VISIBLE } else { 0 }
            | if self.at_default { f::AT_DEFAULTS } else { 0 }
            | if self.pinned { f::PINNED } else { 0 }
    }

    /// The inverse of [`Self::pref_flags`]. `None` for an unknown bit or a
    /// stretch anchor (both edges of one axis), which no window uses.
    pub const fn from_pref_flags(flags: u32, edges: [i32; 4]) -> Option<Self> {
        use pref_flags as f;
        let known =
            f::VISIBLE | f::AT_DEFAULTS | f::LEFT | f::TOP | f::RIGHT | f::BOTTOM | f::PINNED;
        if flags & !known != 0 {
            return None;
        }
        let h = match (flags & f::LEFT != 0, flags & f::RIGHT != 0) {
            (true, true) => return None,
            (true, false) => HAnchor::Left,
            (false, true) => HAnchor::Right,
            (false, false) => HAnchor::Centre,
        };
        let v = match (flags & f::TOP != 0, flags & f::BOTTOM != 0) {
            (true, true) => return None,
            (true, false) => VAnchor::Top,
            (false, true) => VAnchor::Bottom,
            (false, false) => VAnchor::Centre,
        };
        Some(Self {
            h,
            v,
            visible: flags & f::VISIBLE != 0,
            pinned: flags & f::PINNED != 0,
            at_default: flags & f::AT_DEFAULTS != 0,
            edges,
        })
    }

    /// The `FramePosition.flags` this record restores to. Visibility is the
    /// pref layer's, not the frame's, so it is not mapped.
    pub const fn frame_position_flags(&self) -> u32 {
        use frame_flags as f;
        let h = match self.h {
            HAnchor::Left => f::LEFT,
            HAnchor::Right => f::RIGHT,
            HAnchor::Centre => 0,
        };
        let v = match self.v {
            VAnchor::Top => f::TOP,
            VAnchor::Bottom => f::BOTTOM,
            VAnchor::Centre => 0,
        };
        h | v
            | if self.at_default { f::AT_DEFAULTS } else { 0 }
            | if self.pinned { f::PINNED } else { 0 }
    }
}

/// The lock flags, per axis: the nearer edge (a tie goes to left, and to bottom
/// in the client's y-up space); unless `force_edge`, the centre when its
/// distance `|pos + size/2 − screen/2|` is strictly less than the nearer
/// edge's. `pos` is top-left, y down.
pub fn save_anchor(
    pos: [Unit; 2],
    size: [Unit; 2],
    screen: [Unit; 2],
    force_edge: bool,
) -> (HAnchor, VAnchor) {
    let x = axis_anchor(pos[0], size[0], screen[0], force_edge);
    let y_up = screen[1] - pos[1] - size[1];
    let y = axis_anchor(y_up, size[1], screen[1], force_edge);
    let h = match x {
        AxisAnchor::Near => HAnchor::Left,
        AxisAnchor::Far => HAnchor::Right,
        AxisAnchor::Centre => HAnchor::Centre,
    };
    let v = match y {
        AxisAnchor::Near => VAnchor::Bottom,
        AxisAnchor::Far => VAnchor::Top,
        AxisAnchor::Centre => VAnchor::Centre,
    };
    (h, v)
}

enum AxisAnchor {
    Near,
    Far,
    Centre,
}

fn axis_anchor(p: Unit, size: Unit, screen: Unit, force_edge: bool) -> AxisAnchor {
    let near = p.abs();
    let far = (p + size - screen).abs();
    let edge = if near <= far {
        AxisAnchor::Near
    } else {
        AxisAnchor::Far
    };
    if force_edge {
        return edge;
    }
    let centre = (p + size * 0.5 - screen * 0.5).abs();
    if near.min(far) <= centre {
        edge
    } else {
        AxisAnchor::Centre
    }
}

/// A saved placement for `rect` (frame units, top-down) on `screen`: the anchor
/// from [`save_anchor`], edges rounded to integer units. Visible, not pinned,
/// not at defaults. The client keeps the edges as unrounded `f32`; Eden's
/// integer edges are its own [`LayoutFile`] format, rounded to the nearest.
pub fn to_placement(rect: Rect, screen: [Unit; 2], force_edge: bool) -> WindowPlacement {
    let (h, v) = save_anchor([rect.x, rect.y], [rect.w, rect.h], screen, force_edge);
    WindowPlacement {
        h,
        v,
        visible: true,
        pinned: false,
        at_default: false,
        edges: edges_for(rect, screen, h, v),
    }
}

/// A plain drop (caption drag or grip resize) of a window that already has a
/// saved record: **the anchors are kept** and only the edges are recomputed.
/// Visible and pinned carry over; the result is no longer at defaults.
pub fn keep_anchor(rect: Rect, screen: [Unit; 2], prev: &WindowPlacement) -> WindowPlacement {
    WindowPlacement {
        at_default: false,
        edges: edges_for(rect, screen, prev.h, prev.v),
        ..*prev
    }
}

fn edges_for(rect: Rect, screen: [Unit; 2], h: HAnchor, v: VAnchor) -> [i32; 4] {
    let [w, hh] = screen;
    let (e0, e2) = match h {
        HAnchor::Left => (rect.x, rect.right()),
        HAnchor::Right => (w - rect.x, w - rect.right()),
        HAnchor::Centre => (w * 0.5 - rect.x, rect.right() - w * 0.5),
    };
    let (e1, e3) = match v {
        VAnchor::Top => (rect.y, rect.bottom()),
        VAnchor::Bottom => (hh - rect.y, hh - rect.bottom()),
        VAnchor::Centre => (hh * 0.5 - rect.y, rect.bottom() - hh * 0.5),
    };
    [edge(e0), edge(e1), edge(e2), edge(e3)]
}

#[allow(clippy::cast_possible_truncation)] // saturating by definition; NaN → 0
fn edge(v: Unit) -> i32 {
    v.round() as i32
}

#[allow(clippy::cast_precision_loss)] // |e| <= EDGE_LIMIT once decoded
fn unit(e: i32) -> Unit {
    e as Unit
}

/// Resolves a saved placement on `screen` (frame units, top-down result).
///
/// The anchored offsets are kept exactly, a centred window stays centred, an
/// inverted span collapses, **position is never clamped**, and size is raised to
/// `min`. A raised size grows from the client's y-up origin, the **left and
/// bottom** edges. The minimum is the frame's own where non-zero, else the
/// form's min size. `at_default` is ignored here: the caller owns the default
/// rect.
pub fn resolve(p: &WindowPlacement, screen: [Unit; 2], min: [Unit; 2]) -> Rect {
    let [w, h] = screen;
    let [e0, e1, e2, e3] = p.edges.map(unit);
    let (x0, x1) = match p.h {
        HAnchor::Left => (e0, e2),
        HAnchor::Right => (w - e0, w - e2),
        HAnchor::Centre => (w * 0.5 - e0, w * 0.5 + e2),
    };
    // y-up: y0 is the bottom edge, y1 the top.
    let (y0, y1) = match p.v {
        VAnchor::Top => (h - e3, h - e1),
        VAnchor::Bottom => (e3, e1),
        VAnchor::Centre => (h * 0.5 - e3, h * 0.5 + e1),
    };
    let (x0, y0) = (x0.min(x1), y0.min(y1));
    let rw = (x1 - x0).max(min[0]);
    let rh = (y1 - y0).max(min[1]);
    Rect {
        x: x0,
        y: h - y0 - rh,
        w: rw,
        h: rh,
    }
}

/// The form's position
/// for a `[GmView-Dialog]` row `spec` written against `design` (1024 × 768),
/// its lock letters as [`frame_flags`] (`LEFT`/`RIGHT`, `TOP`/`BOTTOM`;
/// neither = centre-relative), for a frame of `size` in a parent of
/// `screen`: top-down, parent-relative. `l`: `s.x`; `r`: `W − (D.w − s.x −
/// s.w) − size.w`; none: `W/2 − D.w/2 + s.x + s.w/2 − size.w/2`; y likewise
/// with `t`, `b`. Integer arithmetic: the parent and frame sizes are floored
/// and every halving is floored on its own; the frame keeps its float size.
#[must_use]
pub fn dialog_default(
    spec: Rect,
    flags: u32,
    design: [Unit; 2],
    screen: [Unit; 2],
    size: [Unit; 2],
) -> Rect {
    use frame_flags as f;
    // Floored, then halved and floored.
    let floor = |v: Unit| v.max(0.0).floor();
    let half = |v: Unit| (floor(v) * 0.5).floor();
    let axis = |near: bool, far: bool, s: Unit, s_len: Unit, d: Unit, w: Unit, len: Unit| {
        if near {
            s
        } else if far {
            floor(w) - (d - s - s_len) - floor(len)
        } else {
            half(w) - half(d) + s + half(s_len) - half(len)
        }
    };
    let x = axis(
        flags & f::LEFT != 0,
        flags & f::RIGHT != 0,
        spec.x,
        spec.w,
        design[0],
        screen[0],
        size[0],
    );
    let y = axis(
        flags & f::TOP != 0,
        flags & f::BOTTOM != 0,
        spec.y,
        spec.h,
        design[1],
        screen[1],
        size[1],
    );
    Rect::new(x, y, size[0], size[1])
}

/// The design space every game-view form is written in (`DefSize`).
pub const DIALOG_DESIGN: [Unit; 2] = [1024.0, 768.0];

/// A child frame's placement: the client's `FramePosition`, `{flags, a, b, c, d}` with
/// [`frame_flags`] bits, resolved against the parent's content size on every layout pass.
///
/// The fields keep the client's meaning, in its y-up space: `a`/`c` are the
/// left/right edge offsets, `b`/`d` the bottom/top edge offsets, each measured
/// from the anchored side (or from the centre). [`Self::from_rect`] builds one
/// from a top-down rect, so callers never write y-up numbers by hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramePosition {
    /// [`frame_flags`] `LEFT | RIGHT | BOTTOM | TOP` (both of an axis = stretch,
    /// neither = centred).
    pub flags: u32,
    /// x0 offset.
    pub a: Unit,
    /// y0 (bottom edge) offset.
    pub b: Unit,
    /// x1 offset.
    pub c: Unit,
    /// y1 (top edge) offset.
    pub d: Unit,
}

impl FramePosition {
    /// The record that resolves to `rect` (parent-content-relative, top-down)
    /// in a parent content of `size`, the inverse of [`Self::resolve`].
    #[allow(clippy::many_single_char_names)] // the client's own a, b, c, d
    pub fn from_rect(rect: Rect, size: [Unit; 2], flags: u32) -> Self {
        use frame_flags as f;
        let [w, h] = size;
        let (x0, x1) = (rect.x, rect.right());
        let (a, c) = match (flags & f::LEFT != 0, flags & f::RIGHT != 0) {
            (true, true) => (x0, w - x1),
            (true, false) => (x0, x1),
            (false, true) => (w - x0, w - x1),
            (false, false) => (w * 0.5 - x0, x1 - w * 0.5),
        };
        // y-up edges.
        let (y0, y1) = (h - rect.bottom(), h - rect.y);
        let (b, d) = match (flags & f::BOTTOM != 0, flags & f::TOP != 0) {
            (true, true) => (y0, h - y1),
            (true, false) => (y0, y1),
            (false, true) => (h - y0, h - y1),
            (false, false) => (h * 0.5 - y0, y1 - h * 0.5),
        };
        Self { flags, a, b, c, d }
    }

    /// As the client resolves it: left `x0 = a, x1 = c`; right `W − a, W − c`;
    /// stretch `a, max(a, W − c)`; centre `W/2 − a, W/2 + c`; y likewise with
    /// bottom, top, stretch, centre; then an inverted span collapses onto its
    /// far edge. The result is top-down, parent-content-relative. No minimum
    /// here: that is a later step.
    pub fn resolve(&self, size: [Unit; 2]) -> Rect {
        use frame_flags as f;
        let [w, h] = size;
        let (mut x0, x1) = match (self.flags & f::LEFT != 0, self.flags & f::RIGHT != 0) {
            (true, true) => (self.a, self.a.max(w - self.c)),
            (true, false) => (self.a, self.c),
            (false, true) => (w - self.a, w - self.c),
            (false, false) => (w * 0.5 - self.a, w * 0.5 + self.c),
        };
        let (mut y0, y1) = match (self.flags & f::BOTTOM != 0, self.flags & f::TOP != 0) {
            (true, true) => (self.b, self.b.max(h - self.d)),
            (true, false) => (self.b, self.d),
            (false, true) => (h - self.b, h - self.d),
            (false, false) => (h * 0.5 - self.b, h * 0.5 + self.d),
        };
        if x1 < x0 {
            x0 = x1;
        }
        if y1 < y0 {
            y0 = y1;
        }
        Rect {
            x: x0,
            y: h - y1,
            w: x1 - x0,
            h: y1 - y0,
        }
    }
}

/// Where a resizable window can be grabbed to resize it (a
/// toggle). The hit regions are `tree`'s `grip_regions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResizeMode {
    /// The client's one grip: a 28 × 24 box in the frame's bottom-right
    /// corner.
    #[default]
    Client,
    /// The client's box PLUS edge and corner bands on the skin's visible
    /// border (an Eden divergence, fitted to the art; assumed geometry).
    Edges,
}

/// Eden's local layout file: one row per window key, plus the
/// resize mode. A file without a `resize` line (the format before
/// the resize mode) loads as [`ResizeMode::Client`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutFile {
    /// The rows.
    pub rows: BTreeMap<WindowKey, WindowPlacement>,
    /// The resize mode.
    pub resize_mode: ResizeMode,
    /// A table's dragged column widths, units, by
    /// `(window key, column id)` (`super::widgets::table_columns`; `ImGui`'s
    /// `imgui.ini` `[Table]` rows). A line `c <key hex> <id hex> <width>`.
    pub columns: BTreeMap<(WindowKey, u32), u32>,
}

/// The widest saved column width, units.
pub const COLUMN_LIMIT: u32 = 4096;

/// Why a layout file was refused. Carries a line number only, never file text.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum LayoutError {
    /// A line that is not `w <key> <flags> <e0> <e1> <e2> <e3>`, a repeated key,
    /// or a bad header.
    Malformed(usize),
    /// A value outside its bound.
    Range(usize),
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(l) => write!(f, "line {l}: malformed"),
            Self::Range(l) => write!(f, "line {l}: value out of range"),
        }
    }
}

impl std::error::Error for LayoutError {}

const HEADER: &str = "eden-ui-layout 1";

impl LayoutFile {
    /// One line per window: `w <key hex> <PrefWindow flags hex> <e0> <e1> <e2> <e3>`,
    /// after the header. Keys only, never a name.
    pub fn encode(&self) -> String {
        let mut text = String::from(HEADER);
        text.push('\n');
        text.push_str(match self.resize_mode {
            ResizeMode::Client => "resize client\n",
            ResizeMode::Edges => "resize edges\n",
        });
        for (key, row) in &self.rows {
            let [e0, e1, e2, e3] = row.edges;
            // Writing to a String cannot fail.
            let _ = writeln!(
                text,
                "w {:04x} {:02x} {e0} {e1} {e2} {e3}",
                key.0,
                row.pref_flags()
            );
        }
        for (&(key, id), width) in &self.columns {
            // Writing to a String cannot fail.
            let _ = writeln!(text, "c {:04x} {id:08x} {width}", key.0);
        }
        text
    }

    /// Parses [`Self::encode`]'s output. Untrusted: bounded values, no screen
    /// clamp. Blank lines and `#` comments are skipped. At most one
    /// `resize client|edges` line; none means [`ResizeMode::Client`].
    ///
    /// # Errors
    /// [`LayoutError`] with the 1-based line number.
    pub fn decode(text: &str) -> Result<Self, LayoutError> {
        let mut out = Self::default();
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i.saturating_add(1), l.trim()));
        let Some((_, first)) = lines.by_ref().find(|(_, l)| !l.is_empty()) else {
            return Ok(out);
        };
        if first != HEADER {
            return Err(LayoutError::Malformed(1));
        }
        let mut seen_resize = false;
        for (n, line) in lines {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut f = line.split_ascii_whitespace();
            match f.next() {
                Some("w") => {}
                Some("c") => {
                    let (key, id, width) = column_line(&mut f).ok_or(LayoutError::Malformed(n))?;
                    if !(1..=COLUMN_LIMIT).contains(&width) {
                        return Err(LayoutError::Range(n));
                    }
                    if out.columns.insert((key, id), width).is_some() {
                        return Err(LayoutError::Malformed(n));
                    }
                    continue;
                }
                Some("resize") => {
                    let mode = match (f.next(), f.next()) {
                        (Some("client"), None) => ResizeMode::Client,
                        (Some("edges"), None) => ResizeMode::Edges,
                        _ => return Err(LayoutError::Malformed(n)),
                    };
                    if seen_resize {
                        return Err(LayoutError::Malformed(n));
                    }
                    seen_resize = true;
                    out.resize_mode = mode;
                    continue;
                }
                _ => return Err(LayoutError::Malformed(n)),
            }
            let key = f.next().ok_or(LayoutError::Malformed(n))?;
            let key = u16::from_str_radix(key, 16).map_err(|_| LayoutError::Malformed(n))?;
            let flags = f.next().ok_or(LayoutError::Malformed(n))?;
            let flags = u32::from_str_radix(flags, 16).map_err(|_| LayoutError::Malformed(n))?;
            let mut edges = [0_i32; 4];
            for e in &mut edges {
                let v: i32 = f
                    .next()
                    .ok_or(LayoutError::Malformed(n))?
                    .parse()
                    .map_err(|_| LayoutError::Malformed(n))?;
                if !(-EDGE_LIMIT..=EDGE_LIMIT).contains(&v) {
                    return Err(LayoutError::Range(n));
                }
                *e = v;
            }
            if f.next().is_some() {
                return Err(LayoutError::Malformed(n));
            }
            let p = WindowPlacement::from_pref_flags(flags, edges).ok_or(LayoutError::Range(n))?;
            if out.rows.insert(WindowKey(key), p).is_some() {
                return Err(LayoutError::Malformed(n));
            }
        }
        Ok(out)
    }
}

/// A `c` line's `<key hex> <id hex> <width>`, and
/// nothing after.
fn column_line<'a>(f: &mut impl Iterator<Item = &'a str>) -> Option<(WindowKey, u32, u32)> {
    let key = u16::from_str_radix(f.next()?, 16).ok()?;
    let id = u32::from_str_radix(f.next()?, 16).ok()?;
    let width = f.next()?.parse().ok()?;
    f.next().is_none().then_some((WindowKey(key), id, width))
}

/// The HUD pieces' preference-window id rows in normal play, for
/// [`Tree::set_hud_key`](super::Tree::set_hud_key). The chat's is
/// [`super::chat::PREF_WINDOW`] (a window, `0x04`).
pub mod hud {
    use super::WindowKey;

    /// `NpcDialogue1` (code `0x69`).
    pub const NPC_DIALOGUE_1: WindowKey = WindowKey(0x00);
    /// `NpcDialogue2` (`0x6a`).
    pub const NPC_DIALOGUE_2: WindowKey = WindowKey(0x01);
    /// `Blurb` (`0x6b`).
    pub const BLURB: WindowKey = WindowKey(0x02);
    /// `Bundle` (`0x0b`).
    pub const BUNDLE: WindowKey = WindowKey(0x03);
    /// `StClock` (`0x10`).
    pub const ST_CLOCK: WindowKey = WindowKey(0x06);
    /// `Compass` (`0x0e`).
    pub const COMPASS: WindowKey = WindowKey(0x07);
    /// `DamageMonitor` (`0x0f`).
    pub const DAMAGE_MONITOR: WindowKey = WindowKey(0x08);
    /// `District` (`0x4e`).
    pub const DISTRICT: WindowKey = WindowKey(0x0a);
    /// `DnStat` (`0x4f`).
    pub const DN_STAT: WindowKey = WindowKey(0x0b);
    /// `Effects` (`0x4d`).
    pub const EFFECTS: WindowKey = WindowKey(0x0c);
    /// `Hint` (`0x6c`).
    pub const HINT: WindowKey = WindowKey(0x0d);
    /// `InputGuide` (`0x52`).
    pub const INPUT_GUIDE: WindowKey = WindowKey(0x0e);
    /// `MissionProgress` (`0x5a`).
    pub const MISSION_PROGRESS: WindowKey = WindowKey(0x0f);
    /// `MissionStatus` (`0x5b`).
    pub const MISSION_STATUS: WindowKey = WindowKey(0x10);
    /// `NotifyText` (`0x6d`).
    pub const NOTIFY_TEXT: WindowKey = WindowKey(0x12);
    /// `SkillBar` (`0x72`).
    pub const SKILL_BAR: WindowKey = WindowKey(0x17);
    /// `SkillMonitor` (`0x73`).
    pub const SKILL_MONITOR: WindowKey = WindowKey(0x18);
    /// `SkillUpkeep` (`0x74`).
    pub const SKILL_UPKEEP: WindowKey = WindowKey(0x1a);
    /// `SkillWarmup` (`0x75`).
    pub const SKILL_WARMUP: WindowKey = WindowKey(0x1b);
    /// `StartMenuBar` (`0x7b`).
    pub const START_MENU_BAR: WindowKey = WindowKey(0x1d);
    /// `StatEnergy` (`0x79`).
    pub const STAT_ENERGY: WindowKey = WindowKey(0x1f);
    /// `LevelProgress` (`0x55`).
    pub const LEVEL_PROGRESS: WindowKey = WindowKey(0x20);
    /// `StatHealth` (`0x7a`).
    pub const STAT_HEALTH: WindowKey = WindowKey(0x21);
    /// `Target` (`0x7c`).
    pub const TARGET: WindowKey = WindowKey(0x22);
    /// `TaskTracker` (`0x7d`).
    pub const TASK_TRACKER: WindowKey = WindowKey(0x24);
    /// `BtnTrade` (`0x7e`).
    pub const BTN_TRADE: WindowKey = WindowKey(0x25);
    /// `WeaponBar` (`0x7f`).
    pub const WEAPON_BAR: WindowKey = WindowKey(0x26);

    /// Observer mode's own slots: each piece's row while observing.
    pub mod observer {
        use super::WindowKey;

        /// `DamageMonitor`.
        pub const DAMAGE_MONITOR: WindowKey = WindowKey(0x09);
        /// `MissionStatus`.
        pub const MISSION_STATUS: WindowKey = WindowKey(0x11);
        /// `ObserveAuto` (code `0x61`, observer only).
        pub const OBSERVE_AUTO: WindowKey = WindowKey(0x13);
        /// `ObservedPartiesHud` (code `0x63`, observer only).
        pub const OBSERVED_PARTIES: WindowKey = WindowKey(0x14);
        /// `SkillMonitor`.
        pub const SKILL_MONITOR: WindowKey = WindowKey(0x19);
        /// `SkillWarmup`.
        pub const SKILL_WARMUP: WindowKey = WindowKey(0x1c);
        /// `StartMenuBar`.
        pub const START_MENU_BAR: WindowKey = WindowKey(0x1e);
        /// `Target`.
        pub const TARGET: WindowKey = WindowKey(0x23);
    }
}

/// The window for an account blob: the preference-window id of `serial` when
/// its location is the account's (only those apply), else `None`. The
/// window-info table is the client's (`eden_client::options::wire::windows`).
#[must_use]
pub fn account_window_of_serial(serial: u32) -> Option<WindowKey> {
    let index = wire::windows()
        .iter()
        .position(|w| u32::from(w.0) == serial)?;
    let key = WindowKey(u16::try_from(index).ok()?);
    is_account_window(key).then_some(key)
}

/// The floating dialogs whose open state the client remembers: opening one
/// sets its row's visible bit, closing it clears the bit (a pref change,
/// saved). Every other dialog's open and close leave the row's bit alone.
pub const REMEMBERED_DIALOGS: [(WindowKey, &str); 20] = [
    (WindowKey(0x37), "AgentCommander0"),
    (WindowKey(0x38), "AgentCommander1"),
    (WindowKey(0x39), "AgentCommander2"),
    (WindowKey(0x62), "AgentCommander3"),
    (WindowKey(0x63), "AgentCommander4"),
    (WindowKey(0x64), "AgentCommander5"),
    (WindowKey(0x65), "AgentCommander6"),
    (WindowKey(0x3a), "Attributes"),
    (WindowKey(0x3c), "DeckBuilder"),
    (WindowKey(0x3e), "Friends"),
    (WindowKey(0x3f), "Guild"),
    (WindowKey(0x41), "HelpGuide"),
    (WindowKey(0x42), "Inventory"),
    (WindowKey(0x44), "InvAggregate"),
    (WindowKey(0x46), "MapWindow"),
    (WindowKey(0x48), "ObserveSelect"),
    (WindowKey(0x61), "PartyMinions"),
    (WindowKey(0x4d), "PartySearch"),
    (WindowKey(0x53), "Quest"),
    (WindowKey(0x55), "ScoreChart"),
];

/// Whether `key` is one of the [`REMEMBERED_DIALOGS`].
#[must_use]
pub fn is_remembered_dialog(key: WindowKey) -> bool {
    REMEMBERED_DIALOGS.iter().any(|&(k, _)| k == key)
}

/// Whether `key` is a client window kept in the account blob (a
/// preference-window id of the account's location).
#[must_use]
pub fn is_account_window(key: WindowKey) -> bool {
    wire::windows()
        .get(usize::from(key.0))
        .is_some_and(|w| w.1 == wire::Location::Acct)
}

/// Whether `key` is a LOCAL window (the window-info location no store
/// keeps).
#[must_use]
pub fn is_local_window(key: WindowKey) -> bool {
    wire::windows()
        .get(usize::from(key.0))
        .is_some_and(|w| w.1 == wire::Location::Local)
}

/// [`layout_from_wire`]'s inverse for an upload: each account window's row
/// as `(serial, PrefWindow.flags, edges)`, its visible bit `visible(key)`
/// (the pref's, which a placement never sets); other rows are left out.
#[must_use]
pub fn wire_from_layout(
    file: &LayoutFile,
    visible: impl Fn(WindowKey) -> bool,
) -> Vec<(u32, u32, [i32; 4])> {
    file.rows
        .iter()
        .filter(|(k, _)| is_account_window(**k))
        .filter_map(|(&k, row)| {
            let serial = u32::from(wire::windows().get(usize::from(k.0))?.0);
            let row = WindowPlacement {
                visible: visible(k),
                ..*row
            };
            Some((serial, row.pref_flags(), row.edges))
        })
        .collect()
}

/// The account blob's `'w'` entries (`serial`, `PrefWindow.flags`, edges)
/// as a layout: each account window's row as setting the window stores it
/// (never at defaults: `0x02` is not transmitted); an unknown serial, a
/// non-account window or a stretch anchor is skipped; a later entry for the
/// same window wins (the client overwrites).
#[must_use]
pub fn layout_from_wire(windows: impl IntoIterator<Item = (u32, u32, [i32; 4])>) -> LayoutFile {
    let mut out = LayoutFile::default();
    for (serial, flags, edges) in windows {
        let Some(key) = account_window_of_serial(serial) else {
            continue;
        };
        let clamp = |e: i32| e.clamp(-EDGE_LIMIT, EDGE_LIMIT);
        if let Some(p) =
            WindowPlacement::from_pref_flags(flags & !pref_flags::AT_DEFAULTS, edges.map(clamp))
        {
            out.rows.insert(key, p);
        }
    }
    out
}

#[cfg(test)]
mod tests;
