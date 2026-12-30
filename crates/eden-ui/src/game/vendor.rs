//! The merchant window: the vendor window with its Buy and Sell pages, placed
//! from the forms file (96337).
//!
//! | Here | What it is |
//! |---|---|
//! | the window | `[GmView-Vendor]`, the NPC's name as title |
//! | the tabs | one page per service message, with its own caption |
//! | the Buy page | the `VnBuy` form |
//! | the Sell page | the `VnSell` form; its list is `[VnPlayerInventory]` |
//! | a row | `[VnBuy-Item]` / `[VnSell-Item]`: icon, name, (count), price |
//! | the detail | `[Vn*-Item-Detail]`: name, total, description ([`PageView::detail_desc`]) |
//! | the success sound | [`VendorWindow::play`], from `eden_client::vendor` |
//! | the list border | the skills window's [`BorderBox`], the list inset by [`BOX_BORDER`] |
//! | the bag selector | `[VnPlayerInventory] BagSelect`: a 32 × 32 check button per bag |
//! | the bag groups | a header (style 8) over each bag's rows; hidden while its button is off |
//! | the error box | a message box on the page: [`VendorWindow::show_error`] |
//! | the sale confirm | string `0x8dcf` around the name, yes `0x19` / no `0x1a` |
//! | the crafter page | the `VnCraft` form; material cells ([`craft`]) |
//! | the trader's profession buttons | eleven radio buttons at `[VnTradeBuy] profBtn0..10` |
//!
//! Eden's divergences: the tab strip's height; the description's scroll (the
//! text is drawn in the form's rect); the bag buttons' tips (the bag's name;
//! `0x412` for equipped) and their row's layout (left to right, no gap:
//! assumed); a double click (no event: a row press selects); the boxes are
//! centred on the screen, not children of the page; `GoldInv` is drawn as the
//! gold ([`super::inventory::gold::GoldDisplay`]).
//!
//! [`BorderBox`]: super::skills_window::parts::BorderBox
//! [`BOX_BORDER`]: super::skills_window::parts::BOX_BORDER
//! [`MsgBox`]: super::dlg_msg::MsgBox

use std::cell::Cell;

// The account-name page (service 0).
pub mod acct_name;
pub mod craft;
// The faction donation page.
pub mod guild_faction;
pub mod guild_register;
pub mod guild_service;
pub mod guild_tabard;
// The Priest's item page, a page of the unlock window.
// The Priest's hero page.
pub mod unlock_hero;
pub mod unlock_item;
pub mod unlock_skill;
// The skill tome window (the unlock page's list).
pub mod skill_tome;
// The Signet of Capture dialog (the same list).
#[cfg(test)]
mod resize_tests;
pub mod skill_capture;
mod skill_list;
// The skill trainer's cost line (its page is the unlock window's).
mod training_cost;

use eden_client::ui_art::ItemDye;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::dlg_msg::MsgBox;
use super::forms::plain::PlainForms;
use super::guild_window::parts::form_rect;
use super::inventory::gold::GoldDisplay;
use super::measure::{Measure, label_size};
use super::skills_window::parts::{BOX_BORDER, BorderBox, ImageList};
use super::skin;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin, ButtonState};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::Tab;
use super::widgets::tooltip::{TipPlacement, TipSlots, draw_line_tip_kept, side as tip_side};
use super::widgets::window_frame::{Window, add_window, client_border};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiSound, Unit,
};

/// The window's style word.
pub const WINDOW_STYLE: u32 = 0x159;
/// `[GmView-Vendor] Vendor = 262,134,470,500, (no lock), 470,400`.
pub const DEFAULT_RECT: Rect = Rect::new(262.0, 134.0, 470.0, 500.0);
/// The same row's `SizeMin`.
pub const MIN_SIZE: [Unit; 2] = [470.0, 400.0];
/// The tab strip's height: `options::TAB_HEIGHT`.
const TAB_H: Unit = 26.0;
/// The first tab's x in the strip.
const TAB_STRIP_X: Unit = 8.0;
/// The page reaching this far up into the strip.
const PAGE_OVERLAP: Unit = 2.0;

/// The page's frames' rect for `body`, the rect right under the tab strip:
/// the page item there ([`PAGE_OVERLAP`] up into the strip) inside its
/// client border ([`super::widgets::page_item::page_item_client`]), so the
/// page's first line sits below the tabs, not against them.
pub(super) fn page_client(body: Rect) -> Rect {
    let page_y = body.y - PAGE_OVERLAP;
    let c = super::widgets::page_item::page_item_client(body.w, body.h + PAGE_OVERLAP);
    Rect::new(body.x + c.x, page_y + c.y, c.w, c.h)
}

/// [`page_client`]'s top only: `body` below the page item's top border, its
/// sides and bottom kept (a page with no height to spare).
pub(super) fn page_top(body: Rect) -> Rect {
    let top = page_client(body).y - body.y;
    Rect::new(body.x, body.y + top, body.w, (body.h - top).max(0.0))
}

/// Whether a strip of `tabs` pages shows: the client hides the buttons while
/// there are fewer than two pages.
pub(super) fn strip_shown(tabs: usize) -> bool {
    tabs >= 2
}

/// The client under a strip of `tabs` pages, window-local: the page takes
/// the whole client when the strip hides ([`strip_shown`]).
pub(super) fn tab_body(frame: Rect, tabs: usize) -> Rect {
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    let w = (frame.w - left - right).max(0.0);
    let h = (frame.h - top - bottom).max(0.0);
    let strip = if strip_shown(tabs) { TAB_H } else { 0.0 };
    Rect::new(left, top + strip, w, (h - strip).max(0.0))
}

/// The tabs' native widths (the label plus the tab's border), `None` while a
/// label is pending.
fn tab_widths(tree: &mut Tree, res: &mut Resources, tabs: &[FrameId]) -> Option<Vec<Unit>> {
    let scale = *tree.scale();
    tabs.iter()
        .map(|&id| {
            tree.control_mut::<Tab>(id)
                .and_then(|t| t.native_width(res, &scale, id))
        })
        .collect()
}

/// The page's size over the strip above `body`: each tab at its native width
/// from [`TAB_STRIP_X`], no gap, capped only when they overflow
/// ([`super::widgets::tab::tab_cells`]); equal cells until every width is had.
fn place_tabs(tree: &mut Tree, tabs: &[FrameId], body: Rect, widths: Option<&[Unit]>) {
    let shown = strip_shown(tabs.len());
    for &id in tabs {
        tree.set_visible(id, shown);
    }
    let strip = Rect::new(
        body.x + TAB_STRIP_X,
        body.y - TAB_H,
        (body.w - TAB_STRIP_X).max(0.0),
        TAB_H,
    );
    for (&id, cell) in tabs
        .iter()
        .zip(super::widgets::tab::tab_cells(strip, tabs.len(), widths))
    {
        tree.set_rect(id, cell);
    }
}

/// Measures `tabs` and, when their widths changed from `widths`, keeps the new
/// ones and lays the tabs again over `body`.
fn measure_tabs(
    tree: &mut Tree,
    res: &mut Resources,
    tabs: &[FrameId],
    widths: &mut Option<Vec<Unit>>,
    body: Option<Rect>,
) {
    let measured = tab_widths(tree, res, tabs);
    if measured.is_some() && measured != *widths {
        *widths = measured;
        if let Some(body) = body {
            place_tabs(tree, tabs, body, widths.as_deref());
        }
    }
}
/// `[VnBuy-Item]` / `[VnSell-Item]` `DefSize 250,28`: a row.
const ROW_H: Unit = 28.0;
/// `Selection 0,0,250,26` in a row of 28: its insets `{l, t, r, b}`.
const ITEM_SELECTION: [Unit; 4] = [0.0, 0.0, 0.0, 2.0];
/// `[VnSell-Item]`'s `Selection 2,0,244,26`.
const SELL_SELECTION: [Unit; 4] = [2.0, 0.0, 4.0, 2.0];
/// The item icon's width over its height.
const ICON_ASPECT: Unit = 0.8125;
/// The quantity edit's length.
const QUANTITY_CHARS: u32 = 10;
/// The quantity frame's `TxtLabel` text.
const QUANTITY_LABEL: u32 = 0x414;
/// The quantity frame's form (its label, `Edit` and `Spinner`).
const QUANTITY_FORM: &str = "VnQuantity";
/// A bag button's side.
const BAG_BUTTON: Unit = 32.0;
/// The bag buttons' sheet: 20 cells of 32 × 32 in 256 × 128.
const BAG_IMAGES: ImageList = ImageList {
    file: 116_978,
    cell: [32, 32],
    sheet: [256, 128],
};
/// The hover overlay: its whole 32 × 32, `Mod2x`, while the button has the
/// mouse focus.
const BAG_HOVER: u32 = 134_700;
/// A bag header's text style.
const HEADER_STYLE: u32 = 8;
/// A profession button's native side (the form gives `0,0`).
const PROFESSION_BUTTON: Unit = 32.0;
/// OURS, on the mobile interface: the room between the list and what stands
/// above it, and between the help and the gold label.
const MOBILE_LIST_GAP: Unit = 4.0;
/// The profession buttons' sheet, layer 0: 22 cells of 32 × 32 in 256 × 128.
const PROFESSION_IMAGES: ImageList = ImageList {
    file: 152_638,
    cell: [32, 32],
    sheet: [256, 128],
};
/// The checked overlay, layer 1.
const PROFESSION_CHECKED: u32 = 152_641;
/// The mouse-focus overlay, layer 2: [`Blend::Mod2x`].
const PROFESSION_HOVER: u32 = 152_639;
/// A profession's idle cell in the icon sheet, by profession id 0 … 11 (0 and 11
/// share cell 20); the pushed cell is the next.
const PROFESSION_CELLS: [u32; 12] = [20, 0, 2, 10, 8, 4, 6, 12, 14, 18, 16, 20];
/// The buttons' form controls, in order
/// (`eden_client::vendor::trader::PROFESSION_BUTTONS`).
const PROFESSION_CONTROLS: [&str; 11] = [
    "profBtn0",
    "profBtn1",
    "profBtn2",
    "profBtn3",
    "profBtn4",
    "profBtn5",
    "profBtn6",
    "profBtn7",
    "profBtn8",
    "profBtn9",
    "profBtn10",
];

