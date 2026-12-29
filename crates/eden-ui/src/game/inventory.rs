//! The Inventory Bags window (F9): the aggregate inventory, its carried bags
//! as pages of slot item images. A pure projection of an [`InventoryView`]:
//! nothing here holds item state.
//!
//! - [`InventoryBags::open`]: the floating dialog, style [`WINDOW_STYLE`],
//!   title [`TITLE`], default rect [`WINDOW_RECT`], a scrolled list between
//!   [`WINDOW_MIN`] and [`WINDOW_MAX`].
//! - The bags: one list item per carried bag slot 0–3 that has a bag, stacked
//!   top-down, [`BAG_GAP`] after each.
//! - [`columns`], [`bag_size`], [`slot_rect`]: [`SLOT_PITCH`] columns (at least
//!   [`MIN_COLUMNS`]), [`ROW_PITCH`] rows, slots [`SLOT_SIZE`].
//! - The header: a [`HEADER_HEIGHT`] margin on top, [`HEADER_ART`] as a
//!   nine-slice 5 in from each side, 12 above the page to 20 below its top, and
//!   the title in style 1 between 32-unit insets.
//! - [`draw_slot`]: the models scaled by `height × 10/9`; the background
//!   [`BACKGROUND_ART`] cell by state, tinted by the item's flags with the
//!   rarity border option; the stack count in [`DIGITS_ART`] cells; the icon:
//!   the model file's UI impostor dyed by its mask (`Resources::item_icon`,
//!   `UiArt::item_icon`).
//!
//! Eden's divergences, not done yet: a composite item's icon, the bag title's
//! hotkey (`" [key]"` of key action `0xb2 + slot`), the overlays (lock, `$`),
//! drag and drop, use, the tooltip, the bag-toggle keys `0xb2`–`0xb5` and the
//! window's layout-file placement. The rarity border option is the host's
//! ([`SlotItem::rarity_border`], [`RARITY_BORDER_TEXT`]).

pub mod confirm;
pub mod equip_set;
pub mod equipment;
#[cfg(test)]
mod feedback_tests;
pub mod gold;
pub mod mobile;
pub mod posse;
pub mod storage;
pub mod trade;
pub mod unclaimed;

use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::StringKey;

use super::strings::{TextSlot, shown};
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::widgets::window_frame::TITLE_COLOUR;

use super::cursor::CursorKind;
use super::skills_window::parts::BOX_ART;
use super::skin;
use super::text::LabelText;
use super::widgets::drop_list::{DropList, DropListPopup, list_rect, list_size};
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton,
    Nonclient, Notify, Rect, Resources, TextSource, Tree, UiScale, UiSound, Unit,
};

/// The floating dialog's style: close box `0x1`, both resize bits (`0x08`,
/// `0x10`), caption `0x40`, `0x100`.
pub const WINDOW_STYLE: u32 = 0x159;
/// "Inventory Bags".
pub const TITLE: u32 = 0x34b;
/// Forms file 96337 `InvAggregate = 250, 60, 239, 0, lt` (at 1024 × 768);
/// height 0 is the size the bags ask ([`InventoryBags::open`]).
pub const WINDOW_RECT: Rect = Rect::new(250.0, 60.0, 239.0, 0.0);
/// The window's least size.
pub const WINDOW_MIN: [Unit; 2] = [240.0, 200.0];
/// Its largest size, borders included: the opening size, the grip drag and a
/// restored saved size stop at it. **OURS**: bags that need more height raise
/// it ([`max_height`]).
pub const WINDOW_MAX: [Unit; 2] = [665.0, 765.0];

/// The carried bag slots the window lists (0–3).
pub const LISTED_BAGS: u8 = 4;
/// The gap after each bag; the last one's is taken off again
/// ([`stacked`]).
pub const BAG_GAP: Unit = 4.0;

/// The header band above the slots.
pub const HEADER_HEIGHT: Unit = 20.0;
/// The header's nine-slice (`{128, 32}`; the top 12 rows clear).
pub const HEADER_ART: u32 = 134_732;
/// The nine-slice's rise above the page, its bottom 32 under that.
pub const HEADER_RISE: Unit = 12.0;
/// The nine-slice's inset from each side.
pub const HEADER_INSET: Unit = 5.0;
/// The title's inset from each side (text style 1, colour `0xffdcdcdc`, the
/// top 20).
pub const HEADER_TEXT_INSET: Unit = 32.0;
/// The header title's text style (1, Emphasis).
const HEADER_TEXT_STYLE: u32 = 1;

/// A slot's column pitch.
pub const SLOT_PITCH: Unit = 41.0;
/// A slot row's pitch.
pub const ROW_PITCH: Unit = 50.0;
/// A slot's size.
pub const SLOT_SIZE: [Unit; 2] = [39.0, 48.0];
/// The first slot's offset from the page's left and top.
pub const SLOT_MARGIN: Unit = 4.0;
/// The page's padding (`cols · 41 + 6`, `rows · 50 + 6`).
pub const PAGE_PAD: Unit = 6.0;
/// The fewest columns.
pub const MIN_COLUMNS: u32 = 5;

/// The item image's model scale: its height × `1.1111112`.
pub const MODEL_SCALE: f32 = 10.0 / 9.0;
/// The slot backgrounds: four 51 × 63 cells in a 128 × 128 sheet.
pub const BACKGROUND_ART: u32 = 108_152;
/// The stack digits: 20 × 20 cells, six to a row, in a 128 × 64 sheet.
pub const DIGITS_ART: u32 = 107_278;

/// The background's quad, model units, y-up: `x 0..47/64`, `y 0..1`; its UVs
/// span `51/128 × 63/128`.
const BG_MODEL: [f32; 2] = [0.734_375, 1.0];
/// The background cell's UV extent.
pub(crate) const BG_UV: [f32; 2] = [0.398_437_5, 0.492_187_5];
/// The background's texture translate: one cell column…
const BG_CELL_U: f32 = 52.0 / 128.0;
/// …one cell row…
const BG_CELL_V: f32 = 0.5;
/// …and the half texel.
const BG_HALF_TEXEL: f32 = 1.0 / 256.0;

/// The icon's quad, model units: `0.8125 × 1`, and its UVs' extent.
const ICON_MODEL: [f32; 2] = [0.8125, 1.0];
/// The faded icon's alpha.
const FADED_ALPHA: u8 = 0xc0;

