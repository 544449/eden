//! The client's EULA dialog (name `Eula`, title `0x124`), opened
//! over the login screen after a login
//! (`eden_client::eula`), with `Login` and `Motd` hidden.
//!
//! - [`EulaDialog::open`]: the heading, the scrolling text, Accept and Decline; Accept is disabled
//!   when the text will not load
//! - [`EulaDialog::notify`]: Accept or Decline disables both and returns the choice
//! - its form: `[ActDlgEula]` (archive file 96337): `DefSize = 600, 400`; `TxtTitle = 0,0,600,0
//!   ltr`; `TxtEula = 0,30,600,320 ltrb`; `BtnAccept = 340,400,130,0 rb`; `BtnDecline =
//!   470,400,130,0 rb`
//!
//! Assumed: the texts' ids (`TxtTitle` `0x52`, the buttons `0x53` / `0x54`);
//! the window: `[ActFrLogin] Eula = 512,180,0,500,tb` (centred, top 180, 500
//! high at 768), its client 600 wide; the view's text is one wrapped literal
//! block, scrolled.

use super::super::layout::{FramePosition, frame_flags};
use super::super::measure::{self, Measure};
use super::super::text::{LabelText, LayoutFlags};
use super::super::ui_art::RichText;
use super::super::widgets::button;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::window_frame::{self, Window, client_border};
use super::super::{FrameId, FrameSpec, Notify, Rect, Resources, TextSource, Tree, Unit};
use super::anchored_button;
use super::char_select::text_height;

/// The dialog's code under the login screen.
pub const CODE: u32 = 0xa;
/// The window's title id.
pub const TITLE: u32 = 0x124;
/// `TxtTitle`'s text.
pub const HEADING: u32 = 0x52;
/// `BtnAccept`'s label.
pub const ACCEPT: u32 = 0x53;
/// `BtnDecline`'s label.
pub const DECLINE: u32 = 0x54;
/// Accept's style word.
pub const ACCEPT_STYLE: u32 = 0x4_4000;
/// Decline's style word.
pub const DECLINE_STYLE: u32 = 0x4_2000;
/// `[ActDlgEula]`'s design width.
pub const WIDTH: Unit = 600.0;
/// `TxtEula`'s top.
const TEXT_Y: Unit = 30.0;
/// `TxtEula`'s bottom margin at the design size (400 − 30 − 320).
const TEXT_BOTTOM: Unit = 50.0;
/// The buttons' width.
const BUTTON_W: Unit = 130.0;
/// `[ActFrLogin] Eula`: top and height at the 768-high design.
const TOP: Unit = 180.0;
const HEIGHT: Unit = 500.0;
const DESIGN_H: Unit = 768.0;

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EulaEvent {
    /// Accept: the EULA version is recorded on the account.
    Accept,
    /// Decline: the logout.
    Decline,
}

/// The open dialog.
#[derive(Debug)]
pub struct EulaDialog {
    /// The window.
    pub window: FrameId,
    title: FrameId,
    view: FrameId,
    body: FrameId,
    /// `BtnAccept`.
    pub accept: FrameId,
    /// `BtnDecline`.
    pub decline: FrameId,
}

