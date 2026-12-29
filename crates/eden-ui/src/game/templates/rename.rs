//! The Manage dialog's rename dialog, opened by its Rename button for the
//! selected template.
//!
//! - Parts: [`text::CANCEL`], [`text::RENAME`] (disabled at first), the name
//!   edit (at most [`super::NAME_MAX_CHARS`] units, the key focus) and the
//!   label [`RENAME_LABEL`].
//! - The title: [`RENAME_TITLE`] with the template's old name as literal 7.
//! - Cancel closes it; Rename is enabled while the edit holds text; Rename
//!   renames, puts a line on the chat and closes it.
//! - Layout: buttons at least 100 wide, Cancel bottom right, Rename left of it,
//!   the text height trimmed off the bottom; the label top left, the text
//!   height, then the edit fills the row.
//!
//! Eden's divergences, recorded: it is its own window over Manage, with a
//! caption (assumed: the client makes it part of the Manage page); its width is
//! the Code dialog's name row (assumed); the rename is a file rename (the
//! host's), not an account store rename.

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::super::screens::char_select::text_height;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::edit_box::{self, EditBox};
use super::super::widgets::label::Label;
use super::super::widgets::window_frame::{Window, client_border, style};
use super::super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};
use super::{BUTTON_MIN_W, CODE_EDIT_W, HINT, LABEL_W, NAME_MAX_CHARS, text};

/// The text beside the name.
pub const RENAME_LABEL: u32 = 0xf723;
/// The title: `encode(0xf724, 7, old name)`.
pub const RENAME_TITLE: u32 = 0xf724;
/// The title's literal tag for the old name.
pub const TITLE_NAME_TAG: u8 = 7;
/// The window's style: a caption (assumed, module docs).
const WINDOW_STYLE: u32 = style::CAPTION;

/// What a notify did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameNotify {
    /// Not the dialog's.
    Pass(Notify),
    /// Taken, nothing for the host.
    Consumed,
    /// Cancel, the close box or Escape: the host closes it.
    Closed,
    /// Rename with the typed name (never empty).
    Rename(Vec<u16>),
}

/// The open rename dialog.
#[derive(Debug)]
pub struct RenameDialog {
    window: FrameId,
    cancel: FrameId,
    rename: FrameId,
    edit: FrameId,
    label: FrameId,
    /// The template's name as it was listed.
    old: Vec<u16>,
    /// Cancel's and Rename's widths ([`Self::fit_buttons`]).
    widths: [Unit; 2],
}

