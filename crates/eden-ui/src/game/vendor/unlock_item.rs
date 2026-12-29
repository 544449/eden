//! The Priest of Balthazar's item unlock page (service 15), a page of the
//! unlock window behind its "Unlock Item" tab. The rules are
//! `eden_client::vendor::unlock_item`'s.
//!
//! - [`UnlockItemFrames::open`]: Buy `0x430`, the detail, the bordered list, the balance and
//!   the cost (hidden), the help `0x431`, the item-type buttons.
//! - [`page_layout`]: the page's layout (below).
//! - [`ItemTypeButton`]: 24 cells of 32 × 32 in 256 × 128, at the type's cell `\| pushed`; the
//!   check and the mouse focus (`Mod2x`) over it.
//! - a group: a header over its rows.
//! - a row / the detail: the tag (`0x434`) shows and the form is
//!   `[VnUnlockItem-Item(-Unlocked)(-Detail)]` by cost 0 and row or detail; the name colour
//!   `0xfff0f0f0`.
//!
//! `page_layout`, top to bottom: the help, half a text line; the
//! balance (right), 4; the twelve type buttons left to right
//! (4 apart), their height and 4; Exit then Buy from the bottom right,
//! their height; the cost, 5; the account summary
//! (not built); the detail (at the bottom), 8; the list in the
//! rest.
//!
//! Eden's divergences: the detail drops when the list would be under
//! [`LIST_MIN`] tall (assumed); the type buttons draw no tip; the rows keep
//! arrival order (the client's group sort is not known); the account summary
//! is not built.

use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::unlock_item::{TYPE_BUTTONS, text, type_cell};

use super::super::measure::{Measure, label_size};
use super::super::skills_window::parts::{BOX_BORDER, BorderBox, GroupHeader, ImageList, header_h};
use super::super::skin;
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::ButtonState;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameView, Notify, Rect, Resources, Tree, Unit,
};
use super::unlock_skill::{BUTTON_W, CostView};
use super::{
    DetailIcon, GOLD_LABEL, ITEM_SELECTION, PROFESSION_CHECKED, ROW_H, RowFrame, add, button, label,
};

/// The type buttons' sheet.
const TYPE_IMAGES: ImageList = ImageList {
    file: 152_635,
    cell: [32, 32],
    sheet: [256, 128],
};
/// The mouse-focus overlay: [`Blend::Mod2x`].
const TYPE_HOVER: u32 = 152_636;
/// A type button's side (the sheet's cell).
pub const TYPE_BUTTON: Unit = 32.0;
/// The gap under the balance and between type buttons.
const GAP: Unit = 4.0;
/// The gap over the cost.
const COST_GAP: Unit = 5.0;
/// The gap over the detail.
const DETAIL_GAP: Unit = 8.0;
/// `[VnUnlockItem-Item-Detail]`'s `DefSize` height.
pub const DETAIL_H: Unit = 125.0;
/// The least list height the detail leaves (assumed).
pub const LIST_MIN: Unit = 60.0;
/// The name's colour.
const NAME_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// `[VnUnlockItem-Item-Unlocked]` (`DefSize 250,28`): `TxtName 28,14`, `TxtTag
/// 145,14,105,0` right-locked, so the tag keeps the row's right 105.
const ROW_NAME_X: Unit = 28.0;
const TAG_W: Unit = 105.0;
/// … and the name stops 3 short of the tag (`28 + 114 = 142`).
const TAG_GAP: Unit = 3.0;
/// `[VnUnlockItem-Item-Unlocked-Detail]`: `ImgItem 0,0,39,48`, `TxtName
/// 50,25`, `TxtTag 145,25`, `TxtDesc 0,56,250,69`.
const DETAIL_ICON: [Unit; 2] = [39.0, 48.0];
const DETAIL_NAME_X: Unit = 50.0;
const DETAIL_DESC_Y: Unit = 56.0;

