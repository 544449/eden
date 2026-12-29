//! The skill tome window
//! (the rules are `eden_client::skills_window::tome`'s).
//!
//! - [`SkillTomeWindow::open`]: a floating window (`SkillTome`, default `272,128 480×640 b`,
//!   min `250×350`) titled with the tome's coded name: Learn `0xe58b`, Cancel `0x18`, the skill
//!   list, the help `0xe58c`.
//! - [`tome_layout`]: Cancel then Learn from the bottom right (at least 100 wide); the help at
//!   the top; half a text line off the top and the bottom; the list in the rest.
//! - the list: as the unlock page's: the title (style 8) 4 down, the bordered view 2 under it,
//!   one `SkillEntry` per row.
//!
//! Eden's divergences: the list keeps its rows in the host's order, without the
//! list's groups, sort or view buttons (as the unlock page's); a known row
//! draws as any other.

use eden_client::skills_window::tome::text;
use eden_client::ui_strings::StringKey;

use super::super::measure::{Measure, label_size};
use super::super::strings::TextSlot;
use super::super::text::LabelText;
use super::super::widgets::window_frame::{Window, client_border};
use super::super::{FrameId, Notify, Rect, Resources, TextSource, Tree, Unit, widgets::button};
use super::skill_list::{HEADER_STYLE, SkillList};
use super::unlock_skill::RowView;
use super::{WINDOW_STYLE, button, label, open_dialog};

/// The window's default place and size at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(272.0, 128.0, 480.0, 640.0);
/// Its lock (`b`: bottom-relative).
pub const DEFAULT_LOCK: u32 = super::super::layout::frame_flags::BOTTOM;
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [250.0, 350.0];
/// The buttons' least width.
pub const BUTTON_W: Unit = 100.0;

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillTomeView {
    /// The tome's coded name.
    pub title: StringKey,
    /// The list's title.
    pub list_title: StringKey,
    /// The rows.
    pub rows: Vec<RowView>,
    /// Learn is enabled.
    pub learn_enabled: bool,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillTomeNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// A row picked: its skill.
    Row(u32),
    /// Learn clicked while enabled.
    Learn,
    /// Cancel or the close box.
    Cancel,
}

/// The window's rects in its body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TomeRects {
    /// The help.
    pub help: Rect,
    /// The list (its title and bordered view).
    pub list: Rect,
    /// Learn.
    pub learn: Rect,
    /// Cancel.
    pub cancel: Rect,
}

/// The window's layout in `body`: the help `help_h` tall, the default text
/// `line`, the buttons `button_h` tall.
#[must_use]
pub fn tome_layout(body: Rect, help_h: Unit, line: Unit, button_h: Unit) -> TomeRects {
    let bottom = body.y + body.h - button_h;
    let cancel = Rect::new(body.x + body.w - BUTTON_W, bottom, BUTTON_W, button_h);
    let learn = Rect::new(cancel.x - BUTTON_W, bottom, BUTTON_W, button_h);
    let help = Rect::new(body.x, body.y, body.w, help_h);
    let top = body.y + help_h + line * 0.5;
    let end = bottom - line * 0.5;
    let list = Rect::new(body.x, top, body.w, (end - top).max(0.0));
    TomeRects {
        help,
        list,
        learn,
        cancel,
    }
}

/// The open window.
#[derive(Debug)]
pub struct SkillTomeWindow {
    /// The window.
    pub window: FrameId,
    help: FrameId,
    skills: SkillList,
    learn: FrameId,
    cancel: FrameId,
    help_h: Option<Unit>,
    /// The size the page was laid out at.
    laid: super::super::window_styles::LaidSize,
}

impl SkillTomeWindow {
    /// The list row under the pointer and its skill, for the row's
    /// skill tip.
    #[must_use]
    pub fn hovered_skill(&self, tree: &Tree) -> Option<(eden_client::skill::SkillId, FrameId)> {
        self.skills.hovered_skill(tree)
    }

