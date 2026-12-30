//! The Xunlai storage window (style [`WINDOW_STYLE`], title [`TITLE`] "Vault
//! Box", form rect 250,435 239×0 `lt`), opened by `StoC 131 InteractUi` kind 0.
//!
//! - The gold in the border: [`GoldDisplay`], [`GOLD_ROW_H`] tall.
//! - Deposit Funds [`text::DEPOSIT`], Withdraw Funds [`text::WITHDRAW`],
//!   Deposit All Materials [`text::DEPOSIT_MATERIALS`]: [`Button`]s,
//!   [`button_size`].
//! - Centred and stacked down: the gold row (24), the buttons (at least 120
//!   wide, native height), then the page control at its own size
//!   ([`StorageWindow::open`], [`StorageWindow::measure`]).
//! - The page control ([`page`]): tabs at their native width from x 8, a row
//!   down when the next does not fit, 26 tall; the page 2 up into the strip
//!   ([`tab_rects`]).
//! - The control's width is the widest page's native size plus the page item's
//!   border ([`page::ITEM_BORDER`]): 211 + 16 = 227, centred in the 211 client
//!   and 8 past each side ([`control_width`]).
//! - [`page::ITEM_ART`] is a nine-slice over the page.
//! - Tabs sit under the page items; the active one is checked, over the panel
//!   ([`TAB_LAYER`], [`ACTIVE_TAB_LAYER`]).
//! - The pages: the unlocked panes, then locked (disabled) ones up to 14, then
//!   material storage when `StoC 131`'s flags have bit 1 ([`tabs`]).
//! - A tab is 43 × 32 with its [`TAB_ICONS`] cell; with the anniversary flag
//!   (`StoC 131` bit 2) the last unlocked pane has the [`ANNIVERSARY_ICON`] and
//!   the items past it move one cell back; material storage has the
//!   [`MATERIALS_ICON`]; locked items are faded to 0.5
//!   ([`StorageTab`], [`tab_icon`]).
//! - A pane is a bag page without a header ([`super::BagFrame`]); material
//!   storage is the element bag ([`elements`]).
//! - Deposit is possible while storage gold < 1 000 000 and the character has
//!   gold; withdraw while there is storage gold and the character has
//!   < 100 000 ([`StorageView::can_deposit`] / [`StorageView::can_withdraw`]).
//!
//! A drop on a pane's tab moves the item to that pane, slot `0xff`: the server
//! picks the slot (the host's `ANY_SLOT`). With Shift a stack asks how many
//! (the host's prompt) and the tab opens. Material storage takes a material
//! anywhere on its page or on its tab, into the material's own slot. A drop
//! between two slots of a pane does nothing.
//!
//! Eden's divergences, recorded: the unlocked count is the panes the server
//! added (the game's feature total is not tracked); the 0.5 s drag-hover page
//! switch is `Pending`; the mobile page's list leaves the locked panes out.

use eden_client::ui_strings::StringKey;

use super::super::measure::{Measure, string_size};
use super::super::screens::char_select::DROP_LIST_H;
use super::super::skin::{self, ImageCell};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{self, Button, ButtonSkin, ButtonState};
use super::super::widgets::drop_list::{self, DropList, DropListPopup};
use super::super::widgets::label::Label;
use super::super::widgets::page_item::page_item_client;
use super::super::widgets::tab::{TAB_CHECKED, TAB_UNCHECKED};
use super::super::widgets::window_frame::{Window, client_border};
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, Unit,
};
use super::gold::GoldDisplay;
use super::{BagAction, BagFrame, BagView, HEADER_HEIGHT, MIN_COLUMNS, bag_size, columns};
use elements::ElementPage;

/// The window's style: close box `0x1`, caption `0x40`, `0x100`.
pub const WINDOW_STYLE: u32 = 0x141;
/// The title, "Vault Box".
pub const TITLE: u32 = 0x31b;
/// The form position and width; the height follows the content.
pub const WINDOW_RECT: Rect = Rect::new(250.0, 435.0, 239.0, 0.0);

/// The client strings.
pub mod text {
    /// "Deposit Funds".
    pub const DEPOSIT: u32 = 0x31c;
    /// The deposit prompt's OK, "Deposit".
    pub const DEPOSIT_OK: u32 = 0x31d;
    /// The deposit prompt.
    pub const DEPOSIT_PROMPT: u32 = 0x31e;
    /// "Withdraw Funds".
    pub const WITHDRAW: u32 = 0x31f;
    /// The withdraw prompt's OK, "Withdraw".
    pub const WITHDRAW_OK: u32 = 0x320;
    /// The withdraw prompt.
    pub const WITHDRAW_PROMPT: u32 = 0x321;
    /// "Deposit All Materials".
    pub const DEPOSIT_MATERIALS: u32 = 0x1_3969;
}

pub mod elements;

/// The gold row's height.
pub const GOLD_ROW_H: Unit = 24.0;
/// A button's least width.
pub const BUTTON_MIN_W: Unit = 120.0;
/// The buttons' style: aspect 1×.
const BUTTON_STYLE: u32 = 0x4_0300;

/// A button's size for its label measured on one line, at least
/// [`BUTTON_MIN_W`] wide.
#[must_use]
pub fn button_size(label: [Unit; 2]) -> [Unit; 2] {
    let [w, h] = button::native_size(label, BUTTON_STYLE, 0.0);
    [w.max(BUTTON_MIN_W), h]
}

