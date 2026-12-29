//! The Guild Registrar's page: the guild register
//! (service 8) in the merchant window, with its guild name page. The rules are
//! `eden_client::vendor::guild_register`'s.
//!
//! - [`GuildRegisterWindow::open`]: the vendor window, the NPC's name, one tab captioned
//!   `0x3ff`; Accept, Cancel, the name page, the price.
//! - [`page_layout`]: Cancel then Accept from the bottom right (margins `{4, 100}`), the price
//!   above them, the name page in the rest.
//! - [`name_layout`]: the guild name page: top-down, the name label, `line / 2`, the name, `2 ·
//!   line`, the tag label, `line / 2`, the tag.
//! - the fields: labels `0x401` / `0x402`, style 7, `0xffffeab8`; the name and tag fields, the
//!   name taking key focus.
//! - [`GuildRegisterWindow::show_error`]: an error box.
//!
//! Eden's divergences: the name fields are bare edit boxes, their bad units
//! marked by the edit's validator; the client's mode droplist (one mode here),
//! guidelines, rule-check lines and explanation line are not built; the price is
//! a gold display one line tall at the right (assumed placement); the error
//! `0xE` text omits the typed name.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::guild_register::{self as gr, text};

use super::super::dlg_msg::MsgBox;
use super::super::inventory::gold::GoldDisplay;
use super::super::strings::TextSlot;
use super::super::text::LabelText;
use super::super::widgets::button;
use super::super::widgets::edit_box::{self, EditBox, EditStyle};
use super::super::widgets::label::Label;
use super::super::widgets::tab::Tab;
use super::super::{FrameId, Notify, Rect, Resources, TextSource, Tree, Unit};
use super::{DEFAULT_RECT, GOLD_LABEL, MIN_SIZE, add, button, open_vendor_frame};

/// The buttons' least width.
pub const BUTTON_W: Unit = 100.0;
/// The labels' text style.
const LABEL_STYLE: u32 = 7;
/// The price's width (assumed: the merchant row's `Gold` width).
pub const PRICE_W: Unit = 80.0;

/// What the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuildRegisterView {
    /// The NPC's name.
    pub title: StringKey,
    /// The price (`195`'s value).
    pub price: u32,
    /// Accept is enabled.
    pub accept_enabled: bool,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuildRegisterNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled (a field changed, the box acknowledged).
    Consumed,
    /// Accept clicked while enabled.
    Accept,
    /// Cancel or the close box.
    Cancel,
}

/// The page's rects in its body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageRects {
    /// The name page.
    pub names: Rect,
    /// The price.
    pub price: Rect,
    /// Accept.
    pub accept: Rect,
    /// Cancel.
    pub cancel: Rect,
}

/// The page's layout in `body`.
#[must_use]
pub fn page_layout(body: Rect, line: Unit, button_h: Unit) -> PageRects {
    let bottom = body.y + body.h - button_h;
    let cancel = Rect::new(body.x + body.w - BUTTON_W, bottom, BUTTON_W, button_h);
    let accept = Rect::new(cancel.x - BUTTON_W, bottom, BUTTON_W, button_h);
    let price = Rect::new(
        body.x + body.w - PRICE_W,
        (bottom - line).max(body.y),
        PRICE_W.min(body.w),
        line,
    );
    let names = Rect::new(body.x, body.y, body.w, (price.y - body.y).max(0.0));
    PageRects {
        names,
        price,
        accept,
        cancel,
    }
}

/// The name page's rects: the two labels and the two fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NameRects {
    /// `0x401`.
    pub name_label: Rect,
    /// The name.
    pub name: Rect,
    /// `0x402`.
    pub tag_label: Rect,
    /// The tag.
    pub tag: Rect,
}

/// The guild name page's layout in `page`.
#[must_use]
pub fn name_layout(page: Rect, line: Unit, edit_h: Unit) -> NameRects {
    let mut y = page.y;
    let mut take = |h: Unit, gap: Unit| {
        let r = Rect::new(page.x, y, page.w, h);
        y += h + gap;
        r
    };
    let name_label = take(line, line * 0.5);
    let name = take(edit_h, line * 2.0);
    let tag_label = take(line, line * 0.5);
    let tag = take(edit_h, 0.0);
    NameRects {
        name_label,
        name,
        tag_label,
        tag,
    }
}

