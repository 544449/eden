//! The three columns: where each frame goes.

use super::super::skills_window::parts::header_h;
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::window_frame::client_border;
use super::super::{FrameId, Rect, Resources, Tree, Unit};
use super::tiles::{TILE_TOP, TileGrid};
use super::{
    ARROW_W, ArmoryWindow, DOLL_MIN_W, DOLL_W, DYE_ROW_W, DYE_SLOTS, GAP, LABEL_ROW, LEFT_MIN_W,
    LEFT_W, LINE, RIGHT_MIN_W, RIGHT_W, SWATCH, SWATCH_GAP, WINDOW_STYLE, section_shown,
};

/// A guessed sub-tree's indent.
const INDENT: Unit = 14.0;

/// "Use same colour"'s narrowest beside the profession and Reset; narrower,
/// it takes its own row (**OURS**).
const CHECK_MIN_W: Unit = 160.0;

/// The search box's narrowest between the campaign list and "Show labels";
/// narrower, it takes its own row (**OURS**).
const SEARCH_MIN_W: Unit = 120.0;

/// The section caption's width, the "None" button's, Reset's.
const CAPTION_W: Unit = 110.0;

pub(super) const NONE_W: Unit = 60.0;

const RESET_W: Unit = 70.0;

/// The profession label's and the drop list's width; "Show labels"' width.
const PROFESSION_W: Unit = 130.0;

const CAMPAIGN_W: Unit = 120.0;

const LABELS_W: Unit = 120.0;

/// The search hint's inset in the edit box (its text's, the edit).
const SEARCH_HINT_INSET: Unit = 4.0;

/// The columns' widths `[sections, doll, appearance]` in a client width
/// `w` (**OURS**): the appearance column is fixed; the doll takes the rest
/// up to [`DOLL_W`], and past it the sections and the doll share the extra.
fn column_widths(w: Unit) -> [Unit; 3] {
    // A window narrower than the three columns at their least
    // (a Level4 window clamped to the screen) shrinks the sections and the
    // appearance columns in proportion, the doll at its least, so nothing
    // runs past the window (**OURS**, as the columns themselves).
    // The sections re-flow first (to [`LEFT_MIN_W`]), then the appearance
    // column gives way (to [`RIGHT_MIN_W`], it scrolls), then the doll (to
    // nothing), then the sections again (a screen-clamped window below
    // [`MIN_SIZE`]).
    let least = LEFT_W + DOLL_MIN_W + RIGHT_W + 2.0 * GAP;
    if w < least {
        let room = (w - 2.0 * GAP).max(0.0);
        let left = (room - DOLL_MIN_W - RIGHT_W).clamp(LEFT_MIN_W, LEFT_W);
        let right = (room - left - DOLL_MIN_W)
            .clamp(RIGHT_MIN_W, RIGHT_W)
            .min(room);
        let centre = (room - left - right).clamp(0.0, DOLL_MIN_W);
        let left = (room - right - centre).clamp(0.0, LEFT_W);
        return [left, centre, right];
    }
    let extra = (w - LEFT_W - DOLL_W - RIGHT_W - 2.0 * GAP).max(0.0);
    let left = LEFT_W + (extra * 0.5).floor();
    let centre = (w - left - RIGHT_W - 2.0 * GAP).max(0.0);
    [left, centre, RIGHT_W]
}

/// A row's height: [`LINE`], or the default face's line when
/// that is taller (Small keeps Normal's glyphs in smaller units).
fn text_line(tree: &Tree) -> Unit {
    LINE.max(super::super::screens::char_select::text_height(
        u32::MAX,
        tree.scale(),
    ))
}

/// A row's `=> [R]` after its four swatches at `(x, y)`, the row `row`
/// high; returns the right edge.
fn place_mix(tree: &mut Tree, [arrow, result]: [FrameId; 2], x: Unit, y: Unit, row: Unit) -> Unit {
    #[allow(clippy::cast_precision_loss, reason = "four")]
    let at = x + DYE_SLOTS as Unit * (SWATCH + SWATCH_GAP);
    tree.set_rect(arrow, Rect::new(at, y, ARROW_W, row));
    let r = Rect::new(at + ARROW_W, y + (row - SWATCH) * 0.5, SWATCH, SWATCH);
    tree.set_rect(result, r);
    r.x + r.w
}

/// Where a dye row starts in a column at `left`, `w` wide: beside its caption,
/// or under it (`dy` one row down) when both do not fit.
fn dye_row_at(left: Unit, w: Unit, row: Unit) -> (Unit, Unit) {
    if w >= CAPTION_W + DYE_ROW_W {
        (left + CAPTION_W, 0.0)
    } else {
        (left, row)
    }
}

/// Swatch `i` of a row at `(x, y)`, the row `row` high.
pub(super) fn swatch_rect(x: Unit, y: Unit, i: usize, row: Unit) -> Rect {
    #[allow(clippy::cast_precision_loss, reason = "four")]
    let dx = i as Unit * (SWATCH + SWATCH_GAP);
    Rect::new(x + dx, y + (row - SWATCH) * 0.5, SWATCH, SWATCH)
}

