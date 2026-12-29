//! The list an edit box opens while text is typed into it: an optional line
//! on top that does not scroll, and rows of a name with a few words beside
//! it. The edit keeps the keyboard; the host moves the choice and reads the
//! row picked.
//!
//! **OURS**: the client has no such list. It is drawn with the drop list's
//! open list: body, row selection, colours, margins and scroll bar
//! ([`super::drop_list`]).

use std::cell::Cell;

use super::button::ButtonState;
use super::drop_list::{
    DROP_LIST_BODY, DROP_LIST_BORDER, LIST_ROW_MARGINS, ROW_COLOURS, ROW_PITCH, ROW_SPACING,
    SELECTION, selection_rect,
};
use super::scroll_view::ScrollView;
use super::{WHITE, inset, label_in, to_unit};
use crate::game::measure::{self, Measure};
use crate::game::skin;
use crate::game::text::{LabelText, effect};
use crate::game::tree::input::{Swipe, Swipes};
use crate::game::{Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit};

#[cfg(test)]
mod tests;

/// The most rows shown at once; more scroll.
pub const MAX_ROWS: usize = 12;
/// A row's pitch on the desktop, the drop list's.
pub const DESKTOP_PITCH: Unit = ROW_PITCH;
/// A row's pitch on the mobile interface: a finger's height.
pub const MOBILE_PITCH: Unit = 28.0;
/// The list is at least this wide, as far as the screen goes.
pub const MIN_WIDTH: Unit = 420.0;
/// Between a row's name and the words beside it.
const COLUMN_GAP: Unit = 12.0;
/// The names take at most this share of a row.
const NAMES_SHARE: Unit = 0.6;
/// Between two pieces of the top line.
const PIECE_GAP: Unit = 4.0;

/// One row.
#[derive(Clone, Debug)]
pub struct Row {
    /// Its name.
    pub name: LabelText,
    /// The words beside it, in grey.
    pub about: Option<LabelText>,
}

/// A piece of the top line.
#[derive(Clone, Debug)]
pub struct Piece {
    /// Its text, its parts drawn without a gap.
    pub text: Vec<LabelText>,
    /// Drawn in the selection's colour.
    pub lit: bool,
}

/// Where a list goes ([`place`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The list's rect, absolute frame units.
    pub rect: Rect,
    /// It opened above its edit.
    pub above: bool,
}

/// A list's height with `rows` rows `pitch` apart, and its top line when
/// `line`.
fn height(rows: usize, line: bool, pitch: Unit) -> Unit {
    let [_, bottom, _, top] = DROP_LIST_BORDER;
    let line = if line { pitch } else { 0.0 };
    top + line + rows_height(rows, pitch) + bottom
}

/// The rows' height with their margins; 0 without any.
fn rows_height(rows: usize, pitch: Unit) -> Unit {
    if rows == 0 {
        return 0.0;
    }
    let [_, above, _, below] = LIST_ROW_MARGINS;
    let rows = Unit::from(u16::try_from(rows).unwrap_or(u16::MAX));
    above + rows * pitch - ROW_SPACING + below
}

/// Where a list of `rows` rows (and its top line when `line`) goes for the
/// edit at `edit` on a `screen`: under it with every row, or [`MAX_ROWS`],
/// when they fit; with the whole rows that do when there is less room; above
/// it, by the same rule, only when not even one row fits below. `None` when
/// neither side has room for one.
#[must_use]
pub fn place(
    edit: Rect,
    (rows, line): (usize, bool),
    pitch: Unit,
    screen: [Unit; 2],
) -> Option<Place> {
    let least = rows.min(1);
    let fits = |room: Unit| {
        (least..=rows.min(MAX_ROWS))
            .rev()
            .map(|n| height(n, line, pitch))
            .find(|&h| h <= room)
    };
    let (h, above) = match fits(screen[1] - edit.bottom()) {
        Some(h) => (h, false),
        None => (fits(edit.y)?, true),
    };
    let w = edit.w.max(MIN_WIDTH).min(screen[0]);
    let x = edit.x.min(screen[0] - w).max(0.0);
    let y = if above { edit.y - h } else { edit.bottom() };
    Some(Place {
        rect: Rect::new(x, y, w, h),
        above,
    })
}