    /// Opens the window at its default place.
    #[must_use]
    pub fn open(tree: &mut Tree, view: &SkillTomeView) -> Self {
        let window = open_dialog(
            tree,
            Window::new(
                LabelText::Client(TextSlot::new(view.title)),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            ),
            (DEFAULT_RECT, MIN_SIZE),
            DEFAULT_LOCK,
            super::super::window_styles::skill_tome(),
            (Some(0x41), "SkillTome"),
        );
        // Its saved window row.
        tree.anchor_window(window, super::super::layout::WindowKey(0x58), DEFAULT_LOCK);
        let learn = button(tree, window, text::LEARN);
        tree.set_identity(learn, Some(0), None);
        let cancel = button(tree, window, text::CANCEL);
        tree.set_identity(cancel, Some(1), None);
        let skills = SkillList::open(tree, window, view.list_title, 2);
        let help = label(tree, window, StringKey::Id(text::HELP), 0);
        tree.set_identity(help, Some(3), None);
        let mut out = Self {
            laid: super::super::window_styles::LaidSize::default(),
            window,
            help,
            skills,
            learn,
            cancel,
            help_h: None,
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view` and lays the window out.
    pub fn update(&mut self, tree: &mut Tree, view: &SkillTomeView) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_key(view.title);
        }
        self.skills.update(tree, view.list_title, &view.rows);
        tree.set_enabled(self.learn, view.learn_enabled);
        self.layout(tree);
    }

    /// The help's wrapped height, then the layout (each frame).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        // A grip drag lays the page out again.
        if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
        let scale = *tree.scale();
        let Some(body) = self.body(tree) else {
            return;
        };
        let help = LabelText::client(text::HELP);
        let h = label_size(res, &scale, &help, &[], Measure::wrapped(u32::MAX, body.w))
            .map(|s| s[1])
            .filter(|&h| h > 0.0);
        if h.is_some() && h != self.help_h {
            self.help_h = h;
            self.layout(tree);
        }
    }

    fn body(&self, tree: &Tree) -> Option<Rect> {
        let frame = tree.rect(self.window)?;
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        Some(Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        ))
    }

    fn layout(&self, tree: &mut Tree) {
        self.laid.note(tree, self.window);
        let Some(body) = self.body(tree) else {
            return;
        };
        let scale = *tree.scale();
        let line = super::super::screens::char_select::text_height(u32::MAX, &scale);
        let title_h = super::super::screens::char_select::text_height(HEADER_STYLE, &scale);
        let button_h = button::native_height(&scale);
        let r = tome_layout(body, self.help_h.unwrap_or(line), line, button_h);
        tree.set_rect(self.help, r.help);
        tree.set_rect(self.learn, r.learn);
        tree.set_rect(self.cancel, r.cancel);
        self.skills.layout(tree, r.list, title_h);
    }

    /// Learn (a probe).
    #[must_use]
    pub const fn learn_button(&self) -> FrameId {
        self.learn
    }

    /// The row frames (a probe).
    #[must_use]
    pub fn row_frames(&self) -> &[FrameId] {
        &self.skills.rows
    }

    /// A notify from the tree.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> SkillTomeNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => SkillTomeNotify::Cancel,
            Notify::Activated(id) if id == self.cancel => SkillTomeNotify::Cancel,
            Notify::Activated(id) if id == self.learn => {
                if tree.is_enabled(id) {
                    SkillTomeNotify::Learn
                } else {
                    SkillTomeNotify::Consumed
                }
            }
            Notify::Activated(id) => self
                .skills
                .picked(tree, id)
                .map_or(SkillTomeNotify::Pass(n), SkillTomeNotify::Row),
            _ => SkillTomeNotify::Pass(n),
        }
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window: Cancel then Learn at the bottom right, 100 wide;
    /// the help at the top; the list between, half a line off each. Fails
    /// without the half line off the bottom.
    #[test]
    fn the_tome_lays_out_as_the_client() {
        let r = tome_layout(Rect::new(0.0, 0.0, 400.0, 500.0), 30.0, 16.0, 24.0);
        assert_eq!(r.cancel, Rect::new(300.0, 476.0, 100.0, 24.0));
        assert_eq!(r.learn, Rect::new(200.0, 476.0, 100.0, 24.0));
        assert_eq!(r.help, Rect::new(0.0, 0.0, 400.0, 30.0));
        assert_eq!(r.list, Rect::new(0.0, 38.0, 400.0, 430.0));
    }

    /// The `b` lock: on an 800-high screen the window keeps its bottom gap (0),
    /// so it sits at 800 − 640 = 160 (centre-relative: 144). Fails when the
    /// lock is not passed.
    #[test]
    fn the_tome_opens_bottom_locked() {
        let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
        let view = SkillTomeView {
            title: StringKey::Id(0),
            list_title: StringKey::Id(0),
            rows: Vec::new(),
            learn_enabled: false,
        };
        let w = SkillTomeWindow::open(&mut tree, &view);
        let r = tree.rect(w.window).expect("open");
        assert_eq!(r.y, 160.0);
    }
}
