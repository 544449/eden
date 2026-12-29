//! The client's report window ("Choose a reason to report"), as a
//! [`ReportView`] the host builds, its user actions out as [`ReportNotify`].
//!
//! As the client lays it out, `gap` being half a text height:
//! - no caption; the question mark at the left, centred in the height;
//! - two gaps right of it the title with the player's name, two gaps under
//!   it one check box per reason, a gap under each, then the picked reason's
//!   explanation, at least [`EXPLANATION_MIN_H`] high;
//! - at the bottom right "Report" and "Cancel", a gap between them;
//! - the texts are [`TEXT_MIN_W`] wide, or the widest reason's.
//!
//! One reason is ticked at a time. "Report" asks no further question.
//!
//! Assumed: the gap over the title and the buttons' least width.

use eden_client::report::Reason;
use eden_client::ui_strings::StringKey;

use super::measure::{Measure, label_size};
use super::screens::char_select::text_height;
use super::skills_window::parts::ImageList;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::ui_art::RichText;
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::{CHECK_GAP, CHECK_SIZE, CheckBox};
use super::widgets::label::Label;
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// The title, "Choose a reason to report %str1%:".
pub const TITLE: u32 = 0x12f27;
/// "Report".
pub const REPORT_TEXT: u32 = 0x12f26;
/// "Cancel".
const CANCEL_TEXT: u32 = 0x18;
/// The tip of "Leeching" while it cannot be picked.
const LEECHING_TIP: u32 = 0x12f2c;
/// The game view's child for this dialog.
pub const CHILD_CODE: u32 = 0x4c;
/// The form key.
pub const FRAME_NAME: &str = "Vote";
/// No caption and no close box.
const WINDOW_STYLE: u32 = 0;

/// The dialogs' big icons.
const ICONS: ImageList = ImageList {
    file: 144_535,
    cell: [64, 64],
    sheet: [256, 64],
};
/// The question mark's cell.
const QUESTION: u32 = 1;
/// The icon's side.
const ICON_SIZE: Unit = 64.0;
/// What the window's width leaves for the icon.
const ICON_ROOM: Unit = 56.0;
/// The least width beside the icon's room.
const TEXT_MIN_W: Unit = 450.0;
/// The explanation's least height.
const EXPLANATION_MIN_H: Unit = 80.0;
/// A button's least width.
const BUTTON_MIN_W: Unit = 120.0;

/// What the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportView {
    /// [`TITLE`] with the player's name.
    pub title: Option<StringKey>,
    /// The ticked reason.
    pub picked: Reason,
    /// Leeching can be picked.
    pub leeching: bool,
}

/// What a notify asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportNotify {
    /// A reason was pressed, the ticked one too.
    Pick(Reason),
    /// "Report".
    Report,
    /// "Cancel" or Escape.
    Closed,
}

/// The question mark.
#[derive(Debug)]
struct Question;

impl Control for Question {
    fn kind(&self) -> &'static str {
        "report_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        ICONS.draw(QUESTION, view.rect, view, out, res);
    }
}

/// The open window.
#[derive(Debug)]
pub struct ReportWindow {
    window: FrameId,
    icon: FrameId,
    title: FrameId,
    /// In [`Reason::ROWS`]' order.
    rows: [FrameId; 6],
    explanation: FrameId,
    report: FrameId,
    cancel: FrameId,
}

impl ReportWindow {
    /// Opens it, empty until [`Self::set`].
    pub fn open(tree: &mut Tree) -> Self {
        let screen = tree.scale().screen;
        let middle = Rect::new(screen[0] * 0.5, screen[1] * 0.5, 0.0, 0.0);
        let frame = Window::new(RichText::default(), TextSource::None, WINDOW_STYLE, [0; 4]);
        let window = window_frame::add_dialog(
            tree,
            tree.root(),
            middle,
            Box::new(frame),
            false,
            (Some(CHILD_CODE), Some(FRAME_NAME)),
        );
        let mut child = |code: u32, control: Box<dyn Control>, hot: bool| {
            let id = tree.add(window, FrameSpec::new(Rect::default(), control));
            tree.set_identity(id, Some(code), None);
            tree.set_mouse_enabled(id, hot);
            id
        };
        let text = || {
            Label::new(
                LabelText::Client(TextSlot::new(StringKey::Id(0))),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(0),
            )
        };
        let push = |text: u32| {
            let label = LabelText::client(text);
            Button::new(label, TextSource::Authored(text), ButtonSkin::Standard)
        };
        let icon = child(8, Box::new(Question), false);
        let title = child(10, Box::new(text()), false);
        let mut codes = 0u32..;
        let rows = Reason::ROWS.map(|reason| {
            let text = reason.label();
            let row = CheckBox::new(LabelText::client(text), TextSource::Authored(text), false);
            child(codes.next().unwrap_or_default(), Box::new(row), true)
        });
        let explanation = child(9, Box::new(text()), false);
        let cancel = child(6, Box::new(push(CANCEL_TEXT)), true);
        let report = child(7, Box::new(push(REPORT_TEXT)), true);
        tree.raise_top_level(window);
        Self {
            window,
            icon,
            title,
            rows,
            explanation,
            report,
            cancel,
        }
    }

