//! The salvage window (`[GmView-Dialog] Salvage = 250,250,500,0, lt, 500,0`).
//!
//! | Here | Client |
//! |---|---|
//! | the prompt | string `0xc594` / `0x967f` / `0xc7da` with the item's name |
//! | the choices | one row per filled upgrade slot, then the materials row |
//! | Salvage / Cancel | the buttons `0x967e` and `0x18` |
//!
//! Where Eden differs: the layout (assumed: the prompt on top, the rows under
//! it, the buttons at the bottom right; the height from the content, as the
//! form's zero height asks); a row is its item's name (the materials row names
//! the salvaged item); the note, the image and the selection set's description
//! are not drawn.

use eden_client::ui_strings::StringKey;

use super::skin;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::label::Label;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, Unit,
};

/// The dialog's style word (assumed, as `vendor`'s).
pub const WINDOW_STYLE: u32 = 0x159;
/// `[GmView-Dialog] Salvage`: x, y and width at 1024 × 768 (the height is
/// the content's).
pub const DEFAULT_RECT: Rect = Rect::new(250.0, 250.0, 500.0, 0.0);
/// Lock `lt` as frame anchors.
const ANCHOR: u32 = super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP;
/// A choice row's height (assumed).
const ROW_H: Unit = 26.0;
/// The prompt's height (assumed: three lines).
const PROMPT_H: Unit = 48.0;
/// The gap between the parts (assumed).
const GAP: Unit = 6.0;
/// A button's width (assumed).
const BUTTON_W: Unit = 100.0;
/// The selected row's fill (assumed, as `vendor`'s).
const SELECTED_FILL: [u8; 4] = [0xff, 0xff, 0xff, 0x40];

/// The client strings.
pub mod text {
    /// The Salvage button.
    pub const SALVAGE: u32 = 0x967e;
    /// The Cancel button.
    pub const CANCEL: u32 = 0x18;
    /// The prompt for a stack.
    pub const PROMPT_STACK: u32 = 0xc594;
    /// The prompt when an upgrade can be taken.
    pub const PROMPT_UPGRADES: u32 = 0x967f;
    /// The prompt otherwise.
    pub const PROMPT_PLAIN: u32 = 0xc7da;
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SalvageView {
    /// The prompt, composed with the item's name.
    pub prompt: StringKey,
    /// The rows: their labels.
    pub rows: Vec<StringKey>,
    /// The selected row.
    pub selected: Option<usize>,
    /// The window is disabled while a confirm or a send waits.
    pub enabled: bool,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SalvageNotify {
    /// Not the window's.
    Pass(Notify),
    /// A row picked.
    Row(usize),
    /// Salvage clicked.
    Salvage,
    /// Cancel or the close box.
    Cancel,
}

/// A choice row: the selection fill.
#[derive(Debug)]
struct RowFrame {
    selected: bool,
}

impl Control for RowFrame {
    fn kind(&self) -> &'static str {
        "salvage_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _: &mut Resources) {
        if self.selected {
            skin::solid(out, view.rect, view.scale, SELECTED_FILL);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// The open window.
#[derive(Debug)]
pub struct SalvageWindow {
    /// The window.
    pub window: FrameId,
    prompt: FrameId,
    rows: Vec<(FrameId, FrameId)>,
    salvage: FrameId,
    cancel: FrameId,
}

fn label(tree: &mut Tree, parent: FrameId, key: StringKey, flags: u32) -> FrameId {
    let id = tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Label::new(
                LabelText::Client(TextSlot::new(key)),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(flags),
            )),
        ),
    );
    tree.set_mouse_enabled(id, false);
    id
}

fn button(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            )),
        ),
    )
}

impl SalvageWindow {
    /// Opens the window at its form row.
    #[must_use]
    pub fn open(tree: &mut Tree, view: &SalvageView) -> Self {
        let scale = *tree.scale();
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let button_h = super::widgets::button::native_height(&scale);
        #[allow(clippy::cast_precision_loss, reason = "at most four rows")]
        let rows_h = ROW_H * view.rows.len() as Unit;
        let h = top + PROMPT_H + GAP + rows_h + GAP + button_h + bottom;
        let size = [DEFAULT_RECT.w.min(scale.screen[0]), h.min(scale.screen[1])];
        let rect = super::layout::dialog_default(
            Rect::new(DEFAULT_RECT.x, DEFAULT_RECT.y, size[0], size[1]),
            ANCHOR,
            super::layout::DIALOG_DESIGN,
            scale.screen,
            size,
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(text::SALVAGE),
                TextSource::Authored(text::SALVAGE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::window_styles::WindowKind::Dialog(0x3c),
            [0.0, 0.0],
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("Salvage"));
        // Preference-window id `0x54`.
        tree.anchor_window(window, super::layout::WindowKey(0x54), ANCHOR);
        let prompt = label(tree, window, view.prompt, 0);
        let rows = view
            .rows
            .iter()
            .map(|&key| {
                let row = tree.add(
                    window,
                    FrameSpec::new(Rect::default(), Box::new(RowFrame { selected: false })),
                );
                let name = label(tree, row, key, LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
                (row, name)
            })
            .collect();
        let salvage = button(tree, window, text::SALVAGE);
        let cancel = button(tree, window, text::CANCEL);
        let out = Self {
            window,
            prompt,
            rows,
            salvage,
            cancel,
        };
        let w = size[0] - left - right;
        tree.set_rect(prompt, Rect::new(left, top, w, PROMPT_H));
        for (i, &(row, name)) in out.rows.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "at most four rows")]
            let y = top + PROMPT_H + GAP + ROW_H * i as Unit;
            tree.set_rect(row, Rect::new(left, y, w, ROW_H));
            tree.set_rect(name, Rect::new(GAP, 0.0, (w - GAP).max(0.0), ROW_H));
        }
        let by = size[1] - bottom - button_h;
        tree.set_rect(
            cancel,
            Rect::new(left + w - BUTTON_W, by, BUTTON_W, button_h),
        );
        tree.set_rect(
            salvage,
            Rect::new(left + w - 2.0 * BUTTON_W, by, BUTTON_W, button_h),
        );
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view` (the rows are fixed at open, as the client's).
    pub fn update(&self, tree: &mut Tree, view: &SalvageView) {
        for (i, &(row, _)) in self.rows.iter().enumerate() {
            if let Some(r) = tree.control_mut::<RowFrame>(row) {
                r.selected = view.selected == Some(i);
            }
        }
        if let Some(l) = tree.control_mut::<Label>(self.prompt) {
            l.set_key(view.prompt);
        }
        tree.set_enabled(self.salvage, view.enabled && view.selected.is_some());
        tree.set_enabled(self.cancel, view.enabled);
    }

    /// A notify from the tree.
    #[must_use]
    pub fn notify(&self, tree: &Tree, n: Notify) -> SalvageNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => SalvageNotify::Cancel,
            Notify::Activated(id) if id == self.cancel => SalvageNotify::Cancel,
            Notify::Activated(id) if id == self.salvage && tree.is_enabled(id) => {
                SalvageNotify::Salvage
            }
            Notify::Activated(id) => self
                .rows
                .iter()
                .position(|&(r, _)| r == id)
                .map_or(SalvageNotify::Pass(n), SalvageNotify::Row),
            _ => SalvageNotify::Pass(n),
        }
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}
