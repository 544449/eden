//! GWToolbox's Pcons window (`PconsWindow::Draw`, `Pcon::Draw`) drawn with
//! the client's parts. **OURS**: an Eden feature taken from GWToolbox;
//! shown from the Eden: Interface tab (`EdenPref::PconsWindow`, hidden by
//! default). The rules are `eden_client::pcons`'; nothing here sends — the
//! host turns a decision into `CtoS 126`.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | the window | an `ImGui` window centred at first use (`PconsWindow.cpp:588`); here the salvage dialog's chrome ([`super::salvage::WINDOW_STYLE`]) with a close box |
//! | the master button | "Enabled" / "Disabled", the full width, on top (`:613`–`:619`) |
//! | the grid | `items_per_row` 3 columns (`:625`), each cell `Pcon::size` 46 px (`Pcons.cpp:34`), cell padding 1 px |
//! | a cell | the item's image, behind it `enabled_bg_color` `ARGB(102, 0, 255, 0)` while enabled (`:133`); a click toggles it |
//! | the count | top-left, `header1` (20 px), black at +1 px, then red at 0, yellow under the threshold, else green (`:145`–`:163`); not while loading |
//!
//! | the storage count | bottom-left, black at +1 px, then `ImVec4(0.75, 0.75, 0.75, 1)`, in an outpost with `show_storage_quantity` (`Pcons.cpp` 171–176) |
//! | the collapsed caption's tick / cross | `show_enabled_status_in_title` (on, `PconsWindow.cpp` 608-625): green `(0, 200, 0, 230)` tick when enabled, red `(200, 0, 0, 230)` cross when not, left of the pin at the close box's size (GWToolbox: `2.5` bar heights from the right); drawn as two strokes each (GWToolbox: Font Awesome glyphs; **OURS**: no icon font in Eden) |
//! | "Off @ end", "Off @ boss" | check boxes under the grid, each on its own row, in an elite area with `show_auto_disable_pcons_tickbox` (`PconsWindow.cpp` 654–660); the client's check button ([`CheckBox`]) |
//!
//! Eden's divergences: the icon is the client's image of the pcon's item model file from the
//! archive ([`model_icon`]; as GWToolbox's `Pcon::GetTexture`, held or not — GWToolbox ships wiki
//! PNGs, Eden never does); a cell without an icon shows GWToolbox's abbreviation; the master
//! button's text is not coloured (GWToolbox's green / red); no tooltip; the boxes' help marks are
//! not drawn (their Options rows carry the help).
//!
//! Source: layout from GWToolbox++ `PconsWindow.cpp`, `Pcons.cpp`
//! (`origin/dev` `090f4ef59`); art and controls as above.

use std::cell::Cell;

use eden_client::eden_text::EdenText;
use eden_client::pcons::{Pcon, PconSlot};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::inventory::{SlotItem, draw_slot, style as image_style};
use super::strings::StringState;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiScale, Unit, skin,
};

/// The frame name.
pub const FRAME_NAME: &str = "EdenPcons";
/// The window's style word: the salvage dialog's (a close box).
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// `PconsWindow::Settings::items_per_row`.
pub const ITEMS_PER_ROW: usize = 3;
/// `Pcon::size` (units, so a cell follows the
/// interface size; in px its counts overlapped at s4).
pub const CELL_PX: f32 = 46.0;
/// `ImGuiStyleVar_CellPadding` (1, 1), units.
const CELL_PAD: Unit = 1.0;
/// `Pcon::enabled_bg_color`, `ARGB(102, 0, 255, 0)`, as RGBA.
pub const ENABLED_BG: [u8; 4] = [0, 0xff, 0, 102];
/// The count at 0: `ImVec4(1, 0, 0, 1)`.
pub const COUNT_EMPTY: [u8; 4] = [0xff, 0, 0, 0xff];
/// Under the threshold: `ImVec4(1, 1, 0, 1)`.
pub const COUNT_LOW: [u8; 4] = [0xff, 0xff, 0, 0xff];
/// Otherwise: `ImVec4(0, 1, 0, 1)`.
pub const COUNT_OK: [u8; 4] = [0, 0xff, 0, 0xff];
/// The count's shadow, `ImVec4(0, 0, 0, 1)`, 1 px right and down.
const SHADOW: [u8; 4] = [0, 0, 0, 0xff];
/// The label's colour while no icon is known.
const LABEL: [u8; 4] = [0xff; 4];
/// The storage count, `ImVec4(0.75, 0.75, 0.75, 1)`.
pub const STORAGE: [u8; 4] = [0xbf, 0xbf, 0xbf, 0xff];

/// `pcon`'s icon, GWToolbox's `Pcon::GetTexture`
/// (`Resources::GetItemImage(model_file_id)`, `PconsWindow.cpp` 298-374):
/// the image of its item model file from the archive, whether or not one is
/// held.
#[must_use]
pub const fn model_icon(pcon: Pcon) -> SlotItem {
    SlotItem::model_image(pcon.model_file_id())
}