/// The item image's style word.
pub mod style {
    /// Bits `0x3`: no background.
    pub const NO_BACKGROUND: u32 = 0x3;
    /// `0x4`: the red cells (the overlay's "no" sign).
    pub const RED: u32 = 0x4;
    /// `0x8`: the icon faded to `0xc0`; overlay state 2.
    pub const FADED: u32 = 0x8;
    /// `0x20`: the stack count (drawn only with it).
    pub const STACK_COUNT: u32 = 0x20;
    /// `0x800`: lit, the overlay's frame cell. A slot's is set while a drag over
    /// it is accepted.
    pub const LIT: u32 = 0x800;
    /// `0x1000`: the light background cell, white. A slot's is set while its
    /// item is dragged.
    pub const LIGHT: u32 = 0x1000;
}

/// The overlay sheet, on the background's quad: the background's four cells:
/// empty, a white frame (lit), empty, the red "no" sign.
pub const OVERLAY_ART: u32 = 108_154;

/// The drag image's style: no background, faded, the stack count.
/// **Assumed**.
pub const DRAG_IMAGE_STYLE: u32 = 0x2a;
/// The drag image's size (the slot's).
pub const DRAG_IMAGE_SIZE: [Unit; 2] = SLOT_SIZE;
/// The drag image's offset from the pointer: centred.
pub const DRAG_IMAGE_OFFSET: [Unit; 2] = [19.5, 24.0];

/// The cursor over an occupied slot: the open hand (file 134684, hotspot
/// `{7, 14}`); an empty slot takes the default.
pub const HOVER_CURSOR: CursorKind = CursorKind::Art {
    file_id: 134_684,
    hotspot: [7, 14],
};
/// An item drag's cursor while a target accepts it (file 9075, hotspot
/// 0).
pub const DRAG_ACCEPT_CURSOR: CursorKind = CursorKind::Art {
    file_id: 9075,
    hotspot: [0, 0],
};
/// … while none does: the arrow under the refusal's sign.
pub const DRAG_REFUSE_CURSOR: CursorKind = CursorKind::Layered {
    files: [8957, eden_client::inventory::use_tool::REFUSE_OVERLAY, 0],
    hotspot: [0, 0],
};

/// The digits' quads, model units, y-up: left edges; each `0.3125` square
/// from `y 0.625` to `0.9375`.
const DIGIT_LEFT: [f32; 3] = [0.0, 0.1875, 0.375];
/// A digit cell's side, model units.
const DIGIT_SIDE: f32 = 0.3125;
/// A digit cell's top, model units (y-up).
const DIGIT_TOP: f32 = 0.9375;
/// The digit sheet: cell, columns, size.
const DIGIT_CELL: f32 = 20.0;
/// Digits per sheet row.
const DIGITS_PER_ROW: u32 = 6;
/// The digit sheet's size.
const DIGIT_SHEET: [f32; 2] = [128.0, 64.0];
/// A stack count under 2 draws nothing.
const MIN_SHOWN_COUNT: u16 = 2;

/// The background tint bits in the item's flags (the rarity border option).
pub mod tint {
    /// `0x10`: green, or red with [`RED`].
    pub const GREEN_OR_RED: u32 = 0x10;
    /// `0x1000_0000` with [`GREEN_OR_RED`]: red.
    pub const RED: u32 = 0x1000_0000;
    /// `0x40_0000`: purple.
    pub const PURPLE: u32 = 0x40_0000;
    /// `0x2_0000`: gold.
    pub const GOLD: u32 = 0x2_0000;
    /// `0xff00ff00`.
    pub const GREEN_RGBA: [u8; 4] = [0x00, 0xff, 0x00, 0xff];
    /// `0xffed1c24`.
    pub const RED_RGBA: [u8; 4] = [0xed, 0x1c, 0x24, 0xff];
    /// `0xffaf78ff`.
    pub const PURPLE_RGBA: [u8; 4] = [0xaf, 0x78, 0xff, 0xff];
    /// `0xffffd232`.
    pub const GOLD_RGBA: [u8; 4] = [0xff, 0xd2, 0x32, 0xff];
    /// `0xffffffff`.
    pub const WHITE: [u8; 4] = [0xff; 4];
}

/// The option "Show item rarity border". The account default is off; the host
/// passes the value in [`SlotItem::rarity_border`].
pub const RARITY_BORDER_TEXT: u32 = 0x1_87bf;

/// The background colour for an item's flags.
#[must_use]
pub const fn background_tint(flags: u32) -> [u8; 4] {
    if flags & tint::GREEN_OR_RED != 0 {
        if flags & tint::RED == 0 {
            tint::GREEN_RGBA
        } else {
            tint::RED_RGBA
        }
    } else if flags & tint::PURPLE != 0 {
        tint::PURPLE_RGBA
    } else if flags & tint::GOLD != 0 {
        tint::GOLD_RGBA
    } else {
        tint::WHITE
    }
}

/// The style word a carried bag's slot has: the stack count and nothing
/// else. Bits `0x3` would skip the background, `0x1000` / `0x4` pick its
/// cell.
pub const SLOT_IMAGE_FLAGS: u32 = STACK_COUNT;
/// [`style::STACK_COUNT`].
const STACK_COUNT: u32 = style::STACK_COUNT;

/// The background's texture translate for the image's style word: state 2
/// with `0x1000`, else 3 with bit 2, else 0; column `state` (less 2 past 1),
/// row `state & 2`.
#[must_use]
pub fn background_offset(flags: u32) -> [f32; 2] {
    let state: u8 = if flags & style::LIGHT != 0 {
        2
    } else if flags & style::RED != 0 {
        3
    } else {
        0
    };
    cell_offset(state)
}

/// The overlay's state for the style word: 3 with [`style::RED`], else 2 with
/// [`style::FADED`], else 1 with [`style::LIT`], else 0 (the empty cell, which
/// Eden does not draw).
#[must_use]
pub const fn overlay_state(flags: u32) -> u8 {
    if flags & style::RED != 0 {
        3
    } else if flags & style::FADED != 0 {
        2
    } else if flags & style::LIT != 0 {
        1
    } else {
        0
    }
}

/// A background / overlay cell's texture translate: column `state` (less 2
/// past 1), row `state & 2`, plus the half texel.
fn cell_offset(state: u8) -> [f32; 2] {
    let col = if state > 1 {
        state.saturating_sub(2)
    } else {
        state
    };
    let row = if state & 2 != 0 { BG_CELL_V } else { 0.0 };
    [
        f32::from(col) * BG_CELL_U + BG_HALF_TEXEL,
        row + BG_HALF_TEXEL,
    ]
}

