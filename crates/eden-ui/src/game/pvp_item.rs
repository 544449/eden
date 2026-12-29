//! The `PvP` equipment window (title [`text::TITLE`]), opened by the
//! Inventory's "`PvP` Equipment" button
//! (`super::inventory::equipment::pvp_button`).
//!
//! Every number below is the client's unless marked.
//!
//! | Here | Client |
//! |---|---|
//! | the portraits | as the Inventory's ([`posse`]); a press picks one |
//! | the tabs page | 8 item pages, captions [`text::TABS`]; the strip as every page ([`page`]) |
//! | Create | the text `(0xc549)`, disabled at first |
//! | the equip-now check | the text `(0xc548)`, checked, enabled for the controlled agent only |
//! | the note | the text `(0x11215)`, hidden at first; shown instead of the check |
//! | [`outer_parts`] | the portraits top-left at native size, `t/2`; the check bottom-left `t/2` in; Create bottom-right, width `max(native, 120)`; the page fills the rest |
//! | [`page_parts`] | the instruction (`0xc54a`) top-left, `t` off the top, then cells `W/2 − t/2` × `H/2 − t/2`: Items top-left, the first upgrade (5) top-right, the second (6) bottom-right, the inscriptions (3) bottom-left over the dye strip (`0.1` of a cell tall); fewer lists free their cells |
//! | a list | the header top-left, `t`, the scroll view filling the rest, over the art panel ([`art::pregame_panel`], margins [`art::PANEL_MARGINS`]) |
//! | the header | Items `0x18a`; an upgrade list the coded text `(0xd4e9, 10, encode(unlock_description(base type, mask)))`, hidden for the no-string id |
//! | a row | icon `52 × 64` in Items, `26 × 32` in an upgrade list, `t/2`, then the name and the description stacked; `t/4` above and below ([`row_height`]) |
//! | the row colours | name `0xffffeab8`, description `0xfff0f0f0`; a row not selectable `0xffb4b4b4` / `0xffa0a0a0` |
//! | the dye strip | [`DYES`] in one row, the first checked; square cells `min(w / 8, h)` |
//! | the dye sent | `DYES[pick]` while the strip shows, else 0; a pick goes to its page and every later page |
//!
//! On the mobile interface the portraits are a column down the left (then `t/2`
//! trimmed from the left) and the dye strip is [`STRIP_SHARE_MOBILE`] of a
//! cell. The window keeps its default rect.
//!
//! A row is selected by a press (sound [`SOUND_ROW_PRESS`]); a locked unlock
//! draws grey and is not selectable.
//!
//!
//! Assumed: a row does not light up under the mouse; the check's native width is half the
//! client; Create's native width is below 120; the dye strip is always shown.
//! [`PvpItemWindow::set_hotkey`] takes the title's hotkey. The client's sort order is not
//! modelled: rows are in catalogue order.

use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::StringKey;

use super::armory;
use super::inventory::posse::{self, PosseRoster, PosseView};
use super::inventory::storage::page;
use super::measure::{self, Measure};
use super::screens::char_create::art;
use super::screens::char_create::body as swatch;
use super::screens::char_select::text_height;
use super::skin;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::{CHECK_SIZE, CheckBox};
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::Tab;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, UiSound, Unit, ViewportId,
};

/// The window's style.
pub const WINDOW_STYLE: u32 = 0x159;
/// `[GmView-Dialog]` `PvpItemCreate = 250,60,740,600,lt,600,500`: the
/// default rect at 1024 × 768, locked `lt`.
pub const DEFAULT_RECT: Rect = Rect::new(250.0, 60.0, 740.0, 600.0);
/// The same row's `SizeMin`.
pub const MIN_SIZE: [Unit; 2] = [600.0, 500.0];
/// Lock `lt` as frame anchors.
const ANCHOR: u32 = super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP;
/// A left press on a row plays this, locked row or not.
pub const SOUND_ROW_PRESS: UiSound = UiSound { file_id: 175_330 };
/// The row icon's `{w, h}` in the Items list and in an upgrade list.
pub const ICON_SIZE: [[Unit; 2]; 2] = [[52.0, 64.0], [26.0, 32.0]];
/// The list header's text style.
pub const HEADER_STYLE: u32 = 8;
/// Create's least width.
pub const CREATE_MIN_W: Unit = 120.0;
/// The dye strip's height over a cell's.
pub const STRIP_SHARE: Unit = 0.1;
/// The same on the mobile interface.
pub const STRIP_SHARE_MOBILE: Unit = 0.2;
/// The strip's colours (dye colour index): silver, blue, green,
/// purple, red, yellow, brown, orange.
pub const DYES: [u8; 8] = [9, 2, 3, 4, 5, 6, 7, 8];
/// The portraits' scenes (`posse::doll_viewport`; Eden's).
pub const PVP_DOLLS: ViewportId = ViewportId(0x2300);
/// A selectable row's name and description colours.
pub const NAME_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// …and the description's.
pub const DESC_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// A row not selectable: its name…
pub const NAME_DISABLED: [u8; 4] = [0xb4, 0xb4, 0xb4, 0xff];
/// …and its description.
pub const DESC_DISABLED: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// A locked row's icon tint (assumed a grey).
const LOCKED_TINT: [u8; 4] = [0x80, 0x80, 0x80, 0xff];
/// The item icon's width over its height (0.8125 × 1).
const ICON_ASPECT: Unit = 0.8125;
/// A tab's width before its label is measured.
const TAB_FALLBACK_W: Unit = 90.0;