/// One cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PconCell {
    /// The pcon (or refiller).
    pub pcon: PconSlot,
    /// Its own enable.
    pub enabled: bool,
    /// `quantity` (`None` while loading: not drawn).
    pub count: Option<u32>,
    /// Its image ([`model_icon`]); `None`: the abbreviation.
    pub icon: Option<SlotItem>,
    /// The count under which its number turns yellow
    /// (`Pcon::threshold` by default; the Options pcons list's).
    pub threshold: u32,
    /// `quantity_storage`, shown at the bottom (`None`: not shown).
    pub storage: Option<u32>,
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PconsView {
    /// The master switch.
    pub master: bool,
    /// The cells, in the window's order.
    pub cells: Vec<PconCell>,
    /// `items_per_row` ([`ITEMS_PER_ROW`] by default).
    pub per_row: usize,
    /// `Pcon::size`, units ([`CELL_PX`] by default).
    pub cell_px: u32,
    /// `Pcon::enabled_bg_color` ([`ENABLED_BG`] by
    /// default), RGBA.
    pub enabled_bg: [u8; 4],
    /// `show_enable_button` (on): the master button at the
    /// top; off, no button and the cells start at the top (fixed at open).
    pub show_master: bool,
    /// "Off @ end" (`disable_cons_on_objective_completion`), shown when
    /// `Some` (fixed at open: a change opens the window again).
    pub off_end: Option<bool>,
    /// "Off @ boss" (`disable_cons_in_final_room`), as `off_end`.
    pub off_boss: Option<bool>,
    /// `show_enabled_status_in_title` (on): the collapsed
    /// window's caption shows the master switch as a tick or a cross.
    pub title_status: bool,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PconsNotify {
    /// Not the window's.
    Pass(Notify),
    /// The master button.
    Master,
    /// A cell: toggle that pcon.
    Toggle(PconSlot),
    /// "Off @ end" ticked or unticked.
    OffEnd(bool),
    /// "Off @ boss" ticked or unticked.
    OffBoss(bool),
    /// The close box.
    Close,
}

/// `Pcon::Draw`'s count colour.
#[must_use]
pub const fn count_colour(count: u32, threshold: u32) -> [u8; 4] {
    if count == 0 {
        COUNT_EMPTY
    } else if count < threshold {
        COUNT_LOW
    } else {
        COUNT_OK
    }
}

/// A text request for `rich` at `rect`.
fn request<'a>(
    view: &FrameView<'_>,
    rich: &'a RichText,
    rect: Rect,
    colour: [u8; 4],
    flags: u32,
    generation: u32,
) -> TextRequest<'a> {
    TextRequest {
        text: rich,
        rect,
        style: text::DEFAULT_STYLE,
        extra_effects: 0,
        colour: Some(colour),
        flags: LayoutFlags(flags),
        hovered_anchor: None,
        slots: &[],
        frame: view.id,
        generation,
    }
}

/// `req` drawn at `scale`, clipped to the cell (`view.rect`): nothing a
/// cell draws shows past it.
fn draw_in_cell(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    req: &TextRequest<'_>,
    scale: &UiScale,
) {
    let clip = text::client_clip(view).intersect(view.scale.to_device(view.rect));
    out.with_clip(clip, |l| {
        let _ = text::text(l, res, req, scale);
    });
}

/// `scale` with its text `offset` steps larger (negative: smaller).
fn stepped(scale: &UiScale, offset: i32) -> UiScale {
    let mut s = *scale;
    s.inputs.text_adjust = s.inputs.text_adjust.saturating_add(offset);
    s
}

/// How the label fits its cell: a text-step offset and whether it wraps.
type LabelFit = (i32, bool);

/// The label's fit (**OURS**: GWToolbox always has an icon): one line at
/// the largest step that fits the cell's width, else wrapped at the
/// largest step whose lines fit its height, else the smallest step,
/// wrapped (and clipped by [`draw_in_cell`]).
fn fit_label(
    res: &mut Resources,
    view: &FrameView<'_>,
    rich: &RichText,
    generation: u32,
) -> LabelFit {
    let r = view.rect;
    let floor = view.scale.text_step().max(0).saturating_neg();
    let steps = || (floor..=0).rev();
    let fits = |res: &mut Resources, offset: i32, flags: u32| {
        let req = request(view, rich, r, LABEL, flags, generation);
        let [w, h] = text::measure(res, &req, &stepped(view.scale, offset));
        w <= r.w && h <= r.h
    };
    if let Some(o) = steps().find(|&o| fits(res, o, LayoutFlags::NO_WRAP)) {
        return (o, false);
    }
    steps()
        .find(|&o| fits(res, o, 0))
        .map_or((floor, true), |o| (o, true))
}

/// The count's and the storage count's inset from the cell's edges, device px
/// (the cell is [`CELL_PX`] px at every size; GWToolbox draws the counts at the
/// corner, 0 and 2 px in; **OURS**: 2 px each, so they clear the rectangle).
const COUNT_INSET_PX: f32 = 2.0;
/// The opaque alpha (`GetOpaqueContentUv`'s `alpha_threshold`, kept above).
const OPAQUE_ALPHA: u8 = 16;

