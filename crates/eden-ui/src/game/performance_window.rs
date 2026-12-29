//! GWToolbox's Performance window
//! (`Windows/PerformanceWindow.cpp` `Draw`, `upstream/dev`). Eden's frame
//! profiler is its first tab,
//! "Profiler" (`super::profiler_window`'s graphs, **OURS**), then GWToolbox's
//! three tabs —
//! "Modules" (the frame table, then one row per part: Upd min / avg / max,
//! Draw min / avg / max), "UI Messages" and "Compare" (Refresh file list,
//! the found count, the A and B file combos, Load / Compare, the table).
//! The host fills the tables (`eden_client::qol::performance`); a click is
//! a [`PerformanceAction`].
//!
//! Built from the client's parts: the captioned window, its page tabs, standard
//! buttons, drop lists and labels. The client has no multi-column table, so
//! `TableView` composes one from its text: a header row in the heading colour,
//! then rows of cells, each cut to its column, in the colour the host gives
//! (GWToolbox's `TextColored`); the wheel scrolls it by rows (GWToolbox's
//! `ScrollY` with the header frozen).
//!
//! **OURS**: the tables sort by their first column only (GWToolbox's
//! headers sort on a click); the window's place is Eden's (GWToolbox's
//! first-use 560 × 440).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use std::cell::Cell as Shown;

use eden_client::ui_art::RichText;

use super::layout::frame_flags;
use super::profiler_window::{Graphs, ProfilerView};
use super::text::{self, LabelText};
use super::tree::input::{Swipe, Swipes};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::drop_list::{self, DropList};
use super::widgets::glide::RowScroll;
use super::widgets::tab::Tab;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// `SetNextWindowSize(ImVec2(560.f, 440.f))`: the content size.
pub const SIZE: [Unit; 2] = [560.0, 440.0];
/// A table row's height (**OURS**).
pub const ROW_H: Unit = 18.0;
/// A tab's width (**OURS**).
const TAB_W: Unit = 130.0;
/// A tab's height (**OURS**).
const TAB_H: Unit = 26.0;
/// A button's width (**OURS**).
const BUTTON_W: Unit = 150.0;
/// The frame table's rows (Frame, three parts, the rest).
const OVERVIEW_ROWS: u16 = 6;
/// `ItemSpacing` (**OURS**).
const GAP: Unit = 6.0;
/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [200.0, 140.0];
/// The header row's colour (**OURS**: the list's heading colour).
const HEADING: [u8; 4] = [0xff, 0xf5, 0xdf, 0xff];
/// The cells' default colour (`ImGuiCol_Text`).
const TEXT: [u8; 4] = [0xff; 4];
/// `TextDisabled`.
const DISABLED: [u8; 4] = [0x80, 0x80, 0x80, 0xff];
/// Anchored at the client area's top-left.
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;
/// Takes the client area's growth.
const FILL: u32 = TOP_LEFT | frame_flags::RIGHT | frame_flags::BOTTOM;

/// One cell: its text and colour (`None`: white).
pub type Cell = (String, Option<[u8; 4]>);

/// A table of text cells: an optional header row, then rows that scroll by
/// the wheel. Column `i` starts at `widths[..i]`'s sum, fractions of the
/// width.
#[derive(Debug, Default)]
struct TableView {
    header: Vec<RichText>,
    widths: Vec<f32>,
    rows: Vec<Vec<(RichText, [u8; 4])>>,
    scroll: RowScroll,
    generation: u32,
}

impl TableView {
    fn new(header: &[&str], widths: &[f32]) -> Self {
        Self {
            header: header.iter().map(|h| RichText::from_text(h)).collect(),
            widths: widths.to_vec(),
            ..Self::default()
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rows that fit"
    )]
    fn fit(&self, h: Unit) -> usize {
        let body = h - if self.header.is_empty() { 0.0 } else { ROW_H };
        (body / ROW_H).floor().max(0.0) as usize
    }

    fn cells(
        &self,
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        y: Unit,
        row: &[(RichText, [u8; 4])],
    ) {
        let r = view.rect;
        let mut x = r.x;
        for (i, (cell, colour)) in row.iter().enumerate() {
            let w = r.w * self.widths.get(i).copied().unwrap_or(0.0);
            let rect = Rect::new(x, y, (w - 4.0).max(0.0), ROW_H);
            text::cell_text(out, res, view, cell, &[], rect, *colour, self.generation);
            x += w;
        }
    }
}