/// A profession's cell, `pushed` the press drawn.
#[must_use]
pub fn profession_image(profession: u8, pushed: bool) -> u32 {
    let base = PROFESSION_CELLS
        .get(usize::from(profession))
        .copied()
        .unwrap_or(0);
    base | u32::from(pushed)
}

/// A bag button's cell: the bag's base (bag 1 → 4, 2 → 8, 3 → 12, equipped →
/// 16, bags 0 and 4 → 0) OR the state (disabled 1; pushed: checked 3 else 1;
/// else checked 2 else 0).
#[must_use]
pub const fn bag_image(bag: u8, enabled: bool, pushed: bool, checked: bool) -> u32 {
    let base = match bag {
        1 => 4,
        2 => 8,
        3 => 12,
        eden_client::vendor::bags::EQUIPPED => 16,
        _ => 0,
    };
    let state = if !enabled {
        1
    } else if pushed {
        if checked { 3 } else { 1 }
    } else if checked {
        2
    } else {
        0
    };
    base | state
}

/// The client strings.
pub mod text {
    /// The Buy page's help.
    pub const BUY_HELP: u32 = 0x3c5;
    /// "Buy": the Buy button and the Buy tab.
    pub const BUY: u32 = 0x3c4;
    /// The Sell page's help.
    pub const SELL_HELP: u32 = 0x416;
    /// "Sell": the Sell button and the Sell tab.
    pub const SELL: u32 = 0x415;
    /// "Exit" (both pages).
    pub const EXIT: u32 = 0x3c7;
    /// The gold label (colour [`super::GOLD_LABEL`]).
    pub const GOLD: u32 = 0x413;
    /// The trader Buy tab.
    pub const TRADE_BUY_TAB: u32 = 0x419;
    /// The trader Sell tab.
    pub const TRADE_SELL_TAB: u32 = 0x420;
    /// The trader Buy page's help.
    pub const TRADE_BUY_HELP: u32 = 0x41b;
    /// The trader Buy page's Request Quote.
    pub const TRADE_BUY_QUOTE: u32 = 0x41a;
    /// The trader Buy page's quote help.
    pub const TRADE_BUY_QUOTE_HELP: u32 = 0x41c;
    /// The trader Sell page's help.
    pub const TRADE_SELL_HELP: u32 = 0x422;
    /// The trader Sell page's Request Quote.
    pub const TRADE_SELL_QUOTE: u32 = 0x421;
    /// The trader Sell page's quote help.
    pub const TRADE_SELL_QUOTE_HELP: u32 = 0x423;
    /// "Craft": the Craft button and the crafter tab.
    pub const CRAFT: u32 = 0x3cc;
    /// The crafter page's help.
    pub const CRAFT_HELP: u32 = 0x3cf;
}

/// The gold label's colour (`0xffffeab8`).
pub const GOLD_LABEL: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];

/// The page kind, by transaction type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    /// The merchant's Buy.
    Buy,
    /// The merchant's Sell.
    Sell,
    /// The trader's Buy.
    TradeBuy,
    /// The trader's Sell.
    TradeSell,
    /// The crafter.
    Craft,
    /// The weaponsmith (form `VnCustomize`).
    Customize,
    /// The collector (laid out in code; [`CollectView`]).
    Collect,
}

impl PageKind {
    /// The tab's caption.
    #[must_use]
    pub const fn caption(self) -> u32 {
        match self {
            Self::Buy => text::BUY,
            Self::Sell => text::SELL,
            Self::TradeBuy => text::TRADE_BUY_TAB,
            Self::TradeSell => text::TRADE_SELL_TAB,
            Self::Craft => text::CRAFT,
            Self::Customize => eden_client::vendor::customize::ACTION,
            Self::Collect => eden_client::vendor::collect::TAB,
        }
    }

    /// The action button's text.
    #[must_use]
    pub const fn action(self) -> u32 {
        match self {
            Self::Buy | Self::TradeBuy => text::BUY,
            Self::Sell | Self::TradeSell => text::SELL,
            Self::Craft => text::CRAFT,
            Self::Customize => eden_client::vendor::customize::ACTION,
            Self::Collect => eden_client::vendor::collect::EXCHANGE,
        }
    }

    /// A trader page: a quote first.
    #[must_use]
    pub const fn is_trader(self) -> bool {
        matches!(self, Self::TradeBuy | Self::TradeSell)
    }

    /// `TxtHelp`; the scroll trader's text `0x18643` comes
    /// in [`PageView::help`].
    const fn help(self) -> u32 {
        match self {
            Self::Buy => text::BUY_HELP,
            Self::Sell => text::SELL_HELP,
            Self::TradeBuy => text::TRADE_BUY_HELP,
            Self::TradeSell => text::TRADE_SELL_HELP,
            Self::Craft => text::CRAFT_HELP,
            Self::Customize => eden_client::vendor::customize::HELP,
            // The `197` text in its place ([`CollectView::text`]).
            Self::Collect => 0,
        }
    }

    /// The quote button's and the quote help's texts (trader pages).
    const fn quote(self) -> Option<(u32, u32)> {
        match self {
            Self::TradeBuy => Some((text::TRADE_BUY_QUOTE, text::TRADE_BUY_QUOTE_HELP)),
            Self::TradeSell => Some((text::TRADE_SELL_QUOTE, text::TRADE_SELL_QUOTE_HELP)),
            Self::Buy | Self::Sell | Self::Craft | Self::Customize | Self::Collect => None,
        }
    }

    /// The page form; the collector has none (it is placed in code).
    const fn form(self) -> &'static str {
        match self {
            Self::Buy => "VnBuy",
            Self::Sell => "VnSell",
            Self::TradeBuy => "VnTradeBuy",
            Self::TradeSell => "VnTradeSell",
            Self::Craft => "VnCraft",
            Self::Customize => "VnCustomize",
            Self::Collect => "",
        }
    }

    /// The page form on the mobile menu: the page is placed by its
    /// `…Mobile` form there; the collector has none.
    const fn mobile_form(self) -> &'static str {
        match self {
            Self::Buy => "VnBuyMobile",
            Self::Sell => "VnSellMobile",
            Self::TradeBuy => "VnTradeBuyMobile",
            Self::TradeSell => "VnTradeSellMobile",
            Self::Craft => "VnCraftMobile",
            Self::Customize => "VnCustomizeMobile",
            Self::Collect => "",
        }
    }

    /// The page form the page is placed by: [`Self::mobile_form`] on the
    /// mobile menu when `forms` has it, else [`Self::form`].
    fn placed_form(self, forms: &UiForms, mobile: bool) -> &'static str {
        let mobile_form = self.mobile_form();
        if mobile && forms.form(mobile_form).is_some() {
            mobile_form
        } else {
            self.form()
        }
    }

    /// The row form; the crafter has none (its rows lay out in code). The
    /// collector's rows are icon and name; assumed to take the Buy row's form,
    /// its price hidden.
    const fn row_form(self) -> &'static str {
        match self {
            Self::Buy | Self::Collect => "VnBuy-Item",
            Self::Sell => "VnSell-Item",
            Self::TradeBuy => "VnTradeBuy-Item",
            Self::TradeSell => "VnTradeSell-Item",
            Self::Craft => "",
            Self::Customize => "VnCustomize-Item",
        }
    }

    /// The detail form; the collector's detail is assumed to place as the Buy
    /// detail.
    const fn detail_form(self) -> &'static str {
        match self {
            Self::Buy | Self::Collect => "VnBuy-Item-Detail",
            Self::Sell => "VnSell-Item-Detail",
            Self::TradeBuy => "VnTradeBuy-Item-Detail",
            Self::TradeSell => "VnTradeSell-Item-Detail",
            Self::Craft => "",
            Self::Customize => "VnCustomize-Item-Detail",
        }
    }

    /// The list's and the detail's control names in the page form.
    const fn parts(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Buy => ("ListItems", "Detail", "BtnBuy"),
            Self::Sell | Self::TradeSell => ("PlayerInventory", "ItemDetail", "BtnSell"),
            Self::TradeBuy => ("ListItems", "ItemDetail", "BtnBuy"),
            Self::Craft => ("ListItems", "Detail", "BtnCraft"),
            Self::Customize => ("PlayerInventory", "ItemDetail", "BtnCustomize"),
            Self::Collect => ("", "", ""),
        }
    }

    /// The list sits in `[VnPlayerInventory]` inside the page's control.
    const fn player_list(self) -> bool {
        matches!(self, Self::Sell | Self::TradeSell | Self::Customize)
    }

    /// The rows carry a price (`[Vn*-Item] Gold`); Customize's rows do not
    /// (`[VnCustomize-Item]`: the price is the page's, in the detail).
    const fn row_price(self) -> bool {
        !matches!(self, Self::Customize | Self::Collect)
    }

    /// The gold label's control name (`TxtGold`; the trader Buy page's
    /// `TxtGoldLabel`).
    const fn gold_label(self) -> &'static str {
        match self {
            Self::TradeBuy => "TxtGoldLabel",
            _ => "TxtGold",
        }
    }
}

