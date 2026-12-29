//! The login's "Confirm Email Address" dialog (title `0x14d`), opened after a
//! login whose e-mail status is rejected or returned (`AtoC 20` 2 / 3), before
//! the EULA check.
//!
//! - string `0x14e` with the e-mail: a label; **the e-mail is not filled** (no glyph read-out of
//!   the login name exists)
//! - multi-line texts `0x14f`, `0x150`, `0x151`, links live: [`AnchorText`]: a click on an anchor
//!   notifies
//! - button `0x18` "Cancel": Cancel
//!
//! Links (assumed): the first → change the address (not built: the click opens the account
//! site); the second → resend the e-mail (`CtoA 23`); the third → continue; Cancel → the
//! logout.
//! The layout is Eden's: the texts stacked in a 400-wide box, Cancel at the bottom right.

use std::cell::RefCell;

use super::super::layout::{FramePosition, frame_flags};
use super::super::text::{self as game_ui_text, LabelText, LayoutFlags, TextLayout, TextRequest};
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::window_frame::{self, Window, client_border};
use super::super::{
    Control, CursorKind, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect,
    Resources, TextSource, Tree, Unit,
};
use super::char_select::text_height;

/// The dialog's code under the login screen.
pub const CODE: u32 = 0xe;
/// The window's title.
pub const TITLE: u32 = 0x14d;
/// The heading: `%str1%` the account's e-mail.
pub const HEADING: u32 = 0x14e;
/// The three linked texts.
pub const TEXTS: [u32; 3] = [0x14f, 0x150, 0x151];
/// Cancel's label.
pub const CANCEL: u32 = 0x18;
/// Cancel's button style.
pub const CANCEL_STYLE: u32 = 0x44_2300;
/// Assumed client width.
pub const WIDTH: Unit = 400.0;
const PAD: Unit = 10.0;
const BUTTON_MIN_W: Unit = 120.0;

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationEvent {
    /// The first text's link, change the address. The account site in the browser,
    /// until the client's own dialog is built.
    OpenAccountSite,
    /// The second text's link: send the validation mail again.
    Resend,
    /// The third text's link: go on (the EULA check, character select).
    Continue,
    /// Cancel: the logout.
    Logout,
}

/// A multi-line text control whose anchors are live: a click on one notifies
/// [`Notify::Activated`] with the frame.
#[derive(Debug)]
pub struct AnchorText {
    id: u32,
    text: LabelText,
    /// Where the last draw put the anchors: a touch moves the pointer and
    /// presses with no draw between, so an event looks here itself.
    drawn: RefCell<TextLayout>,
    /// A press landed on an anchor.
    armed: bool,
}

impl AnchorText {
    /// Client string `id`.
    #[must_use]
    pub fn new(id: u32) -> Self {
        Self {
            id,
            text: LabelText::client(id),
            drawn: RefCell::default(),
            armed: false,
        }
    }

    /// The pointer is on an anchor.
    fn on_anchor(&self, view: &FrameView<'_>) -> bool {
        view.pointer
            .is_some_and(|p| self.drawn.borrow().anchor_at(p).is_some())
    }
}

impl Control for AnchorText {
    fn kind(&self) -> &'static str {
        "anchor_text"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(self.id)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((now, generation)) = self.text.resolve(res) else {
            return;
        };
        let slots = now.slots();
        let mut req = TextRequest {
            text: now.rich(),
            rect: view.rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        req.hovered_anchor = view
            .pointer
            .and_then(|p| game_ui_text::anchors(out, res, &req, view.scale).anchor_at(p));
        *self.drawn.borrow_mut() = game_ui_text::frame_text(out, res, &req, view);
    }

    fn cursor_at(&self, p: [Unit; 2]) -> Option<CursorKind> {
        let on = self.drawn.borrow().anchor_at(p).is_some();
        on.then_some(CursorKind::HAND)
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(_) => {
                self.armed = self.on_anchor(view);
                None
            }
            FrameEvent::Release { inside } => {
                let fire = std::mem::take(&mut self.armed) && inside && self.on_anchor(view);
                fire.then_some(Notify::Activated(view.id))
            }
            _ => None,
        }
    }
}

/// The open dialog.
#[derive(Debug)]
pub struct ValidationErrorDialog {
    /// The window.
    pub window: FrameId,
    heading: FrameId,
    /// The three linked texts.
    pub texts: [FrameId; 3],
    /// Cancel.
    pub cancel: FrameId,
}