/// The open list, a popup of its edit.
#[derive(Debug)]
pub struct SuggestList {
    line: Vec<Piece>,
    rows: Vec<Row>,
    pitch: Unit,
    /// Opened above its edit: the body is drawn flipped.
    above: bool,
    /// The chosen row.
    chosen: Cell<usize>,
    /// The arrows chose it ([`Self::arrowed`]).
    arrowed: Cell<bool>,
    /// Where the pointer was last drawn: the row under it is chosen only
    /// when it moves, so that it does not take the arrows' choice back.
    pointer: Cell<Option<[Unit; 2]>>,
    press: ButtonState,
    picked: bool,
    scroll: ScrollView,
    /// The names' column width, measured once per [`Self::set`].
    names: Cell<Option<Unit>>,
}

impl SuggestList {
    /// An empty list with rows `pitch` apart ([`DESKTOP_PITCH`] or
    /// [`MOBILE_PITCH`]).
    #[must_use]
    pub fn new(pitch: Unit) -> Self {
        let mut scroll = ScrollView::new(0.0);
        #[expect(clippy::cast_possible_truncation, reason = "a small constant")]
        scroll.set_increment(pitch as i32);
        Self {
            line: Vec::new(),
            rows: Vec::new(),
            pitch,
            above: false,
            chosen: Cell::new(0),
            arrowed: Cell::new(false),
            pointer: Cell::new(None),
            press: ButtonState::default(),
            picked: false,
            scroll,
            names: Cell::new(None),
        }
    }

    /// Shows `line` over `rows`, the first one chosen, in a list placed at
    /// `place`.
    pub fn set(&mut self, line: Vec<Piece>, rows: Vec<Row>, place: Place) {
        self.line = line;
        self.rows = rows;
        self.above = place.above;
        self.chosen.set(0);
        self.arrowed.set(false);
        self.picked = false;
        self.names.set(None);
        self.scroll
            .set_content_height(rows_height(self.rows.len(), self.pitch));
        self.scroll.set_pos(0);
        self.scroll.fit(self.body(place.rect));
    }

    /// The chosen row; `None` without rows.
    #[must_use]
    pub fn chosen(&self) -> Option<usize> {
        let row = self.chosen.get();
        (row < self.rows.len()).then_some(row)
    }

    /// The chosen row, when the arrows chose it and not the pointer or the
    /// list's opening.
    #[must_use]
    pub fn arrowed(&self) -> Option<usize> {
        self.chosen().filter(|_| self.arrowed.get())
    }

    /// Chooses the row below (`down`) or above, past an end the one at the
    /// other, and scrolls it into view in a list at `rect`.
    pub fn step(&mut self, down: bool, rect: Rect) {
        let row = self.chosen.get();
        let last = self.rows.len().saturating_sub(1);
        let row = match (down, row) {
            (true, row) if row >= last => 0,
            (true, row) => row.saturating_add(1),
            (false, 0) => last,
            (false, row) => row.saturating_sub(1),
        };
        self.chosen.set(row);
        self.arrowed.set(true);
        let body = self.body(rect);
        self.scroll.fit(body);
        let top = Unit::from(u16::try_from(row).unwrap_or(u16::MAX)) * self.pitch;
        let bottom = top + rows_height(1, self.pitch);
        let pos = to_unit(self.scroll.pos());
        #[expect(clippy::cast_possible_truncation, reason = "frame units")]
        if top < pos {
            self.scroll.set_pos(top.floor() as i32);
        } else if bottom > pos + body.h {
            self.scroll.set_pos((bottom - body.h).ceil() as i32);
        }
    }

