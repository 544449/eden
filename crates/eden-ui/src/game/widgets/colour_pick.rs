//! Eden's Options colour control, GWToolbox's colour edit
//! (`Colors::DrawSettingHueWheel` → `ImGui::ColorEdit4`, `Color.h` 131–140)
//! as Eden's. The client has a colour control, but
//! it picks one of the swatches it is given (the tabard's 16, the dyes'):
//! no free colour, no alpha. So the control is `ImGui`'s.
//!
//! | Here | `ImGui` (GWToolbox's vendored copy, `imgui_widgets.cpp`) |
//! |---|---|
//! | [`ColourButton`]: a swatch over the alpha checkerboard, its hex beside it | `ColorEdit4`'s `ColorButton` (`RenderColorRectWithAlphaCheckerboard`); a click opens the picker popup |
//! | [`ColourPopup`]: the saturation/value square, the hue bar, the alpha bar | `ColorPicker4` (`PickerHueBar`, the default): square `sv` wide, the bars [`BAR_PX`] wide at `ItemInnerSpacing.x` 4 apart; width `square_sz × 12` ([`PICKER_PX`]) as `ColorEdit4` sets it |
//! | the square | white → the hue's colour across, transparent → black down; the cursor a ring |
//! | the hue bar | red, yellow, green, cyan, blue, magenta, red, top down |
//! | the alpha bar | opaque at the top to transparent at the bottom over the checkerboard |
//! | the hex line | `ColorEdit4`'s `#RRGGBBAA` input (`eden_client::qol::colour::parse_hex`) |
//!
//! Eden's divergences, recorded: the hex is a line of the popup (`ImGui`
//! shows it with the RGB / HSV inputs under the side preview), the preview
//! swatch sits left of it; the popup's background is the default dark
//! style's `PopupBg`.
//!
//! In the client's look. The swatch is
//! the client's dye swatch frame (`client_swatch`); [`add_field`] is the
//! shared colour field, [swatch][hex edit]; the popup is on the tip skin
//! with an opaque backing, sized in frame units, its hex line a client edit
//! on a form row. The square and the bars stay `ImGui`'s: the client has no
//! free-colour picker.
//!
//! Source: behaviour transcribed from Dear `ImGui` (MIT) as GWToolbox++
//! vendors it.

use eden_client::qol::colour::{self, Argb};
use eden_client::ui_art::RichText;
use egui::epaint::{Color32, Mesh, Vertex};

use super::button::ButtonState;
use super::edit_box::EditBox;
use crate::game::text::{self, LayoutFlags, TextRequest};
use crate::game::{
    Blend, Control, DeviceRect, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect,
    Resources, Tree, UiScale, Unit, skin,
};

/// `GetFrameHeight()` at GWToolbox's 16 px font (`FramePadding.y` 3): the
/// swatch's side and the bars' width, px.
pub const BAR_PX: f32 = 22.0;
/// `ColorEdit4`'s picker width, `square_sz × 12`, px.
pub const PICKER_PX: f32 = BAR_PX * 12.0;
/// `ImGuiStyle::ItemInnerSpacing.x`, px.
pub const INNER_PX: f32 = 4.0;
/// `ImGuiStyle::WindowPadding`, px.
pub const PADDING_PX: f32 = 8.0;
/// The square's side: the width less the two bars and their spacing.
pub const SQUARE_PX: f32 = PICKER_PX - 2.0 * (BAR_PX + INNER_PX);
/// The popup's size, px: the padding, the picker, a line, the hex line.
pub const POPUP_PX: [f32; 2] = [
    PADDING_PX + PICKER_PX + PADDING_PX,
    PADDING_PX + SQUARE_PX + INNER_PX + BAR_PX + PADDING_PX,
];
/// The popup's backing inside the tip skin, opaque black as
/// the Armory pickers' (was `StyleColorsDark`'s `PopupBg`).
pub const POPUP_BG: [u8; 4] = [0, 0, 0, 0xff];
/// The alpha checkerboard's two greys (`ColorButton`: `IM_COL32(204, …)`,
/// `IM_COL32(128, …)`).
pub const CHECKER: [[u8; 4]; 2] = [[204, 204, 204, 255], [128, 128, 128, 255]];
/// The checkerboard's cell, px (`ColorButton`: `square_sz / 2.53`).
const CHECKER_PX: f32 = BAR_PX / 2.53;
/// The hue bar's seven stops, top down (`col_hues`).
const HUES: [[u8; 4]; 7] = [
    [255, 0, 0, 255],
    [255, 255, 0, 255],
    [0, 255, 0, 255],
    [0, 255, 255, 255],
    [0, 0, 255, 255],
    [255, 0, 255, 255],
    [255, 0, 0, 255],
];
/// The cursors' colour.
const CURSOR: [u8; 4] = [255, 255, 255, 255];
/// The hex text's colour (`ImGuiCol_Text`).
const TEXT: [u8; 4] = [255, 255, 255, 255];

