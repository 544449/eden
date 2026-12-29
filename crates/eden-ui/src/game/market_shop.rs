//! GWToolbox's compiled-out Market selling windows (`GWMarketWindow.cpp`,
//! `GWMARKET_SELLING_ENABLED 0`): "My Shop" (`DrawMyShopWindow` 1361–1413,
//! `DrawShopItem` 1333–1359) and "Add Shop Item" / "Edit Shop Item"
//! (`DrawEditItemWindow` 1415–1540, `DrawEditWindowMatchingOrders`
//! 1192–1289).
//!
//! - **My Shop**: the status ("Shop Status: Verified" green, else "Shop
//!   Status: Not Verified" orange and "Verify Shop"), then "No items in
//!   shop" or the items under "Item Name" / "Quantity" (250) / "Price" (350)
//!   with an "Edit" button each, then "Add Item" and "Close" (120 wide).
//! - **The item window**: "Item Name", "Description" (several lines, 80
//!   high), "Quantity", "Currency" (Platinum, Ecto, Zkeys, Arms) and "Price
//!   Per" on the left; the market's orders for that name on the right; then
//!   "Save", "Cancel" and, editing an item, "Remove Item" (120 wide).
//!
//! The host (`eden-cli` `world_ui::hud::market_shop_window`) owns the shop.
//!
//! **OURS**: the sizes (GWToolbox's 600 × 400 and 900 × 500 are wider than
//! the Larger interface's screen; here 560 wide, the views' rows fitted to
//! the screen's height), not resizable, centred; the labels left of their
//! boxes (`ImGui` puts them right); the description box's line breaks
//! shown as spaces (the client's edit box; an unedited description is
//! kept as loaded); "Quantity" and "Price Per" as whole
//! numbers with "-" / "+" (`InputFloat(.., 1, 10, "%.0f")`); the currency
//! icons and the orders' relative times not drawn (as the GWMarket window).
//!
//! Source: layout from GWToolbox++ (MIT).

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::form::Form;
use super::layout::frame_flags;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::drop_list::{self, DropList, DropListPopup};
use super::widgets::edit_box::{EditBox, EditStyle};
use super::widgets::label::Label;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

pub use super::market_window::{GREEN, GREY, ORANGE};

/// My Shop's frame name.
pub const MY_SHOP_NAME: &str = "EdenMyShop";
/// The item window's frame name.
pub const ITEM_NAME: &str = "EdenShopItem";
/// The content's width (**OURS**).
pub const WIDTH: Unit = 560.0;
/// `WindowPadding`.
const PAD: Unit = 8.0;
/// An item spacing.
const GAP: Unit = super::form::ROW_GAP;
/// `SameLine(250)`: "Quantity".
const QTY_X: Unit = 250.0;
/// `SameLine(350)`: "Price".
const PRICE_X: Unit = 350.0;
/// `SmallButton("Edit")` at the row's end (**OURS** width).
const EDIT_W: Unit = 60.0;
/// `Button(.., ImVec2(120, 0))`.
pub const BUTTON_W: Unit = 120.0;
/// "Verify Shop" (**OURS** width).
const VERIFY_W: Unit = 120.0;
/// The most item rows My Shop shows before it scrolls (**OURS**).
const SHOP_ROWS: usize = 8;
/// The item window's left column labels' width (**OURS**).
const LABEL_W: Unit = 80.0;
/// A number box's width, its steps beside it (**OURS**).
const NUMBER_W: Unit = 80.0;
/// A step button's width ("-", "+").
const STEP_W: Unit = 28.0;
/// The description box's height (`ImVec2(-1, 80)`).
const DESCRIPTION_H: Unit = 80.0;
/// `name_buffer[256]`.
pub const NAME_UNITS: u32 = 255;
/// `description_buffer[512]`.
pub const DESCRIPTION_UNITS: u32 = 511;
/// A number box's most digits.
const NUMBER_CHARS: u32 = 7;
/// The edit box's digits-only bit.
const EDIT_DIGITS: u32 = 0x80_0000;
/// The most order lines the item window shows before it scrolls (**OURS**).
const ORDER_LINES: usize = 10;
/// A captioned, closable window.
const WINDOW_STYLE: u32 = super::daily_quests::WINDOW_STYLE;
/// The children keep the client area's top-left.
const ANCHOR: u32 = frame_flags::LEFT | frame_flags::TOP;
/// One line, vertically centred.
const ONE_LINE: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);

