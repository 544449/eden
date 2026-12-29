//! The Dye dialog (`Dye`), opened by dropping a dye on an item in the Inventory
//! Bags. The window shows; the host (`eden-cli`'s inventory host) keeps the
//! dialog's state (`eden_client::dye_dialog`) and sends the order.
//!
//! - [`DyeWindow::open`]: `Apply`, `Cancel`, the four dye slots, the `Preview`
//!   doll and the mix warning (a text in `0xfffc423b`).
//! - [`DyeWindow::layout`]: their placement by `[GmView-Dye]`.
//! - [`DyeSlot`]: the dye's image in an item slot. A press on a filled slot
//!   drags its dye out and empties the slot; its tip is the dye's colour names.
//! - [`DyeView`]: the slots' dyes and the warning text; Apply is enabled only
//!   without one.
//! - [`DyeWindow::set_tips`]: each slot's colour names (the host's texts).
//! - [`DyeNotify`]: a slot pressed, Apply, Cancel.
//!
//! The window's grip stops at [`MAX_SIZE`] (400x600).
//!
//! Divergences, recorded: the warning starts 6 units higher than its form
//! row.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::forms::plain::PlainForms;
use super::guild_window::parts::form_rect;
use super::hair_stylist::{PreviewGround, add, button, clip_in, label, lift_in};
use super::inventory::{SlotItem, draw_slot};
use super::skills_window::parts::BorderBox;
use super::text::LabelText;
use super::viewport::ViewportFrame;
use super::widgets::label::Label;
use super::widgets::tooltip::{TipPlacement, draw_line_tip_placed, side};
use super::widgets::window_frame::{Window, client_border};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit, ViewportId,
};

/// The dialog's index among the floating dialogs.
pub const DIALOG_INDEX: u32 = 11;
/// The frame code.
pub const DIALOG_CODE: u32 = 0x1e;
/// The window's style.
pub const WINDOW_STYLE: u32 = 0x559;
/// `[GmView-Dialog] Dye = 400,60,290,380,lt,290,380`.
pub const DEFAULT_RECT: Rect = Rect::new(400.0, 60.0, 290.0, 380.0);
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [290.0, 380.0];
/// The maximum size: a grip drag stops at it.
pub const MAX_SIZE: [Unit; 2] = [400.0, 600.0];
/// The `Preview` doll's 3D scene (Eden's number).
pub const DYE_DOLL: ViewportId = ViewportId(0x2700);
/// The slots.
pub const SLOTS: usize = 4;
/// The form.
const FORM: &str = "GmView-Dye";
/// The slots' form rows.
const SLOT_ROWS: [&str; SLOTS] = ["Dye1", "Dye2", "Dye3", "Dye4"];
/// `MixWarning`'s colour.
const WARN_COLOUR: [u8; 4] = [0xfc, 0x42, 0x3b, 0xff];
/// How far the warning reaches up into the form's 8-unit gap under the
/// doll (OURS).
const WARN_LIFT: Unit = 6.0;

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DyeView {
    /// The slots' dyes.
    pub slots: [Option<SlotItem>; SLOTS],
    /// The warning's text id; `None` enables Apply.
    pub warning: Option<u32>,
}

/// What the window reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DyeNotify {
    /// Slot `0..4` pressed while filled: empty it.
    Empty(usize),
    /// `Apply`.
    Apply,
    /// `Cancel` or the close box.
    Close,
}

/// One dye slot: an item slot showing its dye.
#[derive(Debug, Default)]
pub struct DyeSlot {
    item: Option<SlotItem>,
    tip: Option<StringKey>,
    /// The dye a press lifted out, dragged until the release.
    carried: Option<SlotItem>,
}

/// The slot tip's placement: above the slot, offset `(-20, -20)`.
const SLOT_TIP: TipPlacement = TipPlacement {
    anchor: side::TOP | side::RIGHT,
    pivot: side::BOTTOM | side::LEFT,
    offset: [-20.0, -20.0],
};

impl DyeSlot {
    /// The dye shown, or none.
    pub fn set_item(&mut self, item: Option<SlotItem>) {
        self.item = item;
    }