/// A gradient quad over `dev`, corner colours top-left, top-right,
/// bottom-right, bottom-left (`AddRectFilledMultiColor`).
fn gradient(out: &mut DrawList, res: &Resources, dev: DeviceRect, c: [[u8; 4]; 4]) {
    let mut mesh = Mesh::with_texture(res.white().texture_id());
    let corners = [
        (dev.x, dev.y),
        (dev.x + dev.w, dev.y),
        (dev.x + dev.w, dev.y + dev.h),
        (dev.x, dev.y + dev.h),
    ];
    for ((x, y), [r, g, b, a]) in corners.into_iter().zip(c) {
        mesh.vertices.push(Vertex {
            pos: egui::pos2(x, y),
            uv: egui::pos2(0.0, 0.0),
            color: Color32::from_rgba_premultiplied(r, g, b, a),
        });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    out.push_mesh(mesh, Blend::Alpha);
}

/// `RenderColorRectWithAlphaCheckerboard`: the checkerboard, then `c`.
#[allow(
    clippy::many_single_char_names,
    reason = "the swatch rect and colour channels"
)]
fn swatch(out: &mut DrawList, rect: Rect, scale: &UiScale, c: [u8; 4]) {
    let unit = scale.px_per_unit.max(f32::EPSILON);
    let cell = CHECKER_PX / unit;
    if c[3] < 0xff {
        skin::solid(out, rect, scale, CHECKER[0]);
        let mut y = rect.y;
        let mut row = 0_u32;
        while y < rect.bottom() {
            let mut x = rect.x + if row.is_multiple_of(2) { 0.0 } else { cell };
            while x < rect.right() {
                let w = cell.min(rect.right() - x);
                let h = cell.min(rect.bottom() - y);
                skin::solid(out, Rect::new(x, y, w, h), scale, CHECKER[1]);
                x += 2.0 * cell;
            }
            y += cell;
            row = row.saturating_add(1);
        }
    }
    skin::solid(out, rect, scale, c);
}

/// One literal line in `rect`, left and centred down.
fn line(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    s: &str,
    rect: Rect,
    generation: u32,
) {
    let rich = RichText::from_text(s);
    let req = TextRequest {
        text: &rich,
        rect,
        style: text::DEFAULT_STYLE,
        extra_effects: 0,
        colour: Some(TEXT),
        flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &[],
        frame: view.id,
        generation,
    };
    let _ = text::frame_text(out, res, &req, view);
}

/// How a field's hex edit spells its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HexFormat {
    /// `ColorEdit4`'s `#RRGGBBAA` (the Options rows).
    Css,
    /// GWToolbox's `0xAARRGGBB` text (the Agent Appearance boxes).
    Word,
}

impl HexFormat {
    /// `value` spelled in this format.
    #[must_use]
    pub fn write(self, value: Argb) -> String {
        match self {
            Self::Css => colour::hex(value),
            Self::Word => format!("0x{value:08X}"),
        }
    }

    /// The colour `text` spells; `None` for anything else.
    #[must_use]
    pub fn parse(self, text: &str) -> Option<Argb> {
        match self {
            Self::Css => colour::parse_hex(text),
            Self::Word => {
                let t = text.trim();
                let digits = t
                    .strip_prefix("0x")
                    .or_else(|| t.strip_prefix("0X"))
                    .unwrap_or(t);
                if digits.len() != 8 {
                    return None;
                }
                u32::from_str_radix(digits, 16).ok()
            }
        }
    }
}