/// The name field's bad units (`#`).
fn name_marks(units: &[u16]) -> Vec<bool> {
    gr::validate_name(units).bad
}

/// The tag field's bad units.
fn tag_marks(units: &[u16]) -> Vec<bool> {
    gr::validate_tag(units).bad
}

/// One name field's edit: its style, its validator, its buffer.
fn field(style: u32, marks: edit_box::Validator, units: usize) -> Box<EditBox> {
    let mut e = EditBox::new();
    e.set_style(EditStyle::from_bits(style));
    e.set_validator(Some(marks));
    // The max char count counts the terminator.
    e.set_max_char_count(u32::try_from(units.saturating_add(1)).unwrap_or(u32::MAX));
    e.set_tab_stop(true);
    Box::new(e)
}

/// A gold label in style 7.
fn heading(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    let frame = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(StringKey::Id(id))),
            TextSource::Runtime,
            LABEL_STYLE,
            0,
            super::super::text::LayoutFlags(0),
        )),
    );
    if let Some(l) = tree.control_mut::<Label>(frame) {
        l.set_colour(Some(GOLD_LABEL));
    }
    tree.set_mouse_enabled(frame, false);
    frame
}

/// The open window.
#[derive(Debug)]
pub struct GuildRegisterWindow {
    /// The window.
    pub window: FrameId,
    tab: FrameId,
    /// The tab's native width, once measured (`super::measure_tabs`).
    tab_widths: Option<Vec<Unit>>,
    name_label: FrameId,
    name: FrameId,
    tag_label: FrameId,
    tag: FrameId,
    price: FrameId,
    accept: FrameId,
    cancel: FrameId,
    /// The error box.
    error: Option<MsgBox>,
    /// The size the page was laid out at.
    laid: super::super::window_styles::LaidSize,
}

impl GuildRegisterWindow {
    /// Opens the window at the merchant window's place, the name focused.
    #[must_use]
    pub fn open(tree: &mut Tree, forms: Option<&UiForms>, view: &GuildRegisterView) -> Self {
        let _ = forms;
        let window = open_vendor_frame(tree, view.title, (DEFAULT_RECT, MIN_SIZE));
        let tab = add(
            tree,
            window,
            Box::new(Tab::new(
                LabelText::client(text::CAPTION),
                TextSource::Authored(text::CAPTION),
                true,
            )),
        );
        let name_label = heading(tree, window, text::NAME);
        let name = add(
            tree,
            window,
            field(gr::NAME_EDIT_STYLE, name_marks, gr::NAME_UNITS),
        );
        let tag_label = heading(tree, window, text::TAG);
        let tag = add(
            tree,
            window,
            field(gr::TAG_EDIT_STYLE, tag_marks, gr::TAG_UNITS),
        );
        let price = add(tree, window, Box::new(GoldDisplay::bare(view.price, None)));
        tree.set_mouse_enabled(price, false);
        let accept = button(tree, window, text::ACCEPT);
        let cancel = button(tree, window, text::CANCEL);
        let out = Self {
            laid: super::super::window_styles::LaidSize::default(),
            window,
            tab,
            tab_widths: None,
            name_label,
            name,
            tag_label,
            tag,
            price,
            accept,
            cancel,
            error: None,
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        tree.set_key_focus(Some(name));
        out
    }

    /// After a grip drag, the page laid out again at the new
    /// size (for a window no `update` reaches each frame: the shot pages).
    pub fn follow_resize(&self, tree: &mut Tree) {
        if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
    }

    /// Each frame with the resources: the tab at its text width
    /// (`super::measure_tabs`), after a grip drag the page laid out again
    /// ([`Self::follow_resize`]).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.follow_resize(tree);
        let body = self.body(tree);
        super::measure_tabs(tree, res, &[self.tab], &mut self.tab_widths, body);
    }

    /// The page under the tab strip, window-local.
    fn body(&self, tree: &Tree) -> Option<Rect> {
        // One page: no strip (`super::tab_body`).
        tree.rect(self.window).map(|f| super::tab_body(f, 1))
    }

