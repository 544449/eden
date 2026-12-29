//! The gamepad input guide: a column of button hints, each a pad badge and
//! the action's text, shown while the pad is the input. The rows come from
//! `eden_client::keybinds::gamepad::input_guide`.
//!
//! - The guide stacks its rows top-down at their native height, one per row the
//!   context and held modifier define (up to 7); none while the mobile menu is
//!   on.
//! - A row is 175 × 45: a text 134 wide at `x = 41` (text style 7, shadow
//!   `0x10`, left, vertically centred) and a 32 × 32 badge on its left, when
//!   the row's centre is in the screen's left half.
//! - The badge is drawn only while the pad is the input; without it both texts
//!   are cleared.
//! - The badge is at `x = 4`, vertically centred (**Assumed**).
//! - A row in the screen's right half (text right-aligned, badge on the right)
//!   is not built: the world map's guide is always on the left.
//! - The world map's guide (context 2) is at `(10, (h − 300) / 2)`, 250 × 300,
//!   on a zoomable world.
//! - The HUD's own guide (`InputGuide`) shows nothing.

use eden_client::keybinds::gamepad::input_guide::{
    BADGE_CELL, BADGE_SHEET, BADGE_SHEET_SIZE, GuideRow, badge_cell,
};

use super::skin::{self, ImageCell};
use super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::{Blend, Control, DrawList, FrameView, Rect, Resources, Unit};

/// A row's native size.
pub const ROW: [Unit; 2] = [175.0, 45.0];
/// The guide's most rows.
pub const MAX_ROWS: usize = 7;
/// The text's left edge and width.
const TEXT_X: Unit = 41.0;
const TEXT_W: Unit = 134.0;
/// The badge's side.
const BADGE: Unit = 32.0;
/// The badge's left edge (assumed).
const BADGE_X: Unit = 4.0;
/// The rows' text style.
const TEXT_STYLE: u32 = 7;
/// The world map guide's size.
pub const WORLD_MAP_SIZE: [Unit; 2] = [250.0, 300.0];
/// Its left edge.
const WORLD_MAP_X: Unit = 10.0;

/// The world map guide's rect in a `size` map (parent-local, top-down).
#[must_use]
pub fn world_map_rect(size: [Unit; 2]) -> Rect {
    let [w, h] = WORLD_MAP_SIZE;
    Rect::new(WORLD_MAP_X, (size[1] - h) * 0.5, w, h)
}

/// Row `i`'s rect in a guide at `origin`.
#[must_use]
pub fn row_rect(origin: [Unit; 2], i: usize) -> Rect {
    let i = u16::try_from(i).unwrap_or(u16::MAX);
    Rect::new(origin[0], origin[1] + f32::from(i) * ROW[1], ROW[0], ROW[1])
}

/// The guide: its rows, empty while the pad is not the input.
#[derive(Debug, Default)]
pub struct InputGuide {
    rows: Vec<(GuideRow, LabelText)>,
}

impl InputGuide {
    /// Shows `rows` (at most [`MAX_ROWS`]); pass none while the pad is not the
    /// input. A row unchanged keeps its text.
    pub fn set_rows(&mut self, rows: &[GuideRow]) {
        let rows = rows.get(..MAX_ROWS).unwrap_or(rows);
        if self.rows.iter().map(|(r, _)| r).eq(rows.iter()) {
            return;
        }
        self.rows = rows
            .iter()
            .map(|r| (*r, LabelText::client(r.text)))
            .collect();
    }

    /// The rows shown.
    #[must_use]
    pub fn rows(&self) -> Vec<GuideRow> {
        self.rows.iter().map(|(r, _)| *r).collect()
    }
}

impl Control for InputGuide {
    fn kind(&self) -> &'static str {
        "input_guide"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let origin = [view.rect.x, view.rect.y];
        for (i, (row, label)) in self.rows.iter().enumerate() {
            let r = row_rect(origin, i);
            if let Some(index) = badge_cell(row.button) {
                let cell = ImageCell {
                    index,
                    cell: BADGE_CELL,
                    sheet: BADGE_SHEET_SIZE,
                };
                let at = Rect::new(r.x + BADGE_X, r.y + (r.h - BADGE) * 0.5, BADGE, BADGE);
                skin::image(
                    out,
                    res,
                    BADGE_SHEET,
                    Some(cell),
                    at,
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
            if let Some((now, generation)) = label.resolve(res) {
                let rich = now.rich().clone();
                let req = TextRequest {
                    text: &rich,
                    rect: Rect::new(r.x + TEXT_X, r.y, TEXT_W, r.h),
                    style: TEXT_STYLE,
                    extra_effects: effect::SHADOW,
                    colour: None,
                    flags: LayoutFlags(LayoutFlags::V_CENTRE),
                    hovered_anchor: None,
                    slots: &[],
                    frame: view.id,
                    generation,
                };
                text::frame_layer_text(out, res, &req, view);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::keybinds::gamepad::input_guide::{WORLD_MAP, definition};

    #[test]
    fn the_world_map_guide_sits_left_and_stacks_its_rows() {
        assert_eq!(
            world_map_rect([1000.0, 700.0]),
            Rect::new(10.0, 200.0, 250.0, 300.0)
        );
        assert_eq!(
            row_rect([10.0, 200.0], 2),
            Rect::new(10.0, 290.0, 175.0, 45.0)
        );
        let mut guide = InputGuide::default();
        let rows: Vec<_> = (0..).map_while(|i| definition(i, WORLD_MAP, 0)).collect();
        guide.set_rows(&rows);
        assert_eq!(guide.rows(), rows);
        guide.set_rows(&[]);
        assert!(guide.rows().is_empty(), "no pad: no rows");
    }
}