    /// The row a click picked, once.
    pub fn take_picked(&mut self) -> Option<usize> {
        std::mem::take(&mut self.picked)
            .then(|| self.chosen())
            .flatten()
    }

    /// Inside the list's border at `rect`, the top line included.
    fn inner(&self, rect: Rect) -> Rect {
        let [l, b, r, t] = DROP_LIST_BORDER;
        inset(
            rect,
            if self.above {
                [l, t, r, b]
            } else {
                [l, b, r, t]
            },
        )
    }

    /// Where the rows scroll in a list at `rect`.
    fn body(&self, rect: Rect) -> Rect {
        let inner = self.inner(rect);
        let line = if self.line.is_empty() {
            0.0
        } else {
            self.pitch
        };
        Rect::new(inner.x, inner.y + line, inner.w, (inner.h - line).max(0.0))
    }

    /// Row `i`'s rect in a list at `rect`, scrolled.
    fn row(&self, rect: Rect, i: usize) -> Rect {
        let content = self.scroll.content_rect(self.body(rect));
        let [l, t, r, _] = LIST_ROW_MARGINS;
        let i = Unit::from(u16::try_from(i).unwrap_or(u16::MAX));
        Rect::new(
            content.x + l,
            content.y + t + i * self.pitch + self.scroll.content_offset()[1],
            (content.w - l - r).max(0.0),
            self.pitch - ROW_SPACING,
        )
    }

    /// The row under `p` in a list at `rect`.
    fn row_at(&self, rect: Rect, p: [Unit; 2]) -> Option<usize> {
        if !self.scroll.content_rect(self.body(rect)).hit(p) {
            return None;
        }
        (0..self.rows.len()).find(|&i| {
            let r = self.row(rect, i);
            p[1] >= r.y - ROW_SPACING && p[1] < r.bottom()
        })
    }

    /// The names' column in a row `w` wide.
    fn names(&self, res: &mut Resources, view: &FrameView<'_>, w: Unit) -> Unit {
        if let Some(width) = self.names.get() {
            return width;
        }
        let mut widest: Unit = 0.0;
        for row in &self.rows {
            widest = widest.max(width(res, view, &row.name));
        }
        let names = widest.min(w * NAMES_SHARE).ceil();
        self.names.set(Some(names));
        names
    }

    /// The top line, cut at the list's right edge.
    fn draw_line(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let inner = self.inner(view.rect);
        let [l, t, r, _] = LIST_ROW_MARGINS;
        let at = Rect::new(
            inner.x + l,
            inner.y + t,
            (inner.w - l - r).max(0.0),
            self.pitch - ROW_SPACING,
        );
        let mut x = at.x;
        for piece in &self.line {
            let [plain, _, lit] = ROW_COLOURS;
            let colour = if piece.lit { lit } else { plain };
            for text in &piece.text {
                let rect = Rect::new(x, at.y, (at.right() - x).max(0.0), at.h);
                draw_label(out, res, text, view, rect, colour, at);
                x += width(res, view, text);
            }
            x += PIECE_GAP;
        }
    }

    /// The rows inside the scrolled part.
    fn draw_rows(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let body = self.body(view.rect);
        for (i, row) in self.rows.iter().enumerate() {
            let at = self.row(view.rect, i);
            if at.bottom() <= body.y || at.y >= body.bottom() {
                continue;
            }
            let chosen = self.chosen.get() == i;
            if chosen {
                skin::nine_slice(
                    out,
                    res,
                    SELECTION[1],
                    selection_rect(at),
                    view.scale,
                    WHITE,
                    Blend::Alpha,
                );
            }
            let [plain, grey, lit] = ROW_COLOURS;
            let names = self.names(res, view, at.w);
            let name = match row.about {
                Some(_) => Rect::new(at.x, at.y, names, at.h),
                None => at,
            };
            let colour = if chosen { lit } else { plain };
            draw_label(out, res, &row.name, view, name, colour, name);
            if let Some(about) = &row.about {
                let x = at.x + names + COLUMN_GAP;
                let rest = Rect::new(x, at.y, (at.right() - x).max(0.0), at.h);
                draw_label(out, res, about, view, rest, grey, rest);
            }
        }
    }
}

