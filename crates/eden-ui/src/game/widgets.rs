//! The shared controls, one file per control, and the helpers they share:
//! one line of a control's text, the rows a list draws.
//!
//! | Here | What it is |
//! |---|---|
//! | [`page_item`] | a tab page and its client |
//! | [`drop_list`] | the drop list, its open list and rows |
//! | [`list_box`] | the list standing in a page |
//! | [`slider`] | the slider |
//! | [`reset_slider`] | none (GWToolbox's): a slider, its value and a button back to the default |
//! | [`dialog_button`] | the dialog option button |
//! | [`check_box`] | the check box |
//! | [`store_promo`] | the store button |
//! | [`edit_box`] | the single-line edit box |
//! | [`scroll_bar`] | the scroll: the scroll bar, its parts, glide, wheel and repeat |
//! | [`scroll_view`] | a scrolled view with its bar |
//! | [`tooltip`] | the one active tip: the tip records, owner-relative placement, the 143005 skin |
//! | [`button`] | the push button |
//! | [`tab`] | the page tab, 134721 / 134722 |
//! | [`flat_button`] | the button's plain quad, without the game skin |
//! | [`text_button`] | the text button |
//! | [`window_frame`] | the dialog window's chrome: skin, title strip and text, title buttons |
//! | [`label`] | the static text label |
//! | [`panel`] | the plain skinned panel (the tab page's body) |
//! | [`item_tip`] | the item tooltip: name over description, inside the shared tip skin |
//! | [`skill_tooltip`] | the skill tooltip: name, cost stats and body, inside the shared tip skin |
//! | [`colour_pick`] | Eden's colour control (GWToolbox's colour edit): swatch, popup, hex field |
//! | [`suggest_list`] | none (OURS): the list an edit opens while text is typed |
//! | [`table_columns`] | Eden's resizable table columns (GWToolbox's tables) |
//! | [`countdown`] | GWToolbox's countdown over an icon (effects, skill slots) |
//! | [`caption_buttons`] | the root's caption buttons (`BtnMin` / `BtnRestore` / `BtnExit`) |

use self::check_box::{CHECK_GAP, CHECK_GLYPHS, check_cell};
use self::drop_list::{
    ItemIcon, LIST_ROW_MARGINS, ROW_PITCH, ROW_SPACING, SELECTION, row_colour, row_rect,
    selection_rect,
};
use crate::game::skin::{self, ImageCell};
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use crate::game::{Blend, DrawList, FrameView, Rect, Resources, Unit};

pub mod button;
pub mod caption_buttons;
pub mod check_box;
pub mod colour_pick;
pub mod countdown;
pub mod dialog_button;
pub mod drop_list;
pub mod edit_box;
pub mod flat_button;
pub mod glide;
pub mod glyph_button;
pub mod item_tip;
pub mod label;
pub mod list_box;
pub mod map_picker;
pub mod page_item;
pub mod panel;
pub mod reset_slider;
pub mod scroll_bar;
pub mod scroll_view;
pub mod skill_tooltip;
pub mod slider;
pub mod store_promo;
pub mod suggest_list;
pub mod tab;
pub mod tab_strip;
pub mod table_columns;
pub mod text_button;
pub mod tooltip;
pub mod window_frame;

// ---- shared -------------------------------------------------------------------

/// A rect inset by a client border given as the client's y-up
/// `{left, bottom, right, top}` (read as for the button, `button::label_rect`).
pub fn inset(r: Rect, [left, bottom, right, top]: [Unit; 4]) -> Rect {
    Rect {
        x: r.x + left,
        y: r.y + top,
        w: r.w - left - right,
        h: r.h - top - bottom,
    }
}

fn contains(r: Rect, p: [Unit; 2]) -> bool {
    p[0] >= r.x && p[0] < r.x + r.w && p[1] >= r.y && p[1] < r.y + r.h
}

const WHITE: [u8; 4] = [0xff; 4];
/// The disabled text colour (`ImGui::TextDisabled`'s stand-in too).
pub(crate) const GREY: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];

/// One line of a control's text in `rect`, under the frame's client clip. A
/// pending client string draws nothing.
fn label(
    out: &mut DrawList,
    res: &mut Resources,
    text: &LabelText,
    view: &FrameView<'_>,
    rect: Rect,
    effects: u32,
    colour: [u8; 4],
) {
    label_in(out, res, text, view, rect, effects, colour, None, |g| g);
}

