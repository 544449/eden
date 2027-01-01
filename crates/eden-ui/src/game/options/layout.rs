//! Where the tabs, the pages and their rows go.

use super::super::list_edit::ListEditor;
use super::super::screens::char_select::text_height;
use super::super::widgets::button::BORDER_SUM;
use super::super::widgets::list_box::ListBox;
use super::super::widgets::scroll_bar;
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::slider::SLIDER_METRICS;
use super::super::widgets::tab::tab_cells;
use super::super::widgets::window_frame::client_border;
use super::super::{FrameId, Rect, Tree, Unit};
use super::pages::{EDEN_TAB, Row, SOUND_TAB, slider_ends};
use super::{
    BUTTON_ROW, BUTTON_WIDTH, Built, CHECK_ROW, COLOUR_ROW, CONTROL_MAX_WIDTH, CONTROL_ROW,
    FEATURE_GAP, FEATURE_LIST_W, LABEL_GAP, LABEL_WIDTH, MODULE_BOX, MODULE_COLUMN, NUMBER_WIDTH,
    OptionsWindow, PAGE_INSET, ROW_GAP, SEARCH_H, TAB_HEIGHT, TAB_STRIP_X, TEXT_ROW, WINDOW_STYLE,
    setting_help, values,
};

impl OptionsWindow {
    /// Lays the tabs, the pages and their rows for the window's size, the
    /// tree re-laid once at the end ([`Tree::batch_layout`]).
    pub fn relayout(&self, tree: &mut Tree) {
        tree.batch_layout(|tree| self.place_rows(tree));
    }

    /// [`Self::relayout`]'s rect sets.
    #[allow(clippy::too_many_lines, reason = "one window's layout")]
    pub(super) fn place_rows(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        self.laid.set(Some([frame.w, frame.h]));
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let client = Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        );
        let Some(&area) = tree.children(self.window).first() else {
            return;
        };
        set_rect(tree, area, client);
        // The search field's band, then the tab rows (**OURS**).
        let field_w = (client.w - 2.0 * TAB_STRIP_X).max(0.0);
        let field_h = super::super::widgets::edit_box::native_height(tree.scale()).min(SEARCH_H);
        let field = Rect::new(TAB_STRIP_X, (SEARCH_H - field_h) / 2.0, field_w, field_h);
        set_rect(tree, self.find.field, field);
        let strip = Rect::new(
            TAB_STRIP_X,
            SEARCH_H,
            (client.w - TAB_STRIP_X).max(0.0),
            TAB_HEIGHT.min(client.h),
        );
        let cells = tab_cells(strip, self.tabs.len(), self.tab_widths.as_deref());
        for (&tab, cell) in self.tabs.iter().zip(cells) {
            set_rect(tree, tab, cell);
        }
        // The Eden tab's sections: a second strip by the same rule, right
        // under the first, wrapped to a third when their native widths do
        // not fit one (**OURS**).
        let breaks: Vec<bool> = self.categories.iter().map(|s| s.starts_line()).collect();
        let lines = strip_lines(
            self.category_widths.as_deref(),
            self.category_tabs.len(),
            strip.w,
            &breaks,
        );
        let mut first = 0_usize;
        let mut line_y = SEARCH_H + TAB_HEIGHT;
        for &count in &lines {
            let line = Rect::new(strip.x, line_y, strip.w, strip.h);
            let widths = self
                .category_widths
                .as_deref()
                .and_then(|w| w.get(first..first.saturating_add(count)));
            let cells = tab_cells(line, count, widths);
            for (&tab, cell) in self.category_tabs.iter().skip(first).zip(cells) {
                set_rect(tree, tab, cell);
            }
            first = first.saturating_add(count);
            line_y += TAB_HEIGHT;
        }
        #[allow(clippy::cast_precision_loss, reason = "one or two strips")]
        let strips: Unit = if self.active == EDEN_TAB {
            1.0 + lines.len() as Unit
        } else {
            1.0
        };
        let tabs_h = SEARCH_H + strips * TAB_HEIGHT;
        // The version lines take a band under the page.
        #[allow(clippy::cast_precision_loss, reason = "a handful of lines")]
        let version_h = TEXT_ROW * self.version.len() as Unit;
        let page = Rect::new(
            PAGE_INSET,
            tabs_h + PAGE_INSET,
            (client.w - 2.0 * PAGE_INSET).max(0.0),
            (client.h - tabs_h - 2.0 * PAGE_INSET - version_h).max(0.0),
        );
        let mut line_y = page.y + page.h;
        for &line in &self.version {
            set_rect(tree, line, Rect::new(PAGE_INSET, line_y, page.w, TEXT_ROW));
            line_y += TEXT_ROW;
        }
        // Under the Eden tab the section's feature list
        // stands at the page's left and the page takes the rest.
        let list_w = feature_width(self.feature_need, page.w);
        let nest_page = nest_rect(page, list_w);
        for &list in &self.feature_lists {
            let rect = Rect::new(page.x, page.y, list_w, page.h);
            set_rect(tree, list, rect);
            // The picked entry scrolled
            // into view at once (on a pick, and when Options opens on it),
            // not at the next advance (a shot has none).
            if let Some(l) = tree.control_mut::<ListBox>(list) {
                l.fit(rect);
            }
        }
        set_rect(tree, self.find.results, page);
        self.layout_results(tree);
        for (i, &view) in self.views.iter().enumerate() {
            // Only the page shown is laid; a page is laid when it is shown
            // ([`Self::show`]).
            if !tree.visible(view) {
                continue;
            }
            let page = if i >= EDEN_TAB { nest_page } else { page };
            let width = page_width(page.w);
            set_rect(tree, view, page);
            let measured = self
                .rows
                .iter()
                .enumerate()
                .filter(|(_, b)| b.page == i)
                .map(|(k, b)| (b, self.heights.get(k).copied().unwrap_or(0.0)));
            // One value column per page, its widest value.
            let value_w = self
                .rows
                .iter()
                .zip(&self.value_widths)
                .filter(|(b, _)| b.page == i)
                .fold(0.0, |w, (_, &v)| Unit::max(w, v));
            let mut height = layout_page(tree, measured, width, value_w, &self.lists);
            // The Control page's pane takes the rest of the page, and the
            // content reaches its last button when the page is shorter (the
            // window at its minimum).
            if let Some((tab, pane)) = self.keys.as_ref()
                && *tab == i
            {
                let rest = (page.h - height).max(0.0);
                height = pane
                    .layout(tree, Rect::new(0.0, height, width, rest))
                    .max(page.h);
            }
            if let Some(v) = tree.control_mut::<ScrollView>(view) {
                v.set_content_height(height);
            }
        }
    }
}

