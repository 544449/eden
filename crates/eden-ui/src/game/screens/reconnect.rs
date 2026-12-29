//! The reconnect prompt, opened at login completion (text `0xb8f0`, **untimed**) when a
//! kept reconnect record names the account's current character.
//!
//! | Part | Here |
//! |---|---|
//! | `ImgIcon` | [`ImageFrame`] over [`ERROR_ICONS`] cell 1 |
//! | `TxtMessage` | a wrapped label |
//! | `BtnYes`, string `0x19` | Yes |
//! | `BtnNo`, string `0x1a` | No |
//!
//! `TxtTimer` belongs to the timed variant (`0xb8ef`) only.
//!
//! The rects are form `[DlgReconnect]`'s (archive file 96337):
//! `DefSize = 400, 190`; `ImgIcon = 0,0,56,56 lt`; `TxtMessage = 66,10,314,90
//! ltr`; `BtnYes = 160,190,120,0 br`; `BtnNo = 280,190,120,0 br` (a zero
//! height = the button's native one, its bottom at 190). Assumed: the window is
//! centred on the screen and modal.

use eden_client::ui_strings::StringKey;

use super::super::layout::{FramePosition, frame_flags};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::label::Label;
use super::super::widgets::window_frame::{self, Window};
use super::super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};
use super::char_create::name::{ERROR_ICONS, ImageFrame};
use super::char_select::text_height;

/// The prompt's frame code.
pub const CODE: u32 = 0xb;
/// The login-completion prompt's message.
pub const MESSAGE: u32 = 0xb8f0;
/// The timed prompt's message.
pub const MESSAGE_TIMED: u32 = 0xb8ef;
/// Assumed: the countdown is three seconds.
pub const TIMED_SECONDS: u32 = 3;
/// `TxtTimer` (`40,180,115,0 br`): left and width; on the buttons' row.
const TIMER: (Unit, Unit) = (40.0, 115.0);
/// `BtnYes`'s label.
pub const YES: u32 = 0x19;
/// `BtnYes`'s button style.
pub const YES_STYLE: u32 = 0x44_4000;
/// `BtnNo`'s label.
pub const NO: u32 = 0x1a;
/// `BtnNo`'s button style.
pub const NO_STYLE: u32 = 0x44_2000;
/// The form's `DefSize`.
pub const DEF_SIZE: [Unit; 2] = [400.0, 190.0];
/// `ImgIcon`.
const ICON: Rect = Rect::new(0.0, 0.0, 56.0, 56.0);
/// `TxtMessage`.
const MESSAGE_RECT: Rect = Rect::new(66.0, 10.0, 314.0, 90.0);
/// `BtnYes` / `BtnNo`: left and width; bottom at [`DEF_SIZE`]'s height.
const BUTTONS: [(Unit, Unit); 2] = [(160.0, 120.0), (280.0, 120.0)];

/// The reconnect prompt's frame name.
const NAME: &str = "DlgReconnect";

/// Which message the box carries.
enum Message {
    /// [`MESSAGE`].
    Reconnect,
    /// [`MESSAGE_TIMED`], with the countdown.
    Timed,
    /// Another box's text and `(code, name)`.
    Other(StringKey, (u32, &'static str)),
}

/// The answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReconnectEvent {
    /// Yes: reconnect.
    Yes,
    /// No: forget the record.
    No,
}

/// The open prompt.
#[derive(Debug)]
pub struct ReconnectDialog {
    /// The window.
    pub window: FrameId,
    /// Yes.
    pub yes: FrameId,
    /// No.
    pub no: FrameId,
    /// `TxtTimer` in the timed prompt.
    pub timer: Option<FrameId>,
    icon: FrameId,
    message: FrameId,
}

/// A button labelled `text` with style `style`.
fn add_button(tree: &mut Tree, window: FrameId, text: u32, style: u32, code: u32) -> FrameId {
    let id = tree.add_anchored(
        window,
        FrameSpec::new(
            Rect::default(),
            Box::new(
                Button::new(
                    LabelText::client(text),
                    TextSource::Authored(text),
                    ButtonSkin::of_style(style),
                )
                .with_style(style),
            ),
        ),
        frame_flags::LEFT | frame_flags::TOP,
    );
    tree.set_identity(id, Some(code), None);
    id
}

impl ReconnectDialog {
    /// Opens the untimed prompt over everything.
    pub fn open(tree: &mut Tree) -> Self {
        Self::open_as(tree, Message::Reconnect)
    }

