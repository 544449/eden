//! The client's cast bar, `SkillWarmup` (Game view child `0x75`), drawn with
//! the skill monitor's row widget ([`super::skill_monitor::MonitorFrame`]).
//! The rows are `eden_client::skill_warmup`'s.
//!
//! | Here | Client |
//! |---|---|
//! | [`WarmupWindow::open`] | the `[GmView]` row `0x75`: `412,500 200×0`, no lock, min `0×20` |
//! | [`warmup_height`] | the size query: `h = max(min(w · 0.08, h), 20)` |
//! | the rows | each the window's size, at its origin, the newest on top |
//!
//! The window takes no pointer (the client's skill warmup handles no
//! press).

use super::skill_monitor::{MonitorFrame, RowView};
use super::{FrameId, FrameSpec, Rect, Tree, Unit};

/// The window's default place and width at 1024 × 768 (height from
/// [`warmup_height`]).
pub const DEFAULT_RECT: Rect = Rect::new(412.0, 500.0, 200.0, 0.0);
/// The size query's floor.
pub const MIN_HEIGHT: Unit = 20.0;
/// The size query's aspect.
pub const ASPECT: Unit = 0.08;

/// The skill warmup's size query: the height for a window `w` wide offered
/// `h`.
#[must_use]
pub fn warmup_height(w: Unit, h: Unit) -> Unit {
    (w * ASPECT).min(h).max(MIN_HEIGHT)
}

/// The open cast bar.
#[derive(Debug)]
pub struct WarmupWindow {
    /// The frame.
    pub frame: FrameId,
}

impl WarmupWindow {
    /// Opens the window at its default place.
    #[must_use]
    pub fn open(tree: &mut Tree) -> Self {
        let screen = tree.scale().screen;
        let w = DEFAULT_RECT.w;
        let h = warmup_height(w, DEFAULT_RECT.h);
        let rect = super::layout::dialog_default(
            Rect::new(DEFAULT_RECT.x, DEFAULT_RECT.y, w, h),
            0,
            super::layout::DIALOG_DESIGN,
            screen,
            [w, h],
        );
        let root = tree.root();
        let frame = tree.add(
            root,
            FrameSpec::new(rect, Box::new(MonitorFrame::sized([w, h]))),
        );
        tree.set_identity(frame, Some(0x75), Some("SkillWarmup"));
        // Its saved row, preference-window id `0x1b`.
        tree.set_hud_key(frame, super::layout::hud::SKILL_WARMUP);
        tree.set_mouse_enabled(frame, false);
        Self { frame }
    }

    /// The rows to draw, the oldest first.
    pub fn sync(&self, tree: &mut Tree, rows: &[RowView]) {
        if let Some(m) = tree.control_mut::<MonitorFrame>(self.frame) {
            m.set_rows(rows);
        }
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size query: 200 wide offered 0 high → 20 (the floor); offered
    /// more, `w · 0.08` caps it. Fails when the floor is dropped.
    #[test]
    fn the_cast_bar_is_twenty_high() {
        assert_eq!(warmup_height(200.0, 0.0), 20.0);
        assert_eq!(warmup_height(400.0, 100.0), 32.0);
        assert_eq!(warmup_height(400.0, 25.0), 25.0);
    }
}