/// The client strings.
pub mod text {
    /// The window's title, "`PvP` Equipment".
    pub const TITLE: u32 = 0xc553;
    /// The eight tab captions (tab 2's is not in the `0xd35x` run).
    pub const TABS: [u32; 8] = [
        0xd35b, 0xd35c, 0xc54d, 0xd35d, 0xd35e, 0xd35f, 0xd360, 0xd361,
    ];
    /// "Create".
    pub const CREATE: u32 = 0xc549;
    /// The equip-now check.
    pub const EQUIP: u32 = 0xc548;
    /// The note shown instead of the check.
    pub const NOTE: u32 = 0x11215;
    /// The base list's header.
    pub const BASE_HEADER: u32 = 0x18a;
    /// An upgrade list's header around the unlock description's string.
    pub const UNLOCK_HEADER: u32 = 0xd4e9;
    /// The instruction, "Set all the characteristics of the item, then
    /// press "Create"".
    pub const INSTRUCTION: u32 = 0xc54a;
    /// The "(none)" row.
    pub const NONE_ROW: u32 = 0x19a;
    /// The modal for an equipped item that is not a `PvP` one.
    pub const NOT_PVP: u32 = 0xd8ec;
    /// The overwrite confirmation.
    pub const OVERWRITE: u32 = 0x1_1214;
}

/// One row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PvpRowView {
    /// The catalogue index (0: the "(none)" row).
    pub index: u32,
    /// Its name.
    pub name: StringKey,
    /// Its description (the stat lines); `None` for "(none)".
    pub desc: Option<StringKey>,
    /// Its icon: the model file and the composite's dye.
    pub icon: Option<(u32, ItemDye)>,
    /// Locked: grey, not selectable.
    pub locked: bool,
}

/// One list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PvpListView {
    /// The rows, in order.
    pub rows: Vec<PvpRowView>,
    /// The selected row.
    pub selected: Option<usize>,
    /// The header; `None` hides it.
    pub header: Option<StringKey>,
    /// Shown: an upgrade list with no entries is hidden.
    pub shown: bool,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PvpItemView {
    /// The portraits: the player and the heroes, and whose equipment is
    /// made.
    pub posse: PosseView,
    /// The active tab.
    pub tab: usize,
    /// The base list.
    pub base: PvpListView,
    /// The upgrade lists: the masks `0x10000`, `0x100000` (6), `0x4000000` (3,
    /// the inscriptions).
    pub unlocks: [PvpListView; 3],
    /// The dye strip's pick (an index into [`DYES`]).
    pub dye: usize,
    /// Create takes clicks.
    pub create_enabled: bool,
    /// The equip-now check.
    pub equip_checked: bool,
    /// The check shows (else the note).
    pub equip_shown: bool,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PvpNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// A portrait picked.
    Agent(u32),
    /// A tab picked.
    Tab(usize),
    /// A base row picked.
    Base(usize),
    /// An upgrade list's row picked.
    Unlock {
        /// The list (0–2).
        list: usize,
        /// The row.
        row: usize,
    },
    /// A dye swatch picked (an index into [`DYES`]).
    Dye(usize),
    /// The equip-now check changed.
    Equip(bool),
    /// Create clicked.
    Create,
    /// The close box.
    Close,
}

/// The window's outer rects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OuterParts {
    /// The portraits.
    pub posse: Rect,
    /// The equip-now check or the note.
    pub check: Rect,
    /// Create.
    pub create: Rect,
    /// The tabs page.
    pub page: Rect,
}

