//! The generic message box's layout, shared by the quest log's abandon confirm,
//! the trash's destroy prompt and the ground-drop trade confirm.
//!
//! The box holds an optional icon, a body text, up to four buttons in slots 2,
//! 4, 5 and 6, and an optional check box (slot 3). From the client area:
//!
//! 1. each button that exists, in slot order **2, 5, 4, 6**, at least
//!    [`BUTTON_MIN_W`] wide: the first one at the bottom-right corner, each next
//!    one to the left of it, no gap; then the bottom is trimmed by the tallest;
//! 2. the icon (exactly 56 × 56) at the top-left, then 10 off the left;
//! 3. with the check box: 10 off the bottom, the box, then 16; else
//!    [`BODY_BOTTOM`] (14) off the bottom;
//! 4. [`BODY_TOP`] (10) off the top; with the icon, 20 off the right;
//! 5. the body in what is left.
//!
//! The size rule measures the same chain at a width of [`WRAP_W`] (560 for the
//! wide form; + 40 with an icon) and gives `w = max(body + icon terms, buttons,
//! 330)`, `h = max(max(body + 10, icon) + 14 + button row, 130)`
//! ([`MIN_SIZE`]).
//!
//! Eden builds the no-icon forms: without the check box, and with it
//! ([`AskBox`]).
//! [`ConfirmBox`] is the two-button form (yes in slot 6, no in slot 4): the
//! district list's travel confirm, the leave-observer prompt.
//!
//! [`MsgBox`] is that form as one reusable box: a body text and its buttons by
//! slot, centred on the screen. It stands for:
//! - the error box: not modal, one button in slot 5, string `0x17`; its press
//!   closes it ([`ERROR_BUTTON`]);
//! - the yes / no box, also not modal, as the merchant's sale confirm.
//!
//! Its placement is Eden's.

use eden_client::ui_strings::StringKey;

use super::inspect::TextSource;
use super::measure::{Measure, label_size};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::{CHECK_SIZE, CheckBox};
use super::widgets::label::Label;
use super::widgets::window_frame::{self, Window};
use super::{Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Resources};
use super::{Rect, Tree, Unit};

/// The error box's one button: slot 5, string `0x17`.
pub const ERROR_BUTTON: (u32, u32) = (5, 0x17);

/// A button's least width.
pub const BUTTON_MIN_W: Unit = 120.0;
/// The body's top inset.
pub const BODY_TOP: Unit = 10.0;
/// The gap between the body and the button row (no check box).
pub const BODY_BOTTOM: Unit = 14.0;
/// The width the body is measured at for the box's size.
pub const WRAP_W: Unit = 360.0;
/// The least box size (`330 × 130`).
pub const MIN_SIZE: [Unit; 2] = [330.0, 130.0];

/// The button slots in the order they are stacked from the right.
pub const SLOT_ORDER: [u32; 4] = [2, 5, 4, 6];

/// The box's client size for a body of `body` (measured at [`WRAP_W`]) and
/// `buttons` buttons `button_h` tall, each [`BUTTON_MIN_W`] wide.
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "at most four buttons")]
pub fn size(body: [Unit; 2], buttons: usize, button_h: Unit) -> [Unit; 2] {
    let row_w = BUTTON_MIN_W * buttons as Unit;
    let row_h = if buttons == 0 { 0.0 } else { button_h };
    [
        body[0].max(row_w).max(MIN_SIZE[0]),
        (body[1] + BODY_TOP + BODY_BOTTOM + row_h).max(MIN_SIZE[1]),
    ]
}

/// The layout in a client area `inner` (top-down, origin at its
/// top-left): the body's rect and the buttons' rects, one per entry of
/// `slots` (the slots the box has, any order), each [`BUTTON_MIN_W`] wide.
#[must_use]
pub fn place(inner: [Unit; 2], slots: &[u32], button_h: Unit) -> (Rect, Vec<(u32, Rect)>) {
    let [w, h] = inner;
    let mut right = w;
    let mut buttons = Vec::new();
    for slot in SLOT_ORDER {
        if slots.contains(&slot) {
            right -= BUTTON_MIN_W;
            buttons.push((slot, Rect::new(right, h - button_h, BUTTON_MIN_W, button_h)));
        }
    }
    let row_h = if buttons.is_empty() { 0.0 } else { button_h };
    let body = Rect::new(
        0.0,
        BODY_TOP,
        w,
        (h - row_h - BODY_BOTTOM - BODY_TOP).max(0.0),
    );
    (body, buttons)
}

