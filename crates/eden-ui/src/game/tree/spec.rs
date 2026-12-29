//! A frame's spec and the window-chrome constants: the nonclient, the grip and edge
//! sizes, the drag and double-click thresholds, anchoring and keeping a window in view.

use super::{
    super::{
        layout::WindowKey,
        scale::{Rect, Unit},
        window_styles::WindowKind,
    },
    control::Control,
};

/// Frame chrome the TREE handles generically (the nonclient). Made only by
/// [`Self::new`]: a window's resizable axes come from its [`WindowKind`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nonclient {
    /// The caption (move) area, frame-local. A width `<= 0` spans the frame's
    /// current width, so the caption follows a resize.
    pub caption: Rect,
    /// What the window is.
    pub kind: WindowKind,
    /// Resizable in x, in y: the kind's axes, none while the tree turns the
    /// grips off.
    pub(in crate::game::tree) resizable: [bool; 2],
    /// Minimum size, frame units.
    pub min: [Unit; 2],
    /// Maximum size a grip drag stops at, frame units (unbounded unless
    /// [`Self::with_max`] sets it).
    pub max: [Unit; 2],
}

impl Nonclient {
    /// A window of `kind` with a `caption` and a `min` size.
    #[must_use]
    pub fn new(caption: Rect, kind: WindowKind, min: [Unit; 2]) -> Self {
        Self {
            caption,
            kind,
            resizable: kind.axes(),
            min,
            max: [Unit::INFINITY; 2],
        }
    }

    /// The same with a maximum size (the frame's max size).
    #[must_use]
    pub const fn with_max(mut self, max: [Unit; 2]) -> Self {
        self.max = max;
        self
    }

    /// Resizable in x, in y.
    #[must_use]
    pub const fn resizable(&self) -> [bool; 2] {
        self.resizable
    }
}

/// Everything [`Tree::add`](super::Tree::add) needs.
#[derive(Debug)]
pub struct FrameSpec {
    /// Parent-relative rect, frame units. For a window, its default placement.
    pub rect: Rect,
    /// The control.
    pub control: Box<dyn Control>,
    /// Enabled.
    pub enabled: bool,
    /// Caption and grips, for a movable window.
    pub nonclient: Option<Nonclient>,
    /// The window's placement key, for a saved window.
    pub window: Option<WindowKey>,
    /// Modal: see [`STYLE_MODAL`] and
    /// [`Tree::modal`](super::Tree::modal).
    pub modal: bool,
}

/// The style bit that makes a frame modal.
pub const STYLE_MODAL: u32 = 0x10;

impl FrameSpec {
    /// An enabled plain frame.
    pub fn new(rect: Rect, control: Box<dyn Control>) -> Self {
        Self {
            rect,
            control,
            enabled: true,
            nonclient: None,
            window: None,
            modal: false,
        }
    }
}

/// The client's one resize grip: a box this size (width, height; frame units,
/// so it scales with the UI) in the bottom-right corner of the frame rect,
/// inside it. No edge grips, no other corners, and nothing in the skin overhang
/// is hittable.
pub const GRIP_SIZE: [Unit; 2] = [28.0, 24.0];

/// [`ResizeMode::Edges`](crate::game::layout::ResizeMode::Edges) only (an Eden divergence): where
/// the dialog skin's VISIBLE border line lies, `[left, top, right, bottom]` in frame units measured
/// INTO the frame rect (negative = outside). In the decoded art the 128 × 128 bodies `134711` /
/// `293020` draw their bright border 9 texels in from the left and right skin edges and at rows
/// 114–117, and the title strip `134731` draws its top line at row 11. With 1 texel = 1 frame unit
/// in the margins and the skin = the frame rect grown 3/12/3/5, that is 6.5 inside and 0.5 above
/// the top. Fitted to the art.
pub const EDGE_BORDER: [Unit; 4] = [6.5, -0.5, 6.5, 6.5];

/// [`ResizeMode::Edges`](crate::game::layout::ResizeMode::Edges): each band reaches this far either
/// side of the [`EDGE_BORDER`] line, and outward to [`EDGE_OVERHANG`].
pub const EDGE_HALF_WIDTH: Unit = 4.0;

