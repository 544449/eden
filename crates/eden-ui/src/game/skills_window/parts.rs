//! The Skills and Attributes window's small controls.
//!
//! - [`BorderBox`]: the rounded box: template [`BOX_ART`], border [`BOX_BORDER`]
//! - [`Gap`]: a rule: one device pixel of [`GAP_ART`], 4 above, 3 below
//! - [`MenuButton`]: a menu button: background, icon and highlight
//! - [`GroupHeader`]: a group header: the open check ([`EXPAND_ART`]) and the name (style 8,
//!   `0xffffeab8`, hover `0xfffff5df`), placed by form `[UiCtlGroupHeader]`
//! - [`ArrowButton`]: an attribute arrow: [`ARROW_ART`] cell `type · 4 + state`, the number over it
//! - [`LevelBox`]: the attribute level in its box, border `{0, 1, 0, 1}`
//! - [`HelpBox`]: a help text in the tooltip's skin
//! - [`Grip`]: the pane toggle, art [`GRIP_ART`]

use eden_client::ui_strings::StringKey;
use egui::epaint::{Color32, Mesh, Vertex};

use super::super::skin::{self, ImageCell};
use super::super::strings::{TextSlot, shown};
use super::super::text::{self as gwtext, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use super::super::ui_art::RichText;
use super::super::widgets::tooltip;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit,
};

/// The box's template (path units `0x1129 0x0102`).
pub const BOX_ART: u32 = 134_698;
/// The box's other template (path units `0x378b 0x0102`), layer 9, no border:
/// what is put over the agent doll.
pub const DOLL_BOX_ART: u32 = 144_524;
/// The box's border: `[left, top, right, bottom]`.
pub const BOX_BORDER: [Unit; 4] = [6.0, 4.0, 6.0, 4.0];
/// The gap's line (path units `0x348f 0x0102`; `0x50dff 0x0105` for the other
/// variant): a 32 × 4 texture, its top 32 × 1 row.
pub const GAP_ART: u32 = 143_760;
/// The gap's margins above and below its line: 4 above, 3 below.
pub const GAP_MARGINS: [Unit; 2] = [4.0, 3.0];
/// The gap line's thickness: 1 px (one unit
/// here, assumed at other scales).
pub const GAP_LINE: Unit = 1.0;
/// The open check's image list (path units `0xf575 0x0102`): 16²
/// cells in 32², `checked · 2 + hovered` ("+" closed, "−" open).
pub const EXPAND_ART: u32 = 193_142;
/// The attribute arrows' image list (path `0xabf1 0x0101`; 388484 on mobile):
/// 32² cells in 128 × 64, row 0 the lowering arrows, row 1 the raising.
pub const ARROW_ART: u32 = 109_042;
/// The mobile interface's, the same cells at twice the size.
pub const ARROW_ART_MOBILE: u32 = 388_484;
/// The pane toggle's art (path `0x3f9f 0x0104`):
/// 64 × 64, four 64 × 16 rows, `checked · 2 + hovered`.
pub const GRIP_ART: u32 = 277_152;
/// The grip's native size.
pub const GRIP_SIZE: [Unit; 2] = [64.0, 12.0];
/// The art reaches this far past the frame's bottom.
const GRIP_ART_BELOW: Unit = 5.0;
/// The menu buttons' hover highlight (path `0x573b 0x0102`), op `0xe`.
pub const MENU_HIGHLIGHT: u32 = 152_636;
/// A menu button's side. The 24² art cells draw into it
/// (assumed).
pub const MENU_SIZE: Unit = super::menu::BUTTON;
/// The labels' colour (`0xffffeab8`).
pub const LABEL: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// A group header's hover colour (`0xfffff5df`).
pub const LABEL_HOVER: [u8; 4] = [0xff, 0xf5, 0xdf, 0xff];
/// Text style 8 (Header2): the group headers and the profession label.
pub const STYLE_HEADER: u32 = 8;
/// Forms file 96337 `[UiCtlGroupHeader]`:
/// `DefSize = 300, 25`, `CheckOpen = 1, 4, 16, 16, ltb`,
/// `TxtName = 18, 6, 282, 18, ltrb`.
pub const HEADER_H: Unit = 25.0;
/// `[UiCtlGroupHeader]` the open check's place.
const CHECK_RECT: Rect = Rect::new(1.0, 4.0, 16.0, 16.0);
/// `[UiCtlGroupHeader]` `TxtName`'s left and top.
const NAME_AT: [Unit; 2] = [18.0, 6.0];
/// `[UiCtlGroupHeader]` `TxtName`'s height.
const NAME_H: Unit = 18.0;
/// Forms file 96337 `[UiCtlGroupHeaderMobile]`, used on the mobile
/// interface:
/// `TxtName = 24, 10, 282, 18, ltrb`.
pub const HEADER_H_MOBILE: Unit = 33.0;
/// `[UiCtlGroupHeaderMobile]` the open check's place.
const CHECK_RECT_MOBILE: Rect = Rect::new(-1.0, 4.0, 24.0, 24.0);
/// `[UiCtlGroupHeaderMobile]` `TxtName`'s left and top.
const NAME_AT_MOBILE: [Unit; 2] = [24.0, 10.0];
/// Where [`EXPAND_ART`]'s cells are drawn, of their height: rows 2 to 15 of
/// 16 (rows 0 and 1 are clear), as `[top, height]`.
const EXPAND_BODY: [Unit; 2] = [2.0 / 16.0, 14.0 / 16.0];