    /// The tip, or none.
    pub fn set_tip(&mut self, tip: Option<StringKey>) {
        self.tip = tip;
    }

    /// The dye being dragged out of the slot.
    #[must_use]
    pub const fn carried(&self) -> Option<SlotItem> {
        self.carried
    }
}

impl Control for DyeSlot {
    fn kind(&self) -> &'static str {
        "dye_slot"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::inventory::style::STACK_COUNT;
        draw_slot(
            self.item.as_ref(),
            None,
            STACK_COUNT,
            view.rect,
            out,
            res,
            view.scale,
        );
        if view.hovered
            && self.item.is_some()
            && let Some(key) = self.tip
        {
            draw_line_tip_placed(out, res, view.scale, view.rect, &SLOT_TIP, &[key]);
        }
    }

    /// A press on a filled slot drags its dye out and empties the slot
    /// (the host's); the release drops it nowhere.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(_) if self.item.is_some() => {
                self.carried = self.item;
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Release { .. } => {
                self.carried = None;
                None
            }
            _ => None,
        }
    }
}

/// The open window.
#[derive(Debug)]
pub struct DyeWindow {
    /// The window.
    pub window: FrameId,
    /// `Dye1`..`Dye4`.
    pub slots: [FrameId; SLOTS],
    preview_ground: FrameId,
    /// `Preview`.
    pub preview: FrameId,
    preview_box: FrameId,
    /// `MixWarning`.
    pub warning: FrameId,
    /// `Apply`.
    pub apply: FrameId,
    /// `Cancel`.
    pub cancel: FrameId,
    forms: Option<UiForms>,
}

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[GmView-Dye] 260 340
56 Dye1:56 Preview
56 Dye2:56 Preview
56 Dye3:56 Preview
56 Dye4:56 Preview
*  .:56 Preview
30 MixWarning
30 . Apply~:90 Cancel~:90",
);

/// Whether `r` holds `p` (half-open on the far edges).
fn holds(r: Rect, p: [Unit; 2]) -> bool {
    p[0] >= r.x && p[0] < r.x + r.w && p[1] >= r.y && p[1] < r.y + r.h
}