/// One open box: its body and its buttons by slot.
#[derive(Debug)]
pub struct MsgBox {
    window: FrameId,
    body: FrameId,
    buttons: Vec<(u32, FrameId)>,
    /// The body size the box is placed for.
    laid: [Unit; 2],
}

impl MsgBox {
    /// Opens a box named `name` with `text` and `buttons` (`(slot, text
    /// id)`), centred and not modal, placed by [`place`] at [`size`] for a
    /// one-line body at [`WRAP_W`].
    pub fn open(
        tree: &mut Tree,
        name: &'static str,
        text: StringKey,
        buttons: &[(u32, u32)],
    ) -> Self {
        let buttons: Vec<(u32, LabelText, TextSource)> = buttons
            .iter()
            .map(|&(slot, id)| (slot, LabelText::client(id), TextSource::Authored(id)))
            .collect();
        Self::open_lines(
            tree,
            name,
            (LabelText::Client(TextSlot::new(text)), 1),
            &buttons,
        )
    }

    /// Closes the box in `slot`, if one is up.
    pub fn close_in(slot: &mut Option<Self>, tree: &mut Tree) {
        if let Some(b) = slot.take() {
            b.close(tree);
        }
    }

    /// An error box named `name` with the client text `text`, replacing the one
    /// in `slot`.
    pub fn open_error(slot: &mut Option<Self>, tree: &mut Tree, name: &'static str, text: u32) {
        Self::close_in(slot, tree);
        let text = StringKey::Id(text);
        *slot = Some(Self::open(tree, name, text, &[ERROR_BUTTON]));
    }

    /// [`Self::open`] with a body of `lines` lines (`\n`-separated, sized
    /// for that many at [`WRAP_W`]) and buttons of any text (`(slot, text,
    /// source)`): Eden's own boxes (the Backup module's restore question).
    pub fn open_lines(
        tree: &mut Tree,
        name: &'static str,
        (text, lines): (LabelText, u16),
        buttons: &[(u32, LabelText, TextSource)],
    ) -> Self {
        debug_assert!(
            buttons.iter().all(|(slot, ..)| SLOT_ORDER.contains(slot)),
            "{name}: a button in a slot that has no place"
        );
        Self::open_in(tree, name, (text, lines), buttons, false)
    }

    /// [`Self::open`] over everything else: nothing under the box takes a
    /// press or a key while it is up.
    pub fn open_modal(
        tree: &mut Tree,
        name: &'static str,
        text: StringKey,
        buttons: &[(u32, u32)],
    ) -> Self {
        let buttons: Vec<(u32, LabelText, TextSource)> = buttons
            .iter()
            .map(|&(slot, id)| (slot, LabelText::client(id), TextSource::Authored(id)))
            .collect();
        let body = (LabelText::Client(TextSlot::new(text)), 1);
        Self::open_in(tree, name, body, &buttons, true)
    }

