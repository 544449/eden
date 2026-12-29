//! The friend rename dialog, from a row's menu action 5.
//!
//! A centred, modal, captionless panel: the current name's label (`0x155eb`)
//! over a read-only edit holding it, the new name's label (`0x155ec`) over the
//! edit (at most `0x14` characters, focused unless mobile), a hidden error text
//! (`0xfffc423b`), then OK (`0x1bd`, disabled at first) and Cancel (`0x1bc`).
//!
//! The layout: the two label / field pairs stacked in a column at least 250 ×
//! 125; with the error shown, a gap of 4, the error (at most 250 wide), a gap
//! of 4, else a gap of 15; then a centred bottom row of OK and Cancel, each at
//! least 110 wide, 5 apart.
//!
//! A change of the new name marks the units the chat text validation refuses
//! (`eden_client::friends::rename::invalid_units`) and, when any is marked and
//! the error is hidden, shows string `0x2cb` with the typed text; a valid text
//! hides the error; OK is enabled iff the text is not empty and valid. OK: when
//! the friend still exists, the edit, Cancel and OK are disabled and the rename
//! goes out. Cancel closes the dialog. On the answer, error 0 closes it; else
//! the edit and Cancel are enabled again and the error text shows with the name.
//!
//! Eden's divergences: the dialog sits on the root, centred (assumed); the
//! error is a plain wrapped label (assumed); its coded texts come from the
//! host, which has the string service.

use eden_client::friends::rename as rn;
use eden_client::ui_strings::StringKey;

use super::super::layout::{FramePosition, frame_flags};
use super::super::layout_engine::{ControlLayout, DimsType, FixedFrames, LayoutH, LayoutV};
use super::super::measure::{self, Measure};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::edit_box::{self, EditBox};
use super::super::widgets::label::Label;
use super::super::widgets::window_frame::{self, Window};
use super::super::{
    FrameId, FrameSpec, Notify, Rect, Resources, STYLE_MODAL, TextSource, Tree, UiScale, Unit,
};

/// The dialog's child codes.
pub mod code {
    /// OK.
    pub const OK: u32 = 0;
    /// Cancel.
    pub const CANCEL: u32 = 1;
    /// The current name's label.
    pub const CURRENT_LABEL: u32 = 2;
    /// The current name (read-only edit).
    pub const CURRENT: u32 = 3;
    /// The new name's label.
    pub const NEW_LABEL: u32 = 4;
    /// The new name (edit).
    pub const NEW: u32 = 5;
    /// The error text (hidden until needed).
    pub const ERROR: u32 = 6;
}

/// The dialog's frame code.
pub const DIALOG_CODE: u32 = 5;
/// Its style: centred, and modal ([`STYLE_MODAL`]).
pub const DIALOG_STYLE: u32 = 0x30;
/// OK's style: the default button (Enter; skin A).
pub const OK_STYLE: u32 = 0x44_4000;
/// Cancel's style: the cancel button (Escape).
pub const CANCEL_STYLE: u32 = 0x44_2000;
/// The block's least size.
pub const BLOCK_MIN: [Unit; 2] = [250.0, 125.0];
/// Each field's least width, and the error's most.
pub const FIELD_W: Unit = 250.0;
/// Each button's least width.
pub const BUTTON_MIN_W: Unit = 110.0;
/// Label → field gap.
pub const LABEL_GAP: Unit = 1.0;
/// Between the two pairs.
pub const PAIR_GAP: Unit = 10.0;
/// Above and below a shown error.
pub const ERROR_GAP: Unit = 4.0;
/// Above the buttons with no error.
pub const BUTTONS_GAP: Unit = 15.0;
/// Between OK and Cancel.
pub const BUTTON_GAP: Unit = 5.0;

/// What a notify did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameNotify {
    /// Not the dialog's.
    Pass(Notify),
    /// Taken, nothing for the host.
    Consumed,
    /// The new name changed and a unit is marked while the error is hidden:
    /// the host shows string `0x2cb` with the typed text, with
    /// [`RenameDialog::show_error`].
    Invalid(super::Typed),
    /// OK: the rename for the host (the dialog has disabled its controls).
    Rename(super::Typed),
    /// Cancel (or Escape): the host closes it.
    Cancel,
}