/// GWToolbox's `ImGui::GetOpaqueContentUv` (`ImGuiAddons.cpp` 795-834): `img`'s
/// texels above [`OPAQUE_ALPHA`] cut to a square centred on them (shifted back
/// inside the image), as `[u0, v0, u1, v1]`; `None` when fully transparent.
#[allow(
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    reason = "texel indices inside the image; texel counts to UV"
)]
pub(super) fn opaque_square_uv(img: &eden_client::ui_art::UiImage) -> Option<[f32; 4]> {
    let (w, h) = (img.width as usize, img.height as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (i, px) in img.rgba.as_chunks::<4>().0.iter().enumerate().take(w * h) {
        if px[3] <= OPAQUE_ALPHA {
            continue;
        }
        let (x, y) = (i % w, i.div_euclid(w));
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    if x0 > x1 || y0 > y1 {
        return None;
    }
    let (wf, hf) = (w as f32, h as f32);
    let side = ((x1 + 1 - x0).max(y1 + 1 - y0)) as f32;
    let left = ((x0 + x1 + 1) as f32 - side)
        .mul_add(0.5, 0.0)
        .clamp(0.0, (wf - side).max(0.0));
    let top = ((y0 + y1 + 1) as f32 - side)
        .mul_add(0.5, 0.0)
        .clamp(0.0, (hf - side).max(0.0));
    Some([
        left / wf,
        top / hf,
        (left + side).min(wf) / wf,
        (top + side).min(hf) / hf,
    ])
}

/// The counts' band: `cell` less [`COUNT_INSET_PX`] each side at
/// `px_per_unit`.
fn count_rect(cell: Rect, px_per_unit: f32) -> Rect {
    let i = (COUNT_INSET_PX / px_per_unit.max(f32::EPSILON))
        .min(cell.w * 0.25)
        .min(cell.h * 0.25);
    Rect::new(
        cell.x + i,
        cell.y + i,
        (cell.w - 2.0 * i).max(0.0),
        (cell.h - 2.0 * i).max(0.0),
    )
}

/// A cell's frame.
#[derive(Debug)]
struct CellFrame {
    cell: PconCell,
    /// The enabled background ([`PconsView::enabled_bg`]).
    enabled_bg: [u8; 4],
    /// Bumped when the count changes (the band key).
    generation: u32,
    /// The label's fit, for the scale step, language and string version it
    /// was measured at.
    fit: Cell<Option<([i32; 3], LabelFit)>>,
    /// The pcon's name as a tip while hovered (the
    /// Hero Builds editor's cells, `SetTooltip(pcon->chat)`).
    tip: bool,
    /// The icon's opaque square ([`opaque_square_uv`]) by its model file.
    crop: Cell<Option<(u32, [f32; 4])>>,
}

impl CellFrame {
    /// `Pcon::Draw`'s `ImageButton` over the cell: the icon cut to its opaque
    /// square (as GWToolbox's `GetOpaqueContentUv`), filling the cell's square,
    /// centred; the slot art's place (left-anchored, taller than the cell)
    /// until it loads.
    fn draw_icon(
        &self,
        icon: &SlotItem,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let r = view.rect;
        let dye = eden_client::ui_art::ItemDye {
            flags: icon.flags,
            color: icon.color,
            material: icon.material,
        };
        let uv = match self.crop.get() {
            Some((file, uv)) if file == icon.file_id => Some(uv),
            _ => {
                let uv = res
                    .item_icon_image(icon.file_id, dye)
                    .as_deref()
                    .and_then(opaque_square_uv);
                if let Some(uv) = uv {
                    self.crop.set(Some((icon.file_id, uv)));
                }
                uv
            }
        };
        match (uv, res.item_icon(icon.file_id, dye)) {
            (Some(uv), Some((tex, _))) => {
                let side = r.w.min(r.h);
                let at = Rect::new(
                    r.x + (r.w - side) * 0.5,
                    r.y + (r.h - side) * 0.5,
                    side,
                    side,
                );
                out.push_quad(
                    view.scale.to_device(at),
                    uv,
                    tex,
                    [0xff; 4],
                    super::Blend::Alpha,
                );
            }
            _ => draw_slot(
                Some(icon),
                None,
                image_style::NO_BACKGROUND,
                r,
                out,
                res,
                view.scale,
            ),
        }
    }
}

impl Control for CellFrame {
    fn kind(&self) -> &'static str {
        "eden_pcon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if self.cell.enabled {
            skin::solid(out, r, view.scale, self.enabled_bg);
        }
        if let Some(icon) = &self.cell.icon {
            self.draw_icon(icon, view, out, res);
        } else {
            let key = StringKey::Eden {
                text: self.cell.pcon.label(),
                num: None,
            };
            if let StringState::Ready(t) = res.strings().get(key) {
                let rich = t.rich().clone();
                let version = res.strings().version(key);
                #[allow(
                    clippy::cast_possible_wrap,
                    reason = "a string version and a language index, compared only"
                )]
                let at = [
                    view.scale.text_step(),
                    view.scale.inputs.language as i32,
                    version as i32,
                ];
                let (offset, wraps) = match self.fit.get() {
                    Some((k, f)) if k == at => f,
                    _ => {
                        let f = fit_label(res, view, &rich, version);
                        self.fit.set(Some((at, f)));
                        f
                    }
                };
                let centre = LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE;
                let flags = if wraps {
                    centre
                } else {
                    centre | LayoutFlags::NO_WRAP
                };
                let req = request(view, &rich, r, LABEL, flags, version);
                draw_in_cell(out, res, view, &req, &stepped(view.scale, offset));
            }
        }
        // The counts [`COUNT_INSET_PX`] in from the edges, so they clear the
        // cell's rectangle.
        let inner = count_rect(r, view.scale.px_per_unit);
        if let Some(n) = self.cell.count {
            let rich = RichText::from_text(&n.to_string());
            let px = 1.0 / view.scale.px_per_unit.max(f32::EPSILON);
            let colour = count_colour(n, self.cell.threshold);
            let shadow = Rect::new(inner.x + px, inner.y + px, inner.w, inner.h);
            let flags = LayoutFlags::NO_WRAP;
            let g = self.generation;
            let req = request(view, &rich, shadow, SHADOW, flags, g);
            draw_in_cell(out, res, view, &req, view.scale);
            let req = request(view, &rich, inner, colour, flags, g);
            draw_in_cell(out, res, view, &req, view.scale);
        }
        if let Some(n) = self.cell.storage {
            let rich = RichText::from_text(&n.to_string());
            let px = 1.0 / view.scale.px_per_unit.max(f32::EPSILON);
            let flags = LayoutFlags::NO_WRAP | LayoutFlags::BOTTOM;
            let g = self.generation;
            let shadow = Rect::new(inner.x + px, inner.y + px, inner.w, inner.h);
            let req = request(view, &rich, shadow, SHADOW, flags, g);
            draw_in_cell(out, res, view, &req, view.scale);
            let req = request(view, &rich, inner, STORAGE, flags, g);
            draw_in_cell(out, res, view, &req, view.scale);
        }
        if self.tip && view.hovered {
            let key = StringKey::Eden {
                text: self.cell.pcon.label(),
                num: None,
            };
            super::widgets::tooltip::draw_line_tip(out, res, view.scale, view.rect, &[key]);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// One cell as its own control (the Hero
/// Builds editor's pcons row, `TeamBuild.cpp` 1193-1214): `cell` drawn as
/// the window draws it, behind it `enabled_bg` while enabled; a press is
/// `Activated`; hovered, the pcon's name as a tip.
#[must_use]
pub fn cell_control(cell: PconCell, enabled_bg: [u8; 4]) -> Box<dyn Control> {
    Box::new(CellFrame {
        cell,
        enabled_bg,
        generation: 0,
        fit: Cell::new(None),
        tip: true,
        crop: Cell::new(None),
    })
}

/// The master button's text.
const fn master_text(on: bool) -> EdenText {
    if on {
        EdenText::PconsEnabled
    } else {
        EdenText::PconsDisabled
    }
}

/// The open window.
#[derive(Debug)]
pub struct PconsWindow {
    /// The window.
    pub window: FrameId,
    master: FrameId,
    cells: Vec<(FrameId, PconSlot)>,
    /// The columns and cell size laid out.
    grid: Cell<(usize, u32)>,
    /// The master button shown (fixed at open).
    show_master: bool,
    /// "Off @ end" and "Off @ boss", each when shown (fixed at open).
    boxes: [Option<FrameId>; 2],
}

/// `Draw`'s collapsed title-bar icon (608-625).
const MARK_ON: [u8; 4] = [0, 200, 0, 230];
const MARK_OFF: [u8; 4] = [200, 0, 0, 230];
/// The glyph's side, a share of the close box's (**OURS**).
const MARK_SHARE: Unit = 0.8;

/// The window's chrome: the client's window, and on its collapsed caption
/// GWToolbox's `ICON_FA_CHECK` (green, the master switch on) or `ICON_FA_TIMES`
/// (red) left of its boxes, drawn by the window itself in its title bar
/// (`dl->PushClipRect(tb.Min, tb.Max)`): Font Awesome from Eden's bundled font,
/// no frame of its own.
#[derive(Debug)]
struct PconsChrome {
    inner: Window,
    /// The mark while shown: the master switch.
    mark: Option<bool>,
}

/// The gap between the caption's boxes (the pin's from the close).
const BOX_GAP: Unit = 6.0;

/// The mark's square in a window `w` wide, window-local: the close box's
/// size and row, two boxes left of it (GWToolbox: two close widths and half
/// the bar from the right, 618-621), the glyph [`MARK_SHARE`] of it, centred.
fn mark_rect(w: Unit) -> Option<Rect> {
    let close = super::widgets::window_frame::close_box(WINDOW_STYLE, w)?;
    let side = close.w.min(close.h) * MARK_SHARE;
    let x = close.x - 2.0 * (close.w + BOX_GAP) + (close.w - side) * 0.5;
    Some(Rect::new(x, close.y + (close.h - side) * 0.5, side, side))
}

///The title band's middle,
/// absolute frame units, for a window at `frame`; the title's cap band
/// centres there under the toolbox look (`text::text_runs`).
fn title_middle(frame: Rect) -> Option<Unit> {
    let (band, _) = super::widgets::window_frame::Chrome::new(frame, WINDOW_STYLE, [0; 4]).title?;
    Some(band.y + band.h * 0.5)
}

impl Control for PconsChrome {
    fn window_mut(&mut self) -> Option<&mut Window> {
        Some(&mut self.inner)
    }

    fn skin_rect(&self, frame: Rect) -> Option<Rect> {
        self.inner.skin_rect(frame)
    }

    fn client_border(&self) -> Option<[Unit; 4]> {
        self.inner.client_border()
    }

    fn window(&self) -> Option<&Window> {
        Some(&self.inner)
    }

    fn clips_self(&self) -> bool {
        self.inner.clips_self()
    }

    fn claims_point(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        self.inner.claims_point(local, size)
    }

    fn kind(&self) -> &'static str {
        self.inner.kind()
    }

    fn text_source(&self) -> TextSource {
        self.inner.text_source()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::main_window::icons::{GLYPHS_KEY, Glyph, stage_glyphs};
        self.inner.draw(view, out, res);
        let (Some(on), Some(local)) = (self.mark, mark_rect(view.rect.w)) else {
            return;
        };
        stage_glyphs(res);
        let k = view.scale.px_per_unit.max(f32::EPSILON);
        let snap = |v: Unit| (v * k).round() / k;
        // Its middle on the title's cap band, not the close box's row.
        let middle = title_middle(view.rect).unwrap_or(view.rect.y + local.y + local.h * 0.5);
        let at = Rect::new(
            snap(view.rect.x + local.x),
            snap(middle - local.h * 0.5),
            snap(local.w),
            snap(local.h),
        );
        let (glyph, colour) = if on {
            (Glyph::Check, MARK_ON)
        } else {
            (Glyph::Times, MARK_OFF)
        };
        skin::image(
            out,
            res,
            GLYPHS_KEY,
            Some(glyph.cell()),
            at,
            view.scale,
            colour,
            super::Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.inner.event(view, ev)
    }
}

/// The window's size, the master button's rect and
/// each cell's, for the view's columns and cell size.
struct Grid {
    size: [Unit; 2],
    master: Rect,
    cells: Vec<Rect>,
    /// The shown boxes' rows, under the grid.
    boxes: Vec<Rect>,
    /// A column's width at the grid's own size.
    pitch: Unit,
}

impl Grid {
    fn of(scale: &UiScale, view: &PconsView) -> Self {
        Self::new(
            scale,
            (view.per_row, view.cell_px),
            view.cells.len(),
            (view.show_master, shown_boxes(view)),
        )
    }

    fn new(
        scale: &UiScale,
        (per_row, cell_px): (usize, u32),
        count: usize,
        (show_master, boxes): (bool, usize),
    ) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let per_row = per_row.max(1);
        let pad = CELL_PAD;
        let rows = count.div_ceil(per_row);
        let button_h = if show_master {
            super::widgets::button::native_height(scale)
        } else {
            0.0
        };
        // The check box rows at the form's check row (one line,
        // `form::CHECK_GAP` apart), not a button's height.
        let form = super::form::Form::at(scale);
        let (row_h, box_pitch) = (form.check_h(1), form.check_pitch(1));
        #[allow(clippy::cast_precision_loss, reason = "at most two boxes")]
        let boxes_h = box_pitch * boxes as Unit;
        // (**OURS**): the cells shrink so the grid
        // fits the screen's height (units: at s4 the 46 did not), less the
        // safe padding (`toolbox::screen_room`).
        let screen = super::toolbox::screen_room(scale);
        let room = screen.h - top - bottom - button_h - boxes_h;
        #[allow(clippy::cast_precision_loss, reason = "at most 200 units, 19 rows")]
        let cell = (cell_px.max(1) as Unit)
            .min(room / rows.max(1) as Unit - 2.0 * pad)
            .max(1.0);
        let pitch = cell + 2.0 * pad;
        #[allow(clippy::cast_precision_loss, reason = "at most 19 cells, 18 columns")]
        let (grid_w, grid_h) = (pitch * per_row as Unit, pitch * rows as Unit);
        let size = [
            (left + grid_w + right).min(screen.w),
            (top + button_h + grid_h + boxes_h + bottom).min(screen.h),
        ];
        let cells = (0..count)
            .map(|i| {
                #[allow(
                    clippy::cast_precision_loss,
                    clippy::integer_division,
                    reason = "at most 19 cells; the row is the whole quotient"
                )]
                let (col, row) = (
                    i.checked_rem(per_row).unwrap_or(0) as Unit,
                    i.checked_div(per_row).unwrap_or(0) as Unit,
                );
                Rect::new(
                    left + col * pitch + pad,
                    top + button_h + row * pitch + pad,
                    cell,
                    cell,
                )
            })
            .collect();
        let boxes = (0..boxes)
            .map(|i| {
                #[allow(clippy::cast_precision_loss, reason = "at most two boxes")]
                let y = top + button_h + grid_h + box_pitch * i as Unit;
                Rect::new(left, y, grid_w, row_h)
            })
            .collect();
        Self {
            size,
            master: Rect::new(left, top, grid_w, button_h),
            cells,
            boxes,
            pitch,
        }
    }

    /// The grid in a client `width` wide: the master button
    /// takes it, the columns share it (`BeginTable`'s stretched columns),
    /// each cell at its column's left.
    fn spread(&self, width: Unit, per_row: usize) -> (Rect, Vec<Rect>, Vec<Rect>) {
        let per_row = per_row.max(1);
        #[allow(clippy::cast_precision_loss, reason = "at most 18 columns")]
        let pitch = (width / per_row as Unit).max(self.pitch);
        let left = self.master.x;
        let cells = self
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                #[allow(clippy::cast_precision_loss, reason = "at most 18 columns")]
                let col = i.checked_rem(per_row).unwrap_or(0) as Unit;
                let pad = c.x - left - self.pitch * col;
                Rect::new(left + pitch * col + pad, c.y, c.w, c.h)
            })
            .collect();
        let boxes = self
            .boxes
            .iter()
            .map(|b| Rect::new(b.x, b.y, width, b.h))
            .collect();
        (
            Rect::new(left, self.master.y, width, self.master.h),
            cells,
            boxes,
        )
    }
}

