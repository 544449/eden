//! GWToolbox's Skill List window
//! (`Windows/SkillListingWindow.cpp` `Draw`, `upstream/dev`): the heads
//! "#", "Name", "Attr", "Prof", "Type"; the Search box (a skill's name,
//! lowercase, contains the term); one row per skill — its id, its icon, its
//! name, its attribute, profession acronym and type numbers and a Wiki
//! button; then "Export to JSON". A Wiki or Export click is the host's
//! (`SkillListWindow::take_wiki`, [`SkillListWindow::on_notify`]).
//!
//! Built from the client's parts: the captioned window, labels, the Win32
//! edit box, standard buttons, and the client's skill icon (the bar's
//! The skill image frame quad: [`draw_skill_icon`]). The client has no
//! multi-column list, so `SkillTable` composes the rows from client text
//! and icons, drawing only those that fit and scrolling by the wheel (as
//! GWToolbox's `ImGuiListClipper`); a row's "Wiki" is drawn as a link in the
//! client's anchor colour.
//!
//! The name's hover tooltip (GWToolbox's `GWWDescription`) is not drawn; the
//! "Export HD skill icons as DDS" button is not built (it writes the client's
//! art to disk). The window's place is Eden's (GWToolbox's first-use 300 × 250,
//! centred, shows two rows).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use std::cell::RefCell;

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::layout::frame_flags;
use super::skillbar::slot::draw_skill_icon;
use super::strings::{StringState, plain_text};
use super::text::{self, LabelText, LayoutFlags};
use super::tree::input::{Swipe, Swipes};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::edit_box::EditBox;
use super::widgets::glide::RowScroll;
use super::widgets::label::Label;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// `tiny_text_width`.
const TINY: Unit = 50.0;
/// `long_text_width`.
const LONG: Unit = 200.0;
/// `icon_size`.
const ICON: Unit = 20.0;
/// `row_height`: the icon plus `ItemSpacing.y` (4).
pub const ROW_H: Unit = ICON + 4.0;
/// The columns' left edges: #, icon, Name, Attr, Prof, Type, Wiki
/// (`SameLine(offset += …)`).
const COLUMNS: [Unit; 7] = [
    0.0,
    TINY,
    TINY * 2.0,
    TINY * 2.0 + LONG,
    TINY * 3.0 + LONG,
    TINY * 4.0 + LONG,
    TINY * 5.0 + LONG,
];
/// The content width: the columns and the Wiki link.
pub const WIDTH: Unit = TINY * 6.0 + LONG + 20.0;
/// The rows shown when opened.
const ROWS: u16 = 16;
/// An edit box's height.
const EDIT_H: Unit = 20.0;
/// A button's width.
const BUTTON_W: Unit = 150.0;
/// `ItemSpacing`.
const GAP: Unit = 6.0;
/// The space under the caption.
const TOP_PAD: Unit = 6.0;
/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left.
const ORIGIN: [Unit; 2] = [240.0, 100.0];
/// The cells' colour (`ImGuiCol_Text`).
const TEXT: [u8; 4] = [0xff; 4];
/// The Wiki link's colour (the client's anchor blue).
const LINK: [u8; 4] = [0x80, 0xb0, 0xff, 0xff];
/// Anchored at the client area's top-left.
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;

/// One skill's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillRow {
    /// The skill id (`#`).
    pub id: u32,
    /// Its icon's file id.
    pub icon: Option<u32>,
    /// The icon's border cell (0 normal, 1 elite).
    pub border: u32,
    /// Its name.
    pub name: StringKey,
    /// `attribute`.
    pub attribute: u32,
    /// `GetProfessionAcronym`: the acronym's string.
    pub profession: StringKey,
    /// `type`.
    pub kind: u32,
}

