//! The client's second-factor dialog (title id 1), opened over the login screen when the
//! portal asks for a code (the `Login` dialog and `Motd` hidden). Texts and
//! rules: `eden_client::second_factor`.
//!
//! - [`SecondFactorDialog::open`]: the method text, the URL line, the label, the code edit (8
//!   chars), "Remember this network" checked, OK `0xad` and Cancel `0x18`
//! - [`WIDTH`], [`HEIGHT`]: the native size `{400.0, 200.0}`
//! - [`layout`]: the trims and placements below
//! - [`UrlLine`]: multi-line text, string `0x187b6` with the URL
//! - [`SecondFactorDialog::notify`]: OK disables itself and submits `(code, checked)`; Cancel
//!   disables itself and leaves
//!
//! The form row `SecondaryAuth = 262,184,500,150,tb` does not place this dialog; the
//! size is the native one. The URL line's click opens the
//! account site, [`URL`]. The code is a credential to the tree: drawn as the
//! client draws it, never in a dump ([`CredentialEdit::code`]).

use eden_client::second_factor::{self, MAX_CODE_CHARS, REMEMBER_DEFAULT, URL, text};
use eden_client::ui_strings::StringKey;

use super::super::layout::{FramePosition, frame_flags};
use super::super::measure::{self, Measure};
use super::super::strings::TextSlot;
use super::super::text::{self as game_ui_text, LabelText, LayoutFlags, SlotValue, TextRequest};
use super::super::widgets::button::{self, ButtonState};
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::edit_box::CredentialEdit;
use super::super::widgets::label::Label;
use super::super::widgets::window_frame::{self, Window, client_border};
use super::super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};
use super::anchored_button;
use super::char_select::text_height;

/// The dialog's code under the screen frame.
pub const CODE: u32 = 0x10;
/// The code edit's style (digits, no separators).
pub const CODE_EDIT_STYLE: u32 = 0xc0_0100;
/// OK's button style.
pub const OK_STYLE: u32 = 0x4_4100;
/// Cancel's button style.
pub const CANCEL_STYLE: u32 = 0x4_2100;
/// The buttons' and the edit's minimum width.
pub const MIN_W: Unit = 100.0;
/// The client width.
pub const WIDTH: Unit = 400.0;
/// The client height: fixed, whatever the method text's length.
pub const HEIGHT: Unit = 200.0;
/// The window's title id.
pub const TITLE: u32 = 1;

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondFactorEvent {
    /// OK: read the code ([`SecondFactorDialog::take_code`]) and the box.
    Submit,
    /// Cancel: back to the login dialog.
    Cancel,
    /// The URL line: the account site in the browser; the dialog stays.
    OpenAccountSite,
}

/// The open dialog.
#[derive(Debug)]
pub struct SecondFactorDialog {
    /// The window.
    pub window: FrameId,
    /// The method text.
    method: FrameId,
    /// The URL line ([`UrlLine`]).
    pub url: FrameId,
    /// The label.
    label: FrameId,
    /// The code ([`CredentialEdit`]).
    pub code: FrameId,
    /// "Remember this network".
    pub remember: FrameId,
    /// OK ("Log In").
    pub ok: FrameId,
    /// Cancel.
    pub cancel: FrameId,
    /// The method text's id.
    method_text: u32,
}

/// The rects [`layout`] gives, top-down in the client rect `[w, h]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SecondFactorRects {
    /// The method text.
    pub method: Rect,
    /// The URL line.
    pub url: Rect,
    /// The label.
    pub label: Rect,
    /// The code.
    pub code: Rect,
    /// The check box.
    pub remember: Rect,
    /// OK.
    pub ok: Rect,
    /// Cancel.
    pub cancel: Rect,
}