impl RenameDialog {
    /// Opens it for the template `old`, centred over `over` (the Manage
    /// window); the title comes with [`Self::set_title`].
    pub fn open(tree: &mut Tree, over: FrameId, old: &[u16]) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let client = client_size(tree, [BUTTON_MIN_W; 2]);
        let size = [client[0] + left + right, client[1] + top + bottom];
        let at = tree.rect(over).map_or([0.0, 0.0], |r| {
            [
                (r.x + (r.w - size[0]) * 0.5).trunc(),
                (r.y + (r.h - size[1]) * 0.5).trunc(),
            ]
        });
        let root = tree.root();
        let window = tree.add(
            root,
            FrameSpec::new(
                Rect::new(at[0], at[1], size[0], size[1]),
                Box::new(Window::new(
                    LabelText::Authored(RichText::from_text("")),
                    TextSource::None,
                    WINDOW_STYLE,
                    [0; 4],
                )),
            ),
        );
        tree.set_identity(window, None, Some("TemplatesRename"));
        let zero = Rect::default();
        let add_button = |tree: &mut Tree, id: u32| {
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            )
            .with_min_width(BUTTON_MIN_W);
            tree.add(window, FrameSpec::new(zero, Box::new(b)))
        };
        let cancel = add_button(tree, text::CANCEL);
        let rename = add_button(tree, text::RENAME);
        tree.set_enabled(rename, false);
        let mut e = EditBox::new();
        e.set_max_char_count(NAME_MAX_CHARS);
        let edit = tree.add(window, FrameSpec::new(zero, Box::new(e)));
        let label = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(
                    Label::new(
                        LabelText::client(RENAME_LABEL),
                        TextSource::Authored(RENAME_LABEL),
                        u32::MAX,
                        0,
                        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                    )
                    .with_colour(HINT),
                ),
            ),
        );
        tree.set_mouse_enabled(label, false);
        tree.set_cancel_button(window, Some(cancel));
        let out = Self {
            window,
            cancel,
            rename,
            edit,
            label,
            old: old.to_vec(),
            widths: [BUTTON_MIN_W; 2],
        };
        out.layout(tree);
        tree.raise_top_level(window);
        tree.set_key_focus(Some(edit));
        out
    }

    /// The template's old name.
    #[must_use]
    pub fn old(&self) -> &[u16] {
        &self.old
    }

    /// The dialog's window.
    #[must_use]
    pub const fn window(&self) -> FrameId {
        self.window
    }

    /// The title: [`RENAME_TITLE`] with the old name, composed by the host.
    pub fn set_title(&self, tree: &mut Tree, key: StringKey) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_key(key);
        }
    }

    /// The typed name (tests, shot pages).
    pub fn set_name(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.edit) {
            let _ = e.set_text(units);
        }
        self.follow_edit(tree);
    }

    /// The name edit's text.
    #[must_use]
    pub fn name(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.edit)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// Rename is enabled while the edit holds text.
    fn follow_edit(&self, tree: &mut Tree) {
        let typed = !self.name(tree).is_empty();
        tree.set_enabled(self.rename, typed);
    }

    /// Each frame: both buttons as wide as their labels need, the window
    /// widened to hold them (a button grows to its label). Lays out again on
    /// a change.
    pub fn fit_buttons(&mut self, tree: &mut Tree, res: &mut super::super::Resources) {
        let scale = *tree.scale();
        let [cancel, rename] =
            [text::CANCEL, text::RENAME].map(|id| super::button_width(res, &scale, id));
        let [cancel_was, rename_was] = self.widths;
        let widths = [cancel.unwrap_or(cancel_was), rename.unwrap_or(rename_was)];
        #[allow(clippy::float_cmp, reason = "a re-measure only on a changed width")]
        let same = widths == self.widths;
        if same {
            return;
        }
        self.widths = widths;
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let [w, h] = client_size(tree, self.widths);
        if let Some(r) = tree.rect(self.window) {
            let size = [w + left + right, h + top + bottom];
            tree.set_rect(self.window, Rect::new(r.x, r.y, size[0], size[1]));
        }
        self.layout(tree);
    }

    /// The layout (module docs).
    fn layout(&self, tree: &mut Tree) {
        let [left, top, ..] = client_border(WINDOW_STYLE);
        let scale = *tree.scale();
        let gap = text_height(u32::MAX, &scale);
        let [w, _] = client_size(tree, self.widths);
        let [cancel_w, rename_w] = self.widths;
        let edit_h = edit_box::native_height(&scale);
        let button_h = button::native_height(&scale);
        let row_y = edit_h + gap;
        tree.set_rect(
            self.cancel,
            Rect::new(left + w - cancel_w, top + row_y, cancel_w, button_h),
        );
        tree.set_rect(
            self.rename,
            Rect::new(
                left + w - cancel_w - gap - rename_w,
                top + row_y,
                rename_w,
                button_h,
            ),
        );
        tree.set_rect(self.label, Rect::new(left, top, LABEL_W, edit_h));
        let edit_x = LABEL_W + gap;
        tree.set_rect(
            self.edit,
            Rect::new(left + edit_x, top, (w - edit_x).max(0.0), edit_h),
        );
    }

    /// A notify for the dialog.
    pub fn notify(&mut self, tree: &mut Tree, notify: Notify) -> RenameNotify {
        match notify {
            Notify::CloseClicked(f) | Notify::EscapeClosed(f) if f == self.window => {
                RenameNotify::Closed
            }
            Notify::EditChanged(f) if f == self.edit => {
                self.follow_edit(tree);
                RenameNotify::Consumed
            }
            Notify::Activated(f) if f == self.cancel => RenameNotify::Closed,
            Notify::Activated(f) if f == self.rename => {
                let name = self.name(tree);
                if name.is_empty() {
                    RenameNotify::Consumed
                } else {
                    RenameNotify::Rename(name)
                }
            }
            _ => RenameNotify::Pass(notify),
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.set_cancel_button(self.window, None);
        tree.remove(self.window);
    }
}

/// The client area: the name row over the button row (Cancel's and
/// Rename's `widths`), a text height apart.
fn client_size(tree: &Tree, widths: [Unit; 2]) -> [Unit; 2] {
    let scale = tree.scale();
    let gap = text_height(u32::MAX, scale);
    let [cancel_w, rename_w] = widths;
    let w = (LABEL_W + gap + CODE_EDIT_W).max(cancel_w + gap + rename_w);
    let h = edit_box::native_height(scale) + gap + button::native_height(scale);
    [w, h]
}