    /// Re-projects `view` and lays the page out.
    pub fn update(&self, tree: &mut Tree, view: &GuildRegisterView) {
        if let Some(g) = tree.control_mut::<GoldDisplay>(self.price) {
            g.set_amount(view.price);
        }
        tree.set_enabled(self.accept, view.accept_enabled);
        self.layout(tree);
    }

    /// The typed name and tag.
    #[must_use]
    pub fn name_and_tag(&self, tree: &mut Tree) -> (Vec<u16>, Vec<u16>) {
        let mut units = |id: FrameId| {
            tree.control_mut::<EditBox>(id)
                .map_or_default(|e| e.typed_units().to_vec())
        };
        let name = units(self.name);
        let tag = units(self.tag);
        (name, tag)
    }

    /// Accept.
    #[must_use]
    pub const fn accept_button(&self) -> FrameId {
        self.accept
    }

    /// The name field (tests).
    #[must_use]
    pub const fn name_field(&self) -> FrameId {
        self.name
    }

    /// The tag field (tests).
    #[must_use]
    pub const fn tag_field(&self) -> FrameId {
        self.tag
    }

    fn layout(&self, tree: &mut Tree) {
        self.laid.note(tree, self.window);
        let Some(body) = self.body(tree) else {
            return;
        };
        let scale = *tree.scale();
        let line = super::super::screens::char_select::text_height(LABEL_STYLE, &scale);
        let rects = page_layout(body, line, button::native_height(&scale));
        // The tab at its text width, as the trader's (the page's size,
        // `super::place_tabs`).
        super::place_tabs(tree, &[self.tab], body, self.tab_widths.as_deref());
        tree.set_rect(self.price, rects.price);
        tree.set_rect(self.accept, rects.accept);
        tree.set_rect(self.cancel, rects.cancel);
        let names = name_layout(rects.names, line, edit_box::native_height(&scale));
        tree.set_rect(self.name_label, names.name_label);
        tree.set_rect(self.name, names.name);
        tree.set_rect(self.tag_label, names.tag_label);
        tree.set_rect(self.tag, names.tag);
    }

    /// The error box, replacing an earlier one.
    pub fn show_error(&mut self, tree: &mut Tree, text: u32) {
        MsgBox::open_error(&mut self.error, tree, "GuildRegisterError", text);
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> GuildRegisterNotify {
        if self.error.as_ref().is_some_and(|b| b.owns(n)) {
            MsgBox::close_in(&mut self.error, tree);
            return GuildRegisterNotify::Consumed;
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => GuildRegisterNotify::Cancel,
            Notify::Activated(id) if id == self.cancel => GuildRegisterNotify::Cancel,
            Notify::Activated(id) if id == self.accept => {
                if tree.is_enabled(id) {
                    GuildRegisterNotify::Accept
                } else {
                    GuildRegisterNotify::Consumed
                }
            }
            _ => GuildRegisterNotify::Pass(n),
        }
    }

    /// Closes the window and its box.
    pub fn close(mut self, tree: &mut Tree) {
        MsgBox::close_in(&mut self.error, tree);
        if tree
            .key_focus()
            .is_some_and(|f| f == self.name || f == self.tag)
        {
            tree.set_key_focus(None);
        }
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page: Cancel at the bottom right, Accept left of it, the price
    /// above them, the names in the rest; the name page top-down with its
    /// half-line and two-line gaps. Fails when the buttons are swapped or the
    /// gaps dropped.
    #[test]
    fn the_page_stacks_from_the_bottom_and_the_names_from_the_top() {
        let r = page_layout(Rect::new(0.0, 0.0, 450.0, 400.0), 14.0, 32.0);
        assert_eq!(r.cancel, Rect::new(350.0, 368.0, 100.0, 32.0));
        assert_eq!(r.accept, Rect::new(250.0, 368.0, 100.0, 32.0));
        assert_eq!(r.price, Rect::new(370.0, 354.0, PRICE_W, 14.0));
        assert_eq!(r.names, Rect::new(0.0, 0.0, 450.0, 354.0));
        let n = name_layout(r.names, 14.0, 22.0);
        assert_eq!(n.name_label.y, 0.0);
        assert_eq!(n.name.y, 21.0);
        assert_eq!(n.tag_label.y, 21.0 + 22.0 + 28.0);
        assert_eq!(n.tag.y, n.tag_label.y + 21.0);
    }
}
