//! The Feat board: a challenge's high scores, opened by
//! an NPC (`StoC 131 InteractUi` kind 2). Data: `eden_client::feat_board`.
//!
//! - The window: 287,84 400 × 600, least 450 × 300; titled with the NPC's coded
//!   name. From the top: the feat's description (a multi-line text), a gap of
//!   the default text height, then a page control that fills the rest, with
//!   three tabs named for the cycles.
//! - A page: the cycle's header (style 8) docked top, the rows' list filling
//!   under it.
//! - A row: client border `{20, 4, 20, 4}`; the rank (a medal for 1..3, else the
//!   text `0x6b71 {num1}`) in 40, 4, the score (`4 {num1}`) in 90, 4, the name
//!   in the rest. Texts `0xf0f0f0`, one line, centred across and down, style
//!   8 / 7 / 7 for ranks 1..3, else 0. Even rows have a `0x20ffffff` fill.
//! - The medals: image list 193161 (128 × 32, 32 × 32 cells): rank 1 32 × 32,
//!   ranks 2 and 3 24 × 24, centred in the 40 column.
//! - A row of type ≠ 0 has a hover tip with the members ([`tip`]).

use std::cell::{Cell, RefCell};

use eden_client::ui_strings::StringKey;

use super::chat::{TAB_HEIGHT, TAB_STRIP_X};
use super::measure::{Measure, label_size};
use super::screens::char_select::text_height;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::label::Label;
use super::widgets::page_item::{PageItem, page_item_client, page_tab_layer};
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::{TAB_SIDE, Tab};
use super::widgets::window_frame::{Window, client_border};
use super::{FrameId, FrameSpec, Notify, Rect, Resources, TextSource, Tree, Unit};

/// The window's style (the vendor dialogs' captioned, resizable window).
pub const WINDOW_STYLE: u32 = 0x159;
/// Its default place at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(287.0, 84.0, 400.0, 600.0);
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [450.0, 300.0];
/// The tabs' names, by cycle.
pub const CYCLE_TEXTS: [u32; 3] = [0x7be3, 0x7c63, 0xe60a];
/// The pages' headers, by cycle.
pub const HEADER_TEXTS: [u32; 3] = [0x7de8, 0x7de9, 0xe60b];
/// The rank text (`num1` = the rank).
pub const RANK_TEXT: u32 = 0x6b71;
/// The bare number text (the score).
pub const NUMBER_TEXT: u32 = 4;
/// The medals' image list.
pub const MEDAL_ART: u32 = 193_161;
/// A row's client border `[left, top, right, bottom]`.
pub const ROW_BORDER: [Unit; 4] = [20.0, 4.0, 20.0, 4.0];
/// The rank column, the score column, and the gap after each.
pub const RANK_W: Unit = 40.0;
/// See [`RANK_W`].
pub const SCORE_W: Unit = 90.0;
/// See [`RANK_W`].
pub const COLUMN_GAP: Unit = 4.0;
/// The texts' colour.
pub const ROW_TEXT: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// An even row's fill.
pub const ZEBRA: [u8; 4] = [0xff, 0xff, 0xff, 0x20];
/// The header's text style.
const HEADER_STYLE: u32 = 8;
/// The text style a row is at least as tall as.
const ROW_MIN_STYLE: u32 = 9;
/// The page tabs' overlap into the page, and a tab's width before its
/// label lands (as the Hero window's).
const PAGE_OVERLAP: Unit = 2.0;
const TAB_FALLBACK_W: Unit = 90.0;

/// A row's text style: 8 for rank 1, 7 for ranks 2 and 3, else 0.
#[must_use]
pub const fn row_style(index: u8) -> u32 {
    match index {
        0 => 8,
        1 | 2 => 7,
        _ => 0,
    }
}

/// A medal's side: 32 for rank 1, 24 for ranks 2 and 3; none below.
#[must_use]
pub const fn medal_side(index: u8) -> Option<Unit> {
    match index {
        0 => Some(32.0),
        1 | 2 => Some(24.0),
        _ => None,
    }
}

