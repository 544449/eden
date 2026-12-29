//! GWToolbox's Travel window (`Windows/TravelWindow.cpp`
//! `Draw` 681–761, `origin/dev` `090f4ef59`): an outpost search ("Travel
//! To..."), the district list, and the destination buttons in two columns.
//! A click on a destination or a search result asks the host for that
//! travel ([`TravelAction::Travel`]); the host checks and sends
//! (`eden_client::qol::travel`).
//!
//! **OURS**: GWToolbox's "Travel To..." is a searchable combo; here it is a
//! search box over up to [`RESULT_ROWS`] result buttons (the host fills
//! them, [`TravelWindow::set_results`]). The window's place is Eden's
//! (GWToolbox's first-use width 300, centred).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::form::Form;
use super::layout::frame_flags;
use super::strings::TextSlot;
use super::text::LabelText;
use super::tree::spec::Nonclient;
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::drop_list::{self, DropList, DropListPopup};
use super::widgets::edit_box::EditBox;
use super::widgets::window_frame::{Window, client_border, style};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The first-use width (**OURS**: GWToolbox's
/// `SetNextWindowSize(ImVec2(300, 0))` is too narrow for "Kamadan, Jewel of
/// Istan" on one line in a column of the client's font).
pub const WIDTH: Unit = 380.0;
/// The search result buttons shown at most (**OURS**).
pub const RESULT_ROWS: usize = 8;
/// The gap between rows and columns (the shared form's).
const GAP: Unit = super::form::ROW_GAP;
///Button rows step by their drawn
/// bodies (`super::form::BUTTON_STACK_GAP`).
const BUTTON_GAP: Unit = super::form::BUTTON_STACK_GAP;
/// The space above the search box, under the caption (**OURS**).
const TOP_PAD: Unit = 8.0;
/// A captioned, closable window, resizable both ways.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The least content width (**OURS**).
const MIN_W: Unit = 240.0;
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [420.0, 160.0];
/// The window's identity (the census's name).
pub const IDENTITY: &str = "QolTravel";

/// What a notify on the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TravelAction {
    /// Travel to this map id in the chosen district.
    Travel(u32),
    /// The district list changed (or opened, closed): nothing to send.
    District,
    /// Zaishen button `k` (`show_zaishen_buttons`, `Draw`
    /// 714–730): Bounty, Mission, Vanquish, Combat, which GWToolbox sends
    /// as `/tp zb`, `zm`, `zv`, `zc` ([`ZAISHEN_WORDS`]).
    Zaishen(usize),
}

/// The Zaishen buttons' `/tp` words, in their order.
pub const ZAISHEN_WORDS: [&str; 4] = ["zb", "zm", "zv", "zc"];

/// The open window.
#[derive(Debug)]
pub struct TravelWindow {
    /// The window frame.
    pub window: FrameId,
    /// The search box.
    pub search: FrameId,
    /// The district list.
    pub district: FrameId,
    /// The result buttons and the map id each shows (`None`: hidden).
    results: Vec<(FrameId, Option<u32>)>,
    /// The destination buttons and their map ids.
    destinations: Vec<(FrameId, u32)>,
    /// The Zaishen buttons (none while the switch is off).
    zaishen: Vec<FrameId>,
    /// The destinations' top and a row's height.
    grid: [Unit; 2],
    /// The destinations' and Zaishen rows' height.
    grid_h: Unit,
}