/// Eden's own layout, for a run without the game's archive; the same page on
/// the mobile interface.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[VnBuy] 430 340
40 TxtHelp
14 . TxtGold:90 GoldInv:90
* ListItems
120 Detail
32 . BtnBuy:110 BtnExit:110
[VnBuy-Item] 390 28
* .:24 TxtName .:84
14 .:24 TxtName Gold:84
* .:24 TxtName .:84
[VnBuy-Item-Detail] 430 120
14 ImgItem:34 TxtName QuantityEdit:80 .:84
14 ImgItem:34 TxtName QuantityEdit:80 Gold:84
* TxtDesc
[VnSell] 430 380
40 TxtHelp
* PlayerInventory
120 ItemDetail
32 . BtnSell:110 BtnExit:110
[VnSell-Item] 390 28
* .:24 TxtName TxtQuantity:40 .:84
14 .:24 TxtName TxtQuantity:40 Gold:84
* .:24 TxtName TxtQuantity:40 .:84
[VnSell-Item-Detail] 430 120
14 ImgItem:34 TxtName QuantityEdit:80 .:84
14 ImgItem:34 TxtName QuantityEdit:80 Gold:84
* TxtDesc
[VnQuantity] 80 36
* TxtLabel:18 . Spinner:18
22 TxtLabel:18 Edit Spinner:18
* TxtLabel:18 . Spinner:18
[VnPlayerInventory] 430 200
14 BagSelect~:200 . TxtGold:90
14 BagSelect~:200 . GoldInv:90
* ListItems
[VnTradeBuy] 430 340
40 TxtHelp
14 . TxtGoldLabel:90 GoldInv:90
32 profBtn0~:~32 profBtn1~:~32 profBtn2~:~32 profBtn3~:~32 profBtn4~:~32 profBtn5~:~32 profBtn6~:~32 profBtn7~:~32 profBtn8~:~32 profBtn9~:~32 profBtn10~:~32
* ListItems
64 ItemDetail+TxtHelpQuote
32 ItemDetail ItemDetail+BtnRequestQuote:180 ItemDetail
32 . BtnBuy:110 BtnExit:110
[VnTradeBuy-Item] 390 28
* .:24 TxtName .:84
14 .:24 TxtName Gold:84
* .:24 TxtName .:84
[VnTradeBuy-Item-Detail] 430 120
14 ImgItem:34 TxtName .:84
14 ImgItem:34 TxtName Gold:84
* TxtDesc
[VnTradeSell] 430 340
40 TxtHelp
* PlayerInventory
64 ItemDetail+TxtHelpQuote
32 ItemDetail ItemDetail+BtnRequestQuote:180 ItemDetail
32 . BtnSell:110 BtnExit:110
[VnTradeSell-Item] 390 28
* .:24 TxtName TxtQuantity:40 .:84
14 .:24 TxtName TxtQuantity:40 Gold:84
* .:24 TxtName TxtQuantity:40 .:84
[VnTradeSell-Item-Detail] 430 120
14 ImgItem:34 TxtName .:84
14 ImgItem:34 TxtName Gold:84
* TxtDesc
[VnCraft] 430 360
40 TxtHelp
14 . TxtGold:90 GoldInv:90
* ListItems
136 Detail
32 . BtnCraft:110 BtnExit:110
[VnCustomize] 430 380
40 TxtHelp
* PlayerInventory
120 ItemDetail
32 . BtnCustomize:110 BtnExit:110
[VnCustomize-Item] 390 28
* .:24 TxtName
[VnCustomize-Item-Detail] 430 120
14 ImgItem:34 TxtName .:84
14 ImgItem:34 TxtName Gold:84
* TxtDesc",
);

/// The forms to place from: the archive's when it has the `Vn*` sections,
/// else [`PLAIN`].
fn forms(given: Option<&UiForms>) -> &UiForms {
    PLAIN.or(given, "VnBuy")
}

/// One row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowView {
    /// The item.
    pub item: u32,
    /// Its name.
    pub name: StringKey,
    /// Its icon: the model file and the composite's dye.
    pub icon: Option<(u32, ItemDye)>,
    /// The unit price.
    pub price: u32,
    /// The stack count (Sell rows).
    pub count: Option<u16>,
    /// The crafter's costs (its rows).
    pub craft: Option<craft::CraftView>,
}

/// One bag button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BagView {
    /// Bag slot id (the button's child id).
    pub bag: u8,
    /// Enabled when the bag has an item; equipped always.
    pub enabled: bool,
    /// Checked: the group is shown.
    pub checked: bool,
}

/// One group header, shown before row `before`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderView {
    /// The row it heads (the row count for a group with no rows).
    pub before: usize,
    /// The header's text.
    pub text: StringKey,
}

/// The active page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageView {
    /// Buy or Sell.
    pub kind: PageKind,
    /// The rows, in order.
    pub rows: Vec<RowView>,
    /// The selected row (the detail shows it).
    pub selected: Option<usize>,
    /// The detail's quantity.
    pub quantity: u32,
    /// The quantity box is shown.
    pub quantity_shown: bool,
    /// The action button is enabled.
    pub action_enabled: bool,
    /// The player's gold (`GoldInv`).
    pub gold: u32,
    /// The bag selector's buttons, in [`eden_client::vendor::bags::ORDER`]
    /// (Sell pages; empty on the others).
    pub bags: Vec<BagView>,
    /// The shown groups' headers, each before its first row.
    pub headers: Vec<HeaderView>,
    /// The detail is shown (the merchant's: a selection; the trader's: a
    /// quote held).
    pub detail_shown: bool,
    /// The detail's price (the merchant's: unit × quantity; the trader's:
    /// the quote).
    pub detail_price: u32,
    /// The detail's description; `None`: empty.
    pub detail_desc: Option<StringKey>,
    /// The trader's Request Quote: `Some(enabled)` on a trader page.
    pub quote: Option<bool>,
    /// `TxtHelp` in place of the kind's (the trader Buy page's scroll
    /// catalog, `eden_client::vendor::trader::SCROLL_HELP`).
    pub help: Option<u32>,
    /// The trader Buy page's profession buttons (the rune catalog); `None`:
    /// no buttons.
    pub professions: Option<ProfessionsView>,
    /// The crafter detail's costs at the quantity.
    pub detail_craft: Option<craft::CraftView>,
    /// The collector page's own parts.
    pub collect: Option<CollectView>,
}

/// The collector page's parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectView {
    /// The trophy's icon and the count to turn in; `None`: no trophy (its
    /// parts are not made).
    pub trophy: Option<(Option<(u32, ItemDye)>, u32)>,
    /// Still needed (shown while not 0).
    pub remaining: u32,
    /// The need-more text, string `0x3c9` with the count and the trophy's name,
    /// composed by the host; `None`: the number alone.
    pub need_text: Option<StringKey>,
    /// The `197` text.
    pub text: Option<StringKey>,
}

/// The profession buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfessionsView {
    /// The checked button's profession (one radio group).
    pub checked: Option<u8>,
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VendorView {
    /// The NPC's name.
    pub title: StringKey,
    /// The tabs, in service-message order.
    pub tabs: Vec<PageKind>,
    /// The active tab.
    pub active: usize,
    /// The active tab's page.
    pub page: PageView,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VendorNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// A tab picked.
    Tab(usize),
    /// A row picked.
    Row(usize),
    /// The quantity typed.
    Quantity(u32),
    /// The quantity's spinner: the top arrow (`true`) or the bottom one.
    QuantitySpin(bool),
    /// Buy or Sell clicked.
    Action,
    /// Request Quote clicked (a trader page).
    Quote,
    /// Exit or the close box: the window closes, nothing is sent.
    Exit,
    /// A bag button pressed: its group is now `on`.
    Bag {
        /// The bag slot id.
        bag: u8,
        /// Checked after the press.
        on: bool,
    },
    /// The sale confirm's yes; the box closed.
    SellConfirmed,
    /// A profession button clicked on.
    Profession(u8),
}

/// A row's frame: the selection and the icon.
#[derive(Debug)]
struct RowFrame {
    icon: Option<(u32, ItemDye)>,
    selected: bool,
    /// The selection's insets in the row, `{l, t, r, b}`.
    selection: [Unit; 4],
    /// Whether the row lights up under the mouse (a hero entry does not).
    highlights: bool,
}

impl RowFrame {
    /// An item frame's row.
    const fn item(selection: [Unit; 4]) -> Self {
        Self {
            icon: None,
            selected: false,
            selection,
            highlights: true,
        }
    }

    /// A row without an icon that only shows its selection.
    const fn plain(selection: [Unit; 4]) -> Self {
        Self {
            icon: None,
            selected: false,
            selection,
            highlights: false,
        }
    }
}

