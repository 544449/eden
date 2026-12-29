//! The guild lord's Add Service page: service 5 in the merchant window, with
//! its list of services and the selected service's card. The rules are
//! `eden_client::vendor::guild_service`'s.
//!
//! - [`GuildServiceWindow::open`]: the vendor window, the NPC's name, one tab captioned
//!   `0x3d4`; help `0x3d9`, Add `0x3d6`, Exit `0x3c7`, the bordered list, the card.
//! - [`page_layout`]: the help at the top and a blank line; Exit then Add from the bottom right
//!   (margins `{4, 120}`); the card (150) above them unless taller than half of what is left;
//!   the list in the rest.
//! - [`row_layout`]: an entry: the selection over the row, 4 / 2, the icon 24 × 24, 4, the cost
//!   or the owned mark at the right, the name in between two lines high; height `max(24, 2 ·
//!   line) + 4`.
//! - [`card_layout`]: the card: a 64-unit band (icon 64 × 64, 4, 10 off the right, the cost /
//!   owned mark, the name two lines high in text style 7), a line, the description.
//! - the row's look: the selection; the name `0xffffeab8` selected, `0xfff0f0f0` else.
//! - the icons: an atlas of 14 cells, 64 × 64 in 256 × 256.
//!
//! Eden's divergences: a window of its own with the merchant window's chrome
//! (one tab); the cost and owned marks
//! are [`MARK_W`] wide (the client gives them their native width); the
//! description is not in a scrolling view; no Add tips (`0x3d8` / `0x3d7`) and
//! no Add on a double click.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::super::dlg_msg::MsgBox;
use super::super::inventory::gold::GoldDisplay;
use super::super::measure::{Measure, label_size};
use super::super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::super::skin::{self, ImageCell};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button;
use super::super::widgets::drop_list::selection_art;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::tab::Tab;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameView, Notify, Rect, Resources, TextSource,
    Tree, Unit,
};
use super::{DEFAULT_RECT, GOLD_LABEL, MIN_SIZE, add, button, label, open_vendor_frame};

/// The service atlas.
pub const ATLAS: u32 = 175_137;
/// Its cell (`{64, 64}`) and sheet (`{256, 256}`).
const ATLAS_CELL: [u32; 2] = [64, 64];
const ATLAS_SHEET: [u32; 2] = [256, 256];
/// The buttons' least width.
pub const BUTTON_W: Unit = 120.0;
/// The card's height.
pub const CARD_H: Unit = 150.0;
/// The card's icon band and icon side.
pub const CARD_ICON: Unit = 64.0;
/// An entry's icon side.
pub const ROW_ICON: Unit = 24.0;
/// An entry's least height before its padding (`max(24, 2 · line)`).
const ROW_MIN_H: Unit = 24.0;
/// An entry's padding: 4 left and right, 2 above and below.
const ROW_PAD: [Unit; 2] = [4.0, 2.0];
/// The gap after an icon and before a right-hand mark.
const GAP: Unit = 4.0;
/// The card's right inset.
const CARD_RIGHT: Unit = 10.0;
/// The cost's and the owned mark's width (assumed: the merchant row's `Gold`
/// width).
pub const MARK_W: Unit = 80.0;
/// The owned mark's text style.
const OWNED_STYLE: u32 = 4;
/// The card name's text style (7).
const CARD_NAME_STYLE: u32 = 7;
/// A selected entry's name (`0xffffeab8`) …
const NAME_SELECTED: [u8; 4] = GOLD_LABEL;
/// … and an unselected one's (`0xfff0f0f0`).
const NAME_IDLE: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The selection art grows the rect by 2 on each side.
const SELECTION_GROW: Unit = 2.0;

/// One service as the list and the card show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceView {
    /// Its name.
    pub name: StringKey,
    /// Its atlas cell; `None` hides the icon.
    pub cell: Option<u32>,
    /// Its gold cost.
    pub cost: u32,
    /// The guild owns it: the owned mark in place of the cost.
    pub owned: bool,
}

/// What the page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuildServiceView {
    /// The NPC's name.
    pub title: StringKey,
    /// The listed services.
    pub rows: Vec<ServiceView>,
    /// The selected row.
    pub selected: Option<usize>,
    /// The selected service's description (the card).
    pub description: Option<StringKey>,
    /// Add is enabled.
    pub add_enabled: bool,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuildServiceNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// A row picked.
    Row(usize),
    /// Add clicked while enabled.
    Add,
    /// Exit or the close box.
    Exit,
}

