//! The Body page: the height slider and the armour colour groups.
//!
//! | Here | Client |
//! |---|---|
//! | [`HeightSlider`] | a vertical slider over −8..7; label `0x1a2` style 8 colour `0xffffeab8` effect `0x10` |
//! | [`body_scale_rect`] | form `BodyScale` `512,0` locked to every side: the screen's right half |
//! | [`RULER_ART`] | `fileId 164461`, 16 wide at the frame's right edge, the screen's height, `v` 0–0.6934 |
//! | [`ARROW_ART`] | the thumb, `fileId 164459`, half the screen wide and 32 high, its last 87 units unstretched |
//! | [`MARKER_ART`] | `fileId 164463` 32 wide at the right edge over the height range |
//! | [`HEIGHT_SOUND`] | a height change plays 175332 |
//! | [`DyeSlot`] | `ItemIcon`, `Colors`, `ShowHead` `0x199`; a fade over 0.25 s to 1 (expanded) or 0.1 (dimmed) |
//! | the swatches | image list `fileId 175123` (32² cells in 128 × 32): cell 2 at full size when checked, pushed or hovered, else cell 0 at 0.85; under it the colour, cell 3 recoloured |
//! | [`BodyFrames::layout`] | forms `CharCreate-ItemColorGroup` |
//! | a slot's frame | header text ([`art::pick_header`]) at `(3, −16)`, not faded; the slot over [`PANEL_ART`], faded |
//! | [`SlotParts`] | forms `CharCreate-ItemColorPick` / `…PickHead` / `…NoHelmColor` |
//!
//! The thumb's track and the marker sit on the doll's projected head tops at
//! the shortest and the tallest height, which the shell computes
//! ([`BodyFrames::set_height_range`]). Eden's divergences, recorded:
//! - The label stays where form `CharCreate-AppearanceBodyScale` puts it
//!   (see `BodyFrames::place_slider`). The ruler's shimmer
//!   (`sin(t·5.737)·0.011`) is not run. A press off the thumb steps one notch
//!   once; the client repeats every 0.25 s while held. The thumb hides
//!   off-screen rather than fading.
//! - No item icon yet.
//! - A picked dye recolours the whole starter outfit in the preview (the
//!   client's one-dye starter look); per-slot dyes need the server's
//!   items. "Show" is a preview-only flag with nothing to show: the
//!   starter look is helmless.

use eden_client::ui_creation::{self, HEIGHT_MAX, HEIGHT_MIN, STARTER_DYES};
use eden_client::ui_forms::UiForms;

use super::super::super::forms::plain::PlainForms;
use super::super::super::forms::{FormSpace, SafeZone, default_rect, place_form};
use super::super::super::skin::{self, ImageCell};
use super::super::super::text::{LabelText, LayoutFlags};
use super::super::super::widgets::check_box;
use super::super::super::widgets::label::Label;
use super::super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiSound, Unit,
};
use super::art;
use super::context::{ArmourSlot, CreateContext, head_has_no_colour};

/// The height change sound.
pub const HEIGHT_SOUND: UiSound = UiSound { file_id: 175_332 };
/// "Body Scale".
pub const HEIGHT_LABEL: u32 = 0x1a2;
/// The labels' colour (`0xffffeab8`).
pub const LABEL_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The labels' text style and effect.
const LABEL_STYLE: u32 = 8;
const LABEL_EFFECT: u32 = 0x10;
/// The ruler (`fileId 164461`).
pub const RULER_ART: u32 = 164_461;
/// The ruler's width.
pub const RULER_W: Unit = 16.0;
/// The ruler's `v` extent.
pub const RULER_V: f32 = 0.693_359_4;
/// The thumb, an arrow pointing at the ruler (`fileId 164459`, 512 × 32).
pub const ARROW_ART: u32 = 164_459;
/// The thumb's height (its width is half the screen).
pub const ARROW_H: Unit = 32.0;
/// The thumb's unstretched head (`u` from `(512 − 87) / 512`, the last quad
/// `87` wide).
pub const ARROW_HEAD: Unit = 87.0;
/// The thumb art's width, texels (see [`ARROW_HEAD`]).
const ARROW_TEXELS: f32 = 512.0;
/// The thumb's `v` inset (`1/64` at each end).
const ARROW_V: f32 = 0.015_625;
/// The height-range marker (`fileId 164463`), 32 wide.
pub const MARKER_ART: u32 = 164_463;
/// The marker's width.
pub const MARKER_W: Unit = 32.0;
/// The track and the marker sit this far below the projected head tops (y-up
/// `y − 32`).
const RANGE_DROP: Unit = 32.0;
/// The track frame reaches this far past the thumb's range at each end (its
/// rect `(0, y0 − 32 − 16)`, `y1 − y0 + 32` high).
const TRACK_PAD: Unit = 16.0;
/// Forms file 96337 `[CharCreate-AppearanceBodyScale]` `Label = 372, 0, 128,
/// 50, tzrzbz`: its size.
const SCALE_LABEL: [Unit; 2] = [128.0, 50.0];
/// The same row's place (`372` in `512` wide, locked right): its left edge
/// from the frame's right edge. Eden keeps the form's (module docs).
const FORM_LABEL_RIGHT: Unit = 140.0;
/// The projected head top's move, a share of the last, that re-places the
/// slider (`|Δ| > 0.1`, or the track's opacity under 0.2).
const RELAYOUT_SHARE: f32 = 0.1;
/// How far from the thumb's centre a press grabs it (Eden's hit test; half the
/// thumb's height).
const GRAB: Unit = ARROW_H * 0.5;
/// "Show" (`0x199`).
pub const SHOW_LABEL: u32 = 0x199;

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[CharCreate-ItemColorGroup] 1024 605
24
80 .:80 Head+HeadNoColor:210 .
10
80 .:80 Torso:210 .
10
80 .:80 Hands:210 .
10
80 .:80 Legs:210 .
10
80 .:80 Feet:210 .
[CharCreate-ItemColorPick] 200 70 contain
* Colors ItemIcon:58
[CharCreate-ItemColorPickHead] 200 70 contain
* Colors ItemIcon:58
18 Colors ShowHead:58
[CharCreate-ItemColorNoHelmColor] 200 70 contain
* ItemIcon:58 .
18 ShowHead",
);

