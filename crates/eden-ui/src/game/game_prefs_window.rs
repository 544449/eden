//! GWToolbox's Game Preferences window
//! (`Windows/GuildWarsPreferencesWindow.cpp` `GWPreferences::Draw`,
//! `upstream/dev`): "Get current", then "In-Game Preferences" (the heads
//! only: GWToolbox reads no preference yet, its `TODO`) and "GUI positions"
//! — one row per window: its name, "Visible?", "Position" and "Size" — the
//! rows by name, descending (`std::ranges::sort(…, a > b)`) once every name
//! has landed.
//!
//! Built from the client's parts: the captioned window, a standard button,
//! labels, and the window names as client strings. The client has no table,
//! so `PositionTable` composes the rows from client text (the rows that
//! fit; the wheel scrolls).
//!
//! **OURS**: both sections are always open (GWToolbox's tree nodes start
//! closed); "Visible?" reads "Yes" / "No" (GWToolbox's check and cross
//! icons). The window's place is Eden's (GWToolbox's first-use 300 × 250).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use std::cell::RefCell;

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::layout::frame_flags;
use super::strings::{StringState, plain_text};
use super::text::{self, LabelText, LayoutFlags};
use super::tree::input::{Swipe, Swipes};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::glide::RowScroll;
use super::widgets::label::Label;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// The content width (**OURS**).
pub const WIDTH: Unit = 480.0;
/// `atts_width`.
const ATTS_W: Unit = 80.0;
/// A row's height.
const ROW_H: Unit = 18.0;
/// The rows shown when opened (**OURS**).
const ROWS: u16 = 14;
/// `ItemSpacing` (**OURS**).
const GAP: Unit = 6.0;
/// The space under the caption (**OURS**).
const TOP_PAD: Unit = 6.0;
/// A button's width (**OURS**).
const BUTTON_W: Unit = 120.0;
/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 =
    style::CAPTION | style::BUTTON_AREA | super::window_styles::GWTB.style;
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [340.0, 140.0];
/// The cells' colour.
const TEXT: [u8; 4] = [0xff; 4];
/// A section heading's colour (**OURS**: the list's heading colour).
const HEADING: [u8; 4] = [0xff, 0xf5, 0xdf, 0xff];
/// Anchored at the client area's top-left.
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;
/// …and as wide as it.
const WIDE: u32 = TOP_LEFT | frame_flags::RIGHT;
/// Anchored at its top-right.
const TOP_RIGHT: u32 = frame_flags::RIGHT | frame_flags::TOP;

/// One window's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionRow {
    /// The window's name (`GetWindowNameID`).
    pub name: StringKey,
    /// `"Yes"` / `"No"`.
    pub visible: String,
    /// `"left / top"`.
    pub position: String,
    /// `"width / height"`.
    pub size: String,
}

/// The GUI positions' rows, sorted by name descending once every name has
/// landed (`reordered`).
#[derive(Debug, Default)]
struct PositionTable {
    rows: Vec<PositionRow>,
    order: RefCell<Option<Vec<usize>>>,
    scroll: RowScroll,
    generation: u32,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rows that fit"
)]
fn fit(h: Unit) -> usize {
    (h / ROW_H).floor().max(0.0) as usize
}

impl PositionTable {
    /// The greatest first row: the last page is full.
    fn last(&self, view: &FrameView<'_>) -> usize {
        self.rows.len().saturating_sub(fit(view.rect.h))
    }
}