/// The open dialog.
#[derive(Debug)]
pub struct RenameDialog {
    /// The panel.
    pub window: FrameId,
    /// OK.
    pub ok: FrameId,
    /// Cancel.
    pub cancel: FrameId,
    /// The new name's edit.
    pub edit: FrameId,
    /// The error text.
    pub error: FrameId,
    labels: [FrameId; 2],
    /// The labels' native sizes as last measured.
    label_native: [[Unit; 2]; 2],
    /// The error's text, and its native size wrapped at [`FIELD_W`] as last
    /// measured (one line until then).
    error_key: Option<StringKey>,
    error_native: [Unit; 2],
}

/// The layout, with the error shown or not.
fn code_layout(error_shown: bool) -> ControlLayout {
    let mut l = ControlLayout::new();
    l.column(LayoutH::Center, LayoutV::Center, true)
        .set_dims(BLOCK_MIN, DimsType::Min);
    l.column(LayoutH::Center, LayoutV::Top, true);
    l.child(code::CURRENT_LABEL, LayoutH::Left, LayoutV::Top, true);
    l.gap(LABEL_GAP, LayoutH::Left, LayoutV::Top);
    l.child(code::CURRENT, LayoutH::Left, LayoutV::Top, true)
        .set_dims([FIELD_W, 0.0], DimsType::Min);
    l.gap(PAIR_GAP, LayoutH::Left, LayoutV::Top);
    l.child(code::NEW_LABEL, LayoutH::Left, LayoutV::Top, true);
    l.gap(LABEL_GAP, LayoutH::Left, LayoutV::Top);
    l.child(code::NEW, LayoutH::Left, LayoutV::Top, true)
        .set_dims([FIELD_W, 0.0], DimsType::Min);
    l.end();
    if error_shown {
        l.gap(ERROR_GAP, LayoutH::Left, LayoutV::Top);
        l.child(code::ERROR, LayoutH::Center, LayoutV::Top, true)
            .set_dims([FIELD_W, 0.0], DimsType::Max);
        l.gap(ERROR_GAP, LayoutH::Left, LayoutV::Top);
    } else {
        l.gap(BUTTONS_GAP, LayoutH::Left, LayoutV::Top);
    }
    l.row(LayoutH::Center, LayoutV::Bottom, true);
    l.child(code::OK, LayoutH::Left, LayoutV::Top, true)
        .set_dims([BUTTON_MIN_W, 0.0], DimsType::Min);
    l.gap(BUTTON_GAP, LayoutH::Left, LayoutV::Top);
    l.child(code::CANCEL, LayoutH::Left, LayoutV::Top, true)
        .set_dims([BUTTON_MIN_W, 0.0], DimsType::Min);
    l.end();
    l.end();
    l
}

/// The colour word as RGBA.
const fn rgba(word: u32) -> [u8; 4] {
    let [alpha, red, green, blue] = word.to_be_bytes();
    [red, green, blue, alpha]
}

/// One line at the default style.
fn line(scale: &UiScale) -> Unit {
    super::super::screens::char_select::text_height(u32::MAX, scale)
}

/// The window's size: the layout's native size plus the client border.
fn window_size(
    layout: &ControlLayout,
    labels: [[Unit; 2]; 2],
    error: [Unit; 2],
    scale: &UiScale,
) -> [Unit; 2] {
    let edit_h = edit_box::native_height(scale);
    let button_h = button::native_height(scale);
    let frames = FixedFrames::new()
        .with(code::CURRENT_LABEL, labels[0])
        .with(code::NEW_LABEL, labels[1])
        .with(code::CURRENT, [0.0, edit_h])
        .with(code::NEW, [0.0, edit_h])
        .with(code::ERROR, error)
        .with(code::OK, [0.0, button_h])
        .with(code::CANCEL, [0.0, button_h]);
    let [w, h] = layout.size_query([0.0, 0.0], &frames).unwrap_or(BLOCK_MIN);
    let [left, top, right, below] = window_frame::client_border(0);
    [w + left + right, h + top + below]
}

/// Whether `id` is `window` or under it.
fn within(tree: &Tree, id: FrameId, window: FrameId) -> bool {
    let mut at = Some(id);
    while let Some(f) = at {
        if f == window {
            return true;
        }
        at = tree.parent(f);
    }
    false
}