/// The stack count's digits, most significant first: none under 2, at most
/// three (the count is at most 250).
#[must_use]
#[allow(clippy::integer_division, reason = "decimal digits")]
pub fn stack_digits(count: u16) -> Vec<u8> {
    /// Three digits are shown.
    const MAX_SHOWN: u16 = 999;
    if count < MIN_SHOWN_COUNT {
        return Vec::new();
    }
    let n = count.min(MAX_SHOWN);
    let digit = |v: u16| u8::try_from(v % 10).unwrap_or(0);
    match n {
        0..=9 => vec![digit(n)],
        10..=99 => vec![digit(n / 10), digit(n)],
        _ => vec![digit(n / 100), digit(n / 10), digit(n)],
    }
}

/// A bag page's column count for a page `width` wide.
#[must_use]
pub fn columns(width: Unit) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "floored, clamped non-negative"
    )]
    let fit = (width / SLOT_PITCH).floor().max(0.0) as u32;
    fit.max(MIN_COLUMNS)
}

/// A bag page's size for `slots` in `cols` columns, the header band
/// included.
#[must_use]
pub fn bag_size(cols: u32, slots: usize) -> [Unit; 2] {
    let cols = cols.max(1);
    let n = u32::try_from(slots).unwrap_or(u32::MAX);
    let rows = n.div_ceil(cols);
    let w = to_unit(cols) * SLOT_PITCH + PAGE_PAD;
    let h = if rows == 0 {
        1.0
    } else {
        to_unit(rows) * ROW_PITCH + PAGE_PAD
    };
    [w, HEADER_HEIGHT + h]
}

/// Slot `i`'s rect in the page, top-down.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "row and column of slot i; cols ≥ 1"
)]
pub fn slot_rect(i: usize, cols: u32) -> Rect {
    let cols = cols.max(1);
    let i = u32::try_from(i).unwrap_or(u32::MAX);
    let (row, col) = (i / cols, i % cols);
    Rect::new(
        SLOT_MARGIN + to_unit(col) * SLOT_PITCH,
        HEADER_HEIGHT + SLOT_MARGIN + to_unit(row) * ROW_PITCH,
        SLOT_SIZE[0],
        SLOT_SIZE[1],
    )
}

#[allow(clippy::cast_precision_loss, reason = "small counts")]
fn to_unit(v: u32) -> Unit {
    v as Unit
}

/// One occupied slot as the item image draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotItem {
    /// The model file id (its UI impostor is the icon).
    pub file_id: u32,
    /// The stack count.
    pub quantity: u16,
    /// The item's flags.
    pub flags: u32,
    /// The dye colour word.
    pub color: u16,
    /// Item material id.
    pub material: u8,
    /// GWToolbox's inventory overlay: an outline in this colour.
    pub highlight: Option<[u8; 4]>,
    /// The rarity border option: the background takes the rarity tint.
    pub rarity_border: bool,
}

impl SlotItem {
    /// GWToolbox's `Resources::GetItemImage(model_file_id)`: one of
    /// `file_id`'s item, undyed, no count, no outline.
    #[must_use]
    pub const fn model_image(file_id: u32) -> Self {
        Self {
            file_id,
            quantity: 1,
            flags: 0,
            color: 0,
            material: 0,
            highlight: None,
            rarity_border: false,
        }
    }
}

/// The overlay outline's width (`ImDrawList::AddRect`'s default 1 px, in
/// frame units).
const HIGHLIGHT_WIDTH: Unit = 1.0;

/// GWToolbox's `HighlightFrame`: a rect outline round `rect`.
fn draw_outline(out: &mut DrawList, rect: Rect, scale: &UiScale, colour: [u8; 4]) {
    let w = HIGHLIGHT_WIDTH;
    for edge in [
        Rect::new(rect.x, rect.y, rect.w, w),
        Rect::new(rect.x, rect.y + rect.h - w, rect.w, w),
        Rect::new(rect.x, rect.y, w, rect.h),
        Rect::new(rect.x + rect.w - w, rect.y, w, rect.h),
    ] {
        skin::solid(out, edge, scale, colour);
    }
}

/// One bag page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BagView {
    /// The slots; `None` is empty.
    pub slots: Vec<Option<SlotItem>>,
    /// The header's title: the bag item's name (carried bags only); `None` draws
    /// none.
    pub title: Option<StringKey>,
}

/// What the window shows: the listed bags that exist, in slot order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InventoryView {
    /// The bag pages.
    pub bags: Vec<BagView>,
}

/// What the slot draws under its item: the silhouette list's cell on its sheet,
/// and whether the item image keeps its background.
#[derive(Clone, Copy, Debug)]
pub struct SlotArt {
    /// The silhouette cell, drawn while the slot is empty.
    pub cell: skin::ImageCell,
    /// The silhouette sheet's file.
    pub sheet: u32,
    /// Style bits `0x3` skip the background: bit 1 for cells `0xd` / `0x10`,
    /// bit 0 for a cell other than `0xf` while the slot is empty. So the
    /// background shows only under an item whose cell is neither `0xd` nor
    /// `0x10`.
    pub background_with_item: bool,
}

