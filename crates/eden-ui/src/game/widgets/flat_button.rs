//! The button without the game skin: a plain
//! quad ([`FlatButton`]).

use super::button::{ButtonState, draw_label};
use crate::game::skin;
use crate::game::text::{LabelText, LayoutFlags};
use crate::game::{
    Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, TextSource, Unit,
};

/// The plain quad's colours: checked or pushed, else under the mouse,
/// else idle.
pub const FLAT_QUAD: [[u8; 4]; 3] = [
    [0x80, 0x80, 0xff, 0xff],
    [0x80, 0x80, 0x80, 0xff],
    [0x40, 0x40, 0x40, 0xff],
];
/// The quad's inset from the frame rect (a 1-unit inset).
pub const FLAT_INSET: Unit = 1.0;
/// An unskinned button's label layout: left and centred vertically, over the
/// whole frame (no client border without `0x40000`).
pub const FLAT_LABEL_FLAGS: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE);

/// The button without the game skin: it draws
/// [`FLAT_QUAD`] and still the label (white, `0xffa0a0a0` disabled). As a radio
/// button a click checks it and notifies; unchecking the siblings is the
/// parent's projection here.
#[derive(Debug)]
pub struct FlatButton {
    label: LabelText,
    source: TextSource,
    checked: bool,
    state: ButtonState,
}

impl FlatButton {
    /// A flat button with an authored label or a client string.
    pub fn new(label: impl Into<LabelText>, source: TextSource) -> Self {
        Self {
            label: label.into(),
            source,
            checked: false,
            state: ButtonState::default(),
        }
    }

    /// Whether it is checked (the button check).
    pub fn checked(&self) -> bool {
        self.checked
    }

    /// Checks or unchecks it.
    pub fn set_checked(&mut self, checked: bool) {
        self.checked = checked;
    }

    /// The quad's colour: checked or pushed, hovered, idle.
    pub fn quad_colour(&self, hovered: bool) -> [u8; 4] {
        if self.checked || self.state.down() {
            FLAT_QUAD[0]
        } else if hovered {
            FLAT_QUAD[1]
        } else {
            FLAT_QUAD[2]
        }
    }
}

impl Control for FlatButton {
    fn kind(&self) -> &'static str {
        "flat_button"
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let quad = Rect {
            x: r.x + FLAT_INSET,
            y: r.y + FLAT_INSET,
            w: (r.w - 2.0 * FLAT_INSET).max(0.0),
            h: (r.h - 2.0 * FLAT_INSET).max(0.0),
        };
        skin::solid(out, quad, view.scale, self.quad_colour(view.hovered));
        draw_label(out, res, view, &self.label, r, FLAT_LABEL_FLAGS);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !self.state.on(ev, view.enabled) {
            return None;
        }
        self.checked = true;
        Some(Notify::Activated(view.id))
    }
}