impl Control for RowFrame {
    fn kind(&self) -> &'static str {
        "vendor_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let [left, top, right, bottom] = self.selection;
        let place = Rect::new(
            r.x + left,
            r.y + top,
            (r.w - left - right).max(0.0),
            (r.h - top - bottom).max(0.0),
        );
        super::widgets::drop_list::draw_selection(
            out,
            res,
            place,
            view.scale,
            self.selected,
            self.highlights && view.hovered,
        );
        draw_icon(self.icon, icon_rect(r), view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// `ImgItem 4,0,20,24` in a 28-unit row, kept at the icon's aspect.
fn icon_rect(r: Rect) -> Rect {
    let h = (r.h - 4.0).max(0.0);
    Rect::new(r.x + 4.0, r.y + 2.0, h * ICON_ASPECT, h)
}

fn draw_icon(
    icon: Option<(u32, ItemDye)>,
    rect: Rect,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    if let Some((tex, _)) = icon.and_then(|(model, dye)| res.item_icon(model, dye)) {
        out.push_quad(
            view.scale.to_device(rect),
            [0.0, 0.0, ICON_ASPECT, 1.0],
            tex,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// The detail's icon (`ImgItem 0,0,39,48`).
#[derive(Debug, Default)]
struct DetailIcon {
    icon: Option<(u32, ItemDye)>,
}

impl Control for DetailIcon {
    fn kind(&self) -> &'static str {
        "vendor_detail_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_icon(self.icon, view.rect, view, out, res);
    }
}

/// One bag check button: a check button drawn from `BAG_IMAGES` by
/// [`bag_image`], with `BAG_HOVER` over it under the pointer. A release inside
/// flips it and notifies.
#[derive(Debug)]
pub struct BagButton {
    bag: u8,
    checked: bool,
    state: ButtonState,
}

impl BagButton {
    /// Whether the group is shown.
    #[must_use]
    pub const fn checked(&self) -> bool {
        self.checked
    }
}

impl Control for BagButton {
    fn kind(&self) -> &'static str {
        "vendor_bag"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let index = bag_image(self.bag, view.enabled, view.pressed, self.checked);
        BAG_IMAGES.draw(index, view.rect, view, out, res);
        if view.hovered && view.enabled {
            skin::image(
                out,
                res,
                BAG_HOVER,
                None,
                view.rect,
                view.scale,
                [0xff; 4],
                Blend::Mod2x,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !self.state.on(ev, view.enabled) {
            return None;
        }
        self.checked = !self.checked;
        Some(Notify::Activated(view.id))
    }
}

/// One profession button (a radio button): `PROFESSION_IMAGES` at
/// [`profession_image`], `PROFESSION_CHECKED` over it while checked,
/// `PROFESSION_HOVER` under the pointer. A click checks it (also when it
/// already is) and notifies; the window's view unchecks the others. Its tip:
/// the profession's name, above the button, centred.
#[derive(Debug)]
pub struct ProfessionButton {
    profession: u8,
    checked: bool,
    state: ButtonState,
    tip: TipSlots,
}

impl ProfessionButton {
    /// Whether it is checked.
    #[must_use]
    pub const fn checked(&self) -> bool {
        self.checked
    }
}

impl Control for ProfessionButton {
    fn kind(&self) -> &'static str {
        "vendor_profession"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let index = profession_image(self.profession, view.pressed);
        PROFESSION_IMAGES.draw(index, view.rect, view, out, res);
        let layers = [
            (self.checked, PROFESSION_CHECKED, Blend::Alpha),
            (view.hovered, PROFESSION_HOVER, Blend::Mod2x),
        ];
        for (file, blend) in layers
            .into_iter()
            .filter_map(|(on, file, blend)| on.then_some((file, blend)))
        {
            skin::image(
                out, res, file, None, view.rect, view.scale, [0xff; 4], blend,
            );
        }
        if view.hovered
            && let Some(name) = eden_client::profession_string_id(self.profession)
        {
            let placement = TipPlacement {
                anchor: tip_side::TOP,
                pivot: tip_side::BOTTOM,
                offset: [0.0; 2],
            };
            draw_line_tip_kept(
                out,
                res,
                view.scale,
                view.rect,
                &placement,
                &[(StringKey::Id(name), None)],
                &self.tip,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !self.state.on(ev, view.enabled) {
            return None;
        }
        self.checked = true;
        Some(Notify::Activated(view.id))
    }
}

/// A frame that draws nothing and carries the window's sounds.
#[derive(Debug, Default)]
struct SoundSink {
    sounds: Vec<UiSound>,
}

impl Control for SoundSink {
    fn kind(&self) -> &'static str {
        "vendor_sounds"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// One row's frames.
#[derive(Debug)]
struct Row {
    frame: FrameId,
    /// The row's item (for its tip).
    item: u32,
    name: FrameId,
    count: Option<FrameId>,
    gold: FrameId,
    /// The crafter's cells.
    craft: Option<craft::CraftParts>,
}

/// The page's frames.
#[derive(Debug)]
struct PageFrames {
    kind: PageKind,
    help: FrameId,
    gold_label: FrameId,
    gold: FrameId,
    /// The list's border box, under the list.
    list_box: FrameId,
    list: FrameId,
    rows: Vec<Row>,
    /// The group headers (children of the list) and the row each heads.
    headers: Vec<(FrameId, usize)>,
    /// The bag buttons, by bag.
    bags: Vec<(u8, FrameId)>,
    detail: FrameId,
    detail_icon: FrameId,
    detail_name: FrameId,
    detail_desc: FrameId,
    quantity: FrameId,
    /// The quantity frame's `TxtLabel` and `Spinner` (`[VnQuantity]`).
    quantity_label: FrameId,
    quantity_spin: FrameId,
    /// The edit's text is as typed: kept until the edit
    /// loses the key focus or the spinner sets the value.
    quantity_typed: bool,
    total: FrameId,
    action: FrameId,
    exit: FrameId,
    /// The trader's Request Quote button and quote help.
    quote: Option<(FrameId, FrameId)>,
    /// The quote help's wrapped text height ([`VendorWindow::measure`]): the
    /// label grows up to it (GWToolbox's bulk tip outgrows the form's box).
    quote_text_h: Option<Unit>,
    /// The profession buttons, by profession, in child order.
    professions: Vec<(u8, FrameId)>,
    /// The crafter detail's cells.
    detail_craft: Option<craft::CraftParts>,
    /// The collector's count, trophy and need-more texts.
    collect: Option<CollectParts>,
    /// Their measured sizes ([`VendorWindow::measure`]).
    collect_sizes: Option<CollectSizes>,
    /// The view wants the detail (a selected row, `detail_shown`).
    detail_wanted: bool,
    /// The collector's layout left room for the detail (list ≥ 90).
    detail_fits: std::cell::Cell<bool>,
}

/// The collector's own frames and what they show.
#[derive(Debug)]
struct CollectParts {
    count: FrameId,
    trophy: FrameId,
    need: FrameId,
    count_key: Option<StringKey>,
    need_key: Option<StringKey>,
    text_key: Option<StringKey>,
}

/// The collector page's constants: the trophy image and the
/// count's height (`{39, 48}` exact), the gaps after them (4), under the top
/// band (8), above the buttons (5) and above the detail (8), the buttons'
/// least width (100), the detail's height (104) and the list's least height
/// that keeps the detail (90).
mod collect_layout {
    use super::Unit;
    pub(super) const TROPHY: [Unit; 2] = [39.0, 48.0];
    pub(super) const TOP_GAP: Unit = 4.0;
    pub(super) const BAND_GAP: Unit = 8.0;
    pub(super) const BUTTON_W: Unit = 100.0;
    pub(super) const NEED_GAP: Unit = 5.0;
    pub(super) const DETAIL_H: Unit = 104.0;
    pub(super) const DETAIL_GAP: Unit = 8.0;
    pub(super) const LIST_MIN: Unit = 90.0;
}

/// The collector's measured sizes ([`VendorWindow::measure`]); estimates
/// before the first measure.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CollectSizes {
    count_w: Unit,
    text_h: Unit,
    need: [Unit; 2],
}

/// The open window.
#[derive(Debug)]
pub struct VendorWindow {
    /// The window.
    pub window: FrameId,
    tabs: Vec<FrameId>,
    /// The tabs' kinds, as built: a new session's other tabs rebuild them.
    tab_kinds: Vec<PageKind>,
    /// The tabs' native widths, once measured.
    tab_widths: Option<Vec<Unit>>,
    page: PageFrames,
    sounds: FrameId,
    /// The page's error box.
    error: Option<MsgBox>,
    /// The Sell page's confirm.
    confirm: Option<MsgBox>,
    /// The size the page was last laid out at.
    laid: Cell<[Unit; 2]>,
    /// The archive's forms it opened with (when they hold the
    /// `Vn*` sections), to lay the page out again after a resize.
    forms: Option<UiForms>,
}

/// Opens a merchant-family dialog: `window` at `default`, at least `min` and
/// cut to the screen, locked as `lock` (the dialog's anchor flags), with the
/// caption and grips of its form row `row` (`SizeMin`: `min`).
fn open_dialog(
    tree: &mut Tree,
    window: Window,
    (default, min): (Rect, [Unit; 2]),
    lock: u32,
    row: super::window_styles::StyleRow,
    (code, name): (Option<u32>, &'static str),
) -> FrameId {
    let screen = tree.scale().screen;
    let size = [
        default.w.min(screen[0]).max(min[0].min(screen[0])),
        default.h.min(screen[1]).max(min[1].min(screen[1])),
    ];
    let rect =
        super::layout::dialog_default(default, lock, super::layout::DIALOG_DESIGN, screen, size);
    let [_, top, _, _] = client_border(WINDOW_STYLE);
    let nonclient = row.nonclient_min(top, min);
    add_window(tree, rect, Box::new(window), nonclient, code, name)
}

/// The merchant window every NPC service page shares, titled `title`.
fn open_vendor_frame(tree: &mut Tree, title: StringKey, frame: (Rect, [Unit; 2])) -> FrameId {
    let text = LabelText::Client(TextSlot::new(title));
    let window = Window::new(text, TextSource::Runtime, WINDOW_STYLE, [0; 4]);
    let row = super::window_styles::vendor();
    let window = open_dialog(tree, window, frame, 0, row, (None, "Vendor"));
    // Its saved window row, centre-anchored as its form row.
    tree.anchor_window(window, super::layout::WindowKey(0x60), 0);
    window
}

fn add(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(parent, FrameSpec::new(Rect::default(), control))
}

/// The scroll position nearest to `pos` that shows a row at `y`, `h` high, in
/// a view `view_h` high.
fn reveal_pos(pos: Unit, view_h: Unit, y: Unit, h: Unit) -> Unit {
    pos.max(y + h - view_h).min(y).max(0.0)
}

/// Scrolls `list` (a [`ScrollView`](super::widgets::scroll_view::ScrollView))
/// just far enough to show its child `row`.
fn reveal_row(tree: &mut Tree, list: FrameId, row: FrameId) {
    let (Some(view), Some(r)) = (tree.rect(list), tree.rect(row)) else {
        return;
    };
    if let Some(v) = tree.control_mut::<super::widgets::scroll_view::ScrollView>(list) {
        v.fit(Rect::new(0.0, 0.0, view.w, view.h));
        #[allow(clippy::cast_precision_loss, reason = "a list's height")]
        let pos = v.pos() as Unit;
        let to = reveal_pos(pos, view.h, r.y, r.h);
        #[allow(clippy::cast_possible_truncation, reason = "a pixel offset")]
        v.set_pos(to.ceil() as i32);
    }
}

#[cfg(test)]
mod reveal_tests {
    /// A row in view leaves the list alone; one under or over it is brought
    /// to the nearer edge. Fails when it always takes the row's own top.
    #[test]
    fn a_list_scrolls_just_far_enough() {
        let to = |pos, y| super::reveal_pos(pos, 100.0, y, 20.0);
        assert_eq!([to(0.0, 40.0), to(50.0, 60.0)], [0.0, 50.0]);
        assert_eq!([to(0.0, 100.0), to(90.0, 40.0)], [20.0, 40.0]);
    }
}

fn label(tree: &mut Tree, parent: FrameId, key: StringKey, flags: u32) -> FrameId {
    let id = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(key)),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(flags),
        )),
    );
    tree.set_mouse_enabled(id, false);
    id
}

/// An empty label in text style `style`.
fn styled_label(tree: &mut Tree, parent: FrameId, style: u32, flags: u32) -> FrameId {
    let id = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(StringKey::Id(0))),
            TextSource::Runtime,
            style,
            0,
            LayoutFlags(flags),
        )),
    );
    tree.set_mouse_enabled(id, false);
    id
}

