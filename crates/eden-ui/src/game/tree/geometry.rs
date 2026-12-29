//! The tree's frame geometry: the clips a frame hands its children, a frame
//! name's hash, the cursor target of an element, the client and caption rects,
//! and the resize grips and customize handles with the resize they drive.

use super::{
    CursorKind, CursorTarget, Element, Node, Rect, ResizeMode, Unit, spec::EDGE_BORDER,
    spec::EDGE_CORNER, spec::EDGE_HALF_WIDTH, spec::EDGE_OVERHANG, spec::GRIP_SIZE,
    spec::SIZE_FLOOR,
};

/// The clip a frame hands its children, drawn and hit alike (windows do not
/// clip): the viewport, which only a clipping frame
/// ([`Control::clips_self`](super::control::Control::clips_self)) narrows, to
/// its CLIENT rect (inset by the border) and its
/// [`Control::child_clip`](super::control::Control::child_clip). Any other
/// frame passes its parent's on, so its children draw and are hit past it (a
/// frame's hit test checks the point against its parent's client clip, never
/// the parent's own rect).
pub(super) fn draw_child_clip(n: &Node, abs: Rect, clip: Rect) -> Rect {
    if n.control.clips_self() {
        clip.intersect(child_clip(n, abs))
            .intersect(client_rect(n, abs))
    } else {
        clip
    }
}

/// A case-insensitive frame name hash (`a..z` fold to `A..Z`), over UTF-16
/// units: the algorithm and 16-entry table of GWCA's `HashWString`
/// (`Source/Hash.cpp`).
pub fn frame_name_hash(name: &str) -> u32 {
    const TABLE: [u32; 16] = [
        0x92b9_a528,
        0x25d4_fc88,
        0xedcb_efb8,
        0x5106_3a80,
        0x9134_1c61,
        0x0261_229d,
        0x726f_48ed,
        0xce1c_088c,
        0x7625_3eb5,
        0x31e3_a0de,
        0xa2aa_d215,
        0xca7d_6d27,
        0xa5f9_8970,
        0x0541_c365,
        0x3c14_ff04,
        0x5056_af4f,
    ];
    let mut state: u32 = 0x325d_1eae;
    let mut h1: u32 = 0xe2c1_5c9d;
    let mut h2: u32 = 0x2170_a28a;
    for unit in name.encode_utf16() {
        if unit == 0 {
            break;
        }
        let c = u32::from(unit);
        let folded = if (0x61..=0x7a).contains(&c) {
            c.wrapping_sub(0x20)
        } else {
            c
        };
        h1 = (h1 << 3) ^ folded;
        let slot = usize::try_from(h1 & 0xf).unwrap_or(0);
        h2 = h2.wrapping_add(TABLE.get(slot).copied().unwrap_or(0));
        state ^= h2.wrapping_add(h1);
    }
    state
}

/// An element as a cursor target; `own` is the frame's cursor for the client area.
pub(super) fn element_target(element: Element, own: Option<CursorKind>) -> CursorTarget {
    match element {
        Element::Client => CursorTarget::Client { own },
        Element::Caption => CursorTarget::Caption,
        Element::Grip { x, y } => CursorTarget::Grip { x, y },
    }
}

/// [`Nonclient::caption`](super::spec::Nonclient::caption) with a width `<= 0` stretched to the
/// frame width. Where a frame's children are placed from: its absolute top-left plus its
/// control's [`Control::child_offset`](super::control::Control::child_offset).
pub(super) fn child_origin(n: &Node, top_left: [Unit; 2]) -> [Unit; 2] {
    let off = n.control.child_offset();
    [top_left[0] + off[0], top_left[1] + off[1]]
}

/// [`FrameView::own_clip`](super::control::FrameView::own_clip): the client rect (`abs` less the
/// content inset) of a frame whose control
/// [`Control::clips_self`](super::control::Control::clips_self).
pub(super) fn own_clip(n: &Node, abs: Rect) -> Option<Rect> {
    n.control.clips_self().then(|| client_rect(n, abs))
}

/// `abs` less the frame's content inset (the client border).
pub(super) fn client_rect(n: &Node, abs: Rect) -> Rect {
    let [left, top, right, bottom] = n.inset;
    Rect::new(
        abs.x + left,
        abs.y + top,
        (abs.w - left - right).max(0.0),
        (abs.h - top - bottom).max(0.0),
    )
}