/// Centred on the root.
fn centred(tree: &Tree, size: [Unit; 2]) -> Rect {
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let [w, h] = size;
    Rect::new(
        ((screen.w - w) * 0.5).trunc(),
        ((screen.h - h) * 0.5).trunc(),
        w,
        h,
    )
}

impl RenameDialog {
    /// Opens it over everything for a friend named `current`.
    #[allow(clippy::too_many_lines, reason = "one dialog build, child by child")]
    pub fn open(tree: &mut Tree, current: &[u16]) -> Self {
        let scale = *tree.scale();
        let label_native = [[FIELD_W, line(&scale)]; 2];
        let error_native = [FIELD_W, line(&scale)];
        let layout = code_layout(false);
        let size = window_size(&layout, label_native, error_native, &scale);
        let window = window_frame::add_dialog(
            tree,
            tree.root(),
            centred(tree, size),
            Box::new(Window::untitled()),
            DIALOG_STYLE & STYLE_MODAL != 0,
            (Some(DIALOG_CODE), Some("FriendRename")),
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let child = |tree: &mut Tree, code: u32, control: Box<dyn super::super::Control>| {
            let id = tree.add_anchored(window, FrameSpec::new(Rect::default(), control), flags);
            tree.set_identity(id, Some(code), None);
            id
        };
        let button_h = button::native_height(&scale);
        let button = |tree: &mut Tree, code: u32, text: u32, skin: ButtonSkin, style: u32| {
            let b = Button::new(LabelText::client(text), TextSource::Authored(text), skin)
                .with_min_width(BUTTON_MIN_W)
                .with_style(style);
            let id = child(tree, code, Box::new(b));
            tree.set_min_size(id, [0.0, button_h]);
            id
        };
        let ok = button(tree, code::OK, rn::OK_TEXT, ButtonSkin::Primary, OK_STYLE);
        tree.set_enabled(ok, false);
        let cancel = button(
            tree,
            code::CANCEL,
            rn::CANCEL_TEXT,
            ButtonSkin::Standard,
            CANCEL_STYLE,
        );
        let label = |tree: &mut Tree, code: u32, text: u32| {
            let id = child(
                tree,
                code,
                Box::new(Label::new(
                    LabelText::client(text),
                    TextSource::Authored(text),
                    u32::MAX,
                    0,
                    LayoutFlags(LayoutFlags::NO_WRAP),
                )),
            );
            tree.set_mouse_enabled(id, false);
            id
        };
        let edit_h = edit_box::native_height(&scale);
        let current_label = label(tree, code::CURRENT_LABEL, rn::CURRENT_LABEL);
        let mut shown = EditBox::new();
        shown.set_max_char_count(rn::MAX_CHARS);
        shown.set_text(current);
        shown.set_read_only(true);
        shown.set_tab_stop(false);
        let current_edit = child(tree, code::CURRENT, Box::new(shown));
        tree.set_min_size(current_edit, [0.0, edit_h]);
        let new_label = label(tree, code::NEW_LABEL, rn::NEW_LABEL);
        let mut typed = EditBox::new();
        typed.set_max_char_count(rn::MAX_CHARS);
        typed.set_validator(Some(rn::invalid_units));
        let edit = child(tree, code::NEW, Box::new(typed));
        tree.set_min_size(edit, [0.0, edit_h]);
        let error = child(
            tree,
            code::ERROR,
            Box::new(
                Label::new(
                    LabelText::client(rn::INVALID_TEXT),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(0),
                )
                .with_colour(rgba(rn::ERROR_COLOUR)),
            ),
        );
        tree.set_mouse_enabled(error, false);
        tree.set_visible(error, false);
        let mut out = Self {
            window,
            ok,
            cancel,
            edit,
            error,
            labels: [current_label, new_label],
            label_native,
            error_key: None,
            error_native,
        };
        out.apply_layout(tree);
        tree.raise_top_level(window);
        tree.set_key_focus(Some(edit));
        out
    }

    /// Whether the error is shown.
    #[must_use]
    pub fn error_shown(&self, tree: &Tree) -> bool {
        tree.visible(self.error)
    }

    /// The layout and the window's size for the current error state.
    fn apply_layout(&mut self, tree: &mut Tree) {
        let shown = self.error_shown(tree);
        let layout = code_layout(shown);
        for (id, size) in self.labels.into_iter().zip(self.label_native) {
            tree.set_min_size(id, size);
        }
        tree.set_min_size(self.error, self.error_native);
        let size = window_size(&layout, self.label_native, self.error_native, tree.scale());
        let rect = centred(tree, size);
        let root = tree.content_size(tree.root());
        let flags = frame_flags::LEFT | frame_flags::TOP;
        tree.set_position(self.window, FramePosition::from_rect(rect, root, flags));
        // Validated by its construction (columns and a row, each ended).
        let _ = tree.set_code_layout(self.window, Some(layout));
    }

    /// Re-measures the labels and the error, wrapped at [`FIELD_W`] (their
    /// strings land after the open).
    pub fn relayout(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let one_line = [FIELD_W, line(&scale)];
        let measured = [rn::CURRENT_LABEL, rn::NEW_LABEL].map(|id| {
            measure::string_size(res, &scale, id, Measure::line(u32::MAX))
                .filter(|s| s[0] > 0.0)
                .unwrap_or(one_line)
        });
        let error = self
            .error_key
            .and_then(|key| {
                let label = LabelText::Client(TextSlot::new(key));
                measure::label_size(
                    res,
                    &scale,
                    &label,
                    &[],
                    Measure::wrapped(u32::MAX, FIELD_W),
                )
            })
            .filter(|s| s[1] > 0.0)
            .map_or(one_line, |[_, h]| [FIELD_W, h]);
        let bits = |v: &[[Unit; 2]]| -> Vec<u32> {
            v.as_flattened().iter().map(|x| x.to_bits()).collect()
        };
        if bits(&measured) == bits(&self.label_native)
            && bits(&[error]) == bits(&[self.error_native])
        {
            return;
        }
        self.label_native = measured;
        self.error_native = error;
        self.apply_layout(tree);
    }

    /// The error shows `text`, or hides with `None`; the dialog re-lays out.
    pub fn show_error(&mut self, tree: &mut Tree, text: Option<StringKey>) {
        match text {
            Some(key) => {
                if let Some(l) = tree.control_mut::<Label>(self.error) {
                    l.set_key(key);
                }
                self.error_key = Some(key);
                tree.set_visible(self.error, true);
            }
            None => tree.set_visible(self.error, false),
        }
        self.apply_layout(tree);
    }

    /// The rename was refused: the edit and Cancel enabled again (OK waits for
    /// the next change); the host shows the error with [`Self::show_error`].
    pub fn refused(&self, tree: &mut Tree) {
        tree.set_enabled(self.edit, true);
        tree.set_enabled(self.cancel, true);
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> RenameNotify {
        match n {
            Notify::EditChanged(id) if id == self.edit => {
                let (typed, invalid) = tree
                    .control_mut::<EditBox>(id)
                    .map_or_default(|e| (e.typed_units().to_vec(), e.has_invalid()));
                tree.set_enabled(self.ok, !typed.is_empty() && !invalid);
                if !invalid {
                    if self.error_shown(tree) {
                        self.show_error(tree, None);
                    }
                    return RenameNotify::Consumed;
                }
                if self.error_shown(tree) {
                    return RenameNotify::Consumed;
                }
                RenameNotify::Invalid(super::Typed(typed))
            }
            Notify::Activated(id) if id == self.ok => {
                if !tree.is_enabled(self.ok) {
                    return RenameNotify::Consumed;
                }
                let typed = tree
                    .control_mut::<EditBox>(self.edit)
                    .map_or_default(|e| e.typed_units().to_vec());
                RenameNotify::Rename(super::Typed(typed))
            }
            Notify::Activated(id) if id == self.cancel => RenameNotify::Cancel,
            Notify::EditChanged(id) | Notify::Activated(id) if within(tree, id, self.window) => {
                RenameNotify::Consumed
            }
            other => RenameNotify::Pass(other),
        }
    }

    /// OK went out: the edit, Cancel and OK disabled until the answer.
    pub fn sent(&self, tree: &mut Tree) {
        for id in [self.edit, self.cancel, self.ok] {
            tree.set_enabled(id, false);
        }
        if tree.key_focus() == Some(self.edit) {
            tree.set_key_focus(None);
        }
    }

    /// Closes it: its frames drop now.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