impl DyeWindow {
    /// Opens the window at its dialog row's place showing `view`.
    pub fn open(tree: &mut Tree, forms_given: Option<&UiForms>, view: &DyeView) -> Self {
        let screen = tree.scale().screen;
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let size = [DEFAULT_RECT.w.min(screen[0]), DEFAULT_RECT.h.min(screen[1])];
        let rect = super::layout::dialog_default(
            DEFAULT_RECT,
            super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
            super::layout::DIALOG_DESIGN,
            screen,
            size,
        );
        // OURS: moved in so the window stays on the screen.
        let rect = Rect::new(
            rect.x.min(screen[0] - rect.w).max(0.0),
            rect.y.min(screen[1] - rect.h).max(0.0),
            rect.w,
            rect.h,
        );
        let title = eden_client::dye_dialog::text::TITLE;
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(title),
                TextSource::Authored(title),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(
            super::window_styles::dialog(DIALOG_CODE)
                .nonclient_min(top, MIN_SIZE)
                .with_max(MAX_SIZE),
        );
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(DIALOG_CODE), Some("Dye"));
        let apply = button(tree, window, eden_client::dye_dialog::text::APPLY);
        let cancel = button(tree, window, eden_client::dye_dialog::text::CANCEL);
        let slots = std::array::from_fn(|_| add(tree, window, Box::new(DyeSlot::default())));
        let preview_ground = add(tree, window, Box::new(PreviewGround::new()));
        tree.set_mouse_enabled(preview_ground, false);
        let preview = add(tree, window, Box::new(ViewportFrame::new(DYE_DOLL, true)));
        let preview_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(preview_box, false);
        let warning = label(tree, window, StringKey::Id(0));
        if let Some(l) = tree.control_mut::<Label>(warning) {
            l.set_colour(Some(WARN_COLOUR));
        }
        let out = Self {
            window,
            slots,
            preview_ground,
            preview,
            preview_box,
            warning,
            apply,
            cancel,
            forms: forms_given.filter(|f| f.form(FORM).is_some()).cloned(),
        };
        out.update(tree, view);
        out.layout(tree);
        tree.raise_top_level(window);
        out
    }

    /// Projects `view`.
    pub fn update(&self, tree: &mut Tree, view: &DyeView) {
        for (&id, item) in self.slots.iter().zip(&view.slots) {
            if let Some(s) = tree.control_mut::<DyeSlot>(id) {
                s.set_item(*item);
            }
        }
        if let (Some(l), Some(text)) = (tree.control_mut::<Label>(self.warning), view.warning) {
            l.set_key(StringKey::Id(text));
        }
        tree.set_visible(self.warning, view.warning.is_some());
        tree.set_enabled(self.apply, view.warning.is_none());
    }

    /// Places the children by `[GmView-Dye]`.
    pub fn layout(&self, tree: &mut Tree) {
        let forms = PLAIN.or(self.forms.as_ref(), FORM);
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let body = Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        );
        let root = tree.scale().screen;
        let size = [body.w, body.h];
        let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
        let rect_of = |ctl: &'static str, native: [Unit; 2]| {
            form_rect(forms, FORM, ctl, size, native, root).map(at)
        };
        let button_h = super::widgets::button::native_height(tree.scale());
        for (&id, ctl) in self.slots.iter().zip(SLOT_ROWS) {
            if let Some(r) = rect_of(ctl, [0.0; 2]) {
                tree.set_rect(id, clip_in(r, body));
            }
        }
        for (ctl, id) in [
            ("Preview", self.preview_ground),
            ("Preview", self.preview),
            ("Preview", self.preview_box),
        ] {
            if let Some(r) = rect_of(ctl, [0.0; 2]) {
                tree.set_rect(id, clip_in(r, body));
            }
        }
        // OURS: the warning reaches up into the gap under the doll, so a
        // German warning's second line stays inside it at the small sizes.
        if let Some(r) = rect_of("MixWarning", [0.0; 2]) {
            let r = Rect::new(r.x, r.y - WARN_LIFT, r.w, r.h + WARN_LIFT);
            tree.set_rect(self.warning, clip_in(r, body));
        }
        for (ctl, id) in [("Apply", self.apply), ("Cancel", self.cancel)] {
            if let Some(r) = rect_of(ctl, [0.0, button_h]) {
                tree.set_rect(id, lift_in(Rect::new(r.x, r.y, r.w, button_h), body));
            }
        }
    }

    /// `n` as the window's; `None` when not its.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> Option<DyeNotify> {
        Some(match n {
            Notify::Activated(id) if id == self.apply => DyeNotify::Apply,
            Notify::Activated(id) if id == self.cancel => DyeNotify::Close,
            Notify::CloseClicked(id) if id == self.window => DyeNotify::Close,
            Notify::Resized(id) if id == self.window => {
                self.layout(tree);
                return None;
            }
            Notify::Activated(id) => DyeNotify::Empty(self.slots.iter().position(|&s| s == id)?),
            _ => return None,
        })
    }

    /// The slot under `point` (absolute), for a dye dropped on the window.
    #[must_use]
    pub fn slot_under(&self, tree: &Tree, point: [Unit; 2]) -> Option<usize> {
        self.slots
            .iter()
            .position(|&id| tree.abs_rect(id).is_some_and(|r| holds(r, point)))
    }

    /// The slots' tips (their dyes' colour names); `None`: no tip.
    pub fn set_tips(&self, tree: &mut Tree, tips: [Option<StringKey>; SLOTS]) {
        for (&id, tip) in self.slots.iter().zip(tips) {
            if let Some(s) = tree.control_mut::<DyeSlot>(id) {
                s.set_tip(tip);
            }
        }
    }

    /// The dye being dragged out of a slot, for the drag image.
    #[must_use]
    pub fn carried(&self, tree: &mut Tree) -> Option<SlotItem> {
        self.slots
            .iter()
            .find_map(|&id| tree.control_mut::<DyeSlot>(id)?.carried())
    }

    /// Whether `point` (absolute) is over `Preview`, for an item dropped on
    /// the doll.
    #[must_use]
    pub fn preview_under(&self, tree: &Tree, point: [Unit; 2]) -> bool {
        tree.abs_rect(self.preview).is_some_and(|r| holds(r, point))
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