/// The window's outer rects in `client`, `t` the
/// default text height: the portraits (`posse`, native) top-left, consumed,
/// then `t/2`; the check (`check`, native) bottom-left `t/2` in from the
/// left and the bottom; Create bottom-right at `max(create, 120)` wide,
/// consumed from the bottom; the page the rest.
///
/// On the mobile interface (`mobile`) the portraits are a column down the
/// left, `posse[0]` wide and the client's height, consumed, then `t/2`; the
/// check, Create and the page share what is right of it the same way.
#[must_use]
pub fn outer_parts(
    client: Rect,
    t: Unit,
    posse: [Unit; 2],
    check: [Unit; 2],
    create: [Unit; 2],
    mobile: bool,
) -> OuterParts {
    let half = t * 0.5;
    let (posse_r, area) = if mobile {
        let left = posse[0] + half;
        (
            Rect::new(client.x, client.y, posse[0], client.h),
            Rect::new(
                client.x + left,
                client.y,
                (client.w - left).max(0.0),
                client.h,
            ),
        )
    } else {
        let top = posse[1] + half;
        (
            Rect::new(client.x, client.y, posse[0], posse[1]),
            Rect::new(
                client.x,
                client.y + top,
                client.w,
                (client.h - top).max(0.0),
            ),
        )
    };
    let bottom = area.y + area.h;
    let check_r = Rect::new(area.x + half, bottom - half - check[1], check[0], check[1]);
    let cw = create[0].max(CREATE_MIN_W);
    let create_r = Rect::new(area.x + area.w - cw, bottom - create[1], cw, create[1]);
    let page_bottom = bottom - create[1];
    OuterParts {
        posse: posse_r,
        check: check_r,
        create: create_r,
        page: Rect::new(area.x, area.y, area.w, (page_bottom - area.y).max(0.0)),
    }
}

/// A page's rects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageParts {
    /// The instruction.
    pub instruction: Rect,
    /// Items.
    pub items: Rect,
    /// The upgrade lists in [`PvpItemView::unlocks`] order; `None` when hidden.
    pub lists: [Option<Rect>; 3],
    /// The dye strip.
    pub strip: Option<Rect>,
}

/// A page's rects in `frame`, `t` the
/// default text height, `shown` the upgrade lists ([`PvpItemView::unlocks`]
/// order), `strip` whether the dye strip shows, `mobile` the mobile interface
/// (the taller strip, [`STRIP_SHARE_MOBILE`]).
#[must_use]
pub fn page_parts(frame: Rect, t: Unit, shown: [bool; 3], strip: bool, mobile: bool) -> PageParts {
    let half = t * 0.5;
    // The instruction at its native size, then `t` is trimmed off the top.
    let instruction = Rect::new(frame.x, frame.y, frame.w, t);
    let r = Rect::new(frame.x, frame.y + t, frame.w, (frame.h - t).max(0.0));
    let cw = (r.w * 0.5 - half).max(0.0);
    let ch = (r.h * 0.5 - half).max(0.0);
    let n = shown.iter().filter(|&&s| s).count();
    let (bottom, right) = (r.y + r.h, r.x + r.w);
    let strip_r = strip.then(|| {
        let h = ch
            * if mobile {
                STRIP_SHARE_MOBILE
            } else {
                STRIP_SHARE
            };
        Rect::new(r.x, bottom - h, cw, h)
    });
    let sh = strip_r.map_or(0.0, |s| s.h);
    let items = if n > 2 {
        Rect::new(r.x, r.y, cw, ch)
    } else if strip {
        Rect::new(r.x, r.y, cw, (r.h - sh - half).max(0.0))
    } else {
        Rect::new(r.x, r.y, cw, r.h)
    };
    let top_right = Rect::new(right - cw, r.y, cw, ch);
    let bottom_right = Rect::new(right - cw, bottom - ch, cw, ch);
    let full_right = Rect::new(right - cw, r.y, cw, r.h);
    let [s5, s6, s3] = shown;
    let mut placed = 0_usize;
    let first = s5.then(|| {
        placed = placed.saturating_add(1);
        if n > 1 { top_right } else { full_right }
    });
    let second = s6.then(|| {
        let rect = if placed > 0 {
            bottom_right
        } else if n < 2 {
            full_right
        } else {
            top_right
        };
        placed = placed.saturating_add(1);
        rect
    });
    let third = s3.then(|| match placed {
        0 => full_right,
        1 => bottom_right,
        _ => {
            // Bottom-left, raised over the strip by `t/2` and its height.
            let lift = if strip { half + sh } else { 0.0 };
            let h = (ch - lift).max(0.0);
            Rect::new(r.x, bottom - lift - h, cw, h)
        }
    });
    PageParts {
        instruction,
        items,
        lists: [first, second, third],
        strip: strip_r,
    }
}

/// A row's height:
/// the taller of its icon and its name over its description, plus `t/4`
/// above and below.
#[must_use]
pub fn row_height(icon_h: Unit, name_h: Unit, desc_h: Unit, t: Unit) -> Unit {
    icon_h.max(name_h + desc_h) + t * 0.5
}