/// A group header's height on `tree`: [`HEADER_H_MOBILE`] on the mobile
/// interface, else [`HEADER_H`]. [`GroupHeader`] draws by its frame's
/// height, so a header placed this tall wears the mobile form.
#[must_use]
pub fn header_h(tree: &super::super::Tree) -> Unit {
    if tree.is_mobile() {
        HEADER_H_MOBILE
    } else {
        HEADER_H
    }
}

/// Draws `text` in `rect` (one line, `flags`), the band keyed by `view`'s
/// frame and `generation`.
#[allow(clippy::too_many_arguments, reason = "one TextRequest field each")]
pub fn line(
    text: &RichText,
    generation: u32,
    rect: Rect,
    style: u32,
    effects: u32,
    colour: [u8; 4],
    flags: u32,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    let style = LineStyle {
        style,
        effects,
        colour,
        flags,
    };
    line_slots(text, &[], generation, rect, style, view, out, res);
}

/// A [`fn@line`]'s style.
#[derive(Clone, Copy, Debug)]
pub struct LineStyle {
    /// The text style.
    pub style: u32,
    /// Extra effects.
    pub effects: u32,
    /// The colour.
    pub colour: [u8; 4],
    /// `LayoutFlags` bits (one line is added).
    pub flags: u32,
}