/// The group's form name.
const GROUP_FORM: &str = "CharCreate-ItemColorGroup";
/// `ItemColor`'s size: forms file 96337 `[CharCreate-StateBody]` `ItemColor =
/// 0, 0, 0, 0, tl` (its native size), `[CharCreate-ItemColorGroup]`'s
/// `DefSize = 1024, 605`, so its slots keep their design widths
/// (the groups do not stretch with the window).
const GROUP_SIZE: [Unit; 2] = [1024.0, 605.0];

/// A height's place along the range: 0 at the top (+7) to 1 at the bottom
/// (−8). The value is appearance field 5, sign-extended from 4 bits; the
/// maximum is the top.
pub fn height_t(height: i8) -> Unit {
    f32::from(HEIGHT_MAX.saturating_sub(height)) / f32::from(HEIGHT_MAX.saturating_sub(HEIGHT_MIN))
}

/// A slider position: `t` (0 top) → the nearest height.
pub fn height_at(t: Unit) -> i8 {
    let span = f32::from(HEIGHT_MAX.saturating_sub(HEIGHT_MIN));
    let steps = (t.clamp(0.0, 1.0) * span).round();
    // 0..=15 after the clamp.
    #[allow(clippy::cast_possible_truncation, reason = "0..=15")]
    let steps = steps as i8;
    HEIGHT_MAX.saturating_sub(steps)
}

/// The `BodyScale` frame for a screen of `size`: its right half.
pub fn body_scale_rect(size: [Unit; 2]) -> Rect {
    let half = size[0] * 0.5;
    Rect::new(half, 0.0, size[0] - half, size[1])
}

/// The height slider: the label, the ruler, the range marker and the arrow
/// thumb. Its frame is the hit strip by the ruler; it draws over the whole
/// `BodyScale` frame, `area`, kept relative to its own origin.
#[derive(Debug)]
pub struct HeightSlider {
    label: Label,
    value: i8,
    dragging: bool,
    /// `BodyScale`'s rect from this frame's origin.
    area: Rect,
    /// The range's top (+7) and bottom (−8) from this frame's origin.
    range: [Unit; 2],
    /// The label's rect from this frame's origin.
    label_rect: Rect,
    /// The thumb shows (faded out off-screen).
    shown: bool,
}

impl Default for HeightSlider {
    fn default() -> Self {
        Self::new()
    }
}

impl HeightSlider {
    /// At height 0.
    pub fn new() -> Self {
        Self {
            label: Label::new(
                LabelText::client(HEIGHT_LABEL),
                TextSource::Authored(HEIGHT_LABEL),
                LABEL_STYLE,
                LABEL_EFFECT,
                LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
            )
            .with_colour(LABEL_COLOUR),
            value: 0,
            dragging: false,
            area: Rect::new(0.0, 0.0, 0.0, 0.0),
            range: [0.0, 0.0],
            label_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            shown: false,
        }
    }

    /// The height shown.
    pub fn value(&self) -> i8 {
        self.value
    }

    /// The context's height.
    pub fn set_value(&mut self, value: i8) {
        self.value = value.clamp(HEIGHT_MIN, HEIGHT_MAX);
    }

    /// The slider's placement, relative to this frame's origin: the
    /// `BodyScale` rect, the thumb's range and the label.
    pub fn set_geometry(&mut self, area: Rect, range: [Unit; 2], label: Rect) {
        self.area = area;
        self.range = range;
        self.label_rect = label;
        self.shown = true;
    }

    /// Fades the thumb out: the projected range left the screen.
    pub fn hide(&mut self) {
        self.shown = false;
        self.dragging = false;
    }

    /// Whether the thumb shows.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// The thumb's centre for `value`.
    fn centre(&self, value: i8) -> Unit {
        let [top, bottom] = self.range;
        top + height_t(value) * (bottom - top)
    }

