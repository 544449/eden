//! The interaction list ("Interaction List", `ProximityInteractions`, child
//! `0x68` of the game view): the agents near the viewpoint a pad can act on,
//! one row each, the selected one marked with the activate button's badge.
//! The list itself is `eden_client::proximity`.
//!
//! | Rule | Status |
//! |---|---|
//! | The frame exists while not observing, the pad is the input (or the mobile interface is on) and no cinematic plays; placed by `[GmView] ProximityInteractions`, title `0x136d1` | |
//! | A 28-wide column on the left holds the "next" glyph (the `0x138` badge, 28 × 28) at `(0, h − 71.6)` (y up), shown while the pad is the input and more than one entry is listed; the list fills the rest (`max(w − 28, 1)` wide) | |
//! | The rows stack top-down in list order, each 28.8 tall | The order is assumed |
//! | A row: the backdrop 382150 (256 × 64, op 7) over `(9.6, 0)`–`(w + 9.6, h)`; the selected row's activate badge (the `0x137` badge) at `(0, 2.4)` 24 × 24; the action icon at `(24, 2.4)` 24 × 24; the agent's name at `(48, 2.4)`, `w − 24` × `h − 4.8`, text style 7 | |
//! | The icon: Interact the talk sheet 151338 (cells 32 × 16 in 64 × 32, cell 0); Use the gadget sheet 382152 (64 × 64); Pickup the item's own icon | |
//! | The name is left-aligned and vertically centred | Assumed |

use eden_client::keybinds::gamepad::input_guide::{BADGE_CELL, BADGE_SHEET, BADGE_SHEET_SIZE};
use eden_client::qol::material_prices::ItemIcon;
use eden_client::world_action::WorldAction;

use super::skin::{self, ImageCell};
use super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::{Blend, Control, DrawList, FrameView, Rect, Resources, Unit};

/// The frame's child code in the game view.
pub const CODE: u32 = 0x68;
/// "Interaction List".
pub const TITLE_TEXT: u32 = 0x1_36d1;
/// The `[GmView]` control.
pub const FORM_CONTROL: &str = "ProximityInteractions";
/// The glyph column's width (and the glyph's side).
pub const GLYPH: Unit = 28.0;
/// A row's height.
pub const ROW_H: Unit = 28.8;
/// The row backdrop.
const BACKDROP: u32 = 382_150;
/// The backdrop's texels.
const BACKDROP_SIZE: [u32; 2] = [256, 64];
/// The backdrop's shift right.
const BACKDROP_X: Unit = 9.6;
/// The badge and icon side.
const ICON: Unit = 24.0;
/// Their top inset.
const ICON_Y: Unit = 2.4;
/// The talk icon sheet.
const TALK_SHEET: u32 = 151_338;
/// The gadget icon.
const USE_ICON: u32 = 382_152;
/// The rows' text style.
const TEXT_STYLE: u32 = 7;
/// The activate badge: X (button 3).
pub const ACTIVATE_BUTTON: u8 = 3;
/// The next badge: RS (button 12).
const NEXT_BUTTON: u8 = 12;

/// One row.
#[derive(Debug)]
pub struct Row {
    /// The agent.
    pub agent: u32,
    /// Its listed action.
    pub action: WorldAction,
    /// Its name.
    pub name: LabelText,
    /// Pickup: the item's icon.
    pub item: Option<ItemIcon>,
}

/// The frame's rows and selection.
#[derive(Debug, Default)]
pub struct ProximityInteractions {
    /// The rows, in list order.
    pub rows: Vec<Row>,
    /// The selected row.
    pub selection: Option<usize>,
    /// The pad is the input (the glyph's condition).
    pub pad_active: bool,
}

/// The glyph's rect in a frame `size` (frame-local, top-down).
#[must_use]
pub fn glyph_rect(size: [Unit; 2]) -> Rect {
    // `(0, h − 71.6)` with y up is its bottom edge.
    let bottom_up = size[1] - 57.6 - 14.0;
    Rect::new(0.0, size[1] - bottom_up - GLYPH, GLYPH, GLYPH)
}