impl TravelWindow {
    /// Opens it: `title`, the search box's hint, the district list's labels
    /// (the first selected), the destinations as (map id, name), and
    /// the Zaishen buttons' labels when they show.
    #[allow(clippy::too_many_lines, reason = "one window's parts, in order")]
    pub fn open(
        tree: &mut Tree,
        title: &str,
        hint: StringKey,
        districts: Vec<LabelText>,
        (destinations, zaishen): (&[(u32, StringKey)], Option<[StringKey; 4]>),
    ) -> Self {
        // The search box, the district list and the
        // buttons are form rows (`super::form`).
        let form = Form::at(tree.scale());
        let bh = form.row_h;
        let half = (WIDTH - GAP) * 0.5;
        // The Zaishen buttons start a row after the destinations, two a row.
        let zaishen_cells = zaishen.map_or(0, |z| z.len());
        let rows = destinations
            .len()
            .div_ceil(2)
            .saturating_add(zaishen_cells.div_ceil(2));
        let grid_h = rows_height(rows, bh);
        // The search box and the district list step
        // as the buttons do, by their drawn bodies.
        let step = bh + BUTTON_GAP;
        let top = TOP_PAD + 2.0 * step;
        // The height follows the shown results
        // (GWToolbox's auto height, `ImVec2(300, 0)`), none at first.
        let content = [WIDTH, top + grid_h];
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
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
        .named("travel_window");
        let window = super::widgets::window_frame::add_window(
            tree,
            rect,
            Box::new(chrome),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, top_border),
                super::window_styles::WindowKind::Toolbox,
                [MIN_W + left + right, content[1] + top_border + bottom],
            ),
            None,
            IDENTITY,
        );
        // The search box shows the hint while empty (the combo's preview
        // text, "Travel To...").
        let mut edit = EditBox::new();
        edit.set_prompt(Some(hint));
        let search = tree.add_anchored(
            window,
            FrameSpec::new(form.edit(form.row(0.0, TOP_PAD, WIDTH)), Box::new(edit)),
            WIDE,
        );
        let district = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(0.0, TOP_PAD + step, WIDTH),
                Box::new(DropList::new(districts, TextSource::Runtime, 0)),
            ),
            WIDE,
        );
        let destinations: Vec<(FrameId, u32)> = destinations
            .iter()
            .enumerate()
            .map(|(i, &(mission, name))| {
                // Two columns, left then right (GWToolbox's `render_idx % 2`).
                let right_col = i % 2 == 1;
                let x = if right_col { half + GAP } else { 0.0 };
                let y = top + row_y(i >> 1, bh);
                let id = add_button(tree, window, Rect::new(x, y, half, bh), name);
                (id, mission)
            })
            .collect();
        let first = destinations.len().div_ceil(2).saturating_mul(2);
        let zaishen = zaishen
            .iter()
            .flatten()
            .enumerate()
            .map(|(k, &name)| {
                let i = first.saturating_add(k);
                let x = if i % 2 == 1 { half + GAP } else { 0.0 };
                add_button(
                    tree,
                    window,
                    Rect::new(x, top + row_y(i >> 1, bh), half, bh),
                    name,
                )
            })
            .collect();
        let results_top = top + grid_h + BUTTON_GAP;
        let results = (0..RESULT_ROWS)
            .map(|row| {
                let r = Rect::new(0.0, results_top + row_y(row, bh), WIDTH, bh);
                let id = add_button(tree, window, r, StringKey::Id(0));
                // A result spans the window's width.
                tree.set_position(
                    id,
                    super::layout::FramePosition::from_rect(r, [WIDTH, content[1]], WIDE),
                );
                tree.set_visible(id, false);
                (id, None)
            })
            .collect();
        let out = Self {
            window,
            search,
            district,
            results,
            destinations,
            zaishen,
            grid: [top, bh],
            grid_h,
        };
        // After the children: they anchor against the first size.
        super::toolbox::place(tree, window, super::toolbox::key::TRAVEL);
        out.relayout(tree);
        out
    }

    /// The destinations' two columns split the window's width
    /// (the box, the list and the results follow by their anchors). Call
    /// each frame; it moves only on a change.
    pub fn relayout(&self, tree: &mut Tree) {
        let Some(r) = tree.rect(self.window) else {
            return;
        };
        let [left, top_border, right, _] = client_border(WINDOW_STYLE);
        let w = (r.w - left - right).max(0.0);
        let half = ((w - GAP) * 0.5).max(0.0);
        let [top, bh] = self.grid;
        let size = tree.content_size(self.window);
        let first = self.destinations.len().div_ceil(2).saturating_mul(2);
        let cells = self
            .destinations
            .iter()
            .map(|&(id, _)| id)
            .enumerate()
            .chain(
                self.zaishen
                    .iter()
                    .enumerate()
                    .map(|(k, &id)| (first.saturating_add(k), id)),
            );
        for (i, id) in cells {
            let x = if i % 2 == 1 { half + GAP } else { 0.0 };
            let at = Rect::new(x, top + row_y(i >> 1, bh), half, bh);
            // An anchored frame is placed by its position (a rect would be
            // re-resolved away): the new cell against the content size.
            let want = Rect::new(left + at.x, top_border + at.y, at.w, at.h);
            if tree.rect(id) != Some(want) {
                tree.set_position(
                    id,
                    super::layout::FramePosition::from_rect(at, size, ANCHOR),
                );
            }
        }
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// The search box's text.
    pub fn search(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.search)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// Puts `units` in the search box (a shot's invented search).
    pub fn set_search(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.search) {
            let _ = e.set_text(units);
        }
    }

    /// The district list's selected row.
    pub fn district(&self, tree: &mut Tree) -> usize {
        tree.control_mut::<DropList>(self.district)
            .map_or(0, |d| d.selected())
    }

    /// Shows `found` ((map id, name), at most [`RESULT_ROWS`]) as the
    /// result buttons; the rest hide.
    pub fn set_results(&mut self, tree: &mut Tree, found: &[(u32, StringKey)]) {
        let before = self.results().len();
        for (i, (id, shown)) in self.results.iter_mut().enumerate() {
            let next = found.get(i).copied();
            *shown = next.map(|(mission, _)| mission);
            if let Some((_, name)) = next
                && let Some(b) = tree.control_mut::<Button>(*id)
            {
                b.set_label_key(name);
            }
            tree.set_visible(*id, next.is_some());
        }
        let n = self.results().len();
        if n != before {
            self.fit_height(tree, n);
        }
    }

    /// The window's height (and least height) to its
    /// destinations and `n` shown results.
    fn fit_height(&self, tree: &mut Tree, n: usize) {
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let [top, bh] = self.grid;
        let results = if n == 0 {
            0.0
        } else {
            BUTTON_GAP + rows_height(n, bh)
        };
        let h = top_border + top + self.grid_h + results + bottom;
        tree.set_min_size(self.window, [MIN_W + left + right, h]);
        if let Some(r) = tree.rect(self.window) {
            tree.set_window_rect(self.window, Rect::new(r.x, r.y, r.w, h));
        }
    }

    /// The map ids the result buttons show, in order.
    #[must_use]
    pub fn results(&self) -> Vec<u32> {
        self.results.iter().filter_map(|&(_, m)| m).collect()
    }

    /// The destination buttons and their map ids.
    #[must_use]
    pub fn destinations(&self) -> &[(FrameId, u32)] {
        &self.destinations
    }

    /// The Zaishen buttons, in [`ZAISHEN_WORDS`]' order (empty
    /// while the switch is off).
    #[must_use]
    pub fn zaishen(&self) -> &[FrameId] {
        &self.zaishen
    }

    /// The result button in row `i`.
    #[must_use]
    pub fn result_button(&self, i: usize) -> Option<FrameId> {
        self.results.get(i).map(|&(id, _)| id)
    }

    /// A tree notify: a destination or result click is a travel; the
    /// district list opens, picks and closes (`drop_list::route`). `None`
    /// when the notify is not the window's.
    pub fn on_notify(&self, tree: &mut Tree, notify: Notify) -> Option<TravelAction> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        let ours = id == self.district
            || tree
                .control_mut::<DropListPopup>(id)
                .is_some_and(|p| p.owner() == self.district);
        if ours {
            let _ = drop_list::route(tree, notify);
            return Some(TravelAction::District);
        }
        if let Some(k) = self.zaishen.iter().position(|&b| b == id) {
            return Some(TravelAction::Zaishen(k));
        }
        self.destinations
            .iter()
            .find(|&&(b, _)| b == id)
            .map(|&(_, m)| m)
            .or_else(|| {
                self.results
                    .iter()
                    .find(|&&(b, _)| b == id)
                    .and_then(|&(_, m)| m)
            })
            .map(TravelAction::Travel)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        if tree.key_focus() == Some(self.search) {
            tree.set_key_focus(None);
        }
        tree.remove(self.window);
    }
}