/// The clip a frame gives its children: its control's
/// [`Control::child_clip`](super::control::Control::child_clip), never outside its own absolute
/// rect.
pub(super) fn child_clip(n: &Node, abs: Rect) -> Rect {
    n.control.child_clip(abs).intersect(abs)
}

pub(super) fn caption_rect(caption: Rect, frame_w: Unit) -> Rect {
    if caption.w <= 0.0 {
        Rect {
            w: frame_w - caption.x,
            ..caption
        }
    } else {
        caption
    }
}

/// The resize grip under `p` (absolute frame units), if any; the first
/// matching region of [`grip_regions`] wins.
pub(super) fn grip_at(
    abs: Rect,
    resizable: [bool; 2],
    mode: ResizeMode,
    p: [Unit; 2],
) -> Option<Element> {
    grip_regions(abs, resizable, mode)
        .into_iter()
        .find(|(r, _)| r.hit(p))
        .map(|(_, e)| e)
}

/// Every grip region of a window at `abs` and the element each one hits as,
/// in precedence order: the ONE code path the hit-test ([`grip_at`]), F6
/// ([`Tree::grip_rects`]) and the cursor all follow.
///
/// - [`ResizeMode::Client`]: the client's ONE grip, a [`GRIP_SIZE`] box in the
///   frame rect's bottom-right corner, on the resizable axes only.
/// - [`ResizeMode::Edges`]: that box first, then corner and edge
///   bands centred on the skin's visible border ([`EDGE_BORDER`] ±
///   [`EDGE_HALF_WIDTH`], out to [`EDGE_OVERHANG`]; corners [`EDGE_CORNER`]
///   along each edge), on the resizable axes only. **Assumed**, fitted to the art.
#[allow(clippy::many_single_char_names)] // l/t/r/b sides, x/y axes
pub(super) fn grip_regions(
    abs: Rect,
    resizable: [bool; 2],
    mode: ResizeMode,
) -> Vec<(Rect, Element)> {
    let x = i8::from(resizable[0]);
    let y = i8::from(resizable[1]);
    if x == 0 && y == 0 {
        return Vec::new();
    }
    let [gw, gh] = GRIP_SIZE;
    let mut out = vec![(
        Rect::new(abs.right() - gw, abs.bottom() - gh, gw, gh),
        Element::Grip { x, y },
    )];
    if mode == ResizeMode::Client {
        return out;
    }
    let span = |a: Unit, b: Unit| (a, (b - a).max(0.0));
    let [ol, ot, or, ob] = EDGE_OVERHANG;
    let [bl, bt, br, bb] = EDGE_BORDER;
    let h = EDGE_HALF_WIDTH;
    // Outer edges, the bands' inner edges, and the corner reach, per side.
    let (l, t, r, b) = (abs.x - ol, abs.y - ot, abs.right() + or, abs.bottom() + ob);
    let (li, ti, ri, bi) = (
        abs.x + bl + h,
        abs.y + bt + h,
        abs.right() - br - h,
        abs.bottom() - bb - h,
    );
    let (lc, tc, rc, bc) = (
        abs.x + bl + EDGE_CORNER,
        abs.y + bt + EDGE_CORNER,
        abs.right() - br - EDGE_CORNER,
        abs.bottom() - bb - EDGE_CORNER,
    );
    let rect = |(x0, w): (Unit, Unit), (y0, hh): (Unit, Unit)| Rect::new(x0, y0, w, hh);
    if x != 0 && y != 0 {
        // Corners: along either edge up to EDGE_CORNER from the border corner.
        for (cx, cy, xs, ys, xb, yb) in [
            (-1, -1, span(l, lc), span(t, tc), span(l, li), span(t, ti)),
            (1, -1, span(rc, r), span(t, tc), span(ri, r), span(t, ti)),
            (-1, 1, span(l, lc), span(bc, b), span(l, li), span(bi, b)),
            (1, 1, span(rc, r), span(bc, b), span(ri, r), span(bi, b)),
        ] {
            let e = Element::Grip { x: cx, y: cy };
            out.push((rect(xs, yb), e));
            out.push((rect(xb, ys), e));
        }
    }
    if x != 0 {
        out.push((rect(span(l, li), span(t, b)), Element::Grip { x: -1, y: 0 }));
        out.push((rect(span(ri, r), span(t, b)), Element::Grip { x: 1, y: 0 }));
    }
    if y != 0 {
        out.push((rect(span(l, r), span(t, ti)), Element::Grip { x: 0, y: -1 }));
        out.push((rect(span(l, r), span(bi, b)), Element::Grip { x: 0, y: 1 }));
    }
    out
}