/// Row `i`'s rect in a frame `size` (frame-local, top-down).
#[must_use]
pub fn row_rect(size: [Unit; 2], i: usize) -> Rect {
    let i = f32::from(u16::try_from(i).unwrap_or(u16::MAX));
    Rect::new(GLYPH, i * ROW_H, (size[0] - GLYPH).max(1.0), ROW_H)
}

/// Pad `button`'s badge over `rect`.
fn badge(out: &mut DrawList, res: &mut Resources, view: &FrameView<'_>, button: u8, rect: Rect) {
    let Some(index) = eden_client::keybinds::gamepad::input_guide::badge_cell(button) else {
        return;
    };
    let cell = ImageCell {
        index,
        cell: BADGE_CELL,
        sheet: BADGE_SHEET_SIZE,
    };
    skin::image(
        out,
        res,
        BADGE_SHEET,
        Some(cell),
        rect,
        view.scale,
        [0xff; 4],
        Blend::Alpha,
    );
}

impl ProximityInteractions {
    fn draw_row(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        i: usize,
        row: &Row,
    ) {
        let local = row_rect([view.rect.w, view.rect.h], i);
        let r = Rect::new(
            view.rect.x + local.x,
            view.rect.y + local.y,
            local.w,
            local.h,
        );
        let backdrop = ImageCell {
            index: 0,
            cell: BACKDROP_SIZE,
            sheet: BACKDROP_SIZE,
        };
        skin::image(
            out,
            res,
            BACKDROP,
            Some(backdrop),
            Rect::new(r.x + BACKDROP_X, r.y, r.w, r.h),
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
        if self.selection == Some(i) {
            badge(
                out,
                res,
                view,
                ACTIVATE_BUTTON,
                Rect::new(r.x, r.y + ICON_Y, ICON, ICON),
            );
        }
        let icon = Rect::new(r.x + ICON, r.y + ICON_Y, ICON, ICON);
        match row.action {
            WorldAction::Interact => {
                let cell = ImageCell {
                    index: 0,
                    cell: [32, 16],
                    sheet: [64, 32],
                };
                skin::image(
                    out,
                    res,
                    TALK_SHEET,
                    Some(cell),
                    icon,
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
            WorldAction::Use => {
                skin::image(
                    out,
                    res,
                    USE_ICON,
                    None,
                    icon,
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
            WorldAction::Pickup => {
                if let Some(item) = row.item {
                    super::material_prices::draw_item_icon(out, res, view.scale, icon, item);
                }
            }
            _ => {}
        }
        if let Some((now, generation)) = row.name.resolve(res) {
            // A coded name fills its slots.
            let slots = now.slots();
            let rich = now.rich().clone();
            let req = TextRequest {
                text: &rich,
                rect: Rect::new(
                    r.x + 2.0 * ICON,
                    r.y + ICON_Y,
                    r.w - ICON,
                    r.h - 2.0 * ICON_Y,
                ),
                style: TEXT_STYLE,
                extra_effects: effect::SHADOW,
                colour: None,
                flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            text::frame_layer_text(out, res, &req, view);
        }
    }
}

impl Control for ProximityInteractions {
    fn kind(&self) -> &'static str {
        "proximity_interactions"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.pad_active && self.rows.len() > 1 {
            let g = glyph_rect([view.rect.w, view.rect.h]);
            badge(
                out,
                res,
                view,
                NEXT_BUTTON,
                Rect::new(view.rect.x + g.x, view.rect.y + g.y, g.w, g.h),
            );
        }
        for (i, row) in self.rows.iter().enumerate() {
            self.draw_row(view, out, res, i, row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_sit_right_of_the_glyph_column() {
        assert_eq!(
            row_rect([200.0, 300.0], 2),
            Rect::new(28.0, 57.6, 172.0, 28.8)
        );
        assert_eq!(row_rect([10.0, 300.0], 0).w, 1.0, "at least 1 wide");
        let g = glyph_rect([200.0, 300.0]);
        assert_eq!((g.x, g.w, g.h), (0.0, 28.0, 28.0));
        assert!((g.y - 43.6).abs() < 1e-3);
    }
}