/// Sets `id`'s rect when it changed.
pub(super) fn set_rect(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

/// GWToolbox's columns for `n` boxes on a page `width` wide
/// (`ToolboxSettings.cpp` 356, 364): `floor(width / 170)` columns (at least
/// one), `ceil(n / columns)` boxes in each, filled top to bottom.
#[must_use]
pub fn module_columns(n: usize, width: Unit) -> (usize, usize) {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a page width over a column width: a few columns"
    )]
    let columns = ((width / MODULE_COLUMN).floor().max(1.0) as usize).min(n.max(1));
    (columns, n.div_ceil(columns))
}

/// The feature list's width on a page `page_w` wide: what its widest entry
/// `need`s, at least [`FEATURE_LIST_W`] and at most half the page (the
/// settings keep the other half). **OURS**, as the list.
pub(super) fn feature_width(need: Option<Unit>, page_w: Unit) -> Unit {
    let most = (page_w * 0.5).max(FEATURE_LIST_W);
    need.unwrap_or(FEATURE_LIST_W).clamp(FEATURE_LIST_W, most)
}

/// The rows' width on a page `page_w` wide (the scroll bar beside them).
/// The Eden tab's page inside `page`, right of the feature
/// list `list_w` wide.
pub(super) fn nest_rect(page: Rect, list_w: Unit) -> Rect {
    let taken = list_w + FEATURE_GAP;
    Rect::new(page.x + taken, page.y, (page.w - taken).max(0.0), page.h)
}

/// How many of `n` tabs go on each line of a strip `avail`
/// wide: one line while their native `widths` fit it (or are not known
/// yet), else as many per line as fit, at least one. When
/// they wrap, a tab whose `breaks` entry is set starts a line
/// ([`nest::Section::starts_line`]).
fn strip_lines(widths: Option<&[Unit]>, n: usize, avail: Unit, breaks: &[bool]) -> Vec<usize> {
    let Some(widths) = widths.filter(|w| w.len() == n) else {
        return vec![n];
    };
    if widths.iter().sum::<Unit>() <= avail {
        return vec![n];
    }
    let mut lines = Vec::new();
    let (mut count, mut used) = (0_usize, 0.0);
    for (i, &w) in widths.iter().enumerate() {
        let forced = breaks.get(i).copied().unwrap_or(false);
        if count > 0 && (forced || used + w > avail) {
            lines.push(count);
            (count, used) = (0, 0.0);
        }
        count = count.saturating_add(1);
        used += w;
    }
    if count > 0 || lines.is_empty() {
        lines.push(count);
    }
    lines
}

