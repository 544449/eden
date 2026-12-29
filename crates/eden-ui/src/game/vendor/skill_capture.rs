//! The Signet of Capture dialog
//! (the skill capture; the rules
//! are `eden_client::skills_window::capture`'s).
//!
//! - [`SkillCaptureWindow::open`]: a floating window (`DlgSkillCapture`, default `337,109
//!   350×550`, min `350×400`): Capture `0x35f`, Cancel `0x360`, the boss list (one item per
//!   boss name), the skill list, the heading `0x35d` (style 8), the message.
//! - [`capture_layout`]: Cancel then Capture from the bottom right (at least 120 wide); from
//!   the top the message, a text line, the heading, the boss list indented 20; a text line; the
//!   list in the rest.
//! - the list: as the tome's: the title (style 8) 4 down, the bordered view 2 under it, one
//!   `SkillEntry` per row.
//!
//! Assumed: the message and heading take the window's width. A known row is drawn as
//! any other.

use eden_client::skills_window::capture::text;
use eden_client::ui_strings::StringKey;

use super::super::measure::{Measure, label_size};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::label::Label;
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::window_frame::{Window, client_border};
use super::super::{FrameId, Notify, Rect, Resources, TextSource, Tree, Unit, widgets::button};
use super::skill_list::{HEADER_STYLE, SkillList, header};
use super::unlock_skill::RowView;
use super::{WINDOW_STYLE, add, button, label, open_dialog};

/// The dialog's default place and size at 1024 × 768 (no lock).
pub const DEFAULT_RECT: Rect = Rect::new(337.0, 109.0, 350.0, 550.0);
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [350.0, 400.0];
/// The buttons' least width.
pub const BUTTON_W: Unit = 120.0;
/// The boss list's left indent.
pub const BOSS_INDENT: Unit = 20.0;
/// The blank string (the caption).
const BLANK: u32 = eden_client::vendor::unlock_skill::text::BLANK;

/// What the dialog shows.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillCaptureView {
    /// The message.
    pub message: u32,
    /// The bosses' coded names.
    pub bosses: Vec<StringKey>,
    /// The list's title.
    pub list_title: StringKey,
    /// The rows.
    pub rows: Vec<RowView>,
    /// Capture is enabled.
    pub accept_enabled: bool,
    /// Capture's tip (`0x11688` for a chapter not owned), `None` for none.
    pub accept_tip: Option<StringKey>,
}

/// A notify the dialog made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillCaptureNotify {
    /// Not the dialog's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// A row picked: its skill.
    Row(u32),
    /// Capture clicked while enabled.
    Accept,
    /// Cancel or the close box.
    Cancel,
}

/// The dialog's rects in its body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureRects {
    /// The message.
    pub message: Rect,
    /// The heading.
    pub heading: Rect,
    /// The boss list.
    pub bosses: Rect,
    /// The skill list (its title and bordered view).
    pub list: Rect,
    /// Capture.
    pub accept: Rect,
    /// Cancel.
    pub cancel: Rect,
}

/// The dialog's layout in `body` (top-down): the message `message_h` tall, the
/// heading `heading_h`, the boss list `bosses_h`, the default text `line`,
/// the buttons `button_h`.
#[must_use]
pub fn capture_layout(
    body: Rect,
    message_h: Unit,
    heading_h: Unit,
    bosses_h: Unit,
    line: Unit,
    button_h: Unit,
) -> CaptureRects {
    let bottom = body.y + body.h - button_h;
    let cancel = Rect::new(body.x + body.w - BUTTON_W, bottom, BUTTON_W, button_h);
    let accept = Rect::new(cancel.x - BUTTON_W, bottom, BUTTON_W, button_h);
    let message = Rect::new(body.x, body.y, body.w, message_h);
    let heading = Rect::new(body.x, message.y + message_h + line, body.w, heading_h);
    let bosses = Rect::new(
        body.x + BOSS_INDENT,
        heading.y + heading_h,
        (body.w - BOSS_INDENT).max(0.0),
        bosses_h,
    );
    let top = bosses.y + bosses_h + line;
    let list = Rect::new(body.x, top, body.w, (bottom - top).max(0.0));
    CaptureRects {
        message,
        heading,
        bosses,
        list,
        accept,
        cancel,
    }
}

