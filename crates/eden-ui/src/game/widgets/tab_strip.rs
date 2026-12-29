//! A strip of named page tabs the player adds, closes, renames and drags
//! (`ImGui`'s tab bar with `ImGuiTabBarFlags_Reorderable`, a trailing `+`
//! tab button and a close box on the active tab, as GWToolbox's Notepad
//! draws it). Each tab is the page tab's art ([`super::tab`]); the strip
//! only reports what was clicked ([`TabStripEvent`]), its owner changes the
//! tabs.
//!
//! **OURS**: one frame draws and hit-tests every tab (the tabs change with
//! the player's names); a dragged tab swaps with a neighbour once the
//! pointer would sit inside it in the neighbour's place (no swap back and
//! forth between tabs of unequal widths); the close box is an `x` at the
//! active tab's right.

use std::cell::RefCell;

use super::button::label_request;
use super::tab::{TAB_CHECKED, TAB_SIDE, TAB_UNCHECKED, tab_cells, tab_label_rect};
use crate::game::skin;
use crate::game::text::{self, LayoutFlags, TextRequest, effect};
use crate::game::ui_art::RichText;
use crate::game::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameView, MouseButton, Notify, Rect,
    Resources, Unit,
};

/// A click on the strip, for its owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabStripEvent {
    /// Tab `n` was pressed (it shows as selected at once).
    Select(usize),
    /// The trailing `+`.
    Add,
    /// The active tab's close box.
    Close(usize),
    /// A right click on tab `tab`, at `at` (absolute units).
    Menu {
        /// The tab.
        tab: usize,
        /// Where.
        at: [Unit; 2],
    },
    /// The dragged tab moved from `from` to `to`.
    Move {
        /// Its old place.
        from: usize,
        /// Its new place.
        to: usize,
    },
}

/// The cells of the last draw, frame-local.
#[derive(Debug, Default)]
struct Cells {
    tabs: Vec<Rect>,
    add: Rect,
    close: Option<Rect>,
}

/// The strip.
#[derive(Debug, Default)]
pub struct TabStrip {
    names: Vec<RichText>,
    active: usize,
    closable: bool,
    cells: RefCell<Cells>,
    drag: Option<usize>,
    events: Vec<TabStripEvent>,
    /// Bumped when a name changes (`TextRequest::generation`).
    generation: u32,
}

/// The close box's side, units.
const CLOSE_W: Unit = 16.0;

impl TabStrip {
    /// An empty strip.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The tabs' names, the selected one and whether it shows a close box.
    pub fn set_tabs(&mut self, names: Vec<RichText>, active: usize, closable: bool) {
        if names != self.names {
            self.generation = self.generation.wrapping_add(1);
        }
        self.names = names;
        self.active = active;
        self.closable = closable;
    }

    /// The clicks since the last call.
    pub fn take_events(&mut self) -> Vec<TabStripEvent> {
        std::mem::take(&mut self.events)
    }

    /// Queues `ev` as a click would (tests, shot pages).
    pub fn push_event(&mut self, ev: TabStripEvent) {
        self.events.push(ev);
    }

    /// The tab whose cell holds `x` (frame-local).
    fn tab_at(&self, x: Unit) -> Option<usize> {
        let cells = self.cells.borrow();
        cells.tabs.iter().position(|c| x >= c.x && x < c.right())
    }

    /// The dragged tab `from` moves to `to` when the pointer at `x` would
    /// sit inside it there; the cells follow at once.
    fn drag_to(&mut self, from: usize, x: Unit) -> Option<usize> {
        let to = self.tab_at(x).filter(|&to| to != from)?;
        let mut cells = self.cells.borrow_mut();
        let w = cells.tabs.get(from)?.w;
        let target = *cells.tabs.get(to)?;
        let inside = if to > from {
            x >= target.right() - w
        } else {
            x < target.x + w
        };
        if !inside {
            return None;
        }
        let mut left = cells.tabs.first().map_or(0.0, |c| c.x);
        let cell = cells.tabs.remove(from);
        cells.tabs.insert(to, cell);
        for c in &mut cells.tabs {
            c.x = left;
            left += c.w;
        }
        drop(cells);
        let name = self.names.remove(from);
        self.names.insert(to, name);
        self.generation = self.generation.wrapping_add(1);
        Some(to)
    }
}