impl EulaDialog {
    /// Opens under `parent` with the EULA `text` (`None`: it would not load,
    /// and Accept is disabled).
    pub fn open(tree: &mut Tree, res: &mut Resources, parent: FrameId, text: Option<&str>) -> Self {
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
            (Some(CODE), Some("Eula")),
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let title = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(Label::new(
                    LabelText::client(HEADING),
                    TextSource::Authored(HEADING),
                    u32::MAX,
                    0,
                    LayoutFlags(LayoutFlags::H_CENTRE),
                )),
            ),
            flags,
        );
        tree.set_identity(title, Some(0), Some("TxtTitle"));
        tree.set_mouse_enabled(title, false);
        let view = tree.add_anchored(
            window,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
            flags,
        );
        tree.set_identity(view, Some(1), Some("TxtEula"));
        let body = tree.add(
            view,
            FrameSpec::new(
                Rect::default(),
                Box::new(Label::new(
                    LabelText::Authored(RichText::from_text(text.unwrap_or_default())),
                    TextSource::None,
                    u32::MAX,
                    0,
                    LayoutFlags(0),
                )),
            ),
        );
        tree.set_mouse_enabled(body, false);
        let accept = anchored_button(tree, window, ACCEPT, ACCEPT_STYLE, 2);
        let decline = anchored_button(tree, window, DECLINE, DECLINE_STYLE, 3);
        if text.is_none() {
            tree.set_enabled(accept, false);
        }
        tree.raise_top_level(window);
        let dialog = Self {
            window,
            title,
            view,
            body,
            accept,
            decline,
        };
        dialog.relayout(tree, res);
        dialog
    }

    /// Places the window and its children for the screen now, the text
    /// measured wrapped at the view's width.
    pub fn relayout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let s = (screen.h / DESIGN_H).max(0.0);
        let [left, top, right, bottom] = client_border(0);
        let [w, h] = [
            WIDTH + left + right,
            (HEIGHT * s).max(TEXT_Y + TEXT_BOTTOM + top + bottom),
        ];
        let rect = Rect::new(((screen.w - w) * 0.5).trunc(), (TOP * s).trunc(), w, h);
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let root = tree.content_size(tree.root());
        tree.set_position(self.window, FramePosition::from_rect(rect, root, flags));
        let size = [WIDTH, h - top - bottom];
        let line = text_height(u32::MAX, &scale);
        let label = [0.0, line];
        let accept = button::native_size(label, ACCEPT_STYLE, 0.0);
        let decline = button::native_size(label, DECLINE_STYLE, 0.0);
        let btn_h = accept[1].max(decline[1]);
        let view = Rect::new(
            0.0,
            TEXT_Y,
            WIDTH,
            (size[1] - TEXT_Y - TEXT_BOTTOM).max(0.0),
        );
        let rects = [
            (self.title, Rect::new(0.0, 0.0, WIDTH, line)),
            (self.view, view),
            (
                self.accept,
                Rect::new(WIDTH - 2.0 * BUTTON_W, size[1] - btn_h, BUTTON_W, btn_h),
            ),
            (
                self.decline,
                Rect::new(WIDTH - BUTTON_W, size[1] - btn_h, BUTTON_W, btn_h),
            ),
        ];
        for (id, r) in rects {
            tree.set_position(id, FramePosition::from_rect(r, size, flags));
        }
        let text_w = (WIDTH - BAR_WIDTH - CONTENT_GAP).max(1.0);
        let body_h = tree
            .control_mut::<Label>(self.body)
            .map(|l| l.text().clone())
            .and_then(|text| {
                measure::label_size(res, &scale, &text, &[], Measure::wrapped(u32::MAX, text_w))
            })
            .map_or(0.0, |s| s[1]);
        tree.set_rect(self.body, Rect::new(0.0, 0.0, text_w, body_h));
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(body_h);
            v.fit(view);
        }
    }

    /// Accept or Decline: both disable and the choice is returned. Others
    /// pass.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> Option<EulaEvent> {
        let Notify::Activated(id) = n else {
            return None;
        };
        let event = if id == self.accept {
            EulaEvent::Accept
        } else if id == self.decline {
            EulaEvent::Decline
        } else {
            return None;
        };
        tree.set_enabled(self.accept, false);
        tree.set_enabled(self.decline, false);
        Some(event)
    }

    /// Whether `n` is one of this dialog's (a probe for the router).
    #[must_use]
    pub fn owns(&self, n: Notify) -> bool {
        matches!(n, Notify::Activated(id) if id == self.accept || id == self.decline)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::{EulaDialog, EulaEvent};
    use crate::game::{Notify, Resources, Tree};

    fn tree() -> (Tree, Resources) {
        let res = crate::game::test_support::stepped_resources();
        let t = crate::game::test_support::stepped_tree([1024, 768]);
        (t, res)
    }

    /// The window centres 600 wide at the form's top; Accept disables both;
    /// a text that would not load leaves Accept disabled from the start.
    #[test]
    fn accept_disables_both_and_a_missing_text_disables_accept() {
        let (mut t, mut res) = tree();
        let root = t.root();
        let d = EulaDialog::open(&mut t, &mut res, root, Some("Synthetic terms."));
        let r = t.rect(d.window).expect("placed");
        assert!((r.y - 180.0).abs() < 1.0, "{r:?}");
        assert!((r.x + r.w * 0.5 - 512.0).abs() < 1.0, "{r:?}");
        assert!(t.is_enabled(d.accept));
        assert_eq!(
            d.notify(&mut t, Notify::Activated(d.accept)),
            Some(EulaEvent::Accept)
        );
        assert!(!t.is_enabled(d.accept) && !t.is_enabled(d.decline));
        d.close(&mut t);
        let missing = EulaDialog::open(&mut t, &mut res, root, None);
        assert!(!t.is_enabled(missing.accept));
        assert!(t.is_enabled(missing.decline));
    }
}
