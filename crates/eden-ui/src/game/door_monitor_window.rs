//! GWToolbox's Door Monitor window
//! (`Windows/DoorMonitorWindow.cpp` `Draw`, `upstream/dev`): the heads
//! "Door ID", "First Load", "First Open", "First Close", "Last Open", "Last
//! Close", "Current State" at 100-unit columns, then one row per door: its
//! six cells and a button naming its state (`"Open (16)"`), which cycles the
//! door ([`DoorMonitorWindow::on_notify`] → the host).
//!
//! Built from the client's parts: the captioned window, labels, standard
//! buttons and the client's view control ([`ScrollView`]) for the rows. A row's
//! cells are client text drawn in one frame (the client has no table); the
//! rows are built again when the doors change.
//!
//! **OURS**: the window's place is Eden's (GWToolbox's first-use 512 × 256,
//! centred).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use eden_client::ui_art::RichText;

use super::layout::frame_flags;
use super::text::{self, LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// `colWidth`.
pub const COLUMN_W: Unit = 100.0;
/// The content width: seven columns.
pub const WIDTH: Unit = COLUMN_W * 7.0;
/// The rows shown when opened (**OURS**).
const ROWS: u16 = 10;
/// The gap between rows.
const GAP: Unit = 4.0;
/// The space under the caption (**OURS**).
const TOP_PAD: Unit = 6.0;
/// The heads' row height.
const HEAD_H: Unit = 20.0;
/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 =
    style::CAPTION | style::BUTTON_AREA | super::window_styles::GWTB.style;
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [300.0, 160.0];
/// The cells' colour (`ImGuiCol_Text`).
const TEXT: [u8; 4] = [0xff; 4];
/// Anchored at the client area's top-left.
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;

/// A row's six cells, one per column of the width given.
#[derive(Debug)]
struct Cells(Vec<RichText>, Unit);

impl Control for Cells {
    fn kind(&self) -> &'static str {
        "door_monitor_cells"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        for (i, c) in self.0.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "six columns")]
            let rect = Rect::new(r.x + self.1 * i as Unit, r.y, self.1 - 4.0, r.h);
            text::cell_text(out, res, view, c, &[], rect, TEXT, 0);
        }
    }
}

/// One door's row: its object id, its six cells and its button's label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoorRow {
    /// `object_id`.
    pub object: u32,
    /// Door ID, First Load, First Open, First Close, Last Open, Last Close.
    pub cells: [String; 6],
    /// `"Open (16)"`.
    pub state: String,
}

/// The open window.
#[derive(Debug)]
pub struct DoorMonitorWindow {
    /// The window frame.
    pub window: FrameId,
    list: FrameId,
    /// Each row's frames and its door.
    rows: Vec<(FrameId, FrameId, u32)>,
    shown: Vec<DoorRow>,
    row_h: Unit,
    /// A column's width: [`COLUMN_W`], narrower where seven of them do
    /// not fit on the screen.
    col_w: Unit,
}