/// The page control's metrics.
pub mod page {
    use super::Unit;
    /// The first tab's x.
    pub const X: Unit = 8.0;
    /// Between tabs.
    pub const GAP: Unit = 0.0;
    /// The page's reach into the strip.
    pub const BELOW: Unit = -2.0;
    /// A tab row's height.
    pub const HEIGHT: Unit = 26.0;
    /// The page item's client border, top-down `[left, top, right, bottom]`.
    pub const ITEM_BORDER: [Unit; 4] = crate::game::widgets::page_item::PAGE_ITEM_BORDER;
    /// The page item's art (`{32, 32}`).
    pub const ITEM_ART: u32 = crate::game::widgets::page_item::PAGE_ITEM_ART;
}

/// A page's content width: the widest page's native width: a pane's
/// ([`MIN_COLUMNS`]) or material storage's ([`elements::PAGE_W`]).
#[must_use]
pub fn page_content_width() -> Unit {
    bag_size(MIN_COLUMNS, 0)[0].max(elements::PAGE_W)
}

/// The page control's native width: [`page_content_width`] plus the page
/// item's border. 227, wider than the window's client (211): it is centred
/// unclamped, 8 past each side, and 5 tabs fit a row (8 + 5 · 43 = 223).
#[must_use]
pub fn control_width() -> Unit {
    page_content_width() + page::ITEM_BORDER[0] + page::ITEM_BORDER[2]
}

/// The page item under the shown page: [`page::ITEM_ART`].
#[derive(Debug, Default)]
struct PageItem;

impl Control for PageItem {
    fn kind(&self) -> &'static str {
        "storage_page"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nine_slice(
            out,
            res,
            page::ITEM_ART,
            view.rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// A tab's native width.
pub const TAB_W: Unit = 43.0;
/// The tab images: 32×32 cells in 256×256 (path units `0x3f9c 0x0104`).
pub const TAB_ART: u32 = 277_149;
const TAB_CELL: [u32; 2] = [32, 32];
const TAB_SHEET: [u32; 2] = [256, 256];
/// The image cell per page item: I–IV, V–VIII, IX–XII,
/// XIII, then the anniversary gift (a fourteenth pane) and material storage.
pub const TAB_ICONS: [u32; 15] = [0, 1, 2, 3, 8, 9, 10, 11, 4, 5, 6, 7, 12, 16, 17];
/// The anniversary pane's gift.
pub const ANNIVERSARY_ICON: u32 = 16;
/// Material storage's hammer.
pub const MATERIALS_ICON: u32 = 17;
/// Material storage's page item (`0xe`).
pub const MATERIALS_TAB: usize = 14;
/// The storage panes (bag slot id 7–20).
pub const MAX_PANES: usize = 14;
/// The image's offset in the tab (10 in, 4 down).
const TAB_ICON_AT: [Unit; 2] = [10.0, 4.0];
/// The fade on a locked tab (0.5).
const LOCKED_ALPHA: u8 = 0x80;
/// A tab's layer: under the page items (layer 0). The active one goes over
/// its page item, so the page panel covers the other tabs' feet (2 units, and
/// their icons' 4 below the tab) while the active tab, icon whole, joins the
/// panel.
pub const TAB_LAYER: i32 = crate::game::widgets::page_item::PAGE_TAB_LAYER;
/// The active tab's layer.
pub const ACTIVE_TAB_LAYER: i32 = crate::game::widgets::page_item::PAGE_ACTIVE_TAB_LAYER;

/// What one tab is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKind {
    /// An unlocked pane: its bag slot id.
    Pane(u8),
    /// Material storage.
    Materials,
    /// A pane not unlocked.
    Locked,
}

/// One tab as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabSpec {
    /// What it opens.
    pub kind: TabKind,
    /// Its [`TAB_ART`] cell.
    pub icon: u32,
    /// Faded (0.5).
    pub faded: bool,
}

/// Page item `i`'s cell, with `unlocked` panes and the anniversary flag.
#[must_use]
pub fn tab_icon(i: usize, unlocked: usize, anniversary: bool) -> u32 {
    let cell = |i: Option<usize>| i.and_then(|i| TAB_ICONS.get(i)).copied().unwrap_or(0);
    let last = unlocked.checked_sub(1);
    match last {
        Some(last) if anniversary && i == last => ANNIVERSARY_ICON,
        _ if anniversary && i == MATERIALS_TAB => MATERIALS_ICON,
        Some(last) if anniversary && i > last => cell(i.checked_sub(1)),
        _ => cell(Some(i)),
    }
}

/// The page items: the unlocked `panes` (their bag slots, in order), the
/// locked ones up to [`MAX_PANES`], material storage last when `materials`.
#[must_use]
pub fn tabs(panes: &[u8], materials: bool, anniversary: bool) -> Vec<TabSpec> {
    let n = panes.len().min(MAX_PANES);
    let spec = |i: usize, kind: TabKind| {
        let icon = tab_icon(i, n, anniversary);
        TabSpec {
            kind,
            icon,
            faded: i >= n && icon != MATERIALS_ICON,
        }
    };
    let locked = (n..MAX_PANES).map(|i| spec(i, TabKind::Locked));
    panes
        .iter()
        .take(n)
        .enumerate()
        .map(|(i, &p)| spec(i, TabKind::Pane(p)))
        .chain(locked)
        .chain(materials.then(|| spec(MATERIALS_TAB, TabKind::Materials)))
        .collect()
}

/// The tab rects in a control `width` wide, and the page's top.
#[must_use]
pub fn tab_rects(count: usize, width: Unit) -> (Vec<Rect>, Unit) {
    let (mut x, mut y) = (page::X, 0.0);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if x + TAB_W + page::GAP > width && x > page::X {
            x = page::X;
            y += page::HEIGHT;
        }
        out.push(Rect::new(x, y, TAB_W, page::HEIGHT));
        x += TAB_W + page::GAP;
    }
    let top = if count == 0 {
        0.0
    } else {
        y + page::HEIGHT + page::BELOW
    };
    (out, top)
}