/// Lays a scroll view's content out over `size` and sets its height.
/// The content excludes the bar and its gap while the bar shows (the view's
/// size: the bar 16 wide on the right, 4 from the content, hidden while the
/// content fits; no gap reserved then).
fn fill_scroll(
    tree: &mut Tree,
    view: FrameId,
    [w, h]: [Unit; 2],
    place: impl Fn(&mut Tree, Unit) -> Unit,
) {
    let mut content = place(tree, w);
    if content > h + super::super::widgets::scroll_bar::HIDE_SLACK {
        let narrow = (w
            - super::super::widgets::scroll_bar::BAR_WIDTH
            - super::super::widgets::scroll_bar::CONTENT_GAP)
            .max(0.0);
        content = place(tree, narrow);
    }
    if let Some(v) = tree.control_mut::<ScrollView>(view) {
        v.set_content_height(content);
    }
}

impl ArmoryWindow {
    /// Lays the three columns out (**OURS**; the left one is GWToolbox's
    /// order).
    #[allow(clippy::too_many_lines, reason = "one window's layout")]
    pub(super) fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        self.laid_out.set([frame.w, frame.h]);
        let w = frame.w - left - right;
        let h = frame.h - top - bottom;
        let [left_w, centre_w, right_w] = column_widths(w);
        let button_h = super::super::widgets::button::native_height(tree.scale());
        let edit_h = super::super::widgets::edit_box::native_height(tree.scale());
        // A row is at least a text line (at Small the default
        // face is taller than the 24-unit row).
        let line = text_line(tree);
        let mut y = top;
        let shown_status = self.status_text.is_some();
        tree.set_visible(self.status, shown_status);
        if shown_status {
            tree.set_rect(self.status, Rect::new(left, y, left_w, line));
            y += line;
        }
        let [check_h, labels_h] = self.wrapped.get();
        let row = line.max(check_h);
        tree.set_rect(self.profession, Rect::new(left, y, PROFESSION_W, line));
        tree.set_rect(
            self.reset,
            Rect::new(left + left_w - RESET_W, y, RESET_W, button_h),
        );
        let check_w = (left_w - PROFESSION_W - RESET_W - 2.0 * GAP).max(0.0);
        if check_w >= CHECK_MIN_W {
            tree.set_rect(
                self.same_colour,
                Rect::new(left + PROFESSION_W + GAP, y, check_w, row),
            );
            y += row.max(button_h) + GAP;
        } else {
            // Its own row under the profession and Reset.
            y += line.max(button_h) + GAP;
            tree.set_rect(self.same_colour, Rect::new(left, y, left_w, row));
            y += row + GAP;
        }
        if tree.visible(self.colours) {
            let dye_row = line.max(SWATCH);
            tree.set_rect(self.colours, Rect::new(left, y, CAPTION_W, dye_row));
            let (x, dy) = dye_row_at(left, left_w, dye_row);
            for (i, &id) in self.global.iter().enumerate() {
                tree.set_rect(id, swatch_rect(x, y + dy, i, dye_row));
            }
            place_mix(
                tree,
                [self.global_arrow, self.global_result],
                x,
                y + dy,
                dye_row,
            );
            y += dy + dye_row + GAP;
        }
        // The drop list, the search and "Show labels" share one row line, each
        // centred on it (the search's own row when narrow).
        let labels_row = line.max(labels_h);
        let search_w = left_w - CAMPAIGN_W - LABELS_W - 2.0 * GAP;
        let wide = search_w >= SEARCH_MIN_W;
        let row_h = if wide {
            button_h.max(edit_h).max(labels_row)
        } else {
            button_h.max(labels_row)
        };
        let centred = |h: Unit| y + (row_h - h) * 0.5;
        tree.set_rect(
            self.campaign,
            Rect::new(left, centred(button_h), CAMPAIGN_W, button_h),
        );
        tree.set_rect(
            self.labels,
            Rect::new(
                left + left_w - LABELS_W,
                centred(labels_row),
                LABELS_W,
                labels_row,
            ),
        );
        let search = if wide {
            Rect::new(left + CAMPAIGN_W + GAP, centred(edit_h), search_w, edit_h)
        } else {
            // Its own row under the campaign and "Show labels".
            y += row_h + GAP;
            Rect::new(left, y, left_w, edit_h)
        };
        tree.set_rect(self.search, search);
        tree.set_rect(
            self.search_hint,
            Rect::new(
                search.x + SEARCH_HINT_INSET,
                search.y,
                (search.w - 2.0 * SEARCH_HINT_INSET).max(0.0),
                search.h,
            ),
        );
        y += if wide { row_h } else { edit_h } + GAP;
        let list = Rect::new(left, y, left_w, (top + h - y).max(0.0));
        tree.set_rect(self.list, list);
        // The grids re-flow their columns beside the scroll bar.
        fill_scroll(tree, self.list, [list.w, list.h], |tree, w| {
            self.place_sections(tree, w)
        });
        // The doll's viewport rect follows this frame (`Self::preview`).
        let centre_x = left + left_w + GAP;
        tree.set_rect(self.preview, Rect::new(centre_x, top, centre_w, h));
        let right_x = centre_x + centre_w + GAP;
        // The column in its scroll view; when it is taller than
        // the window it is laid out again beside the scroll bar.
        tree.set_rect(self.style_view, Rect::new(right_x, top, right_w, h));
        fill_scroll(tree, self.style_view, [right_w, h], |tree, w| {
            self.style.layout(tree, Rect::new(0.0, 0.0, w, h), button_h)
        });
        // A pick re-dyes the doll, so the doll
        // stays in sight: the reverse-dye popup over the appearance column
        // only; where the mixes rows are wider than the column (the minimum
        // width) the popup grows left over the doll column's right edge.
        if let Some(m) = self.match_popup.get() {
            self.place_match_popup(
                tree,
                m,
                Rect::new(right_x, top, (left + w - right_x).max(0.0), h),
            );
        }
    }

    /// The scroll content's sections, top-down; returns the content height.
    fn place_sections(&self, tree: &mut Tree, w: Unit) -> Unit {
        let button_h = super::super::widgets::button::native_height(tree.scale());
        let line = text_line(tree);
        let mut y = 0.0;
        for s in &self.sections {
            if !section_shown(&s.view) {
                continue;
            }
            let dye_row = line.max(button_h).max(SWATCH);
            tree.set_rect(s.caption, Rect::new(0.0, y, CAPTION_W, dye_row));
            let (x, dy) = dye_row_at(0.0, w, dye_row);
            for (i, &id) in s.dyes.iter().enumerate() {
                tree.set_rect(id, swatch_rect(x, y + dy, i, dye_row));
            }
            let none_x = place_mix(tree, [s.arrow, s.result], x, y + dy, dye_row) + GAP;
            let none_y = y + dy + (dye_row - button_h) * 0.5;
            tree.set_rect(s.none, Rect::new(none_x, none_y, NONE_W, button_h));
            y += dy + dye_row + 2.0;
            tree.set_rect(s.header, Rect::new(0.0, y, w, header_h(tree)));
            y += header_h(tree);
            if s.view.open {
                let gh = TileGrid::height(s.view.tiles.len(), self.show_labels, w);
                tree.set_rect(s.grid, Rect::new(0.0, y, w, gh + TILE_TOP));
                y += gh + TILE_TOP;
                if !s.view.guessed.is_empty() {
                    let iw = (w - INDENT).max(0.0);
                    tree.set_rect(s.guessed_header, Rect::new(INDENT, y, iw, header_h(tree)));
                    y += header_h(tree);
                    if s.view.guessed_open {
                        tree.set_rect(s.hint, Rect::new(INDENT, y, iw, LABEL_ROW));
                        y += LABEL_ROW;
                        let gh = TileGrid::height(s.view.guessed.len(), self.show_labels, iw);
                        tree.set_rect(s.guessed_grid, Rect::new(INDENT, y, iw, gh + TILE_TOP));
                        y += gh + TILE_TOP;
                    }
                }
                // After the named ones.
                if !s.view.unnamed.is_empty() {
                    let iw = (w - INDENT).max(0.0);
                    tree.set_rect(s.unnamed_header, Rect::new(INDENT, y, iw, header_h(tree)));
                    y += header_h(tree);
                    if s.view.unnamed_open {
                        let gh = TileGrid::height(s.view.unnamed.len(), self.show_labels, iw);
                        tree.set_rect(s.unnamed_grid, Rect::new(INDENT, y, iw, gh + TILE_TOP));
                        y += gh + TILE_TOP;
                    }
                }
            }
            y += GAP;
        }
        y
    }

    /// The two check boxes' labels wrapped at their text
    /// widths (Small keeps Normal's glyphs, so "Use same colour" wraps);
    /// a change lays the window out again.
    pub fn measure(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let mut wrapped = self.wrapped.get();
        for (slot, id) in [(0, self.same_colour), (1, self.labels)] {
            let Some(r) = tree.rect(id) else {
                continue;
            };
            let text_w = (r.w
                - super::super::widgets::check_box::CHECK_SIZE
                - super::super::widgets::check_box::CHECK_GAP)
                .max(0.0);
            if let Some([_, h]) = tree.control_mut::<CheckBox>(id).and_then(|c| {
                super::super::measure::label_size(
                    res,
                    &scale,
                    c.label(),
                    &[],
                    super::super::measure::Measure::wrapped(u32::MAX, text_w),
                )
            }) && let Some(v) = wrapped.get_mut(slot)
            {
                *v = h;
            }
        }
        let moved = wrapped
            .iter()
            .zip(self.wrapped.get())
            .any(|(a, b)| (a - b).abs() > 0.01);
        if moved {
            self.wrapped.set(wrapped);
            self.layout(tree);
        }
    }
}