/// `n` rows of buttons with their gaps.
#[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
fn rows_height(n: usize, bh: Unit) -> Unit {
    if n == 0 {
        0.0
    } else {
        n as Unit * (bh + BUTTON_GAP) - BUTTON_GAP
    }
}

/// Row `i`'s top.
#[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
fn row_y(i: usize, bh: Unit) -> Unit {
    i as Unit * (bh + BUTTON_GAP)
}

/// A standard button labelled with `name`.
fn add_button(tree: &mut Tree, parent: FrameId, r: Rect, name: StringKey) -> FrameId {
    let b = Button::new(
        LabelText::Client(TextSlot::new(name)),
        TextSource::Runtime,
        ButtonSkin::Standard,
    );
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(b)), ANCHOR)
}

/// The children keep the client area's top-left.
const ANCHOR: u32 = frame_flags::LEFT | frame_flags::TOP;
/// Widened with the window.
const WIDE: u32 = ANCHOR | frame_flags::RIGHT;

#[cfg(test)]
mod tests {
    use super::{RESULT_ROWS, TravelAction, TravelWindow};
    use crate::game::text::LabelText;
    use crate::game::{Notify, Tree};
    use eden_client::ui_art::RichText;
    use eden_client::ui_strings::StringKey;

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1280, 800])
    }

    /// The window over three destinations.
    fn open_with(
        t: &mut Tree,
        districts: &[&str],
        zaishen: Option<[StringKey; 4]>,
    ) -> TravelWindow {
        let districts = districts
            .iter()
            .map(|d| LabelText::Authored(RichText::from_text(d)))
            .collect();
        let maps = [
            (138, StringKey::Id(1)),
            (474, StringKey::Id(2)),
            (449, StringKey::Id(3)),
        ];
        TravelWindow::open(t, "Travel", StringKey::Id(5), districts, (&maps, zaishen))
    }

    fn open(t: &mut Tree) -> TravelWindow {
        open_with(t, &["Current District", "International"], None)
    }

    /// With the switch on, the four Zaishen buttons follow the
    /// destinations (a new row, two a row) and each click is its button's
    /// `/tp` word; with it off there are none. Fails when `on_notify` leaves
    /// out the Zaishen buttons.
    #[test]
    fn the_zaishen_buttons_follow_the_destinations() {
        let mut t = tree();
        let labels = [10, 11, 12, 13].map(StringKey::Id);
        let w = open_with(&mut t, &["D"], Some(labels));
        assert_eq!(w.zaishen().len(), 4);
        let last_dest = t.rect(w.destinations()[2].0).expect("placed");
        let bounty = t.rect(w.zaishen()[0]).expect("placed");
        let mission = t.rect(w.zaishen()[1]).expect("placed");
        assert!(bounty.y > last_dest.y, "a new row");
        assert!((bounty.x - last_dest.x).abs() < 1e-3, "the left column");
        assert!((mission.y - bounty.y).abs() < 1e-3 && mission.x > bounty.x);
        for (k, &b) in w.zaishen().iter().enumerate() {
            assert_eq!(
                w.on_notify(&mut t, Notify::Activated(b)),
                Some(TravelAction::Zaishen(k))
            );
        }
        assert_eq!(super::ZAISHEN_WORDS, ["zb", "zm", "zv", "zc"]);
        let off = open(&mut t);
        assert!(off.zaishen().is_empty(), "the Zaishen buttons are off");
    }

    /// A destination click is that map's travel; results show only what the
    /// host found and a click on one is its travel; a click elsewhere is not
    /// the window's.
    ///
    /// Fails when `on_notify` ignores the results.
    #[test]
    fn a_destination_or_a_result_click_is_its_travel() {
        let mut t = tree();
        let mut w = open(&mut t);
        let (b, m) = w.destinations()[1];
        assert_eq!(
            w.on_notify(&mut t, Notify::Activated(b)),
            Some(TravelAction::Travel(m))
        );
        assert_eq!(m, 474);
        assert_eq!(w.results(), [0_u32; 0]);
        w.set_results(&mut t, &[(857, StringKey::Id(9)), (624, StringKey::Id(8))]);
        assert_eq!(w.results(), [857, 624]);
        let first = w.result_button(0).expect("row 0");
        assert_eq!(
            w.on_notify(&mut t, Notify::Activated(first)),
            Some(TravelAction::Travel(857))
        );
        let hidden = w.result_button(RESULT_ROWS - 1).expect("last row");
        assert_eq!(
            w.on_notify(&mut t, Notify::Activated(hidden)),
            None,
            "hidden: nothing"
        );
        assert_eq!(w.on_notify(&mut t, Notify::Activated(w.window)), None);
        assert_eq!(w.district(&mut t), 0, "Current District first");
        w.close(&mut t);
    }

    /// The search box, the district list and the
    /// buttons are form rows that agree; the window ends under the last
    /// destination row and grows by a result row per shown result, then
    /// shrinks back. Fails when `fit_height` is not called.
    #[test]
    fn its_rows_are_form_rows_and_its_height_follows_the_results() {
        let mut t = tree();
        let mut w = open(&mut t);
        assert_eq!(
            crate::game::form::row_mismatches(&t, w.window),
            Vec::<String>::new()
        );
        // A child's rect is the window's own; the window's height is its
        // bottom in those terms.
        let bottom = |t: &Tree, id| t.rect(id).map_or(0.0, |r| r.bottom());
        let win = w.window;
        let height = |t: &Tree| t.rect(win).map_or(0.0, |r| r.h);
        let empty = height(&t);
        let last = bottom(&t, w.destinations()[2].0);
        assert!(empty > last && empty - last < 40.0, "{empty} {last}");
        w.set_results(&mut t, &[(138, StringKey::Id(1)), (474, StringKey::Id(2))]);
        let two = height(&t);
        let result = bottom(&t, w.result_button(1).expect("a result"));
        assert!(two > result && two - result < 40.0, "{two} {result}");
        w.set_results(&mut t, &[]);
        assert!((height(&t) - empty).abs() < 1e-3);
    }

    ///Stacked destination rows'
    /// drawn bodies are the form gap apart (not the 15 units their rects'
    /// clear rows added), and a click on a body still reaches its own
    /// button. Fails with the shared form gap between the rects.
    #[test]
    fn button_rows_are_a_gap_apart_as_drawn() {
        let mut t = tree();
        let w = open(&mut t);
        let first = t.abs_rect(w.destinations()[0].0).expect("placed");
        let next = t.abs_rect(w.destinations()[2].0).expect("placed");
        let (a, b) = (
            crate::game::toolbox::button_body(first),
            crate::game::toolbox::button_body(next),
        );
        assert!((b.y - a.bottom() - super::GAP).abs() < 1e-3, "{a:?} {b:?}");
        for (id, r) in [(w.destinations()[0].0, a), (w.destinations()[2].0, b)] {
            let at = [r.x + 4.0, r.y + 1.0];
            assert_eq!(t.hit_path(at).last(), Some(&id), "{at:?}");
        }
    }
}