impl TableView {
    /// The greatest first row: the last page is full.
    fn last(&self, view: &FrameView<'_>) -> usize {
        self.rows.len().saturating_sub(self.fit(view.rect.h))
    }
}

impl Control for TableView {
    fn kind(&self) -> &'static str {
        "performance_table"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let mut y = r.y;
        if !self.header.is_empty() {
            let head: Vec<(RichText, [u8; 4])> =
                self.header.iter().map(|h| (h.clone(), HEADING)).collect();
            self.cells(out, res, view, y, &head);
            y += ROW_H;
        }
        for row in self.rows.iter().skip(self.scroll.first).take(self.fit(r.h)) {
            self.cells(out, res, view, y, row);
            y += ROW_H;
        }
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        let last = self.last(view);
        self.scroll.wheel(delta, last, &mut self.generation);
        true
    }

    fn swipes(&self, view: &FrameView<'_>, _p: [Unit; 2]) -> Swipes {
        RowScroll::swipes(self.last(view))
    }

    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        let last = self.last(view);
        self.scroll.swipe(ev, ROW_H, last, &mut self.generation)
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let last = self.last(view);
        self.scroll.advance(dt, ROW_H, last, &mut self.generation);
        None
    }

    fn next_tick(&self) -> Option<f32> {
        self.scroll.next_tick()
    }
}