fn button(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    add(
        tree,
        parent,
        Box::new(Button::new(
            LabelText::client(id),
            TextSource::Authored(id),
            ButtonSkin::Standard,
        )),
    )
}

impl PageFrames {
    fn open(tree: &mut Tree, window: FrameId, kind: PageKind) -> Self {
        let help = label(tree, window, StringKey::Id(kind.help()), 0);
        let gold_label = label(
            tree,
            window,
            StringKey::Id(text::GOLD),
            LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
        );
        if let Some(l) = tree.control_mut::<Label>(gold_label) {
            l.set_colour(Some(GOLD_LABEL));
        }
        let gold = add(tree, window, Box::new(GoldDisplay::bare(0, None)));
        let list_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let list = add(tree, window, Box::new(ScrollView::new(0.0)));
        let detail = add(tree, window, Box::new(SoundSink::default()));
        let detail_icon = add(tree, detail, Box::new(DetailIcon::default()));
        let detail_name = label(tree, detail, StringKey::Id(0), LayoutFlags::V_CENTRE);
        // `TxtDesc`: a multi-line text in the frame's default style; Eden draws it
        // without the client's scroll.
        let detail_desc = label(tree, detail, StringKey::Id(0), 0);
        let mut quantity_box = EditBox::new();
        quantity_box.set_max_char_count(QUANTITY_CHARS);
        let quantity = add(tree, detail, Box::new(quantity_box));
        // The quantity frame's `TxtLabel` (text `0x414`) and `Spinner`.
        let quantity_label = label(
            tree,
            detail,
            StringKey::Id(QUANTITY_LABEL),
            LayoutFlags::V_CENTRE,
        );
        let quantity_spin = add(
            tree,
            detail,
            Box::<super::inventory::gold::SpinArrows>::default(),
        );
        let total = add(tree, detail, Box::new(GoldDisplay::bare(0, None)));
        let detail_craft = (kind == PageKind::Craft).then(|| craft::CraftParts::open(tree, detail));
        let action = button(tree, window, kind.action());
        let exit = button(tree, window, text::EXIT);
        let quote = kind.quote().map(|(btn, help)| {
            (
                button(tree, window, btn),
                label(tree, window, StringKey::Id(help), 0),
            )
        });
        let collect = (kind == PageKind::Collect).then(|| {
            use eden_client::vendor::collect::{COUNT_STYLE, NEED_STYLE};
            let flags = LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP;
            CollectParts {
                count: styled_label(tree, window, COUNT_STYLE, flags),
                trophy: add(tree, window, Box::new(DetailIcon::default())),
                need: styled_label(tree, window, NEED_STYLE, flags),
                count_key: None,
                need_key: None,
                text_key: None,
            }
        });
        Self {
            kind,
            help,
            gold_label,
            gold,
            list_box,
            list,
            rows: Vec::new(),
            headers: Vec::new(),
            bags: Vec::new(),
            detail,
            detail_icon,
            detail_name,
            detail_desc,
            quantity,
            quantity_label,
            quantity_spin,
            quantity_typed: false,
            total,
            action,
            exit,
            quote,
            quote_text_h: None,
            professions: Vec::new(),
            detail_craft,
            collect,
            collect_sizes: None,
            detail_wanted: false,
            detail_fits: std::cell::Cell::new(true),
        }
    }

    fn close(self, tree: &mut Tree) {
        if let Some(c) = &self.collect {
            for id in [c.count, c.trophy, c.need] {
                tree.remove(id);
            }
        }
        for id in [
            self.help,
            self.gold_label,
            self.gold,
            self.list_box,
            self.list,
            self.detail,
            self.action,
            self.exit,
        ] {
            tree.remove(id);
        }
        if let Some((b, l)) = self.quote {
            tree.remove(b);
            tree.remove(l);
        }
        for (_, id) in self.bags.into_iter().chain(self.professions) {
            tree.remove(id);
        }
    }

    /// The profession buttons to `v`: made once, in
    /// `trader::PROFESSION_BUTTONS` order; the check from the view.
    fn sync_professions(&mut self, tree: &mut Tree, window: FrameId, v: Option<ProfessionsView>) {
        use eden_client::vendor::trader::PROFESSION_BUTTONS;
        let Some(v) = v else {
            for (_, id) in self.professions.drain(..) {
                tree.remove(id);
            }
            return;
        };
        if self.professions.is_empty() {
            for profession in PROFESSION_BUTTONS {
                let id = add(
                    tree,
                    window,
                    Box::new(ProfessionButton {
                        profession,
                        checked: false,
                        state: ButtonState::default(),
                        tip: TipSlots::default(),
                    }),
                );
                self.professions.push((profession, id));
            }
        }
        for &(profession, id) in &self.professions {
            if let Some(b) = tree.control_mut::<ProfessionButton>(id) {
                b.checked = v.checked == Some(profession);
            }
        }
    }

    /// The rows to `v`: frames kept and re-keyed while the count holds.
    fn sync_rows(&mut self, tree: &mut Tree, v: &PageView) {
        while self.rows.len() > v.rows.len() {
            if let Some(row) = self.rows.pop() {
                tree.remove(row.frame);
            }
        }
        while self.rows.len() < v.rows.len() {
            let frame = add(
                tree,
                self.list,
                Box::new(RowFrame::item(if self.kind == PageKind::Sell {
                    SELL_SELECTION
                } else {
                    ITEM_SELECTION
                })),
            );
            let name = label(
                tree,
                frame,
                StringKey::Id(0),
                LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
            );
            // `TxtQuantity`: the Sell rows' (`[VnCustomize-Item]` has none).
            let count = (self.kind.player_list() && self.kind.row_price()).then(|| {
                label(
                    tree,
                    frame,
                    StringKey::Id(0),
                    LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
                )
            });
            let gold = add(tree, frame, Box::new(GoldDisplay::bare(0, None)));
            tree.set_mouse_enabled(gold, false);
            let craft =
                (self.kind == PageKind::Craft).then(|| craft::CraftParts::open(tree, frame));
            self.rows.push(Row {
                frame,
                item: 0,
                name,
                count,
                gold,
                craft,
            });
        }
        for (i, (row, rv)) in self.rows.iter_mut().zip(&v.rows).enumerate() {
            row.item = rv.item;
            if let (Some(parts), Some(cv)) = (row.craft.as_mut(), rv.craft) {
                parts.update(tree, &cv);
            }
            if let Some(r) = tree.control_mut::<RowFrame>(row.frame) {
                r.icon = rv.icon;
                r.selected = v.selected == Some(i);
            }
            if let Some(l) = tree.control_mut::<Label>(row.name) {
                l.set_key(rv.name);
            }
            if let (Some(id), Some(n)) = (row.count, rv.count)
                && let Some(l) = tree.control_mut::<Label>(id)
            {
                l.set_key(StringKey::numbered(NUMBER, &[u32::from(n)]).unwrap_or(StringKey::Id(0)));
            }
            if let Some(g) = tree.control_mut::<GoldDisplay>(row.gold) {
                g.set_amount(rv.price);
            }
            tree.set_visible(row.gold, self.kind.row_price());
        }
    }