/// One slot's item image at `rect` (frame units, top-down) with image style
/// `flags` ([`style`]; a bag slot's is [`SLOT_IMAGE_FLAGS`]): the background
/// cell, tinted by `item`'s flags unless the style picks a light or red cell;
/// the icon; the overlay cell; the stack count. A bag slot (`art` `None`, cell
/// `0xf`) always has the background; the slot with [`SlotArt`] has it only as
/// [`SlotArt::background_with_item`] says, or with [`style::LIGHT`].
pub fn draw_slot(
    item: Option<&SlotItem>,
    art: Option<SlotArt>,
    flags: u32,
    rect: Rect,
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    let s = rect.h * MODEL_SCALE;
    let bottom = rect.y + rect.h;
    let background = flags & style::NO_BACKGROUND == 0
        && (flags & style::LIGHT != 0
            || art.is_none_or(|a| item.is_some() && a.background_with_item));
    // The background's quad, which the overlay shares.
    let model = Rect::new(
        rect.x,
        bottom - BG_MODEL[1] * s,
        BG_MODEL[0] * s,
        BG_MODEL[1] * s,
    );
    if let Some((tex, _)) = res.image(BACKGROUND_ART).filter(|_| background) {
        let [u0, v0] = background_offset(flags);
        let quad = model;
        // The colour: white for the light and red cells or no item, else the
        // rarity tint with the rarity border option.
        let colour = match item {
            Some(i) if i.rarity_border && flags & (style::LIGHT | style::RED) == 0 => {
                background_tint(i.flags)
            }
            _ => tint::WHITE,
        };
        out.push_quad(
            scale.to_device(quad),
            [u0, v0, u0 + BG_UV[0], v0 + BG_UV[1]],
            tex,
            colour,
            Blend::Alpha,
        );
    }
    let Some(item) = item else {
        // The silhouette while the slot is empty, over the slot's own rect.
        if let Some(a) = art {
            skin::image(
                out,
                res,
                a.sheet,
                Some(a.cell),
                rect,
                scale,
                tint::WHITE,
                Blend::Alpha,
            );
        }
        draw_overlay(flags, model, out, res, scale);
        return;
    };
    // The icon over `0.8125 × 1` model units, UVs `0..0.8125 × 0..1`.
    let dye = ItemDye {
        flags: item.flags,
        color: item.color,
        material: item.material,
    };
    if let Some((tex, _)) = res.item_icon(item.file_id, dye) {
        let quad = Rect::new(
            rect.x,
            bottom - ICON_MODEL[1] * s,
            ICON_MODEL[0] * s,
            ICON_MODEL[1] * s,
        );
        let alpha = if flags & style::FADED != 0 {
            FADED_ALPHA
        } else {
            u8::MAX
        };
        out.push_quad(
            scale.to_device(quad),
            [0.0, 0.0, ICON_MODEL[0], ICON_MODEL[1]],
            tex,
            [u8::MAX, u8::MAX, u8::MAX, alpha],
            Blend::Alpha,
        );
    }
    draw_overlay(flags, model, out, res, scale);
    if let Some(colour) = item.highlight {
        draw_outline(out, rect, scale, colour);
    }
    if flags & STACK_COUNT != 0 {
        draw_stack_count(item.quantity, rect, out, res, scale);
    }
}

/// `quantity`'s digits on the image at `rect`.
fn draw_stack_count(
    quantity: u16,
    rect: Rect,
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    let s = rect.h * MODEL_SCALE;
    let bottom = rect.y + rect.h;
    let digits = stack_digits(quantity);
    if digits.is_empty() {
        return;
    }
    let Some((tex, _)) = res.image(DIGITS_ART) else {
        return;
    };
    for (&d, &left) in digits.iter().zip(&DIGIT_LEFT) {
        let d = u32::from(d);
        let u0 = to_unit(d % DIGITS_PER_ROW) * DIGIT_CELL / DIGIT_SHEET[0];
        #[allow(clippy::integer_division, reason = "the digit's row in the sheet")]
        let v0 = to_unit(d / DIGITS_PER_ROW) * DIGIT_CELL / DIGIT_SHEET[1];
        let quad = Rect::new(
            rect.x + left * s,
            bottom - DIGIT_TOP * s,
            DIGIT_SIDE * s,
            DIGIT_SIDE * s,
        );
        out.push_quad(
            scale.to_device(quad),
            [
                u0,
                v0,
                u0 + DIGIT_CELL / DIGIT_SHEET[0],
                v0 + DIGIT_CELL / DIGIT_SHEET[1],
            ],
            tex,
            tint::WHITE,
            Blend::Alpha,
        );
    }
}

/// The overlay over the icon: [`OVERLAY_ART`]'s cell for the style, on the
/// background's quad `model`; state 0 is empty.
fn draw_overlay(flags: u32, model: Rect, out: &mut DrawList, res: &mut Resources, scale: &UiScale) {
    let state = overlay_state(flags);
    if state == 0 {
        return;
    }
    let Some((tex, _)) = res.image(OVERLAY_ART) else {
        return;
    };
    let [u0, v0] = cell_offset(state);
    out.push_quad(
        scale.to_device(model),
        [u0, v0, u0 + BG_UV[0], v0 + BG_UV[1]],
        tex,
        tint::WHITE,
        Blend::Alpha,
    );
}

/// What a bag page's input asked for, until [`InventoryBags::notify`] takes
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BagAction {
    /// A right click on the slot: its menu.
    Menu(usize),
    /// A double click on the slot.
    Use(usize),
    /// The slot's item dragged and released at this absolute point.
    Drop(usize, [Unit; 2]),
    /// A press released on the slot's item before it became
    /// a drag (GWToolbox's `ItemClickCallback` `MouseClick`); the host
    /// decides what a click does (nothing, unless GWToolbox's Ctrl+click
    /// move is on).
    Click(usize),
}

/// The pointer travel, frame units, at which a press on an item is a drag
/// (`dx² + dy² >= 9` from the press): the source slot turns light and the drag
/// image follows the pointer ([`page_feedback`]).
pub const DRAG_START: Unit = 3.0;

/// One bag page: the header (storage pages have none) and its slots.
#[derive(Debug)]
pub struct BagFrame {
    bag: BagView,
    cols: u32,
    /// The header band's height: [`HEADER_HEIGHT`], or 0 without one.
    top: Unit,
    /// The page's size over its own: 1, or what the mobile page makes of it.
    scale: f32,
    /// The slot whose item the mobile page's action list is for, lit.
    selected: Option<usize>,
    /// The pending action.
    action: Option<BagAction>,
    /// A primary press on an item: its slot, where (absolute), and the
    /// pointer since (absolute).
    press: Option<(usize, [Unit; 2], [Unit; 2])>,
    /// The press moved past [`DRAG_START`]: its item is dragged.
    dragging: bool,
    /// The slot a drag over this page lights ([`style::LIT`]).
    lit: Option<usize>,
    /// The kit's slot while its tool drag is on ([`style::LIGHT`],
    /// [`set_tool_marks`]).
    tool_source: Option<usize>,
    /// Sounds for the page ([`play_on_page`]).
    sounds: Vec<UiSound>,
    /// Its slots take no drop: a drag source only, as the unclaimed items
    /// dialog's.
    no_target: bool,
    /// Slot 0's corner from the page's: [`SLOT_MARGIN`], or 0 where the
    /// slots stand at the page's corner (the unclaimed items dialog's).
    inset: Unit,
    /// The header title's text slot ([`BagView::title`]).
    title: std::cell::RefCell<Option<TextSlot>>,
}