fn label(tree: &mut Tree, parent: FrameId, r: Rect, text: LabelText) -> FrameId {
    let l = Label::new(text, TextSource::Runtime, u32::MAX, 0, ONE_LINE);
    let id = tree.add_anchored(parent, FrameSpec::new(r, Box::new(l)), ANCHOR);
    tree.set_mouse_enabled(id, false);
    id
}

fn empty_label(tree: &mut Tree, parent: FrameId, r: Rect) -> FrameId {
    label(
        tree,
        parent,
        r,
        LabelText::Client(TextSlot::new(StringKey::Id(0))),
    )
}

fn button(tree: &mut Tree, parent: FrameId, r: Rect, text: LabelText) -> FrameId {
    let b = Button::new(text, TextSource::Runtime, ButtonSkin::Standard);
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(b)), ANCHOR)
}

fn set_label(tree: &mut Tree, id: FrameId, key: StringKey, colour: Option<[u8; 4]>) {
    if let Some(l) = tree.control_mut::<Label>(id) {
        l.set_key(key);
        l.set_colour(colour);
    }
}

fn set_eden(tree: &mut Tree, id: FrameId, text: EdenText, colour: Option<[u8; 4]>) {
    set_label(tree, id, StringKey::Eden { text, num: None }, colour);
}

/// A centred window `h` high (content), titled `title`.
fn open_window(tree: &mut Tree, title: EdenText, h: Unit, name: &'static str) -> FrameId {
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    let size = [left + WIDTH + right, top + h + bottom];
    let screen = tree.scale().screen;
    let spec = FrameSpec::new(
        Rect::new(
            ((screen[0] - size[0]) * 0.5).max(0.0).trunc(),
            ((screen[1] - size[1]) * 0.5).max(0.0).trunc(),
            size[0],
            size[1],
        ),
        Box::new(Window::new(
            LabelText::eden(title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )),
    );
    let root = tree.root();
    let window = tree.add(root, spec);
    // Centred on every screen.
    tree.set_default_anchor(window, 0);
    tree.set_identity(window, None, Some(name));
    window
}

/// How many rows of `pitch` fit under `fixed` content on the screen, at
/// most `want`, at least 1.
fn fit_rows(tree: &Tree, fixed: Unit, pitch: Unit, want: usize) -> usize {
    let [_, top, _, bottom] = client_border(WINDOW_STYLE);
    let room = tree.scale().screen[1] - top - bottom - fixed;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few rows; negative room is 0"
    )]
    let n = (room / pitch).max(0.0).floor() as usize;
    n.clamp(1, want)
}

#[allow(clippy::cast_precision_loss, reason = "a few hundred rows at most")]
fn rows_h(n: usize, pitch: Unit) -> Unit {
    n as Unit * pitch - GAP
}

#[allow(clippy::cast_precision_loss, reason = "a few hundred rows at most")]
fn row_top(i: usize, pitch: Unit) -> Unit {
    i as Unit * pitch
}

/// A scroll view fitted to `content` high.
fn fit(tree: &mut Tree, view: FrameId, content: Unit) {
    let rect = tree.rect(view);
    if let Some(v) = tree.control_mut::<ScrollView>(view) {
        v.set_content_height(content);
        if let Some(r) = rect {
            v.fit(r);
        }
    }
}

/// A view's inner width (its bar kept clear).
const fn inner_w(w: Unit) -> Unit {
    w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP
}

/// What a click on My Shop asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MyShopAction {
    /// "Verify Shop" (`SendAskForCertification`).
    Verify,
    /// Item row `i`'s "Edit".
    Edit(usize),
    /// "Add Item".
    Add,
    /// "Close" or the close box.
    Close,
}

/// One item row's texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShopRowView {
    /// The name.
    pub name: StringKey,
    /// "x%d".
    pub quantity: StringKey,
    /// "%.0f %s" (empty without a price).
    pub price: StringKey,
}