    /// The headers and the bag buttons to `v`.
    fn sync_groups(&mut self, tree: &mut Tree, window: FrameId, v: &PageView) {
        while self.headers.len() > v.headers.len() {
            if let Some((id, _)) = self.headers.pop() {
                tree.remove(id);
            }
        }
        while self.headers.len() < v.headers.len() {
            let id = add(
                tree,
                self.list,
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(StringKey::Id(0))),
                    TextSource::Runtime,
                    HEADER_STYLE,
                    0,
                    LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                )),
            );
            tree.set_mouse_enabled(id, false);
            self.headers.push((id, 0));
        }
        for ((id, before), h) in self.headers.iter_mut().zip(&v.headers) {
            *before = h.before;
            if let Some(l) = tree.control_mut::<Label>(*id) {
                l.set_key(h.text);
            }
        }
        let same = self.bags.len() == v.bags.len()
            && self
                .bags
                .iter()
                .zip(&v.bags)
                .all(|(&(b, _), bv)| b == bv.bag);
        if !same {
            for (_, id) in self.bags.drain(..) {
                tree.remove(id);
            }
            for bv in &v.bags {
                let id = add(
                    tree,
                    window,
                    Box::new(BagButton {
                        bag: bv.bag,
                        checked: bv.checked,
                        state: ButtonState::default(),
                    }),
                );
                tree.set_identity(id, Some(u32::from(bv.bag)), None);
                self.bags.push((bv.bag, id));
            }
        }
        for (&(_, id), bv) in self.bags.iter().zip(&v.bags) {
            tree.set_enabled(id, bv.enabled);
            if let Some(b) = tree.control_mut::<BagButton>(id) {
                b.checked = bv.checked;
            }
        }
    }

    fn update(&mut self, tree: &mut Tree, window: FrameId, v: &PageView) {
        self.sync_rows(tree, v);
        self.sync_groups(tree, window, v);
        self.sync_professions(tree, window, v.professions);
        let help = match v.collect {
            Some(c) if self.kind == PageKind::Collect => c.text.unwrap_or(StringKey::Id(0)),
            _ => StringKey::Id(v.help.unwrap_or(self.kind.help())),
        };
        if let Some(l) = tree.control_mut::<Label>(self.help) {
            l.set_key(help);
        }
        if let Some(g) = tree.control_mut::<GoldDisplay>(self.gold) {
            g.set_amount(v.gold);
        }
        let row = v.selected.and_then(|i| v.rows.get(i));
        self.detail_wanted = v.detail_shown && row.is_some();
        tree.set_visible(self.detail, self.detail_wanted && self.detail_fits.get());
        if let Some(rv) = row {
            if let Some(d) = tree.control_mut::<DetailIcon>(self.detail_icon) {
                d.icon = rv.icon;
            }
            if let Some(l) = tree.control_mut::<Label>(self.detail_name) {
                l.set_key(rv.name);
            }
            // Empty: nothing drawn.
            tree.set_visible(self.detail_desc, v.detail_desc.is_some());
            if let (Some(key), Some(l)) =
                (v.detail_desc, tree.control_mut::<Label>(self.detail_desc))
            {
                l.set_key(key);
            }
            if let Some(g) = tree.control_mut::<GoldDisplay>(self.total) {
                g.set_amount(v.detail_price);
            }
            if let (Some(parts), Some(cv)) = (self.detail_craft.as_mut(), v.detail_craft) {
                parts.update(tree, &cv);
            }
        }
        tree.set_visible(self.quantity, v.quantity_shown && !self.kind.is_trader());
        let frame_parts = v.quantity_shown && !self.kind.is_trader();
        tree.set_visible(self.quantity_label, frame_parts);
        tree.set_visible(self.quantity_spin, frame_parts);
        if let (Some((b, l)), Some(enabled)) = (self.quote, v.quote) {
            // The idle state shows the button and its help; a quote held hides
            // them for the detail.
            tree.set_visible(b, !v.detail_shown);
            tree.set_visible(l, !v.detail_shown);
            tree.set_enabled(b, enabled);
            // The mobile form puts the button where Buy / Sell stands; the
            // client keeps the action disabled under it until a quote is
            // held. Eden hides the action there (OURS): one of the two shows.
            // A Buy that appears under a finger still pressed on the quote
            // button takes no click: a button clicks only on its own press.
            tree.set_visible(self.action, !tree.is_mobile() || v.detail_shown);
        }
        // A typed text stays as typed, and the value is written back when the
        // edit loses the key focus.
        self.quantity_typed &= tree.key_focus() == Some(self.quantity);
        let digits: Vec<u16> = v.quantity.to_string().encode_utf16().collect();
        if !self.quantity_typed
            && let Some(e) = tree.control_mut::<EditBox>(self.quantity)
            && e.typed_units() != digits.as_slice()
        {
            let _ = e.set_text(&digits);
        }
        tree.set_enabled(self.action, v.action_enabled && row.is_some());
        self.sync_collect(tree, v);
    }

    /// The collector's count, trophy, need-more and button texts; the page
    /// has no gold readout and no price.
    fn sync_collect(&mut self, tree: &mut Tree, v: &PageView) {
        use eden_client::vendor::collect::{EXCHANGE, EXCHANGE_FREE, NEED_MORE};
        let Some(parts) = self.collect.as_mut() else {
            return;
        };
        let cv = v.collect.unwrap_or(CollectView {
            trophy: None,
            remaining: 0,
            need_text: None,
            text: None,
        });
        let has = cv.trophy.is_some();
        parts.count_key = cv
            .trophy
            .and_then(|(_, need)| StringKey::numbered(NUMBER, &[need]));
        parts.need_key = (has && cv.remaining != 0)
            .then(|| {
                cv.need_text
                    .or_else(|| StringKey::numbered(NEED_MORE, &[cv.remaining]))
            })
            .flatten();
        parts.text_key = cv.text;
        for (id, key) in [(parts.count, parts.count_key), (parts.need, parts.need_key)] {
            tree.set_visible(id, key.is_some());
            if let (Some(k), Some(l)) = (key, tree.control_mut::<Label>(id)) {
                l.set_key(k);
            }
        }
        tree.set_visible(parts.trophy, has);
        if let Some(d) = tree.control_mut::<DetailIcon>(parts.trophy) {
            d.icon = cv.trophy.and_then(|(icon, _)| icon);
        }
        let action = if has { EXCHANGE } else { EXCHANGE_FREE };
        if let Some(b) = tree.control_mut::<Button>(self.action) {
            b.set_label_id(action);
        }
        for id in [self.gold_label, self.gold, self.total, self.quantity] {
            tree.set_visible(id, false);
        }
    }

    /// The collector page's layout in `body`, y down:
    /// the count then the trophy (left, 48 tall, 4 apart) and the
    /// text filling the rest of the top band; 8 under the band;
    /// Exit then Exchange at the bottom right (at least 100 wide);
    /// the need-more text right-aligned above them, then 5; the
    /// detail full width (104 tall), then 8, kept only while the
    /// list keeps 90; the bordered list fills the rest.
    fn layout_collect(&self, tree: &mut Tree, forms: &UiForms, body: Rect, s: CollectSizes) {
        use collect_layout::{
            BAND_GAP, BUTTON_W, DETAIL_GAP, DETAIL_H, LIST_MIN, NEED_GAP, TOP_GAP, TROPHY,
        };
        let Some(parts) = self.collect.as_ref() else {
            return;
        };
        let right = body.x + body.w;
        let mut x = body.x;
        let mut top = body.y;
        let mut bottom = body.y + body.h;
        let mut band: Unit = 0.0;
        if parts.count_key.is_some() {
            tree.set_rect(parts.count, Rect::new(x, top, s.count_w, TROPHY[1]));
            x += s.count_w + TOP_GAP;
            tree.set_rect(parts.trophy, Rect::new(x, top, TROPHY[0], TROPHY[1]));
            x += TROPHY[0] + TOP_GAP;
            band = TROPHY[1];
        }
        tree.set_rect(self.help, Rect::new(x, top, (right - x).max(0.0), s.text_h));
        top += band.max(s.text_h) + BAND_GAP;
        let button_h = super::widgets::button::native_height(tree.scale());
        let mut bx = right;
        for id in [self.exit, self.action] {
            bx -= BUTTON_W;
            tree.set_rect(id, Rect::new(bx, bottom - button_h, BUTTON_W, button_h));
        }
        bottom -= button_h;
        if parts.need_key.is_some() {
            let [w, h] = s.need;
            tree.set_rect(parts.need, Rect::new(right - w, bottom - h, w, h));
            bottom -= h;
        }
        bottom -= NEED_GAP;
        let with_detail = bottom - DETAIL_H - DETAIL_GAP;
        let fits = with_detail - top >= LIST_MIN;
        self.detail_fits.set(fits);
        tree.set_visible(self.detail, fits && self.detail_wanted);
        if fits {
            tree.set_rect(
                self.detail,
                Rect::new(body.x, bottom - DETAIL_H, body.w, DETAIL_H),
            );
            bottom = with_detail;
        }
        let list = Rect::new(body.x, top, body.w, (bottom - top).max(0.0));
        self.layout_list(tree, forms, list);
        self.layout_detail(tree, forms);
    }

    /// Places every frame from the page's forms in `body`.
    #[allow(clippy::too_many_lines, reason = "one block per page kind's form rows")]
    fn layout(&self, tree: &mut Tree, forms: &UiForms, body: Rect) {
        if self.kind == PageKind::Collect {
            let line = super::screens::char_select::text_height(u32::MAX, tree.scale());
            let sizes = self.collect_sizes.unwrap_or(CollectSizes {
                count_w: 2.0 * line,
                text_h: 3.0 * line,
                need: [body.w * 0.5, line],
            });
            self.layout_collect(tree, forms, body, sizes);
            return;
        }
        let root = tree.scale().screen;
        let size = [body.w, body.h];
        let at = |r: Rect| Rect::new(body.x + r.x, body.y + r.y, r.w, r.h);
        let (list_ctl, detail_ctl, action_ctl) = self.kind.parts();
        let form = self.kind.placed_form(forms, tree.is_mobile());
        let put = |tree: &mut Tree, ctl: &'static str, id: FrameId| {
            if let Some(r) = form_rect(forms, form, ctl, size, [0.0; 2], root) {
                tree.set_rect(id, at(r));
            }
        };
        put(tree, "TxtHelp", self.help);
        put(tree, action_ctl, self.action);
        put(tree, "BtnExit", self.exit);
        if let Some((b, l)) = self.quote {
            put(tree, "BtnRequestQuote", b);
            put(tree, "TxtHelpQuote", l);
            // Taller text grows the box up from its kept bottom (**OURS**).
            if let (Some(h), Some(r)) = (self.quote_text_h, tree.rect(l))
                && h > r.h
            {
                tree.set_rect(l, Rect::new(r.x, r.bottom() - h, r.w, h));
            }
        }
        // The list ends above the quote help.
        let quote_top = self.quote.and_then(|(_, l)| tree.rect(l)).map(|r| r.y);
        // `profBtn0..10 …,0,0,tl`: each at its native size.
        for (&(_, id), ctl) in self.professions.iter().zip(PROFESSION_CONTROLS) {
            let native = [PROFESSION_BUTTON; 2];
            if let Some(r) = form_rect(forms, form, ctl, size, native, root) {
                tree.set_rect(id, at(r));
            }
        }
        put(tree, detail_ctl, self.detail);
        // The list: the page's own (Buy), or `[VnPlayerInventory]`'s inside
        // the page's `PlayerInventory` (Sell), with its gold readout.
        let Some(mut outer) = form_rect(forms, form, list_ctl, size, [0.0; 2], root).map(at) else {
            return;
        };
        if let Some(top) = quote_top {
            outer.h = outer.h.min((top - outer.y).max(0.0));
        }
        if tree.is_mobile() {
            // OURS: a mobile form's list kept at its height (`lrb`) leaves
            // room above it in a page taller than the form; it starts under
            // the help and the profession buttons instead.
            let above = std::iter::once(self.help)
                .chain(self.professions.iter().map(|&(_, id)| id))
                .filter(|&id| tree.visible(id))
                .filter_map(|id| tree.rect(id))
                .map(|r| r.y + r.h + MOBILE_LIST_GAP)
                .fold(body.y, Unit::max);
            if above < outer.y {
                outer.h += outer.y - above;
                outer.y = above;
            }
        }
        let (list, gold_form, gold_size, gold_at) = if self.kind.player_list() {
            let inner = [outer.w, outer.h];
            let list = form_rect(
                forms,
                "VnPlayerInventory",
                "ListItems",
                inner,
                [0.0; 2],
                root,
            )
            .map(|r| Rect::new(outer.x + r.x, outer.y + r.y, r.w, r.h));
            (list, "VnPlayerInventory", inner, outer)
        } else {
            (Some(outer), form, size, body)
        };
        let gold_label = if self.kind.player_list() {
            "TxtGold"
        } else {
            self.kind.gold_label()
        };
        for (ctl, id) in [(gold_label, self.gold_label), ("GoldInv", self.gold)] {
            if let Some(r) = form_rect(forms, gold_form, ctl, gold_size, [0.0; 2], root) {
                tree.set_rect(id, Rect::new(gold_at.x + r.x, gold_at.y + r.y, r.w, r.h));
            }
        }
        // OURS: a mobile form puts the gold label inside the help's width;
        // the help ends left of it instead of running under it.
        if let (Some(help), Some(label)) = (tree.rect(self.help), tree.rect(self.gold_label))
            && tree.visible(self.gold_label)
            && label.y < help.y + help.h
            && help.y < label.y + label.h
            && label.x < help.x + help.w
            && label.x > help.x
        {
            let w = (label.x - MOBILE_LIST_GAP - help.x).max(0.0);
            tree.set_rect(self.help, Rect::new(help.x, help.y, w, help.h));
        }
        // `BagSelect 0,0,0,32,lt`: the buttons left to right from its corner.
        if self.kind.player_list()
            && let Some(r) = form_rect(
                forms,
                "VnPlayerInventory",
                "BagSelect",
                [outer.w, outer.h],
                [0.0; 2],
                root,
            )
        {
            for (i, &(_, id)) in self.bags.iter().enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "six buttons")]
                let x = outer.x + r.x + BAG_BUTTON * i as Unit;
                tree.set_rect(id, Rect::new(x, outer.y + r.y, BAG_BUTTON, BAG_BUTTON));
            }
        }
        if let Some(boxed) = list {
            self.layout_list(tree, forms, boxed);
        }
        self.layout_detail(tree, forms);
    }

    /// The bordered list in `boxed`: the rows, each group's header before
    /// its first row.
    fn layout_list(&self, tree: &mut Tree, forms: &UiForms, boxed: Rect) {
        let root = tree.scale().screen;
        // The box over the list's rect, the list inside its border.
        tree.set_rect(self.list_box, boxed);
        let [bl, bt, br, bb] = BOX_BORDER;
        let list = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, list);
        let row_w = (list.w
            - super::widgets::scroll_bar::BAR_WIDTH
            - super::widgets::scroll_bar::CONTENT_GAP)
            .max(0.0);
        // The crafter's rows have their own height: twice the default
        // text height (a one-line name), not the item form's 28.
        let row_h = if self.kind == PageKind::Craft {
            2.0 * super::screens::char_select::text_height(u32::MAX, tree.scale())
        } else {
            ROW_H
        };
        let row_size = [row_w, row_h];
        let row_form = self.kind.row_form();
        let header_h = super::screens::char_select::text_height(HEADER_STYLE, tree.scale());
        let mut y: Unit = 0.0;
        let mut headers = self.headers.iter().peekable();
        for (i, row) in self.rows.iter().enumerate() {
            while let Some(&&(id, _)) = headers.peek().filter(|(_, before)| *before <= i) {
                tree.set_rect(id, Rect::new(0.0, y, row_w, header_h));
                y += header_h;
                headers.next();
            }
            tree.set_rect(row.frame, Rect::new(0.0, y, row_w, row_h));
            y += row_h;
            // The children are row-relative; the name fills the row's height.
            if let Some(r) = form_rect(forms, row_form, "TxtName", row_size, [0.0; 2], root) {
                tree.set_rect(row.name, Rect::new(r.x, 0.0, r.w, row_h));
            }
            if let Some(id) = row.count
                && let Some(r) = form_rect(forms, row_form, "TxtQuantity", row_size, [0.0; 2], root)
            {
                tree.set_rect(id, r);
            }
            if let Some(r) = form_rect(forms, row_form, "Gold", row_size, [0.0; 2], root) {
                tree.set_rect(row.gold, r);
            }
        }
        // Groups with no rows left under them head the end of the list.
        for &(id, _) in headers {
            tree.set_rect(id, Rect::new(0.0, y, row_w, header_h));
            y += header_h;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
    }

    /// The detail's parts, relative to the detail (the crafter's in
    /// [`VendorWindow::measure`]).
    fn layout_detail(&self, tree: &mut Tree, forms: &UiForms) {
        if self.kind == PageKind::Craft {
            return;
        }
        let root = tree.scale().screen;
        let Some(detail) = tree.rect(self.detail) else {
            return;
        };
        let dsize = [detail.w, detail.h];
        let dform = self.kind.detail_form();
        for (ctl, id) in [
            ("ImgItem", self.detail_icon),
            ("TxtName", self.detail_name),
            ("TxtDesc", self.detail_desc),
            ("QuantityEdit", self.quantity),
            ("Gold", self.total),
        ] {
            if let Some(r) = form_rect(forms, dform, ctl, dsize, [0.0; 2], root) {
                tree.set_rect(id, r);
            }
        }
        // `TxtName 50,0,36,48 ltr` grows with the width up to the edit.
        if let (Some(q), Some(n)) = (tree.rect(self.quantity), tree.rect(self.detail_name)) {
            let w = (q.x - n.x - 4.0).max(n.w);
            tree.set_rect(self.detail_name, Rect::new(n.x, n.y, w, n.h));
        }
        if let Some(q) = form_rect(forms, dform, "QuantityEdit", dsize, [0.0; 2], root) {
            self.place_quantity(tree, forms, q);
        }
    }

    /// `QuantityEdit` is the quantity frame at `q` (detail-relative), which
    /// places its `TxtLabel`, `Edit` and `Spinner` by `[VnQuantity]` inside it.
    fn place_quantity(&self, tree: &mut Tree, forms: &UiForms, q: Rect) {
        let root = tree.scale().screen;
        for (ctl, id) in [
            ("TxtLabel", self.quantity_label),
            ("Edit", self.quantity),
            ("Spinner", self.quantity_spin),
        ] {
            if let Some(r) = form_rect(forms, QUANTITY_FORM, ctl, [q.w, q.h], [0.0; 2], root) {
                let r = r.translate([q.x, q.y]);
                if tree.rect(id) != Some(r) {
                    tree.set_rect(id, r);
                }
            }
        }
    }
}