/// The rows: those whose name holds the search term, from the first shown.
#[derive(Debug, Default)]
struct SkillTable {
    rows: Vec<SkillRow>,
    /// The search term, lowercase (empty: every row).
    search: String,
    /// Its first row counts the visible ones.
    scroll: RowScroll,
    /// The rows the last draw kept (indices into `rows`), for a click.
    visible: RefCell<Vec<usize>>,
    /// The rows' names as the search reads them (plain, lowercase), each from
    /// when it landed, and the strings' epoch they are of (its language).
    names: RefCell<(u32, Vec<Option<String>>)>,
    /// A row's Wiki was clicked: its skill id.
    wiki: Option<u32>,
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

impl SkillTable {
    /// The greatest first row: the last page is full.
    fn last(&self, view: &FrameView<'_>) -> usize {
        self.visible.borrow().len().saturating_sub(fit(view.rect.h))
    }
}

impl Control for SkillTable {
    fn kind(&self) -> &'static str {
        "skill_list_table"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let mut visible = self.visible.borrow_mut();
        visible.clear();
        let (epoch, names) = &mut *self.names.borrow_mut();
        if *epoch != res.strings().epoch() {
            *epoch = res.strings().epoch();
            names.clear();
        }
        names.resize(self.rows.len(), None);
        for (i, (row, name)) in self.rows.iter().zip(names).enumerate() {
            if !self.search.is_empty() {
                if name.is_none()
                    && let StringState::Ready(t) = res.strings().get(row.name)
                {
                    *name = Some(plain_text(&t).to_lowercase());
                }
                if !name.as_ref().is_some_and(|n| n.contains(&self.search)) {
                    continue;
                }
            }
            visible.push(i);
        }
        let shown = visible.iter().skip(self.scroll.first).take(fit(r.h));
        for (n, &i) in shown.enumerate() {
            let Some(row) = self.rows.get(i) else {
                continue;
            };
            #[allow(clippy::cast_precision_loss, reason = "rows that fit")]
            let y = r.y + n as Unit * ROW_H;
            let cell = |c: usize| {
                let x = COLUMNS.get(c).copied().unwrap_or_default();
                Rect::new(r.x + x, y, TINY, ICON)
            };
            let plain = |out: &mut DrawList, res: &mut Resources, c: usize, s: &str, colour| {
                text::cell_text(
                    out,
                    res,
                    view,
                    &RichText::from_text(s),
                    &[],
                    cell(c),
                    colour,
                    self.generation,
                );
            };
            plain(out, res, 0, &row.id.to_string(), TEXT);
            draw_skill_icon(
                row.icon,
                row.border,
                Rect::new(r.x + COLUMNS[1], y, ICON, ICON),
                [0xff; 4],
                out,
                res,
                view.scale,
            );
            if let StringState::Ready(t) = res.strings().get(row.name) {
                let name = Rect::new(r.x + COLUMNS[2], y, LONG - 4.0, ICON);
                text::cell_text(out, res, view, t.rich(), &[], name, TEXT, self.generation);
            }
            plain(out, res, 3, &row.attribute.to_string(), TEXT);
            if let StringState::Ready(t) = res.strings().get(row.profession) {
                text::cell_text(
                    out,
                    res,
                    view,
                    t.rich(),
                    &[],
                    cell(4),
                    TEXT,
                    self.generation,
                );
            }
            plain(out, res, 5, &row.kind.to_string(), TEXT);
            plain(out, res, 6, "Wiki", LINK);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press([x, y]) = ev else {
            return None;
        };
        if !(COLUMNS[6]..COLUMNS[6] + TINY).contains(&x) {
            return None;
        }
        let n = fit(y + ROW_H).checked_sub(1)?;
        if n >= fit(view.rect.h) {
            return None;
        }
        let i = *self
            .visible
            .borrow()
            .get(self.scroll.first.saturating_add(n))?;
        self.wiki = Some(self.rows.get(i)?.id);
        Some(Notify::Activated(view.id))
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
    /// "#", "Name", "Attr", "Prof", "Type".
    pub heads: [&'a str; 5],
    /// "Search".
    pub search: &'a str,
    /// "Export to JSON".
    pub export: &'a str,
}

/// What a click on the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillListAction {
    /// A row's Wiki: the skill id.
    Wiki(u32),
    /// "Export to JSON".
    Export,
}

/// The open window.
#[derive(Debug)]
pub struct SkillListWindow {
    /// The window frame.
    pub window: FrameId,
    search: FrameId,
    table: FrameId,
    export: FrameId,
}

fn authored(s: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(s))
}

fn label(tree: &mut Tree, parent: FrameId, r: Rect, s: &str) -> FrameId {
    let l = Label::new(
        authored(s),
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
    );
    tree.add_anchored(parent, FrameSpec::new(r, Box::new(l)), TOP_LEFT)
}

impl SkillListWindow {
    /// Opens it with `words` and every skill's row.
    pub fn open(tree: &mut Tree, words: Words<'_>, rows: Vec<SkillRow>) -> Self {
        let bh = button::native_height(tree.scale());
        let head_y = TOP_PAD;
        let search_y = head_y + ROW_H + GAP;
        let table_y = search_y + EDIT_H + GAP;
        let table_h = ROW_H * Unit::from(ROWS);
        let export_y = table_y + table_h + GAP;
        let content = [WIDTH, export_y + bh + GAP];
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
        .named("skill_list_window");
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [
                content[0] + left + right,
                content[1] - table_h + ROW_H * 3.0 + top_border + bottom,
            ],
            "QolSkillList",
        );
        // `Text("#")` at 0, then `SameLine(offset += tiny + tiny)` "Name" …
        let heads = [
            0.0,
            TINY * 2.0,
            TINY * 2.0 + LONG,
            TINY * 3.0 + LONG,
            TINY * 4.0 + LONG,
        ];
        // Each head as wide as its column (the last to the table's edge).
        let ends = heads.iter().skip(1).copied().chain([WIDTH]);
        for ((x, end), h) in heads.into_iter().zip(ends).zip(words.heads) {
            label(tree, window, Rect::new(x, head_y, end - x, ROW_H), h);
        }
        let mut e = EditBox::new();
        e.set_max_char_count(15);
        let search = tree.add_anchored(
            window,
            FrameSpec::new(Rect::new(0.0, search_y, LONG, EDIT_H), Box::new(e)),
            TOP_LEFT,
        );
        label(
            tree,
            window,
            Rect::new(LONG + GAP, search_y, 100.0, EDIT_H),
            words.search,
        );
        let table = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, table_y, WIDTH, table_h),
                Box::new(SkillTable {
                    rows,
                    ..SkillTable::default()
                }),
            ),
            TOP_LEFT | frame_flags::RIGHT | frame_flags::BOTTOM,
        );
        tree.set_wheel_catch(table, true);
        let b = Button::new(
            authored(words.export),
            TextSource::Runtime,
            ButtonSkin::Standard,
        );
        let export = tree.add_anchored(
            window,
            FrameSpec::new(Rect::new(0.0, export_y, BUTTON_W, bh), Box::new(b)),
            frame_flags::LEFT | frame_flags::BOTTOM,
        );
        super::toolbox::place(tree, window, super::toolbox::key::SKILL_LIST);
        Self {
            window,
            search,
            table,
            export,
        }
    }

    /// The rows' icons again: `icon` answers a skill's file.
    pub fn set_icons(&self, tree: &mut Tree, icon: impl Fn(u32) -> Option<u32>) {
        if let Some(t) = tree.control_mut::<SkillTable>(self.table) {
            for row in &mut t.rows {
                row.icon = icon(row.id);
            }
        }
    }

    /// The Search box's term into the table (`ToLower`); call each frame.
    pub fn sync_search(&self, tree: &mut Tree) {
        let term = tree
            .control_mut::<EditBox>(self.search)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()).to_lowercase());
        if let Some(t) = tree.control_mut::<SkillTable>(self.table)
            && t.search != term
        {
            t.search = term;
            t.scroll.first = 0;
            t.generation = t.generation.wrapping_add(1);
        }
    }

    /// The skill row under the pointer and its rect (absolute), for its skill
    /// tip (the skills window's; GWToolbox's `SkillListingWindow` draws its own
    /// tooltip: here the client's tip in its place).
    pub fn hovered_skill(&self, tree: &mut Tree) -> Option<(u32, Rect)> {
        if tree.hovered()? != self.table {
            return None;
        }
        let [_, pointer_y] = tree.pointer()?;
        let area = tree.abs_rect(self.table)?;
        let line = fit(pointer_y - area.y + ROW_H).checked_sub(1)?;
        if line >= fit(area.h) {
            return None;
        }
        let table = tree.control_mut::<SkillTable>(self.table)?;
        let row = *table
            .visible
            .borrow()
            .get(table.scroll.first.saturating_add(line))?;
        let id = table.rows.get(row)?.id;
        #[allow(clippy::cast_precision_loss, reason = "rows that fit")]
        let top = area.y + line as Unit * ROW_H;
        Some((id, Rect::new(area.x, top, area.w, ROW_H)))
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// A tree notify on the window; `None` when it is not the window's.
    pub fn on_notify(&self, tree: &mut Tree, notify: Notify) -> Option<Option<SkillListAction>> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        if id == self.export {
            return Some(Some(SkillListAction::Export));
        }
        if id == self.table {
            let wiki = tree
                .control_mut::<SkillTable>(self.table)
                .and_then(|t| t.wiki.take());
            return Some(wiki.map(SkillListAction::Wiki));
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
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::game::GameInput;

    fn words() -> Words<'static> {
        Words {
            title: "Skill List",
            heads: ["#", "Name", "Attr", "Prof", "Type"],
            search: "Search",
            export: "Export",
        }
    }

    fn row(id: u32) -> SkillRow {
        SkillRow {
            id,
            icon: None,
            border: 0,
            name: StringKey::Id(id),
            attribute: 0,
            profession: StringKey::Id(1),
            kind: 0,
        }
    }

    /// The row under the pointer is the drawn one at the wheel's offset, its
    /// tip owner that row's line; off the table, none.
    ///
    /// Fails when the offset is ignored.
    #[test]
    fn the_hovered_row_is_the_drawn_one() {
        let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
        let rows = (1..=20).map(row).collect();
        let w = SkillListWindow::open(&mut tree, words(), rows);
        if let Some(t) = tree.control_mut::<SkillTable>(w.table) {
            // As the last draw kept them: every row, scrolled by 3.
            *t.visible.borrow_mut() = (0..20).collect();
            t.scroll.first = 3;
        }
        let area = tree.abs_rect(w.table).unwrap();
        let at = [area.x + 40.0, area.y + ROW_H * 1.5];
        tree.input(GameInput::PointerMoved(at));
        let (id, rect) = w.hovered_skill(&mut tree).expect("a row");
        assert_eq!(id, 5, "line 1 at offset 3: the fifth skill");
        assert!((rect.y - (area.y + ROW_H)).abs() < 0.5);
        tree.input(GameInput::PointerMoved([1.0, 1.0]));
        assert_eq!(w.hovered_skill(&mut tree), None);
    }

    /// The search finds a name once it lands, still when the strings have let
    /// it go unasked, and by its new text after a language switch.
    ///
    /// Fails when the names are kept over a language switch.
    #[test]
    fn the_search_reads_the_names_of_the_language_shown() {
        use crate::game::test_support;
        use eden_client::ui_strings::{Landed, UiText};
        let mut res = test_support::resources();
        test_support::insert_ascii_faces(&mut res);
        let mut tree = test_support::tree([1280, 800]);
        let row = |id| SkillRow {
            profession: StringKey::Id(99),
            ..row(id)
        };
        let w = SkillListWindow::open(&mut tree, words(), vec![row(1), row(2)]);
        let search = |tree: &mut Tree, term: &str| {
            let table = tree.control_mut::<SkillTable>(w.table).unwrap();
            term.clone_into(&mut table.search);
        };
        let found = |tree: &mut Tree, res: &mut Resources| {
            let _ = tree.frame(res);
            let table = tree.control_mut::<SkillTable>(w.table).unwrap();
            table.visible.borrow().clone()
        };
        let land = |res: &mut Resources, id, name: &str| {
            let (key, epoch) = (StringKey::Id(id), res.strings().epoch());
            let _ = res.strings().get(key);
            res.strings().land(Landed {
                key,
                epoch,
                result: Ok(std::sync::Arc::new(UiText::from_rich(RichText::from_text(
                    name,
                )))),
            });
        };
        search(&mut tree, "fire");
        assert_eq!(found(&mut tree, &mut res), [0_usize; 0], "none has landed");
        land(&mut res, 1, "Healing Breeze");
        land(&mut res, 2, "Fire Storm");
        assert_eq!(found(&mut tree, &mut res), [1]);
        for _ in 0..3 {
            res.strings().end_frame(20.0);
        }
        search(&mut tree, "breeze");
        assert_eq!(found(&mut tree, &mut res), [0], "without asking again");
        res.strings().invalidate_all(7);
        assert_eq!(found(&mut tree, &mut res), [0_usize; 0], "asked for again");
        land(&mut res, 1, "Heilende Brise");
        search(&mut tree, "brise");
        assert_eq!(found(&mut tree, &mut res), [0]);
    }

    /// Each head ends inside the window's content: the last ("Type") at the
    /// table's edge, not a long column past it. **Fails if** a head keeps the
    /// long column's width.
    #[test]
    fn the_heads_end_inside_the_window() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let w = SkillListWindow::open(&mut tree, words(), Vec::new());
        let [left, _, right, _] = client_border(WINDOW_STYLE);
        let win = tree.rect(w.window).unwrap();
        for c in tree.children(w.window).to_vec() {
            let r = tree.rect(c).unwrap();
            assert!(
                r.right() <= win.w - right + 0.01,
                "{r:?} in {win:?} ({left})"
            );
        }
    }

    /// A finger's swipe that begins on a row's "Wiki" scrolls and opens
    /// nothing; a tap opens the page of the row then under it.
    /// Fails when `swipes` answers `No`.
    #[test]
    fn a_swipe_scrolls_and_a_tap_opens_the_wiki() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let w = SkillListWindow::open(&mut t, words(), (0..200).map(row).collect());
        let table = t.control_mut::<SkillTable>(w.table).unwrap();
        *table.visible.borrow_mut() = (0..200).collect();
        let r = t.abs_rect(w.table).unwrap();
        let at = [r.x + COLUMNS[6] + 4.0, r.y + ROW_H * 0.5];
        let swipe = crate::game::test_support::swipe;
        assert_eq!(swipe(&mut t, at, [0.0, -ROW_H * 4.0]), []);
        // A touch stops the glide; the next is a tap.
        assert_eq!(swipe(&mut t, at, [0.0, 0.0]), []);
        let table = t.control_mut::<SkillTable>(w.table).unwrap();
        let first = table.scroll.first;
        assert!(first >= 4 && table.wiki.is_none(), "{first}");
        assert_eq!(swipe(&mut t, at, [0.0, 0.0]), [Notify::Activated(w.table)]);
        let table = t.control_mut::<SkillTable>(w.table).unwrap();
        assert_eq!(table.wiki, u32::try_from(first).ok());
    }
}