/// The Travel window is sized by its grips; the box, the list
/// and the results widen, the destinations' two columns split the width.
#[cfg(test)]
mod resize_tests {
    #![allow(clippy::unwrap_used)]

    use super::TravelWindow;
    use crate::game::text::LabelText;
    use eden_client::ui_art::RichText;
    use eden_client::ui_strings::StringKey;

    /// Fails without `relayout` (the right column stays put).
    #[test]
    fn its_grip_widens_it_and_the_columns_follow() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let w = TravelWindow::open(
            &mut t,
            "Travel",
            StringKey::Id(5),
            vec![LabelText::Authored(RichText::from_text("D"))],
            (&[(1, StringKey::Id(1)), (2, StringKey::Id(2))], None),
        );
        let (left, right) = (w.destinations[0].0, w.destinations[1].0);
        let (l0, r0, s0) = (
            t.rect(left).unwrap(),
            t.rect(right).unwrap(),
            t.rect(w.search).unwrap(),
        );
        let win = t.rect(w.window).unwrap();
        let corner = [win.x + win.w - 2.0, win.y + win.h - 2.0];
        let to = [corner[0] + 100.0, corner[1]];
        crate::game::test_support::drag(&mut t, corner, to);
        w.relayout(&mut t);
        assert!((t.rect(w.search).unwrap().w - s0.w - 100.0).abs() < 1e-3);
        assert!((t.rect(left).unwrap().w - l0.w - 50.0).abs() < 1e-3);
        assert!((t.rect(right).unwrap().x - r0.x - 50.0).abs() < 1e-3);
    }
}