/// One tab.
#[derive(Debug)]
pub struct StorageTab {
    icon: u32,
    faded: bool,
    checked: bool,
    state: ButtonState,
}

impl Control for StorageTab {
    fn kind(&self) -> &'static str {
        "storage_tab"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let alpha = if self.faded { LOCKED_ALPHA } else { 0xff };
        let colour = [0xff, 0xff, 0xff, alpha];
        let art = if self.checked {
            TAB_CHECKED
        } else {
            TAB_UNCHECKED
        };
        skin::nine_slice(out, res, art, view.rect, view.scale, colour, Blend::Alpha);
        let side = view.rect.w.min(view.rect.h);
        let at = Rect::new(
            view.rect.x + TAB_ICON_AT[0],
            view.rect.y + TAB_ICON_AT[1],
            side,
            side,
        );
        let cell = ImageCell {
            index: self.icon,
            cell: TAB_CELL,
            sheet: TAB_SHEET,
        };
        skin::image(
            out,
            res,
            TAB_ART,
            Some(cell),
            at,
            view.scale,
            colour,
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "what the account has and which buttons are live"
)]
pub struct StorageView {
    /// The unlocked panes: (bag slot id, the pane), in slot order.
    pub panes: Vec<(u8, BagView)>,
    /// Material storage (bag slot id 5, slots by element), if the
    /// account has it (`StoC 131` flags bit 1).
    pub materials: Option<BagView>,
    /// The anniversary pane (`StoC 131` flags bit 2).
    pub anniversary: bool,
    /// Storage gold.
    pub gold: u32,
    /// Deposit Funds is possible.
    pub can_deposit: bool,
    /// Withdraw Funds is possible.
    pub can_withdraw: bool,
    /// Deposit All Materials: a material is carried.
    pub can_deposit_materials: bool,
}

/// What [`StorageWindow::notify`] made of a notify.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StorageNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled (a tab picked: the caller re-projects).
    Consumed,
    /// Deposit Funds.
    Deposit,
    /// Withdraw Funds.
    Withdraw,
    /// Deposit All Materials.
    DepositMaterials,
    /// The shown page's `slot` dropped on a place of the storage.
    Move {
        /// The page's bag slot.
        pane: u8,
        /// From.
        slot: usize,
        /// To.
        to: StoragePlace,
    },
    /// A click (no drag) on the shown page's `slot`.
    Click {
        /// The page's bag slot.
        pane: u8,
        /// The slot.
        slot: usize,
    },
    /// The shown page's `slot` dropped at `point` outside the window.
    DropElsewhere {
        /// The page's bag slot.
        pane: u8,
        /// The slot.
        slot: usize,
        /// Where (absolute).
        point: [Unit; 2],
    },
}

/// A place in the storage that takes a dropped item
/// ([`StorageWindow::place_under`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoragePlace {
    /// The pane's bag slot.
    pub pane: u8,
    /// The slot under the pointer; `None` on a tab, and on material
    /// storage, where the item's own material says the slot.
    pub slot: Option<usize>,
    /// It is the pane's tab.
    pub tab: bool,
}

/// The storage's names in the mobile page's list, by [`TAB_ICONS`] cell.
pub const TAB_NAMES: [u32; 15] = [
    0xba90, 0xba91, 0xba92, 0xba93, 0x1_55ee, 0x1_55ef, 0x1_55f0, 0x1_55f1, 0x1_55f2, 0x1_87ba,
    0x1_87bb, 0x1_87bc, 0x1_87bd, 0x1_87b7, 0x4803,
];
/// The unclaimed items' bag slot id.
pub const UNCLAIMED_SLOT: u8 = 6;
/// The mobile page's gold readout's width, and what is free left of it.
const MOBILE_GOLD_W: Unit = 120.0;
const MOBILE_GOLD_GAP: Unit = 8.0;
/// The mobile page's panel reaches this far up under its list of panes.
const MOBILE_LIST_OVERLAP: Unit = 4.0;

/// A tab's name.
fn tab_name(spec: TabSpec) -> u32 {
    let cell = TAB_ICONS.iter().position(|&icon| icon == spec.icon);
    let name = cell.and_then(|i| TAB_NAMES.get(i));
    name.copied().unwrap_or_default()
}

/// The material storage bag's slot id.
pub const MATERIALS_SLOT: u8 = 5;

/// The open window.
#[derive(Debug)]
pub struct StorageWindow {
    /// The dialog.
    pub window: FrameId,
    gold: FrameId,
    deposit: FrameId,
    withdraw: FrameId,
    materials_button: FrameId,
    /// The three buttons' sizes ([`button_size`]; measured by
    /// [`Self::measure`]).
    button_sizes: [[Unit; 2]; 3],
    tabs: Vec<(FrameId, TabSpec)>,
    /// The page item's art ([`PageItem`]), under the shown page.
    item: FrameId,
    page: FrameId,
    /// Material storage's page and its slots' counts.
    elements: FrameId,
    counts: Vec<FrameId>,
    /// The client width.
    width: Unit,
    active: usize,
    /// On the mobile interface it stands in the inventory's page.
    mobile: Option<MobileParts>,
}

/// What only the mobile page has.
#[derive(Debug)]
struct MobileParts {
    /// The list of the panes in place of the tabs; `None` for the unclaimed
    /// items, which are one bag.
    list: Option<FrameId>,
    /// Its place in the page.
    place: Rect,
}