    fn open_in(
        tree: &mut Tree,
        name: &'static str,
        (text, lines): (LabelText, u16),
        buttons: &[(u32, LabelText, TextSource)],
        modal: bool,
    ) -> Self {
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let body_h = line * Unit::from(lines.max(1));
        let window = window_frame::add_dialog(
            tree,
            tree.root(),
            Rect::default(),
            Box::new(Window::untitled()),
            modal,
            (None, Some(name)),
        );
        let body = tree.add(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(Label::new(
                    text,
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(0),
                )),
            ),
        );
        tree.set_mouse_enabled(body, false);
        let buttons: Vec<(u32, FrameId)> = buttons
            .iter()
            .map(|(slot, label, source)| {
                let slot = *slot;
                let b = Button::new(label.clone(), *source, ButtonSkin::Standard)
                    .with_min_width(BUTTON_MIN_W);
                let frame = tree.add(window, FrameSpec::new(Rect::default(), Box::new(b)));
                tree.set_identity(frame, Some(slot), None);
                (slot, frame)
            })
            .collect();
        let mut this = Self {
            window,
            body,
            buttons,
            laid: [0.0; 2],
        };
        this.fit(tree, [WRAP_W, body_h]);
        tree.raise_top_level(window);
        this
    }

    /// Sizes the box for a body of `body`, centres it and places its children.
    fn fit(&mut self, tree: &mut Tree, body: [Unit; 2]) {
        self.laid = body;
        let button_h = button::native_height(tree.scale());
        let [w, h] = size(body, self.buttons.len(), button_h);
        let [left, top, right, below] = window_frame::client_border(0);
        let full = [w + left + right, h + top + below];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        tree.set_default_rect(
            self.window,
            Rect::new(
                ((screen.w - full[0]) * 0.5).trunc(),
                ((screen.h - full[1]) * 0.5).trunc(),
                full[0],
                full[1],
            ),
        );
        let slots: Vec<u32> = self.buttons.iter().map(|&(s, _)| s).collect();
        let (body_rect, placed) = place([w, h], &slots, button_h);
        tree.set_rect(self.body, body_rect.translate([left, top]));
        for (slot, r) in placed {
            if let Some(&(_, id)) = self.buttons.iter().find(|&&(s, _)| s == slot) {
                tree.set_rect(id, r.translate([left, top]));
            }
        }
    }

    /// Measures the body once its text has landed (wrapped at [`WRAP_W`]) and
    /// sizes the box to it, for a text that can be longer than the lines the
    /// box was opened for. Whether the text is there.
    #[allow(clippy::float_cmp, reason = "exact change detection of a stored size")]
    pub fn layout(&mut self, tree: &mut Tree, res: &mut Resources) -> bool {
        let scale = *tree.scale();
        let Some(text) = tree
            .control_mut::<Label>(self.body)
            .map(|l| Label::text(l).clone())
        else {
            return false;
        };
        let m = Measure::wrapped(u32::MAX, WRAP_W);
        let Some([_, h]) = label_size(res, &scale, &text, &[], m) else {
            return false;
        };
        if self.laid[1] != h {
            self.fit(tree, [WRAP_W, h]);
        }
        true
    }

    /// The body's text.
    pub fn set_text(&self, tree: &mut Tree, text: StringKey) {
        if let Some(l) = tree.control_mut::<Label>(self.body) {
            l.set_key(text);
        }
    }

    /// The button in `slot`, if the box has one (a probe).
    #[must_use]
    pub fn button(&self, slot: u32) -> Option<FrameId> {
        self.buttons
            .iter()
            .find(|&&(s, _)| s == slot)
            .map(|&(_, b)| b)
    }

    /// The slot of the button `notify` pressed, if it is one of the box's.
    #[must_use]
    pub fn pressed(&self, notify: Notify) -> Option<u32> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        self.buttons
            .iter()
            .find(|&&(_, b)| b == id)
            .map(|&(slot, _)| slot)
    }

    /// Whether `notify` is the box's own (a button, or its close).
    #[must_use]
    pub fn owns(&self, notify: Notify) -> bool {
        match notify {
            Notify::EscapeClosed(id) | Notify::CloseClicked(id) => id == self.window,
            n => self.pressed(n).is_some(),
        }
    }

    /// The button in `slot` (tests press it).
    #[cfg(test)]
    pub(crate) fn buttons_for_test(&self, slot: u32) -> Option<FrameId> {
        self.buttons
            .iter()
            .find(|&&(s, _)| s == slot)
            .map(|&(_, id)| id)
    }

    /// Whether the box is still on the tree (Escape may have closed it).
    #[must_use]
    pub fn is_live(&self, tree: &Tree) -> bool {
        tree.rect(self.window).is_some()
    }

    /// Removes the box.
    pub fn close(self, tree: &mut Tree) {
        if self.is_live(tree) {
            tree.remove(self.window);
        }
    }
}

/// The check box's slot.
pub const SLOT_CHECK: u32 = 3;
/// The gap under the check box, above the button row.
pub const CHECK_BELOW: Unit = 10.0;
/// The gap between the body and the check box (in place of
/// [`BODY_BOTTOM`]).
pub const CHECK_ABOVE: Unit = 16.0;

/// The check-box form: a wrapped body, a check box (slot [`SLOT_CHECK`]) and
/// its buttons (slots 5 and 2), as the client's "open your browser?" box. Its
/// size: `w = max(body, buttons, check box, 330)`,
/// `h = max(body + 10 + 16 + check box + 10 + button row, 130)`; placed as the
/// module docs' steps 1, 3–5.
///
/// Assumed: centred on the screen and not modal (as [`MsgBox`]); the check box
/// is as wide as the client area.
#[derive(Debug)]
pub struct AskBox {
    window: FrameId,
    body: FrameId,
    text: LabelText,
    check: FrameId,
    buttons: Vec<(u32, FrameId)>,
    /// The body size the box was last placed for.
    laid: Option<[Unit; 2]>,
}