/// The layout in the client rect `[w, h]`: `text_h` is the frame's default text
/// height; `method_h` the method text's wrapped height at `w`; `url` the URL
/// line's size; `edit_h` / `check` / `ok` / `cancel` the native sizes. From the
/// top: trim `text_h`; the method text full width; trim `2·text_h`; the label;
/// trim 1; the edit (100 wide); trim `text_h / 2`; the box. In what is left:
/// Cancel at the bottom right, OK left of it (both at least 100 wide), each on
/// the bottom edge at its own height; then `text_h` off the bottom and the left
/// and the URL line at that bottom-left corner.
#[must_use]
pub fn layout(
    [w, h]: [Unit; 2],
    text_h: Unit,
    method_h: Unit,
    url: [Unit; 2],
    (edit_h, check, ok, cancel): (Unit, [Unit; 2], [Unit; 2], [Unit; 2]),
) -> SecondFactorRects {
    let mut y = text_h;
    let method = Rect::new(0.0, y, w, method_h);
    y += method_h + 2.0 * text_h;
    let label = Rect::new(0.0, y, w, text_h);
    y += text_h + 1.0;
    let code = Rect::new(0.0, y, MIN_W.max(0.0), edit_h);
    y += edit_h + text_h * 0.5;
    let remember = Rect::new(0.0, y, w, check[1]);
    let cancel_w = cancel[0].max(MIN_W);
    let ok_w = ok[0].max(MIN_W);
    let cancel = Rect::new(w - cancel_w, h - cancel[1], cancel_w, cancel[1]);
    let ok = Rect::new(cancel.x - ok_w, h - ok[1], ok_w, ok[1]);
    let url = Rect::new(text_h, h - text_h - url[1], url[0], url[1]);
    SecondFactorRects {
        method,
        url,
        label,
        code,
        remember,
        ok,
        cancel,
    }
}

/// The URL line: multi-line text with string `0x187b6` and the URL, whose
/// `%str1%` sits inside the string's `<a=1>`, so it draws as a link. A click opens the URL
/// (the whole line takes the click; the client's takes its `<a>` run).
#[derive(Debug)]
pub struct UrlLine {
    text: LabelText,
    state: ButtonState,
}

impl UrlLine {
    fn new() -> Self {
        Self {
            text: LabelText::client(text::URL_LINE),
            state: ButtonState::default(),
        }
    }

    /// What fills its `%str1%`: [`URL`].
    #[must_use]
    pub fn slots() -> [SlotValue<'static>; 1] {
        [SlotValue::Authored(URL)]
    }
}