/// The open My Shop.
#[derive(Debug)]
pub struct MyShopWindow {
    /// The window.
    pub window: FrameId,
    /// The status line.
    pub status: FrameId,
    /// "Verify Shop".
    pub verify: FrameId,
    /// "No items in shop".
    pub empty: FrameId,
    view: FrameId,
    /// "Item Name", "Quantity", "Price".
    header: [FrameId; 3],
    rows: Vec<[FrameId; 4]>,
    shown: usize,
    /// "Add Item".
    pub add: FrameId,
    /// "Close".
    pub close: FrameId,
    pitch: Unit,
}

impl MyShopWindow {
    /// Opens it: not verified, no items.
    pub fn open(tree: &mut Tree) -> Self {
        let form = Form::at(tree.scale());
        let pitch = form.pitch();
        // The status row, the view and the buttons' row.
        let fixed = PAD + pitch + pitch + PAD;
        let rows = fit_rows(tree, fixed, pitch, SHOP_ROWS + 1);
        let view_h = rows_h(rows, pitch);
        let window = open_window(tree, EdenText::MarketMyShop, fixed + view_h, MY_SHOP_NAME);
        let inner = WIDTH - 2.0 * PAD;
        let status = empty_label(tree, window, form.row(PAD, PAD, inner - VERIFY_W - GAP));
        let verify = button(
            tree,
            window,
            form.row(PAD + inner - VERIFY_W, PAD, VERIFY_W),
            LabelText::eden(EdenText::MarketVerifyShop),
        );
        let view_top = PAD + pitch;
        let empty = label(
            tree,
            window,
            form.row(PAD, view_top, inner),
            LabelText::eden(EdenText::MarketShopEmpty),
        );
        set_eden(tree, empty, EdenText::MarketShopEmpty, Some(GREY));
        let view = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(PAD, view_top, inner, view_h),
                Box::new(ScrollView::new(0.0)),
            ),
            ANCHOR,
        );
        tree.set_wheel_catch(view, true);
        let header = [
            (0.0, QTY_X - GAP, EdenText::MarketShopItemName),
            (QTY_X, PRICE_X - QTY_X - GAP, EdenText::MarketShopQuantity),
            (PRICE_X, inner_w(inner) - PRICE_X, EdenText::MarketShopPrice),
        ]
        .map(|(x, w, t)| label(tree, view, form.row(x, 0.0, w), LabelText::eden(t)));
        let buttons_y = view_top + view_h + GAP;
        let add = button(
            tree,
            window,
            form.row(PAD, buttons_y, BUTTON_W),
            LabelText::eden(EdenText::MarketShopAddItem),
        );
        let close = button(
            tree,
            window,
            form.row(PAD + BUTTON_W + GAP, buttons_y, BUTTON_W),
            LabelText::eden(EdenText::MarketShopClose),
        );
        let mut out = Self {
            window,
            status,
            verify,
            empty,
            view,
            header,
            rows: Vec::new(),
            shown: 0,
            add,
            close,
            pitch,
        };
        out.set_status(tree, false);
        out.set_rows(tree, &[]);
        out
    }

    /// "Verified" (green) or "Not Verified" (orange) with "Verify Shop".
    pub fn set_status(&self, tree: &mut Tree, verified: bool) {
        let (text, colour) = if verified {
            (EdenText::MarketShopVerified, GREEN)
        } else {
            (EdenText::MarketShopNotVerified, ORANGE)
        };
        set_eden(tree, self.status, text, Some(colour));
        tree.set_visible(self.verify, !verified);
    }

    fn add_row(&mut self, tree: &mut Tree) {
        let form_h = self.pitch - GAP;
        let y = row_top(self.rows.len().saturating_add(1), self.pitch);
        let inner = tree.rect(self.view).map_or(WIDTH, |r| inner_w(r.w));
        let row = |x: Unit, w: Unit| Rect::new(x, y, w, form_h);
        let name = empty_label(tree, self.view, row(0.0, QTY_X - GAP));
        let qty = empty_label(tree, self.view, row(QTY_X, PRICE_X - QTY_X - GAP));
        let price = empty_label(
            tree,
            self.view,
            row(PRICE_X, inner - PRICE_X - EDIT_W - GAP),
        );
        let edit = button(
            tree,
            self.view,
            row(inner - EDIT_W, EDIT_W),
            LabelText::eden(EdenText::MarketShopEdit),
        );
        self.rows.push([name, qty, price, edit]);
    }

    /// The items: none shows "No items in shop", else every row (more
    /// scroll) under the headings.
    pub fn set_rows(&mut self, tree: &mut Tree, rows: &[ShopRowView]) {
        while self.rows.len() < rows.len() {
            self.add_row(tree);
        }
        self.shown = rows.len();
        tree.set_visible(self.empty, rows.is_empty());
        tree.set_visible(self.view, !rows.is_empty());
        fit(
            tree,
            self.view,
            rows_h(rows.len().saturating_add(1), self.pitch),
        );
        for (i, frames) in self.rows.iter().enumerate() {
            let row = rows.get(i);
            for &id in frames {
                tree.set_visible(id, row.is_some());
            }
            if let Some(r) = row {
                set_label(tree, frames[0], r.name, None);
                set_label(tree, frames[1], r.quantity, None);
                set_label(tree, frames[2], r.price, None);
            }
        }
        for &id in &self.header {
            tree.set_visible(id, !rows.is_empty());
        }
    }

    /// Item row `i`'s frames (name, quantity, price, "Edit").
    #[must_use]
    pub fn row(&self, i: usize) -> Option<[FrameId; 4]> {
        self.rows.get(..self.shown)?.get(i).copied()
    }

    /// A tree notify on the window.
    #[must_use]
    pub fn on_notify(&self, n: Notify) -> Option<MyShopAction> {
        match n {
            Notify::CloseClicked(id) | Notify::EscapeClosed(id) if id == self.window => {
                Some(MyShopAction::Close)
            }
            Notify::Activated(id) if id == self.verify => Some(MyShopAction::Verify),
            Notify::Activated(id) if id == self.add => Some(MyShopAction::Add),
            Notify::Activated(id) if id == self.close => Some(MyShopAction::Close),
            Notify::Activated(id) => self
                .rows
                .get(..self.shown)?
                .iter()
                .position(|r| r[3] == id)
                .map(MyShopAction::Edit),
            _ => None,
        }
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The item window's fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShopFields {
    /// "Item Name".
    pub name: Vec<u16>,
    /// "Description".
    pub description: Vec<u16>,
    /// "Quantity".
    pub quantity: u32,
    /// "Currency": 0 Platinum, 1 Ecto, 2 Zkeys, 3 Arms.
    pub currency: usize,
    /// "Price Per".
    pub price: u32,
}