impl StorageWindow {
    /// Opens the window on its first pane.
    pub fn open(tree: &mut Tree, view: &StorageView) -> Self {
        let root = tree.root();
        let [_, top, _, bottom] = client_border(WINDOW_STYLE);
        let mut spec = FrameSpec::new(
            Rect::new(WINDOW_RECT.x, WINDOW_RECT.y, WINDOW_RECT.w, top + bottom),
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::super::window_styles::WindowKind::Dialog(0x25),
            [0.0, 0.0],
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("InvAccount"));
        // `InvAccount` lock `lt`.
        tree.anchor_window(
            window,
            super::super::layout::WindowKey(0x43),
            super::super::layout::frame_flags::LEFT | super::super::layout::frame_flags::TOP,
        );
        Self::build(tree, window, view, None)
    }

    /// The storage in the mobile page `window` at `place`; `unclaimed`: the
    /// unclaimed items, the only pane of `view`.
    pub fn open_in(
        tree: &mut Tree,
        window: FrameId,
        place: Rect,
        view: &StorageView,
        unclaimed: bool,
    ) -> Self {
        let list = (!unclaimed).then(|| {
            let list = DropList::new(Vec::<LabelText>::new(), TextSource::Runtime, 0);
            tree.add(window, FrameSpec::new(Rect::default(), Box::new(list)))
        });
        Self::build(tree, window, view, Some(MobileParts { list, place }))
    }

