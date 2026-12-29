//! The Titles page's rows: one row per listed title.
//!
//! A row holds a check box (the displayed title; [`CheckBox`]), the progress
//! bar (skin 6, [`StatBar`]), the tier name ([`Label`]) and, unless it is the
//! last, a line at opacity 0.5 under them (`pages::gap_line`).
//!
//! The row layout, the faction-entry pattern: unless first, 6 off the top; the
//! check at the left at its native size; the name at its native size beside
//! it; the bar across the rest under the name; then, unless last, 6 more and
//! the line. The row's height is the top gap, `max(check, name + bar)`, and the
//! bottom gap and line. The check's native size with no label: the default line
//! height square, plus the glyph's 18 and gap 4 across, at least 18 tall.
//!
//! **Not built**: the flag icons with texts `0x137b6`, `0x137b7`, `0x1380b`
//! (placed at `(name_w + 2, top)`, the rest of the width × `name_h + 2`), the
//! tip; the name gets the rest of the width rather than its measured width (it
//! is drawn left-aligned on one line either way). The rows scroll in a view
//! ([`ScrollView`]) inside the page's box border. The values are
//! `eden_client::titles`'.

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::pages::{self, ENTRY_BOTTOM_GAP, ENTRY_TOP_GAP, StatBar};
use crate::game::screens::char_select::text_height;
use crate::game::skills_window::parts::{BOX_BORDER, GAP_LINE, GAP_MARGINS};
use crate::game::strings::TextSlot;
use crate::game::text::{LabelText, LayoutFlags};
use crate::game::widgets::check_box::{CHECK_GAP, CHECK_SIZE, CheckBox};
use crate::game::widgets::label::Label;
use crate::game::widgets::scroll_bar;
use crate::game::widgets::scroll_view::ScrollView;
use crate::game::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, UiScale, Unit};

/// The bar's skin.
pub const BAR_SKIN: u8 = 6;

/// One row's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleRowView {
    /// The check box is checked.
    pub checked: bool,
    /// The check box is shown and enabled.
    pub display: bool,
    /// The bar's max.
    pub max: u32,
    /// The bar's value.
    pub curr: u32,
    /// The bar's text.
    pub progress: Option<StringKey>,
    /// The tier name.
    pub name: Option<StringKey>,
}

/// One row's frames.
#[derive(Clone, Copy, Debug)]
struct Row {
    frame: FrameId,
    check: FrameId,
    bar: FrameId,
    name: FrameId,
}

/// The rows in the page body.
#[derive(Debug)]
pub struct TitlesPage {
    body: FrameId,
    /// The list's view inside the body's border (made with the first
    /// rows): the rows scroll in it.
    view: Option<FrameId>,
    rows: Vec<Row>,
}

/// A row's own frame: draws the gap line `gap` units down.
#[derive(Debug, Default)]
struct RowFrame {
    gap: Option<Unit>,
}

impl crate::game::Control for RowFrame {
    fn kind(&self) -> &'static str {
        "title_row"
    }

    fn draw(
        &self,
        view: &crate::game::FrameView<'_>,
        out: &mut crate::game::DrawList,
        res: &mut crate::game::Resources,
    ) {
        if let Some(y) = self.gap {
            let r = view.rect;
            pages::gap_line(out, res, view, Rect::new(r.x, r.y + y, r.w, 0.0));
        }
    }

    fn event(
        &mut self,
        _: &crate::game::FrameView<'_>,
        _: crate::game::FrameEvent,
    ) -> Option<Notify> {
        None
    }
}

/// One row's measures.
struct RowMetrics {
    /// The check's native size.
    check: [Unit; 2],
    /// The name line's height.
    name_h: Unit,
    /// The bar's height.
    bar_h: Unit,
}

impl RowMetrics {
    fn new(scale: &UiScale) -> Self {
        let line = text_height(u32::MAX, scale);
        Self {
            check: [line + CHECK_SIZE + CHECK_GAP, line.max(CHECK_SIZE)],
            name_h: line,
            bar_h: pages::bar_h(scale),
        }
    }

    /// The row's height: the gap above unless `first`, the check or the
    /// name and bar, and the gap and line below unless `last`.
    fn height(&self, first: bool, last: bool) -> Unit {
        let top = if first { 0.0 } else { ENTRY_TOP_GAP };
        let bottom = if last {
            0.0
        } else {
            ENTRY_BOTTOM_GAP + GAP_MARGINS[0] + GAP_LINE + GAP_MARGINS[1]
        };
        top + self.check[1].max(self.name_h + self.bar_h) + bottom
    }
}

impl TitlesPage {
    /// An empty page over `body` (`HeroWindow::titles_body`).
    #[must_use]
    pub const fn new(body: FrameId) -> Self {
        Self {
            body,
            view: None,
            rows: Vec::new(),
        }
    }