    /// The height at local `y`.
    fn height_at_y(&self, y: Unit) -> i8 {
        let [top, bottom] = self.range;
        height_at((y - top) / (bottom - top).max(1.0))
    }

    fn change(&mut self, id: FrameId, value: i8) -> Option<Notify> {
        let value = value.clamp(HEIGHT_MIN, HEIGHT_MAX);
        if value == self.value {
            return None;
        }
        self.value = value;
        Some(Notify::Selected {
            id,
            index: u32::try_from(value.saturating_sub(HEIGHT_MIN)).unwrap_or(0),
        })
    }
}

/// A [`HeightSlider`] notify's index back to a height.
pub fn height_of_index(index: u32) -> i8 {
    i8::try_from(index)
        .unwrap_or(0)
        .saturating_add(HEIGHT_MIN)
        .clamp(HEIGHT_MIN, HEIGHT_MAX)
}

impl Control for HeightSlider {
    fn kind(&self) -> &'static str {
        "height_slider"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(HEIGHT_LABEL)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let o = [view.rect.x, view.rect.y];
        let a = self.area.translate(o);
        let right = a.x + a.w;
        let [top, bottom] = self.range.map(|y| y + o[1]);
        let ruler = Rect::new(right - RULER_W, a.y, RULER_W, a.h);
        if let Some((tex, _)) = res.image(RULER_ART) {
            out.push_quad(
                view.scale.to_device(ruler),
                [0.0, 0.0, 1.0, RULER_V],
                tex,
                [255; 4],
                Blend::Alpha,
            );
        }
        let marker = Rect::new(right - MARKER_W, top, MARKER_W, (bottom - top).max(0.0));
        skin::image(
            out,
            res,
            MARKER_ART,
            None,
            marker,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
        // Not placed yet, or faded out: the ruler and the marker alone.
        if self.shown
            && let Some((tex, _)) = res.image(ARROW_ART)
        {
            let y = self.centre(self.value) + o[1] - ARROW_H * 0.5;
            let head = ARROW_HEAD.min(a.w);
            let split = 1.0 - ARROW_HEAD / ARROW_TEXELS;
            for (rect, u0, u1) in [
                (Rect::new(a.x, y, a.w - head, ARROW_H), 0.0, split),
                (Rect::new(right - head, y, head, ARROW_H), split, 1.0),
            ] {
                out.push_quad(
                    view.scale.to_device(rect),
                    [u0, ARROW_V, u1, 1.0 - ARROW_V],
                    tex,
                    [255; 4],
                    Blend::Alpha,
                );
            }
        }
        let label = self.label_rect.translate(o);
        self.label
            .draw(&FrameView::new(view.id, label, view.scale), out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !self.shown {
            return None;
        }
        match ev {
            FrameEvent::Press(p) => {
                let c = self.centre(self.value);
                if (p[1] - c).abs() <= GRAB {
                    self.dragging = true;
                    return None;
                }
                // The bare track: one notch toward the press.
                let step = if p[1] < c { 1 } else { -1 };
                self.change(view.id, self.value.saturating_add(step))
            }
            FrameEvent::Drag(p) if self.dragging => {
                let v = self.height_at_y(p[1] - view.rect.y);
                self.change(view.id, v)
            }
            FrameEvent::Release { .. } => {
                self.dragging = false;
                None
            }
            _ => None,
        }
    }
}

/// The swatch grid over `Colors`: 4 columns × 2 rows.
const SWATCH_COLUMNS: u8 = 4;
const SWATCH_ROWS: u8 = 2;
/// The starter swatches.
const SWATCH_COUNT: u8 = 8;
/// The swatch image list (`fileId 175123`): 32² cells in 128 × 32.
pub const SWATCH_ART: u32 = 175_123;
/// Its cells: the idle frame, the lit frame (checked, pushed or focused), the
/// colour's base.
pub(crate) const SWATCH_IDLE: u32 = 0;
pub(crate) const SWATCH_LIT: u32 = 2;
const SWATCH_BASE: u32 = 3;
/// A cell's side and the list's size, texels.
pub(crate) const SWATCH_TEXELS: u32 = 32;
pub(crate) const SWATCH_SHEET: [u32; 2] = [128, 32];
/// An idle swatch's scale (`0.85`; lit: `1.0`, over the others).
pub(crate) const SWATCH_IDLE_SCALE: Unit = 0.85;
/// Eden's image ids for the recoloured swatches ([`stage_swatches`]), one per
/// starter dye, past every archive file id.
pub const SWATCH_IMAGE_BASE: u32 = 0xf000_0000;
/// A slot's panel: this template (`fileId 143005`, 32²) over the frame.
pub const PANEL_ART: u32 = 143_005;
/// The header: 3 in and 16 above the frame, `w × 30`.
const HEADER_INSET: Unit = 3.0;
const HEADER_RISE: Unit = 16.0;
const HEADER_H: Unit = 30.0;
/// The small check box's glyph side and its gap to the text.
const SMALL_CHECK: Unit = 16.0;
const SMALL_CHECK_GAP: Unit = 2.0;
/// The check glyphs' cell in [`check_box::CHECK_GLYPHS`].
const CHECK_CELL: [u32; 2] = [21, 21];
const CHECK_SHEET: [u32; 2] = [128, 32];
/// A group's opacity when another is expanded.
pub const DIMMED: f32 = 0.1;
/// The fade's length, seconds.
pub const FADE_SECONDS: f32 = 0.25;

/// A slot's form: the dyeable head, the undyeable head, or any other piece.
fn pick_form(slot: ArmourSlot, colourable: bool) -> &'static str {
    match (slot, colourable) {
        (ArmourSlot::Head, true) => "CharCreate-ItemColorPickHead",
        (ArmourSlot::Head, false) => "CharCreate-ItemColorNoHelmColor",
        _ => "CharCreate-ItemColorPick",
    }
}