    /// The frames in `window`.
    fn build(
        tree: &mut Tree,
        window: FrameId,
        view: &StorageView,
        mobile: Option<MobileParts>,
    ) -> Self {
        let [left, top, right, _] = client_border(WINDOW_STYLE);
        let width = WINDOW_RECT.w - left - right;
        let gold = tree.add(
            window,
            FrameSpec::new(
                Rect::new(left, top, width, GOLD_ROW_H),
                Box::new(GoldDisplay::new(view.gold)),
            ),
        );
        let button = |tree: &mut Tree, id: u32| {
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            );
            tree.add(window, FrameSpec::new(Rect::default(), Box::new(b)))
        };
        let deposit = button(tree, text::DEPOSIT);
        let withdraw = button(tree, text::WITHDRAW);
        let materials_button = button(tree, text::DEPOSIT_MATERIALS);
        tree.set_enabled(materials_button, false);
        if let Some(m) = &mobile {
            // The action list has these.
            for id in [deposit, withdraw, materials_button] {
                tree.set_visible(id, false);
            }
            tree.set_visible(gold, m.list.is_some());
        }
        let item = tree.add(window, FrameSpec::new(Rect::default(), Box::new(PageItem)));
        tree.set_mouse_enabled(item, false);
        let page = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(BagFrame::new(false))),
        );
        let elements = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(ElementPage::default())),
        );
        let counts = elements::cells()
            .iter()
            .map(|_| {
                let l = Label::new(
                    LabelText::Client(TextSlot::new(StringKey::Id(0))),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(LayoutFlags::RIGHT | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                );
                let id = tree.add(elements, FrameSpec::new(Rect::default(), Box::new(l)));
                tree.set_mouse_enabled(id, false);
                id
            })
            .collect();
        // The label unmeasured: one line high, the least width.
        let line = button::native_height(tree.scale());
        let mut out = Self {
            window,
            gold,
            deposit,
            withdraw,
            materials_button,
            button_sizes: [[BUTTON_MIN_W, line]; 3],
            tabs: Vec::new(),
            item,
            page,
            elements,
            counts,
            width,
            active: 0,
            mobile,
        };
        out.update(tree, view);
        out
    }

    /// The buttons' labels measured; re-lays the window when a size changed.
    /// Call each frame with the resources.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let ids = [text::DEPOSIT, text::WITHDRAW, text::DEPOSIT_MATERIALS];
        let mut changed = false;
        for (size, id) in self.button_sizes.iter_mut().zip(ids) {
            let Some(label) = string_size(res, &scale, id, Measure::line(u32::MAX)) else {
                continue;
            };
            let s = button_size(label);
            // A re-layout on any change: the sizes are measured, not computed.
            #[allow(clippy::float_cmp, reason = "change detection, exact by design")]
            let differs = *size != s;
            if differs {
                *size = s;
                changed = true;
            }
        }
        if changed {
            self.layout(tree);
        }
    }

    /// Lays out the gold, the buttons centred and stacked, the tab strip, the
    /// shown page, and sets the window's height.
    fn layout(&self, tree: &mut Tree) {
        if let Some(parts) = &self.mobile {
            self.layout_mobile(tree, parts);
            return;
        }
        let [left, top, _, bottom] = client_border(WINDOW_STYLE);
        let mut y = top + GOLD_ROW_H;
        let buttons = [self.deposit, self.withdraw, self.materials_button];
        for (&id, &[w, h]) in buttons.iter().zip(&self.button_sizes) {
            let x = left + ((self.width - w) * 0.5).trunc();
            tree.set_rect(id, Rect::new(x, y, w, h));
            y += h;
        }
        // The page control at its native width, centred (8 past each side).
        let control_w = control_width();
        let control_x = left + ((self.width - control_w) * 0.5).trunc();
        let (rects, page_top) = tab_rects(self.tabs.len(), control_w);
        for (&(id, _), rect) in self.tabs.iter().zip(&rects) {
            tree.set_rect(id, rect.translate([control_x, y]));
        }
        let item_y = y + page_top;
        let [border_l, border_t, _, border_b] = page::ITEM_BORDER;
        let content_w = page_content_width();
        let materials = self.active_pane() == Some(MATERIALS_SLOT);
        let page_h = self.page_height(tree);
        let (shown, hidden) = if materials {
            (self.elements, self.page)
        } else {
            (self.page, self.elements)
        };
        let item_h = border_t + page_h + border_b;
        tree.set_rect(self.item, Rect::new(control_x, item_y, control_w, item_h));
        let page_x = control_x + border_l;
        let page_y = item_y + border_t;
        tree.set_visible(shown, true);
        tree.set_visible(hidden, false);
        tree.set_rect(shown, Rect::new(page_x, page_y, content_w, page_h));
        tree.set_rect(hidden, Rect::new(page_x, page_y, content_w, 0.0));
        if materials {
            for (k, &id) in self.counts.iter().enumerate() {
                tree.set_rect(id, elements::count_rect(elements::cell_rect(k)));
            }
        }
        if let Some(r) = tree.rect(self.window) {
            let h = item_y + item_h + bottom;
            if (r.h - h).abs() > f32::EPSILON {
                tree.set_rect(self.window, Rect::new(r.x, r.y, r.w, h));
            }
        }
    }

    /// The shown page's own height.
    fn page_height(&self, tree: &mut Tree) -> Unit {
        if self.active_pane() == Some(MATERIALS_SLOT) {
            let n = tree
                .control_mut::<ElementPage>(self.elements)
                .map_or(0, |p| p.cells.len());
            elements::page_size(n)[1]
        } else {
            let n = tree
                .control_mut::<BagFrame>(self.page)
                .map_or(0, |f| f.bag.slots.len());
            bag_size(columns(page_content_width()), n)[1] - HEADER_HEIGHT
        }
    }

    /// The mobile page: the list of panes beside the gold, under them the
    /// shown pane as large as fits.
    fn layout_mobile(&self, tree: &mut Tree, parts: &MobileParts) {
        let place = parts.place;
        let mut y = place.y;
        if let Some(list) = parts.list {
            let w = (place.w - MOBILE_GOLD_W - MOBILE_GOLD_GAP).max(1.0);
            tree.set_rect(list, Rect::new(place.x, y, w, DROP_LIST_H));
            let gold_y = y + (DROP_LIST_H - GOLD_ROW_H) * 0.5;
            let gold_x = place.right() - MOBILE_GOLD_W;
            tree.set_rect(
                self.gold,
                Rect::new(gold_x, gold_y, MOBILE_GOLD_W, GOLD_ROW_H),
            );
            y += DROP_LIST_H - MOBILE_LIST_OVERLAP;
        }
        let item = Rect::new(place.x, y, place.w, (place.bottom() - y).max(0.0));
        tree.set_rect(self.item, item);
        let room = page_item_client(item.w, item.h).translate([item.x, item.y]);
        let (w, h) = (page_content_width(), self.page_height(tree));
        let scale = (room.w / w).min(room.h / h);
        let page = Rect::new(
            room.x + (room.w - w * scale) * 0.5,
            room.y,
            w * scale,
            h * scale,
        );
        if let Some(f) = tree.control_mut::<BagFrame>(self.page) {
            f.scale = scale;
        }
        if let Some(p) = tree.control_mut::<ElementPage>(self.elements) {
            p.scale = scale;
        }
        let materials = self.active_pane() == Some(MATERIALS_SLOT);
        tree.set_visible(self.page, !materials);
        tree.set_visible(self.elements, materials);
        tree.set_rect(self.page, page);
        tree.set_rect(self.elements, page);
        for (k, &id) in self.counts.iter().enumerate() {
            let cell = tree
                .control_mut::<ElementPage>(self.elements)
                .map_or_default(|p| p.cell_rect(k));
            tree.set_rect(id, elements::count_rect(cell));
        }
    }

    /// Its place in the mobile page.
    pub fn place(&mut self, tree: &mut Tree, place: Rect) {
        let parts = self.mobile.as_mut().filter(|m| m.place != place);
        if let Some(parts) = parts {
            parts.place = place;
            self.layout(tree);
        }
    }

    /// Lights the shown pane's `slot`, whose item is chosen on the mobile
    /// page.
    pub fn light(&self, tree: &mut Tree, slot: Option<usize>) {
        if let Some(f) = tree.control_mut::<BagFrame>(self.page) {
            f.selected = slot;
        }
    }

    /// The tabs that open, by their place in the mobile page's list.
    fn open_tabs(&self) -> impl Iterator<Item = (usize, &TabSpec)> {
        let tabs = self.tabs.iter().map(|(_, spec)| spec).enumerate();
        tabs.filter(|(_, spec)| spec.kind != TabKind::Locked)
    }

    /// The mobile page's list picked a pane; `None` when `id` is not its.
    fn picked(&mut self, tree: &mut Tree, id: FrameId) -> Option<StorageNotify> {
        let list = self.mobile.as_ref()?.list?;
        let its = id == list
            || tree
                .control_mut::<DropListPopup>(id)
                .is_some_and(|p| p.owner() == list);
        if !its {
            return None;
        }
        if drop_list::route(tree, Notify::Activated(id)) == Some(Notify::Activated(list)) {
            let at = tree.control_mut::<DropList>(list)?.selected();
            let tab = self.open_tabs().nth(at).map(|(i, _)| i);
            if let Some(tab) = tab {
                self.set_active(tree, tab);
            }
        }
        Some(StorageNotify::Consumed)
    }

    /// The page shown: (bag slot id, its view).
    fn shown<'a>(&self, view: &'a StorageView) -> Option<(u8, &'a BagView)> {
        match self.tabs.get(self.active)?.1.kind {
            TabKind::Pane(slot) => view.panes.iter().find(|p| p.0 == slot).map(|p| (p.0, &p.1)),
            TabKind::Materials => view.materials.as_ref().map(|m| (MATERIALS_SLOT, m)),
            TabKind::Locked => None,
        }
    }

    /// Re-projects `view`: gold, buttons, tabs, the shown page, the size.
    pub fn update(&mut self, tree: &mut Tree, view: &StorageView) {
        if let Some(g) = tree.control_mut::<GoldDisplay>(self.gold) {
            g.set_amount(view.gold);
        }
        tree.set_enabled(self.deposit, view.can_deposit);
        tree.set_enabled(self.withdraw, view.can_withdraw);
        let slots: Vec<u8> = view.panes.iter().map(|p| p.0).collect();
        let specs = tabs(&slots, view.materials.is_some(), view.anniversary);
        if specs.iter().ne(self.tabs.iter().map(|t| &t.1)) {
            for (id, _) in self.tabs.drain(..) {
                tree.remove(id);
            }
            if self.active >= specs.len() {
                self.active = 0;
            }
            for (i, spec) in specs.iter().enumerate() {
                let tab = StorageTab {
                    icon: spec.icon,
                    faded: spec.faded,
                    checked: i == self.active,
                    state: ButtonState::default(),
                };
                let id = tree.add(self.window, FrameSpec::new(Rect::default(), Box::new(tab)));
                tree.set_enabled(id, spec.kind != TabKind::Locked);
                tree.set_layer(id, TAB_LAYER);
                tree.set_visible(id, self.mobile.is_none());
                self.tabs.push((id, *spec));
            }
            self.set_active(tree, self.active);
            let names = self
                .open_tabs()
                .map(|(_, s)| LabelText::client(tab_name(*s)));
            let names: Vec<LabelText> = names.collect();
            let at = self.open_tabs().position(|(i, _)| i == self.active);
            let list = self.mobile.as_ref().and_then(|m| m.list);
            if let Some(d) = list.and_then(|l| tree.control_mut::<DropList>(l)) {
                d.set_items(names, at.unwrap_or_default());
            }
        }
        let bag = self.shown(view).map_or_default(|(_, b)| b.clone());
        if self.active_pane() == Some(MATERIALS_SLOT) {
            self.set_counts(tree, &bag);
        } else if let Some(f) = tree.control_mut::<BagFrame>(self.page) {
            f.bag = bag;
            f.cols = columns(page_content_width());
        }
        self.layout(tree);
        tree.set_enabled(self.materials_button, view.can_deposit_materials);
    }

    /// Material storage's slots' counts.
    fn set_counts(&self, tree: &mut Tree, bag: &BagView) {
        let cells = tree.control_mut::<ElementPage>(self.elements).map(|p| {
            p.set_bag(bag);
            p.cells.clone()
        });
        for (&id, &(_, n)) in self.counts.iter().zip(cells.iter().flatten()) {
            if let Some(l) = tree.control_mut::<Label>(id) {
                l.set_key(
                    StringKey::numbered(elements::NUMBER, &[u32::from(n)])
                        .unwrap_or(StringKey::Id(0)),
                );
            }
        }
        self.colour_counts(tree);
    }

    /// The counts' colours: with items, none, lit.
    fn colour_counts(&self, tree: &mut Tree) {
        let Some(page) = tree.control_mut::<ElementPage>(self.elements) else {
            return;
        };
        let lit = page.lit;
        let colours = page.cells.iter();
        let colours: Vec<_> = colours
            .map(|&(e, n)| elements::count_colour(n, lit == Some(e)))
            .collect();
        for (&id, colour) in self.counts.iter().zip(colours) {
            if let Some(l) = tree.control_mut::<Label>(id) {
                l.set_colour(Some(colour));
            }
        }
    }

    /// Lights material storage's slot of `element` (the dragged material's
    /// own), every other goes dark. Call each frame.
    pub fn light_material(&self, tree: &mut Tree, element: Option<usize>) {
        if let Some(p) = tree.control_mut::<ElementPage>(self.elements)
            && p.lit != element
        {
            p.lit = element;
            self.colour_counts(tree);
        }
    }

    /// The place under `point` (absolute) that takes a dropped item: the
    /// shown pane's slot, all of the material page, or a tab.
    pub fn place_under(&self, tree: &mut Tree, point: [Unit; 2]) -> Option<StoragePlace> {
        if self.on_materials(tree, point) {
            return Some(StoragePlace {
                pane: MATERIALS_SLOT,
                slot: None,
                tab: false,
            });
        }
        if let Some((pane, slot)) = self.active_pane().zip(self.slot_under(tree, point)) {
            return Some(StoragePlace {
                pane,
                slot: Some(slot),
                tab: false,
            });
        }
        self.tab_under(tree, point).map(|pane| StoragePlace {
            pane,
            slot: None,
            tab: true,
        })
    }

    /// Whether `point` (absolute) is on the shown material page, its gaps
    /// and edges included.
    pub fn on_materials(&self, tree: &Tree, point: [Unit; 2]) -> bool {
        self.active_pane() == Some(MATERIALS_SLOT)
            && tree.abs_rect(self.elements).is_some_and(|r| r.hit(point))
    }

    /// Opens `pane`'s tab (the caller re-projects).
    pub fn open_pane(&mut self, tree: &mut Tree, pane: u8) {
        let kind = if pane == MATERIALS_SLOT {
            TabKind::Materials
        } else {
            TabKind::Pane(pane)
        };
        if let Some(i) = self.tabs.iter().position(|(_, spec)| spec.kind == kind) {
            self.set_active(tree, i);
            let at = self.open_tabs().position(|(tab, _)| tab == i);
            let list = self.mobile.as_ref().and_then(|m| m.list);
            if let Some((at, d)) = at.zip(list.and_then(|l| tree.control_mut::<DropList>(l))) {
                d.set_selected(at);
            }
        }
    }

    /// The shown page's bag slot.
    #[must_use]
    pub fn active_pane(&self) -> Option<u8> {
        match self.tabs.get(self.active)?.1.kind {
            TabKind::Pane(slot) => Some(slot),
            TabKind::Materials => Some(MATERIALS_SLOT),
            TabKind::Locked => None,
        }
    }

    /// The pane whose tab is under `point` (absolute), if it is a page.
    pub fn tab_under(&self, tree: &Tree, point: [Unit; 2]) -> Option<u8> {
        self.tabs.iter().find_map(|&(id, spec)| {
            let hit = tree.abs_rect(id).is_some_and(|r| r.hit(point));
            match spec.kind {
                TabKind::Pane(slot) if hit => Some(slot),
                TabKind::Materials if hit => Some(MATERIALS_SLOT),
                _ => None,
            }
        })
    }

    /// A notify: a tab picks the page (the caller re-projects); the buttons;
    /// the page's drags.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> StorageNotify {
        let Notify::Activated(id) = n else {
            return StorageNotify::Pass(n);
        };
        if let Some(n) = self.picked(tree, id) {
            return n;
        }
        if let Some((i, &(_, spec))) = self.tabs.iter().enumerate().find(|t| t.1.0 == id) {
            if spec.kind != TabKind::Locked {
                self.set_active(tree, i);
            }
            return StorageNotify::Consumed;
        }
        if id == self.deposit {
            return StorageNotify::Deposit;
        }
        if id == self.withdraw {
            return StorageNotify::Withdraw;
        }
        if id == self.materials_button {
            return StorageNotify::DepositMaterials;
        }
        if id != self.page && id != self.elements {
            return StorageNotify::Pass(n);
        }
        let Some(pane) = self.active_pane() else {
            return StorageNotify::Consumed;
        };
        let action = if id == self.elements {
            tree.control_mut::<ElementPage>(id)
                .and_then(|p| p.action.take())
        } else {
            tree.control_mut::<BagFrame>(id)
                .and_then(|f| f.action.take())
        };
        match action {
            Some(BagAction::Drop(slot, point)) => match self.place_under(tree, point) {
                Some(to) => StorageNotify::Move { pane, slot, to },
                None => StorageNotify::DropElsewhere { pane, slot, point },
            },
            Some(BagAction::Click(slot)) => StorageNotify::Click { pane, slot },
            _ => StorageNotify::Consumed,
        }
    }

    /// Tab `i` checked and over the page panel ([`ACTIVE_TAB_LAYER`]), the
    /// others unchecked under it ([`TAB_LAYER`]).
    fn set_active(&mut self, tree: &mut Tree, i: usize) {
        self.active = i;
        for (j, &(t, _)) in self.tabs.iter().enumerate() {
            let on = j == i;
            if let Some(tab) = tree.control_mut::<StorageTab>(t) {
                tab.checked = on;
            }
            tree.set_layer(t, if on { ACTIVE_TAB_LAYER } else { TAB_LAYER });
        }
    }

    /// Picks the material storage tab, if there is one (shots).
    pub fn select_materials(&mut self, tree: &mut Tree) {
        if let Some(&(id, _)) = self.tabs.iter().find(|t| t.1.kind == TabKind::Materials) {
            let _ = self.notify(tree, Notify::Activated(id));
        }
    }

    /// The pane's bag page.
    pub const fn page(&self) -> FrameId {
        self.page
    }

    /// The shown page's slot under `point` (absolute); on material storage
    /// the element whose slot it is.
    pub fn slot_under(&self, tree: &mut Tree, point: [Unit; 2]) -> Option<usize> {
        let materials = self.active_pane() == Some(MATERIALS_SLOT);
        let page = if materials { self.elements } else { self.page };
        let at = tree.abs_rect(page)?;
        if !at.hit(point) {
            return None;
        }
        let local = [point[0] - at.x, point[1] - at.y];
        if materials {
            tree.control_mut::<ElementPage>(page)?.element_at(local)
        } else {
            tree.control_mut::<BagFrame>(page)?.slot_at(local)
        }
    }

    /// The shown page's slot under the pointer while that page is
    /// the hovered frame, and the slot's absolute rect (its item tip's
    /// owner, as an Inventory Bags slot's); on material storage the
    /// element whose slot it is. None while a button is held.
    pub fn hovered_slot(&self, tree: &mut Tree) -> Option<(usize, Rect)> {
        if tree.has_capture() {
            return None;
        }
        let materials = self.active_pane() == Some(MATERIALS_SLOT);
        let page = if materials { self.elements } else { self.page };
        if tree.hovered()? != page {
            return None;
        }
        let point = tree.pointer()?;
        let at = tree.abs_rect(page)?;
        let local = [point[0] - at.x, point[1] - at.y];
        let (slot, rect) = if materials {
            tree.control_mut::<ElementPage>(page)?.element_cell(local)?
        } else {
            let frame = tree.control_mut::<BagFrame>(page)?;
            let slot = frame.item_at(local)?;
            (slot, frame.rect(slot))
        };
        Some((slot, rect.translate([at.x, at.y])))
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Five panes, nine locked, material storage last with the hammer, never
    /// faded.
    #[test]
    fn material_storage_is_the_last_tab() {
        let t = tabs(&[7, 8, 9, 10, 11], true, false);
        assert_eq!(t.len(), MAX_PANES + 1);
        let last = t.last().copied();
        assert_eq!(last.map(|s| s.kind), Some(TabKind::Materials));
        assert_eq!(
            last.map(|s| (s.icon, s.faded)),
            Some((MATERIALS_ICON, false))
        );
        let fifth = t.get(5).copied();
        assert_eq!(
            fifth.map(|s| (s.kind, s.icon, s.faded)),
            Some((TabKind::Locked, 9, true))
        );
    }

    /// With the anniversary flag: the last unlocked pane draws the gift and the
    /// items past it one cell back.
    #[test]
    fn the_anniversary_pane_is_the_last_unlocked() {
        let t = tabs(&[7, 8, 9, 10, 11, 12], true, true);
        let icons: Vec<u32> = t.iter().map(|s| s.icon).collect();
        assert_eq!(
            icons,
            [
                0,
                1,
                2,
                3,
                8,
                ANNIVERSARY_ICON,
                9,
                10,
                11,
                4,
                5,
                6,
                7,
                12,
                MATERIALS_ICON
            ]
        );
        assert!(t.get(6).is_some_and(|s| s.faded));
        assert!(t.get(5).is_some_and(|s| !s.faded));
    }

    /// Without the flag the fourteenth pane draws the gift.
    #[test]
    fn without_the_flag_the_table_is_read_straight() {
        assert_eq!(tab_icon(13, 5, false), ANNIVERSARY_ICON);
        assert_eq!(tab_icon(MATERIALS_TAB, 5, false), MATERIALS_ICON);
        assert_eq!(tab_icon(4, 5, false), 8);
    }

    /// The page control is the widest page plus the page item's border (227),
    /// so the 15 tabs lay out 5 per row in 3 rows.
    #[test]
    fn fifteen_tabs_make_three_rows_of_five() {
        assert_eq!(control_width(), 227.0);
        let (rects, top) = tab_rects(MAX_PANES + 1, control_width());
        let rows: Vec<Unit> = rects.iter().map(|r| r.y).collect();
        assert_eq!(rows.get(4), Some(&0.0));
        assert_eq!(rows.get(5), Some(&page::HEIGHT));
        assert_eq!(rows.get(14), Some(&(2.0 * page::HEIGHT)));
        assert_eq!(rects.get(4).map(|r| r.x + r.w), Some(223.0));
        assert_eq!(top, 3.0 * page::HEIGHT + page::BELOW);
    }

    /// Deposit All Materials is enabled while a material is carried, and its
    /// press is the host's order. Catches a button left disabled or its notify
    /// passed on.
    #[test]
    fn deposit_all_materials_follows_the_carried_materials() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let mut view = StorageView::default();
        let mut w = StorageWindow::open(&mut t, &view);
        assert!(!t.is_enabled(w.materials_button));
        view.can_deposit_materials = true;
        w.update(&mut t, &view);
        assert!(t.is_enabled(w.materials_button));
        let pressed = Notify::Activated(w.materials_button);
        assert_eq!(w.notify(&mut t, pressed), StorageNotify::DepositMaterials);
    }

    /// The tabs paint under the page panel, the active one over it; picking
    /// another tab swaps them. Fails when `set_active` skips `set_layer`.
    #[test]
    fn the_active_tab_paints_over_the_panel() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let view = StorageView {
            panes: vec![(7, BagView::default()), (8, BagView::default())],
            ..StorageView::default()
        };
        let mut w = StorageWindow::open(&mut t, &view);
        let window = w.window;
        let order = |t: &Tree, id| t.children(window).iter().position(|&c| c == id);
        let item = order(&t, w.item).expect("the panel");
        let tab = |w: &StorageWindow, i: usize| w.tabs[i].0;
        assert!(order(&t, tab(&w, 0)).expect("tab") > item, "active");
        for i in 1..w.tabs.len() {
            assert!(order(&t, tab(&w, i)).expect("tab") < item, "tab {i}");
        }
        let second = tab(&w, 1);
        assert_eq!(
            w.notify(&mut t, Notify::Activated(second)),
            StorageNotify::Consumed
        );
        let item = order(&t, w.item).expect("the panel");
        assert!(order(&t, second).expect("tab") > item);
        assert!(order(&t, tab(&w, 0)).expect("tab") < item);
    }

    /// The mobile page's list names the panes that open and no locked one, and
    /// shows a pane opened without it. **Fails if** the list stays on its row.
    #[test]
    fn the_mobile_list_names_the_open_panes() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let view = StorageView {
            panes: vec![(7, BagView::default()), (8, BagView::default())],
            materials: Some(BagView::default()),
            anniversary: true,
            ..StorageView::default()
        };
        let root = t.root();
        let place = Rect::new(0.0, 0.0, 220.0, 320.0);
        let mut w = StorageWindow::open_in(&mut t, root, place, &view, false);
        let names: Vec<u32> = w.open_tabs().map(|(_, s)| tab_name(*s)).collect();
        assert_eq!(names, [0xba90, 0x1_87b7, 0x4803]);
        assert!(w.tabs.iter().all(|&(id, _)| !t.visible(id)));
        w.open_pane(&mut t, MATERIALS_SLOT);
        let list = w.mobile.as_ref().and_then(|m| m.list).expect("the list");
        let list = t.control_mut::<DropList>(list).expect("the list");
        assert_eq!(list.selected(), 2);
    }

    /// The buttons: at least 120 wide, the label's width plus the border
    /// past that, the native height.
    #[test]
    fn buttons_grow_with_their_labels() {
        assert_eq!(button_size([50.0, 12.0]), [BUTTON_MIN_W, 32.0]);
        assert_eq!(button_size([130.0, 12.0]), [150.0, 32.0]);
    }
}