/// One row as the board shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatRowView {
    /// Its slot (rank − 1).
    pub index: u8,
    /// The score.
    pub score: u32,
    /// The coded name.
    pub name: StringKey,
    /// The member tip (rows of type ≠ 0).
    pub tip: Option<FeatTipView>,
}

/// What a notify asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatBoardNotify {
    /// The close box.
    Closed,
    /// Tab `.0` became active.
    Cycle(u8),
    /// The board's own (nothing to do).
    Consumed,
    /// Not the board's.
    Pass(Notify),
}

/// A frame that only holds others.
#[derive(Debug, Default)]
struct Holder;

impl super::Control for Holder {
    fn kind(&self) -> &'static str {
        "feat_holder"
    }

    fn draw(&self, _: &super::FrameView<'_>, _: &mut super::DrawList, _: &mut Resources) {}
}

/// A row's own drawing: the even rows' fill and the medal; while hovered,
/// its member tip.
#[derive(Debug)]
pub struct FeatRowFrame {
    /// Its slot.
    pub index: u8,
    /// The member tip.
    pub tip: Option<FeatTipView>,
    /// The pointer is over it.
    pub hovered: bool,
    slots: RefCell<Vec<TextSlot>>,
}

impl FeatRowFrame {
    /// Row `index`, with its tip.
    #[must_use]
    pub fn new(index: u8, tip: Option<FeatTipView>) -> Self {
        Self {
            index,
            tip,
            hovered: false,
            slots: RefCell::new(Vec::new()),
        }
    }
}

impl super::Control for FeatRowFrame {
    fn kind(&self) -> &'static str {
        "feat_row"
    }

    fn draw(&self, view: &super::FrameView<'_>, out: &mut super::DrawList, res: &mut Resources) {
        let r = view.rect;
        if self.index.is_multiple_of(2) {
            super::skin::solid(out, r, view.scale, ZEBRA);
        }
        if let Some(side) = medal_side(self.index) {
            let [bl, bt, _, bb] = ROW_BORDER;
            let ch = (r.h - bt - bb).max(0.0);
            let at = Rect::new(
                r.x + bl + (RANK_W - side) * 0.5,
                r.y + bt + (ch - side) * 0.5,
                side,
                side,
            );
            super::skin::image(
                out,
                res,
                MEDAL_ART,
                Some(super::skin::ImageCell {
                    index: u32::from(self.index),
                    cell: [32, 32],
                    sheet: [128, 32],
                }),
                at,
                view.scale,
                [0xff; 4],
                super::Blend::Alpha,
            );
        }
        if self.hovered
            && let Some(t) = &self.tip
        {
            tip::paint(out, res, view.scale, r, self.index, t, &self.slots);
        }
    }

    fn event(&mut self, _: &super::FrameView<'_>, ev: super::FrameEvent) -> Option<Notify> {
        match ev {
            super::FrameEvent::Enter => self.hovered = true,
            super::FrameEvent::Leave => self.hovered = false,
            _ => {}
        }
        None
    }
}

#[derive(Debug)]
struct RowFrames {
    index: u8,
    row: FrameId,
    rank: Option<FrameId>,
    score: FrameId,
    name: FrameId,
}

/// One tab's page.
#[derive(Debug)]
struct Page {
    tab: FrameId,
    item: FrameId,
    body: FrameId,
    header: FrameId,
    list: FrameId,
    rows: Vec<RowFrames>,
    shown: Option<Vec<FeatRowView>>,
}

/// The open board.
#[derive(Debug)]
pub struct FeatBoardWindow {
    /// The window.
    pub window: FrameId,
    desc: FrameId,
    page: FrameId,
    pages: Vec<Page>,
    active: usize,
    desc_h: Cell<Option<Unit>>,
    laid: super::window_styles::LaidSize,
}

/// A row text's layout: centred across, one line, v-centred.
const ROW_FLAGS: u32 = LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP;
/// The page header's: centred both ways.
const HEADER_FLAGS: u32 = LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE;