impl BagFrame {
    /// A page with the header band (`header`) or without.
    fn new(header: bool) -> Self {
        Self {
            bag: BagView::default(),
            cols: MIN_COLUMNS,
            top: if header { HEADER_HEIGHT } else { 0.0 },
            scale: 1.0,
            selected: None,
            action: None,
            press: None,
            dragging: false,
            lit: None,
            tool_source: None,
            sounds: Vec::new(),
            no_target: false,
            inset: SLOT_MARGIN,
            title: std::cell::RefCell::new(None),
        }
    }

    /// The header's title in its band: style 1, soft shadow, the title
    /// colour, between the [`HEADER_TEXT_INSET`]s, one line v-centred
    /// (**Assumed**: the window caption's layout `0x14`).
    fn draw_title(&self, r: Rect, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(key) = self.bag.title else {
            return;
        };
        let mut slot = self.title.borrow_mut();
        let slot = match slot.as_mut() {
            Some(s) => {
                s.set_key(key);
                s
            }
            None => slot.insert(TextSlot::new(key)),
        };
        let Some((title, generation)) = shown(slot, res.strings()) else {
            return;
        };
        let values = title.slots();
        let band = Rect::new(
            r.x + HEADER_TEXT_INSET,
            r.y,
            (r.w - 2.0 * HEADER_TEXT_INSET).max(0.0),
            HEADER_HEIGHT * self.scale,
        );
        let req = TextRequest {
            text: title.rich(),
            rect: band,
            style: HEADER_TEXT_STYLE,
            extra_effects: effect::SOFT_SHADOW,
            colour: Some(TITLE_COLOUR),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &values,
            frame: view.id,
            generation,
        };
        text::text(out, res, &req, view.scale);
    }

    /// The dragged slot, while a drag is on.
    fn dragged(&self) -> Option<usize> {
        self.press
            .filter(|_| self.dragging)
            .map(|(slot, _, _)| slot)
    }

    /// Slot `i`'s image style: the bag slots' ([`SLOT_IMAGE_FLAGS`]), light
    /// while its item is dragged, lit while a drag over it is accepted.
    fn slot_style(&self, i: usize) -> u32 {
        let mut flags = SLOT_IMAGE_FLAGS;
        if self.dragged() == Some(i) || self.tool_source == Some(i) {
            flags |= style::LIGHT;
        }
        if self.lit == Some(i) || self.selected == Some(i) {
            flags |= style::LIT;
        }
        flags
    }

    /// Slot `i`'s rect in the page.
    fn rect(&self, i: usize) -> Rect {
        let to_inset = self.inset - SLOT_MARGIN;
        let r = slot_rect(i, self.cols).translate([to_inset, self.top - HEADER_HEIGHT + to_inset]);
        let k = self.scale;
        Rect::new(r.x * k, r.y * k, r.w * k, r.h * k)
    }

    /// The occupied slot under `local` (frame-local), if any.
    fn item_at(&self, local: [Unit; 2]) -> Option<usize> {
        let slot = self.slot_at(local)?;
        self.bag.slots.get(slot)?.as_ref().map(|_| slot)
    }

    /// The slot under `local`, occupied or not.
    fn slot_at(&self, local: [Unit; 2]) -> Option<usize> {
        (0..self.bag.slots.len()).find(|&i| self.rect(i).hit(local))
    }
}

/// Page `page`'s occupied slot under the pointer and its absolute rect.
pub(crate) fn hovered_page_item(tree: &mut Tree, page: FrameId) -> Option<(usize, Rect)> {
    let point = tree.pointer()?;
    let at = tree.abs_rect(page)?;
    let frame = tree.control_mut::<BagFrame>(page)?;
    let slot = frame.item_at([point[0] - at.x, point[1] - at.y])?;
    Some((slot, frame.rect(slot).translate([at.x, at.y])))
}

/// The box behind a page's slots, over the whole of `rect`: every bag page,
/// storage pane and material storage has it.
pub(crate) fn page_box(rect: Rect, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
    skin::nine_slice(
        out,
        res,
        BOX_ART,
        rect,
        view.scale,
        tint::WHITE,
        Blend::Alpha,
    );
}

impl Control for BagFrame {
    fn kind(&self) -> &'static str {
        "inventory_bag"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        // Slots at the page's corner leave no room for the box.
        if self.inset > 0.0 {
            let top = self.top * self.scale;
            let under = Rect::new(r.x, r.y + top, r.w, (r.h - top).max(0.0));
            page_box(under, view, out, res);
        }
        if self.top > 0.0 {
            let header = Rect::new(
                r.x + HEADER_INSET,
                r.y - HEADER_RISE,
                (r.w - 2.0 * HEADER_INSET).max(0.0),
                HEADER_RISE + HEADER_HEIGHT * self.scale,
            );
            skin::nine_slice(
                out,
                res,
                HEADER_ART,
                header,
                view.scale,
                tint::WHITE,
                Blend::Alpha,
            );
            self.draw_title(r, view, out, res);
        }
        for (i, slot) in self.bag.slots.iter().enumerate() {
            let rect = self.rect(i).translate([r.x, r.y]);
            let flags = self.slot_style(i);
            draw_slot(slot.as_ref(), None, flags, rect, out, res, view.scale);
        }
    }

    /// A press on an item may become a drag; its release past
    /// [`DRAG_START`] drops the item where the pointer is.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(local) => {
                let abs = [view.rect.x + local[0], view.rect.y + local[1]];
                self.press = self.item_at(local).map(|slot| (slot, abs, abs));
                self.dragging = false;
                None
            }
            FrameEvent::Drag(abs) => {
                if let Some(p) = self.press.as_mut() {
                    p.2 = abs;
                    self.dragging |= (abs[0] - p.1[0]).hypot(abs[1] - p.1[1]) >= DRAG_START;
                }
                None
            }
            FrameEvent::Release { .. } => {
                self.dragging = false;
                self.lit = None;
                let (slot, from, to) = self.press.take()?;
                let travel = (to[0] - from[0]).hypot(to[1] - from[1]);
                self.action = Some(if travel >= DRAG_START {
                    BagAction::Drop(slot, to)
                } else {
                    BagAction::Click(slot)
                });
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }

    /// A right click released over an item asks for its menu; a double
    /// click on one uses it.
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        let action = match ev.button {
            MouseButton::Secondary if !ev.pressed && ev.inside => {
                BagAction::Menu(self.item_at(ev.pos)?)
            }
            MouseButton::Primary if ev.pressed && ev.double => {
                BagAction::Use(self.item_at(ev.pos)?)
            }
            _ => return None,
        };
        self.action = Some(action);
        Some(Notify::Activated(view.id))
    }

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }

    fn takes_other_buttons(&self) -> bool {
        true
    }
}