/// The client's dye swatch (art 175123): the colour, then the frame cell on it,
/// lit at full size when `lit`, else idle at 0.85. The client fills the frame
/// with cell 3 recoloured by a dye's shift; a free colour has no dye, so the
/// fill is the colour itself over the alpha checkerboard (**OURS**: a tinted
/// cell 3 came out near black, the cell's base is dark).
fn client_swatch(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    cell: Rect,
    value: Argb,
    lit: bool,
) {
    use crate::game::screens::char_create::body as dye;
    let (index, k) = if lit {
        (dye::SWATCH_LIT, 1.0)
    } else {
        (dye::SWATCH_IDLE, dye::SWATCH_IDLE_SCALE)
    };
    let side = cell.w.min(cell.h) * k;
    let s = Rect::new(
        cell.x + (cell.w - side) * 0.5,
        cell.y + (cell.h - side) * 0.5,
        side,
        side,
    );
    let inset = side * SWATCH_FILL_INSET;
    let fill = Rect::new(
        s.x + inset,
        s.y + inset,
        side - 2.0 * inset,
        side - 2.0 * inset,
    );
    swatch(out, fill, view.scale, colour::rgba(value));
    let frame = crate::game::skin::ImageCell {
        index,
        cell: [dye::SWATCH_TEXELS; 2],
        sheet: dye::SWATCH_SHEET,
    };
    skin::image(
        out,
        res,
        dye::SWATCH_ART,
        Some(frame),
        s,
        view.scale,
        [0xff; 4],
        Blend::Alpha,
    );
}

/// The colour's inset in a swatch, a share of its side: inside the frame
/// cell's border (**OURS**).
const SWATCH_FILL_INSET: Unit = 0.15;
/// The swatch art's (175123) drawn share of its 32-texel cell: texels
/// 2..=29 are opaque (the decoded art).
const SWATCH_DRAWN: Unit = 28.0 / 32.0;

///A colour
/// field's swatch cell in form row `row`: the idle swatch's drawn frame
/// spans the rows the hex edit's frame draws on (`toolbox::EDIT_CLEAR`
/// inside [`crate::game::toolbox::edit_beside_button`]'s rect: the client's
/// edit height), so the two are one height and centred alike.
#[must_use]
pub fn field_swatch_cell(row: Rect) -> Rect {
    swatch_beside(row, crate::game::toolbox::edit_beside_button(row, row))
}

/// The swatch cell at the left of `row` whose drawn frame is as high as that of
/// the hex edit at `edit`.
fn swatch_beside(row: Rect, edit: Rect) -> Rect {
    use crate::game::screens::char_create::body::SWATCH_IDLE_SCALE;
    use crate::game::toolbox::EDIT_CLEAR;
    let top = edit.y + EDIT_CLEAR[0];
    let drawn = (edit.h - EDIT_CLEAR[0] - EDIT_CLEAR[1]).max(0.0);
    let side = (drawn / (SWATCH_IDLE_SCALE * SWATCH_DRAWN)).min(row.w);
    Rect::new(row.x, top + (drawn - side) * 0.5, side, side)
}

/// The Options row's control: the colour's swatch and its hex; a click asks
/// for the picker ([`route`]). The swatch is the client's
/// (`client_swatch`); made by [`add_field`] its hex is an edit beside it.
#[derive(Debug)]
pub struct ColourButton {
    value: Argb,
    state: ButtonState,
    /// The hex edit beside the swatch ([`add_field`]).
    hex: Option<(FrameId, HexFormat)>,
    /// The swatch alone, no hex beside it (`ImGuiColorEditFlags_NoInputs`).
    bare: bool,
    /// The hex edit fills the field's height ([`add_low_field`]).
    low: bool,
}

impl ColourButton {
    /// A button showing `value`.
    #[must_use]
    pub fn new(value: Argb) -> Self {
        Self {
            value,
            state: ButtonState::default(),
            hex: None,
            bare: false,
            low: false,
        }
    }