impl Control for UrlLine {
    fn kind(&self) -> &'static str {
        "label"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(text::URL_LINE)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((now, generation)) = self.text.resolve(res) else {
            return;
        };
        let slots = Self::slots();
        let req = TextRequest {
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
        game_ui_text::frame_text(out, res, &req, view);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

fn label(tree: &mut Tree, parent: FrameId, id: u32, code: u32, wrap: bool) -> FrameId {
    let flags = if wrap {
        LayoutFlags(0)
    } else {
        LayoutFlags(LayoutFlags::V_CENTRE)
    };
    let l = Label::new(
        LabelText::Client(TextSlot::new(StringKey::Id(id))),
        TextSource::Authored(id),
        u32::MAX,
        0,
        flags,
    );
    let f = tree.add_anchored(
        parent,
        FrameSpec::new(Rect::default(), Box::new(l)),
        frame_flags::LEFT | frame_flags::TOP,
    );
    tree.set_identity(f, Some(code), None);
    tree.set_mouse_enabled(f, false);
    f
}

impl SecondFactorDialog {
    /// Opens the dialog over `parent`, centred ([`Self::relayout`] measures its
    /// strings).
    pub fn open(tree: &mut Tree, parent: FrameId, auth_type: u32) -> Self {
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
            (Some(CODE), None),
        );
        let method_text = second_factor::method_text(auth_type);
        let method = label(tree, window, method_text, 0, true);
        let url = tree.add_anchored(
            window,
            FrameSpec::new(Rect::default(), Box::new(UrlLine::new())),
            frame_flags::LEFT | frame_flags::TOP,
        );
        tree.set_identity(url, Some(1), None);
        let label_frame = label(tree, window, text::CODE_LABEL, 2, false);
        let max = u32::try_from(MAX_CODE_CHARS + 1).unwrap_or(u32::MAX);
        let code = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(CredentialEdit::code(max, CODE_EDIT_STYLE)),
            ),
            frame_flags::LEFT | frame_flags::TOP,
        );
        tree.set_identity(code, Some(3), None);
        let remember = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(CheckBox::new(
                    LabelText::client(text::REMEMBER),
                    TextSource::Authored(text::REMEMBER),
                    REMEMBER_DEFAULT,
                )),
            ),
            frame_flags::LEFT | frame_flags::TOP,
        );
        tree.set_identity(remember, Some(4), None);
        let ok = anchored_button(tree, window, text::OK, OK_STYLE, 5);
        let cancel = anchored_button(tree, window, text::CANCEL, CANCEL_STYLE, 6);
        tree.raise_top_level(window);
        tree.set_key_focus(Some(code));
        let dialog = Self {
            window,
            method,
            url,
            label: label_frame,
            code,
            remember,
            ok,
            cancel,
            method_text,
        };
        let scale = *tree.scale();
        let text_h = text_height(u32::MAX, &scale);
        dialog.apply(tree, text_h, 3.0 * text_h, [0.0, text_h]);
        dialog
    }

    /// Re-lays the dialog with its strings measured now.
    pub fn relayout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let text_h = text_height(u32::MAX, &scale);
        let method = LabelText::Client(TextSlot::new(StringKey::Id(self.method_text)));
        let method_h =
            measure::label_size(res, &scale, &method, &[], Measure::wrapped(u32::MAX, WIDTH))
                .map_or(3.0 * text_h, |s| s[1]);
        let url = measure::label_size(
            res,
            &scale,
            &LabelText::client(text::URL_LINE),
            &UrlLine::slots(),
            Measure::line(u32::MAX),
        )
        .unwrap_or([0.0, text_h]);
        self.apply(tree, text_h, method_h, url);
    }

    #[allow(clippy::many_single_char_names, reason = "the client's rect terms")]
    fn apply(&self, tree: &mut Tree, text_h: Unit, method_h: Unit, url: [Unit; 2]) {
        let label_h = [0.0, text_h];
        let ok = button::native_size(label_h, OK_STYLE, 0.0);
        let cancel = button::native_size(label_h, CANCEL_STYLE, 0.0);
        let edit_h = text_h + 6.0;
        let check = [
            WIDTH,
            text_h.max(super::super::widgets::check_box::CHECK_SIZE),
        ];
        let size = [WIDTH, HEIGHT];
        let r = layout(size, text_h, method_h, url, (edit_h, check, ok, cancel));
        let flags = frame_flags::LEFT | frame_flags::TOP;
        // Centred on the screen.
        let [l, t, rr, b] = client_border(0);
        let [w, h] = [WIDTH + l + rr, HEIGHT + t + b];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - w) * 0.5).trunc(),
            ((screen.h - h) * 0.5).trunc(),
            w,
            h,
        );
        let root = tree.content_size(tree.root());
        if tree.rect(self.window) != Some(rect) {
            tree.set_position(self.window, FramePosition::from_rect(rect, root, flags));
        }
        for (id, rect) in [
            (self.method, r.method),
            (self.url, r.url),
            (self.label, r.label),
            (self.code, r.code),
            (self.remember, r.remember),
            (self.ok, r.ok),
            (self.cancel, r.cancel),
        ] {
            tree.set_position(id, FramePosition::from_rect(rect, size, flags));
        }
    }

    /// A notify: OK disables itself and asks for a submit; Cancel disables
    /// itself and asks to leave; the URL line asks for the account site. Others
    /// pass.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> Option<SecondFactorEvent> {
        let Notify::Activated(id) = n else {
            return None;
        };
        if id == self.ok {
            tree.set_enabled(self.ok, false);
            Some(SecondFactorEvent::Submit)
        } else if id == self.cancel {
            tree.set_enabled(self.cancel, false);
            Some(SecondFactorEvent::Cancel)
        } else if id == self.url {
            Some(SecondFactorEvent::OpenAccountSite)
        } else {
            None
        }
    }

    /// The code moved out and the field zeroed.
    pub fn take_code(&self, tree: &mut Tree) -> Option<eden_core::OtpCode> {
        tree.control_mut::<CredentialEdit>(self.code)
            .map(super::super::widgets::edit_box::CredentialEdit::take_code)
    }

    /// Whether "Remember this network" is checked.
    pub fn remember(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<CheckBox>(self.remember)
            .is_some_and(|c| c.checked())
    }

    /// The method text shown (a probe).
    #[must_use]
    pub fn method_text(&self) -> u32 {
        self.method_text
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
