//! The dye swatches: their art, their controls, the mix and the dye picker.

use super::super::inventory::style as image_style;
use super::super::screens::char_create::body::{
    SWATCH_ART, SWATCH_IDLE, SWATCH_IDLE_SCALE, SWATCH_LIT, SWATCH_SHEET, SWATCH_TEXELS,
    stage_dye_swatches, stage_mix_swatch,
};
use super::super::skin::ImageCell;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit, skin,
};
use super::ITEM_COLORS;
use super::{
    DYE_BITS, DYE_MASK, DYE_NONE, DYE_SLOTS, MIX_IMAGE_BASE, PICKER_DYES, SWATCH_IMAGE_BASE, inside,
};

/// The mix's arrow is the client's plain right arrow, cell 1 of the health and energy bars' rate
/// arrows (file 31522, [`super::super::stat_globe::ARROW_ART`]), at its native 10 × 16, centred in
/// the row's arrow slot.
const MIX_ARROW_CELL: u32 = 1;

/// The selected swatch's light cell beyond the swatch (**OURS**).
const PICKED_PAD: Unit = 3.0;

/// Where the light cell's tray begins, a share of the cell's height
/// (rows 27..63 of 63 of `fileId 108152` carry it).
const PICKED_TRAY_TOP: f32 = 27.0 / 63.0;

/// The picker's columns, cell and inset (**OURS**).
const PICKER_COLUMNS: u8 = 7;

#[allow(clippy::cast_precision_loss, reason = "32")]
const PICKER_CELL: Unit = SWATCH_TEXELS as Unit;

pub(super) const PICKER_PAD: Unit = 6.0;

/// Stages the swatches ([`SWATCH_IMAGE_BASE`] + the dye colour index).
pub fn stage_swatches(res: &mut Resources) {
    let all: Vec<u8> = (0..ITEM_COLORS).collect();
    stage_dye_swatches(res, SWATCH_IMAGE_BASE, &all);
}

/// Image `image` (or its cell) over `r`, unmodulated.
pub(super) fn blit(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    image: u32,
    cell: Option<ImageCell>,
    r: Rect,
) {
    let (scale, white) = (view.scale, [0xff; 4]);
    skin::image(out, res, image, cell, r, scale, white, Blend::Alpha);
}

/// `dye`'s swatch centred in `cell`: the recoloured cell, then the frame
/// cell (lit at full size, else idle at 0.85). None draws the frame alone.
pub(super) fn draw_swatch(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    cell: Rect,
    dye: u8,
    lit: bool,
) {
    let image = (dye != DYE_NONE).then(|| SWATCH_IMAGE_BASE + u32::from(dye));
    draw_swatch_image(out, res, view, cell, image, lit);
}

/// [`draw_swatch`] over staged image `image` (`None`: the frame alone).
pub(super) fn draw_swatch_image(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    cell: Rect,
    image: Option<u32>,
    lit: bool,
) {
    let (index, scale) = if lit {
        (SWATCH_LIT, 1.0)
    } else {
        (SWATCH_IDLE, SWATCH_IDLE_SCALE)
    };
    let side = cell.w.min(cell.h) * scale;
    let r = Rect::new(
        cell.x + (cell.w - side) * 0.5,
        cell.y + (cell.h - side) * 0.5,
        side,
        side,
    );
    if let Some(image) = image {
        blit(out, res, view, image, None, r);
    }
    let frame = ImageCell {
        index,
        cell: [SWATCH_TEXELS; 2],
        sheet: SWATCH_SHEET,
    };
    blit(out, res, view, SWATCH_ART, Some(frame), r);
}

/// The selected look: the inventory's picked slot (the light cell of
/// [`super::super::inventory::BACKGROUND_ART`]), under the swatch, `PICKED_PAD`
/// beyond it.
fn draw_picked(out: &mut DrawList, res: &mut Resources, view: &FrameView<'_>, cell: Rect) {
    let Some((tex, _)) = res.image(super::super::inventory::BACKGROUND_ART) else {
        return;
    };
    let [u0, v0] = super::super::inventory::background_offset(image_style::LIGHT);
    let [du, dv] = super::super::inventory::BG_UV;
    // The tray only: the cell's art starts this far down (the slot's top is
    // the icon's, above the tray).
    let v0 = v0 + dv * PICKED_TRAY_TOP;
    let dv = dv * (1.0 - PICKED_TRAY_TOP);
    let r = Rect::new(
        cell.x - PICKED_PAD,
        cell.y - PICKED_PAD,
        cell.w + 2.0 * PICKED_PAD,
        cell.h + 2.0 * PICKED_PAD,
    );
    out.push_quad(
        view.scale.to_device(r),
        [u0, v0, u0 + du, v0 + dv],
        tex,
        [0xff; 4],
        Blend::Alpha,
    );
}

/// A dye swatch button.
#[derive(Debug)]
pub(super) struct SwatchFrame {
    pub(super) dye: u8,
    pub(super) open: bool,
}