    /// The swatch alone (`ImGuiColorEditFlags_NoInputs`).
    #[must_use]
    pub const fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// The hex edit beside the swatch and its format, for a field.
    #[must_use]
    pub const fn hex(&self) -> Option<(FrameId, HexFormat)> {
        self.hex
    }

    /// The colour shown.
    #[must_use]
    pub const fn value(&self) -> Argb {
        self.value
    }

    /// Shows `value`.
    pub fn set_value(&mut self, value: Argb) {
        self.value = value;
    }
}

impl Control for ColourButton {
    fn kind(&self) -> &'static str {
        "colour_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let unit = view.scale.px_per_unit.max(f32::EPSILON);
        let sw = if self.low {
            swatch_beside(r, r)
        } else if self.hex.is_some() {
            field_swatch_cell(r)
        } else {
            // The client's swatch, the row's height square.
            let side = r.h.min(r.w);
            Rect::new(r.x, r.y, side, side)
        };
        let lit = self.state.press == super::button::Press::Down
            || view
                .pointer
                .is_some_and(|p| crate::game::screens::char_create::body::inside(sw, p));
        client_swatch(out, res, view, sw, self.value, lit);
        if self.hex.is_some() || self.bare {
            return;
        }
        let x = sw.right() + INNER_PX / unit;
        line(
            out,
            res,
            view,
            &colour::hex(self.value),
            Rect::new(x, r.y, (r.right() - x).max(0.0), r.h),
            self.value,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// Which part of the picker a press holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Square,
    Hue,
    Alpha,
}

/// The parts' rects in a popup at `r` (frame units). The
/// picker's sizes are frame units, so it grows with the interface size as
/// the client's windows do (they were pixels, `ImGui`'s), and the hex line is
/// a client form row ([`crate::game::form::Form`]). The
/// square's side follows the popup's width ([`SQUARE_PX`] at the full
/// [`POPUP_PX`] width), so a popup shrunk to fit ([`place`]) keeps its parts
/// inside it.
fn parts(r: Rect, scale: &UiScale) -> [Rect; 4] {
    let (pad, bar, gap) = (PADDING_PX, BAR_PX, INNER_PX);
    let sq = (r.w - 2.0 * pad - 2.0 * (bar + gap)).max(0.0);
    let square = Rect::new(r.x + pad, r.y + pad, sq, sq);
    let hue = Rect::new(square.right() + gap, square.y, bar, sq);
    let alpha = Rect::new(hue.right() + gap, square.y, bar, sq);
    let row_h = crate::game::form::Form::at(scale).row_h;
    let hex = Rect::new(
        square.x,
        square.bottom() + gap,
        alpha.right() - square.x,
        row_h,
    );
    [square, hue, alpha, hex]
}

/// The popup's size, frame units ([`parts`]).
fn popup_size(scale: &UiScale) -> [Unit; 2] {
    let hex = parts(Rect::new(0.0, 0.0, POPUP_PX[0], 0.0), scale)[3];
    [POPUP_PX[0], hex.bottom() + PADDING_PX]
}

/// `ColorPicker4`'s popup: the square, the hue bar, the alpha bar and the
/// hex line. A press or a drag on a part sets the colour and notifies
/// [`Notify::Activated`] with the popup's id.
#[derive(Debug)]
pub struct ColourPopup {
    owner: FrameId,
    hsv: [f32; 3],
    alpha: f32,
    held: Option<Part>,
    /// The hex line's edit, once added ([`route`]).
    edit: Option<FrameId>,
}

impl ColourPopup {
    /// The picker for `owner`'s `value`.
    #[must_use]
    pub fn new(owner: FrameId, value: Argb) -> Self {
        let (hsv, alpha) = colour::to_hsv(value);
        Self {
            owner,
            hsv,
            alpha,
            held: None,
            edit: None,
        }
    }

    /// The colour picked.
    #[must_use]
    pub fn value(&self) -> Argb {
        colour::from_hsv(self.hsv, self.alpha)
    }