pub(super) fn page_width(page_w: Unit) -> Unit {
    (page_w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP).max(0.0)
}

/// One row of the Sound page from `y`, as the client sets it: a slider the
/// page's width under its label, half a text line between rows, "Reset All"
/// centred right under the speakers' line; returns the next row's `y`. The
/// value at the right end of the label's line is Eden's.
fn place_sound_row(
    tree: &mut Tree,
    built: &Built,
    text_h: Unit,
    mut y: Unit,
    width: Unit,
    value_w: Unit,
) -> Unit {
    let line = text_height(u32::MAX, tree.scale());
    let gap = line * 0.5;
    let text_h = line.max(text_h);
    let mut set = |id: Option<FrameId>, r: Rect| {
        if let Some(id) = id {
            set_rect(tree, id, r);
        }
    };
    match built.row {
        Row::Slider { .. } => {
            // The client leaves a check box's room above the quality.
            if slider_ends(built.row).is_some() {
                y += CHECK_ROW + gap;
            }
            let value_x = (width - value_w).max(0.0);
            let label_w = (value_x - values::VALUE_GAP).max(0.0);
            set(built.label, Rect::new(0.0, y, label_w, text_h));
            set(built.value, Rect::new(value_x, y, value_w, text_h));
            y += text_h;
            if let Some([left, right]) = built.ends {
                let half = width * 0.5;
                set(Some(left), Rect::new(0.0, y, half, line));
                set(Some(right), Rect::new(half, y, half, line));
                y += line;
            }
            let h = SLIDER_METRICS[1];
            set(built.control, Rect::new(0.0, y, width, h));
            y + h + gap
        }
        Row::Button { .. } => {
            let w = (text_h + BORDER_SUM[0]).min(width);
            let h = line + BORDER_SUM[1];
            set(built.control, Rect::new((width - w) * 0.5, y, w, h));
            y + h
        }
        Row::Note(_) => {
            set(built.label, Rect::new(0.0, y, width, text_h));
            y + text_h
        }
        _ => {
            let h = CHECK_ROW.max(text_h);
            set(built.label.or(built.control), Rect::new(0.0, y, width, h));
            y + h + gap
        }
    }
}

