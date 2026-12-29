//! The list standing in a page (the Options dialog's feature list): a drop
//! list's open list as a control of its own ([`ListBox`]).

use super::drop_list::{
    DROP_LIST_BORDER, LIST_ROW_MARGINS, ROW_PITCH, ROW_SPACING, row_at, row_rect,
};
use super::{Rows, WHITE, draw_rows, inset, rows_height, to_unit};
use crate::game::measure::{self, Measure};
use crate::game::skin;
use crate::game::text::LabelText;
use crate::game::tree::input::{Swipe, Swipes};
use crate::game::widgets::button::ButtonState;
use crate::game::widgets::scroll_view::ScrollView;
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameView, KeyEvent, KeyOutcome, Notify, Rect, Resources,
    UiKey, UiScale, Unit,
};

/// The list standing in a page (the Options dialog's feature list): the same
/// control as a drop list's open list ([`DropListPopup`] — the rows of
/// [`row_rect`] in [`LIST_BOX_FRAME`], the selected row's [`SELECTION`] art and
/// `0x6b` text colour), with a selection that stays (set by a click). A release
/// on a row selects it and notifies [`Notify::Activated`]; the list has no
/// hover art.
///
///The list control
/// scrolls by rows: the top row is at most rows − page; a wheel detent moves it one
/// row, and setting the selection scrolls the selected row into view (up to it, or
/// down until it is the last shown); Up / Down move the selection. Eden's rows
/// scroll in a [`ScrollView`] over the body (its bar, wheel and glide), one row
/// ([`ROW_PITCH`]) a step, and draw clipped to the body. Assumed: the position in
/// units, not rows (the bar the same).
///
/// [`DropListPopup`]: super::drop_list::DropListPopup
/// [`SELECTION`]: super::drop_list::SELECTION
#[derive(Debug)]
pub struct ListBox {
    items: Vec<LabelText>,
    selected: usize,
    state: ButtonState,
    /// The rows' scroll.
    scroll: ScrollView,
    /// Bring the selection into view at the next advance (the scroll-to).
    reveal: bool,
    /// The size [`Self::fit`] last laid
    /// it at (a new size, a rescale, brings the selection into view again).
    fitted: Option<[Unit; 2]>,
}

impl ListBox {
    /// A list of `items`, the first selected.
    #[must_use]
    pub fn new(items: Vec<LabelText>) -> Self {
        let mut scroll = ScrollView::new(rows_height(items.len()));
        // One row a wheel detent or an arrow.
        #[expect(clippy::cast_possible_truncation, reason = "a small constant")]
        scroll.set_increment(ROW_PITCH as i32);
        Self {
            items,
            selected: 0,
            state: ButtonState::default(),
            scroll,
            reveal: false,
            fitted: None,
        }
    }

    /// The rows' scroll.
    #[must_use]
    pub const fn scroll(&self) -> &ScrollView {
        &self.scroll
    }

    /// The view of the list's body (the rows' scroll) for a list at `view`.
    fn body_view<'a>(view: &FrameView<'a>) -> FrameView<'a> {
        FrameView {
            rect: list_box_body(view.rect),
            ..*view
        }
    }

    /// The rect the rows are laid from ([`row_rect`]): scrolled, and left of
    /// the bar while it shows.
    fn rows_rect(&self, rect: Rect) -> Rect {
        let rows = list_box_rows(rect);
        let body = list_box_body(rect);
        let cut = body.w - self.scroll.content_rect(body).w;
        Rect::new(
            rows.x,
            rows.y + self.scroll.content_offset()[1],
            (rows.w - cut).max(0.0),
            rows.h,
        )
    }

    /// The owner's layout: the scroll fitted to a list at `rect` (its size
    /// is what counts), and a selection set since scrolled into view, as
    /// The selection set does at once (a shot has no advance);
    /// also at a new size (an interface
    /// rescale, a resize), so the selection never ends below a shorter list.
    pub fn fit(&mut self, rect: Rect) {
        self.scroll.fit(list_box_body(rect));
        let size = Some([rect.w, rect.h]);
        if self.reveal || self.fitted != size {
            self.reveal_selected(rect);
        }
        self.fitted = size;
    }

    /// The scroll to `(selection)`: up to the row, or down until it is the last
    /// shown.
    fn reveal_selected(&mut self, rect: Rect) {
        let body = list_box_body(rect);
        self.scroll.fit(body);
        let [_, mt, _, mb] = LIST_ROW_MARGINS;
        let i = Unit::from(u16::try_from(self.selected).unwrap_or(u16::MAX));
        let top = i * ROW_PITCH;
        let bottom = top + mt + ROW_PITCH - ROW_SPACING + mb;
        let pos = to_unit(self.scroll.pos());
        #[expect(clippy::cast_possible_truncation, reason = "frame units")]
        if top < pos {
            self.scroll.set_pos(top.floor() as i32);
        } else if bottom > pos + body.h {
            self.scroll.set_pos((bottom - body.h).ceil() as i32);
        }
        self.reveal = false;
    }

    /// The selected row.
    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    /// The list's set selection: the row is scrolled into view at the next
    /// advance.
    pub fn set_selected(&mut self, row: usize) {
        self.selected = row.min(self.items.len().saturating_sub(1));
        self.reveal = true;
    }

    /// Its rows' texts.
    #[must_use]
    pub fn items(&self) -> &[LabelText] {
        &self.items
    }

    /// The width its rows need: the body's inset and row margins, the widest
    /// label on one line and room for the scroll bar (so the width does not
    /// hang on whether the bar shows); `None` while a label's string is
    /// pending. **OURS**, as the list itself.
    pub fn label_width(&self, res: &mut Resources, scale: &UiScale) -> Option<Unit> {
        let [bl, _, br, _] = DROP_LIST_BORDER;
        let [ml, _, mr, _] = LIST_ROW_MARGINS;
        let mut widest: Unit = 0.0;
        for item in &self.items {
            let [w, _] = measure::label_size(res, scale, item, &[], Measure::line(u32::MAX))?;
            widest = widest.max(w.ceil());
        }
        let bar = ScrollView::bar_rect(Rect::default()).w;
        Some(bl + ml + widest + mr + bar + br)
    }

    /// Row `row` lies wholly in the
    /// shown part of a list at `rect` (its scroll's position).
    #[must_use]
    pub fn row_shown(&self, rect: Rect, row: usize) -> bool {
        let body = list_box_body(rect);
        let r = row_rect(self.rows_rect(rect), row);
        r.y >= body.y - 0.5 && r.bottom() <= body.bottom() + 0.5
    }
}

