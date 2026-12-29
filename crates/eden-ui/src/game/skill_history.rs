//! GWToolbox's Skill Monitor widget's frame (`SkillMonitorWidget::Draw`,
//! `origin/dev`): per party bar a background band, the member's last skills as
//! icons each framed in its outcome's colour, and the cast indicator along the
//! bottom of the member's health bar. The host lays it out
//! (`eden_client::skill_history`); this frame draws what it is given.
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`HistoryView::bands`] | `AddRectFilled(window_x, bar top, window_x + width, bar bottom, background)` per drawn member |
//! | [`HistoryCell`] | `AddImage(GetSkillImage(id))` a bar's height square, then `AddRect(…, GetColor(status), thickness)` |
//! | [`HistoryView::casts`] | `GetBackgroundDrawList()->AddRectFilled(bar left, bar bottom − height, bar left + bar width × share, bar bottom, cast_indicator_color)` |
//!
//! The frame takes no clicks (GWToolbox's window swallows them over its column;
//! here it also spans the bars, which must stay clickable); the icon is the
//! client's skill image with its frame (as the Bonds widget's,
//! `bonds::BondsGrid`); the status frame is drawn inside the icon's square.
//!
//! Source: layout from GWToolbox++ `SkillMonitorWidget.cpp`
//! (`origin/dev`).

use super::skillbar::slot::draw_skill_icon;
use super::{Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, Tree, Unit, skin};

/// One drawn skill, its rect relative to the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryCell {
    /// The icon's square.
    pub rect: Rect,
    /// The skill icon file id (`None`: the empty-skill art).
    pub icon: Option<u32>,
    /// The border cell (1: elite).
    pub border_cell: u32,
    /// The status frame's colour, RGBA.
    pub status: [u8; 4],
}

/// The widget's input for a frame; every rect relative to [`Self::rect`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryView {
    /// The frame's rect: the party bars and the column.
    pub rect: Rect,
    /// The background bands.
    pub bands: Vec<Rect>,
    /// `background`, RGBA.
    pub background: [u8; 4],
    /// The skills.
    pub cells: Vec<HistoryCell>,
    /// `status_border_thickness`, frame units (0: none).
    pub border: Unit,
    /// The cast indicators.
    pub casts: Vec<Rect>,
    /// `cast_indicator_color`, RGBA.
    pub cast_colour: [u8; 4],
}

#[derive(Debug, Default)]
struct HistoryFrame {
    view: HistoryView,
}

/// `rect`'s edges `t` wide, inside it.
fn edges(rect: Rect, t: Unit) -> [Rect; 4] {
    let t = t.min(rect.w / 2.0).min(rect.h / 2.0);
    [
        Rect::new(rect.x, rect.y, rect.w, t),
        Rect::new(rect.x, rect.y + rect.h - t, rect.w, t),
        Rect::new(rect.x, rect.y + t, t, rect.h - 2.0 * t),
        Rect::new(rect.x + rect.w - t, rect.y + t, t, rect.h - 2.0 * t),
    ]
}

impl Control for HistoryFrame {
    fn kind(&self) -> &'static str {
        "skill_history"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let at = |q: Rect| Rect::new(r.x + q.x, r.y + q.y, q.w, q.h);
        let v = &self.view;
        for &b in &v.bands {
            skin::solid(out, at(b), view.scale, v.background);
        }
        for c in &v.cells {
            let rect = at(c.rect);
            draw_skill_icon(c.icon, c.border_cell, rect, [0xff; 4], out, res, view.scale);
            if v.border > 0.0 {
                for e in edges(rect, v.border) {
                    skin::solid(out, e, view.scale, c.status);
                }
            }
        }
        for &b in &v.casts {
            skin::solid(out, at(b), view.scale, v.cast_colour);
        }
    }
}

/// The widget's frame, named `EdenSkillMonitor`.
#[derive(Debug)]
pub struct SkillHistoryWidget {
    /// The frame.
    pub frame: FrameId,
}

impl SkillHistoryWidget {
    /// Opens the widget.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let frame = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 0.0, 0.0),
                Box::new(HistoryFrame::default()),
            ),
        );
        tree.set_identity(frame, None, Some("EdenSkillMonitor"));
        tree.set_mouse_enabled(frame, false);
        Self { frame }
    }

    /// Shows `view`.
    pub fn set(&self, tree: &mut Tree, view: HistoryView) {
        tree.set_rect(self.frame, view.rect);
        if let Some(c) = tree.control_mut::<HistoryFrame>(self.frame) {
            c.view = view;
        }
    }

    /// The view as set (a probe for tests and shots).
    pub fn view(&self, tree: &mut Tree) -> Option<HistoryView> {
        tree.control_mut::<HistoryFrame>(self.frame)
            .map(|c| c.view.clone())
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}