/// A list's parts in `rect`: the header (`th` tall)
/// inside the panel's margins, `t`, the view the rest. Returns `(header,
/// view)`.
#[must_use]
pub fn list_parts(rect: Rect, t: Unit, th: Unit) -> (Rect, Rect) {
    let c = art::panel_client(rect);
    let header = Rect::new(c.x, c.y, c.w, th);
    let top = th + t;
    (header, Rect::new(c.x, c.y + top, c.w, (c.h - top).max(0.0)))
}

/// One row: icon, selection, lock.
#[derive(Debug)]
struct RowFrame {
    row: PvpRowView,
    selected: bool,
    /// The icon's size ([`ICON_SIZE`]) and its inset from the top (`t/4`).
    icon: [Unit; 2],
    inset: Unit,
    sounds: Vec<UiSound>,
}

impl Control for RowFrame {
    fn kind(&self) -> &'static str {
        "pvp_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        super::widgets::drop_list::draw_selection(out, res, r, view.scale, self.selected, false);
        if let Some((tex, _)) = self
            .row
            .icon
            .and_then(|(model, dye)| res.item_icon(model, dye))
        {
            let icon = Rect::new(r.x, r.y + self.inset, self.icon[0], self.icon[1]);
            let tint = if self.row.locked {
                LOCKED_TINT
            } else {
                [0xff; 4]
            };
            out.push_quad(
                view.scale.to_device(icon),
                [0.0, 0.0, ICON_ASPECT, 1.0],
                tex,
                tint,
                Blend::Alpha,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        // The sound on every left press; a locked row is not selected.
        match ev {
            FrameEvent::Press(_) => {
                self.sounds.push(SOUND_ROW_PRESS);
                (!self.row.locked).then_some(Notify::Activated(view.id))
            }
            _ => None,
        }
    }

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// A list's panel: the pregame panel art over the list.
#[derive(Debug, Default)]
struct ListPanel;

impl Control for ListPanel {
    fn kind(&self) -> &'static str {
        "pvp_list"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        art::pregame_panel(out, res, view.rect, view.scale, 0xff);
    }
}

/// The panel under the shown tab's page.
#[derive(Debug, Default)]
struct PageItem;

impl Control for PageItem {
    fn kind(&self) -> &'static str {
        "pvp_page"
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

/// The swatches of [`DYES`], one row: square cells `min(w / 8,
/// h)` from the left, the
/// checked one lit; a press notifies its index.
#[derive(Debug, Default)]
struct DyeStrip {
    checked: usize,
}

impl DyeStrip {
    fn cell(r: Rect, i: usize) -> Rect {
        #[allow(clippy::cast_precision_loss, reason = "eight swatches")]
        let (n, i) = (DYES.len() as Unit, i as Unit);
        let side = (r.w / n).min(r.h).max(0.0);
        Rect::new(r.x + side * i, r.y, side, side)
    }
}

impl Control for DyeStrip {
    fn kind(&self) -> &'static str {
        "pvp_dyes"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let hovered = view
            .pointer
            .and_then(|p| (0..DYES.len()).find(|&i| swatch::inside(Self::cell(r, i), p)));
        for (i, &dye) in DYES.iter().enumerate() {
            let lit = self.checked == i || hovered == Some(i);
            swatch::draw_swatch(
                out,
                res,
                armory::SWATCH_IMAGE_BASE + u32::from(dye),
                Self::cell(r, i),
                lit,
                view,
                [0xff; 4],
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press(p) = ev else {
            return None;
        };
        let local = Rect::new(0.0, 0.0, view.rect.w, view.rect.h);
        let i = (0..DYES.len()).find(|&i| swatch::inside(Self::cell(local, i), p))?;
        self.checked = i;
        Some(Notify::Selected {
            id: view.id,
            index: u32::try_from(i).unwrap_or(0),
        })
    }
}

/// One row's frames and its measured text heights.
#[derive(Debug)]
struct Row {
    frame: FrameId,
    name: FrameId,
    desc: FrameId,
    /// `(name, description)` heights once measured, and the width the
    /// description was measured at.
    measured: Option<(Unit, Unit, Unit)>,
    /// The `(name, description)` texts' generations those heights were
    /// measured from: a label keeps its old text until a new key lands, so
    /// the text can change after a measure with the key unchanged.
    measured_from: (u32, u32),
    keys: (StringKey, Option<StringKey>),
}

/// One list: its panel, header, view and rows.
#[derive(Debug)]
struct List {
    panel: FrameId,
    header: FrameId,
    header_shown: bool,
    view: FrameId,
    /// 0 the Items list, 1 an upgrade list.
    kind: usize,
    rows: Vec<Row>,
    /// The `(tab, selected row)` last shown; a change scrolls the selection
    /// into view ([`Self::scroll`]).
    shown: Option<(usize, Option<usize>)>,
    /// The scroll to selection is owed until every row is measured (or the
    /// next pick): always after a tab change (the lists are shared by the
    /// tabs), else only when the selected row is out of view (a press picks
    /// a shown row).
    scroll: std::cell::Cell<Option<bool>>,
}

impl List {
    fn icon(&self) -> [Unit; 2] {
        ICON_SIZE.get(self.kind).copied().unwrap_or(ICON_SIZE[1])
    }
}

/// The open window.
#[derive(Debug)]
pub struct PvpItemWindow {
    /// The window.
    pub window: FrameId,
    posse: PosseRoster,
    tabs: Vec<FrameId>,
    /// The tabs' measured widths.
    tab_w: Vec<Option<Unit>>,
    page_item: FrameId,
    instruction: FrameId,
    /// Items, then the upgrade lists in [`PvpItemView::unlocks`] order.
    lists: Vec<List>,
    strip: FrameId,
    create: FrameId,
    equip: FrameId,
    note: FrameId,
}

impl PvpItemWindow {
    /// Opens the window at its form row ([`DEFAULT_RECT`], locked `lt`).
    #[allow(clippy::too_many_lines, reason = "one window's frames")]
    pub fn open(tree: &mut Tree, view: &PvpItemView) -> Self {
        let screen = tree.scale().screen;
        let size = [
            DEFAULT_RECT
                .w
                .min(screen[0])
                .max(MIN_SIZE[0].min(screen[0])),
            DEFAULT_RECT
                .h
                .min(screen[1])
                .max(MIN_SIZE[1].min(screen[1])),
        ];
        let rect = super::layout::dialog_default(
            DEFAULT_RECT,
            ANCHOR,
            super::layout::DIALOG_DESIGN,
            screen,
            size,
        );
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(text::TITLE),
                TextSource::Authored(text::TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        // The window resizes both ways, down to [`MIN_SIZE`].
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::window_styles::WindowKind::Dialog(0x3a),
            MIN_SIZE,
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("PvpItemCreate"));
        // Preference-window id `0x52`.
        tree.anchor_window(window, super::layout::WindowKey(0x52), ANCHOR);
        let add = |tree: &mut Tree, parent: FrameId, control: Box<dyn Control>| {
            tree.add(parent, FrameSpec::new(Rect::default(), control))
        };
        let posse = PosseRoster::open(tree, window);
        tree.set_layer(posse.frame, 1);
        posse.set_dolls(tree, Some(PVP_DOLLS));
        // The tabs at layer −1 under the page item, the active one at 1.
        let tabs: Vec<FrameId> = text::TABS
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                add(
                    tree,
                    window,
                    Box::new(Tab::new(
                        LabelText::client(id),
                        TextSource::Authored(id),
                        i == view.tab,
                    )),
                )
            })
            .collect();
        let page_item = add(tree, window, Box::new(PageItem));
        tree.set_mouse_enabled(page_item, false);
        let label = |tree: &mut Tree, parent: FrameId, key: StringKey, style: u32, flags: u32| {
            let id = add(
                tree,
                parent,
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(key)),
                    TextSource::Runtime,
                    style,
                    0,
                    LayoutFlags(flags),
                )),
            );
            tree.set_mouse_enabled(id, false);
            id
        };
        let instruction = label(
            tree,
            window,
            StringKey::Id(text::INSTRUCTION),
            u32::MAX,
            LayoutFlags::NO_WRAP,
        );
        let mut lists = Vec::new();
        for kind in [0, 1, 1, 1] {
            let panel = add(tree, window, Box::new(ListPanel));
            let header = label(
                tree,
                panel,
                StringKey::Id(text::BASE_HEADER),
                HEADER_STYLE,
                LayoutFlags::NO_WRAP,
            );
            let view = add(tree, panel, Box::new(ScrollView::new(0.0)));
            lists.push(List {
                panel,
                header,
                header_shown: true,
                view,
                kind,
                rows: Vec::new(),
                shown: None,
                scroll: std::cell::Cell::new(None),
            });
        }
        let strip = add(tree, window, Box::<DyeStrip>::default());
        let create = add(
            tree,
            window,
            Box::new(Button::new(
                LabelText::client(text::CREATE),
                TextSource::Authored(text::CREATE),
                ButtonSkin::Standard,
            )),
        );
        let equip = add(
            tree,
            window,
            Box::new(CheckBox::new(
                LabelText::client(text::EQUIP),
                TextSource::Authored(text::EQUIP),
                view.equip_checked,
            )),
        );
        let note = label(
            tree,
            window,
            StringKey::Id(text::NOTE),
            u32::MAX,
            LayoutFlags::V_CENTRE,
        );
        let mut out = Self {
            window,
            posse,
            tab_w: vec![None; tabs.len()],
            tabs,
            page_item,
            instruction,
            lists,
            strip,
            create,
            equip,
            note,
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// The title hotkey: the toggle's key name after the caption.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// Lays the window out at its current size: at every update, while a
    /// grip drag resizes it, and when a measured size changes
    /// ([`Self::measure`]).
    #[allow(clippy::too_many_lines, reason = "one window's layout")]
    #[allow(clippy::many_single_char_names, reason = "the client's rect terms")]
    pub fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let scale = *tree.scale();
        let t = text_height(u32::MAX, &scale);
        let th = text_height(HEADER_STYLE, &scale);
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let client = Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        );
        let button_h = super::widgets::button::native_height(&scale);
        let mobile = tree.is_mobile();
        // The portraits: a row over the page, or on mobile a column beside it.
        let (roster, beside) = if mobile {
            let w = posse::column_width(client.h);
            ([w, client.h], w + t * 0.5)
        } else {
            (posse::size(client.w), 0.0)
        };
        let check = [(client.w - beside).max(0.0) * 0.5, CHECK_SIZE.max(t)];
        let parts = outer_parts(client, t, roster, check, [CREATE_MIN_W, button_h], mobile);
        if mobile {
            self.posse.layout_column(tree, parts.posse);
        } else {
            self.posse.layout(tree, parts.posse);
        }
        tree.set_rect(self.create, parts.create);
        tree.set_rect(self.equip, parts.check);
        tree.set_rect(self.note, parts.check);
        // The tabs page: the strip from x 8, rows of 26, the page item 2 up
        // into it.
        let p = parts.page;
        let (mut x, mut y) = (p.x + page::X, p.y);
        for (i, &id) in self.tabs.iter().enumerate() {
            let w = self
                .tab_w
                .get(i)
                .copied()
                .flatten()
                .unwrap_or(TAB_FALLBACK_W)
                .max(2.0 * super::widgets::tab::TAB_SIDE);
            if x + w > p.x + p.w && x > p.x + page::X {
                x = p.x + page::X;
                y += page::HEIGHT;
            }
            tree.set_rect(id, Rect::new(x, y, w, page::HEIGHT));
            x += w + page::GAP;
        }
        let item_top = y + page::HEIGHT + page::BELOW;
        let item = Rect::new(p.x, item_top, p.w, (p.y + p.h - item_top).max(0.0));
        tree.set_rect(self.page_item, item);
        let [bl, bt, br, bb] = page::ITEM_BORDER;
        let inner = Rect::new(
            item.x + bl,
            item.y + bt,
            (item.w - bl - br).max(0.0),
            (item.h - bt - bb).max(0.0),
        );
        let shown = [1, 2, 3].map(|i| self.lists.get(i).is_some_and(|l| tree.visible(l.panel)));
        let pp = page_parts(inner, t, shown, true, mobile);
        tree.set_rect(self.instruction, pp.instruction);
        if let Some(s) = pp.strip {
            tree.set_rect(self.strip, s);
        }
        let rects = [Some(pp.items), pp.lists[0], pp.lists[1], pp.lists[2]];
        for (list, rect) in self.lists.iter().zip(rects) {
            let Some(rect) = rect else {
                continue;
            };
            tree.set_rect(list.panel, rect);
            // Children are panel-relative.
            let local = Rect::new(0.0, 0.0, rect.w, rect.h);
            let (header, view) = list_parts(local, t, th);
            tree.set_rect(list.header, header);
            tree.set_rect(list.view, view);
            let width = (view.w - ScrollView::bar_rect(view).w).max(0.0);
            let icon = list.icon();
            let tx = icon[0] + t * 0.5;
            let mut ry = 0.0;
            for row in &list.rows {
                let (name_h, desc_h) = row.measured.map_or((t, 0.0), |(n, d, _)| (n, d));
                let h = row_height(icon[1], name_h, desc_h, t);
                tree.set_rect(row.frame, Rect::new(0.0, ry, width, h));
                if let Some(r) = tree.control_mut::<RowFrame>(row.frame) {
                    r.icon = icon;
                    r.inset = t * 0.25;
                }
                // The texts are the row's children: row-relative.
                let tw = (width - tx).max(0.0);
                tree.set_rect(row.name, Rect::new(tx, t * 0.25, tw, name_h));
                tree.set_rect(row.desc, Rect::new(tx, t * 0.25 + name_h, tw, desc_h));
                ry += h;
            }
            let row = list
                .shown
                .and_then(|(_, sel)| sel)
                .and_then(|i| list.rows.get(i))
                .and_then(|r| tree.rect(r.frame))
                .unwrap_or_default();
            let owed = list.scroll.get();
            if list.rows.iter().all(|r| r.measured.is_some()) {
                list.scroll.set(None);
            }
            if let Some(v) = tree.control_mut::<ScrollView>(list.view) {
                v.set_content_height(ry);
                // Scroll to the selection: the selected row to the view's top
                // (clamped by the bar); none selected, the top.
                #[allow(clippy::cast_precision_loss, reason = "a scroll offset")]
                let pos = v.pos() as Unit;
                let hidden = row.y < pos || row.y + row.h > pos + view.h;
                if owed == Some(true) || (owed == Some(false) && hidden) {
                    v.fit(view);
                    #[allow(clippy::cast_possible_truncation, reason = "a row offset")]
                    v.set_pos(row.y.round() as i32);
                }
            }
        }
    }

    /// The texts' sizes (the rows' and the tabs' labels) once they land, and
    /// the swatches' art: lays the window out again when a size changed.
    /// Called each frame.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if DYES.iter().any(|&d| {
            res.image(armory::SWATCH_IMAGE_BASE + u32::from(d))
                .is_none()
        }) {
            armory::stage_swatches(res);
        }
        let scale = *tree.scale();
        let t = text_height(u32::MAX, &scale);
        let mut changed = false;
        for (slot, &id) in self.tab_w.iter_mut().zip(&self.tabs) {
            let w = tree
                .control_mut::<Tab>(id)
                .and_then(|tab| tab.native_width(res, &scale, id));
            if w.is_some() && w != *slot {
                *slot = w;
                changed = true;
            }
        }
        for list in &mut self.lists {
            let Some(view) = tree.rect(list.view) else {
                continue;
            };
            let width = (view.w - ScrollView::bar_rect(view).w - list.icon()[0] - t * 0.5).max(0.0);
            for row in &mut list.rows {
                // The texts as they draw now: a held old text that the new
                // key's text replaced is measured again, so a row is as tall
                // as the text it shows.
                let generation = |tree: &mut Tree, res: &mut Resources, id: FrameId| {
                    tree.control_mut::<Label>(id)
                        .and_then(|l| Label::text(l).resolve(res).map(|(_, g)| g))
                        .unwrap_or(0)
                };
                let from = (
                    generation(tree, res, row.name),
                    generation(tree, res, row.desc),
                );
                if row
                    .measured
                    .is_some_and(|(_, _, w)| (w - width).abs() < 0.5)
                    && row.measured_from == from
                {
                    continue;
                }
                let name_h = tree.control_mut::<Label>(row.name).and_then(|l| {
                    measure::label_size(res, &scale, Label::text(l), &[], Measure::line(u32::MAX))
                });
                let desc_h = if row.keys.1.is_some() {
                    tree.control_mut::<Label>(row.desc).and_then(|l| {
                        measure::label_size(
                            res,
                            &scale,
                            Label::text(l),
                            &[],
                            Measure::wrapped(u32::MAX, width),
                        )
                    })
                } else {
                    Some([0.0, 0.0])
                };
                if let (Some(n), Some(d)) = (name_h, desc_h) {
                    row.measured = Some((n[1].max(t), d[1], width));
                    row.measured_from = from;
                    changed = true;
                }
            }
        }
        if changed {
            self.layout(tree);
        }
    }

    /// Re-projects `view`.
    pub fn update(&mut self, tree: &mut Tree, view: &PvpItemView) {
        self.posse.update(tree, &view.posse);
        for (i, &id) in self.tabs.iter().enumerate() {
            if let Some(t) = tree.control_mut::<Tab>(id) {
                t.set_checked(i == view.tab);
            }
            tree.set_layer(id, if i == view.tab { 1 } else { -1 });
        }
        let lists = std::iter::once(&view.base).chain(view.unlocks.iter());
        for (i, (list, v)) in self.lists.iter_mut().zip(lists).enumerate() {
            sync_rows(tree, list, v);
            let shown = Some((view.tab, v.selected));
            if list.shown != shown {
                let tab_changed = list.shown.is_none_or(|(tab, _)| tab != view.tab);
                list.shown = shown;
                list.scroll.set(Some(tab_changed));
            }
            let header = v.header.filter(|_| i == 0 || v.shown);
            if let Some(key) = header
                && let Some(l) = tree.control_mut::<Label>(list.header)
            {
                l.set_key(key);
            }
            list.header_shown = header.is_some();
            tree.set_visible(list.header, list.header_shown);
            tree.set_visible(list.panel, i == 0 || v.shown);
        }
        if let Some(s) = tree.control_mut::<DyeStrip>(self.strip) {
            s.checked = view.dye.min(DYES.len().saturating_sub(1));
        }
        tree.set_enabled(self.create, view.create_enabled);
        if let Some(c) = tree.control_mut::<CheckBox>(self.equip) {
            c.set_checked(view.equip_checked);
        }
        tree.set_visible(self.equip, view.equip_shown);
        tree.set_visible(self.note, !view.equip_shown);
        self.layout(tree);
    }

    /// The row under the pointer, as `(list, row, frame)`: list 0 the Items,
    /// 1..=3 the upgrade lists in [`PvpItemView::unlocks`] order.
    #[must_use]
    pub fn hovered_row(&self, tree: &Tree) -> Option<(usize, usize, FrameId)> {
        let hovered = tree.hovered()?;
        self.lists.iter().enumerate().find_map(|(l, list)| {
            let row = list.rows.iter().position(|r| r.frame == hovered)?;
            Some((l, row, hovered))
        })
    }

    /// Row `row` of list `list` ([`Self::hovered_row`]'s numbering).
    #[must_use]
    pub fn row_frame(&self, list: usize, row: usize) -> Option<FrameId> {
        Some(self.lists.get(list)?.rows.get(row)?.frame)
    }

    /// A notify from the tree.
    pub fn notify(&self, tree: &Tree, n: Notify) -> PvpNotify {
        if let Some(agent) = self.posse.pressed(n) {
            return PvpNotify::Agent(agent);
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => return PvpNotify::Close,
            // The host's refresh re-lays the window out at its new size.
            Notify::Resized(id) if id == self.window => return PvpNotify::Consumed,
            Notify::CheckedOn(id) | Notify::CheckedOff(id) if id == self.equip => {
                return PvpNotify::Equip(matches!(n, Notify::CheckedOn(_)));
            }
            Notify::Selected { id, index } if id == self.strip => {
                return PvpNotify::Dye(usize::try_from(index).unwrap_or(0));
            }
            Notify::CheckedOn(id) => {
                if let Some(tab) = self.tabs.iter().position(|&t| t == id) {
                    return PvpNotify::Tab(tab);
                }
            }
            Notify::Activated(id) if id == self.create => {
                return if tree.is_enabled(self.create) {
                    PvpNotify::Create
                } else {
                    PvpNotify::Consumed
                };
            }
            Notify::Activated(id) => {
                for (l, list) in self.lists.iter().enumerate() {
                    if let Some(row) = list.rows.iter().position(|r| r.frame == id) {
                        return match l.checked_sub(1) {
                            None => PvpNotify::Base(row),
                            Some(list) => PvpNotify::Unlock { list, row },
                        };
                    }
                }
            }
            _ => {}
        }
        PvpNotify::Pass(n)
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The list's rows to `v`: frames kept and re-keyed while the count holds
/// (the slots keep their last text while a new key resolves).
fn sync_rows(tree: &mut Tree, list: &mut List, v: &PvpListView) {
    while list.rows.len() > v.rows.len() {
        if let Some(row) = list.rows.pop() {
            tree.remove(row.frame);
        }
    }
    while list.rows.len() < v.rows.len() {
        let Some(&first) = v.rows.get(list.rows.len()) else {
            break;
        };
        let frame = tree.add(
            list.view,
            FrameSpec::new(
                Rect::default(),
                Box::new(RowFrame {
                    row: first,
                    selected: false,
                    icon: list.icon(),
                    inset: 0.0,
                    sounds: Vec::new(),
                }),
            ),
        );
        let text = |tree: &mut Tree, key: StringKey, flags: u32| {
            let id = tree.add(
                frame,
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
        };
        let name = text(tree, first.name, LayoutFlags::NO_WRAP);
        let desc = text(tree, first.desc.unwrap_or(first.name), 0);
        list.rows.push(Row {
            frame,
            name,
            desc,
            measured: None,
            measured_from: (0, 0),
            keys: (first.name, first.desc),
        });
    }
    for (i, (row, rv)) in list.rows.iter_mut().zip(&v.rows).enumerate() {
        if let Some(r) = tree.control_mut::<RowFrame>(row.frame) {
            r.row = *rv;
            r.selected = v.selected == Some(i);
        }
        if row.keys != (rv.name, rv.desc) {
            row.keys = (rv.name, rv.desc);
            row.measured = None;
        }
        // The colours by whether the row can be picked.
        let (name_c, desc_c) = if rv.locked {
            (NAME_DISABLED, DESC_DISABLED)
        } else {
            (NAME_COLOUR, DESC_COLOUR)
        };
        if let Some(l) = tree.control_mut::<Label>(row.name) {
            l.set_key(rv.name);
            l.set_colour(Some(name_c));
        }
        if let Some(l) = tree.control_mut::<Label>(row.desc) {
            if let Some(d) = rv.desc {
                l.set_key(d);
            }
            l.set_colour(Some(desc_c));
        }
        tree.set_visible(row.desc, rv.desc.is_some());
    }
}

#[cfg(test)]
mod tests;