/// How many of the auto-disable boxes `view` shows.
fn shown_boxes(view: &PconsView) -> usize {
    [view.off_end, view.off_boss]
        .iter()
        .filter(|b| b.is_some())
        .count()
}

impl PconsWindow {
    /// Opens it centred, sized to `view`'s cells.
    #[must_use]
    pub fn open(tree: &mut Tree, view: &PconsView) -> Self {
        let scale = *tree.scale();
        let g = Grid::of(&scale, view);
        let size = g.size;
        // `SetNextWindowCenter`.
        let rect = Rect::new(
            ((scale.screen[0] - size[0]) * 0.5).floor().max(0.0),
            ((scale.screen[1] - size[1]) * 0.5).floor().max(0.0),
            size[0],
            size[1],
        );
        // **OURS**: sized by its grips as GWToolbox's
        // `ImGui` window is, at least the grid.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(PconsChrome {
                inner: Window::new(
                    LabelText::eden(EdenText::PconsTitle),
                    TextSource::Runtime,
                    WINDOW_STYLE,
                    [0; 4],
                ),
                mark: None,
            }),
            size,
            FRAME_NAME,
        );
        let master = tree.add(
            window,
            FrameSpec::new(
                g.master,
                Box::new(Button::new(
                    LabelText::eden(master_text(view.master)),
                    TextSource::Runtime,
                    ButtonSkin::Standard,
                )),
            ),
        );
        tree.set_visible(master, view.show_master);
        let cells = view
            .cells
            .iter()
            .zip(&g.cells)
            .map(|(c, &at)| {
                let id = tree.add(
                    window,
                    FrameSpec::new(
                        at,
                        Box::new(CellFrame {
                            cell: c.clone(),
                            enabled_bg: view.enabled_bg,
                            generation: 0,
                            fit: Cell::new(None),
                            tip: false,
                            crop: Cell::new(None),
                        }),
                    ),
                );
                (id, c.pcon)
            })
            .collect();
        // The shown boxes, in GWToolbox's order, each on its own row.
        let mut rows = g.boxes.iter();
        let mut add_box = |shown: Option<bool>, text: EdenText| {
            let checked = shown?;
            let &at = rows.next()?;
            Some(
                tree.add(
                    window,
                    FrameSpec::new(
                        at,
                        // `ImGui::CheckboxWithHelp`: one line, cut at the
                        // client (the grid can be narrower than the label).
                        Box::new(
                            CheckBox::new(LabelText::eden(text), TextSource::Runtime, checked)
                                .one_line(),
                        ),
                    ),
                ),
            )
        };
        let boxes = [
            add_box(view.off_end, EdenText::PconsOffEnd),
            add_box(view.off_boss, EdenText::PconsOffBoss),
        ];
        let out = Self {
            window,
            master,
            cells,
            grid: Cell::new((view.per_row, view.cell_px)),
            show_master: view.show_master,
            boxes,
        };
        super::toolbox::place(tree, window, super::toolbox::key::PCONS);
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// The master button and the columns follow the window's
    /// width.
    fn relayout(&self, tree: &mut Tree) {
        let Some(client) = super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let (per_row, cell_px) = self.grid.get();
        let shown: Vec<FrameId> = self.boxes.iter().flatten().copied().collect();
        let g = Grid::new(
            tree.scale(),
            (per_row, cell_px),
            self.cells.len(),
            (self.show_master, shown.len()),
        );
        let (master, cells, boxes) = g.spread(client.w, per_row);
        super::toolbox::put(tree, self.master, master);
        for (&(id, _), at) in self.cells.iter().zip(cells) {
            super::toolbox::put(tree, id, at);
        }
        for (id, at) in shown.into_iter().zip(boxes) {
            super::toolbox::put(tree, id, at);
        }
    }

    /// The tick / cross shown on the collapsed caption only
    /// ([`PconsChrome`]).
    fn place_mark(&self, tree: &mut Tree, view: &PconsView) {
        let shown = view.title_status && tree.is_collapsed(self.window);
        if let Some(c) = tree.control_mut::<PconsChrome>(self.window) {
            c.mark = shown.then_some(view.master);
        }
    }

    /// The grid again at `view`'s columns and cell size
    /// (items per row and size read live), the window's top-left kept.
    fn regrid(&self, tree: &mut Tree, view: &PconsView) {
        if self.grid.get() == (view.per_row, view.cell_px) {
            return;
        }
        self.grid.set((view.per_row, view.cell_px));
        let g = Grid::of(tree.scale(), view);
        // At least the new grid; a larger size the user gave it
        // stays.
        tree.set_min_size(self.window, g.size);
        if let Some(r) = tree.rect(self.window) {
            let size = [r.w.max(g.size[0]), r.h.max(g.size[1])];
            tree.set_rect(self.window, Rect::new(r.x, r.y, size[0], size[1]));
        }
    }

    /// Cell `i` as it is drawn (a probe).
    #[must_use]
    pub fn cell(&self, tree: &mut Tree, i: usize) -> Option<PconCell> {
        let &(id, _) = self.cells.get(i)?;
        tree.control_mut::<CellFrame>(id).map(|f| f.cell.clone())
    }

    /// Whether the window's cells are `view`'s pcons in
    /// `view`'s order (else the host opens it again: the cells are fixed at
    /// open); and its master button shown as `view`'s.
    #[must_use]
    pub fn shows_order(&self, view: &PconsView) -> bool {
        self.show_master == view.show_master
            && self.boxes[0].is_some() == view.off_end.is_some()
            && self.boxes[1].is_some() == view.off_boss.is_some()
            && self.cells.len() == view.cells.len()
            && self
                .cells
                .iter()
                .zip(&view.cells)
                .all(|(&(_, p), c)| p == c.pcon)
    }

    /// Re-projects `view` (the cells are fixed at open; a
    /// new column count or cell size lays them out again at once).
    pub fn update(&self, tree: &mut Tree, view: &PconsView) {
        self.regrid(tree, view);
        self.relayout(tree);
        self.place_mark(tree, view);
        if let Some(b) = tree.control_mut::<Button>(self.master) {
            b.set_label_key(StringKey::Eden {
                text: master_text(view.master),
                num: None,
            });
        }
        for (frame, checked) in self.boxes.iter().zip([view.off_end, view.off_boss]) {
            if let (Some(id), Some(on)) = (*frame, checked)
                && let Some(b) = tree.control_mut::<CheckBox>(id)
                && b.checked() != on
            {
                b.set_checked(on);
            }
        }
        for (&(id, pcon), c) in self.cells.iter().zip(&view.cells) {
            if pcon != c.pcon {
                continue;
            }
            // Read live.
            if let Some(f) = tree.control_mut::<CellFrame>(id) {
                f.enabled_bg = view.enabled_bg;
            }
            if let Some(f) = tree.control_mut::<CellFrame>(id)
                && f.cell != *c
            {
                if f.cell.count != c.count {
                    f.generation = f.generation.wrapping_add(1);
                }
                f.cell = c.clone();
            }
        }
    }

    /// A notify from the tree.
    #[must_use]
    pub fn notify(&self, n: Notify) -> PconsNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => PconsNotify::Close,
            Notify::Activated(id) if id == self.master => PconsNotify::Master,
            Notify::CheckedOn(id) | Notify::CheckedOff(id) if Some(id) == self.boxes[0] => {
                PconsNotify::OffEnd(matches!(n, Notify::CheckedOn(_)))
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) if Some(id) == self.boxes[1] => {
                PconsNotify::OffBoss(matches!(n, Notify::CheckedOn(_)))
            }
            Notify::Activated(id) => self
                .cells
                .iter()
                .find(|&&(c, _)| c == id)
                .map_or(PconsNotify::Pass(n), |&(_, p)| PconsNotify::Toggle(p)),
            _ => PconsNotify::Pass(n),
        }
    }

    /// Each cell's enabled background (a probe for tests).
    pub fn enabled_bgs(&self, tree: &mut Tree) -> Vec<[u8; 4]> {
        self.cells
            .iter()
            .filter_map(|&(id, _)| tree.control_mut::<CellFrame>(id).map(|f| f.enabled_bg))
            .collect()
    }

    /// Whether its master button shows (tests).
    #[must_use]
    pub const fn shows_master(&self) -> bool {
        self.show_master
    }

    /// The "Off @ end" and "Off @ boss" boxes' frames, when shown
    /// (tests).
    #[must_use]
    pub const fn boxes(&self) -> [Option<FrameId>; 2] {
        self.boxes
    }

    /// The master button's frame and each cell's (tests, shots).
    #[must_use]
    pub fn frames(&self) -> (FrameId, Vec<(FrameId, PconSlot)>) {
        (self.master, self.cells.clone())
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::super::scale::{ScaleInputs, UiScale, UiScaleLevel};
    use super::*;
    use crate::game::test_support::unit_tree as tree;

    fn view() -> PconsView {
        PconsView {
            title_status: true,
            per_row: ITEMS_PER_ROW,
            cell_px: eden_client::pcons::CELL_SIZE_PX[0],
            enabled_bg: ENABLED_BG,
            show_master: true,
            master: false,
            cells: Pcon::ALL
                .iter()
                .map(|&pcon| PconCell {
                    pcon: pcon.into(),
                    enabled: false,
                    count: Some(0),
                    icon: None,
                    threshold: pcon.threshold(),
                    storage: None,
                })
                .collect(),
            off_end: None,
            off_boss: None,
        }
    }

    #[test]
    fn a_click_maps_to_its_pcon_and_the_button_to_the_master() {
        let mut tree = tree();
        let w = PconsWindow::open(&mut tree, &view());
        let root = tree.root();
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), Some(w.window));
        let (master, cells) = w.frames();
        assert_eq!(cells.len(), Pcon::ALL.len());
        assert_eq!(w.notify(Notify::Activated(master)), PconsNotify::Master);
        for &(id, pcon) in &cells {
            assert_eq!(w.notify(Notify::Activated(id)), PconsNotify::Toggle(pcon));
        }
        assert_eq!(w.notify(Notify::CloseClicked(w.window)), PconsNotify::Close);
        // Three per row: the fourth cell sits under the first.
        let first = tree.rect(cells[0].0).unwrap();
        let fourth = tree.rect(cells[3].0).unwrap();
        assert!((first.x - fourth.x).abs() < f32::EPSILON);
        assert!(fourth.y > first.y);
        w.close(&mut tree);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
    }

    /// Catches the icon not cut to its opaque part as a square centred on it
    /// (GWToolbox's `GetOpaqueContentUv`), or the counts' band touching the
    /// cell's edges.
    #[test]
    fn the_icon_is_cut_to_its_opaque_square_and_the_counts_clear_the_cell() {
        use eden_client::ui_art::UiImage;
        // 64 x 64, opaque at x 10..=29 (20 wide), y 30..=39 (10 tall).
        let mut rgba = vec![0_u8; 64 * 64 * 4];
        for y in 30..40 {
            for x in 10..30 {
                rgba[(y * 64 + x) * 4 + 3] = 255;
            }
        }
        let img = UiImage {
            file_id: 1,
            width: 64,
            height: 64,
            rgba: std::sync::Arc::from(rgba),
        };
        let uv = super::opaque_square_uv(&img).expect("opaque");
        let px = uv.map(|v| v * 64.0);
        assert_eq!(
            px,
            [10.0, 25.0, 30.0, 45.0],
            "a 20-texel square centred on the ink"
        );
        let empty = UiImage {
            rgba: std::sync::Arc::from(vec![0_u8; 64 * 64 * 4]),
            ..img
        };
        assert_eq!(super::opaque_square_uv(&empty), None);
        let cell = super::Rect::new(100.0, 50.0, 46.0, 46.0);
        let band = super::count_rect(cell, 2.0);
        assert!(band.x >= cell.x + 1.0 && band.y >= cell.y + 1.0, "{band:?}");
        assert!(band.right() <= cell.right() - 1.0 && band.bottom() <= cell.bottom() - 1.0);
    }

    #[test]
    fn the_count_colour_follows_the_threshold() {
        assert_eq!(count_colour(0, 5), COUNT_EMPTY);
        assert_eq!(count_colour(4, 5), COUNT_LOW);
        assert_eq!(count_colour(5, 5), COUNT_OK);
    }

    /// The grid takes the view's items per row and
    /// cell size (`items_per_row`, `Pcon::size`): the second cell of a
    /// 1-per-row window sits under the first, of the default 3 beside it;
    /// an 80 unit cell is twice a 40 unit one (within the screen's
    /// height, which shrinks a taller grid's cells). Fails with the constants
    /// back in the layout.
    #[test]
    fn the_grid_takes_the_rows_and_the_size_of_the_view() {
        let cell = |per_row: usize, cell_px: u32| {
            let mut tree = tree();
            let v = PconsView {
                per_row,
                cell_px,
                ..view()
            };
            let w = PconsWindow::open(&mut tree, &v);
            let (_, cells) = w.frames();
            let a = tree.rect(cells[0].0).expect("placed");
            let b = tree.rect(cells[1].0).expect("placed");
            (a, b)
        };
        let (a, b) = cell(ITEMS_PER_ROW, 40);
        assert!(b.x > a.x && (b.y - a.y).abs() < 0.01, "beside");
        let (c, d) = cell(1, 46);
        assert!(d.y > c.y && (d.x - c.x).abs() < 0.01, "under");
        let (big, _) = cell(ITEMS_PER_ROW, 80);
        assert!((big.w - 2.0 * a.w).abs() < 0.01, "{} vs {}", big.w, a.w);
    }

    /// The items per row and the size apply to the open window at
    /// once (GWToolbox reads `items_per_row` and `Pcon::size` every `Draw`):
    /// one per row stacks the cells, a bigger cell grows them and the
    /// window, its left kept. Fails with `update` without `regrid`.
    #[test]
    fn the_open_window_takes_new_rows_and_sizes_at_once() {
        let mut tree = tree();
        let w = PconsWindow::open(&mut tree, &view());
        let before = tree.rect(w.window).expect("open");
        let (_, cells) = w.frames();
        // Four per row, so 92 still fits the
        // screen's height (the cells shrink to it).
        let v = PconsView {
            per_row: 4,
            cell_px: 92,
            ..view()
        };
        w.update(&mut tree, &v);
        let a = tree.rect(cells[0].0).expect("placed");
        let b = tree.rect(cells[4].0).expect("placed");
        assert!(b.y > a.y && (b.x - a.x).abs() < 0.01, "under");
        assert!((a.w - 92.0).abs() < 0.01, "{}", a.w);
        // Its left kept; grown past the screen's foot it moves up onto it
        // (the tree fits every window to the screen).
        let after = tree.rect(w.window).expect("open");
        assert_eq!(after.x, before.x);
        assert!(after.bottom() <= tree.scale().screen[1] + 0.01, "{after:?}");
        assert!(after.h > before.h, "{} vs {}", after.h, before.h);
    }

    /// The cells are units (they follow the
    /// interface size) and shrink so the window fits the screen's height at
    /// every size, less the GWToolbox safe padding (`toolbox::screen_room`);
    /// the checks' boxes inside it, their one-line labels cut at the box
    /// (`ImGui`'s window clip). Fails without the shrink (the Level4 window
    /// passes the screen's bottom) or with the plain screen's height (the tree
    /// cuts the window under its last row).
    #[test]
    fn the_window_fits_the_screen_at_every_size() {
        for level in UiScaleLevel::ALL {
            let heights = crate::game::test_support::stepped_heights();
            let mut tree = Tree::new(UiScale::new(
                ScaleInputs::desktop(level),
                &heights,
                [1280, 800],
            ));
            let v = PconsView {
                off_end: Some(true),
                off_boss: Some(false),
                ..view()
            };
            let w = PconsWindow::open(&mut tree, &v);
            let r = tree.rect(w.window).unwrap();
            let (_, cells) = w.frames();
            let last = tree.abs_rect(cells.last().unwrap().0).unwrap();
            let room = tree.keep_area(w.window);
            assert!(r.bottom() <= room.bottom() + 1e-3, "{level:?} {r:?}");
            assert!(last.bottom() <= r.bottom(), "{level:?} {last:?} {r:?}");
            for id in w.boxes.iter().flatten() {
                assert!(tree.clips_children(*id), "{level:?}: a box's label clips");
                let b = tree.abs_rect(*id).unwrap();
                assert!(b.bottom() <= r.bottom() + 1e-3, "{level:?} {b:?} {r:?}");
            }
        }
    }

    /// The grip sizes it; the master button takes the width and
    /// the columns share it (each cell keeps its size). Fails with `resizable:
    /// [false, false]` or `update` without `relayout`.
    #[test]
    fn its_grip_sizes_it_and_the_columns_spread() {
        let mut tree = tree();
        let w = PconsWindow::open(&mut tree, &view());
        let (master, cells) = w.frames();
        let m = tree.rect(master).expect("placed");
        let b = tree.rect(cells[1].0).expect("placed");
        let [before, after] = crate::game::toolbox::drag_grip(&mut tree, w.window, [90.0, 30.0]);
        assert!((after.w - before.w - 90.0).abs() < 1e-3, "{after:?}");
        w.update(&mut tree, &view());
        let m2 = tree.rect(master).expect("placed");
        assert!((m2.w - m.w - 90.0).abs() < 1e-3, "{m2:?}");
        let b2 = tree.rect(cells[1].0).expect("placed");
        assert!((b2.x - b.x - 30.0).abs() < 1e-3, "{b2:?} vs {b:?}");
        assert!((b2.w - b.w).abs() < 1e-3, "the cell keeps its size");
    }

    /// The enabled background is the view's, taken by
    /// the open window at once. Fails when `update` does not pass it.
    #[test]
    fn the_enabled_background_follows_the_view() {
        let mut tree = tree();
        let w = PconsWindow::open(&mut tree, &view());
        assert!(w.enabled_bgs(&mut tree).iter().all(|&c| c == ENABLED_BG));
        let blue = [0, 0, 0xff, 0x80];
        let v = PconsView {
            enabled_bg: blue,
            ..view()
        };
        w.update(&mut tree, &v);
        let got = w.enabled_bgs(&mut tree);
        assert_eq!(got.len(), v.cells.len());
        assert!(got.iter().all(|&c| c == blue));
    }

    /// The auto-disable boxes sit under the grid, each on
    /// its own row (the window grows by them), map to their notifies, follow
    /// the view's ticks, and a change in which show opens the window again
    /// (`shows_order`). Fails with the boxes' rows left out of the size, or
    /// `shows_order` ignoring the boxes.
    #[test]
    fn the_auto_off_boxes_sit_under_the_grid() {
        let mut tree = tree();
        let plain = PconsWindow::open(&mut tree, &view());
        let h0 = tree.rect(plain.window).unwrap().h;
        assert_eq!(plain.boxes(), [None, None]);
        plain.close(&mut tree);
        let v = PconsView {
            off_end: Some(true),
            off_boss: Some(false),
            ..view()
        };
        let other = PconsWindow::open(&mut tree, &view());
        assert!(!other.shows_order(&v));
        other.close(&mut tree);
        let w = PconsWindow::open(&mut tree, &v);
        assert!(w.shows_order(&v));
        let [Some(end), Some(boss)] = w.boxes() else {
            panic!("both shown");
        };
        let h1 = tree.rect(w.window).unwrap().h;
        assert!(h1 > h0, "{h1} vs {h0}");
        let (_, cells) = w.frames();
        let last = tree.rect(cells.last().unwrap().0).unwrap();
        let e = tree.rect(end).unwrap();
        let b = tree.rect(boss).unwrap();
        assert!(e.y >= last.y + last.h - 0.01 && b.y > e.y, "{e:?} {b:?}");
        assert_eq!(
            w.notify(Notify::CheckedOff(end)),
            PconsNotify::OffEnd(false)
        );
        assert_eq!(
            w.notify(Notify::CheckedOn(boss)),
            PconsNotify::OffBoss(true)
        );
        let flipped = PconsView {
            off_end: Some(false),
            off_boss: Some(true),
            ..v.clone()
        };
        w.update(&mut tree, &flipped);
        assert!(!tree.control_mut::<CheckBox>(end).unwrap().checked());
        assert!(tree.control_mut::<CheckBox>(boss).unwrap().checked());
        // One box: the other is not made.
        let one = PconsView { off_end: None, ..v };
        assert!(!w.shows_order(&one));
    }

    /// Catches the title's cap-band middle (where the mark centres) leaving the
    /// caption, or missing for a captioned window. The cap-band offset itself
    /// is not covered: the test faces carry no glyph metrics.
    #[test]
    fn the_mark_centres_on_the_titles_cap_band() {
        let frame = super::Rect::new(100.0, 50.0, 200.0, 30.0);
        let middle = super::title_middle(frame).expect("a caption");
        let top = client_border(WINDOW_STYLE)[1];
        assert!(middle > frame.y && middle < frame.y + top, "{middle}");
    }

    /// Catches the auto-disable box rows still a button's height apart, or
    /// overlapping.
    #[test]
    fn the_box_rows_step_at_the_forms_check_pitch() {
        let tree = tree();
        let scale = *tree.scale();
        let g = super::Grid::new(&scale, (3, 46), 6, (true, 2));
        let form = crate::game::form::Form::at(&scale);
        let step = g.boxes[1].y - g.boxes[0].y;
        assert!((step - form.check_pitch(1)).abs() < 1e-3, "{step}");
        assert!(
            step < crate::game::widgets::button::native_height(&scale),
            "tighter than a button row"
        );
        assert!(g.boxes[0].bottom() <= g.boxes[1].y + 1e-3, "no overlap");
    }

    /// The caption's mark shows only while the window is
    /// collapsed with the switch on, a tick for an enabled master and a
    /// cross otherwise, inside the caption left of its boxes; restored, it
    /// hides again; drawn by the window, no frame
    /// (nothing outside the collapsed client). Fails when `update` does not
    /// call `place_mark`.
    #[test]
    fn the_collapsed_caption_shows_the_master_switch() {
        let mut tree = tree();
        let v = view();
        let w = PconsWindow::open(&mut tree, &v);
        let mark = |t: &mut Tree| t.control_mut::<PconsChrome>(w.window).unwrap().mark;
        assert_eq!(mark(&mut tree), None, "open: not collapsed");
        assert!(tree.set_collapsed(w.window, true));
        w.update(&mut tree, &v);
        assert_eq!(mark(&mut tree), Some(false));
        let on = PconsView {
            master: true,
            ..v.clone()
        };
        w.update(&mut tree, &on);
        assert_eq!(mark(&mut tree), Some(true));
        let r = tree.rect(w.window).unwrap();
        let m = super::mark_rect(r.w).unwrap();
        let top = client_border(WINDOW_STYLE)[1];
        assert!(
            m.y >= 0.0 && m.bottom() <= top + 1e-3,
            "in the caption: {m:?}"
        );
        assert!(m.x > 0.0 && m.right() < r.w, "{m:?} {r:?}");
        let off = PconsView {
            title_status: false,
            ..on.clone()
        };
        w.update(&mut tree, &off);
        assert_eq!(mark(&mut tree), None, "the switch off");
        w.update(&mut tree, &on);
        assert!(tree.set_collapsed(w.window, false));
        w.update(&mut tree, &on);
        assert_eq!(mark(&mut tree), None, "restored");
    }
}