/// Where a slot's children sit, frame-local.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotParts {
    /// `ItemIcon`.
    pub icon: Rect,
    /// `Colors`.
    pub colors: Rect,
    /// `ShowHead`.
    pub show: Rect,
}

impl SlotParts {
    const NONE: Self = Self {
        icon: Rect::new(0.0, 0.0, 0.0, 0.0),
        colors: Rect::new(0.0, 0.0, 0.0, 0.0),
        show: Rect::new(0.0, 0.0, 0.0, 0.0),
    };
}

/// The starter dyes' swatches: the swatch list's cell 3 recoloured per dye
/// (`ui_creation::dye_swatch`), staged in `res` as [`SWATCH_IMAGE_BASE`]` + i`.
/// A restage frees the previous textures.
pub fn stage_swatches(res: &mut Resources) {
    stage_dye_swatches(res, SWATCH_IMAGE_BASE, &STARTER_DYES);
}

/// [`stage_swatches`] for any `dyes` (dye colour index), staged as `base + i`
/// (the Armory's dye picker stages all fourteen).
pub fn stage_dye_swatches(res: &mut Resources, base: u32, dyes: &[u8]) {
    for (i, &dye) in (0_u32..).zip(dyes) {
        stage_mix_swatch(res, base.saturating_add(i), u16::from(dye));
    }
}

/// One swatch in `cell`: the recoloured cell staged as `key`, then over it the
/// frame cell in the same rect: the lit frame at full size when `lit` (checked,
/// pushed or hovered), else the idle frame at [`SWATCH_IDLE_SCALE`].
pub(crate) fn draw_swatch(
    out: &mut DrawList,
    res: &mut Resources,
    key: u32,
    cell: Rect,
    lit: bool,
    view: &FrameView<'_>,
    tint: [u8; 4],
) {
    let (index, scale) = if lit {
        (SWATCH_LIT, 1.0)
    } else {
        (SWATCH_IDLE, SWATCH_IDLE_SCALE)
    };
    let side = cell.w * scale;
    let swatch = Rect::new(
        cell.x + (cell.w - side) * 0.5,
        cell.y + (cell.h - side) * 0.5,
        side,
        side,
    );
    skin::image(out, res, key, None, swatch, view.scale, tint, Blend::Alpha);
    let frame = ImageCell {
        index,
        cell: [SWATCH_TEXELS; 2],
        sheet: SWATCH_SHEET,
    };
    skin::image(
        out,
        res,
        SWATCH_ART,
        Some(frame),
        swatch,
        view.scale,
        tint,
        Blend::Alpha,
    );
}

/// The swatch list's cell 3 (the colour's base), straight RGBA; `None`
/// without the art.
pub(crate) fn swatch_cell(res: &mut Resources) -> Option<Vec<u8>> {
    let sheet = res.pixels(SWATCH_ART)?;
    if [sheet.width, sheet.height] != SWATCH_SHEET {
        return None;
    }
    let row = usize::try_from(sheet.width.saturating_mul(4)).unwrap_or(0);
    let side = usize::try_from(SWATCH_TEXELS).unwrap_or(0);
    let x0 = usize::try_from(SWATCH_BASE * SWATCH_TEXELS * 4).unwrap_or(0);
    let span = side.saturating_mul(4);
    Some(
        (0..side)
            .filter_map(|y| {
                let start = y.saturating_mul(row).saturating_add(x0);
                sheet.rgba.get(start..start.saturating_add(span))
            })
            .flatten()
            .copied()
            .collect(),
    )
}

/// One swatch staged as `key`: cell 3 recoloured by colour word `color`
/// (`ui_creation::mix_swatch`: one dye, or the Armory's mix of up to four).
/// A restage frees the previous texture; nothing without the art.
pub fn stage_mix_swatch(res: &mut Resources, key: u32, color: u16) {
    let Some(cell) = swatch_cell(res) else {
        return;
    };
    if let Some((tex, _)) = res.image(key) {
        res.free(tex);
    }
    res.insert_image(eden_client::ui_art::UiImage {
        file_id: key,
        width: SWATCH_TEXELS,
        height: SWATCH_TEXELS,
        rgba: ui_creation::mix_swatch(color, &cell).into(),
    });
}