    /// Shows `view`; [`Self::layout`] places it.
    pub fn set(&self, tree: &mut Tree, view: ReportView) {
        let explanation = StringKey::Id(view.picked.explanation());
        for (id, key) in [
            (self.title, view.title),
            (self.explanation, Some(explanation)),
        ] {
            if let Some(key) = key
                && let Some(label) = tree.control_mut::<Label>(id)
            {
                label.set_key(key);
            }
        }
        for (&id, reason) in self.rows.iter().zip(Reason::ROWS) {
            let usable = reason != Reason::Leeching || view.leeching;
            if let Some(row) = tree.control_mut::<CheckBox>(id) {
                row.set_checked(reason == view.picked);
                let tip = (!usable).then_some(StringKey::Id(LEECHING_TIP));
                row.set_tip(tip.into_iter().collect());
            }
            tree.set_enabled(id, usable);
        }
    }

    /// Places every frame; each frame, as the texts it measures land late.
    /// The window keeps its centre when its size changes.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let Some(old) = tree.rect(self.window) else {
            return;
        };
        let scale = *tree.scale();
        let line = text_height(u32::MAX, &scale);
        let gap = line * 0.5;
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);

        let one_line = Measure::line(u32::MAX);
        let mut widest = TEXT_MIN_W;
        for id in self.rows {
            let label = tree
                .control_mut::<CheckBox>(id)
                .and_then(|row| label_size(res, &scale, row.label(), &[], one_line))
                .map_or(0.0, |size| size[0]);
            widest = widest.max(CHECK_SIZE + CHECK_GAP + label + 4.0 * gap);
        }
        let room = (scale.screen[0] - left - right).max(0.0);
        let w = (ICON_ROOM + gap + widest).min(room);
        let x = left + ICON_SIZE + 2.0 * gap;
        let text_w = (left + w - x).max(0.0);
        let mut height = |tree: &mut Tree, id: FrameId| {
            let label = tree.control_mut::<Label>(id)?;
            let wrapped = Measure::wrapped(u32::MAX, text_w);
            Some(label_size(res, &scale, Label::text(label), &[], wrapped)?[1])
        };
        let title_h = height(tree, self.title).unwrap_or(line).max(line);
        // A text still loading keeps the last one's room.
        let explanation_h = height(tree, self.explanation)
            .or_else(|| Some(tree.rect(self.explanation)?.h))
            .unwrap_or(0.0)
            .max(EXPLANATION_MIN_H);

        let mut y = top + gap;
        tree.set_rect(self.title, Rect::new(x, y, text_w, title_h));
        y += title_h + 2.0 * gap;
        let row_h = CHECK_SIZE.max(line);
        for id in self.rows {
            tree.set_rect(id, Rect::new(x, y, text_w, row_h));
            y += row_h + gap;
        }
        tree.set_rect(self.explanation, Rect::new(x, y, text_w, explanation_h));
        y += explanation_h + gap;
        let button_h = button::native_height(&scale);
        let mut button_x = left + w;
        for id in [self.cancel, self.report] {
            let button_w = tree
                .control_mut::<Button>(id)
                .and_then(|b| label_size(res, &scale, b.label(), &[], one_line))
                .map_or(0.0, |label| button::native_size(label, 0, 0.0)[0])
                .max(BUTTON_MIN_W);
            button_x -= button_w;
            tree.set_rect(id, Rect::new(button_x, y, button_w, button_h));
            button_x -= gap;
        }
        y += button_h;
        let icon_y = top + (y - top - ICON_SIZE) * 0.5;
        tree.set_rect(self.icon, Rect::new(left, icon_y, ICON_SIZE, ICON_SIZE));

        let [w, h] = [left + w + right, y + bottom];
        if (old.w - w).abs() > f32::EPSILON || (old.h - h).abs() > f32::EPSILON {
            let x = (old.x + (old.w - w) * 0.5).trunc().max(0.0);
            let y = (old.y + (old.h - h) * 0.5).trunc().max(0.0);
            tree.set_window_rect(self.window, Rect::new(x, y, w, h));
        }
    }

    /// What `n` asks; `None` when it is not this window's.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<ReportNotify> {
        match n {
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let mut rows = self.rows.iter().zip(Reason::ROWS);
                let (_, reason) = rows.find(|&(&row, _)| row == id)?;
                Some(ReportNotify::Pick(reason))
            }
            Notify::Activated(id) if id == self.report => Some(ReportNotify::Report),
            Notify::Activated(id) if id == self.cancel => Some(ReportNotify::Closed),
            Notify::EscapeClosed(id) | Notify::CloseClicked(id) if id == self.window => {
                Some(ReportNotify::Closed)
            }
            _ => None,
        }
    }

    /// The frame of `reason`'s row.
    #[must_use]
    pub fn row(&self, reason: Reason) -> Option<FrameId> {
        let mut rows = self.rows.iter().zip(Reason::ROWS);
        rows.find(|&(_, r)| r == reason).map(|(&id, _)| id)
    }

    /// "Report" and "Cancel" (tests press them).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn buttons(&self) -> [FrameId; 2] {
        [self.report, self.cancel]
    }

    /// Closes it; Escape may have done so.
    pub fn close(self, tree: &mut Tree) {
        if tree.rect(self.window).is_some() {
            tree.remove(self.window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::{resources, tree};

    /// One reason is ticked, pressing it again keeps asking for it, and
    /// Leeching is greyed unless it is allowed. **Fails if** a row asks for
    /// another's reason or the greyed row can be pressed.
    #[test]
    fn one_reason_is_ticked_and_leeching_greyed() {
        let mut tree = tree([1280, 800]);
        let w = ReportWindow::open(&mut tree);
        for (leeching, picked) in [(false, Reason::Scamming), (true, Reason::Leeching)] {
            let view = ReportView {
                title: None,
                picked,
                leeching,
            };
            w.set(&mut tree, view);
            for reason in Reason::ROWS {
                let id = w.row(reason).expect("a row");
                let row = tree.control_mut::<CheckBox>(id).expect("a check box");
                assert_eq!(row.checked(), reason == picked);
                let usable = leeching || reason != Reason::Leeching;
                assert_eq!(tree.is_enabled(id), usable);
                for n in [Notify::CheckedOn(id), Notify::CheckedOff(id)] {
                    assert_eq!(w.notify(n), Some(ReportNotify::Pick(reason)));
                }
            }
        }
        let [report, cancel] = w.buttons();
        let at = |n| w.notify(n);
        assert_eq!(at(Notify::Activated(report)), Some(ReportNotify::Report));
        assert_eq!(at(Notify::Activated(cancel)), Some(ReportNotify::Closed));
        let escaped = Notify::EscapeClosed(w.window);
        assert_eq!(at(escaped), Some(ReportNotify::Closed));
        assert_eq!(at(Notify::Activated(w.title)), None);
    }

    /// Everything stands inside the window, in order, and the window stays
    /// centred. **Fails if** two parts overlap or one hangs over the border.
    #[test]
    fn the_parts_stand_in_order() {
        let mut tree = tree([1280, 800]);
        let mut res = resources();
        let w = ReportWindow::open(&mut tree);
        w.layout(&mut tree, &mut res);
        let at = |id| tree.rect(id).expect("placed");
        let [report, cancel] = w.buttons();
        let column = [w.title].into_iter().chain(w.rows);
        let column: Vec<Rect> = column.chain([w.explanation, report]).map(at).collect();
        assert!(column.windows(2).all(|p| p[0].bottom() < p[1].y));
        assert!(at(w.icon).right() < at(w.title).x);
        assert!(at(report).right() < at(cancel).x);
        let window = at(w.window);
        assert!(at(cancel).right() < window.w && at(cancel).bottom() < window.h);
        let screen = tree.scale().screen;
        assert!((window.x + window.w * 0.5 - screen[0] * 0.5).abs() <= 1.0);
    }
}