/// `label`'s one-line width at `view`'s scale (generation 0: authored).
fn label_w(view: &FrameView<'_>, res: &mut Resources, label: &RichText) -> Unit {
    // Measured as drawn: no mnemonic, so a `_` keeps its width.
    let req = TextRequest {
        extra_effects: effect::SOFT_SHADOW,
        ..label_request(label, view.id, Rect::default(), true)
    };
    text::measure(res, &req, view.scale)[0]
}

/// Draws `label` in `rect`, clipped to it: centred, or from its left
/// when wider (`ImGui`'s clipped tab label); the tab label's request
/// without the mnemonic (a player's `_` is a character, not an underline).
fn draw_text(
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
    (label, generation, centred): (&RichText, u32, bool),
    rect: Rect,
) {
    let mut req = TextRequest {
        extra_effects: effect::SOFT_SHADOW,
        generation,
        ..label_request(label, view.id, rect, view.enabled)
    };
    if !centred {
        req.flags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
    }
    text::client_text(out, res, &req, view, rect);
}

impl Control for TabStrip {
    fn kind(&self) -> &'static str {
        "tab_strip"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let plus = RichText::from_text("+");
        let cross = RichText::from_text("x");
        let plus_w = label_w(view, res, &plus) + 2.0 * TAB_SIDE;
        let texts: Vec<Unit> = self.names.iter().map(|n| label_w(view, res, n)).collect();
        let widths: Vec<Unit> = texts
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let close = if self.closable && i == self.active {
                    CLOSE_W
                } else {
                    0.0
                };
                w + 2.0 * TAB_SIDE + close
            })
            .collect();
        let strip = Rect::new(0.0, 0.0, (view.rect.w - plus_w).max(0.0), view.rect.h);
        let tabs = tab_cells(strip, widths.len(), Some(&widths));
        let add_x = tabs.last().map_or(0.0, Rect::right);
        let add = Rect::new(add_x, 0.0, plus_w, view.rect.h);
        let origin = [view.rect.x, view.rect.y];
        let mut close = None;
        let g = self.generation;
        for (i, ((cell, name), w)) in tabs.iter().zip(&self.names).zip(&texts).enumerate() {
            let checked = i == self.active;
            let art = if checked { TAB_CHECKED } else { TAB_UNCHECKED };
            let abs = cell.translate(origin);
            skin::nine_slice(out, res, art, abs, view.scale, [255; 4], Blend::Alpha);
            let mut label = tab_label_rect(abs, checked);
            if checked && self.closable {
                label.w = (label.w - CLOSE_W).max(0.0);
                let x = Rect::new(label.right(), label.y, CLOSE_W, label.h);
                draw_text(view, out, res, (&cross, 0, true), x);
                close = Some(Rect {
                    x: x.x - origin[0],
                    y: 0.0,
                    h: view.rect.h,
                    ..x
                });
            }
            draw_text(view, out, res, (name, g, *w <= label.w), label);
        }
        let abs = add.translate(origin);
        skin::nine_slice(
            out,
            res,
            TAB_UNCHECKED,
            abs,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
        draw_text(view, out, res, (&plus, 0, true), tab_label_rect(abs, false));
        *self.cells.borrow_mut() = Cells { tabs, add, close };
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(p) => {
                let (on_close, on_add) = {
                    let cells = self.cells.borrow();
                    (
                        cells.close.is_some_and(|c| c.hit(p)),
                        cells.add.w > 0.0 && cells.add.hit(p),
                    )
                };
                if on_close {
                    self.events.push(TabStripEvent::Close(self.active));
                } else if on_add {
                    self.events.push(TabStripEvent::Add);
                } else if let Some(i) = self.tab_at(p[0]) {
                    if i != self.active {
                        self.active = i;
                        self.events.push(TabStripEvent::Select(i));
                    }
                    self.drag = Some(i);
                }
            }
            FrameEvent::Drag(p) => {
                if let Some(from) = self.drag
                    && let Some(to) = self.drag_to(from, p[0] - view.rect.x)
                {
                    self.active = to;
                    self.drag = Some(to);
                    self.events.push(TabStripEvent::Move { from, to });
                }
            }
            FrameEvent::Release { .. } => self.drag = None,
            FrameEvent::Enter | FrameEvent::Leave => {}
        }
        None
    }

    /// `BeginPopupContextItem`: a right release over a tab.
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.button == MouseButton::Secondary
            && !ev.pressed
            && ev.inside
            && let Some(tab) = self.tab_at(ev.pos[0])
        {
            let at = [view.rect.x + ev.pos[0], view.rect.y + ev.pos[1]];
            self.events.push(TabStripEvent::Menu { tab, at });
        }
        None
    }

    fn takes_other_buttons(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Cells, TabStrip, TabStripEvent};
    use crate::game::Control;
    use crate::game::ui_art::RichText;
    use crate::game::{FrameEvent, FrameId, FrameView, Rect, ScaleInputs, UiScale, UiScaleLevel};

    fn strip(widths: &[f32]) -> TabStrip {
        let mut s = TabStrip::new();
        let names = (0..widths.len())
            .map(|i| RichText::from_text(&i.to_string()))
            .collect();
        s.set_tabs(names, 0, true);
        let mut x = 0.0;
        let tabs = widths
            .iter()
            .map(|&w| {
                let r = Rect::new(x, 0.0, w, 26.0);
                x += w;
                r
            })
            .collect();
        *s.cells.borrow_mut() = Cells {
            tabs,
            add: Rect::new(x, 0.0, 30.0, 26.0),
            close: Some(Rect::new(widths[0] - 16.0, 0.0, 16.0, 26.0)),
        };
        s
    }

    /// Catches a press missing its tab, the `+` or the close box, or a drag
    /// swapping a narrow tab back and forth with a wide one.
    #[test]
    fn presses_and_drags_report_what_gwtoolbox_does() {
        let heights = crate::game::test_support::stepped_heights();
        let scale = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights,
            [1280, 800],
        );
        let view = FrameView::new(FrameId(1), Rect::new(0.0, 0.0, 400.0, 26.0), &scale);
        let mut s = strip(&[40.0, 120.0, 60.0]);
        let press = |s: &mut TabStrip, ev| {
            let _ = s.event(&view, ev);
            s.take_events()
        };
        assert_eq!(
            press(&mut s, FrameEvent::Press([30.0, 5.0])),
            [TabStripEvent::Close(0)]
        );
        assert_eq!(
            press(&mut s, FrameEvent::Press([230.0, 5.0])),
            [TabStripEvent::Add]
        );
        assert_eq!(press(&mut s, FrameEvent::Press([10.0, 5.0])), []);
        // Into the wide tab's left part: no swap yet (it would bounce back).
        assert_eq!(press(&mut s, FrameEvent::Drag([60.0, 5.0])), []);
        assert_eq!(
            press(&mut s, FrameEvent::Drag([140.0, 5.0])),
            [TabStripEvent::Move { from: 0, to: 1 }]
        );
        assert_eq!(
            press(&mut s, FrameEvent::Drag([141.0, 5.0])),
            [],
            "no swap back"
        );
        let _ = press(&mut s, FrameEvent::Release { inside: true });
        assert_eq!(s.names[1], RichText::from_text("0"));
        assert_eq!(
            press(&mut s, FrameEvent::Press([200.0, 5.0])),
            [TabStripEvent::Select(2)]
        );
    }
}