/// A kit's tool drag on bag page `page`: the kit's slot `source` light and
/// the slot `lit` that takes the tool lit. Call after [`page_feedback`], which
/// clears the lit slot.
pub fn set_tool_marks(tree: &mut Tree, page: FrameId, source: Option<usize>, lit: Option<usize>) {
    if let Some(f) = tree.control_mut::<BagFrame>(page) {
        f.tool_source = source;
        f.lit = lit;
    }
}

/// The slot under `point` (absolute) on bag page `page`, occupied or not.
pub fn page_slot_at(tree: &mut Tree, page: FrameId, point: [Unit; 2]) -> Option<usize> {
    let at = tree.abs_rect(page)?;
    if !at.hit(point) {
        return None;
    }
    tree.control_mut::<BagFrame>(page)?
        .slot_at([point[0] - at.x, point[1] - at.y])
}

/// Queues `sound` on bag page `page`.
pub fn play_on_page(tree: &mut Tree, page: FrameId, sound: UiSound) {
    if let Some(f) = tree.control_mut::<BagFrame>(page) {
        f.sounds.push(sound);
    }
}

/// The item a drag carries, drawn under the pointer
/// ([`draw_drag_image`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragImage {
    /// The item.
    pub item: SlotItem,
}

/// Each frame over the bag pages `pages` (any window's, so a drag lights a
/// slot of another): while a page drags an item, the slot under the pointer
/// lights unless it holds the dragged item, and the source page's cursor says
/// whether a slot takes it; otherwise a page shows [`HOVER_CURSOR`] over an
/// occupied slot. The answer is the drag's image. **Pending:** the other
/// windows' targets (equip slots, the merchant, the trash) light nothing and
/// take the refusal cursor.
pub fn page_feedback(tree: &mut Tree, pages: &[FrameId]) -> Option<DragImage> {
    page_marks(tree, pages, None).image
}

/// What [`page_marks`] found: the page dragging an item and its slot, the
/// drag's image, and whether a page slot takes the drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageMarks {
    /// The page whose item is dragged, and the slot.
    pub source: Option<(FrameId, usize)>,
    /// The drag's image (a page's item, or the outside one).
    pub image: Option<DragImage>,
    /// A page slot under the pointer takes it.
    pub accepted: bool,
}

/// [`page_feedback`] with `outside`, the item of a drag that started off the
/// pages (an equip slot's): a page slot under the pointer lights for it as for
/// a page's own drag (any slot not holding the dragged item; the refusal of an
/// equipped item over an occupied slot is not known for the bag pages and not
/// applied). The caller sets the source's cursor when the drag is outside.
pub fn page_marks(tree: &mut Tree, pages: &[FrameId], outside: Option<SlotItem>) -> PageMarks {
    let pointer = tree.pointer();
    let source = pages.iter().enumerate().find_map(|(n, &id)| {
        let f = tree.control_mut::<BagFrame>(id)?;
        let slot = f.dragged()?;
        let item = (*f.bag.slots.get(slot)?)?;
        Some((n, slot, item))
    });
    let dragging = source.is_some() || outside.is_some();
    let mut accepted = false;
    for (n, &id) in pages.iter().enumerate() {
        let at = tree.abs_rect(id);
        let under = match (pointer, at) {
            (Some(p), Some(at)) if at.hit(p) => tree.control_mut::<BagFrame>(id).and_then(|f| {
                f.slot_at([p[0] - at.x, p[1] - at.y])
                    .map(|s| (s, f.bag.slots.get(s).is_some_and(Option::is_some)))
            }),
            _ => None,
        };
        let target = tree
            .control_mut::<BagFrame>(id)
            .is_some_and(|f| !f.no_target);
        let lit = match source {
            Some((from, slot, _)) => under.map(|(s, _)| s).filter(|&s| from != n || s != slot),
            None => under.map(|(s, _)| s).filter(|_| outside.is_some()),
        }
        .filter(|_| target);
        accepted |= lit.is_some();
        if let Some(f) = tree.control_mut::<BagFrame>(id) {
            f.lit = lit;
        }
        if !dragging {
            let hand = under.is_some_and(|(_, occupied)| occupied);
            tree.set_cursor(id, hand.then_some(HOVER_CURSOR));
        }
    }
    let Some((from, slot, item)) = source else {
        return PageMarks {
            source: None,
            image: outside.map(|item| DragImage { item }),
            accepted,
        };
    };
    let cursor = if accepted {
        DRAG_ACCEPT_CURSOR
    } else {
        DRAG_REFUSE_CURSOR
    };
    if let Some(&id) = pages.get(from) {
        tree.set_cursor(id, Some(cursor));
    }
    PageMarks {
        source: pages.get(from).map(|&id| (id, slot)),
        image: Some(DragImage { item }),
        accepted,
    }
}

/// The drag cursor for a drag some target takes (`accepted`) or none does.
#[must_use]
pub const fn drag_cursor(accepted: bool) -> CursorKind {
    if accepted {
        DRAG_ACCEPT_CURSOR
    } else {
        DRAG_REFUSE_CURSOR
    }
}

/// The drag image: `image`'s item at [`DRAG_IMAGE_SIZE`],
/// [`DRAG_IMAGE_OFFSET`] up-left of `pointer` (absolute), style
/// [`DRAG_IMAGE_STYLE`].
pub fn draw_drag_image(
    image: &DragImage,
    pointer: [Unit; 2],
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
) {
    let rect = Rect::new(
        pointer[0] - DRAG_IMAGE_OFFSET[0],
        pointer[1] - DRAG_IMAGE_OFFSET[1],
        DRAG_IMAGE_SIZE[0],
        DRAG_IMAGE_SIZE[1],
    );
    draw_slot(
        Some(&image.item),
        None,
        DRAG_IMAGE_STYLE,
        rect,
        out,
        res,
        scale,
    );
}

/// The open window.
#[derive(Debug)]
pub struct InventoryBags {
    /// The dialog.
    pub window: FrameId,
    view: FrameId,
    bags: Vec<FrameId>,
}

/// The trash can, 32 × 32.
pub const TRASH_ART: u32 = 122_676;
/// The trash's side (the 32 × 32 art).
pub const TRASH_SIZE: Unit = 32.0;