    /// Takes `value` (the hex line's).
    pub fn set_value(&mut self, value: Argb) {
        let (hsv, alpha) = colour::to_hsv(value);
        // A grey keeps the hue it had (`ColorPicker4`'s hue restore).
        let hue = if hsv[1] == 0.0 { self.hsv[0] } else { hsv[0] };
        self.hsv = [hue, hsv[1], hsv[2]];
        self.alpha = alpha;
    }

    /// The button it opened from.
    #[must_use]
    pub const fn owner(&self) -> FrameId {
        self.owner
    }

    /// Sets the held part's value from absolute point `p`.
    fn pick(&mut self, part: Part, rects: &[Rect; 4], p: [Unit; 2]) {
        let [square, hue, alpha, _] = *rects;
        let along =
            |v: Unit, lo: Unit, len: Unit| ((v - lo) / len.max(f32::EPSILON)).clamp(0.0, 1.0);
        match part {
            Part::Square => {
                self.hsv[1] = along(p[0], square.x, square.w);
                self.hsv[2] = 1.0 - along(p[1], square.y, square.h);
            }
            // `ColorPicker4` keeps the hue just short of 1 (red at the top).
            Part::Hue => self.hsv[0] = along(p[1], hue.y, hue.h).min(1.0 - 1e-5),
            Part::Alpha => self.alpha = 1.0 - along(p[1], alpha.y, alpha.h),
        }
    }
}

impl Control for ColourPopup {
    fn kind(&self) -> &'static str {
        "colour_popup"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let scale = view.scale;
        // The client's popup chrome, as the Armory's
        // pickers: an opaque backing inside the tip skin's border.
        let white = [0xff; 4];
        let r = super::tooltip::draw_box(out, res, view.rect, scale, white, Some(POPUP_BG));
        let [square, hue, alpha, hex] = parts(r, scale);
        let pure = colour::rgba(colour::from_hsv([self.hsv[0], 1.0, 1.0], 1.0));
        let white = [255, 255, 255, 255];
        gradient(
            out,
            res,
            scale.to_device(square),
            [white, pure, pure, white],
        );
        let clear = [0, 0, 0, 0];
        let black = [0, 0, 0, 255];
        gradient(
            out,
            res,
            scale.to_device(square),
            [clear, clear, black, black],
        );
        #[allow(clippy::cast_precision_loss, reason = "six segments")]
        let seg = hue.h / HUES.len().saturating_sub(1) as f32;
        for (i, (&top, &bottom)) in HUES.iter().zip(HUES.iter().skip(1)).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "six segments")]
            let y = hue.y + seg * i as f32;
            let band = Rect::new(hue.x, y, hue.w, seg);
            gradient(out, res, scale.to_device(band), [top, top, bottom, bottom]);
        }
        let now = colour::rgba(self.value());
        swatch(out, alpha, scale, [0, 0, 0, 0]);
        let [cr, cg, cb, _] = now;
        gradient(
            out,
            res,
            scale.to_device(alpha),
            [
                [cr, cg, cb, 255],
                [cr, cg, cb, 255],
                [cr, cg, cb, 0],
                [cr, cg, cb, 0],
            ],
        );
        // The cursors: a ring on the square, a line across each bar.
        let u = scale.px_per_unit.max(f32::EPSILON);
        let dot = 4.0 / u;
        let at = [
            square.x + self.hsv[1] * square.w,
            square.y + (1.0 - self.hsv[2]) * square.h,
        ];
        skin::solid(
            out,
            Rect::new(at[0] - dot, at[1] - dot, 2.0 * dot, 2.0 * dot),
            scale,
            CURSOR,
        );
        skin::solid(
            out,
            Rect::new(at[0] - dot / 2.0, at[1] - dot / 2.0, dot, dot),
            scale,
            now,
        );
        let one = 2.0 / u;
        for (bar, f) in [(hue, self.hsv[0]), (alpha, 1.0 - self.alpha)] {
            let y = bar.y + f * bar.h - one / 2.0;
            skin::solid(
                out,
                Rect::new(bar.x - one, y, bar.w + 2.0 * one, one),
                scale,
                CURSOR,
            );
        }
        // The preview, left of the hex line (the edit draws the text).
        let side = hex.h;
        let preview = Rect::new(hex.x, hex.y, side, side);
        client_swatch(out, res, view, preview, self.value(), false);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let rects = parts(view.rect, view.scale);
        match ev {
            FrameEvent::Press(local) => {
                let p = [view.rect.x + local[0], view.rect.y + local[1]];
                let inside = |r: &Rect| {
                    p[0] >= r.x && p[0] <= r.right() && p[1] >= r.y && p[1] <= r.bottom()
                };
                self.held = [Part::Square, Part::Hue, Part::Alpha]
                    .into_iter()
                    .zip(&rects)
                    .find(|(_, r)| inside(r))
                    .map(|(part, _)| part);
                let part = self.held?;
                self.pick(part, &rects, p);
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Drag(p) => {
                let part = self.held?;
                self.pick(part, &rects, p);
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Release { .. } => {
                self.held = None;
                None
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }
}

/// The hex line's edit rect in a popup at `r`: right of the preview, its
/// drawn frame on the row (`Form::edit`).
fn hex_edit_rect(r: Rect, scale: &UiScale) -> Rect {
    let hex = parts(r, scale)[3];
    let row = Rect::new(
        hex.x + hex.h + INNER_PX,
        hex.y,
        (hex.w - hex.h - INNER_PX).max(0.0),
        hex.h,
    );
    crate::game::form::Form::at(scale).edit(row)
}

/// The picker's rect, given where
/// [`Tree::open_popup`] put it (`popup`: under the field, else over it) and
/// the field's rect. Fitting neither under nor over (a large interface
/// size), it goes to the side of the field with the most room (under, over,
/// right, left; the first wins a tie), shrunk to that room if it must be
/// ([`parts`] follow its width); beside the field it is top aligned with it
/// and moved up onto the screen. Only when every side has less than half the
/// picker's width does it keep its size and cover the field. Always kept
/// inside the screen (a field scrolled out of its window's view lies past
/// it), as `ImGui` keeps a popup inside the display. **OURS**: the client has no free-colour
/// picker.
fn place(popup: Rect, field: Rect, screen: Rect) -> Rect {
    let mut r = popup;
    if r.bottom() > screen.h {
        // The height less the width is the same at any square side.
        let d = popup.h - popup.w;
        let fit = |room_w: Unit, room_h: Unit| popup.w.min(room_w).min(room_h.min(screen.h) - d);
        let sides = [
            fit(screen.w, screen.h - field.bottom()),
            fit(screen.w, field.y),
            fit(screen.w - field.right(), screen.h),
            fit(field.x, screen.h),
        ];
        let (side, w) = sides
            .into_iter()
            .enumerate()
            .fold(
                (0, Unit::MIN),
                |best, (i, w)| if w > best.1 { (i, w) } else { best },
            );
        if w >= popup.w / 2.0 {
            r.w = w;
            r.h = w + d;
            (r.x, r.y) = match side {
                0 => (field.x, field.bottom()),
                1 => (field.x, field.y - r.h),
                2 => (field.right(), field.y),
                _ => (field.x - r.w, field.y),
            };
        }
    }
    r.x = r.x.min(screen.w - r.w).max(0.0);
    r.y = r.y.min(screen.h - r.h).max(0.0);
    r
}

/// Colour plumbing between the tree and the Options rows, as
/// `drop_list::route` is for drop lists. Call it with every notify; it
/// returns the notify to pass on.
///
/// - `Activated(button)`: opens its picker under it (closes it if open).
///   Consumed.
/// - `Activated(picker)`: the button takes the picked colour, the hex line
///   follows; `Activated(button)` is passed on.
/// - `Activated(hex edit)` (Enter): a valid hex is taken as the picker's
///   and the button's colour; `Activated(button)` is passed on.
///
/// ([`add_field`]): `EditChanged` / `Activated` of a
/// field's hex edit: a valid colour is the swatch's; `Activated(field)` is
/// passed on either way (the owner reads the edit's text). A pick sets the
/// field's hex edit too.
pub fn route(tree: &mut Tree, notify: Notify) -> Option<Notify> {
    if let Notify::EditChanged(id) | Notify::Activated(id) = notify
        && let Some(field) = field_of_edit(tree, id)
    {
        let format = tree
            .control_mut::<ColourButton>(field)
            .and_then(|b| b.hex)
            .map_or(HexFormat::Css, |(_, f)| f);
        if let Some(v) = format.parse(&edit_text(tree, id))
            && let Some(b) = tree.control_mut::<ColourButton>(field)
        {
            b.set_value(v);
        }
        return Some(Notify::Activated(field));
    }
    let Notify::Activated(id) = notify else {
        return Some(notify);
    };
    if let Some(value) = tree.control_mut::<ColourButton>(id).map(|b| b.value()) {
        if let Some(open) = tree.popup_of(id) {
            tree.close_popup(open);
            return None;
        }
        let scale = *tree.scale();
        let size = popup_size(&scale);
        if let Some(open) = tree.open_popup(id, size, Box::new(ColourPopup::new(id, value))) {
            let opened = tree.abs_rect(open).unwrap_or_default();
            let screen = tree.rect(tree.root()).unwrap_or_default();
            let r = place(opened, tree.abs_rect(id).unwrap_or_default(), screen);
            if r != opened {
                tree.set_window_rect(open, r);
            }
            let mut edit = EditBox::new();
            edit.set_submit_on_enter(true);
            edit.set_max_char_count(10);
            let _ = edit.set_text(&colour::hex(value).encode_utf16().collect::<Vec<_>>());
            let at = hex_edit_rect(r, &scale);
            let local = Rect::new(at.x - r.x, at.y - r.y, at.w, at.h);
            let e = tree.add(open, FrameSpec::new(local, Box::new(edit)));
            if let Some(p) = tree.control_mut::<ColourPopup>(open) {
                p.edit = Some(e);
            }
        }
        return None;
    }
    if let Some(p) = tree.control_mut::<ColourPopup>(id) {
        let (owner, value, edit) = (p.owner, p.value(), p.edit);
        if let Some(e) = edit
            && let Some(box_) = tree.control_mut::<EditBox>(e)
        {
            let _ = box_.set_text(&colour::hex(value).encode_utf16().collect::<Vec<_>>());
        }
        return set_owner(tree, owner, value);
    }
    let popup = tree.parent(id).filter(|&p| {
        tree.control_mut::<ColourPopup>(p)
            .is_some_and(|c| c.edit == Some(id))
    });
    if let Some(popup) = popup {
        let typed = tree
            .control_mut::<EditBox>(id)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
        let value = colour::parse_hex(&typed)?;
        let owner = tree.control_mut::<ColourPopup>(popup).map(|p| {
            p.set_value(value);
            p.owner
        })?;
        return set_owner(tree, owner, value);
    }
    Some(notify)
}

/// `owner` takes `value` (and a field's hex edit its text); its notify when
/// it changed.
fn set_owner(tree: &mut Tree, owner: FrameId, value: Argb) -> Option<Notify> {
    let b = tree.control_mut::<ColourButton>(owner)?;
    let changed = b.value() != value;
    b.set_value(value);
    let hex = b.hex;
    if changed && let Some((e, format)) = hex {
        set_edit_text(tree, e, &format.write(value));
    }
    changed.then_some(Notify::Activated(owner))
}

/// An edit's typed text.
fn edit_text(tree: &mut Tree, id: FrameId) -> String {
    tree.control_mut::<EditBox>(id)
        .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
}

/// Sets an edit's text.
fn set_edit_text(tree: &mut Tree, id: FrameId, text: &str) {
    if let Some(e) = tree.control_mut::<EditBox>(id) {
        let _ = e.set_text(&text.encode_utf16().collect::<Vec<_>>());
    }
}

/// The field ([`add_field`]) whose hex edit is `id`.
fn field_of_edit(tree: &mut Tree, id: FrameId) -> Option<FrameId> {
    let parent = tree.parent(id)?;
    tree.control_mut::<ColourButton>(parent)
        .is_some_and(|b| b.hex.is_some_and(|(e, _)| e == id))
        .then_some(parent)
}

/// One colour field at `rect` under `parent`: the client's swatch (a
/// [`ColourButton`], the frame returned) the row's height square, and its hex
/// edit beside it (a child, stretched with the field), spelling `value` in
/// `format`. A swatch click opens the picker ([`route`]).
pub fn add_field(
    tree: &mut Tree,
    parent: FrameId,
    rect: Rect,
    value: Argb,
    format: HexFormat,
) -> FrameId {
    use crate::game::layout::{FramePosition, frame_flags as f};
    let form = crate::game::form::Form::at(tree.scale());
    let id = tree.add(
        parent,
        FrameSpec::new(rect, Box::new(ColourButton::new(value))),
    );
    let mut edit = EditBox::new();
    edit.set_submit_on_enter(true);
    // `0xAARRGGBB` and the terminator (the edit's count holds it).
    edit.set_max_char_count(11);
    let _ = edit.set_text(&format.write(value).encode_utf16().collect::<Vec<_>>());
    let e = tree.add(id, FrameSpec::new(Rect::default(), Box::new(edit)));
    // The edit's drawn frame on the field's rows (`Form::edit`), right of
    // the swatch and a gap; stretched with the field.
    let row = Rect::new(0.0, 0.0, 1.0, form.row_h);
    let drawn = form.edit(row);
    let left = form.row_h + crate::game::form::ROW_GAP;
    let size = [left + 1.0, form.row_h];
    let at = Rect::new(left, drawn.y, 1.0, drawn.h);
    tree.set_position(
        e,
        FramePosition::from_rect(at, size, f::LEFT | f::RIGHT | f::TOP | f::BOTTOM),
    );
    if let Some(b) = tree.control_mut::<ColourButton>(id) {
        b.hex = Some((e, format));
    }
    id
}

/// [`add_field`] for a row lower than a button: the hex edit fills the field's
/// height.
pub fn add_low_field(tree: &mut Tree, parent: FrameId, value: Argb, format: HexFormat) -> FrameId {
    use crate::game::layout::{FramePosition, frame_flags as f};
    let id = add_field(tree, parent, Rect::default(), value, format);
    let left = crate::game::form::Form::at(tree.scale()).row_h + crate::game::form::ROW_GAP;
    let edit = tree.control_mut::<ColourButton>(id).and_then(|b| {
        b.low = true;
        b.hex
    });
    if let Some((e, _)) = edit {
        let at = FramePosition::from_rect(
            Rect::new(left, 0.0, 1.0, 1.0),
            [left + 1.0, 1.0],
            f::LEFT | f::RIGHT | f::TOP | f::BOTTOM,
        );
        tree.set_position(e, at);
    }
    id
}

/// Whether `n` concerns a colour field or button under
/// `window` (the control, its hex edit, its open picker or the picker's
/// hex line), so only its window passes it to [`route`]: a second
/// window's `route` would toggle the picker again.
pub fn owned_by(tree: &mut Tree, n: Notify, window: FrameId) -> bool {
    let (Notify::Activated(id) | Notify::EditChanged(id)) = n else {
        return false;
    };
    let popup_owner =
        |tree: &mut Tree, p: FrameId| tree.control_mut::<ColourPopup>(p).map(|c| c.owner);
    let owner = if tree.control_mut::<ColourButton>(id).is_some() {
        Some(id)
    } else if let Some(field) = field_of_edit(tree, id) {
        Some(field)
    } else if let Some(o) = popup_owner(tree, id) {
        Some(o)
    } else {
        tree.parent(id).and_then(|p| popup_owner(tree, p))
    };
    let mut at = owner;
    while let Some(f) = at {
        if f == window {
            return true;
        }
        at = tree.parent(f);
    }
    false
}

/// A field ([`add_field`]) or button shows `value`; a
/// field's hex edit is rewritten only when the colour changed (a preset, a
/// reset), so a half-typed text is kept while the colour stays.
pub fn set_field(tree: &mut Tree, id: FrameId, value: Argb) {
    let Some(b) = tree.control_mut::<ColourButton>(id) else {
        return;
    };
    let changed = b.value() != value;
    b.set_value(value);
    if changed && let Some((e, format)) = b.hex {
        set_edit_text(tree, e, &format.write(value));
    }
}

#[cfg(test)]
mod tests;