/// The rect a standing list's rows are laid in. The open drop list's top text
/// inset is 2 ([`DROP_LIST_BORDER`]) because its top 5 units hide under the bar
/// ([`LIST_OFFSETS`]); with it the first row's selection art
/// ([`selection_rect`], 3 above the row) covers the body's top border. A list
/// with no bar over it takes the inset of the body's other visible edge instead
/// (the bottom's 4), so the selection clears the top border as it clears the
/// left one. **OURS**.
fn list_box_rows(list: Rect) -> Rect {
    let [_, bottom, _, top] = DROP_LIST_BORDER;
    let down = bottom - top;
    Rect::new(list.x, list.y + down, list.w, (list.h - down).max(0.0))
}

/// A standing list's body: its rows' rect inside the text inset, where the
/// rows scroll and clip.
fn list_box_body(list: Rect) -> Rect {
    inset(list_box_rows(list), DROP_LIST_BORDER)
}

/// The standing list's frame and fill, the client's idle edit box skin
/// (`edit::ART_IDLE`; the Options dialog's search box wears it on the same
/// page). Chosen by shot as the one client art whose four edges show on the
/// black Options page: the boxed list art (134698) is a sunken bevel that shows
/// its right and bottom only, the tab page outline (134720) fades out at the
/// bottom. **OURS**: the client frames no list with this template.
pub const LIST_BOX_FRAME: u32 = crate::game::widgets::edit_box::ART_IDLE;

impl Control for ListBox {
    fn kind(&self) -> &'static str {
        "list_box"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let scale = view.scale;
        skin::nine_slice(
            out,
            res,
            LIST_BOX_FRAME,
            view.rect,
            scale,
            WHITE,
            Blend::Alpha,
        );
        // The rows clip to the body's rows rect (the selection art reaches
        // 3 above a row, inside it).
        let clip = list_box_rows(view.rect).intersect(view.clip);
        let rows = self.rows_rect(view.rect);
        out.with_clip(scale.to_device(clip), |out| {
            let items = Rows {
                items: &self.items,
                icons: &[],
            };
            draw_rows(out, res, view, items, rows, Some(self.selected));
        });
        self.scroll.draw(&Self::body_view(view), out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let body = Self::body_view(view);
        let on_bar = match ev {
            FrameEvent::Press(p) => {
                self.scroll.shows_bar(body.rect.h)
                    && ScrollView::bar_rect(body.rect).hit([view.rect.x + p[0], view.rect.y + p[1]])
            }
            FrameEvent::Drag(_) | FrameEvent::Release { .. } => self.scroll.bar().held().is_some(),
            FrameEvent::Enter | FrameEvent::Leave => false,
        };
        if on_bar {
            // The bar's press is local to the body.
            let ev = match ev {
                FrameEvent::Press(p) => FrameEvent::Press([
                    p[0] + view.rect.x - body.rect.x,
                    p[1] + view.rect.y - body.rect.y,
                ]),
                other => other,
            };
            return self.scroll.event(&body, ev);
        }
        if !self.state.on(ev, view.enabled) {
            return None;
        }
        let content = self.scroll.content_rect(body.rect);
        let row = view
            .pointer
            .filter(|&p| content.hit(p))
            .and_then(|p| row_at(self.rows_rect(view.rect), self.items.len(), p))?;
        self.selected = row;
        Some(Notify::Activated(view.id))
    }

    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        self.scroll.on_swipes(&Self::body_view(view), p)
    }

    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        self.scroll.on_swipe(&Self::body_view(view), ev)
    }

    fn next_tick(&self) -> Option<f32> {
        self.scroll.gliding().then_some(0.0)
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        self.scroll.on_wheel(&Self::body_view(view), delta)
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        if self.reveal {
            self.reveal_selected(view.rect);
        }
        self.scroll.on_advance(&Self::body_view(view), dt);
        None
    }

    /// Up / Down: the previous / next row selected and scrolled into view,
    /// notified as a click.
    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        if !ev.pressed || !view.enabled || self.items.is_empty() {
            return KeyOutcome::Ignored;
        }
        let next = match ev.key {
            UiKey::Down => self
                .selected
                .saturating_add(1)
                .min(self.items.len().saturating_sub(1)),
            UiKey::Up => self.selected.saturating_sub(1),
            _ => return KeyOutcome::Ignored,
        };
        if next == self.selected {
            return KeyOutcome::Consumed(None);
        }
        self.selected = next;
        self.reveal_selected(view.rect);
        KeyOutcome::Consumed(Some(Notify::Activated(view.id)))
    }

    /// The client's list control does, for a row's selection.
    fn takes_other_buttons(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests;