    /// The scrolled view rows live in, made on first use.
    fn view(&mut self, tree: &mut Tree) -> FrameId {
        if let Some(view) = self.view {
            return view;
        }
        let view = tree.add(
            self.body,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        self.view = Some(view);
        view
    }

    /// The rows follow `views`, in order: rows are added or removed to the
    /// count, then set and laid out.
    pub fn sync(&mut self, tree: &mut Tree, views: &[TitleRowView]) {
        while self.rows.len() > views.len() {
            if let Some(r) = self.rows.pop() {
                tree.remove(r.frame);
            }
        }
        while self.rows.len() < views.len() {
            let row = self.add_row(tree);
            self.rows.push(row);
        }
        for (r, v) in self.rows.iter().zip(views) {
            if let Some(c) = tree.control_mut::<CheckBox>(r.check) {
                c.set_checked(v.checked);
            }
            tree.set_visible(r.check, v.display);
            tree.set_enabled(r.check, v.display);
            if let Some(b) = tree.control_mut::<StatBar>(r.bar) {
                b.set(v.max, v.curr, v.progress);
            }
            if let Some(key) = v.name
                && let Some(l) = tree.control_mut::<Label>(r.name)
            {
                l.set_key(key);
            }
            tree.set_visible(r.name, v.name.is_some());
        }
        self.layout(tree);
    }

    fn add_row(&mut self, tree: &mut Tree) -> Row {
        let zero = Rect::default();
        let view = self.view(tree);
        let frame = tree.add(view, FrameSpec::new(zero, Box::new(RowFrame::default())));
        tree.set_mouse_enabled(frame, false);
        let check = tree.add(
            frame,
            FrameSpec::new(
                zero,
                Box::new(CheckBox::new(RichText::default(), TextSource::None, false)),
            ),
        );
        tree.set_identity(check, Some(0), None);
        let bar = tree.add(
            frame,
            FrameSpec::new(zero, Box::new(StatBar::new(BAR_SKIN))),
        );
        tree.set_identity(bar, Some(2), None);
        tree.set_mouse_enabled(bar, false);
        let name = tree.add(
            frame,
            FrameSpec::new(
                zero,
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(StringKey::Id(0))),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE),
                )),
            ),
        );
        tree.set_identity(name, Some(3), None);
        tree.set_mouse_enabled(name, false);
        Row {
            frame,
            check,
            bar,
            name,
        }
    }

    /// The view over the whole body, the rows stacked from its top beside
    /// its bar; the content height is the rows'.
    pub fn layout(&self, tree: &mut Tree) {
        // The view sits inside the page's box border (`HeroWindow`'s
        // `PageView`).
        let page = tree.rect(self.body).unwrap_or_default();
        let [bl, bt, br, bb] = BOX_BORDER;
        let body = Rect::new(
            bl,
            bt,
            (page.w - bl - br).max(0.0),
            (page.h - bt - bb).max(0.0),
        );
        let m = RowMetrics::new(tree.scale());
        let w = (body.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP).max(0.0);
        let count = self.rows.len();
        let mut y = 0.0;
        for (i, r) in self.rows.iter().enumerate() {
            let (first, last) = (i == 0, i.saturating_add(1) == count);
            let h = m.height(first, last);
            tree.set_rect(r.frame, Rect::new(0.0, y, w, h));
            let top = if first { 0.0 } else { ENTRY_TOP_GAP };
            let [check_w, check_h] = m.check;
            let rest = (w - check_w).max(0.0);
            tree.set_rect(r.check, Rect::new(0.0, top, check_w, check_h));
            tree.set_rect(r.name, Rect::new(check_w, top, rest, m.name_h));
            tree.set_rect(r.bar, Rect::new(check_w, top + m.name_h, rest, m.bar_h));
            let gap = (!last).then_some(top + m.name_h + m.bar_h + ENTRY_BOTTOM_GAP);
            if let Some(f) = tree.control_mut::<RowFrame>(r.frame) {
                f.gap = gap;
            }
            y += h;
        }
        if let Some(view) = self.view {
            tree.set_rect(view, body);
            if let Some(v) = tree.control_mut::<ScrollView>(view) {
                v.set_content_height(y);
            }
        }
    }

    /// The row under the pointer (the row frame or one of its children) and its
    /// frame, the tip's owner.
    #[must_use]
    pub fn hovered_row(&self, tree: &Tree) -> Option<(usize, FrameId)> {
        let mut at = tree.hovered();
        while let Some(id) = at {
            if let Some(i) = self.rows.iter().position(|r| r.frame == id) {
                return Some((i, id));
            }
            at = tree.parent(id);
        }
        None
    }

    /// A row's check clicked: its index and the new state.
    #[must_use]
    pub fn clicked(&self, n: Notify) -> Option<(usize, bool)> {
        let (id, on) = match n {
            Notify::CheckedOn(id) => (id, true),
            Notify::CheckedOff(id) => (id, false),
            _ => return None,
        };
        self.rows
            .iter()
            .position(|r| r.check == id)
            .map(|i| (i, on))
    }
}
