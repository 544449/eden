//! The hint of the Eden row under the pointer.

use super::super::measure::{Measure, label_size};
use super::super::widgets::check_box::{CHECK_GAP, CHECK_SIZE};
use super::super::{FrameId, Rect, Resources, Tree, Unit};
use super::labels::edited;
use super::pages::Row;
use super::{OptionsWindow, hints};
use eden_client::options::{OptionsPrefs, PrefId};
use eden_client::ui_strings::StringKey;

impl OptionsWindow {
    /// Once a frame, the hint of the Eden row under the
    /// pointer (its label, its control or a part of the control), drawn
    /// over everything; nothing when no Eden row is hovered. Its default is
    /// `prefs`'.
    pub fn hint_frame(&mut self, tree: &mut Tree, res: &mut Resources, prefs: &OptionsPrefs) {
        let hovered = tree.hovered().or_else(|| self.hint_pin_frame(tree));
        let shown = hovered.and_then(|h| self.hint_for(tree, res, (h, prefs)));
        let id = match self.hint {
            Some(id) if tree.rect(id).is_some() => id,
            _ if shown.is_none() => return,
            _ => {
                let id = hints::HintTip::open(tree);
                self.hint = Some(id);
                id
            }
        };
        hints::HintTip::set(tree, id, shown);
        tree.raise_top_level(id);
    }

    /// The hint for the row `hovered` belongs to, with the rect of what the
    /// row shows: its control and its label's text. **OURS:** not the label
    /// frame or a check box's frame, which span the row, so a tip on their
    /// top-right sat at the page's right edge; a list's
    /// editor spans the page too, so its heading's text stands for it.
    fn hint_for(
        &self,
        tree: &Tree,
        res: &mut Resources,
        (hovered, prefs): (FrameId, &OptionsPrefs),
    ) -> Option<(Rect, Vec<StringKey>)> {
        let mut at = Some(hovered);
        while let Some(f) = at.filter(|&f| f != self.window) {
            if let Some(b) = self
                .rows
                .iter()
                .find(|b| b.label == Some(f) || b.control == Some(f))
            {
                let keys = hints::row_keys(&b.row, prefs)?;
                let scale = *tree.scale();
                let text = match b.row {
                    Row::List { text, .. } => Some(text),
                    row => edited(row).map(|(text, _)| text),
                };
                // The text's widest line, wrapped where its frame wraps it
                // (0 while it is pending).
                let mut text_w = |wrap: Unit| {
                    text.and_then(|t| {
                        label_size(
                            res,
                            &scale,
                            &t.label(),
                            &[],
                            Measure::wrapped(u32::MAX, wrap),
                        )
                    })
                    .map_or(0.0, |[w, _]| w.min(wrap))
                };
                let label = b
                    .label
                    .and_then(|id| tree.abs_rect(id))
                    .map(|r| Rect::new(r.x, r.y, text_w(r.w), r.h));
                let control =
                    b.control
                        .and_then(|id| tree.abs_rect(id))
                        .and_then(|r| match b.row {
                            Row::Check { .. } => {
                                let inset = CHECK_SIZE + CHECK_GAP;
                                let w = inset + text_w((r.w - inset).max(0.0));
                                Some(Rect::new(r.x, r.y, w, r.h))
                            }
                            Row::List { .. } => None,
                            _ => Some(r),
                        });
                let rects: Vec<Rect> = [label, control].into_iter().flatten().collect();
                let x0 = rects.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
                let y0 = rects.iter().map(|r| r.y).fold(f32::INFINITY, f32::min);
                let x1 = rects
                    .iter()
                    .map(|r| r.x + r.w)
                    .fold(f32::NEG_INFINITY, f32::max);
                let y1 = rects
                    .iter()
                    .map(|r| r.y + r.h)
                    .fold(f32::NEG_INFINITY, f32::max);
                return (!rects.is_empty()).then(|| (Rect::new(x0, y0, x1 - x0, y1 - y0), keys));
            }
            at = tree.parent(f);
        }
        None
    }

    /// The check box over `pref`, if a row has one (a probe for tests).
    #[must_use]
    pub fn check_of(&self, pref: PrefId) -> Option<FrameId> {
        self.rows
            .iter()
            .find(|b| matches!(b.row, Row::Check { pref: p, .. } if p == pref))
            .and_then(|b| b.control)
    }

    /// The hint overlay's frame (a probe for tests).
    #[must_use]
    pub fn hint_overlay(&self) -> Option<FrameId> {
        self.hint
    }

    /// **OURS, shots only:** with nothing hovered, the hint shows as if the
    /// pointer were on the shown page's first Eden check box.
    pub fn pin_hint(&mut self, on: bool) {
        self.hint_pin = on;
    }

    /// The pinned stand-in for the pointer ([`Self::pin_hint`]).
    pub(super) fn hint_pin_frame(&self, tree: &Tree) -> Option<FrameId> {
        if !self.hint_pin {
            return None;
        }
        self.rows
            .iter()
            .filter(|b| {
                matches!(
                    b.row,
                    Row::Check {
                        pref: PrefId::Eden(_),
                        ..
                    }
                )
            })
            .filter_map(|b| b.control)
            .find(|&c| tree.visible(c))
    }
}