impl AskBox {
    /// Opens the box: frame code `code`, Eden's identity `name`, the body
    /// `text`, the check box's label `check` and `buttons` (`(slot, text
    /// id)`); placed for a one-line body until [`Self::layout`] measures it.
    pub fn open(
        tree: &mut Tree,
        name: &'static str,
        code: u32,
        text: StringKey,
        check: u32,
        buttons: &[(u32, u32)],
    ) -> Self {
        let window = window_frame::add_dialog(
            tree,
            tree.root(),
            Rect::default(),
            Box::new(Window::untitled()),
            false,
            (Some(code), Some(name)),
        );
        let child = |tree: &mut Tree, slot: u32, control: Box<dyn Control>| {
            let id = tree.add(window, FrameSpec::new(Rect::default(), control));
            tree.set_identity(id, Some(slot), None);
            id
        };
        let label = LabelText::Client(TextSlot::new(text));
        let body = child(
            tree,
            1,
            Box::new(Label::new(
                label.clone(),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(0),
            )),
        );
        tree.set_mouse_enabled(body, false);
        let check = child(
            tree,
            SLOT_CHECK,
            Box::new(CheckBox::new(
                LabelText::client(check),
                TextSource::Authored(check),
                false,
            )),
        );
        let buttons: Vec<(u32, FrameId)> = buttons
            .iter()
            .map(|&(slot, id)| {
                let b = Button::new(
                    LabelText::client(id),
                    TextSource::Authored(id),
                    ButtonSkin::Standard,
                )
                .with_min_width(BUTTON_MIN_W);
                (slot, child(tree, slot, Box::new(b)))
            })
            .collect();
        let line = super::screens::char_select::text_height(u32::MAX, tree.scale());
        let this = Self {
            window,
            body,
            text: label,
            check,
            buttons,
            laid: None,
        };
        this.place(tree, [WRAP_W, line]);
        tree.raise_top_level(window);
        this
    }

    /// Sizes the box for a body of `body` and places its children.
    #[allow(clippy::cast_precision_loss, reason = "at most four buttons")]
    fn place(&self, tree: &mut Tree, body: [Unit; 2]) {
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let (button_h, check_h) = (button::native_height(&scale), CHECK_SIZE.max(line));
        let w = body[0]
            .max(BUTTON_MIN_W * self.buttons.len() as Unit)
            .max(MIN_SIZE[0]);
        let h =
            (body[1] + BODY_TOP + CHECK_ABOVE + check_h + CHECK_BELOW + button_h).max(MIN_SIZE[1]);
        let [left, top, right, below] = window_frame::client_border(0);
        let outer = [w + left + right, h + top + below];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        tree.set_window_rect(
            self.window,
            Rect::new(
                ((screen.w - outer[0]) * 0.5).trunc(),
                ((screen.h - outer[1]) * 0.5).trunc(),
                outer[0],
                outer[1],
            ),
        );
        let slots: Vec<u32> = self.buttons.iter().map(|&(s, _)| s).collect();
        let (_, placed) = place([w, h], &slots, button_h);
        for (slot, r) in placed {
            if let Some(&(_, id)) = self.buttons.iter().find(|&&(s, _)| s == slot) {
                tree.set_rect(id, r.translate([left, top]));
            }
        }
        let check_y = h - button_h - CHECK_BELOW - check_h;
        tree.set_rect(
            self.check,
            Rect::new(0.0, check_y, w, check_h).translate([left, top]),
        );
        let body_h = (check_y - CHECK_ABOVE - BODY_TOP).max(0.0);
        tree.set_rect(
            self.body,
            Rect::new(0.0, BODY_TOP, w, body_h).translate([left, top]),
        );
    }

    /// Measures the body once its text has landed (wrapped at [`WRAP_W`])
    /// and sizes the box to it.
    #[allow(clippy::float_cmp, reason = "exact change detection of a stored size")]
    pub fn layout(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let m = Measure::wrapped(u32::MAX, WRAP_W);
        let Some(size) = label_size(res, &scale, &self.text, &[], m) else {
            return;
        };
        if self.laid != Some(size) {
            self.laid = Some(size);
            self.place(tree, size);
        }
    }