/// A plain number's string (the gold readout's id).
const NUMBER: u32 = 4;
/// The sale confirm's slots: 6 (yes), 4 (no).
const SLOT_YES: u32 = 6;
const SLOT_NO: u32 = 4;

impl VendorWindow {
    /// Opens the window at its form row ([`DEFAULT_RECT`]).
    #[must_use]
    pub fn open(tree: &mut Tree, forms: Option<&UiForms>, view: &VendorView) -> Self {
        let window = open_vendor_frame(tree, view.title, (DEFAULT_RECT, MIN_SIZE));
        let sounds = add(tree, window, Box::new(SoundSink::default()));
        let page = PageFrames::open(tree, window, view.page.kind);
        let mut out = Self {
            window,
            tabs: Vec::new(),
            tab_kinds: Vec::new(),
            tab_widths: None,
            page,
            sounds,
            error: None,
            confirm: None,
            laid: Cell::new([0.0; 2]),
            forms: forms.filter(|f| f.form("VnBuy").is_some()).cloned(),
        };
        out.update(tree, forms, view);
        tree.raise_top_level(window);
        out
    }

    /// GWToolbox's `UpdateQuoteHelpText`: a trader page's quote help as
    /// `key` of its kind (the host's composed string with the tip).
    pub fn set_quote_help(&self, tree: &mut Tree, key: impl Fn(PageKind) -> Option<StringKey>) {
        let (Some((_, l)), Some(k)) = (self.page.quote, key(self.page.kind)) else {
            return;
        };
        if let Some(label) = tree.control_mut::<Label>(l)
            && label.text_key() != Some(k)
        {
            label.set_key(k);
        }
    }