/// The trash: the trash can, a drop target for items.
#[derive(Debug, Default)]
pub struct TrashFrame;

impl Control for TrashFrame {
    fn kind(&self) -> &'static str {
        "inventory_trash"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::image(
            out,
            res,
            TRASH_ART,
            None,
            view.rect,
            view.scale,
            tint::WHITE,
            Blend::Alpha,
        );
    }
}

impl InventoryBags {
    /// Opens the window for `view` at the form's rect, as tall as its bags
    /// (the form's height 0), within [`WINDOW_MIN`] and the maximum
    /// ([`max_height`]).
    pub fn open(tree: &mut Tree, view: &InventoryView) -> Self {
        let root = tree.root();
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let width = WINDOW_RECT.w.max(WINDOW_MIN[0]);
        let page_w =
            (width - left - right - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP).max(0.0);
        let slots: Vec<usize> = view.bags.iter().map(|b| b.slots.len()).collect();
        let max = [
            WINDOW_MAX[0],
            max_height(top + bottom, &slots, columns(page_w)),
        ];
        let content = stacked(&slots, columns(page_w));
        // Only the list: no trash here (the trash is the bag strip's).
        let height = (top + bottom + content).clamp(WINDOW_MIN[1], max[1]);
        let rect = Rect::new(WINDOW_RECT.x, WINDOW_RECT.y, width, height);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, top),
                super::window_styles::WindowKind::Dialog(0x26),
                WINDOW_MIN,
            )
            .with_max(max),
        );
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("InvAggregate"));
        // `InvAggregate` lock `lt`.
        tree.anchor_window(
            window,
            super::layout::WindowKey(0x44),
            super::layout::frame_flags::LEFT | super::layout::frame_flags::TOP,
        );
        let mut list = ScrollView::new(0.0);
        list.set_increment(VIEW_INCREMENT);
        let view_id = tree.add(window, FrameSpec::new(Rect::default(), Box::new(list)));
        let mut out = Self {
            window,
            view: view_id,
            bags: Vec::new(),
        };
        out.update(tree, view);
        out
    }

    /// Re-projects `view`: one page per bag.
    pub fn update(&mut self, tree: &mut Tree, view: &InventoryView) {
        while self.bags.len() > view.bags.len() {
            if let Some(id) = self.bags.pop() {
                tree.remove(id);
            }
        }
        while self.bags.len() < view.bags.len() {
            let id = tree.add(
                self.view,
                FrameSpec::new(Rect::default(), Box::new(BagFrame::new(true))),
            );
            self.bags.push(id);
        }
        for (&id, bag) in self.bags.iter().zip(&view.bags) {
            if let Some(f) = tree.control_mut::<BagFrame>(id) {
                // A press on a slot whose content changed ends: its release
                // would move whatever the slot now holds.
                if let Some((slot, _, _)) = f.press
                    && f.bag.slots.get(slot) != bag.slots.get(slot)
                {
                    f.press = None;
                    f.dragging = false;
                }
                f.bag.clone_from(bag);
            }
        }
        let before = self.max_size(tree);
        self.layout(tree);
        // Bags that came after a taller saved size was cut: placed again.
        if self.max_size(tree)[1] > before[1] {
            tree.place_window(self.window);
            self.layout(tree);
        }
    }

    /// The size the grip and a restored saved size stop at, as last laid out.
    fn max_size(&self, tree: &Tree) -> [Unit; 2] {
        tree.nonclient(self.window).map_or(WINDOW_MAX, |nc| nc.max)
    }

    /// Places the view and the pages for the window's current size.
    pub fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let client = Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        );
        set_rect(tree, self.view, client);
        let page_w = (client.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP).max(0.0);
        let cols = columns(page_w);
        let mut y = 0.0;
        let mut counts = Vec::with_capacity(self.bags.len());
        for &id in &self.bags {
            let slots = tree.control_mut::<BagFrame>(id).map_or(0, |f| {
                f.cols = cols;
                f.bag.slots.len()
            });
            counts.push(slots);
            let [w, h] = bag_size(cols, slots);
            set_rect(tree, id, Rect::new(0.0, y, w, h));
            y += h + BAG_GAP;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            let content = stacked(&counts, cols);
            let fits = content <= client.h + ROUNDING;
            v.set_content_height(if fits { content.min(client.h) } else { content });
        }
        // A window that is already taller (fewer rows since it was widened)
        // keeps its height.
        if let Some(nc) = tree.nonclient(self.window) {
            let max = max_height(top + bottom, &counts, cols).max(frame.h);
            if nc.max[1].to_bits() != max.to_bits() {
                tree.set_nonclient(self.window, Some(nc.with_max([WINDOW_MAX[0], max])));
            }
        }
    }

    /// A notify from the tree: a slot's right click, a pick in the slot
    /// menu ([`Self::open_menu`]), or anything else passed on.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> InventoryNotify {
        let Notify::Activated(id) = n else {
            return InventoryNotify::Pass(n);
        };
        if let Some(bag) = self.bags.iter().position(|&b| b == id) {
            let action = tree.control_mut::<BagFrame>(id).and_then(|f| {
                let a = f.action.take()?;
                let slot = match a {
                    BagAction::Menu(s)
                    | BagAction::Use(s)
                    | BagAction::Drop(s, _)
                    | BagAction::Click(s) => s,
                };
                Some((a, f.rect(slot)))
            });
            let at = tree.abs_rect(id);
            return match (action, at) {
                (Some((BagAction::Menu(slot), rect)), Some(at)) => InventoryNotify::SlotMenu {
                    bag,
                    slot,
                    at: rect.translate([at.x, at.y]),
                },
                (Some((BagAction::Use(slot), _)), _) => InventoryNotify::Use { bag, slot },
                (Some((BagAction::Click(slot), _)), _) => InventoryNotify::Click { bag, slot },
                (Some((BagAction::Drop(slot, point), _)), _) => {
                    match self.slot_under(tree, point) {
                        Some((to_bag, to_slot)) => InventoryNotify::Move {
                            bag,
                            slot,
                            to_bag,
                            to_slot,
                        },
                        None => InventoryNotify::DropElsewhere { bag, slot, point },
                    }
                }
                _ => InventoryNotify::Consumed,
            };
        }
        let menu = tree
            .control_mut::<DropListPopup>(id)
            .map(|p| p.owner())
            .is_some_and(|owner| self.bags.contains(&owner));
        if !menu {
            return InventoryNotify::Pass(n);
        }
        let picked = tree
            .control_mut::<DropListPopup>(id)
            .and_then(DropListPopup::take_picked);
        tree.close_popup(id);
        picked.map_or(InventoryNotify::Consumed, InventoryNotify::MenuPicked)
    }

    /// The bag pages' frames.
    pub fn pages(&self) -> &[FrameId] {
        &self.bags
    }

    /// The occupied slot under the pointer while a page is the hovered frame:
    /// its page, slot and absolute rect (a tip's owner).
    pub fn hovered_item(&self, tree: &mut Tree) -> Option<(usize, usize, Rect)> {
        let hovered = tree.hovered()?;
        let bag = self.bags.iter().position(|&id| id == hovered)?;
        hovered_page_item(tree, hovered).map(|(slot, rect)| (bag, slot, rect))
    }

    /// Bag page `bag`'s slot `slot`, absolute (where a
    /// slot menu opens, as a right click's does).
    pub fn slot_abs_rect(&self, tree: &mut Tree, bag: usize, slot: usize) -> Option<Rect> {
        let &id = self.bags.get(bag)?;
        let at = tree.abs_rect(id)?;
        let rect = tree.control_mut::<BagFrame>(id)?.rect(slot);
        Some(rect.translate([at.x, at.y]))
    }

    /// The bag page and slot under `point` (absolute frame units).
    pub fn slot_under(&self, tree: &mut Tree, point: [Unit; 2]) -> Option<(usize, usize)> {
        self.bags.iter().enumerate().find_map(|(bag, &id)| {
            let at = tree.abs_rect(id)?;
            let local = [point[0] - at.x, point[1] - at.y];
            let frame = tree.control_mut::<BagFrame>(id)?;
            at.hit(point)
                .then(|| frame.slot_at(local))
                .flatten()
                .map(|slot| (bag, slot))
        })
    }

    /// Opens a menu of `items` at `at` (a slot, absolute) for bag page
    /// `bag`; a menu already open on that page closes instead.
    pub fn open_menu(&self, tree: &mut Tree, bag: usize, at: Rect, items: Vec<LabelText>) {
        let Some(&owner) = self.bags.get(bag) else {
            return;
        };
        if let Some(open) = tree.popup_of(owner) {
            tree.close_popup(open);
            return;
        }
        if items.is_empty() {
            return;
        }
        let count = items.len();
        let menu = DropList::new(items, TextSource::None, 0);
        let bar = Rect::new(at.x, at.y, MENU_WIDTH, at.h);
        let size = list_size(bar, count);
        if let Some(open) = tree.open_popup(owner, size, Box::new(menu.popup(owner))) {
            let above = tree.abs_rect(open).is_some_and(|r| r.y < at.y);
            tree.set_rect(open, list_rect(bar, size, above));
        }
    }

    /// The open slot menu widened to its widest label (**OURS**: GWToolbox's
    /// fixed width clips a longer translation), kept on screen.
    pub fn measure_menu(&self, tree: &mut Tree, res: &mut super::Resources) {
        let scale = *tree.scale();
        for &owner in &self.bags {
            let Some(open) = tree.popup_of(owner) else {
                continue;
            };
            let need = tree
                .control_mut::<DropListPopup>(open)
                .and_then(|p| p.label_width(res, &scale));
            if let (Some(need), Some(r)) = (need, tree.rect(open))
                && need > r.w + 0.5
            {
                let wide = Rect { w: need, ..r };
                let placed = super::tree::spec::keep_in_view(wide, scale.screen);
                tree.set_rect(open, placed);
            }
        }
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The slot menu's width: GWToolbox's (`InventoryManager.cpp`, the context
/// menu's buttons are `250 × FontScale` wide). The game has no slot menu: only
/// the left button acts on a slot.
pub const MENU_WIDTH: Unit = 250.0;

/// What [`InventoryBags::notify`] made of a notify.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InventoryNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled; nothing to do.
    Consumed,
    /// A right click on slot `slot` of bag page `bag`, at `at` (absolute).
    SlotMenu {
        /// The bag page (the view's order).
        bag: usize,
        /// The slot.
        slot: usize,
        /// The slot's rect, absolute frame units.
        at: Rect,
    },
    /// The open menu's row `0..`.
    MenuPicked(usize),
    /// A double click on slot `slot` of bag page `bag`.
    Use {
        /// The bag page.
        bag: usize,
        /// The slot.
        slot: usize,
    },
    /// A click (no drag) on the item at slot `slot` of bag
    /// page `bag`.
    Click {
        /// The bag page.
        bag: usize,
        /// The slot.
        slot: usize,
    },
    /// The item at (`bag`, `slot`) dropped outside this window's slots, at
    /// `point` (absolute): another window's target, or nothing.
    DropElsewhere {
        /// The bag page.
        bag: usize,
        /// The slot.
        slot: usize,
        /// Where.
        point: [Unit; 2],
    },
    /// The item at (`bag`, `slot`) dropped on the trash.
    Destroy {
        /// The bag page.
        bag: usize,
        /// The slot.
        slot: usize,
    },
    /// The item at (`bag`, `slot`) dropped on (`to_bag`, `to_slot`).
    Move {
        /// The bag page it left.
        bag: usize,
        /// Its slot.
        slot: usize,
        /// The bag page it was dropped on.
        to_bag: usize,
        /// The slot it was dropped on.
        to_slot: usize,
    },
}

/// The list's scroll increment.
const VIEW_INCREMENT: i32 = 2;

/// Bags this little taller than the view still fit it: what the interface
/// size's rounding makes.
const ROUNDING: Unit = 0.5;

/// The height of bags of `slots` slots each in `cols` columns, stacked: the
/// gap after the last one does not count.
fn stacked(slots: &[usize], cols: u32) -> Unit {
    let bags = slots.iter().map(|&n| bag_size(cols, n)[1] + BAG_GAP);
    (bags.sum::<Unit>() - BAG_GAP).max(0.0)
}

/// The tallest the window gets with `borders` above and below its bags:
/// [`WINDOW_MAX`]'s. **OURS**: more when the bags need it, so that every
/// window can lose its scroll bar; the tree keeps it on the screen.
fn max_height(borders: Unit, slots: &[usize], cols: u32) -> Unit {
    WINDOW_MAX[1].max(borders + stacked(slots, cols))
}

/// Sets `id`'s rect when it changed.
fn set_rect(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}