/// [`fn@line`] with `slots` filling the text's `RunContent::Slot`s: a wire
/// string's numbers and names (`LabelNow::slots`).
#[allow(clippy::too_many_arguments, reason = "one TextRequest field each")]
pub fn line_slots(
    text: &RichText,
    slots: &[SlotValue<'_>],
    generation: u32,
    rect: Rect,
    s: LineStyle,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    let LineStyle {
        style,
        effects,
        colour,
        flags,
    } = s;
    let req = TextRequest {
        text,
        rect,
        style,
        extra_effects: effects,
        colour: Some(colour),
        flags: LayoutFlags(flags | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots,
        frame: view.id,
        generation,
    };
    let _ = gwtext::frame_text(out, res, &req, view);
}

/// The rounded box over the frame rect, layer 0.
#[derive(Debug, Default)]
pub struct BorderBox;

impl Control for BorderBox {
    fn kind(&self) -> &'static str {
        "border_box"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nine_slice(
            out,
            res,
            BOX_ART,
            view.rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// A gap's line of `art` (a `32 × 4` texture, its first row)
/// across `view`, [`GAP_MARGINS`] in.
pub fn draw_gap(view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources, art: u32) {
    let r = view.rect;
    let line = Rect::new(r.x, r.y + GAP_MARGINS[0], r.w, GAP_LINE);
    let cell = ImageCell {
        index: 0,
        cell: [32, 1],
        sheet: [32, 4],
    };
    skin::image(
        out,
        res,
        art,
        Some(cell),
        line,
        view.scale,
        [0xff; 4],
        Blend::Alpha,
    );
}

/// A horizontal gap: the line across the frame's middle row.
#[derive(Debug, Default)]
pub struct Gap;

impl Control for Gap {
    fn kind(&self) -> &'static str {
        "gap"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_gap(view, out, res, GAP_ART);
    }
}

/// The wide gap's template: a rule with a cap at
/// each end.
pub const WIDE_GAP_ART: u32 = 294_789;
/// The wide gap's native height; it has no border.
pub const WIDE_GAP_HEIGHT: Unit = 12.0;
/// How far the wide gap's rule reaches past its frame, left and
/// right: to a window's edges.
pub const WIDE_GAP_REACH: [Unit; 2] = [7.0, 8.0];
/// Its caps' width.
const WIDE_GAP_CAP: Unit = 5.0;

/// The wide gap: [`WIDE_GAP_ART`] over the whole
/// frame, the caps unstretched. The frame already carries
/// [`WIDE_GAP_REACH`].
#[derive(Debug, Default)]
pub struct WideGap;

impl Control for WideGap {
    fn kind(&self) -> &'static str {
        "gap"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let Some((tex, _)) = res.image(WIDE_GAP_ART) else {
            return;
        };
        let rule = skin::NineSlice {
            x: skin::SliceAxis::new(r.x, r.x + r.w, WIDE_GAP_CAP, WIDE_GAP_CAP, 32.0),
            y: skin::SliceAxis::new(r.y, r.y + r.h, 0.0, 0.0, 16.0),
        };
        out.push_mesh(rule.mesh(view.scale, tex, [0xff; 4]), Blend::Alpha);
    }
}

/// The vertical gap's margins left and right of its line.
pub const VERTICAL_GAP_MARGIN: Unit = 3.0;

/// A vertical gap: the line down the frame's middle column,
/// [`GAP_ART`]'s row turned.
#[derive(Debug, Default)]
pub struct VerticalGap;

impl VerticalGap {
    /// Its width: the line between its margins.
    pub const WIDTH: Unit = 2.0 * VERTICAL_GAP_MARGIN + GAP_LINE;
}

impl Control for VerticalGap {
    fn kind(&self) -> &'static str {
        "gap"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        /// The art's top row of four.
        const ROW_V: f32 = 0.125;
        let Some((tex, _)) = res.image(GAP_ART) else {
            return;
        };
        let r = view.rect;
        let line = Rect::new(r.x + VERTICAL_GAP_MARGIN, r.y, GAP_LINE, r.h);
        let d = view.scale.to_device(line);
        let mut mesh = Mesh::with_texture(tex.texture_id());
        let corners = [
            (d.x, d.y, 0.0),
            (d.x + d.w, d.y, 0.0),
            (d.x + d.w, d.y + d.h, 1.0),
            (d.x, d.y + d.h, 1.0),
        ];
        for (x, y, u) in corners {
            mesh.vertices.push(Vertex {
                pos: egui::pos2(x, y),
                uv: egui::pos2(u, ROW_V),
                color: Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        out.push_mesh(mesh, Blend::Alpha);
    }
}

/// A press released inside: a button click.
fn click(view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
    match ev {
        FrameEvent::Release { inside: true } if view.enabled => Some(Notify::Activated(view.id)),
        _ => None,
    }
}

/// One image list: file, cell, sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageList {
    /// The file.
    pub file: u32,
    /// A cell's texels.
    pub cell: [u32; 2],
    /// The sheet's texels.
    pub sheet: [u32; 2],
}

impl ImageList {
    /// Draws cell `index` over `rect`.
    pub fn draw(
        self,
        index: u32,
        rect: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let cell = ImageCell {
            index,
            cell: self.cell,
            sheet: self.sheet,
        };
        skin::image(
            out,
            res,
            self.file,
            Some(cell),
            rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// A menu button: a background cell by state, an icon cell, the highlight under
/// the pointer.
///
/// **Which part is which**: each background and icon pair is a *pushed* look
/// (pushed or menu open) and an *idle* one; the hover highlight is a third
/// part. Every icon pair is (idle even cell, pushed = idle + 1).
#[derive(Debug)]
pub struct MenuButton {
    /// The backgrounds and their cells: disabled, pushed, up.
    pub background: (ImageList, [u32; 3]),
    /// The icons.
    pub icons: ImageList,
    /// The idle icon's cell; pushed draws the next one.
    pub icon: u32,
    /// The button's menu is open: drawn pushed.
    pub open: bool,
}

impl Control for MenuButton {
    fn kind(&self) -> &'static str {
        "menu_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let [disabled, pushed, up] = self.background.1;
        let down = view.enabled && (view.pressed || self.open);
        let bg = if !view.enabled {
            disabled
        } else if down {
            pushed
        } else {
            up
        };
        self.background.0.draw(bg, view.rect, view, out, res);
        let icon = if down {
            self.icon.saturating_add(1)
        } else {
            self.icon
        };
        self.icons.draw(icon, view.rect, view, out, res);
        // The highlight only while idle.
        if view.hovered && view.enabled && !down {
            skin::image(
                out,
                res,
                MENU_HIGHLIGHT,
                None,
                view.rect,
                view.scale,
                [0xff; 4],
                Blend::Mod2x,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        click(view, ev)
    }
}

/// A group header: the expander and the name. A click toggles.
#[derive(Debug)]
pub struct GroupHeader {
    /// The name.
    pub name: LabelText,
    /// The button is checked: open ("−").
    pub open: bool,
    /// Fixed: no expander, not clickable.
    pub fixed: bool,
}

impl Control for GroupHeader {
    fn kind(&self) -> &'static str {
        "group_header"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let hovered = view.hovered && !self.fixed;
        // A header placed [`HEADER_H_MOBILE`] tall is the mobile form's.
        let mobile = r.h >= HEADER_H_MOBILE - 0.5;
        let (check, name_at) = if mobile {
            (CHECK_RECT_MOBILE, NAME_AT_MOBILE)
        } else {
            (CHECK_RECT, NAME_AT)
        };
        if !self.fixed {
            let list = ImageList {
                file: EXPAND_ART,
                cell: [16, 16],
                sheet: [32, 32],
            };
            let index = u32::from(self.open)
                .saturating_mul(2)
                .saturating_add(u32::from(hovered));
            list.draw(index, check.translate([r.x, r.y]), view, out, res);
        }
        let Some((name, generation)) = self.name.resolve(res) else {
            return;
        };
        // Eden's own windows put a name's capitals on the middle of its rect
        // (`LinePlacement::CapBand`), so there it is the box as drawn; the
        // form's rect is 2 units lower, right only for the client's line box.
        let [top, height] = if out.toolbox_look() {
            [check.y + check.h * EXPAND_BODY[0], check.h * EXPAND_BODY[1]]
        } else {
            [name_at[1], NAME_H]
        };
        let at = Rect::new(
            r.x + name_at[0],
            r.y + top,
            (r.w - name_at[0]).max(0.0),
            height,
        );
        let colour = if hovered { LABEL_HOVER } else { LABEL };
        // A composed name (a sort's number inside the header) is a wire
        // string: its numbers are slots.
        let slots = name.slots();
        let style = LineStyle {
            style: STYLE_HEADER,
            effects: effect::SHADOW,
            colour,
            flags: LayoutFlags::V_CENTRE,
        };
        line_slots(name.rich(), &slots, generation, at, style, view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if self.fixed {
            return None;
        }
        click(view, ev)
    }
}

/// An attribute arrow button (type 0 lowers, 1 raises).
#[derive(Debug)]
pub struct ArrowButton {
    /// The button type: 0 lowers, 1 raises.
    pub raise: bool,
    /// The refund or the cost.
    pub number: RichText,
    /// The number's band generation (moves with it).
    pub generation: u32,
    /// The art's side, units ([`ARROW_SIDE`]; the
    /// Playstyle window's shorter rows shrink it to the row, **OURS**).
    pub side: Unit,
}

/// The number's colours: disabled, hovered, otherwise.
const ARROW_TEXT: [[u8; 4]; 3] = [
    [0xa0, 0xa0, 0xa0, 0xff],
    [0xff, 0xf5, 0xdf, 0xff],
    [0xf0, 0xf0, 0xf0, 0xff],
];
/// The arrow's side: a 32² cell (64² on mobile) centred on the 25 × 16 frame.
pub const ARROW_SIDE: Unit = 32.0;
/// The mobile row's, of [`ARROW_ART_MOBILE`]'s cells.
pub const ARROW_SIDE_MOBILE: Unit = 64.0;

impl Control for ArrowButton {
    fn kind(&self) -> &'static str {
        "attrib_button"
    }

    /// The cell `type · 4 + state` (0 up, 1 under the pointer, 2 pushed,
    /// 3 disabled) centred on the frame; the number centred, `0xffa0a0a0`
    /// disabled, `0xfffff5df` under the pointer, else `0xfff0f0f0`, soft
    /// shadow, nudged by the type (the lowering 1 down, the raising 2 down or
    /// 3 pushed; 1 left under the pointer; 1 left and 1 down more disabled).
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let state = if !view.enabled {
            3
        } else if view.pressed {
            2
        } else {
            u32::from(view.hovered)
        };
        let list = if self.side > ARROW_SIDE {
            ImageList {
                file: ARROW_ART_MOBILE,
                cell: [64, 64],
                sheet: [256, 128],
            }
        } else {
            ImageList {
                file: ARROW_ART,
                cell: [32, 32],
                sheet: [128, 64],
            }
        };
        let half = self.side * 0.5;
        let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let art = Rect::new(cx - half, cy - half, self.side, self.side);
        let cell = u32::from(self.raise)
            .saturating_mul(4)
            .saturating_add(state);
        list.draw(cell, art, view, out, res);
        let mut dx: Unit = if view.hovered && view.enabled {
            -1.0
        } else {
            0.0
        };
        let mut dy: Unit = if !self.raise {
            1.0
        } else if view.pressed {
            3.0
        } else {
            2.0
        };
        if !view.enabled {
            dx -= 1.0;
            dy += 1.0;
        }
        let colour = if !view.enabled {
            ARROW_TEXT[0]
        } else if view.hovered {
            ARROW_TEXT[1]
        } else {
            ARROW_TEXT[2]
        };
        line(
            &self.number,
            self.generation,
            art.translate([dx, dy]),
            u32::MAX,
            effect::SOFT_SHADOW,
            colour,
            LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE,
            view,
            out,
            res,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        click(view, ev)
    }
}

/// The attribute level's colours: above the bought rank, equal, below.
pub const LEVEL_COLOURS: [[u8; 4]; 3] = [
    [0x4b, 0xb3, 0xf6, 0xff],
    [0xf0, 0xf0, 0xf0, 0xff],
    [0xe6, 0x50, 0x46, 0xff],
];

/// The attribute level: the effective rank in the box, coloured against the
/// bought rank.
#[derive(Debug)]
pub struct LevelBox {
    /// The effective rank.
    pub number: RichText,
    /// Its band generation.
    pub generation: u32,
    /// The colour ([`LEVEL_COLOURS`]).
    pub colour: [u8; 4],
}

impl Control for LevelBox {
    fn kind(&self) -> &'static str {
        "attrib_level"
    }

    /// The box over the frame rect; the text (centred both ways) the frame's
    /// size, one unit lower.
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        skin::nine_slice(out, res, BOX_ART, r, view.scale, [0xff; 4], Blend::Alpha);
        let inner = Rect::new(r.x, r.y + 1.0, r.w, r.h);
        line(
            &self.number,
            self.generation,
            inner,
            u32::MAX,
            effect::SOFT_SHADOW,
            self.colour,
            LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE,
            view,
            out,
            res,
        );
    }
}

/// A help text in place of what it covers, centred in the tip's skin.
#[derive(Debug)]
pub struct HelpBox {
    text: TextSlot,
}

impl HelpBox {
    /// The help `text`.
    #[must_use]
    pub fn new(text: u32) -> Self {
        Self {
            text: TextSlot::new(StringKey::Id(text)),
        }
    }

    /// Shows `text`.
    pub fn set_text(&mut self, text: u32) {
        self.text.set_key(StringKey::Id(text));
    }
}

impl Control for HelpBox {
    fn kind(&self) -> &'static str {
        "help_box"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = tooltip::draw_box(out, res, view.rect, view.scale, [0xff; 4], None);
        let Some((text, generation)) = shown(&self.text, res.strings()) else {
            return;
        };
        let [left, top, right, bottom] = tooltip::BORDER;
        let req = TextRequest {
            text: text.rich(),
            rect: Rect::new(
                r.x + left,
                r.y + top,
                (r.w - left - right).max(0.0),
                (r.h - top - bottom).max(0.0),
            ),
            style: u32::MAX,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        let _ = gwtext::frame_text(out, res, &req, view);
    }
}

/// The pane toggle: the "▲▲▲" grip over the bar's top edge, a
/// check button.
#[derive(Debug, Default)]
pub struct Grip {
    /// The button is checked: the list hidden; it
    /// then draws rows 2/3 (▼), else 0/1 (▲).
    pub checked: bool,
}

impl Control for Grip {
    fn kind(&self) -> &'static str {
        "pane_toggle"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The frame's mouse focus, not the press, picks the lit row.
        let row = u32::from(self.checked)
            .saturating_mul(2)
            .saturating_add(u32::from(view.hovered));
        let list = ImageList {
            file: GRIP_ART,
            cell: [64, 16],
            sheet: [64, 64],
        };
        let r = view.rect;
        let art = Rect::new(r.x, r.y, r.w, r.h + GRIP_ART_BELOW);
        list.draw(row, art, view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        click(view, ev)
    }
}