    /// The slot of the button `notify` pressed, if it is one of the box's.
    #[must_use]
    pub fn pressed(&self, notify: Notify) -> Option<u32> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        self.buttons
            .iter()
            .find(|&&(_, b)| b == id)
            .map(|&(slot, _)| slot)
    }

    /// The button in `slot`, if the box has one.
    #[must_use]
    pub fn button(&self, slot: u32) -> Option<FrameId> {
        self.buttons
            .iter()
            .find(|&&(s, _)| s == slot)
            .map(|&(_, b)| b)
    }

    /// Whether `notify` is the box's own: a button, its check box, its close.
    #[must_use]
    pub fn owns(&self, notify: Notify) -> bool {
        match notify {
            Notify::EscapeClosed(id) | Notify::CloseClicked(id) => id == self.window,
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => id == self.check,
            n => self.pressed(n).is_some(),
        }
    }

    /// Whether the check box is ticked.
    pub fn checked(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<CheckBox>(self.check)
            .is_some_and(|c| c.checked())
    }

    /// Whether the box is still on the tree (Escape may have closed it).
    #[must_use]
    pub fn is_live(&self, tree: &Tree) -> bool {
        tree.rect(self.window).is_some()
    }

    /// Removes the box.
    pub fn close(self, tree: &mut Tree) {
        if self.is_live(tree) {
            tree.remove(self.window);
        }
    }
}

/// The yes button's slot.
pub const SLOT_YES: u32 = 6;
/// The yes button's style word (a default button).
pub const YES_STYLE: u32 = 0x44_4300;
/// The no button's style word (a cancel button).
pub const NO_STYLE: u32 = 0x44_2300;
/// The no button's slot.
pub const SLOT_NO: u32 = 4;

/// A [`ConfirmBox`]'s strings: the body, the yes and no labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfirmText {
    /// The body (string id).
    pub body: u32,
    /// The yes button's label.
    pub yes: u32,
    /// The no button's label.
    pub no: u32,
}

/// A button that latches its click for the host.
#[derive(Debug)]
struct LatchButton {
    inner: Button,
    clicked: bool,
}

impl Control for LatchButton {
    fn kind(&self) -> &'static str {
        "button"
    }

    fn text_source(&self) -> TextSource {
        self.inner.text_source()
    }

    fn button_style(&self) -> u32 {
        self.inner.button_style()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.inner.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if self.inner.event(view, ev).is_some() {
            self.clicked = true;
        }
        None
    }
}

/// A two-button message box, centred and modal.
#[derive(Debug)]
pub struct ConfirmBox {
    window: FrameId,
    yes: FrameId,
    no: FrameId,
}

impl ConfirmBox {
    /// Opens the box: frame code `code`, Eden's identity `name`.
    pub fn open(tree: &mut Tree, text: ConfirmText, code: u32, name: &'static str) -> Self {
        let body = (
            LabelText::client(text.body),
            TextSource::Authored(text.body),
        );
        Self::open_body(tree, body, [text.yes, text.no], code, name)
    }