/// What a click on the item window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShopItemAction {
    /// The notify was the window's and needs nothing more (a step, an edit,
    /// the currency list).
    Consumed,
    /// "Save".
    Save,
    /// "Cancel" or the close box.
    Cancel,
    /// "Remove Item".
    Remove,
}

/// The open item window.
#[derive(Debug)]
pub struct ShopItemWindow {
    /// The window.
    pub window: FrameId,
    /// "Item Name"'s box.
    pub name: FrameId,
    /// "Description"'s box.
    pub description: FrameId,
    /// "Quantity"'s box and its "-" / "+".
    pub quantity: (FrameId, [FrameId; 2]),
    /// "Currency".
    pub currency: FrameId,
    /// "Price Per"'s box and its "-" / "+".
    pub price: (FrameId, [FrameId; 2]),
    view: FrameId,
    lines: Vec<FrameId>,
    /// "Save".
    pub save: FrameId,
    /// "Cancel".
    pub cancel: FrameId,
    /// "Remove Item" (editing an item).
    pub remove: Option<FrameId>,
    row_h: Unit,
}

/// The currencies' names (`price_types`).
const CURRENCIES: [EdenText; 4] = [
    EdenText::MarketShopPlatinum,
    EdenText::MarketShopEcto,
    EdenText::MarketShopZkeys,
    EdenText::MarketShopArms,
];