/// A label's width on one line; 0 while its string is pending.
fn width(res: &mut Resources, view: &FrameView<'_>, text: &LabelText) -> Unit {
    measure::label_size(res, view.scale, text, &[], Measure::line(u32::MAX)).map_or(0.0, |[w, _]| w)
}

/// One line at `rect`, cut at `client`.
fn draw_label(
    out: &mut DrawList,
    res: &mut Resources,
    text: &LabelText,
    view: &FrameView<'_>,
    rect: Rect,
    colour: [u8; 4],
    client: Rect,
) {
    let shadow = effect::SHADOW;
    label_in(
        out,
        res,
        text,
        view,
        rect,
        shadow,
        colour,
        Some(client),
        |g| g,
    );
}

impl Control for SuggestList {
    fn kind(&self) -> &'static str {
        "suggest_list"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nine_slice_flip(
            out,
            res,
            DROP_LIST_BODY,
            view.rect,
            view.scale,
            WHITE,
            self.above,
        );
        let before = self.pointer.replace(view.pointer);
        #[allow(clippy::float_cmp, reason = "a moved pointer, exactly")]
        let moved = |p: [Unit; 2]| before.is_some_and(|b| b != p);
        if let Some(p) = view.pointer.filter(|&p| moved(p))
            && let Some(row) = self.row_at(view.rect, p)
        {
            self.chosen.set(row);
            self.arrowed.set(false);
        }
        self.draw_line(view, out, res);
        let body = self.body(view.rect);
        // The selection art reaches past a row's sides.
        let clip = Rect::new(view.rect.x, body.y, view.rect.w, body.h).intersect(view.clip);
        out.with_clip(view.scale.to_device(clip), |out| {
            self.draw_rows(view, out, res);
        });
        let body_view = FrameView {
            rect: body,
            ..*view
        };
        self.scroll.draw(&body_view, out, res);
    }

    /// A release on a row picks it ([`Self::take_picked`]), a press on the
    /// bar scrolls.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let body = self.body(view.rect);
        let absolute = |p: [Unit; 2]| [view.rect.x + p[0], view.rect.y + p[1]];
        let on_bar = match ev {
            FrameEvent::Press(p) => {
                self.scroll.shows_bar(body.h) && ScrollView::bar_rect(body).hit(absolute(p))
            }
            FrameEvent::Drag(_) | FrameEvent::Release { .. } => self.scroll.bar().held().is_some(),
            FrameEvent::Enter | FrameEvent::Leave => false,
        };
        if on_bar {
            let ev = match ev {
                FrameEvent::Press(p) => {
                    let [x, y] = absolute(p);
                    FrameEvent::Press([x - body.x, y - body.y])
                }
                other => other,
            };
            return self.scroll.event(
                &FrameView {
                    rect: body,
                    ..*view
                },
                ev,
            );
        }
        if !self.press.on(ev, view.enabled) {
            return None;
        }
        let row = self.row_at(view.rect, view.pointer?)?;
        self.chosen.set(row);
        self.picked = true;
        Some(Notify::Activated(view.id))
    }

    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        let body = self.body(view.rect);
        self.scroll.on_swipes(
            &FrameView {
                rect: body,
                ..*view
            },
            p,
        )
    }

    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        let body = self.body(view.rect);
        self.scroll.on_swipe(
            &FrameView {
                rect: body,
                ..*view
            },
            ev,
        )
    }

    fn next_tick(&self) -> Option<f32> {
        self.scroll.gliding().then_some(0.0)
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        let body = self.body(view.rect);
        self.scroll.on_wheel(
            &FrameView {
                rect: body,
                ..*view
            },
            delta,
        )
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let body = self.body(view.rect);
        self.scroll.on_advance(
            &FrameView {
                rect: body,
                ..*view
            },
            dt,
        );
        None
    }
}