/// Stacks a page's rows from the top at `width`, each at least its measured
/// text height; returns the content height. A slider with a value label
/// leaves `value_w` and a gap for it at its right.
#[allow(clippy::too_many_lines, reason = "one arm per row kind")]
pub(super) fn layout_page<'a>(
    tree: &mut Tree,
    rows: impl Iterator<Item = (&'a Built, Unit)>,
    width: Unit,
    value_w: Unit,
    lists: &[ListEditor],
) -> Unit {
    let control_x = LABEL_WIDTH + LABEL_GAP;
    let control_w = (width - control_x).clamp(0.0, CONTROL_MAX_WIDTH);
    let mut y = 0.0;
    let mut rows = rows.peekable();
    while let Some((built, text_h)) = rows.next() {
        if built.page == SOUND_TAB {
            y = place_sound_row(tree, built, text_h, y, width, value_w);
            continue;
        }
        // The features' boxes: GWToolbox's columns, filled top to bottom.
        let module_box = |b: &Built| matches!(b.row, Row::Check { name, .. } if name == MODULE_BOX);
        if module_box(built) {
            let mut run = vec![(built, text_h)];
            while let Some(next) = rows.next_if(|(b, _)| module_box(b)) {
                run.push(next);
            }
            let (_, per_column) = module_columns(run.len(), width);
            let row_h = run.iter().fold(CHECK_ROW, |h, &(_, t)| h.max(t));
            #[allow(clippy::cast_precision_loss, reason = "a few boxes")]
            for (i, (b, _)) in run.iter().enumerate() {
                let (column, line) = (
                    i.checked_div(per_column).unwrap_or(0),
                    i.checked_rem(per_column).unwrap_or(i),
                );
                let at = Rect::new(
                    column as Unit * MODULE_COLUMN,
                    y + line as Unit * (row_h + ROW_GAP),
                    MODULE_COLUMN,
                    row_h,
                );
                if let Some(id) = b.control {
                    set_rect(tree, id, at);
                }
            }
            #[allow(clippy::cast_precision_loss, reason = "a few boxes")]
            let lines = per_column as Unit;
            y += lines * (row_h + ROW_GAP);
            continue;
        }
        // A row the host hid (`OptionsWindow::set_rows_shown`): no height.
        let mut frames = [built.label, built.control, built.value]
            .into_iter()
            .flatten()
            .peekable();
        if !matches!(built.row, Row::Status(_))
            && frames.peek().is_some()
            && frames.all(|id| !tree.visible(id))
        {
            continue;
        }
        let h = match built.row {
            Row::Header(_) | Row::Note(_) => {
                let h = TEXT_ROW.max(text_h);
                if let Some(id) = built.label {
                    set_rect(tree, id, Rect::new(0.0, y, width, h));
                }
                h
            }
            Row::Check { .. } => {
                let h = CHECK_ROW.max(text_h);
                if let Some(id) = built.control {
                    set_rect(tree, id, Rect::new(0.0, y, width, h));
                }
                h
            }
            Row::Drop { .. }
            | Row::Slider { .. }
            | Row::Number { .. }
            | Row::Colour { .. }
            | Row::Quality
            | Row::Gamma => {
                let control_h = match built.row {
                    Row::Colour { .. } => COLOUR_ROW,
                    _ => CONTROL_ROW,
                };
                let h = control_h.max(text_h);
                if let Some(id) = built.label {
                    set_rect(tree, id, Rect::new(0.0, y, LABEL_WIDTH, h));
                }
                let w = match (built.value, built.row) {
                    (Some(_), _) => (width - control_x - values::VALUE_GAP - value_w)
                        .clamp(0.0, CONTROL_MAX_WIDTH),
                    // A number field, not the row's width.
                    (None, Row::Number { .. }) => control_w.min(NUMBER_WIDTH),
                    (None, _) => control_w,
                };
                if let Some(id) = built.control {
                    set_rect(tree, id, Rect::new(control_x, y, w, control_h));
                }
                if let Some(id) = built.value {
                    let x = control_x + w + values::VALUE_GAP;
                    set_rect(tree, id, Rect::new(x, y, value_w, CONTROL_ROW));
                }
                h
            }
            // `text_h` is the label's one-line width here: the button grows
            // to it and its label margins, up to the page's width.
            Row::Button { .. } => {
                if let Some(id) = built.control {
                    let w = BUTTON_WIDTH
                        .max(text_h + BORDER_SUM[0])
                        .min(width.max(BUTTON_WIDTH));
                    set_rect(tree, id, Rect::new(0.0, y, w, BUTTON_ROW));
                }
                BUTTON_ROW
            }
            // A line the page's width while shown (taller when its text
            // wraps), else nothing.
            Row::Status(_) => match built.label {
                Some(id) if tree.visible(id) => {
                    let h = TEXT_ROW.max(text_h);
                    set_rect(tree, id, Rect::new(0.0, y, width, h));
                    h
                }
                _ => 0.0,
            },
            // A line of text the page's width.
            Row::Remainder { .. } => {
                if let Some(id) = built.value {
                    set_rect(tree, id, Rect::new(0.0, y, width, TEXT_ROW));
                }
                TEXT_ROW
            }
            // The heading, then the editor at its height.
            Row::List { .. } => {
                let head = TEXT_ROW.max(text_h);
                if let Some(id) = built.label {
                    set_rect(tree, id, Rect::new(0.0, y, width, head));
                }
                let editor = built
                    .control
                    .and_then(|c| lists.iter().find(|e| e.frame() == c));
                let body = editor.map_or(0.0, |e| e.layout(tree, width));
                if let Some(id) = built.control {
                    set_rect(tree, id, Rect::new(0.0, y + head, width, body));
                }
                head + body
            }
            // The line, then the field and lines.
            Row::SettingCommands { .. } => {
                let head = TEXT_ROW.max(text_h);
                if let Some(id) = built.label {
                    set_rect(tree, id, Rect::new(0.0, y, width, head));
                }
                let body = built.control.map_or(0.0, |c| {
                    setting_help::layout(tree, c, width, CONTROL_ROW, TEXT_ROW)
                });
                if let Some(id) = built.control {
                    set_rect(tree, id, Rect::new(0.0, y + head, width, body));
                }
                head + body
            }
            // `OptionsWindow::relayout` gives the pane the rest of the page;
            // the window list was built as check rows.
            Row::Keys
            | Row::Windows
            | Row::Titles
            | Row::Bonds
            | Row::Modules
            | Row::ToolboxWindow { .. } => {
                continue;
            }
        };
        let colour = |b: &Built| matches!(b.row, Row::Colour { .. });
        let together = colour(built) && rows.peek().is_some_and(|(next, _)| colour(next));
        y += if together { h } else { h + ROW_GAP };
    }
    y
}