/// [`ResizeMode::Edges`](crate::game::layout::ResizeMode::Edges): how far the bands reach OUTSIDE
/// the frame rect, `[left, top, right, bottom]`: the skin edge on the sides and bottom, and the top
/// band's half-width above the top line (the title strip stays caption).
pub const EDGE_OVERHANG: [Unit; 4] = [3.0, 4.5, 3.0, 5.0];

/// [`ResizeMode::Edges`](crate::game::layout::ResizeMode::Edges): how far along an edge from the
/// border-line corner a corner band reaches.
pub const EDGE_CORNER: Unit = 20.0;

/// `dx² + dy²` must exceed this before a move or resize starts (4 units).
pub const DRAG_THRESHOLD_SQ: Unit = 16.0;

/// Eden's divergence: a top-level window is kept inside
/// the root on a caption drag and on a re-scale or window resize
/// ([`keep_in_view`]). The client has none (only the
/// cursor is clamped). Also whenever a window is placed (opened, restored, a
/// layout file adopted), its saved row left as it is. `false` restores the
/// client's behaviour.
pub const KEEP_WINDOWS_IN_VIEW: bool = true;

/// A rect of `size` placed against `at`'s anchored edges
/// ([`frame_flags`](super::super::layout::frame_flags)): the left (top) edge kept for
/// `LEFT` (`TOP`), the right (bottom) for `RIGHT` (`BOTTOM`) alone, else the
/// centre.
pub(super) fn anchored_at(flags: u32, at: Rect, size: [Unit; 2]) -> Rect {
    use super::super::layout::frame_flags as f;
    let axis = |near: bool, far: bool, pos: Unit, len: Unit, own: Unit| {
        if near {
            pos
        } else if far {
            pos + len - own
        } else {
            pos + (len - own) * 0.5
        }
    };
    Rect::new(
        axis(
            flags & f::LEFT != 0,
            flags & f::RIGHT != 0,
            at.x,
            at.w,
            size[0],
        ),
        axis(
            flags & f::TOP != 0,
            flags & f::BOTTOM != 0,
            at.y,
            at.h,
            size[1],
        ),
        size[0],
        size[1],
    )
}

/// `rect` moved inside `screen` ([`KEEP_WINDOWS_IN_VIEW`]); an axis that
/// does not fit pins the window's left or top edge to 0, so its caption
/// stays on screen.
#[must_use]
pub fn keep_in_view(rect: Rect, screen: [Unit; 2]) -> Rect {
    keep_in(rect, Rect::new(0.0, 0.0, screen[0], screen[1]))
}

/// `rect` moved inside `area`; an axis that does not fit pins the window's
/// left or top edge to the area's, so its caption stays in it.
#[must_use]
pub fn keep_in(rect: Rect, area: Rect) -> Rect {
    let fit = |pos: Unit, size: Unit, start: Unit, room: Unit| {
        if size >= room {
            start
        } else {
            pos.clamp(start, start + room - size)
        }
    };
    Rect::new(
        fit(rect.x, rect.w, area.x, area.w),
        fit(rect.y, rect.h, area.y, area.h),
        rect.w,
        rect.h,
    )
}

/// A resize never makes a side shorter than this, before the minimum.
pub const SIZE_FLOOR: Unit = 10.0;

/// A second press of the same button within this many seconds of the first
/// is a double click. The client lets the OS decide: this is Windows' default.
/// **Not reproduced**: the OS setting.
pub const DOUBLE_CLICK_TIME: f64 = 0.5;

/// … and within this many DEVICE pixels of it on each axis (Windows'
/// default `SM_CXDOUBLECLK` / `SM_CYDOUBLECLK` 4, centred). **Not reproduced**:
/// the OS setting.
#[cfg(not(target_os = "android"))]
pub const DOUBLE_CLICK_SLOP: f32 = 2.0;
/// Android: a finger's second tap lands within ~15 dp, not 2 px.
#[cfg(target_os = "android")]
pub const DOUBLE_CLICK_SLOP: f32 = 40.0;