/// The page's rects in its body (absolute, the window's client space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageRects {
    /// The help line.
    pub help: Rect,
    /// The bordered list.
    pub list: Rect,
    /// The card, when it fits.
    pub card: Option<Rect>,
    /// Add.
    pub add: Rect,
    /// Exit.
    pub exit: Rect,
}

/// The page's layout in `body`: the help `help_h` tall, a
/// blank `line`, the buttons `button_h` tall at the bottom right.
#[must_use]
pub fn page_layout(body: Rect, help_h: Unit, line: Unit, button_h: Unit) -> PageRects {
    let help = Rect::new(body.x, body.y, body.w, help_h);
    let top = body.y + help_h + line;
    let bottom = body.y + body.h - button_h;
    let exit = Rect::new(body.x + body.w - BUTTON_W, bottom, BUTTON_W, button_h);
    let add = Rect::new(exit.x - BUTTON_W, bottom, BUTTON_W, button_h);
    let rest = (bottom - top).max(0.0);
    // The card hides when it would take more than half of what is left.
    let card = (CARD_H <= rest * 0.5).then(|| Rect::new(body.x, bottom - CARD_H, body.w, CARD_H));
    let list_bottom = card.map_or(bottom, |c| c.y);
    let list = Rect::new(body.x, top, body.w, (list_bottom - top).max(0.0));
    PageRects {
        help,
        list,
        card,
        add,
        exit,
    }
}

/// An entry's height for a `line`.
#[must_use]
pub fn row_height(line: Unit) -> Unit {
    ROW_MIN_H.max(2.0 * line) + 2.0 * ROW_PAD[1]
}

/// An entry's parts, row-relative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowRects {
    /// The icon.
    pub icon: Rect,
    /// The cost or the owned mark.
    pub mark: Rect,
    /// The name.
    pub name: Rect,
}

/// An entry's layout for a row `w` × `h` and a `line`.
#[must_use]
pub fn row_layout(w: Unit, h: Unit, line: Unit) -> RowRects {
    let [px, py] = ROW_PAD;
    let inner_h = (h - 2.0 * py).max(0.0);
    let icon = Rect::new(px, py + (inner_h - ROW_ICON) * 0.5, ROW_ICON, ROW_ICON);
    let left = px + ROW_ICON + GAP;
    let right = (w - px).max(left);
    let mark = Rect::new(
        (right - MARK_W).max(left),
        py + (inner_h - line) * 0.5,
        MARK_W.min(right - left),
        line,
    );
    let name_h = 2.0 * line;
    let name = Rect::new(
        left,
        py + (inner_h - name_h) * 0.5,
        (mark.x - GAP - left).max(0.0),
        name_h,
    );
    RowRects { icon, mark, name }
}

/// The card's parts, card-relative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardRects {
    /// The icon.
    pub icon: Rect,
    /// The cost or the owned mark.
    pub mark: Rect,
    /// The name.
    pub name: Rect,
    /// The description.
    pub description: Rect,
}

/// The card's layout for a card `w` × `h` and a `line`.
#[must_use]
pub fn card_layout(w: Unit, h: Unit, line: Unit) -> CardRects {
    let icon = Rect::new(0.0, 0.0, CARD_ICON, CARD_ICON);
    let left = CARD_ICON + GAP;
    let right = (w - CARD_RIGHT).max(left);
    let mark = Rect::new(
        (right - MARK_W).max(left),
        (CARD_ICON - line) * 0.5,
        MARK_W.min(right - left),
        line,
    );
    let name_h = 2.0 * line;
    let name = Rect::new(
        left,
        (CARD_ICON - name_h) * 0.5,
        (mark.x - GAP - left).max(0.0),
        name_h,
    );
    let top = CARD_ICON + line;
    let description = Rect::new(0.0, top, w, (h - top).max(0.0));
    CardRects {
        icon,
        mark,
        name,
        description,
    }
}