/// A customize handle's half side: its squares reach this far either side of
/// each corner and edge midpoint, inside and outside the rect.
pub const PLACE_GRIP_HALF: Unit = 4.0;

/// A customize handle's grips: an 8 × 8 square centred on each corner and edge
/// midpoint, in order top-left, top-right, bottom-right, bottom-left, top,
/// right, bottom, left; then the caption anywhere else inside the rect. Both
/// axes always: the handle resizes every window it places.
pub(super) fn place_regions(abs: Rect) -> Vec<(Rect, Element)> {
    let h = PLACE_GRIP_HALF;
    let (x0, y0, x1, y1) = (abs.x, abs.y, abs.right(), abs.bottom());
    let (mx, my) = (f32::midpoint(x0, x1), f32::midpoint(y0, y1));
    [
        (x0, y0, -1, -1),
        (x1, y0, 1, -1),
        (x1, y1, 1, 1),
        (x0, y1, -1, 1),
        (mx, y0, 0, -1),
        (x1, my, 1, 0),
        (mx, y1, 0, 1),
        (x0, my, -1, 0),
    ]
    .into_iter()
    .map(|(cx, cy, x, y)| {
        (
            Rect::new(cx - h, cy - h, 2.0 * h, 2.0 * h),
            Element::Grip { x, y },
        )
    })
    .collect()
}

/// `size = start ± delta`, floored at [`SIZE_FLOOR`], then raised to `min`; a
/// left or top grip keeps the opposite edge.
pub(super) fn resize(
    start: Rect,
    delta: [Unit; 2],
    grip_x: i8,
    grip_y: i8,
    min: [Unit; 2],
) -> Rect {
    let (x, w) = resize_axis(start.x, start.w, delta[0], grip_x, min[0]);
    let (y, h) = resize_axis(start.y, start.h, delta[1], grip_y, min[1]);
    Rect { x, y, w, h }
}

/// `rect` (a grip drag's result) no larger than `max` on each axis; a grip
/// on the left or top edge keeps the right or bottom edge where it is.
pub(super) fn cap_size(rect: Rect, grip_x: i8, grip_y: i8, max: [Unit; 2]) -> Rect {
    let axis = |pos: Unit, len: Unit, grip: i8, max: Unit| {
        if len <= max {
            (pos, len)
        } else if grip < 0 {
            (pos + len - max, max)
        } else {
            (pos, max)
        }
    };
    let (x, w) = axis(rect.x, rect.w, grip_x, max[0]);
    let (y, h) = axis(rect.y, rect.h, grip_y, max[1]);
    Rect { x, y, w, h }
}

/// `rect` (a grip drag's result from `start`) with its edges kept inside
/// `area` (the window's room, `Tree::keep_area`;
/// [`KEEP_WINDOWS_IN_VIEW`](super::spec::KEEP_WINDOWS_IN_VIEW)): an edge
/// that started past it may stay where it started, never go further.
pub(super) fn grip_in_view(rect: Rect, start: Rect, area: Rect) -> Rect {
    let right = rect.right().min(area.right().max(start.right()));
    let bottom = rect.bottom().min(area.bottom().max(start.bottom()));
    let x = rect.x.max(area.x.min(start.x));
    let y = rect.y.max(area.y.min(start.y));
    Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
}

pub(super) fn resize_axis(pos: Unit, len: Unit, delta: Unit, grip: i8, min: Unit) -> (Unit, Unit) {
    let grown = match grip {
        1 => len + delta,
        -1 => len - delta,
        _ => return (pos, len),
    };
    let grown = grown.max(SIZE_FLOOR).max(min);
    if grip < 0 {
        (pos + len - grown, grown)
    } else {
        (pos, grown)
    }
}