/// One row as the list shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemRowView {
    /// The item.
    pub item: u32,
    /// Its name.
    pub name: StringKey,
    /// Its icon: the model file and the composite's dye.
    pub icon: Option<(u32, ItemDye)>,
    /// Cost 0: the "(Unlocked)" tag.
    pub unlocked: bool,
    /// The row is selected.
    pub selected: bool,
}

/// One profession group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemGroupView {
    /// The group (profession id, 0 common).
    pub key: u8,
    /// The header's text.
    pub heading: StringKey,
    /// Open: its rows are listed.
    pub open: bool,
    /// The rows.
    pub rows: Vec<ItemRowView>,
}

/// The detail for the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemDetailView {
    /// The name.
    pub name: StringKey,
    /// The icon.
    pub icon: Option<(u32, ItemDye)>,
    /// Cost 0: the tag.
    pub unlocked: bool,
    /// The description; `None`: empty.
    pub desc: Option<StringKey>,
}

/// What the item page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnlockItemView {
    /// String `0x42e` with the balance.
    pub balance: StringKey,
    /// The checked type button's item type.
    pub item_type: u8,
    /// The groups, in order.
    pub groups: Vec<ItemGroupView>,
    /// The detail; `None` hides it.
    pub detail: Option<ItemDetailView>,
    /// The cost; `None` hides it.
    pub cost: Option<CostView>,
    /// Buy is enabled.
    pub buy_enabled: bool,
}

/// A notify the page took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockItemNotify {
    /// A type button checked: its item type.
    Type(u8),
    /// A row picked: its item.
    Row(u32),
    /// A group's header pressed.
    ToggleGroup(u8),
    /// Buy clicked while enabled.
    Buy,
    /// Taken, nothing to do.
    Consumed,
}

/// The page's rects in its body.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemPageRects {
    /// The help.
    pub help: Rect,
    /// The balance.
    pub balance: Rect,
    /// The type buttons, left to right.
    pub types: Vec<Rect>,
    /// The list's bordered box.
    pub list: Rect,
    /// The detail; `None` when it does not fit.
    pub detail: Option<Rect>,
    /// The cost.
    pub cost: Rect,
    /// Buy.
    pub buy: Rect,
}

/// The page's layout in `body`: the help `help_h` tall, the
/// default text `line`, the push buttons `button_h` tall.
#[must_use]
pub fn page_layout(body: Rect, help_h: Unit, line: Unit, button_h: Unit) -> ItemPageRects {
    let mut top = body.y;
    let help = Rect::new(body.x, top, body.w, help_h);
    top += help_h + line * 0.5;
    let balance = Rect::new(body.x, top, body.w, line);
    top += line + GAP;
    let mut x = body.x;
    let types = TYPE_BUTTONS
        .iter()
        .map(|_| {
            let r = Rect::new(x, top, TYPE_BUTTON, TYPE_BUTTON);
            x += TYPE_BUTTON + GAP;
            r
        })
        .collect();
    top += TYPE_BUTTON + GAP;
    let mut bottom = body.y + body.h - button_h;
    let buy = Rect::new(body.x + body.w - BUTTON_W * 2.0, bottom, BUTTON_W, button_h);
    bottom -= line;
    let cost = Rect::new(body.x, bottom, body.w, line);
    bottom -= COST_GAP;
    let with_detail = bottom - DETAIL_H - DETAIL_GAP;
    let detail = (with_detail - top >= LIST_MIN).then(|| {
        let r = Rect::new(body.x, bottom - DETAIL_H, body.w, DETAIL_H);
        bottom = with_detail;
        r
    });
    let list = Rect::new(body.x, top, body.w, (bottom - top).max(0.0));
    ItemPageRects {
        help,
        balance,
        types,
        list,
        detail,
        cost,
        buy,
    }
}