/// One armour slot: its label, its eight starter swatches, and for the head the
/// "Show" box (`HeadNoColor`: the box alone).
#[derive(Debug)]
pub struct DyeSlot {
    slot: ArmourSlot,
    label: Label,
    show_label: Label,
    selected: Option<u8>,
    colourable: bool,
    show: Option<bool>,
    /// Expanded or dimmed.
    expanded: bool,
    /// The pointer entered since the last [`Self::take_entered`].
    entered: bool,
    /// The opacity, toward 1 or [`DIMMED`].
    fade: f32,
    /// The children's places ([`BodyFrames::layout`]).
    parts: SlotParts,
}

impl DyeSlot {
    /// A slot; `colourable` false is `HeadNoColor`.
    pub fn new(slot: ArmourSlot, colourable: bool) -> Self {
        Self {
            slot,
            label: Label::new(
                LabelText::client(slot.label()),
                TextSource::Authored(slot.label()),
                LABEL_STYLE,
                LABEL_EFFECT,
                LayoutFlags(0),
            )
            .with_colour(LABEL_COLOUR),
            show_label: Label::new(
                LabelText::client(SHOW_LABEL),
                TextSource::Authored(SHOW_LABEL),
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            ),
            selected: None,
            colourable,
            show: (slot == ArmourSlot::Head).then_some(true),
            expanded: false,
            entered: false,
            fade: DIMMED,
            parts: SlotParts::NONE,
        }
    }

    /// Its children's places.
    pub fn set_parts(&mut self, parts: SlotParts) {
        self.parts = parts;
    }

    /// Its form (`pick_form`).
    pub fn form(&self) -> &'static str {
        pick_form(self.slot, self.colourable)
    }

    /// Its slot.
    pub fn slot(&self) -> ArmourSlot {
        self.slot
    }

    /// Expands or dims it.
    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
    }

    /// Whether it is expanded.
    pub fn expanded(&self) -> bool {
        self.expanded
    }

    /// Ends the fade (a still picture).
    pub fn finish_fade(&mut self) {
        self.fade = self.target();
    }

    /// Whether the pointer entered since the last call.
    pub fn take_entered(&mut self) -> bool {
        std::mem::take(&mut self.entered)
    }

    fn target(&self) -> f32 {
        if self.expanded { 1.0 } else { DIMMED }
    }

    /// The selected dye and the head's "Show".
    pub fn set_dyes(&mut self, dye: u8, show: bool) {
        self.selected = STARTER_DYES
            .iter()
            .position(|&d| d == dye)
            .and_then(|i| u8::try_from(i).ok());
        if self.show.is_some() {
            self.show = Some(show);
        }
    }

    /// Swatch `i`'s cell (frame-local): the 4 × 2 grid over `Colors`.
    fn swatch(&self, i: u8) -> Rect {
        let c = self.parts.colors;
        let (w, h) = (
            c.w / f32::from(SWATCH_COLUMNS),
            c.h / f32::from(SWATCH_ROWS),
        );
        let col = i.checked_rem(SWATCH_COLUMNS).unwrap_or(0);
        let row = i.checked_div(SWATCH_COLUMNS).unwrap_or(0);
        Rect::new(c.x + f32::from(col) * w, c.y + f32::from(row) * h, w, h)
    }
}

/// A frame size in whole units (truncated).
fn whole_units(v: Unit) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped non-negative; frame sizes are far below 2^32"
    )]
    let u = v.max(0.0) as u32;
    u
}

/// The small check box's glyph ([`SMALL_CHECK`], centred on the row) and text
/// rects inside `r`.
fn small_check_rects(r: Rect) -> (Rect, Rect) {
    let glyph = Rect::new(
        r.x,
        r.y + (r.h - SMALL_CHECK) * 0.5,
        SMALL_CHECK,
        SMALL_CHECK,
    );
    let skip = SMALL_CHECK + SMALL_CHECK_GAP;
    let text = Rect::new(r.x + skip, r.y, (r.w - skip).max(0.0), r.h);
    (glyph, text)
}

/// Whether frame-local `p` is in `r`.
pub(crate) fn inside(r: Rect, p: [Unit; 2]) -> bool {
    (r.x..r.x + r.w).contains(&p[0]) && (r.y..r.y + r.h).contains(&p[1])
}

/// `fade` (0..=1) as an alpha byte.
fn alpha(fade: f32) -> u8 {
    // 0..=255 after the clamp.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=255"
    )]
    let a = (255.0 * fade.clamp(0.0, 1.0)).round() as u8;
    a
}