impl ShopItemWindow {
    /// Opens it on `fields`: "Add Shop Item" for a new item, else "Edit
    /// Shop Item" with "Remove Item".
    #[allow(clippy::too_many_lines, reason = "one window, control by control")]
    pub fn open(tree: &mut Tree, new_item: bool, fields: &ShopFields) -> Self {
        let form = Form::at(tree.scale());
        let pitch = form.pitch();
        let col = (WIDTH - 2.0 * PAD - GAP) * 0.5;
        let left_h = 4.0 * pitch + DESCRIPTION_H + GAP - GAP;
        let fixed = PAD + GAP + pitch + PAD;
        let lines = fit_rows(tree, fixed, pitch, ORDER_LINES);
        let view_h = rows_h(lines, pitch).max(left_h);
        let title = if new_item {
            EdenText::MarketShopAddTitle
        } else {
            EdenText::MarketShopEditTitle
        };
        let window = open_window(tree, title, fixed + view_h, ITEM_NAME);
        let field_x = PAD + LABEL_W + GAP;
        let field_w = col - LABEL_W - GAP;
        let mut y = PAD;
        let caption = |tree: &mut Tree, y: Unit, text: EdenText| {
            label(
                tree,
                window,
                form.row(PAD, y, LABEL_W),
                LabelText::eden(text),
            );
        };
        caption(tree, y, EdenText::MarketShopItemName);
        let mut name_box = EditBox::new();
        name_box.set_max_char_count(NAME_UNITS + 1);
        let _ = name_box.set_text(&fields.name);
        let name = tree.add_anchored(
            window,
            FrameSpec::new(form.edit(form.row(field_x, y, field_w)), Box::new(name_box)),
            ANCHOR,
        );
        y += pitch;
        caption(tree, y, EdenText::MarketShopDescription);
        let mut desc_box = EditBox::new();
        desc_box.set_multi_line(true);
        desc_box.set_max_char_count(DESCRIPTION_UNITS + 1);
        let _ = desc_box.set_text(&fields.description);
        let description = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(field_x, y, field_w, DESCRIPTION_H),
                Box::new(desc_box),
            ),
            ANCHOR,
        );
        y += DESCRIPTION_H + GAP;
        let number = |tree: &mut Tree, y: Unit, text: EdenText, n: u32| {
            caption(tree, y, text);
            let mut b = EditBox::new();
            b.set_style(EditStyle::from_bits(EDIT_DIGITS));
            b.set_max_char_count(NUMBER_CHARS + 1);
            b.set_number(n);
            let id = tree.add_anchored(
                window,
                FrameSpec::new(form.edit(form.row(field_x, y, NUMBER_W)), Box::new(b)),
                ANCHOR,
            );
            let steps = ["-", "+"].map(|s| {
                let k = if s == "-" { 0.0 } else { 1.0 };
                let x = field_x + NUMBER_W + GAP + k * (STEP_W + GAP);
                button(
                    tree,
                    window,
                    form.row(x, y, STEP_W),
                    LabelText::Authored(RichText::from_text(s)),
                )
            });
            (id, steps)
        };
        let quantity = number(tree, y, EdenText::MarketShopQuantity, fields.quantity);
        y += pitch;
        caption(tree, y, EdenText::MarketShopCurrency);
        let currency = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(field_x, y, field_w),
                Box::new(DropList::new(
                    CURRENCIES.iter().map(|&t| LabelText::eden(t)).collect(),
                    TextSource::Runtime,
                    fields.currency.min(CURRENCIES.len().saturating_sub(1)),
                )),
            ),
            ANCHOR,
        );
        y += pitch;
        let price = number(tree, y, EdenText::MarketShopPricePer, fields.price);
        let view = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(PAD + col + GAP, PAD, col, view_h),
                Box::new(ScrollView::new(0.0)),
            ),
            ANCHOR,
        );
        tree.set_wheel_catch(view, true);
        let buttons_y = PAD + view_h + GAP;
        let bottom = |tree: &mut Tree, i: Unit, text: EdenText| {
            button(
                tree,
                window,
                form.row(PAD + i * (BUTTON_W + GAP), buttons_y, BUTTON_W),
                LabelText::eden(text),
            )
        };
        let save = bottom(tree, 0.0, EdenText::MarketShopSave);
        let cancel = bottom(tree, 1.0, EdenText::MarketShopCancel);
        let remove = (!new_item).then(|| bottom(tree, 2.0, EdenText::MarketShopRemove));
        tree.set_key_focus_frame(name);
        Self {
            window,
            name,
            description,
            quantity,
            currency,
            price,
            view,
            lines: Vec::new(),
            save,
            cancel,
            remove,
            row_h: form.row_h,
        }
    }

    /// The fields as typed.
    pub fn fields(&self, tree: &mut Tree) -> ShopFields {
        let mut text = |id| {
            tree.control_mut::<EditBox>(id)
                .map_or_default(|e| e.typed_units().to_vec())
        };
        let (name, description) = (text(self.name), text(self.description));
        let mut number = |id| {
            tree.control_mut::<EditBox>(id)
                .and_then(|e| e.number())
                .unwrap_or(0)
        };
        let (quantity, price) = (number(self.quantity.0), number(self.price.0));
        let currency = tree
            .control_mut::<DropList>(self.currency)
            .map_or(0, |d| d.selected());
        ShopFields {
            name,
            description,
            quantity,
            currency,
            price,
        }
    }

    /// "Item Name" set to `units` (as typed).
    pub fn set_name(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.name) {
            let _ = e.set_text(units);
        }
    }

    /// The right column's lines (each its colour, `None` the style's); the
    /// rest hide.
    pub fn set_lines(&mut self, tree: &mut Tree, lines: &[(StringKey, Option<[u8; 4]>)]) {
        let pitch = self.row_h + GAP;
        let w = tree.rect(self.view).map_or(0.0, |r| inner_w(r.w));
        while self.lines.len() < lines.len() {
            let y = row_top(self.lines.len(), pitch);
            let id = empty_label(tree, self.view, Rect::new(0.0, y, w, self.row_h));
            self.lines.push(id);
        }
        fit(tree, self.view, rows_h(lines.len(), pitch));
        for (i, &id) in self.lines.iter().enumerate() {
            let line = lines.get(i);
            tree.set_visible(id, line.is_some());
            if let Some(&(key, colour)) = line {
                set_label(tree, id, key, colour);
            }
        }
    }

    /// The right column's line frames.
    #[must_use]
    pub fn lines(&self) -> &[FrameId] {
        &self.lines
    }

    /// A tree notify: `None` when not the window's.
    pub fn on_notify(&self, tree: &mut Tree, n: Notify) -> Option<ShopItemAction> {
        if let Notify::Activated(id) | Notify::Selected { id, .. } = n {
            let owns = id == self.currency
                || tree
                    .control_mut::<DropListPopup>(id)
                    .is_some_and(|p| p.owner() == self.currency);
            if owns {
                let _ = drop_list::route(tree, n);
                return Some(ShopItemAction::Consumed);
            }
        }
        match n {
            Notify::CloseClicked(id) | Notify::EscapeClosed(id) if id == self.window => {
                Some(ShopItemAction::Cancel)
            }
            Notify::Activated(id) if id == self.save => Some(ShopItemAction::Save),
            Notify::Activated(id) if id == self.cancel => Some(ShopItemAction::Cancel),
            Notify::Activated(id) if Some(id) == self.remove => Some(ShopItemAction::Remove),
            Notify::Activated(id) => {
                for (b, steps) in [self.quantity, self.price] {
                    if let Some(k) = steps.iter().position(|&s| s == id) {
                        if let Some(e) = tree.control_mut::<EditBox>(b) {
                            let n = e.number().unwrap_or(0);
                            e.set_number(if k == 0 {
                                n.saturating_sub(1)
                            } else {
                                n.saturating_add(1)
                            });
                        }
                        return Some(ShopItemAction::Consumed);
                    }
                }
                None
            }
            Notify::EditChanged(id)
                if [self.name, self.description, self.quantity.0, self.price.0].contains(&id) =>
            {
                Some(ShopItemAction::Consumed)
            }
            _ => None,
        }
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