/// The open dialog.
#[derive(Debug)]
pub struct SkillCaptureWindow {
    /// The window.
    pub window: FrameId,
    message: FrameId,
    message_id: u32,
    heading: FrameId,
    boss_list: FrameId,
    bosses: Vec<FrameId>,
    skills: SkillList,
    accept: FrameId,
    cancel: FrameId,
    message_h: Option<Unit>,
    /// The size the page was laid out at.
    laid: super::super::window_styles::LaidSize,
}

impl SkillCaptureWindow {
    /// The list row under the pointer and its skill, for the skill tip on the
    /// row, as in the skills window.
    #[must_use]
    pub fn hovered_skill(&self, tree: &Tree) -> Option<(eden_client::skill::SkillId, FrameId)> {
        self.skills.hovered_skill(tree)
    }

    /// Opens the dialog at its default place.
    #[must_use]
    pub fn open(tree: &mut Tree, view: &SkillCaptureView) -> Self {
        let window = open_dialog(
            tree,
            Window::new(
                LabelText::Client(TextSlot::new(StringKey::Id(text::CAPTION))),
                TextSource::Authored(text::CAPTION),
                WINDOW_STYLE,
                [0; 4],
            ),
            (DEFAULT_RECT, MIN_SIZE),
            0,
            super::super::window_styles::skill_capture(),
            (Some(0x3f), "DlgSkillCapture"),
        );
        let accept = button(tree, window, text::ACCEPT);
        tree.set_identity(accept, Some(0), None);
        let cancel = button(tree, window, text::CANCEL);
        tree.set_identity(cancel, Some(1), None);
        let boss_list = add(tree, window, Box::new(ScrollView::new(0.0)));
        tree.set_identity(boss_list, Some(2), None);
        let skills = SkillList::open(tree, window, StringKey::Id(BLANK), 3);
        let heading = header(tree, window, StringKey::Id(text::BOSSES));
        tree.set_identity(heading, Some(4), None);
        let message = label(tree, window, StringKey::Id(view.message), 0);
        tree.set_identity(message, Some(5), None);
        let mut out = Self {
            laid: super::super::window_styles::LaidSize::default(),
            window,
            message,
            message_id: view.message,
            heading,
            boss_list,
            bosses: Vec::new(),
            skills,
            accept,
            cancel,
            message_h: None,
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view` and lays the dialog out.
    pub fn update(&mut self, tree: &mut Tree, view: &SkillCaptureView) {
        if view.message != self.message_id {
            // The label draws the old text until the new one lands: the old
            // height holds as long.
            self.message_id = view.message;
            if let Some(l) = tree.control_mut::<Label>(self.message) {
                l.set_key(StringKey::Id(view.message));
            }
        }
        if self.bosses.len() != view.bosses.len() {
            for id in self.bosses.drain(..) {
                tree.remove(id);
            }
            for &key in &view.bosses {
                let id = label(tree, self.boss_list, key, LayoutFlags::NO_WRAP);
                self.bosses.push(id);
            }
        }
        for (&id, &key) in self.bosses.iter().zip(&view.bosses) {
            if let Some(l) = tree.control_mut::<Label>(id) {
                l.set_key(key);
            }
        }
        self.skills.update(tree, view.list_title, &view.rows);
        tree.set_enabled(self.accept, view.accept_enabled);
        if let Some(b) = tree.control_mut::<button::Button>(self.accept) {
            b.set_tip(view.accept_tip);
        }
        self.layout(tree);
    }

    /// The message's wrapped height, then the layout (each frame).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        // A grip drag lays the page out again.
        if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
        let scale = *tree.scale();
        let Some(body) = self.body(tree) else {
            return;
        };
        let message = LabelText::client(self.message_id);
        let h = label_size(
            res,
            &scale,
            &message,
            &[],
            Measure::wrapped(u32::MAX, body.w),
        )
        .map(|s| s[1])
        .filter(|&h| h > 0.0);
        if h.is_some() && h != self.message_h {
            self.message_h = h;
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
        let header_h = super::super::screens::char_select::text_height(HEADER_STYLE, &scale);
        let button_h = button::native_height(&scale);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a boss count is a handful of rows"
        )]
        let bosses_h = self.bosses.len() as Unit * line;
        let r = capture_layout(
            body,
            self.message_h.unwrap_or(line),
            header_h,
            bosses_h,
            line,
            button_h,
        );
        tree.set_rect(self.message, r.message);
        tree.set_rect(self.heading, r.heading);
        tree.set_rect(self.boss_list, r.bosses);
        let mut y: Unit = 0.0;
        for &id in &self.bosses {
            tree.set_rect(id, Rect::new(0.0, y, r.bosses.w, line));
            y += line;
        }
        tree.set_rect(self.accept, r.accept);
        tree.set_rect(self.cancel, r.cancel);
        self.skills.layout(tree, r.list, header_h);
    }

    /// Capture (a probe).
    #[must_use]
    pub const fn accept_button(&self) -> FrameId {
        self.accept
    }

    /// Cancel (a probe).
    #[must_use]
    pub const fn cancel_button(&self) -> FrameId {
        self.cancel
    }

    /// The row frames (a probe).
    #[must_use]
    pub fn row_frames(&self) -> &[FrameId] {
        &self.skills.rows
    }

    /// A notify from the tree.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> SkillCaptureNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => SkillCaptureNotify::Cancel,
            Notify::Activated(id) if id == self.cancel => SkillCaptureNotify::Cancel,
            Notify::Activated(id) if id == self.accept => {
                if tree.is_enabled(id) {
                    SkillCaptureNotify::Accept
                } else {
                    SkillCaptureNotify::Consumed
                }
            }
            Notify::Activated(id) => self
                .skills
                .picked(tree, id)
                .map_or(SkillCaptureNotify::Pass(n), SkillCaptureNotify::Row),
            _ => SkillCaptureNotify::Pass(n),
        }
    }

    /// Closes the dialog.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dialog: Cancel then Capture at the bottom right, 120 wide;
    /// from the top the message, a line, the heading, the bosses indented
    /// 20; a line; the list down to the buttons. Fails without the line under
    /// the message.
    #[test]
    fn the_capture_dialog_lays_out_as_the_client() {
        let r = capture_layout(
            Rect::new(0.0, 0.0, 340.0, 500.0),
            40.0,
            14.0,
            32.0,
            16.0,
            24.0,
        );
        assert_eq!(r.cancel, Rect::new(220.0, 476.0, 120.0, 24.0));
        assert_eq!(r.accept, Rect::new(100.0, 476.0, 120.0, 24.0));
        assert_eq!(r.message, Rect::new(0.0, 0.0, 340.0, 40.0));
        assert_eq!(r.heading, Rect::new(0.0, 56.0, 340.0, 14.0));
        assert_eq!(r.bosses, Rect::new(20.0, 70.0, 320.0, 32.0));
        assert_eq!(r.list, Rect::new(0.0, 118.0, 340.0, 358.0));
    }

    /// The caption is `0x35c` ("Skill Capture"); Capture carries the tip it is
    /// given and drops it with `None`. Fails with a blank caption.
    #[test]
    fn the_dialog_is_captioned_and_capture_takes_its_tip() {
        use super::super::super::Control;
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let mut view = SkillCaptureView {
            message: text::NONE,
            bosses: Vec::new(),
            list_title: StringKey::Id(BLANK),
            rows: Vec::new(),
            accept_enabled: false,
            accept_tip: StringKey::nested(text::NOT_OWNED, &[1, 2]),
        };
        let mut w = SkillCaptureWindow::open(&mut t, &view);
        let source = t.control_mut::<Window>(w.window).map(|c| c.text_source());
        assert_eq!(source, Some(TextSource::Authored(text::CAPTION)));
        let tip = |t: &mut Tree, w: &SkillCaptureWindow| {
            t.control_mut::<button::Button>(w.accept_button())
                .and_then(|b| b.tip())
        };
        assert_eq!(tip(&mut t, &w), view.accept_tip);
        view.accept_tip = None;
        w.update(&mut t, &view);
        assert_eq!(tip(&mut t, &w), None);
        // A row under the pointer names its skill (its own skill tip).
        let skill = eden_client::skill::SkillId(31);
        view.rows = vec![RowView {
            skill: super::super::super::skills_window::SkillView {
                skill,
                row: eden_client::skillbar::data::SkillRow::default(),
                energy: 0,
                icon: None,
                locked: false,
            },
            selected: false,
            status: None,
        }];
        w.update(&mut t, &view);
        assert_eq!(w.hovered_skill(&t), None, "no pointer yet");
        let row = w.skills.rows[0];
        let r = t.abs_rect(row).expect("a row");
        let px = t.scale().px_per_unit;
        let _ = t.input(super::super::super::GameInput::PointerMoved([
            (r.x + r.w * 0.5) * px,
            (r.y + r.h * 0.5) * px,
        ]));
        assert_eq!(w.hovered_skill(&t), Some((skill, row)));
    }
}