impl Control for DyeSlot {
    fn kind(&self) -> &'static str {
        "dye_slot"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let o = [r.x, r.y];
        let a = alpha(self.fade);
        let tint = [255, 255, 255, a];
        // The header is not faded.
        let header = Rect::new(r.x + HEADER_INSET, r.y - HEADER_RISE, r.w, HEADER_H);
        art::pick_header(out, res, header, view.scale, u8::MAX);
        self.label
            .draw(&FrameView::new(view.id, header, view.scale), out, res);
        // The slot fades: its panel, then its parts.
        skin::nine_slice(out, res, PANEL_ART, r, view.scale, tint, Blend::Alpha);
        if self.colourable {
            let hovered = view
                .pointer
                .and_then(|p| (0..SWATCH_COUNT).find(|&i| inside(self.swatch(i).translate(o), p)));
            for i in 0..SWATCH_COUNT {
                let cell = self.swatch(i).translate(o);
                let lit = self.selected == Some(i) || hovered == Some(i);
                draw_swatch(
                    out,
                    res,
                    SWATCH_IMAGE_BASE + u32::from(i),
                    cell,
                    lit,
                    view,
                    tint,
                );
            }
        }
        if let Some(show) = self.show {
            let (glyph, text) = small_check_rects(self.parts.show.translate(o));
            let cell = ImageCell {
                index: check_box::check_cell(view.enabled, show, false),
                cell: CHECK_CELL,
                sheet: CHECK_SHEET,
            };
            skin::image(
                out,
                res,
                check_box::CHECK_GLYPHS,
                Some(cell),
                glyph,
                view.scale,
                tint,
                Blend::Alpha,
            );
            self.show_label
                .draw(&FrameView::new(view.id, text, view.scale), out, res);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let p = match ev {
            FrameEvent::Enter => {
                self.entered = true;
                return None;
            }
            FrameEvent::Press(p) => p,
            _ => return None,
        };
        if let Some(show) = self.show
            && inside(self.parts.show, p)
        {
            self.show = Some(!show);
            return Some(if show {
                Notify::CheckedOff(view.id)
            } else {
                Notify::CheckedOn(view.id)
            });
        }
        if !self.colourable {
            return None;
        }
        let i = (0..SWATCH_COUNT).find(|&i| inside(self.swatch(i), p))?;
        self.selected = Some(i);
        Some(Notify::Selected {
            id: view.id,
            index: u32::from(i),
        })
    }

    /// The fade toward the layout's opacity, linear over 0.25 s.
    fn advance(&mut self, _: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let target = self.target();
        let step = if dt.is_finite() { dt.max(0.0) } else { 0.0 } * (1.0 - DIMMED) / FADE_SECONDS;
        self.fade = if self.fade < target {
            (self.fade + step).min(target)
        } else {
            (self.fade - step).max(target)
        };
        None
    }

    fn next_tick(&self) -> Option<f32> {
        ((self.fade - self.target()).abs() > f32::EPSILON).then_some(0.0)
    }
}

/// The Body page's frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyFrames {
    /// The height slider (under `BodyScale`).
    pub slider: Option<FrameId>,
    /// The colour slots (under `ItemColor`): `Head`, `HeadNoColor`, `Torso`,
    /// `Legs`, `Hands`, `Feet`.
    pub slots: [Option<FrameId>; 6],
    /// The expanded slot's index, once the pointer chose one.
    hovered: Option<usize>,
    /// The projected head-top range the slider was last placed on.
    range: Option<[f32; 2]>,
}

/// The slot frames' names, [`BodyFrames::slots`] order.
const SLOT_NAMES: [&str; 6] = ["Head", "HeadNoColor", "Torso", "Legs", "Hands", "Feet"];
/// Their armour slots.
const SLOT_OF: [ArmourSlot; 6] = [
    ArmourSlot::Head,
    ArmourSlot::Head,
    ArmourSlot::Torso,
    ArmourSlot::Legs,
    ArmourSlot::Hands,
    ArmourSlot::Feet,
];

impl BodyFrames {
    /// Adds the slider under `body_scale` and the slots under `item_color`.
    pub fn build(tree: &mut Tree, body_scale: FrameId, item_color: FrameId) -> Self {
        let slider = tree.add(
            body_scale,
            FrameSpec::new(Rect::new(0.0, 0.0, 0.0, 0.0), Box::new(HeightSlider::new())),
        );
        let mut slots = [None; 6];
        for ((out, name), (i, slot)) in slots
            .iter_mut()
            .zip(SLOT_NAMES)
            .zip(SLOT_OF.into_iter().enumerate())
        {
            let control = DyeSlot::new(slot, i != 1);
            let id = tree.add(
                item_color,
                FrameSpec::new(Rect::new(0.0, 0.0, 210.0, 80.0), Box::new(control)),
            );
            tree.set_identity(id, Some(u32::try_from(i).unwrap_or(0)), Some(name));
            *out = Some(id);
        }
        Self {
            slider: Some(slider),
            slots,
            hovered: None,
            range: None,
        }
    }