impl Control for SwatchFrame {
    fn kind(&self) -> &'static str {
        "armory_swatch"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.open {
            draw_picked(out, res, view, view.rect);
        }
        draw_swatch(
            out,
            res,
            view,
            view.rect,
            self.dye,
            self.open || view.hovered,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// A row's dye mix, `[D1][D2][D3][D4] → [R]`: the
/// four dyes' blend as a swatch, no hover lift; all four empty, the frame
/// alone. Its image is staged on first draw as [`MIX_IMAGE_BASE`]` + the
/// colour word`. A press opens the reverse-dye picker for its row
/// (`Activated`).
#[derive(Debug, Default)]
pub(super) struct ResultFrame {
    /// The row's dyes as a colour word (one per nibble).
    pub(super) word: u16,
}

impl Control for ResultFrame {
    fn kind(&self) -> &'static str {
        "armory_dye_result"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let image = (self.word != 0).then(|| MIX_IMAGE_BASE + u32::from(self.word));
        if let Some(key) = image
            && res.image(key).is_none()
        {
            stage_mix_swatch(res, key, self.word);
        }
        draw_swatch_image(out, res, view, view.rect, image, false);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// The mix's arrow icon centred in `slot` ([`MIX_ARROW_CELL`]).
pub(super) fn draw_mix_arrow(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    slot: Rect,
) {
    use super::super::stat_globe::{ARROW_ART, ARROW_CELL, ARROW_SHEET};
    #[allow(clippy::cast_precision_loss, reason = "texel counts")]
    let [w, h] = ARROW_CELL.map(|t| t as Unit);
    let r = Rect::new(
        slot.x + (slot.w - w) * 0.5,
        slot.y + (slot.h - h) * 0.5,
        w,
        h,
    );
    let cell = ImageCell {
        index: MIX_ARROW_CELL,
        cell: ARROW_CELL,
        sheet: ARROW_SHEET,
    };
    blit(out, res, view, ARROW_ART, Some(cell), r);
}

/// The row's arrow: [`draw_mix_arrow`] in its frame.
#[derive(Debug, Default)]
pub(super) struct ArrowFrame;

impl Control for ArrowFrame {
    fn kind(&self) -> &'static str {
        "armory_mix_arrow"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_mix_arrow(out, res, view, view.rect);
    }
}

/// The row's dyes as the colour word the compositor blends (`dye_word`'s
/// packing: dye `i` in nibble `i`; a zero nibble is skipped by the blend).
pub(super) fn mix_word(dyes: [u8; DYE_SLOTS]) -> u16 {
    dyes.iter().rev().fold(0u16, |word, &d| {
        (word << DYE_BITS) | u16::from(d & DYE_MASK)
    })
}

/// The colour picker: [`PICKER_DYES`] on the tip skin.
#[derive(Debug)]
pub(super) struct PickerFrame {
    pub(super) picked: u8,
}

impl PickerFrame {
    /// The panel's size.
    pub(super) fn size() -> [Unit; 2] {
        let rows = PICKER_DYES.len().div_ceil(usize::from(PICKER_COLUMNS));
        #[allow(clippy::cast_precision_loss, reason = "two rows")]
        let h = rows as Unit * PICKER_CELL;
        [
            f32::from(PICKER_COLUMNS) * PICKER_CELL + 2.0 * PICKER_PAD,
            h + 2.0 * PICKER_PAD,
        ]
    }

    /// Cell `i`, frame-local.
    pub(super) fn cell(i: usize) -> Rect {
        let cols = usize::from(PICKER_COLUMNS);
        #[allow(clippy::cast_precision_loss, reason = "a few cells")]
        let (col, row) = (
            i.checked_rem(cols).unwrap_or(0) as Unit,
            i.checked_div(cols).unwrap_or(0) as Unit,
        );
        Rect::new(
            PICKER_PAD + col * PICKER_CELL,
            PICKER_PAD + row * PICKER_CELL,
            PICKER_CELL,
            PICKER_CELL,
        )
    }
}

impl Control for PickerFrame {
    fn kind(&self) -> &'static str {
        "armory_dye_picker"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let white = [0xff; 4];
        let r =
            super::super::widgets::tooltip::draw_box(out, res, view.rect, view.scale, white, None);
        for (i, &dye) in PICKER_DYES.iter().enumerate() {
            let cell = Self::cell(i).translate([r.x, r.y]);
            let picked = dye == self.picked;
            if picked {
                draw_picked(out, res, view, cell);
            }
            let lit = picked || view.pointer.is_some_and(|p| inside(cell, p));
            draw_swatch(out, res, view, cell, dye, lit);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press(p) = ev else {
            return None;
        };
        let i = (0..PICKER_DYES.len()).find(|&i| inside(Self::cell(i), p))?;
        let dye = *PICKER_DYES.get(i)?;
        self.picked = dye;
        Some(Notify::Selected {
            id: view.id,
            index: u32::from(dye),
        })
    }
}