    /// The same Yes / No box with another `text`, named `(code, name)`
    /// (Edit Account's overlap box, `DlgOverlap`: assumed to be this layout).
    pub fn open_question(tree: &mut Tree, text: StringKey, identity: (u32, &'static str)) -> Self {
        Self::open_as(tree, Message::Other(text, identity))
    }

    /// The timed prompt: Yes disabled and `TxtTimer` counting down until
    /// [`Self::countdown`] reaches zero.
    pub fn open_timed(tree: &mut Tree) -> Self {
        let d = Self::open_as(tree, Message::Timed);
        d.countdown(tree, TIMED_SECONDS);
        d
    }

    /// The countdown's `seconds` left: `TxtTimer`'s text, and Yes enabled at
    /// zero. Nothing on the untimed prompt.
    pub fn countdown(&self, tree: &mut Tree, seconds: u32) {
        let Some(timer) = self.timer else {
            return;
        };
        if let Some(l) = tree.control_mut::<Label>(timer) {
            l.set_key(StringKey::Eden {
                text: eden_client::eden_text::EdenText::ReconnectTimer,
                num: Some(seconds),
            });
        }
        tree.set_visible(timer, seconds > 0);
        tree.set_enabled(self.yes, seconds == 0);
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one dialog's frames and their places"
    )]
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the constructors hand their message over"
    )]
    fn open_as(tree: &mut Tree, message: Message) -> Self {
        let with_timer = matches!(message, Message::Timed);
        let (text, source, (code, name)) = match message {
            Message::Reconnect => (
                StringKey::Id(MESSAGE),
                TextSource::Authored(MESSAGE),
                (CODE, NAME),
            ),
            Message::Timed => (
                StringKey::Id(MESSAGE_TIMED),
                TextSource::Authored(MESSAGE_TIMED),
                (CODE, NAME),
            ),
            Message::Other(text, identity) => (text, TextSource::Runtime, identity),
        };
        let window = window_frame::add_dialog(
            tree,
            tree.root(),
            Rect::default(),
            Box::new(Window::untitled()),
            true,
            (Some(code), Some(name)),
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let icon = tree.add_anchored(
            window,
            FrameSpec::new(Rect::default(), Box::new(ImageFrame::cell(ERROR_ICONS, 1))),
            flags,
        );
        tree.set_identity(icon, Some(0), None);
        let message = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(text)),
                    source,
                    u32::MAX,
                    0,
                    LayoutFlags(0),
                )),
            ),
            flags,
        );
        tree.set_identity(message, Some(1), None);
        for f in [icon, message] {
            tree.set_mouse_enabled(f, false);
        }
        let yes = add_button(tree, window, YES, YES_STYLE, 3);
        let no = add_button(tree, window, NO, NO_STYLE, 4);
        tree.raise_top_level(window);
        // Eden's buttons take no key focus; Enter / Escape reach the
        // default / cancel buttons by their style.
        tree.set_key_focus(Some(yes));
        let timer = with_timer.then(|| {
            let id = tree.add_anchored(
                window,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(Label::new(
                        LabelText::Client(TextSlot::new(StringKey::Eden {
                            text: eden_client::eden_text::EdenText::ReconnectTimer,
                            num: Some(TIMED_SECONDS),
                        })),
                        TextSource::Runtime,
                        u32::MAX,
                        0,
                        LayoutFlags(0),
                    )),
                ),
                flags,
            );
            tree.set_identity(id, Some(2), None);
            tree.set_mouse_enabled(id, false);
            id
        });
        let dialog = Self {
            window,
            yes,
            no,
            timer,
            icon,
            message,
        };
        dialog.layout(tree);
        dialog
    }

    /// Centres the box on the screen as it is now and places its children by
    /// the form.
    pub fn layout(&self, tree: &mut Tree) {
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let root = tree.root();
        let scale = *tree.scale();
        let button_h = button::native_height(&scale).max(text_height(u32::MAX, &scale));
        let [border_l, border_t, border_r, border_b] = window_frame::client_border(0);
        let [w, h] = [
            DEF_SIZE[0] + border_l + border_r,
            DEF_SIZE[1] + border_t + border_b,
        ];
        let screen = tree.rect(root).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - w) * 0.5).trunc(),
            ((screen.h - h) * 0.5).trunc(),
            w,
            h,
        );
        let root_size = tree.content_size(root);
        tree.set_position(
            self.window,
            FramePosition::from_rect(rect, root_size, flags),
        );
        let [(yes_x, yes_w), (no_x, no_w)] = BUTTONS;
        let bottom = DEF_SIZE[1] - button_h;
        let (timer_x, timer_w) = TIMER;
        let timer = self
            .timer
            .map(|id| (id, Rect::new(timer_x, bottom, timer_w, button_h)));
        for (id, rect) in [
            (self.icon, ICON),
            (self.message, MESSAGE_RECT),
            (self.yes, Rect::new(yes_x, bottom, yes_w, button_h)),
            (self.no, Rect::new(no_x, bottom, no_w, button_h)),
        ]
        .into_iter()
        .chain(timer)
        {
            tree.set_position(id, FramePosition::from_rect(rect, DEF_SIZE, flags));
        }
    }

    /// A notify of this prompt's, as its answer.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<ReconnectEvent> {
        if n == Notify::Activated(self.yes) {
            Some(ReconnectEvent::Yes)
        } else if n == Notify::Activated(self.no) {
            Some(ReconnectEvent::No)
        } else {
            None
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use super::{CODE, ReconnectDialog, ReconnectEvent};
    use crate::game::Notify;

    #[test]
    fn the_prompt_answers_yes_and_no_from_its_buttons() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let d = ReconnectDialog::open(&mut tree);
        assert_eq!(tree.code(d.window), Some(CODE));
        assert_eq!(
            d.notify(Notify::Activated(d.yes)),
            Some(ReconnectEvent::Yes)
        );
        assert_eq!(d.notify(Notify::Activated(d.no)), Some(ReconnectEvent::No));
        let yes = tree.rect(d.yes).expect("yes");
        let no = tree.rect(d.no).expect("no");
        assert!(yes.x < no.x, "Yes left of No, as the form");
        assert!((no.x - yes.x - 120.0).abs() < 1.0, "the form's 120 apart");
        d.close(&mut tree);
    }

    /// The timed prompt keeps Yes disabled until its countdown ends.
    #[test]
    fn the_timed_prompt_enables_yes_at_zero() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let d = ReconnectDialog::open_timed(&mut tree);
        let timer = d.timer.expect("TxtTimer");
        assert!(!tree.is_enabled(d.yes), "disabled while counting");
        d.countdown(&mut tree, 0);
        assert!(tree.is_enabled(d.yes));
        assert!(!tree.visible(timer));
        d.close(&mut tree);
    }
}