/// The window's words: GWToolbox's.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    /// The title (`Name()`).
    pub title: &'a str,
    /// "Profiler", "Modules", "UI Messages", "Compare".
    pub tabs: [&'a str; TABS],
    /// The frame table's heads: `""`, "avg (us)", "max (us)".
    pub overview: [&'a str; 3],
    /// The module table's heads.
    pub modules: [&'a str; 7],
    /// The UI Messages tab's two lines.
    pub messages: [&'a str; 2],
    /// The Compare tab's help line.
    pub compare_help: &'a str,
    /// The Compare table's heads.
    pub compare: [&'a str; 6],
    /// "Refresh file list", "Load / Compare".
    pub buttons: [&'a str; 2],
}

/// What a click on the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerformanceAction {
    /// "Refresh file list".
    Refresh,
    /// "Load / Compare" with the A and B combos' rows (`None`: none).
    Compare([Option<usize>; 2]),
}

/// The tabs.
pub const TABS: usize = 4;
/// The Profiler tab's index.
pub const PROFILER_TAB: usize = 0;

/// The open window.
#[derive(Debug)]
pub struct PerformanceWindow {
    /// The window frame.
    pub window: FrameId,
    tabs: [FrameId; TABS],
    /// Each tab's frames, shown with it.
    pages: [Vec<FrameId>; TABS],
    /// The tab shown.
    page: Shown<usize>,
    /// The Profiler tab's graphs.
    graphs: FrameId,
    overview: FrameId,
    modules: FrameId,
    found: FrameId,
    combos: [FrameId; 2],
    labels: FrameId,
    compare: FrameId,
    refresh: FrameId,
    load: FrameId,
}

fn authored(s: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(s))
}

fn add(tree: &mut Tree, parent: FrameId, r: Rect, c: Box<dyn Control>, flags: u32) -> FrameId {
    tree.add_anchored(parent, FrameSpec::new(r, c), flags)
}

fn line(tree: &mut Tree, parent: FrameId, r: Rect, text: &str, colour: [u8; 4]) -> FrameId {
    let mut t = TableView::new(&[], &[1.0]);
    t.rows = vec![vec![(RichText::from_text(text), colour)]];
    add(tree, parent, r, Box::new(t), TOP_LEFT | frame_flags::RIGHT)
}

impl PerformanceWindow {
    /// Opens it with `words` on the Profiler tab.
    #[allow(clippy::too_many_lines, reason = "one window's frames")]
    pub fn open(tree: &mut Tree, words: Words<'_>) -> Self {
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            SIZE[0] + left + right,
            SIZE[1] + top_border + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(words.title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("performance_window");
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [SIZE[0] + left + right, SIZE[1] / 2.0 + top_border + bottom],
            "QolPerformance",
        );
        let mut tabs = [window; TABS];
        for (i, (slot, label)) in tabs.iter_mut().zip(words.tabs).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "four tabs")]
            let x = i as Unit * (TAB_W + 2.0);
            let t = Tab::new(authored(label), TextSource::Runtime, i == 0);
            *slot = add(
                tree,
                window,
                Rect::new(x, 4.0, TAB_W, TAB_H),
                Box::new(t),
                TOP_LEFT,
            );
        }
        let top = 4.0 + TAB_H + GAP;
        let body_h = SIZE[1] - top;
        // The Profiler.
        let graphs = add(
            tree,
            window,
            Rect::new(0.0, top, SIZE[0], body_h),
            Box::new(Graphs::default()),
            FILL,
        );
        // Modules.
        let over_h = ROW_H * Unit::from(OVERVIEW_ROWS + 1);
        let overview = add(
            tree,
            window,
            Rect::new(0.0, top, SIZE[0], over_h),
            Box::new(TableView::new(&words.overview, &[0.5, 0.25, 0.25])),
            TOP_LEFT | frame_flags::RIGHT,
        );
        let col = 0.6 / 6.0;
        let modules = add(
            tree,
            window,
            Rect::new(0.0, top + over_h + GAP, SIZE[0], body_h - over_h - GAP),
            Box::new(TableView::new(
                &words.modules,
                &[0.4, col, col, col, col, col, col],
            )),
            FILL,
        );
        // UI Messages.
        let m0 = line(
            tree,
            window,
            Rect::new(0.0, top, SIZE[0], ROW_H),
            words.messages[0],
            TEXT,
        );
        let m1 = line(
            tree,
            window,
            Rect::new(0.0, top + ROW_H + GAP, SIZE[0], ROW_H),
            words.messages[1],
            DISABLED,
        );
        // Compare.
        let bh = button::native_height(tree.scale());
        let help = line(
            tree,
            window,
            Rect::new(0.0, top, SIZE[0], ROW_H),
            words.compare_help,
            TEXT,
        );
        let y1 = top + ROW_H + GAP;
        let b = |t: &str| {
            Box::new(Button::new(
                authored(t),
                TextSource::Runtime,
                ButtonSkin::Standard,
            ))
        };
        let refresh = add(
            tree,
            window,
            Rect::new(0.0, y1, BUTTON_W, bh),
            b(words.buttons[0]),
            TOP_LEFT,
        );
        let found = line(
            tree,
            window,
            Rect::new(BUTTON_W + GAP, y1 + (bh - ROW_H) / 2.0, 200.0, ROW_H),
            "",
            DISABLED,
        );
        let y2 = y1 + bh + GAP;
        // One Body line plus the bar's border (a button's height),
        // not the button's height plus the border.
        let text = super::screens::char_select::text_height(u32::MAX, tree.scale());
        let combo_h = drop_list::drop_list_native(SIZE[0] / 2.0, text)[1];
        let mut combos = [window; 2];
        for (i, slot) in combos.iter_mut().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "two combos")]
            let y = y2 + i as Unit * (combo_h + GAP);
            let d = DropList::new(vec![authored("(none)")], TextSource::Runtime, 0);
            *slot = add(
                tree,
                window,
                Rect::new(0.0, y, SIZE[0] * 0.75, combo_h),
                Box::new(d),
                // GWToolbox's are a share of the window.
                TOP_LEFT | frame_flags::RIGHT,
            );
        }
        let y3 = y2 + 2.0 * (combo_h + GAP);
        let load = add(
            tree,
            window,
            Rect::new(0.0, y3, BUTTON_W, bh),
            b(words.buttons[1]),
            TOP_LEFT,
        );
        let y4 = y3 + bh + GAP;
        let labels = line(
            tree,
            window,
            Rect::new(0.0, y4, SIZE[0], ROW_H),
            "",
            DISABLED,
        );
        let y5 = y4 + ROW_H + GAP;
        let compare = add(
            tree,
            window,
            Rect::new(0.0, y5, SIZE[0], (SIZE[1] - y5).max(ROW_H * 2.0)),
            Box::new(TableView::new(
                &words.compare,
                &[0.4, 0.12, 0.12, 0.12, 0.12, 0.12],
            )),
            FILL,
        );
        let pages = [
            vec![graphs],
            vec![overview, modules],
            vec![m0, m1],
            vec![
                help, refresh, found, combos[0], combos[1], load, labels, compare,
            ],
        ];
        let w = Self {
            window,
            tabs,
            pages,
            page: Shown::new(0),
            graphs,
            overview,
            modules,
            found,
            combos,
            labels,
            compare,
            refresh,
            load,
        };
        w.show_page(tree, 0);
        super::toolbox::place(tree, window, super::toolbox::key::PERFORMANCE);
        w
    }

    fn show_page(&self, tree: &mut Tree, page: usize) {
        self.page.set(page);
        for (i, frames) in self.pages.iter().enumerate() {
            for &f in frames {
                tree.set_visible(f, i == page);
            }
        }
        for (i, &t) in self.tabs.iter().enumerate() {
            if let Some(tab) = tree.control_mut::<Tab>(t) {
                tab.set_checked(i == page);
            }
        }
    }

    fn set_table<const N: usize>(tree: &mut Tree, id: FrameId, rows: &[[Cell; N]]) {
        if let Some(t) = tree.control_mut::<TableView>(id) {
            t.rows = rows
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|(s, c)| (RichText::from_text(s), c.unwrap_or(TEXT)))
                        .collect()
                })
                .collect();
            t.scroll.first = t.scroll.first.min(t.rows.len().saturating_sub(1));
            t.generation = t.generation.wrapping_add(1);
        }
    }

    fn set_line(tree: &mut Tree, id: FrameId, text: &str) {
        if let Some(t) = tree.control_mut::<TableView>(id) {
            t.rows = vec![vec![(RichText::from_text(text), DISABLED)]];
            t.generation = t.generation.wrapping_add(1);
        }
    }

    /// The tab shown (the host times the GPU
    /// passes only while it is [`PROFILER_TAB`]).
    #[must_use]
    pub fn page(&self) -> usize {
        self.page.get()
    }

    /// The Profiler tab's graphs; `texts` when the
    /// header or the legend changed.
    pub fn set_profiler(&self, tree: &mut Tree, view: ProfilerView, texts: bool) {
        if let Some(g) = tree.control_mut::<Graphs>(self.graphs) {
            g.set(view, texts);
        }
    }

    /// The Modules tab: the frame table and the module table.
    pub fn set_modules(&self, tree: &mut Tree, overview: &[[Cell; 3]], modules: &[[Cell; 7]]) {
        Self::set_table(tree, self.overview, overview);
        Self::set_table(tree, self.modules, modules);
    }

    /// The Compare tab's file list: the combos' rows and "(n found)".
    pub fn set_files(&self, tree: &mut Tree, names: &[String], found: &str) {
        for &c in &self.combos {
            if let Some(d) = tree.control_mut::<DropList>(c) {
                let mut items = vec![authored("(none)")];
                items.extend(names.iter().map(|n| authored(n)));
                d.set_items(items, 0);
            }
        }
        Self::set_line(tree, self.found, found);
    }

    /// The Compare tab's table and its "A = … B = …" line.
    pub fn set_compare(&self, tree: &mut Tree, labels: &str, rows: &[[Cell; 6]]) {
        Self::set_line(tree, self.labels, labels);
        Self::set_table(tree, self.compare, rows);
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// A tree notify on the window: a tab switches its page here; the
    /// buttons are the host's. `None` when the notify is not the window's.
    pub fn on_notify(&self, tree: &mut Tree, notify: Notify) -> Option<Option<PerformanceAction>> {
        // The tree noted the close for [`Self::take_closed`].
        if notify == Notify::CloseClicked(self.window) {
            return Some(None);
        }
        if let Notify::CheckedOn(id) | Notify::Activated(id) = notify
            && let Some(page) = self.tabs.iter().position(|&t| t == id)
        {
            self.show_page(tree, page);
            return Some(None);
        }
        let (Notify::Activated(id) | Notify::Selected { id, .. }) = notify else {
            return None;
        };
        let combo = self.combos.iter().any(|&c| {
            c == id
                || tree
                    .control_mut::<drop_list::DropListPopup>(id)
                    .is_some_and(|p| p.owner() == c)
        });
        if combo {
            let _ = drop_list::route(tree, notify);
            return Some(None);
        }
        if id == self.refresh {
            return Some(Some(PerformanceAction::Refresh));
        }
        if id == self.load {
            let picked = self.combos.map(|c| {
                tree.control_mut::<DropList>(c)
                    .and_then(|d| d.selected().checked_sub(1))
            });
            return Some(Some(PerformanceAction::Compare(picked)));
        }
        None
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::super::{KeyEvent, Modifiers, UiKey};
    use super::*;

    fn open() -> (Tree, PerformanceWindow) {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let words = Words {
            title: "Performance",
            tabs: ["Profiler", "Modules", "UI Messages", "Compare"],
            overview: ["", "a", "m"],
            modules: ["M", "1", "2", "3", "4", "5", "6"],
            messages: ["x", "y"],
            compare_help: "h",
            compare: ["c", "1", "2", "3", "4", "5"],
            buttons: ["r", "l"],
        };
        let w = PerformanceWindow::open(&mut t, words);
        (t, w)
    }

    fn drag(t: &mut Tree, from: [Unit; 2], to: [Unit; 2]) {
        crate::game::test_support::drag(t, from, to);
    }

    /// The window opens on the Profiler tab (its
    /// graphs shown, the Modules tables hidden); a tab press shows its page
    /// and [`PerformanceWindow::page`] says which. Catches the graphs not
    /// first, or shown under another tab.
    #[test]
    fn the_profiler_is_the_first_tab() {
        let (mut t, w) = open();
        assert_eq!(w.page(), PROFILER_TAB);
        assert!(t.visible(w.graphs) && !t.visible(w.overview));
        assert_eq!(
            w.on_notify(&mut t, Notify::CheckedOn(w.tabs[1])),
            Some(None)
        );
        assert_eq!(w.page(), 1);
        assert!(!t.visible(w.graphs) && t.visible(w.overview));
    }

    /// Dragged wider, the Compare tab's two lists take the width, and give
    /// it back. Catches a list that keeps its opening width.
    #[test]
    fn the_compare_lists_follow_a_dragged_width() {
        let (mut t, w) = open();
        let widths = |t: &Tree| w.combos.map(|c| t.rect(c).unwrap().w);
        let first = widths(&t);
        for (by, more) in [(120.0, 120.0), (-120.0, 0.0)] {
            crate::game::toolbox::drag_grip(&mut t, w.window, [by, 0.0]);
            for (a, b) in first.iter().zip(widths(&t)) {
                assert!((b - a - more).abs() < 0.01, "{a} {b} {more}");
            }
        }
    }

    /// Escape closes it (its close box's
    /// flag), the caption drags it and the grip sizes it with the graphs
    /// following. Catches a merged window Escape leaves open, or a page that
    /// does not follow the window's size.
    #[test]
    fn escape_closes_it_and_it_drags_and_sizes() {
        let (mut t, w) = open();
        let before = t.rect(w.window).unwrap();
        let caption = [before.x + 60.0, before.y + 6.0];
        drag(&mut t, caption, [caption[0] + 40.0, caption[1] + 30.0]);
        let moved = t.rect(w.window).unwrap();
        assert!((moved.x - before.x - 40.0).abs() < 1e-3, "{moved:?}");
        assert!((moved.y - before.y - 30.0).abs() < 1e-3, "{moved:?}");
        let graphs = t.rect(w.graphs).unwrap();
        let corner = [moved.x + moved.w - 2.0, moved.y + moved.h - 2.0];
        drag(&mut t, corner, [corner[0] + 80.0, corner[1] + 60.0]);
        let grown = t.rect(w.window).unwrap();
        assert!((grown.w - moved.w - 80.0).abs() < 1e-3, "{grown:?}");
        let g = t.rect(w.graphs).unwrap();
        assert!((g.w - graphs.w - 80.0).abs() < 1e-3 && (g.h - graphs.h - 60.0).abs() < 1e-3);
        let escape = KeyEvent {
            key: UiKey::Escape,
            pressed: true,
            mods: Modifiers::default(),
            repeat: false,
        };
        let out = t.key(escape);
        for &n in &out.notifies {
            let _ = w.on_notify(&mut t, n);
        }
        assert!(w.take_closed(&mut t), "{out:?}");
    }

    /// A finger's swipe scrolls a table by rows.
    /// Fails with `swipes` answering `No`.
    #[test]
    fn a_swipe_scrolls_a_table() {
        let (mut t, w) = open();
        let _ = w.on_notify(&mut t, Notify::CheckedOn(w.tabs[1]));
        let id = w.modules;
        let table = t.control_mut::<TableView>(id).unwrap();
        table.rows = vec![Vec::new(); 200];
        let r = t.abs_rect(id).unwrap();
        let at = [r.x + r.w * 0.5, r.y + r.h * 0.5];
        crate::game::test_support::swipe(&mut t, at, [0.0, -100.0]);
        assert_eq!(t.control_mut::<TableView>(id).unwrap().scroll.first, 6);
    }
}