impl DoorMonitorWindow {
    /// Opens it with `title` and the seven heads.
    pub fn open(tree: &mut Tree, title: &str, heads: [&str; 7]) -> Self {
        let bh = button::native_height(tree.scale());
        let list_top = TOP_PAD + HEAD_H + GAP;
        let list_h = Unit::from(ROWS) * (bh + GAP);
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        // **OURS**: the columns narrow to the screen (a large interface size
        // on a small screen), as the window cannot be wider than its room
        // (the screen less the safe padding).
        let free_w = (super::toolbox::screen_room(tree.scale()).w - left - right).max(0.0);
        let col_w = COLUMN_W.min((free_w / 7.0).floor());
        let width = col_w * 7.0;
        let content = [width, list_top + list_h];
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top_border + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("door_monitor_window");
        // A GWToolbox window resizes both ways (`window_styles::GWTB`).
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [rect.w, list_top + (bh + GAP) * 2.0 + top_border + bottom],
            "QolDoorMonitor",
        );
        for (i, h) in heads.into_iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "seven heads")]
            let x = col_w * i as Unit;
            let l = Label::new(
                LabelText::Authored(RichText::from_text(h)),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            );
            tree.add_anchored(
                window,
                FrameSpec::new(Rect::new(x, TOP_PAD, col_w, HEAD_H), Box::new(l)),
                TOP_LEFT,
            );
        }
        let list = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, list_top, width, list_h),
                Box::new(ScrollView::new(0.0)),
            ),
            TOP_LEFT | frame_flags::BOTTOM,
        );
        tree.set_wheel_catch(list, true);
        super::toolbox::place(tree, window, super::toolbox::key::DOOR_MONITOR);
        Self {
            window,
            list,
            rows: Vec::new(),
            shown: Vec::new(),
            row_h: bh,
            col_w,
        }
    }

    /// The doors' rows; the frames are built again only when they change.
    pub fn set_rows(&mut self, tree: &mut Tree, rows: Vec<DoorRow>) {
        if rows == self.shown {
            return;
        }
        for (cells, button, _) in self.rows.drain(..) {
            tree.remove(cells);
            tree.remove(button);
        }
        let (bh, col_w) = (self.row_h, self.col_w);
        for (i, row) in rows.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a map's doors")]
            let y = i as Unit * (bh + GAP);
            let text = row.cells.iter().map(|c| RichText::from_text(c)).collect();
            let c = tree.add_anchored(
                self.list,
                FrameSpec::new(
                    Rect::new(0.0, y, col_w * 6.0, bh),
                    Box::new(Cells(text, col_w)),
                ),
                TOP_LEFT,
            );
            let b = Button::new(
                LabelText::Authored(RichText::from_text(&row.state)),
                TextSource::Runtime,
                ButtonSkin::Standard,
            );
            let b = tree.add_anchored(
                self.list,
                FrameSpec::new(Rect::new(col_w * 6.0, y, col_w - 4.0, bh), Box::new(b)),
                TOP_LEFT,
            );
            self.rows.push((c, b, row.object));
        }
        #[allow(clippy::cast_precision_loss, reason = "a map's doors")]
        let content = rows.len() as Unit * (bh + GAP);
        let rect = tree.rect(self.list);
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(content);
            if let Some(r) = rect {
                v.fit(r);
            }
        }
        self.shown = rows;
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// A row's button: its door's object id; `None` when the notify is not
    /// the window's.
    #[must_use]
    pub fn on_notify(&self, notify: Notify) -> Option<u32> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        self.rows.iter().find(|r| r.1 == id).map(|r| r.2)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::game::scale::{ScaleInputs, UiScale, UiScaleLevel};

    /// At a large interface size on 1280x800 the seven columns narrow so the
    /// window, its heads and a row's button fit on the screen; at the normal
    /// size they keep GWToolbox's width. **Fails if** the columns keep
    /// [`COLUMN_W`] past the screen.
    #[test]
    fn the_columns_fit_on_the_screen() {
        let heads = ["Door ID", "A", "B", "C", "D", "E", "Current State"];
        let row = DoorRow {
            object: 1,
            cells: Default::default(),
            state: "Open (16)".into(),
        };
        for (level, narrowed) in [(UiScaleLevel::Normal, false), (UiScaleLevel::Level3, true)] {
            // The game font's heights per size step.
            let heights = crate::game::test_support::stepped_heights();
            let mut tree = Tree::new(UiScale::new(
                ScaleInputs::desktop(level),
                &heights,
                [1280, 800],
            ));
            let mut w = DoorMonitorWindow::open(&mut tree, "Door Monitor", heads);
            w.set_rows(&mut tree, vec![row.clone()]);
            let screen = tree.scale().screen[0];
            let win = tree.abs_rect(w.window).unwrap();
            assert!(win.w <= screen + 0.01, "{level:?}: {win:?} on {screen}");
            assert_eq!(w.col_w < COLUMN_W, narrowed, "{level:?}");
            let button = tree.abs_rect(w.rows[0].1).unwrap();
            assert!(button.right() <= win.right() + 0.01, "{button:?} {win:?}");
        }
    }
}