    /// The scene's height range (`ndc`: the projected head tops at the shortest
    /// and the tallest height, lowest first): off-screen fades the thumb out; a
    /// first range, a faded thumb or the tallest top moving by more than
    /// `RELAYOUT_SHARE` re-places the slider ([`Self::layout`]).
    pub fn set_height_range(
        &mut self,
        tree: &mut Tree,
        frame: FrameId,
        body_scale: FrameId,
        ndc: [f32; 2],
    ) {
        let Some(slider) = self.slider else { return };
        let [lo, hi] = ndc;
        #[allow(clippy::float_cmp, reason = "the client's exact zero test")]
        let off = lo < -1.0 || (lo == 0.0 && hi == 0.0) || hi > 1.0;
        let Some(control) = tree.control_mut::<HeightSlider>(slider) else {
            return;
        };
        if off {
            control.hide();
            return;
        }
        let moved = self
            .range
            .is_none_or(|[_, old]| ((hi - old) / old).abs() > RELAYOUT_SHARE);
        if moved || !control.shown() {
            self.range = Some(ndc);
            self.place_slider(tree, frame, body_scale);
        }
    }

    /// Places the slider on the stored range: each projected top to a height in
    /// the frame (y-up `(y + 1)/2 · h`), then the track (the frame's width,
    /// [`TRACK_PAD`] past the thumb's range), the thumb's range and the marker
    /// [`RANGE_DROP`] below the tops. The label stays at its form place
    /// ([`form_label`]).
    fn place_slider(&self, tree: &mut Tree, frame: FrameId, body_scale: FrameId) {
        let (Some(slider), Some([lo, hi])) = (self.slider, self.range) else {
            return;
        };
        let Some(area) = tree.rect(body_scale) else {
            return;
        };
        let h = tree.content_size(frame)[1];
        // Top-down, in `BodyScale`'s coordinates.
        let y_of = |ndc: f32| (1.0 - ndc) * 0.5 * h - area.y;
        let (tallest, shortest) = (y_of(hi), y_of(lo));
        let (top, bottom) = (tallest + RANGE_DROP, shortest + RANGE_DROP);
        let track = Rect::new(0.0, top - TRACK_PAD, area.w, bottom - top + 2.0 * TRACK_PAD);
        if tree.rect(slider) != Some(track) {
            tree.set_rect(slider, track);
        }
        let label = form_label(area).translate([-track.x, -track.y]);
        if let Some(s) = tree.control_mut::<HeightSlider>(slider) {
            s.set_geometry(
                Rect::new(-track.x, -track.y, area.w, area.h),
                [TRACK_PAD, TRACK_PAD + bottom - top],
                label,
            );
        }
    }

    /// Which slot frame `id` is (`SLOT_OF`).
    pub fn slot_of(&self, id: FrameId) -> Option<ArmourSlot> {
        self.slots
            .iter()
            .position(|&s| s == Some(id))
            .and_then(|i| SLOT_OF.get(i).copied())
    }

    /// The context into the controls: the height, the swatches in the
    /// profession's starter material, the selected dyes, `Head` or
    /// `HeadNoColor` by profession, and which group is expanded
    /// (the head, or the chest for an Elementalist, until the pointer picks
    /// one).
    pub fn refresh(&self, tree: &mut Tree, ctx: &CreateContext) {
        if let Some(id) = self.slider
            && let Some(s) = tree.control_mut::<HeightSlider>(id)
            && let Some(h) = ctx.height()
        {
            s.set_value(h);
        }
        let no_colour = head_has_no_colour(ctx.profession());
        let first = if ctx.profession() == ELEMENTALIST {
            2
        } else {
            0
        };
        let expanded = self.hovered.unwrap_or(first);
        for (i, (id, slot)) in self.slots.iter().zip(SLOT_OF).enumerate() {
            let Some(id) = *id else { continue };
            if let Some(c) = tree.control_mut::<DyeSlot>(id) {
                c.set_dyes(ctx.slot_dye(slot), ctx.show_head());
                // `Head` and `HeadNoColor` are one slot.
                let same = i == expanded || (i <= 1 && expanded <= 1);
                c.set_expanded(same);
            }
            let shown = match i {
                0 => !no_colour,
                1 => no_colour,
                _ => true,
            };
            tree.set_visible(id, shown);
        }
    }

    /// The group the pointer entered expands. Returns whether one did.
    pub fn follow_hover(&mut self, tree: &mut Tree) -> bool {
        // Every slot's flag is taken, so one entered in the same batch does
        // not expand at a later poll while the pointer is elsewhere.
        let mut entered = None;
        for (i, &id) in self.slots.iter().enumerate() {
            let took = id
                .and_then(|id| tree.control_mut::<DyeSlot>(id))
                .is_some_and(DyeSlot::take_entered);
            if took && entered.is_none() {
                entered = Some(i);
            }
        }
        if entered.is_some() {
            self.hovered = entered;
        }
        entered.is_some()
    }

    /// Every group's fade at its end (a still picture).
    pub fn finish_fades(&self, tree: &mut Tree) {
        for id in self.slots.into_iter().flatten() {
            if let Some(c) = tree.control_mut::<DyeSlot>(id) {
                c.finish_fade();
            }
        }
    }