fn label(text: LabelText, style: u32, flags: u32) -> Box<Label> {
    Box::new(
        Label::new(text, TextSource::Runtime, style, 0, LayoutFlags(flags)).with_colour(ROW_TEXT),
    )
}

fn key_text(key: StringKey) -> LabelText {
    LabelText::Client(TextSlot::new(key))
}

impl FeatBoardWindow {
    /// Opens the board: titled `title` (untitled while the NPC's name is
    /// not known), the feat's `description` on top, the first tab active.
    #[must_use]
    pub fn open(tree: &mut Tree, title: Option<StringKey>, description: u32) -> Self {
        let screen = tree.scale().screen;
        let size = [
            DEFAULT_RECT.w.max(MIN_SIZE[0]).min(screen[0]),
            DEFAULT_RECT.h.max(MIN_SIZE[1]).min(screen[1]),
        ];
        let rect = super::layout::dialog_default(
            DEFAULT_RECT,
            0,
            super::layout::DIALOG_DESIGN,
            screen,
            size,
        );
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                title.map_or_else(
                    || LabelText::Authored(eden_client::ui_art::RichText::default()),
                    key_text,
                ),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(super::window_styles::vendor().nonclient_min(top, MIN_SIZE));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("FeatBoard"));
        let zero = Rect::default();
        let desc = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(Label::new(
                    LabelText::client(description),
                    TextSource::Runtime,
                    0,
                    0,
                    LayoutFlags(0),
                )),
            ),
        );
        tree.set_mouse_enabled(desc, false);
        let page = tree.add(window, FrameSpec::new(zero, Box::new(Holder)));
        let mut pages = Vec::new();
        for (i, &name) in CYCLE_TEXTS.iter().enumerate() {
            let tab = tree.add(
                page,
                FrameSpec::new(
                    zero,
                    Box::new(Tab::new(
                        LabelText::client(name),
                        TextSource::Runtime,
                        i == 0,
                    )),
                ),
            );
            tree.set_layer(tab, page_tab_layer(i == 0));
            pages.push(Page {
                tab,
                item: FrameId(0),
                body: FrameId(0),
                header: FrameId(0),
                list: FrameId(0),
                rows: Vec::new(),
                shown: None,
            });
        }
        for (i, p) in pages.iter_mut().enumerate() {
            p.item = tree.add(page, FrameSpec::new(zero, Box::new(PageItem)));
            tree.set_mouse_enabled(p.item, false);
            tree.set_visible(p.item, i == 0);
            p.body = tree.add(p.item, FrameSpec::new(zero, Box::new(Holder)));
            let head = HEADER_TEXTS.get(i).copied().unwrap_or_default();
            p.header = tree.add(
                p.body,
                FrameSpec::new(
                    zero,
                    label(LabelText::client(head), HEADER_STYLE, HEADER_FLAGS),
                ),
            );
            tree.set_mouse_enabled(p.header, false);
            p.list = tree.add(p.body, FrameSpec::new(zero, Box::new(ScrollView::new(0.0))));
        }
        let out = Self {
            window,
            desc,
            page,
            pages,
            active: 0,
            desc_h: Cell::new(None),
            laid: super::window_styles::LaidSize::default(),
        };
        out.layout(tree, None);
        tree.raise_top_level(window);
        out
    }

    /// Sets the title (the NPC's coded name).
    pub fn set_title(&self, tree: &mut Tree, title: StringKey) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_key(title);
        }
    }

    /// Sets the description (another feat's answer while open).
    pub fn set_description(&self, tree: &mut Tree, description: u32) {
        if let Some(l) = tree.control_mut::<Label>(self.desc) {
            l.set_key(StringKey::Id(description));
        }
        self.desc_h.set(None);
    }

    /// The active tab's cycle.
    #[must_use]
    pub fn cycle(&self) -> u8 {
        u8::try_from(self.active).unwrap_or(0)
    }

    /// The cycle's rows (its list cleared and filled again when they changed).
    pub fn set_rows(&mut self, tree: &mut Tree, cycle: u8, rows: &[FeatRowView]) {
        let Some(p) = self.pages.get_mut(usize::from(cycle)) else {
            return;
        };
        if p.shown.as_deref() == Some(rows) {
            return;
        }
        for r in p.rows.drain(..) {
            tree.remove(r.row);
        }
        for v in rows {
            let row = tree.add(
                p.list,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(FeatRowFrame::new(v.index, v.tip.clone())),
                ),
            );
            // Only a row with a tip takes the pointer; its texts never do.
            tree.set_mouse_enabled(row, v.tip.is_some());
            let style = row_style(v.index);
            let text = |id: u32, n: u32| {
                key_text(StringKey::numbered(id, &[n]).unwrap_or(StringKey::Id(id)))
            };
            let rank = medal_side(v.index).is_none().then(|| {
                let n = u32::from(v.index).saturating_add(1);
                tree.add(
                    row,
                    FrameSpec::new(Rect::default(), label(text(RANK_TEXT, n), style, ROW_FLAGS)),
                )
            });
            let score = tree.add(
                row,
                FrameSpec::new(
                    Rect::default(),
                    label(text(NUMBER_TEXT, v.score), style, ROW_FLAGS),
                ),
            );
            let name = tree.add(
                row,
                FrameSpec::new(Rect::default(), label(key_text(v.name), style, ROW_FLAGS)),
            );
            for text in [rank, Some(score), Some(name)].into_iter().flatten() {
                tree.set_mouse_enabled(text, false);
            }
            p.rows.push(RowFrames {
                index: v.index,
                row,
                rank,
                score,
                name,
            });
        }
        p.shown = Some(rows.to_vec());
        self.layout(tree, None);
    }

    /// Each frame: a resized window lays its parts out again.
    pub fn measure(&self, tree: &mut Tree) {
        if self.laid.changed(tree, self.window) {
            self.layout(tree, None);
        }
    }

    /// Each frame with the resources: the description's and the tabs'
    /// measured sizes, laid out again when the description's height changed.
    pub fn measure_text(&self, tree: &mut Tree, res: &mut Resources) {
        let before = self.desc_h.get();
        self.layout(tree, Some(res));
        if self.desc_h.get() != before {
            self.layout(tree, None);
        }
    }

    fn row_height(index: u8, scale: &super::UiScale) -> Unit {
        let [_, bt, _, bb] = ROW_BORDER;
        let text = text_height(row_style(index), scale).max(text_height(ROW_MIN_STYLE, scale));
        text.max(medal_side(index).unwrap_or(0.0)) + bt + bb
    }

    /// Places every frame for the window's size.
    pub fn layout(&self, tree: &mut Tree, mut res: Option<&mut Resources>) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let scale = *tree.scale();
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        // The description at its wrapped height, then the default text
        // height's gap.
        if let Some(r) = res.as_deref_mut()
            && let Some(l) = tree.control_mut::<Label>(self.desc)
        {
            let t = l.text().clone();
            if let Some([_, dh]) = label_size(r, &scale, &t, &[], Measure::wrapped(0, w)) {
                self.desc_h.set(Some(dh));
            }
        }
        let line = text_height(0, &scale);
        let desc_h = self.desc_h.get().unwrap_or(line).min(h);
        tree.set_rect(self.desc, Rect::new(left, top, w, desc_h));
        let py = top + desc_h + line;
        let page = Rect::new(left, py, w, (top + h - py).max(0.0));
        tree.set_rect(self.page, page);
        let mut x = TAB_STRIP_X;
        for p in &self.pages {
            let measured = res.as_deref_mut().and_then(|r| {
                tree.control_mut::<Tab>(p.tab)
                    .and_then(|tab| tab.native_width(r, &scale, p.tab))
            });
            let tw = measured.unwrap_or(TAB_FALLBACK_W).max(2.0 * TAB_SIDE);
            tree.set_rect(p.tab, Rect::new(x, 0.0, tw, TAB_HEIGHT.min(page.h)));
            x += tw;
        }
        let page_top = (TAB_HEIGHT - PAGE_OVERLAP).max(0.0);
        let item = Rect::new(0.0, page_top, page.w, (page.h - page_top).max(0.0));
        let body = page_item_client(item.w, item.h);
        let header_h = text_height(HEADER_STYLE, &scale);
        for p in &self.pages {
            tree.set_rect(p.item, item);
            tree.set_rect(p.body, body);
            tree.set_rect(p.header, Rect::new(0.0, 0.0, body.w, header_h.min(body.h)));
            let list = Rect::new(0.0, header_h, body.w, (body.h - header_h).max(0.0));
            tree.set_rect(p.list, list);
            let heights: Vec<Unit> = p
                .rows
                .iter()
                .map(|r| Self::row_height(r.index, &scale))
                .collect();
            let content: Unit = heights.iter().sum();
            let bar = tree.control_mut::<ScrollView>(p.list).is_some_and(|v| {
                v.set_content_height(content);
                v.fit(list);
                v.shows_bar(list.h)
            });
            let row_w = if bar {
                (list.w - BAR_WIDTH - CONTENT_GAP).max(0.0)
            } else {
                list.w
            };
            let mut y = 0.0;
            for (r, &rh) in p.rows.iter().zip(&heights) {
                tree.set_rect(r.row, Rect::new(0.0, y, row_w, rh));
                let [bl, bt, br, bb] = ROW_BORDER;
                let ch = (rh - bt - bb).max(0.0);
                if let Some(rank) = r.rank {
                    tree.set_rect(rank, Rect::new(bl, bt, RANK_W, ch));
                }
                let sx = bl + RANK_W + COLUMN_GAP;
                tree.set_rect(r.score, Rect::new(sx, bt, SCORE_W, ch));
                let nx = sx + SCORE_W + COLUMN_GAP;
                tree.set_rect(r.name, Rect::new(nx, bt, (row_w - br - nx).max(0.0), ch));
                y += rh;
            }
        }
    }

    /// A notify on its parts.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> FeatBoardNotify {
        if let Notify::CloseClicked(id) = n
            && id == self.window
        {
            return FeatBoardNotify::Closed;
        }
        if let Notify::CheckedOn(id) | Notify::Activated(id) = n
            && let Some(i) = self.pages.iter().position(|p| p.tab == id)
        {
            self.select(tree, i);
            return FeatBoardNotify::Cycle(self.cycle());
        }
        FeatBoardNotify::Pass(n)
    }

    /// Tab `i` active, its page shown.
    pub fn select(&mut self, tree: &mut Tree, i: usize) {
        if i >= self.pages.len() {
            return;
        }
        self.active = i;
        for (j, p) in self.pages.iter().enumerate() {
            if let Some(tab) = tree.control_mut::<Tab>(p.tab) {
                tab.set_checked(j == i);
            }
            tree.set_layer(p.tab, page_tab_layer(j == i));
            tree.set_visible(p.item, j == i);
        }
    }

    /// Row `index` of `cycle` as if the pointer were over it (shots).
    pub fn hover_row(&self, tree: &mut Tree, cycle: u8, index: usize) {
        let row = self
            .pages
            .get(usize::from(cycle))
            .and_then(|p| p.rows.get(index))
            .map(|r| r.row);
        if let Some(f) = row.and_then(|r| tree.control_mut::<FeatRowFrame>(r)) {
            f.hovered = true;
        }
    }

    /// The tab of `cycle`, for tests and shots.
    #[must_use]
    pub fn tab(&self, cycle: u8) -> Option<FrameId> {
        self.pages.get(usize::from(cycle)).map(|p| p.tab)
    }

    /// The rows' frames of `cycle` (row, rank text, score, name), for tests
    /// and shots.
    #[must_use]
    pub fn row_frames(&self, cycle: u8) -> Vec<[Option<FrameId>; 4]> {
        self.pages
            .get(usize::from(cycle))
            .map_or_else(Vec::new, |p| {
                p.rows
                    .iter()
                    .map(|r| [Some(r.row), r.rank, Some(r.score), Some(r.name)])
                    .collect()
            })
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

mod tip;
pub use tip::{FeatTipView, TipLayout, layout as tip_layout};

#[cfg(test)]
mod tests;