/// An atlas cell's image.
fn draw_cell(
    cell: Option<u32>,
    rect: Rect,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    if let Some(index) = cell {
        let cell = ImageCell {
            index,
            cell: ATLAS_CELL,
            sheet: ATLAS_SHEET,
        };
        skin::image(
            out,
            res,
            ATLAS,
            Some(cell),
            rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// An entry: the recessed selection and the icon; its
/// texts are child frames.
#[derive(Debug, Default)]
struct ServiceRow {
    cell: Option<u32>,
    selected: bool,
    line: Unit,
}

impl Control for ServiceRow {
    fn kind(&self) -> &'static str {
        "guild_service_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if let Some(art) = selection_art(self.selected, view.hovered) {
            let g = SELECTION_GROW;
            skin::nine_slice(
                out,
                res,
                art,
                Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        let icon = row_layout(r.w, r.h, self.line).icon;
        draw_cell(
            self.cell,
            Rect::new(r.x + icon.x, r.y + icon.y, icon.w, icon.h),
            view,
            out,
            res,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// The card's icon.
#[derive(Debug, Default)]
struct CardIcon {
    cell: Option<u32>,
}

impl Control for CardIcon {
    fn kind(&self) -> &'static str {
        "guild_service_card"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_cell(self.cell, view.rect, view, out, res);
    }
}

/// A row's or the card's texts: the name, the cost, the owned mark.
#[derive(Debug, Clone, Copy)]
struct Texts {
    name: FrameId,
    cost: FrameId,
    owned: FrameId,
}

impl Texts {
    fn open(tree: &mut Tree, parent: FrameId, name_style: u32) -> Self {
        let name = add(
            tree,
            parent,
            Box::new(Label::new(
                LabelText::Client(TextSlot::new(StringKey::Id(0))),
                TextSource::Runtime,
                name_style,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            )),
        );
        tree.set_mouse_enabled(name, false);
        let cost = add(tree, parent, Box::new(GoldDisplay::bare(0, None)));
        tree.set_mouse_enabled(cost, false);
        let owned = add(
            tree,
            parent,
            Box::new(Label::new(
                LabelText::Client(TextSlot::new(StringKey::Id(
                    eden_client::vendor::guild_service::text::OWNED,
                ))),
                TextSource::Runtime,
                OWNED_STYLE,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::RIGHT | LayoutFlags::NO_WRAP),
            )),
        );
        tree.set_mouse_enabled(owned, false);
        Self { name, cost, owned }
    }

    /// The name, the cost or the mark.
    fn set(&self, tree: &mut Tree, v: &ServiceView) {
        if let Some(l) = tree.control_mut::<Label>(self.name) {
            l.set_key(v.name);
        }
        if let Some(g) = tree.control_mut::<GoldDisplay>(self.cost) {
            g.set_amount(v.cost);
        }
        tree.set_visible(self.cost, !v.owned);
        tree.set_visible(self.owned, v.owned);
    }

    fn place(&self, tree: &mut Tree, name: Rect, mark: Rect) {
        tree.set_rect(self.name, name);
        tree.set_rect(self.cost, mark);
        tree.set_rect(self.owned, mark);
    }
}

/// The open window.
#[derive(Debug)]
pub struct GuildServiceWindow {
    /// The window.
    pub window: FrameId,
    tab: FrameId,
    /// The tab's native width, once measured (`super::measure_tabs`).
    tab_widths: Option<Vec<Unit>>,
    help: FrameId,
    list_box: FrameId,
    list: FrameId,
    rows: Vec<(FrameId, Texts)>,
    card: FrameId,
    card_icon: FrameId,
    card_texts: Texts,
    card_desc: FrameId,
    add_button: FrameId,
    exit: FrameId,
    /// The error box.
    error: Option<MsgBox>,
    /// The help's measured height, once its text has landed.
    help_h: Option<Unit>,
    /// A row is chosen (the card shows it).
    chosen: bool,
    /// The size the page was laid out at.
    laid: super::super::window_styles::LaidSize,
}

impl GuildServiceWindow {
    /// Opens the window at the merchant window's form row.
    #[must_use]
    pub fn open(tree: &mut Tree, forms: Option<&UiForms>, view: &GuildServiceView) -> Self {
        let _ = forms;
        let window = open_vendor_frame(tree, view.title, (DEFAULT_RECT, MIN_SIZE));
        let caption = eden_client::vendor::guild_service::text::CAPTION;
        let tab = add(
            tree,
            window,
            Box::new(Tab::new(
                LabelText::client(caption),
                TextSource::Authored(caption),
                true,
            )),
        );
        let help = label(
            tree,
            window,
            StringKey::Id(eden_client::vendor::guild_service::text::HELP),
            0,
        );
        let list_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let list = add(tree, window, Box::new(ScrollView::new(0.0)));
        let card = add(tree, window, Box::new(CardIcon::default()));
        tree.set_mouse_enabled(card, false);
        let card_icon = add(tree, card, Box::new(CardIcon::default()));
        tree.set_mouse_enabled(card_icon, false);
        let card_texts = Texts::open(tree, card, CARD_NAME_STYLE);
        let card_desc = label(tree, card, StringKey::Id(0), 0);
        let add_button = button(tree, window, eden_client::vendor::guild_service::text::ADD);
        let exit = button(tree, window, super::text::EXIT);
        let mut out = Self {
            laid: super::super::window_styles::LaidSize::default(),
            window,
            tab,
            tab_widths: None,
            help,
            list_box,
            list,
            rows: Vec::new(),
            card,
            card_icon,
            card_texts,
            card_desc,
            add_button,
            exit,
            error: None,
            help_h: None,
            chosen: false,
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view` and lays the page out.
    pub fn update(&mut self, tree: &mut Tree, view: &GuildServiceView) {
        while self.rows.len() > view.rows.len() {
            if let Some((frame, _)) = self.rows.pop() {
                tree.remove(frame);
            }
        }
        while self.rows.len() < view.rows.len() {
            let frame = add(tree, self.list, Box::new(ServiceRow::default()));
            let texts = Texts::open(tree, frame, u32::MAX);
            self.rows.push((frame, texts));
        }
        for (i, ((frame, texts), v)) in self.rows.iter().zip(&view.rows).enumerate() {
            let selected = view.selected == Some(i);
            if let Some(r) = tree.control_mut::<ServiceRow>(*frame) {
                r.cell = v.cell;
                r.selected = selected;
            }
            texts.set(tree, v);
            if let Some(l) = tree.control_mut::<Label>(texts.name) {
                l.set_colour(Some(if selected { NAME_SELECTED } else { NAME_IDLE }));
            }
        }
        let chosen = view.selected.and_then(|i| view.rows.get(i));
        if let Some(v) = chosen {
            if let Some(c) = tree.control_mut::<CardIcon>(self.card_icon) {
                c.cell = v.cell;
            }
            self.card_texts.set(tree, v);
        }
        tree.set_visible(self.card_desc, view.description.is_some());
        if let (Some(key), Some(l)) = (view.description, tree.control_mut::<Label>(self.card_desc))
        {
            l.set_key(key);
        }
        tree.set_enabled(self.add_button, view.add_enabled);
        self.chosen = chosen.is_some();
        self.layout(tree);
    }

    /// The help's wrapped height, then the layout. Called each frame with the
    /// resources.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        // A grip drag lays the page out again.
        if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
        let body = self.body(tree);
        super::measure_tabs(tree, res, &[self.tab], &mut self.tab_widths, body);
        let scale = *tree.scale();
        let Some(body) = self.body(tree) else {
            return;
        };
        let label = LabelText::client(eden_client::vendor::guild_service::text::HELP);
        let h = label_size(res, &scale, &label, &[], Measure::wrapped(u32::MAX, body.w))
            .map(|s| s[1])
            .filter(|&h| h > 0.0);
        if h.is_some() && h != self.help_h {
            self.help_h = h;
            self.layout(tree);
        }
    }

    /// The page's body: the client area under the tab.
    fn body(&self, tree: &Tree) -> Option<Rect> {
        // One page: no strip (`super::tab_body`).
        tree.rect(self.window).map(|f| super::tab_body(f, 1))
    }

    fn layout(&self, tree: &mut Tree) {
        self.laid.note(tree, self.window);
        let Some(body) = self.body(tree) else {
            return;
        };
        let scale = *tree.scale();
        let line = super::super::screens::char_select::text_height(u32::MAX, &scale);
        let button_h = button::native_height(&scale);
        // The tab at its text width, as the trader's (the page's size,
        // `super::place_tabs`).
        super::place_tabs(tree, &[self.tab], body, self.tab_widths.as_deref());
        let rects = page_layout(body, self.help_h.unwrap_or(line), line, button_h);
        tree.set_rect(self.help, rects.help);
        tree.set_rect(self.add_button, rects.add);
        tree.set_rect(self.exit, rects.exit);
        // The card is empty until a row is chosen.
        tree.set_visible(self.card, self.chosen && rects.card.is_some());
        if let Some(c) = rects.card {
            tree.set_rect(self.card, c);
            let parts = card_layout(c.w, c.h, line);
            tree.set_rect(self.card_icon, parts.icon);
            self.card_texts.place(tree, parts.name, parts.mark);
            tree.set_rect(self.card_desc, parts.description);
        }
        // The border box, the list inside it.
        tree.set_rect(self.list_box, rects.list);
        let [bl, bt, br, bb] = BOX_BORDER;
        let boxed = rects.list;
        let list = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, list);
        let row_w = (list.w - BAR_WIDTH - CONTENT_GAP).max(0.0);
        let row_h = row_height(line);
        let parts = row_layout(row_w, row_h, line);
        let mut y: Unit = 0.0;
        for &(frame, texts) in &self.rows {
            tree.set_rect(frame, Rect::new(0.0, y, row_w, row_h));
            if let Some(r) = tree.control_mut::<ServiceRow>(frame) {
                r.line = line;
            }
            texts.place(tree, parts.name, parts.mark);
            y += row_h;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
    }

    /// The Add button.
    #[must_use]
    pub const fn add_button(&self) -> FrameId {
        self.add_button
    }

    /// The error box, replacing an earlier one.
    pub fn show_error(&mut self, tree: &mut Tree, text: u32) {
        MsgBox::open_error(&mut self.error, tree, "GuildServiceError", text);
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> GuildServiceNotify {
        // Its button closes the box.
        if self.error.as_ref().is_some_and(|b| b.owns(n)) {
            MsgBox::close_in(&mut self.error, tree);
            return GuildServiceNotify::Consumed;
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => GuildServiceNotify::Exit,
            Notify::Activated(id) if id == self.exit => GuildServiceNotify::Exit,
            Notify::Activated(id) if id == self.add_button => {
                if tree.is_enabled(id) {
                    GuildServiceNotify::Add
                } else {
                    GuildServiceNotify::Consumed
                }
            }
            Notify::Activated(id) => self
                .rows
                .iter()
                .position(|&(f, _)| f == id)
                .map_or(GuildServiceNotify::Pass(n), GuildServiceNotify::Row),
            _ => GuildServiceNotify::Pass(n),
        }
    }

    /// Closes the window and its box.
    pub fn close(mut self, tree: &mut Tree) {
        MsgBox::close_in(&mut self.error, tree);
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page: Exit at the bottom right, Add left of it, the card
    /// above them, the list between the help's blank line and the card.
    #[test]
    fn the_page_stacks_from_the_bottom() {
        let body = Rect::new(0.0, 0.0, 450.0, 400.0);
        let r = page_layout(body, 14.0, 14.0, 32.0);
        assert_eq!(r.exit, Rect::new(330.0, 368.0, 120.0, 32.0));
        assert_eq!(r.add, Rect::new(210.0, 368.0, 120.0, 32.0));
        assert_eq!(r.card, Some(Rect::new(0.0, 218.0, 450.0, CARD_H)));
        assert_eq!(r.list, Rect::new(0.0, 28.0, 450.0, 190.0));
    }

    /// The card hides when it would take more than half of what is left.
    #[test]
    fn a_short_page_drops_the_card() {
        let r = page_layout(Rect::new(0.0, 0.0, 450.0, 300.0), 14.0, 14.0, 32.0);
        assert_eq!(r.card, None);
        assert_eq!(r.list.h, 300.0 - 28.0 - 32.0);
    }

    /// An entry: two lines of name between the icon and the mark;
    /// `max(24, 2 · line) + 4` tall.
    #[test]
    fn an_entry_puts_the_name_between_icon_and_mark() {
        assert_eq!(row_height(10.0), 28.0);
        assert_eq!(row_height(16.0), 36.0);
        let r = row_layout(250.0, 36.0, 16.0);
        assert_eq!(r.icon, Rect::new(4.0, 6.0, ROW_ICON, ROW_ICON));
        assert_eq!(r.mark.x + r.mark.w, 246.0);
        assert_eq!(r.name.x, 32.0);
        assert_eq!(r.name.x + r.name.w, r.mark.x - GAP);
        assert_eq!(r.name.h, 32.0);
    }
}