/// [`label`], clipped to `client` as well when given; `band` maps the
/// text's generation to the one the request carries ([`DropList`]).
#[expect(
    clippy::too_many_arguments,
    reason = "one frame text add call's parameters, its clip and band"
)]
fn label_in(
    out: &mut DrawList,
    res: &mut Resources,
    text: &LabelText,
    view: &FrameView<'_>,
    rect: Rect,
    effects: u32,
    colour: [u8; 4],
    client: Option<Rect>,
    band: impl FnOnce(u32) -> u32,
) {
    let Some((now, generation)) = text.resolve(res) else {
        return;
    };
    let generation = band(generation);
    // A `Wire` string's wire runs (a coded name) fill its slots.
    let slots = now.slots();
    let req = TextRequest {
        text: now.rich(),
        rect,
        style: u32::MAX,
        extra_effects: effects,
        colour: Some(colour),
        flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &slots,
        frame: view.id,
        generation,
    };
    match client {
        Some(c) => text::client_text(out, res, &req, view, c),
        None => text::frame_text(out, res, &req, view),
    };
}

/// `count` rows' height in a list's body, with the rows' margins.
fn rows_height(count: usize) -> Unit {
    let [_, mt, _, mb] = LIST_ROW_MARGINS;
    let rows = Unit::from(u16::try_from(count).unwrap_or(u16::MAX));
    mt + (rows * ROW_PITCH - ROW_SPACING).max(0.0) + mb
}

/// A scroll position in frame units.
#[expect(clippy::cast_precision_loss, reason = "scroll positions are small")]
fn to_unit(pos: i32) -> Unit {
    pos as Unit
}

/// A list's items and their icons (`icons` may be shorter or empty).
#[derive(Clone, Copy)]
struct Rows<'a> {
    items: &'a [LabelText],
    icons: &'a [ItemIcon],
}

/// The gap between a row's icon and its text.
const ICON_GAP: Unit = 2.0;

/// A list's rows, laid from `list` ([`row_rect`]): each item's label in its
/// [`row_colour`], over the selection skin on row `selected`. The drop
/// list's popup and the list box draw them alike. A row's icon, when
/// it has one, is a row-high square before its text.
fn draw_rows(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    rows: Rows<'_>,
    list: Rect,
    selected: Option<usize>,
) {
    let scale = view.scale;
    for (i, item) in rows.items.iter().enumerate() {
        let row = row_rect(list, i);
        let selected = selected == Some(i);
        if selected {
            // In a toolbox look the row's text centres
            // on the row by its cap band (`text::text_runs`), so the
            // highlight stays on the row.
            skin::nine_slice(
                out,
                res,
                SELECTION[1],
                selection_rect(row),
                scale,
                WHITE,
                Blend::Alpha,
            );
        }
        let mut text = row;
        if let Some(&Some((file, cell))) = rows.icons.get(i) {
            let side = row.h;
            let icon = Rect::new(row.x, row.y, side, side);
            skin::image(out, res, file, Some(cell), icon, scale, WHITE, Blend::Alpha);
            let shift = side + ICON_GAP;
            text = Rect {
                x: text.x + shift,
                w: (text.w - shift).max(0.0),
                ..text
            };
        }
        let colour = row_colour(view.enabled, selected);
        label(out, res, item, view, text, effect::SHADOW, colour);
    }
}

/// A drop list of check boxes' open list
/// ([`DropList::flags`]): each row a check box glyph ([`CHECK_GLYPHS`], the
/// row's height square) ticked by its bit, then its label; the row under
/// the pointer wears [`draw_rows`]' selection art and colour.
fn draw_check_rows(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    items: &[LabelText],
    bits: u32,
    hot: Option<usize>,
) {
    let scale = view.scale;
    for (i, item) in items.iter().enumerate().take(32) {
        let row = row_rect(view.rect, i);
        let lit = hot == Some(i);
        if lit {
            skin::nine_slice(
                out,
                res,
                SELECTION[1],
                selection_rect(row),
                scale,
                WHITE,
                Blend::Alpha,
            );
        }
        let glyph = Rect::new(row.x, row.y, row.h, row.h);
        let cell = ImageCell {
            index: check_cell(view.enabled, bits & (1 << i) != 0, false),
            cell: [21, 21],
            sheet: [128, 32],
        };
        skin::image(
            out,
            res,
            CHECK_GLYPHS,
            Some(cell),
            glyph,
            scale,
            WHITE,
            Blend::Alpha,
        );
        let x = glyph.right() + CHECK_GAP;
        let text = Rect::new(x, row.y, (row.right() - x).max(0.0), row.h);
        let colour = row_colour(view.enabled, lit);
        label(out, res, item, view, text, effect::SHADOW, colour);
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exactly representable fixture values")]
mod tests;