/// One item type button (a radio button): `TYPE_IMAGES` at [`type_cell`] `|
/// pushed`, the check and the mouse focus over it.
#[derive(Debug)]
pub struct ItemTypeButton {
    item_type: u8,
    checked: bool,
    state: ButtonState,
}

impl ItemTypeButton {
    /// Whether it is checked.
    #[must_use]
    pub const fn checked(&self) -> bool {
        self.checked
    }
}

impl Control for ItemTypeButton {
    fn kind(&self) -> &'static str {
        "vendor_item_type"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let index = type_cell(self.item_type) | u32::from(view.pressed);
        TYPE_IMAGES.draw(index, view.rect, view, out, res);
        let layers = [
            (self.checked, PROFESSION_CHECKED, Blend::Alpha),
            (view.hovered, TYPE_HOVER, Blend::Mod2x),
        ];
        for (file, blend) in layers
            .into_iter()
            .filter_map(|(on, file, blend)| on.then_some((file, blend)))
        {
            skin::image(
                out, res, file, None, view.rect, view.scale, [0xff; 4], blend,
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

/// The page's root: draws nothing, passes the mouse to its children.
#[derive(Debug)]
struct Pane;

impl Control for Pane {
    fn kind(&self) -> &'static str {
        "vendor_unlock_item"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// One frame of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListItem {
    Group(u8),
    Row(u32),
}

/// One row's frames.
#[derive(Debug)]
struct RowFrames {
    frame: FrameId,
    item: ListItem,
    /// The name and the tag (rows only).
    texts: Option<(FrameId, FrameId)>,
}

/// The detail's frames.
#[derive(Debug)]
struct DetailFrames {
    frame: FrameId,
    icon: FrameId,
    name: FrameId,
    tag: FrameId,
    desc: FrameId,
}

/// The item page's frames, under the unlock window.
#[derive(Debug)]
pub struct UnlockItemFrames {
    pane: FrameId,
    help: FrameId,
    balance: FrameId,
    types: Vec<(u8, FrameId)>,
    list_box: FrameId,
    list: FrameId,
    rows: Vec<RowFrames>,
    detail: DetailFrames,
    detail_shown: bool,
    cost: FrameId,
    buy: FrameId,
    help_h: Option<Unit>,
}

/// A label in the default style with `colour`.
fn coloured(tree: &mut Tree, parent: FrameId, flags: u32, colour: Option<[u8; 4]>) -> FrameId {
    let id = label(tree, parent, StringKey::Id(0), flags);
    if let Some(l) = tree.control_mut::<Label>(id) {
        l.set_colour(colour);
    }
    id
}

impl UnlockItemFrames {
    /// The page's frames under `window`, hidden.
    #[must_use]
    pub fn open(tree: &mut Tree, window: FrameId) -> Self {
        let pane = add(tree, window, Box::new(Pane));
        tree.set_mouse_enabled(pane, false);
        let help = label(tree, pane, StringKey::Id(text::HELP), 0);
        let balance = coloured(
            tree,
            pane,
            LayoutFlags::RIGHT | LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE,
            Some(GOLD_LABEL),
        );
        let types = TYPE_BUTTONS
            .iter()
            .map(|&item_type| {
                let id = add(
                    tree,
                    pane,
                    Box::new(ItemTypeButton {
                        item_type,
                        checked: false,
                        state: ButtonState::default(),
                    }),
                );
                (item_type, id)
            })
            .collect();
        let list_box = add(tree, pane, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let list = add(tree, pane, Box::new(ScrollView::new(0.0)));
        let frame = add(tree, pane, Box::new(RowFrame::plain([0.0; 4])));
        tree.set_mouse_enabled(frame, false);
        let icon = add(tree, frame, Box::new(DetailIcon::default()));
        let name = coloured(
            tree,
            frame,
            LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
            Some(NAME_COLOUR),
        );
        let tag = label(
            tree,
            frame,
            StringKey::Id(text::UNLOCKED),
            LayoutFlags::RIGHT | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
        );
        let desc = label(tree, frame, StringKey::Id(0), 0);
        let cost = label(
            tree,
            pane,
            StringKey::Id(0),
            LayoutFlags::RIGHT | LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE,
        );
        let buy = button(tree, pane, text::BUY);
        tree.set_visible(pane, false);
        Self {
            pane,
            help,
            balance,
            types,
            list_box,
            list,
            rows: Vec::new(),
            detail: DetailFrames {
                frame,
                icon,
                name,
                tag,
                desc,
            },
            detail_shown: false,
            cost,
            buy,
            help_h: None,
        }
    }

    /// Whether the page shows.
    #[must_use]
    pub fn shown(&self, tree: &Tree) -> bool {
        tree.visible(self.pane)
    }

    /// Buy.
    #[must_use]
    pub const fn buy_button(&self) -> FrameId {
        self.buy
    }

    /// The type buttons' frames, left to right (tests, shots).
    #[must_use]
    pub fn type_buttons(&self) -> Vec<FrameId> {
        self.types.iter().map(|&(_, id)| id).collect()
    }

    /// The list's frames: each group's header, then its rows (tests).
    #[must_use]
    pub fn list_frames(&self) -> Vec<FrameId> {
        self.rows.iter().map(|r| r.frame).collect()
    }

    /// Shows `view` (or hides the page for `None`).
    #[allow(clippy::too_many_lines, reason = "one window's parts, in order")]
    pub fn update(&mut self, tree: &mut Tree, view: Option<&UnlockItemView>) {
        tree.set_visible(self.pane, view.is_some());
        let Some(view) = view else {
            return;
        };
        if let Some(l) = tree.control_mut::<Label>(self.balance) {
            l.set_key(view.balance);
        }
        for &(item_type, id) in &self.types {
            if let Some(b) = tree.control_mut::<ItemTypeButton>(id) {
                b.checked = view.item_type == item_type;
            }
        }
        let shape: Vec<ListItem> = view
            .groups
            .iter()
            .flat_map(|g| {
                std::iter::once(ListItem::Group(g.key)).chain(
                    g.rows
                        .iter()
                        .filter(|_| g.open)
                        .map(|r| ListItem::Row(r.item)),
                )
            })
            .collect();
        if self.rows.iter().map(|r| r.item).ne(shape.iter().copied()) {
            for r in self.rows.drain(..) {
                tree.remove(r.frame);
            }
            for g in &view.groups {
                let header = add(
                    tree,
                    self.list,
                    Box::new(GroupHeader {
                        name: LabelText::Client(TextSlot::new(g.heading)),
                        open: g.open,
                        fixed: false,
                    }),
                );
                self.rows.push(RowFrames {
                    frame: header,
                    item: ListItem::Group(g.key),
                    texts: None,
                });
                if !g.open {
                    continue;
                }
                for r in &g.rows {
                    let frame = add(tree, self.list, Box::new(RowFrame::item(ITEM_SELECTION)));
                    let name = coloured(
                        tree,
                        frame,
                        LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
                        Some(NAME_COLOUR),
                    );
                    let tag = label(
                        tree,
                        frame,
                        StringKey::Id(text::UNLOCKED),
                        LayoutFlags::RIGHT | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
                    );
                    self.rows.push(RowFrames {
                        frame,
                        item: ListItem::Row(r.item),
                        texts: Some((name, tag)),
                    });
                }
            }
        }
        // A header keeps its frame while the list's shape holds: its heading
        // and expander follow the view (an empty group toggled, a new count).
        let headers = self
            .rows
            .iter()
            .filter(|r| matches!(r.item, ListItem::Group(_)));
        for (r, g) in headers.zip(&view.groups) {
            if let Some(h) = tree.control_mut::<GroupHeader>(r.frame) {
                h.open = g.open;
                h.name.set_client(g.heading);
            }
        }
        let rows = view.groups.iter().filter(|g| g.open).flat_map(|g| &g.rows);
        let frames = self
            .rows
            .iter()
            .filter_map(|r| r.texts.map(|t| (r.frame, t)));
        for ((frame, (name, tag)), v) in frames.zip(rows) {
            if let Some(f) = tree.control_mut::<RowFrame>(frame) {
                f.icon = v.icon;
                f.selected = v.selected;
            }
            if let Some(l) = tree.control_mut::<Label>(name) {
                l.set_key(v.name);
            }
            tree.set_visible(tag, v.unlocked);
        }
        self.detail_shown = view.detail.is_some();
        if let Some(d) = view.detail {
            if let Some(i) = tree.control_mut::<DetailIcon>(self.detail.icon) {
                i.icon = d.icon;
            }
            if let Some(l) = tree.control_mut::<Label>(self.detail.name) {
                l.set_key(d.name);
            }
            tree.set_visible(self.detail.tag, d.unlocked);
            if let Some(l) = tree.control_mut::<Label>(self.detail.desc) {
                l.set_key(d.desc.unwrap_or(StringKey::Id(0)));
            }
        }
        tree.set_visible(self.cost, view.cost.is_some());
        if let (Some(c), Some(l)) = (view.cost, tree.control_mut::<Label>(self.cost)) {
            l.set_key(c.text);
            l.set_colour(Some(if c.affordable {
                eden_client::vendor::unlock_skill::COLOUR_AFFORDABLE
            } else {
                eden_client::vendor::unlock_skill::COLOUR_SHORT
            }));
        }
        tree.set_enabled(self.buy, view.buy_enabled);
    }

    /// The help's wrapped height at `width`; `true` when it changed.
    pub fn measure(&mut self, tree: &Tree, res: &mut Resources, width: Unit) -> bool {
        let scale = *tree.scale();
        let help = LabelText::client(text::HELP);
        let h = label_size(res, &scale, &help, &[], Measure::wrapped(u32::MAX, width))
            .map(|s| s[1])
            .filter(|&h| h > 0.0);
        let changed = h.is_some() && h != self.help_h;
        if changed {
            self.help_h = h;
        }
        changed
    }

    /// Lays the page out in `body` (the window's client space).
    pub fn layout(&self, tree: &mut Tree, body: Rect) {
        tree.set_rect(self.pane, body);
        let scale = *tree.scale();
        let line = super::super::screens::char_select::text_height(u32::MAX, &scale);
        let button_h = super::super::widgets::button::native_height(&scale);
        let local = Rect::new(0.0, 0.0, body.w, body.h);
        let r = page_layout(local, self.help_h.unwrap_or(line), line, button_h);
        tree.set_rect(self.help, r.help);
        tree.set_rect(self.balance, r.balance);
        for (&(_, id), rect) in self.types.iter().zip(&r.types) {
            tree.set_rect(id, *rect);
        }
        tree.set_rect(self.cost, r.cost);
        tree.set_rect(self.buy, r.buy);
        tree.set_rect(self.list_box, r.list);
        let [bl, bt, br, bb] = BOX_BORDER;
        let list = Rect::new(
            r.list.x + bl,
            r.list.y + bt,
            (r.list.w - bl - br).max(0.0),
            (r.list.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, list);
        let row_w = (list.w - BAR_WIDTH - CONTENT_GAP).max(0.0);
        let mut y: Unit = 0.0;
        for row in &self.rows {
            let h = match row.item {
                ListItem::Group(_) => header_h(tree),
                ListItem::Row(_) => ROW_H,
            };
            tree.set_rect(row.frame, Rect::new(0.0, y, row_w, h));
            y += h;
            if let Some((name, tag)) = row.texts {
                let tag_x = (row_w - TAG_W).max(0.0);
                tree.set_rect(
                    name,
                    Rect::new(
                        ROW_NAME_X,
                        0.0,
                        (tag_x - TAG_GAP - ROW_NAME_X).max(0.0),
                        ROW_H,
                    ),
                );
                tree.set_rect(tag, Rect::new(tag_x, 0.0, row_w - tag_x, ROW_H));
            }
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
        let d = &self.detail;
        tree.set_visible(d.frame, self.detail_shown && r.detail.is_some());
        if let Some(rect) = r.detail {
            tree.set_rect(d.frame, rect);
            let [iw, ih] = DETAIL_ICON;
            tree.set_rect(d.icon, Rect::new(0.0, 0.0, iw, ih));
            let tag_x = (rect.w - TAG_W).max(0.0);
            tree.set_rect(
                d.name,
                Rect::new(
                    DETAIL_NAME_X,
                    0.0,
                    (tag_x - TAG_GAP - DETAIL_NAME_X).max(0.0),
                    ih,
                ),
            );
            tree.set_rect(d.tag, Rect::new(tag_x, 0.0, rect.w - tag_x, ih));
            tree.set_rect(
                d.desc,
                Rect::new(
                    0.0,
                    DETAIL_DESC_Y,
                    rect.w,
                    (rect.h - DETAIL_DESC_Y).max(0.0),
                ),
            );
        }
    }

    /// Scrolls the list to `item`'s row.
    pub fn reveal(&self, tree: &mut Tree, item: u32) {
        if let Some(r) = self.rows.iter().find(|r| r.item == ListItem::Row(item)) {
            super::reveal_row(tree, self.list, r.frame);
        }
    }

    /// A notify for the page while it shows.
    pub fn notify(&self, tree: &Tree, n: Notify) -> Option<UnlockItemNotify> {
        if !self.shown(tree) {
            return None;
        }
        let Notify::Activated(id) = n else {
            return None;
        };
        if id == self.buy {
            return Some(if tree.is_enabled(id) {
                UnlockItemNotify::Buy
            } else {
                UnlockItemNotify::Consumed
            });
        }
        if let Some(&(t, _)) = self.types.iter().find(|&&(_, b)| b == id) {
            return Some(UnlockItemNotify::Type(t));
        }
        self.rows
            .iter()
            .find(|r| r.frame == id)
            .map(|r| match r.item {
                ListItem::Group(g) => UnlockItemNotify::ToggleGroup(g),
                ListItem::Row(item) => UnlockItemNotify::Row(item),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page: help, half a line, the balance, 4, twelve buttons
    /// 4 apart, 4; Buy left of Exit at the bottom, the cost over them and 5;
    /// the detail 125 at the bottom and 8; the list between. A short body
    /// drops the detail.
    #[test]
    fn the_item_page_stacks_both_ways() {
        let r = page_layout(Rect::new(0.0, 0.0, 600.0, 500.0), 30.0, 14.0, 24.0);
        assert_eq!(r.balance, Rect::new(0.0, 37.0, 600.0, 14.0));
        assert_eq!(r.types.len(), 12);
        assert_eq!(r.types[0], Rect::new(0.0, 55.0, 32.0, 32.0));
        assert_eq!(r.types[11].x, 11.0 * 36.0);
        assert_eq!(r.buy, Rect::new(400.0, 476.0, BUTTON_W, 24.0));
        assert_eq!(r.cost, Rect::new(0.0, 462.0, 600.0, 14.0));
        assert_eq!(r.detail, Some(Rect::new(0.0, 332.0, 600.0, DETAIL_H)));
        assert_eq!(r.list, Rect::new(0.0, 91.0, 600.0, 324.0 - 91.0));
        let short = page_layout(Rect::new(0.0, 0.0, 600.0, 300.0), 30.0, 14.0, 24.0);
        assert_eq!(short.detail, None);
        assert_eq!(short.list.y + short.list.h, 257.0);
    }
}