impl ValidationErrorDialog {
    /// The dialog under the login screen's `parent`.
    pub fn open(tree: &mut Tree, parent: FrameId) -> Self {
        let window = window_frame::add_dialog(
            tree,
            parent,
            Rect::default(),
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                0,
                [0; 4],
            )),
            true,
            (Some(CODE), Some("ValidationError")),
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let heading = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(super::super::widgets::label::Label::new(
                    LabelText::client(HEADING),
                    TextSource::Authored(HEADING),
                    u32::MAX,
                    0,
                    LayoutFlags(0),
                )),
            ),
            flags,
        );
        tree.set_identity(heading, Some(0), None);
        tree.set_mouse_enabled(heading, false);
        let [first, second, third] = TEXTS;
        let texts = [(1, first), (2, second), (3, third)].map(|(child, text)| {
            let f = tree.add_anchored(
                window,
                FrameSpec::new(Rect::default(), Box::new(AnchorText::new(text))),
                flags,
            );
            tree.set_identity(f, Some(child), None);
            f
        });
        let cancel = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(
                    Button::new(
                        LabelText::client(CANCEL),
                        TextSource::Authored(CANCEL),
                        ButtonSkin::of_style(CANCEL_STYLE),
                    )
                    .with_style(CANCEL_STYLE),
                ),
            ),
            flags,
        );
        tree.set_identity(cancel, Some(4), None);
        tree.raise_top_level(window);
        let dialog = Self {
            window,
            heading,
            texts,
            cancel,
        };
        dialog.layout(tree);
        dialog
    }

    /// Centres the box and stacks the texts, Cancel at the bottom right.
    pub fn layout(&self, tree: &mut Tree) {
        let scale = *tree.scale();
        let line = text_height(u32::MAX, &scale);
        let native = button::native_size([0.0, line], CANCEL_STYLE, 0.0);
        let btn = [native[0].max(BUTTON_MIN_W), native[1]];
        let w = WIDTH - 2.0 * PAD;
        let mut y = PAD;
        let mut rows = Vec::with_capacity(4);
        for (id, lines) in [(self.heading, 2.0)]
            .into_iter()
            .chain(self.texts.iter().map(|&t| (t, 3.0)))
        {
            let r = Rect::new(PAD, y, w, lines * line);
            y = r.bottom() + PAD;
            rows.push((id, r));
        }
        let h = y + btn[1];
        rows.push((
            self.cancel,
            Rect::new(WIDTH - btn[0], h - btn[1], btn[0], btn[1]),
        ));
        let size = [WIDTH, h];
        let [left, top, right, bottom] = client_border(0);
        let [ww, wh] = [WIDTH + left + right, h + top + bottom];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - ww) * 0.5).trunc(),
            ((screen.h - wh) * 0.5).trunc(),
            ww,
            wh,
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let root = tree.content_size(tree.root());
        tree.set_position(self.window, FramePosition::from_rect(rect, root, flags));
        for (id, r) in rows {
            tree.set_position(id, FramePosition::from_rect(r, size, flags));
        }
    }

    /// A notify: the first link (change the address) → the account site, the second →
    /// resend, the third → continue, Cancel → logout.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<ValidationEvent> {
        match n {
            Notify::Activated(id) if id == self.texts[0] => Some(ValidationEvent::OpenAccountSite),
            Notify::Activated(id) if id == self.texts[1] => Some(ValidationEvent::Resend),
            Notify::Activated(id) if id == self.texts[2] => Some(ValidationEvent::Continue),
            Notify::Activated(id) if id == self.cancel => Some(ValidationEvent::Logout),
            _ => None,
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::{AnchorText, ValidationErrorDialog, ValidationEvent};
    use crate::game::{Control, FrameEvent, FrameView, Notify, Rect, Tree};

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1024, 768])
    }

    /// Each link and Cancel give their event; the first link (change the
    /// address) goes to the account site.
    #[test]
    fn the_children_notify_resend_continue_and_logout() {
        let mut t = tree();
        let root = t.root();
        let d = ValidationErrorDialog::open(&mut t, root);
        assert_eq!(
            d.notify(Notify::Activated(d.texts[1])),
            Some(ValidationEvent::Resend)
        );
        assert_eq!(
            d.notify(Notify::Activated(d.texts[2])),
            Some(ValidationEvent::Continue)
        );
        assert_eq!(
            d.notify(Notify::Activated(d.cancel)),
            Some(ValidationEvent::Logout)
        );
        assert_eq!(
            d.notify(Notify::Activated(d.texts[0])),
            Some(ValidationEvent::OpenAccountSite)
        );
    }

    /// A click notifies only when the press and the release are on an
    /// anchor, with no draw since the pointer came there (a tap). Fails if
    /// the events read the anchor the last draw had the pointer on.
    #[test]
    fn a_click_off_an_anchor_does_nothing() {
        let mut t = tree();
        let root = t.root();
        let d = ValidationErrorDialog::open(&mut t, root);
        let scale = *t.scale();
        let at = |x| {
            let mut view = FrameView::new(d.texts[1], Rect::new(0.0, 0.0, 100.0, 40.0), &scale);
            view.pointer = Some([x, 5.0]);
            view
        };
        let mut a = AnchorText::new(0x150);
        a.drawn.borrow_mut().anchors = vec![(0, Rect::new(20.0, 0.0, 30.0, 12.0))];
        let mut click = |from: f32, to: f32| {
            assert_eq!(a.event(&at(from), FrameEvent::Press([from, 5.0])), None);
            a.event(&at(to), FrameEvent::Release { inside: true })
        };
        assert_eq!(click(10.0, 10.0), None);
        assert_eq!(click(10.0, 30.0), None);
        assert_eq!(click(30.0, 10.0), None);
        assert_eq!(click(30.0, 30.0), Some(Notify::Activated(d.texts[1])));
    }
}