    /// Re-projects `view`: the title, the tabs, the page (rebuilt when its
    /// kind changes) and the layout.
    pub fn update(&mut self, tree: &mut Tree, forms: Option<&UiForms>, view: &VendorView) {
        // A window kept for a new NPC's session takes its name and its tabs.
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_key(view.title);
        }
        if !view.tabs.starts_with(&self.tab_kinds) {
            for id in self.tabs.drain(..) {
                tree.remove(id);
            }
            self.tab_kinds.clear();
            self.tab_widths = None;
        }
        while self.tabs.len() < view.tabs.len() {
            let Some(&kind) = view.tabs.get(self.tabs.len()) else {
                break;
            };
            let id = kind.caption();
            let tab = add(
                tree,
                self.window,
                Box::new(Tab::new(
                    LabelText::client(id),
                    TextSource::Authored(id),
                    false,
                )),
            );
            self.tabs.push(tab);
            self.tab_kinds.push(kind);
        }
        for (i, &id) in self.tabs.iter().enumerate() {
            if let Some(t) = tree.control_mut::<Tab>(id) {
                t.set_checked(i == view.active);
            }
        }
        if self.page.kind != view.page.kind {
            // The boxes are the page's children: they go with it.
            self.close_boxes(tree);
            let old = std::mem::replace(
                &mut self.page,
                PageFrames::open(tree, self.window, view.page.kind),
            );
            old.close(tree);
        }
        // A box Escape closed is gone.
        if self.error.as_ref().is_some_and(|b| !b.is_live(tree)) {
            self.error = None;
        }
        if self.confirm.as_ref().is_some_and(|b| !b.is_live(tree)) {
            self.confirm = None;
        }
        self.page.update(tree, self.window, &view.page);
        self.layout(tree, forms);
    }

    /// The page's rect under the tab strip (the whole client without one,
    /// [`tab_body`]), window-local.
    fn body(&self, tree: &Tree) -> Option<Rect> {
        tree.rect(self.window).map(|f| tab_body(f, self.tabs.len()))
    }

    fn layout(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        self.laid.set([frame.w, frame.h]);
        let Some(body) = self.body(tree) else {
            return;
        };
        place_tabs(tree, &self.tabs, body, self.tab_widths.as_deref());
        let page = self.page_rect(body);
        self.page.layout(tree, self::forms(forms), page);
    }

    /// The page's rect in `body` ([`Self::body`]). With no strip it sits at
    /// the client's top: no page item border under tabs.
    fn page_rect(&self, body: Rect) -> Rect {
        if strip_shown(self.tabs.len()) {
            page_client(body)
        } else {
            body
        }
    }

    /// The hovered row's item and the row's absolute rect, the
    /// owner of its item tip. Each row registers one
    /// (the inventory slot's tip), on every page kind; none while a button is
    /// held (capture).
    #[must_use]
    pub fn hovered_item(&self, tree: &Tree) -> Option<(u32, Rect)> {
        if tree.has_capture() {
            return None;
        }
        let hovered = tree.hovered()?;
        let row = self.page.rows.iter().find(|r| r.frame == hovered)?;
        (row.item != 0).then_some(())?;
        Some((row.item, tree.abs_rect(row.frame)?))
    }

    /// The window's size differs from the one its page was laid
    /// out at (its grip moved); [`Self::measure`] lays it out again.
    #[must_use]
    #[allow(clippy::float_cmp, reason = "exact change detection of a stored size")]
    pub fn resized(&self, tree: &Tree) -> bool {
        tree.rect(self.window)
            .is_some_and(|r| [r.w, r.h] != self.laid.get())
    }

    /// The crafter page's code layout, which measures the cells' counts
    /// ([`craft`]); nothing on the other pages. Called each frame with the
    /// resources (as `NpcDialog::layout`).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        // A resize lays the page out again at the new size.
        if self.resized(tree) {
            self.layout(tree, self.forms.as_ref());
        }
        let body = self.body(tree);
        measure_tabs(tree, res, &self.tabs, &mut self.tab_widths, body);
        self.measure_quote(tree, res);
        if self.page.kind == PageKind::Collect {
            self.measure_collect(tree, res);
            return;
        }
        let page = &self.page;
        if page.kind != PageKind::Craft {
            return;
        }
        let t = super::screens::char_select::text_height(u32::MAX, tree.scale());
        for row in &page.rows {
            let (Some(parts), Some(r)) = (row.craft.as_ref(), tree.rect(row.frame)) else {
                continue;
            };
            let right = parts.place_row(tree, res, row.gold, [r.w, r.h], t);
            let icon = icon_rect(Rect::new(0.0, 0.0, r.w, r.h));
            let name_x = icon.x + icon.w + t;
            craft::put(
                tree,
                row.name,
                Rect::new(name_x, 0.0, (right - name_x).max(0.0), r.h),
            );
        }
        if let (Some(parts), Some(d)) = (page.detail_craft.as_ref(), tree.rect(page.detail)) {
            let frames = craft::DetailFrames {
                total: page.total,
                icon: page.detail_icon,
                name: page.detail_name,
                desc: page.detail_desc,
            };
            let quantity_shown = tree.visible(page.quantity);
            let q = parts.place_detail(tree, res, frames, [d.w, d.h], t * 0.5, quantity_shown);
            if let Some(q) = q {
                page.place_quantity(tree, forms(self.forms.as_ref()), q);
            }
        }
    }

    /// The quote help's text wrapped to its box; a change lays the page out
    /// again.
    fn measure_quote(&mut self, tree: &mut Tree, res: &mut Resources) {
        let Some((_, l)) = self.page.quote else {
            return;
        };
        let key = tree
            .control_mut::<Label>(l)
            .and_then(|label| label.text_key());
        let (Some(key), Some(r)) = (key, tree.rect(l)) else {
            return;
        };
        let text = LabelText::Client(TextSlot::new(key));
        let m = Measure::wrapped(u32::MAX, r.w);
        let h = label_size(res, tree.scale(), &text, &[], m).map(|s| s[1]);
        if self.page.quote_text_h != h {
            self.page.quote_text_h = h;
            self.layout(tree, self.forms.as_ref());
        }
    }

    /// The width the collector's page is laid out at.
    fn collect_width(&self, tree: &Tree) -> Option<Unit> {
        self.body(tree).map(|b| self.page_rect(b).w)
    }

    /// The collector's texts measured (the count's width, the wrapped
    /// text's height, the need-more line); a change lays the page out again.
    fn measure_collect(&mut self, tree: &mut Tree, res: &mut Resources) {
        use eden_client::vendor::collect::{COUNT_STYLE, NEED_STYLE};
        let Some(parts) = self.page.collect.as_ref() else {
            return;
        };
        let Some(w) = self.collect_width(tree) else {
            return;
        };
        let line = super::screens::char_select::text_height(u32::MAX, tree.scale());
        let size = |res: &mut Resources, key: Option<StringKey>, m: Measure| {
            key.and_then(|k| {
                label_size(
                    res,
                    tree.scale(),
                    &LabelText::Client(TextSlot::new(k)),
                    &[],
                    m,
                )
            })
        };
        let count_w = size(res, parts.count_key, Measure::line(COUNT_STYLE)).map_or(0.0, |s| s[0]);
        let band_x = if parts.count_key.is_some() {
            count_w + collect_layout::TOP_GAP + collect_layout::TROPHY[0] + collect_layout::TOP_GAP
        } else {
            0.0
        };
        let text_h = size(
            res,
            parts.text_key,
            Measure::wrapped(u32::MAX, (w - band_x).max(0.0)),
        )
        .map_or(3.0 * line, |s| s[1]);
        let need = size(res, parts.need_key, Measure::line(NEED_STYLE)).unwrap_or([0.0, line]);
        let sizes = CollectSizes {
            count_w,
            text_h,
            need,
        };
        if self.page.collect_sizes != Some(sizes) {
            self.page.collect_sizes = Some(sizes);
            self.layout(tree, self.forms.as_ref());
        }
    }

    /// Queues `sound` (`eden_client::vendor`'s success sounds).
    pub fn play(&self, tree: &mut Tree, sound: UiSound) {
        if let Some(s) = tree.control_mut::<SoundSink>(self.sounds) {
            s.sounds.push(sound);
        }
    }

    /// The error box, replacing an earlier one (the same child id).
    pub fn show_error(&mut self, tree: &mut Tree, text: u32) {
        MsgBox::open_error(&mut self.error, tree, "VendorError", text);
    }

    /// The sale confirm with `text` (`0x8dcf` around the item's name, composed by the
    /// host); an open one is replaced.
    pub fn ask_sell(&mut self, tree: &mut Tree, text: StringKey) {
        use eden_client::vendor::{SELL_CONFIRM_NO, SELL_CONFIRM_YES};
        if let Some(b) = self.confirm.take() {
            b.close(tree);
        }
        self.confirm = Some(MsgBox::open(
            tree,
            "VendorSellConfirm",
            text,
            &[(SLOT_YES, SELL_CONFIRM_YES), (SLOT_NO, SELL_CONFIRM_NO)],
        ));
    }

    /// The confirm's text, once the host has composed it.
    pub fn set_confirm_text(&self, tree: &mut Tree, text: StringKey) {
        if let Some(b) = self.confirm.as_ref() {
            b.set_text(tree, text);
        }
    }

    /// Whether the sale confirm is up.
    #[must_use]
    pub const fn confirming(&self) -> bool {
        self.confirm.is_some()
    }

    fn close_boxes(&mut self, tree: &mut Tree) {
        for b in [self.error.take(), self.confirm.take()]
            .into_iter()
            .flatten()
        {
            b.close(tree);
        }
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> VendorNotify {
        // Its button closes the box.
        if self.error.as_ref().is_some_and(|b| b.owns(n)) {
            MsgBox::close_in(&mut self.error, tree);
            return VendorNotify::Consumed;
        }
        // Yes sells; no does nothing. Either answer closes the box.
        if let Some(b) = self.confirm.as_ref()
            && b.owns(n)
        {
            let yes = b.pressed(n) == Some(SLOT_YES);
            if let Some(b) = self.confirm.take() {
                b.close(tree);
            }
            return if yes {
                VendorNotify::SellConfirmed
            } else {
                VendorNotify::Consumed
            };
        }
        if let Notify::Activated(id) = n
            && let Some(&(bag, _)) = self.page.bags.iter().find(|&&(_, b)| b == id)
        {
            let on = tree.control_mut::<BagButton>(id).is_some_and(|b| b.checked);
            return VendorNotify::Bag { bag, on };
        }
        // A radio click: this one on, the group's others off.
        if let Notify::Activated(id) = n
            && let Some(&(profession, _)) = self.page.professions.iter().find(|&&(_, b)| b == id)
        {
            for &(_, other) in &self.page.professions {
                if let Some(b) = tree.control_mut::<ProfessionButton>(other) {
                    b.checked = other == id;
                }
            }
            return VendorNotify::Profession(profession);
        }
        let page = &self.page;
        match n {
            Notify::CloseClicked(id) if id == self.window => return VendorNotify::Exit,
            Notify::Activated(id) if id == page.exit => return VendorNotify::Exit,
            Notify::Activated(id) if page.quote.is_some_and(|(b, _)| b == id) => {
                return if tree.is_enabled(id) {
                    VendorNotify::Quote
                } else {
                    VendorNotify::Consumed
                };
            }
            Notify::Activated(id) if id == page.action => {
                return if tree.is_enabled(page.action) {
                    VendorNotify::Action
                } else {
                    VendorNotify::Consumed
                };
            }
            Notify::CheckedOn(id) => {
                if let Some(tab) = self.tabs.iter().position(|&t| t == id) {
                    return VendorNotify::Tab(tab);
                }
            }
            Notify::Activated(id) => {
                if let Some(row) = page.rows.iter().position(|r| r.frame == id) {
                    return VendorNotify::Row(row);
                }
            }
            Notify::EditChanged(id) if id == page.quantity => {
                // A change: the text read (base 10) for the set rule,
                // the text left as typed.
                let typed = tree
                    .control_mut::<EditBox>(id)
                    .map_or(0, |e| eden_client::vendor::quantity_typed(e.typed_units()));
                self.page.quantity_typed = true;
                return VendorNotify::Quantity(typed);
            }
            Notify::Selected { id, index } if id == page.quantity_spin => {
                self.page.quantity_typed = false;
                return VendorNotify::QuantitySpin(index == super::inventory::gold::spin::UP);
            }
            _ => {}
        }
        VendorNotify::Pass(n)
    }

    /// The tabs' frames and the active page's row frames (a probe).
    #[must_use]
    pub fn tab_and_row_frames(&self) -> (Vec<FrameId>, Vec<FrameId>) {
        let rows = self.page.rows.iter().map(|r| r.frame).collect();
        (self.tabs.clone(), rows)
    }

    /// Closes the window and its boxes.
    pub fn close(mut self, tree: &mut Tree) {
        self.close_boxes(tree);
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