    /// As [`Self::open`], its body any label (an Eden text) and its source;
    /// `buttons` the yes and no labels.
    pub fn open_body(
        tree: &mut Tree,
        body: (LabelText, TextSource),
        buttons: [u32; 2],
        code: u32,
        name: &'static str,
    ) -> Self {
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let button_h = button::native_height(&scale);
        let [w, h] = size([WRAP_W, line], 2, button_h);
        let [left, top, right, below] = window_frame::client_border(0);
        let outer = [w + left + right, h + top + below];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - outer[0]) * 0.5).trunc(),
            ((screen.h - outer[1]) * 0.5).trunc(),
            outer[0],
            outer[1],
        );
        let window = window_frame::add_dialog(
            tree,
            tree.root(),
            rect,
            Box::new(Window::untitled()),
            true,
            (Some(code), Some(name)),
        );
        let child = |tree: &mut Tree, code: u32, control: Box<dyn Control>| {
            let id = tree.add(window, FrameSpec::new(Rect::default(), control));
            tree.set_identity(id, Some(code), None);
            id
        };
        let label = child(
            tree,
            1,
            Box::new(Label::new(body.0, body.1, u32::MAX, 0, LayoutFlags(0))),
        );
        tree.set_mouse_enabled(label, false);
        // The yes / no pair is slot 6 (default: Enter, Space) and slot 4
        // (cancel: Escape); `Tree::add` registers their keys.
        let button = |tree: &mut Tree, code: u32, id: u32| {
            let style = if code == SLOT_YES {
                YES_STYLE
            } else {
                NO_STYLE
            };
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            )
            .with_min_width(BUTTON_MIN_W)
            .with_style(style);
            child(
                tree,
                code,
                Box::new(LatchButton {
                    inner: b,
                    clicked: false,
                }),
            )
        };
        let yes = button(tree, SLOT_YES, buttons[0]);
        let no = button(tree, SLOT_NO, buttons[1]);
        let (body, buttons) = place([w, h], &[SLOT_YES, SLOT_NO], button_h);
        tree.set_rect(label, body.translate([left, top]));
        for (slot, r) in buttons {
            let id = if slot == SLOT_YES { yes } else { no };
            tree.set_rect(id, r.translate([left, top]));
        }
        tree.raise_top_level(window);
        Self { window, yes, no }
    }

    /// The answer since the last call: `Some(true)` yes, `Some(false)` no,
    /// or the box closed by Escape.
    pub fn take_answer(&self, tree: &mut Tree) -> Option<bool> {
        if !self.is_live(tree) {
            return Some(false);
        }
        let latched = |tree: &mut Tree, id| {
            tree.control_mut::<LatchButton>(id)
                .is_some_and(|b| std::mem::take(&mut b.clicked))
        };
        if latched(tree, self.yes) {
            return Some(true);
        }
        latched(tree, self.no).then_some(false)
    }

    /// Whether the box is still on the tree.
    #[must_use]
    pub fn is_live(&self, tree: &Tree) -> bool {
        tree.rect(self.window).is_some()
    }

    /// Clicks yes or no (tests).
    #[cfg(test)]
    pub(crate) fn press_for_test(&self, tree: &mut Tree, yes: bool) {
        let id = if yes { self.yes } else { self.no };
        if let Some(b) = tree.control_mut::<LatchButton>(id) {
            b.clicked = true;
        }
    }

    /// The box's frame (its buttons are children [`SLOT_YES`] and
    /// [`SLOT_NO`]).
    #[must_use]
    pub const fn frame(&self) -> FrameId {
        self.window
    }

    /// Removes the box.
    pub fn close(self, tree: &mut Tree) {
        if self.is_live(tree) {
            tree.remove(self.window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MsgBox, SLOT_ORDER, WRAP_W};
    use crate::game::inspect::TextSource;
    use crate::game::measure::{Measure, label_size};
    use crate::game::text::LabelText;
    use crate::game::ui_art::RichText;

    /// A box opened for one line grows to a long text: the body holds it all
    /// and ends above the buttons, the box stays centred.
    ///
    /// Fails without [`MsgBox::layout`]: the body is too low.
    #[test]
    fn the_box_grows_to_its_text() {
        const LONG: &str = "A long refusal that runs over the width of its box again and again, line \
            after line, until one line of room, and the room the least box leaves, is far too \
            little for it. It says what was asked for, why the server did not take it, and what \
            the player can do now: wait a little, ask for another district, or stay here. And then \
            it says all of that once more in other words, because some languages need them.";
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let text = LabelText::from(RichText::plain(LONG));
        let button = LabelText::from(RichText::plain("OK"));
        let slot = SLOT_ORDER[0];
        let mut b = MsgBox::open_lines(
            &mut tree,
            "Long",
            (text.clone(), 1),
            &[(slot, button, TextSource::Runtime)],
        );
        b.layout(&mut tree, &mut res);
        let scale = *tree.scale();
        let m = Measure::wrapped(u32::MAX, WRAP_W);
        let [_, need] = label_size(&mut res, &scale, &text, &[], m).expect("authored");
        let body = tree.rect(b.body).expect("the body");
        let ok = tree
            .rect(b.button(slot).expect("its button"))
            .expect("placed");
        assert!(body.h >= need, "body {} for a text of {need}", body.h);
        assert!(body.y + body.h <= ok.y, "{body:?} over {ok:?}");
        let (window, screen) = (
            tree.rect(b.window).expect("the box"),
            tree.rect(tree.root()).expect("the screen"),
        );
        assert!((window.y * 2.0 + window.h - screen.h).abs() <= 2.0);
    }
}