    /// Places the page: `BodyScale` over the screen's right half
    /// ([`body_scale_rect`]) with the slider on the last projected range
    /// ([`Self::set_height_range`]; before one, its form place and no
    /// thumb), `ItemColor` at `0,0` its native `GROUP_SIZE`, its slots by
    /// form `CharCreate-ItemColorGroup` and each slot's children by its own
    /// (`place_parts`).
    pub fn layout(
        &self,
        tree: &mut Tree,
        frame: FrameId,
        [body_scale, item_color]: [FrameId; 2],
        forms: Option<&UiForms>,
    ) {
        let size = tree.content_size(frame);
        let area = body_scale_rect(size);
        if tree.rect(body_scale) != Some(area) {
            tree.set_rect(body_scale, area);
        }
        if self.range.is_some() {
            self.place_slider(tree, frame, body_scale);
        } else if let Some(slider) = self.slider {
            let whole = Rect::new(0.0, 0.0, area.w, area.h);
            if tree.rect(slider) != Some(whole) {
                tree.set_rect(slider, whole);
            }
            if let Some(s) = tree.control_mut::<HeightSlider>(slider) {
                s.set_geometry(whole, [0.0, 0.0], form_label(area));
                s.hide();
            }
        }
        let [gw, gh] = GROUP_SIZE;
        let group = Rect::new(0.0, 0.0, gw, gh);
        if tree.rect(item_color) != Some(group) {
            tree.set_rect(item_color, group);
        }
        let group = PLAIN.or(forms, GROUP_FORM);
        // Every control of the form is a child here: it places.
        let _ = place_form(tree, item_color, group, GROUP_FORM, SafeZone::NONE);
        self.place_parts(tree, forms);
    }

    /// Places each slot's children: its form ([`pick_form`]) over the slot's
    /// frame. `ShowHead`'s native width (the glyph and its text) is not
    /// measured: it takes the rest of the frame.
    fn place_parts(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        let root = tree.rect(tree.root()).unwrap_or_default();
        for id in self.slots.into_iter().flatten() {
            let Some(r) = tree.rect(id) else { continue };
            let Some(name) = tree.control_mut::<DyeSlot>(id).map(|c| c.form()) else {
                continue;
            };
            let Some(form) = PLAIN.or(forms, name).form(name) else {
                continue;
            };
            let space = FormSpace {
                parent: [r.w, r.h].map(whole_units),
                root: [root.w, root.h],
                origin: [0, 0],
                safe: SafeZone::NONE,
            };
            let place = |ctl: &'static str| {
                form.control(ctl)
                    .map(|c| default_rect(form, c, &space, [r.w, SMALL_CHECK], [0.0; 2]))
            };
            let mut parts = SlotParts::NONE;
            if let Some(icon) = place("ItemIcon") {
                parts.icon = icon;
            }
            if let Some(colors) = place("Colors") {
                parts.colors = colors;
            }
            if let Some(show) = place("ShowHead") {
                parts.show = Rect::new(show.x, show.y, (r.w - show.x).max(0.0), show.h);
            }
            if let Some(c) = tree.control_mut::<DyeSlot>(id) {
                c.set_parts(parts);
            }
        }
    }
}

/// The "Body Scale" label in `BodyScale` `area`'s coordinates: the form's
/// `372,0 128x50` kept [`FORM_LABEL_RIGHT`] from the right edge (Eden does
/// not resolve its `rtb` safe-zone locks).
fn form_label(area: Rect) -> Rect {
    let [lw, lh] = SCALE_LABEL;
    Rect::new(area.w - FORM_LABEL_RIGHT, 0.0, lw, lh)
}

/// Profession id 6: its head is `HeadNoColor`, so the chest expands first.
const ELEMENTALIST: u8 = 6;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_track_ends_are_the_height_ends() {
        assert_eq!(height_at(0.0), 7);
        assert_eq!(height_at(1.0), -8);
        assert_eq!(height_at(-3.0), 7);
        assert_eq!(height_at(9.0), -8);
        for h in HEIGHT_MIN..=HEIGHT_MAX {
            assert_eq!(height_at(height_t(h)), h);
        }
        assert_eq!(height_of_index(0), -8);
        assert_eq!(height_of_index(15), 7);
    }

    #[test]
    fn head_no_colour_is_the_elementalist_and_the_paragon() {
        let no: Vec<u8> = (1..=10).filter(|&p| head_has_no_colour(p)).collect();
        assert_eq!(no, vec![6, 9]);
        assert_eq!(STARTER_DYES, [9, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    #[allow(clippy::float_cmp)] // exact design units
    fn the_scale_frame_is_the_right_half_and_a_group_dims_to_a_tenth() {
        assert_eq!(
            body_scale_rect([1024.0, 768.0]),
            Rect::new(512.0, 0.0, 512.0, 768.0)
        );
        let mut s = DyeSlot::new(ArmourSlot::Torso, true);
        s.set_expanded(true);
        s.finish_fade();
        assert_eq!(s.fade, 1.0);
        s.set_expanded(false);
        s.finish_fade();
        assert_eq!(s.fade, DIMMED);
    }
}