impl Control for PositionTable {
    fn kind(&self) -> &'static str {
        "game_prefs_positions"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let name_w = r.w - ATTS_W * 3.0;
        if self.order.borrow().is_none() {
            let names: Option<Vec<String>> = self
                .rows
                .iter()
                .map(|row| match res.strings().get(row.name) {
                    StringState::Ready(t) => Some(plain_text(&t)),
                    _ => None,
                })
                .collect();
            if let Some(names) = names {
                let mut order: Vec<usize> = (0..self.rows.len()).collect();
                order.sort_by(|&a, &b| names.get(b).cmp(&names.get(a)));
                *self.order.borrow_mut() = Some(order);
            }
        }
        let order = self.order.borrow();
        let natural: Vec<usize> = (0..self.rows.len()).collect();
        let order = order.as_ref().unwrap_or(&natural);
        for (n, &i) in order
            .iter()
            .skip(self.scroll.first)
            .take(fit(r.h))
            .enumerate()
        {
            let Some(row) = self.rows.get(i) else {
                continue;
            };
            #[allow(clippy::cast_precision_loss, reason = "rows that fit")]
            let y = r.y + n as Unit * ROW_H;
            if let StringState::Ready(t) = res.strings().get(row.name) {
                let rect = Rect::new(r.x, y, name_w - 4.0, ROW_H);
                text::cell_text(out, res, view, t.rich(), &[], rect, TEXT, self.generation);
            }
            for (k, s) in [&row.visible, &row.position, &row.size]
                .into_iter()
                .enumerate()
            {
                #[allow(clippy::cast_precision_loss, reason = "three columns")]
                let x = r.x + name_w + ATTS_W * k as Unit;
                let rect = Rect::new(x, y, ATTS_W - 4.0, ROW_H);
                text::cell_text(
                    out,
                    res,
                    view,
                    &RichText::from_text(s),
                    &[],
                    rect,
                    TEXT,
                    self.generation,
                );
            }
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
    /// The title.
    pub title: &'a str,
    /// "Get current".
    pub get_current: &'a str,
    /// "In-Game Preferences", "GUI positions".
    pub sections: [&'a str; 2],
    /// "Value".
    pub value: &'a str,
    /// "Visible?", "Position", "Size".
    pub heads: [&'a str; 3],
}

/// The open window.
#[derive(Debug)]
pub struct GamePrefsWindow {
    /// The window frame.
    pub window: FrameId,
    get_current: FrameId,
    table: FrameId,
}

fn line(
    tree: &mut Tree,
    parent: FrameId,
    (r, anchor): (Rect, u32),
    s: &str,
    colour: Option<[u8; 4]>,
) -> FrameId {
    let mut l = Label::new(
        LabelText::Authored(RichText::from_text(s)),
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
    );
    l.set_colour(colour);
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(l)), anchor)
}

impl GamePrefsWindow {
    /// Opens it with `words` and the windows' rows.
    pub fn open(tree: &mut Tree, words: Words<'_>, rows: Vec<PositionRow>) -> Self {
        let bh = button::native_height(tree.scale());
        let y_sec1 = TOP_PAD + bh + GAP;
        let y_val = y_sec1 + ROW_H;
        let y_sec2 = y_val + ROW_H + GAP;
        let y_heads = y_sec2 + ROW_H;
        let y_table = y_heads + ROW_H;
        let table_h = ROW_H * Unit::from(ROWS);
        let content = [WIDTH, y_table + table_h + GAP];
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top_border + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(words.title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("game_prefs_window");
        // A GWToolbox window resizes both ways (`window_styles::GWTB`).
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [rect.w, y_table + ROW_H * 3.0 + top_border + bottom],
            "QolGamePreferences",
        );
        let b = Button::new(
            LabelText::Authored(RichText::from_text(words.get_current)),
            TextSource::Runtime,
            ButtonSkin::Standard,
        );
        let get_current = tree.add_anchored(
            window,
            FrameSpec::new(Rect::new(0.0, TOP_PAD, BUTTON_W, bh), Box::new(b)),
            TOP_LEFT,
        );
        let name_w = WIDTH - ATTS_W * 3.0;
        line(
            tree,
            window,
            (Rect::new(0.0, y_sec1, WIDTH, ROW_H), WIDE),
            words.sections[0],
            Some(HEADING),
        );
        // `Text(" ")`, `SameLine(avail - 80)`, `Text("Value")`.
        line(
            tree,
            window,
            (Rect::new(WIDTH - ATTS_W, y_val, ATTS_W, ROW_H), TOP_RIGHT),
            words.value,
            None,
        );
        line(
            tree,
            window,
            (Rect::new(0.0, y_sec2, WIDTH, ROW_H), WIDE),
            words.sections[1],
            Some(HEADING),
        );
        for (k, h) in words.heads.into_iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "three heads")]
            let x = name_w + ATTS_W * k as Unit;
            let at = (Rect::new(x, y_heads, ATTS_W, ROW_H), TOP_RIGHT);
            line(tree, window, at, h, None);
        }
        // The name column takes a wider window (`avail - atts_width * 3`).
        let table = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, y_table, WIDTH, table_h),
                Box::new(PositionTable {
                    rows,
                    ..PositionTable::default()
                }),
            ),
            WIDE | frame_flags::BOTTOM,
        );
        tree.set_wheel_catch(table, true);
        super::toolbox::place(tree, window, super::toolbox::key::GAME_PREFERENCES);
        Self {
            window,
            get_current,
            table,
        }
    }

    /// "Get current": the rows again, sorted again once their names land.
    pub fn set_rows(&self, tree: &mut Tree, rows: Vec<PositionRow>) {
        if let Some(t) = tree.control_mut::<PositionTable>(self.table) {
            t.rows = rows;
            *t.order.borrow_mut() = None;
            t.scroll.first = 0;
            t.generation = t.generation.wrapping_add(1);
        }
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// Whether `notify` is a "Get current" click.
    #[must_use]
    pub fn on_notify(&self, notify: Notify) -> bool {
        matches!(notify, Notify::Activated(id) if id == self.get_current)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::*;

    /// Dragged wider, the three columns' heads and "Value" stay at the right
    /// edge and the table (its name column) takes the width; dragged back,
    /// each is where it opened. Catches a head or the table staying at the
    /// opening width.
    #[test]
    fn the_name_column_takes_a_dragged_width() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let words = Words {
            title: "t",
            get_current: "g",
            sections: ["a", "b"],
            value: "v",
            heads: ["1", "2", "3"],
        };
        let w = GamePrefsWindow::open(&mut t, words, Vec::new());
        let rects = |t: &Tree| -> Vec<Rect> {
            let ids = t.children(w.window).to_vec();
            ids.iter().filter_map(|&id| t.rect(id)).collect()
        };
        let first = rects(&t);
        crate::game::toolbox::drag_grip(&mut t, w.window, [120.0, 0.0]);
        // Get current; the first section, "Value", the second section, the
        // three heads, the table: how far the left and the right edge move.
        let moves = [
            [0.0, 0.0],
            [0.0, 120.0],
            [120.0, 120.0],
            [0.0, 120.0],
            [120.0, 120.0],
            [120.0, 120.0],
            [120.0, 120.0],
            [0.0, 120.0],
        ];
        let wide = rects(&t);
        assert_eq!(wide.len(), moves.len());
        for ((a, b), m) in first.iter().zip(&wide).zip(moves) {
            assert!((b.x - a.x - m[0]).abs() < 0.01, "{a:?} {b:?}");
            assert!((b.right() - a.right() - m[1]).abs() < 0.01, "{a:?} {b:?}");
        }
        crate::game::toolbox::drag_grip(&mut t, w.window, [-120.0, 0.0]);
        for (a, b) in first.iter().zip(rects(&t)) {
            assert!((a.x - b.x).abs() < 0.01 && (a.w - b.w).abs() < 0.01);
        }
    }

    /// A finger's swipe scrolls the positions by rows, both ways, and the
    /// table glides on. Fails when `swipes` answers `No`.
    #[test]
    fn a_swipe_scrolls_the_positions() {
        use crate::game::test_support::swipe;
        let mut t = crate::game::test_support::tree([1280, 800]);
        let words = Words {
            title: "t",
            get_current: "g",
            sections: ["a", "b"],
            value: "v",
            heads: ["1", "2", "3"],
        };
        let row = |id| PositionRow {
            name: StringKey::Id(id),
            visible: String::new(),
            position: String::new(),
            size: String::new(),
        };
        let w = GamePrefsWindow::open(&mut t, words, (0..200).map(row).collect());
        let r = t.abs_rect(w.table).unwrap();
        let at = [r.x + r.w * 0.5, r.y + r.h * 0.5];
        let first = |t: &mut Tree| {
            let table = t.control_mut::<PositionTable>(w.table).unwrap();
            table.scroll.first
        };
        assert_eq!(swipe(&mut t, at, [0.0, -100.0]), []);
        assert_eq!(first(&mut t), 6, "100 units of rows 18 high");
        while t.next_tick().is_some() {
            t.advance(0.02);
        }
        assert!(first(&mut t) > 6, "it glides on");
        swipe(&mut t, at, [0.0, 700.0]);
        t.advance(0.02);
        assert_eq!((first(&mut t), t.next_tick()), (0, None));
    }
}
