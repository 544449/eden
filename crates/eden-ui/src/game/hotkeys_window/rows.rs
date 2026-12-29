//! The hotkey list's rows (and the other piece lines): drawn and pressed.

use super::super::list_window::{Piece, compose};
use super::super::strings::StringState;
use super::super::text::{LayoutFlags, TextRequest, effect};
use super::super::{Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit, text};
use super::{ROW_H, TEXT_GOLD, TEXT_WHITE, key};
use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;

/// The list row at `y` below the list's top (`None` above it).
fn row_at(y: Unit) -> Option<usize> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a row index from a non-negative offset"
    )]
    (y >= 0.0).then(|| (y / ROW_H).floor() as usize)
}

/// The Active box's tip: a group's adds the Shift+Click line
/// (`TBHotkey.cpp` 389 / 685).
pub(super) fn active_tip(group: bool) -> Vec<StringKey> {
    let mut tip = vec![EdenText::HotkeysActiveTip];
    if group {
        tip.push(EdenText::HotkeysActiveGroupTip);
    }
    tip.into_iter().map(key).collect()
}

/// The Run button's text: "Stop" while the hotkey is ongoing.
pub(super) const fn run_text(ongoing: bool) -> EdenText {
    if ongoing {
        EdenText::HotkeysStop
    } else {
        EdenText::HotkeysRun
    }
}

/// A line of pieces (a list row or the keys), drawn once every key landed.
#[derive(Debug, Default)]
pub(super) struct PieceLines {
    pub(super) rows: Vec<Vec<Piece>>,
    pub(super) selected: Option<usize>,
    pub(super) pressed: Option<(usize, RowPart)>,
    pub(super) generation: u32,
    /// [`HotkeysView::header`] and the rows' `active`.
    pub(super) header: [bool; 2],
    pub(super) active: Vec<bool>,
    /// [`HotkeysView::ongoing`].
    pub(super) ongoing: Vec<bool>,
    /// [`HotkeysView::nest`].
    pub(super) nest: Vec<(u8, Option<bool>)>,
}

/// Which part of a row a press hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowPart {
    Title,
    Active,
    Run,
    /// A group's fold mark.
    Fold,
}

/// The header Active box's and Run button's widths (**OURS**).
const ACTIVE_W: Unit = 26.0;
const RUN_W: Unit = 50.0;
/// A group's fold mark's width, and a level's indent (**OURS**; GWToolbox
/// draws a collapsing header's arrow and indents a group's settings).
pub(super) const FOLD_W: Unit = 22.0;

impl PieceLines {
    /// Row `i`'s fold mark's x offset (`None`: not a group), and its
    /// title's x offset and width cut by the header parts and its indent.
    pub(super) fn spans(&self, i: usize, w: Unit) -> (Option<Unit>, Unit, Unit) {
        let left = if self.header[0] { ACTIVE_W } else { 0.0 };
        let right = if self.header[1] { RUN_W } else { 0.0 };
        let (depth, fold) = self.nest.get(i).copied().unwrap_or((0, None));
        let indent = left + FOLD_W * Unit::from(depth);
        let mark = fold.map(|_| indent);
        let x = if fold.is_some() {
            indent + FOLD_W
        } else {
            indent
        };
        (mark, x, (w - x - right).max(0.0))
    }

    /// The row's pieces at `(x, w)`: its title, else the header's.
    pub(super) fn line(&self, i: usize, part: RowPart) -> Vec<Piece> {
        match part {
            RowPart::Fold => {
                let open = self.nest.get(i).and_then(|n| n.1).unwrap_or(false);
                vec![Piece::Plain(if open { "[-]" } else { "[+]" }.to_owned())]
            }
            RowPart::Title => self.rows.get(i).cloned().unwrap_or_default(),
            RowPart::Active => {
                let on = self.active.get(i).copied().unwrap_or(false);
                vec![Piece::Plain(if on { "[x]" } else { "[ ]" }.to_owned())]
            }
            RowPart::Run => vec![Piece::Key(key(run_text(
                self.ongoing.get(i).copied().unwrap_or(false),
            )))],
        }
    }
}

impl Control for PieceLines {
    fn kind(&self) -> &'static str {
        "hotkeys_rows"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let w = view.rect.w;
        let lines = (0..self.rows.len()).flat_map(|i| {
            let (mark, tx, tw) = self.spans(i, w);
            [
                (RowPart::Title, tx, tw, false),
                (RowPart::Active, 0.0, ACTIVE_W, !self.header[0]),
                (RowPart::Run, w - RUN_W, RUN_W, !self.header[1]),
                (RowPart::Fold, mark.unwrap_or(0.0), FOLD_W, mark.is_none()),
            ]
            .map(move |p| (i, p))
        });
        for (i, (part, px, pw, skip)) in lines {
            if skip {
                continue;
            }
            let row = &self.line(i, part);
            #[allow(clippy::cast_precision_loss, reason = "a few rows")]
            let y = view.rect.y + ROW_H * i as Unit;
            if y + ROW_H > view.rect.bottom() + 0.5 {
                break;
            }
            let texts: Vec<_> = row
                .iter()
                .map(|p| match p {
                    Piece::Key(key) => match res.strings().get(*key) {
                        StringState::Ready(t) => Some(t),
                        _ => None,
                    },
                    Piece::Plain(_) => None,
                })
                .collect();
            let Some((rich, slots)) = compose(row, &texts) else {
                continue;
            };
            let colour = if self.selected == Some(i) {
                TEXT_GOLD
            } else {
                TEXT_WHITE
            };
            #[allow(clippy::cast_possible_truncation, reason = "a few rows")]
            let generation = self
                .generation
                .wrapping_mul(256)
                .wrapping_add((i as u32).wrapping_mul(4))
                .wrapping_add(part as u32);
            let req = TextRequest {
                text: &rich,
                rect: Rect::new(view.rect.x + px, y, pw, ROW_H),
                style: text::DEFAULT_STYLE,
                extra_effects: effect::SHADOW,
                colour: Some(colour),
                flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            let _ = text::frame_text(out, res, &req, view);
        }
        // The header Active box's tip.
        if self.header[0]
            && let Some([x, y]) = view.pointer
            && x - view.rect.x < ACTIVE_W
            && let Some(i) = row_at(y - view.rect.y).filter(|&i| i < self.rows.len())
        {
            #[allow(clippy::cast_precision_loss, reason = "a few rows")]
            let y = view.rect.y + ROW_H * i as Unit;
            let at = Rect::new(view.rect.x, y, ACTIVE_W, ROW_H);
            let group = self.nest.get(i).is_some_and(|n| n.1.is_some());
            let tip = active_tip(group);
            super::super::widgets::tooltip::draw_line_tip(out, res, view.scale, at, &tip);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press([x, y]) = ev else {
            return None;
        };
        let row = row_at(y).unwrap_or(0);
        let (mark, _, _) = self.spans(row, view.rect.w);
        let part = if self.header[0] && x < ACTIVE_W {
            RowPart::Active
        } else if self.header[1] && x >= view.rect.w - RUN_W {
            RowPart::Run
        } else if mark.is_some_and(|m| (m..m + FOLD_W).contains(&x)) {
            RowPart::Fold
        } else {
            RowPart::Title
        };
        (row < self.rows.len()).then(|| {
            self.pressed = Some((row, part));
            Notify::Activated(view.id)
        })
    }
}
