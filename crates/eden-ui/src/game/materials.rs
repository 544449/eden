//! GWToolbox's Materials window's drawing (the rules are
//! `eden_client::qol::materials`'s; the host, `eden-cli`
//! `world_ui::hud::materials`, owns the queue, the kept values and the
//! clicks), in GWToolbox's order (`Draw` 514-806): the five bundle rows,
//! the common and rare picker lines (a material drop list, a quantity box,
//! "Buy" and "Sell"), the status line (`"Ready [done / queued]"`, the
//! progress bar under the quantity column, "Cancel" under "Buy" and "Sell",
//! its tooltip) and the two settings check boxes ("Automatically manage
//! gold", "Use stock", each with its help as a tooltip).
//!
//! Each bundle row as GWToolbox's `Draw` 494-535 lays it: the item image
//! two lines tall (GWToolbox's 50 px; its `tex_essence` .. `tex_resscroll`,
//! drawn as the Pcons window draws a pcon's: `draw_slot` of the item model
//! file from the archive), then on the first line the price text and
//! "Price Check" at the right, on the second the quantity box to "Buy" at
//! the right; a separator between rows. The rows scroll when the screen is
//! too short for them; the window fits its widest text (no clipped text).
//! Hovered, an image shows GWToolbox's tip, the bundle's name over
//! `"<material> and <material>"` (`Draw` 496-498), the names the game's own
//! in the shown language, as the drop lists'; a bundle the game's strings do
//! not name keeps GWToolbox's English name.
//!
//! The first three rows' price texts (essence, grail, armor) show the full
//! conset's price as their tooltip (`FullConsPriceTooltip`).
//!
//! **OURS** (GWToolbox-only window): the image two form rows tall (it
//! scales with the interface); the check boxes' help on the box itself
//! (GWToolbox's `CheckboxWithHelp` puts it on a "(?)" after the label).
//!
//! Eden-original glue.

use eden_client::eden_text::EdenText;
use eden_client::qol::materials::{
    BUNDLES, Bundle, COMMON, PriceState, RARE, price_line, status_line,
};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::{Language, StringKey};

use super::form::Form;
use super::inventory::SlotItem;
use super::layout::frame_flags;
use super::strings::TextSlot;
use super::text::LabelText;
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::drop_list::DropList;
use super::widgets::edit_box::{EditBox, EditStyle};
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree, UiScale,
    Unit,
};

/// The window's frame name.
pub const FRAME_NAME: &str = super::toolbox::MATERIALS_NAME;
/// A button's least width, units (GWToolbox's 100 px buttons).
const BUTTON_W: Unit = 110.0;
/// The quantity box's least width, units.
const QTY_W: Unit = 70.0;
/// GWToolbox's `WindowPadding` (8) and the
/// window's first-use width (`SetNextWindowSize(ImVec2(400, 0))`), units.
const PAD: Unit = 8.0;
const FIRST_W: Unit = 400.0;
/// An item spacing: the form's row gap.
const GAP: Unit = super::form::ROW_GAP;
/// `ImGui::Separator`: a line, an item spacing each side.
pub(super) const SEPARATOR: Unit = 1.0;
/// `ImGuiCol_Separator` (the border colour, `(0.43, 0.43, 0.50, 0.50)`).
const SEPARATOR_COLOUR: [u8; 4] = [0x6e, 0x6e, 0x80, 0x80];
/// The rows' and lines' text colour (`ImGuiCol_Text`).
const TEXT: [u8; 4] = [0xff; 4];
/// The screen's edge kept free above and below the window, units.
const SCREEN_MARGIN: Unit = 24.0;
/// The toolbox tables' window style (its caption, close and pin boxes).
const WINDOW_STYLE: u32 = super::daily_quests::WINDOW_STYLE;
/// The status line's most, measured so the window holds it.
const STATUS_MOST: usize = 9999;
/// The game's "%str1% and %str2%".
const NAME_AND_NAME: u32 = 1067;
/// The bundle rows whose price text has the conset tooltip (essence,
/// grail, armor: `Draw` calls `FullConsPriceTooltip` after those three).
pub const CONSET_ROWS: usize = 3;
/// `ImGuiCol_FrameBg` and `ImGuiCol_PlotHistogram`, the default dark
/// style's (GWToolbox's theme keeps both): the progress bar's frame and
/// fill.
const BAR_FRAME: [u8; 4] = [0x29, 0x4a, 0x7a, 0x8a];
const BAR_FILL: [u8; 4] = [0xe6, 0xb3, 0x00, 0xff];
/// The drop list's, the quantity box's and a button's least widths,
/// units (GWToolbox: the rest, 100, 50 / 50; the drop
/// list as wide as its widest name, the box as the rows' box, **OURS**).
const PICKER_LIST_W: f32 = 160.0;
const PICKER_QTY_W: f32 = QTY_W;
const PICKER_BUTTON_W: f32 = 70.0;
/// The quantity box's most digits.
const PICKER_QTY_CHARS: u32 = 4;
/// The edit box's digits-only bit.
const EDIT_DIGITS: u32 = 0x80_0000;
/// Anchored at the parent's top, as wide as it.
const WIDE: u32 = frame_flags::LEFT | frame_flags::TOP | frame_flags::RIGHT;

/// One picker line's parts (0 common, 1 rare).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickerLine {
    /// The material drop list.
    pub list: FrameId,
    /// The quantity box.
    pub qty: FrameId,
    /// "Buy".
    pub buy: FrameId,
    /// "Sell".
    pub sell: FrameId,
}

impl PickerLine {
    /// Whether `id` is one of the line's controls.
    #[must_use]
    pub fn owns(&self, id: FrameId) -> bool {
        [self.list, self.qty, self.buy, self.sell].contains(&id)
    }
}

/// The labels' widths, units, measured once their texts
/// land (zero before: the least widths hold).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Labels {
    /// "Price Check".
    pub price_check: Unit,
    /// "Cancel".
    pub cancel: Unit,
    /// "Buy".
    pub buy: Unit,
    /// "Sell".
    pub sell: Unit,
    /// The widest price text.
    pub price: Unit,
    /// The widest status text.
    pub status: Unit,
    /// The widest material name (the drop lists').
    pub material: Unit,
    /// The wider check box label.
    pub check: Unit,
}

/// Every text a line or drop list may show in one language, measured so the
/// window holds the widest (no clipped text); built once per language.
#[derive(Debug)]
pub struct Samples {
    /// The language they are in.
    pub language: Language,
    prices: [LabelText; 4],
    status: [LabelText; 2],
    names: Vec<LabelText>,
}

impl Samples {
    /// The texts in `language`.
    #[must_use]
    pub fn new(language: Language) -> Self {
        let literal = |s: String| LabelText::Authored(RichText::from_text(&s));
        Self {
            language,
            prices: [
                PriceState::Total(9999),
                PriceState::NotAvailable,
                PriceState::Sent,
                PriceState::Queued,
            ]
            .map(|s| literal(price_line(s, language))),
            status: [0, STATUS_MOST].map(|done| literal(status_line(done, STATUS_MOST, language))),
            names: COMMON.iter().chain(&RARE).map(|&s| material(s)).collect(),
        }
    }
}

/// Material `slot`'s name, the game's.
fn material(slot: u8) -> LabelText {
    eden_client::qol::trader_quotes::material_string(slot).map_or_else(
        || LabelText::Authored(RichText::from_text("?")),
        LabelText::client,
    )
}

impl Labels {
    /// The labels' widths at `scale`, or none while a button's text or a
    /// material's name has not landed.
    pub fn measure(res: &mut Resources, scale: &UiScale, samples: &Samples) -> Option<Self> {
        use super::measure::{Measure, label_size};
        let mut width = |label: &LabelText| {
            label_size(res, scale, label, &[], Measure::line(u32::MAX)).map(|s| s[0].ceil())
        };
        let mut eden = |text| width(&LabelText::eden(text));
        let (Some(price_check), Some(cancel), Some(buy), Some(sell)) = (
            eden(EdenText::MaterialsPriceCheck),
            eden(EdenText::MaterialsCancel),
            eden(EdenText::MaterialsBuy),
            eden(EdenText::MaterialsSell),
        ) else {
            return None;
        };
        let (Some(gold), Some(stock)) = (
            eden(EdenText::OptionsMaterialsManageGold),
            eden(EdenText::OptionsMaterialsUseStock),
        ) else {
            return None;
        };
        // Every text is asked for in the first pass, then all must have landed.
        let mut widest = |texts: &[LabelText]| {
            let widths: Vec<Option<Unit>> = texts.iter().map(&mut width).collect();
            widths
                .into_iter()
                .try_fold(0.0, |most: Unit, w| Some(most.max(w?)))
        };
        let material = widest(&samples.names)?;
        Some(Self {
            price_check,
            cancel,
            buy,
            sell,
            price: widest(&samples.prices)?,
            status: widest(&samples.status)?,
            material,
            check: gold.max(stock),
        })
    }
}

/// The window on `game/form.rs`'s metrics: a bundle
/// row two form rows tall, every button at least its label
/// (`Form::button_w`), the content as wide as its widest line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    form: Form,
    /// A bundle row's height (and its image's side): two form rows.
    row: Unit,
    /// The rows' text column's left (right of the image).
    text_x: Unit,
    /// The right-hand buttons' width ("Price Check", "Buy").
    button: Unit,
    /// The content's width.
    width: Unit,
    /// The picker lines' drop list (and the status text's column) and
    /// buttons.
    list: Unit,
    buy: Unit,
    sell: Unit,
    /// "Cancel": under the picker lines' "Buy" and "Sell".
    cancel: Unit,
}

impl Layout {
    /// The layout at `scale` for the labels' widths `l`.
    #[must_use]
    pub fn new(scale: &UiScale, l: &Labels) -> Self {
        use super::widgets::check_box::{CHECK_GAP, CHECK_SIZE};
        let form = Form::at(scale);
        let row = form.row_h.mul_add(2.0, GAP);
        let text_x = PAD + row + GAP;
        let button = Form::button_w(l.price_check.max(l.buy), BUTTON_W);
        let bar = scroll_bar::BAR_WIDTH + scroll_bar::CONTENT_GAP;
        let list = super::widgets::drop_list::drop_list_native(l.material, form.line_h)[0]
            .max(PICKER_LIST_W)
            .max(l.status);
        let buy = Form::button_w(l.buy, PICKER_BUTTON_W);
        let sell = Form::button_w(l.sell, PICKER_BUTTON_W);
        let cancel = (buy + GAP + sell).max(Form::button_w(l.cancel, PICKER_BUTTON_W));
        let pickers = GAP.mul_add(3.0, list + PICKER_QTY_W + buy + sell);
        let status = GAP.mul_add(2.0, list + PICKER_QTY_W + cancel);
        let width = [
            text_x + l.price.max(QTY_W) + GAP + button + bar + PAD,
            PAD + pickers.max(status) + PAD,
            PAD + CHECK_SIZE + CHECK_GAP + l.check + PAD,
        ]
        .into_iter()
        .fold(FIRST_W, Unit::max);
        Self {
            form,
            row,
            text_x,
            button,
            width,
            list,
            buy,
            sell,
            cancel,
        }
    }

    /// The bundle rows' height: each row and a separator between two.
    fn rows_h(&self) -> Unit {
        #[allow(clippy::cast_precision_loss, reason = "five rows")]
        let n = BUNDLES.len() as Unit;
        self.row.mul_add(n, Self::between() * (n - 1.0))
    }

    /// From a row's bottom to the next's top: a separator with its spacing.
    fn between() -> Unit {
        GAP.mul_add(2.0, SEPARATOR)
    }

    /// Under the rows: a separator, the two picker lines, a separator, the
    /// status line, the two check boxes.
    fn below_h(&self) -> Unit {
        let pitch = self.form.pitch();
        Self::between() + SEPARATOR + GAP + pitch.mul_add(4.0, self.form.row_h)
    }
}

/// The materials a line picks from.
#[must_use]
pub const fn line_slots(line: usize) -> &'static [u8] {
    if line == 0 { &COMMON } else { &RARE }
}

/// A quantity box's value: its number, at least 1 (GWToolbox's clamp).
pub fn box_qty(tree: &mut Tree, id: FrameId) -> Option<u32> {
    tree.control_mut::<EditBox>(id)
        .map(|e| e.number().unwrap_or(1).max(1))
}

/// Sets a quantity box to `n`.
pub fn set_box(tree: &mut Tree, id: FrameId, n: u32) {
    if let Some(e) = tree.control_mut::<EditBox>(id) {
        e.set_number(n);
    }
}

/// One bundle row's controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundleParts {
    /// The item image.
    pub image: FrameId,
    /// The price line.
    pub price: FrameId,
    /// "Price Check".
    pub check: FrameId,
    /// The quantity box.
    pub qty: FrameId,
    /// "Buy".
    pub buy: FrameId,
}

/// The window's frames, as [`open`] built them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialsFrames {
    /// The window.
    pub window: FrameId,
    /// Each bundle's row.
    pub rows: Vec<BundleParts>,
    /// The status line's text.
    pub status: FrameId,
    /// The status line's progress bar.
    pub progress: FrameId,
    /// The status line's "Cancel".
    pub cancel: FrameId,
    /// The two picker lines (0 common, 1 rare).
    pub pickers: [PickerLine; 2],
    /// The check boxes: "Automatically manage gold", "Use stock".
    pub checks: [FrameId; 2],
    /// The hovered image's (or price text's) tip.
    pub tip: FrameId,
}

/// Opens the window at `lay`: the bundle rows
/// (each its image, price line `prices[row]`, "Price Check", quantity box
/// and "Buy") in a view that scrolls when the screen is too short, then
/// the picker lines, the status line (text, progress bar, "Cancel") and the
/// check boxes, ticked as `checks`.
pub fn open(
    tree: &mut Tree,
    lay: &Layout,
    prices: &[String],
    checks: [bool; 2],
) -> MaterialsFrames {
    let window = open_window(tree, lay);
    let size = tree.content_size(window);
    let rows_h = lay.rows_h();
    let view_h = (size[1] - PAD - PAD - lay.below_h()).clamp(lay.row.min(rows_h), rows_h);
    let rows = tree.add_anchored(
        window,
        FrameSpec::new(
            Rect::new(0.0, PAD, lay.width, view_h),
            Box::new(ScrollView::new(rows_h)),
        ),
        frame_flags::LEFT | frame_flags::TOP | frame_flags::RIGHT | frame_flags::BOTTOM,
    );
    // The rows' width: the view's less its bar's column (kept free, so
    // a resize that shows the bar covers nothing).
    let rows_w = lay.width - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
    let mut parts = Vec::new();
    for (row, (b, text)) in BUNDLES.iter().zip(prices).enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "five rows")]
        let y = (lay.row + Layout::between()) * row as Unit;
        parts.push(bundle_row(tree, rows, lay, [rows_w, y], b, text));
        if row > 0 {
            let line = Rect::new(PAD, y - GAP - SEPARATOR, rows_w - PAD - PAD, SEPARATOR);
            add_separator(tree, rows, line, WIDE);
        }
    }
    // Under the rows, kept at the window's bottom.
    let bottom = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::BOTTOM;
    let at = frame_flags::RIGHT | frame_flags::BOTTOM;
    let inner = lay.width - PAD - PAD;
    let mut y = PAD + view_h + GAP;
    add_separator(tree, window, Rect::new(PAD, y, inner, SEPARATOR), bottom);
    y += SEPARATOR + GAP;
    let pickers = [0, 1].map(|i| picker_line(tree, window, i, lay, y));
    y += 2.0 * lay.form.pitch();
    add_separator(tree, window, Rect::new(PAD, y, inner, SEPARATOR), bottom);
    y += SEPARATOR + GAP;
    // A wider window widens the drop lists and the status text; the rest
    // keeps to its right edge (GWToolbox: `width1` is what the row leaves).
    // The status line on the picker lines' columns: the text over the drop
    // list's, the bar over the quantity box's, "Cancel" over "Buy" and
    // "Sell" (`SameLine(width1 + ...)`, `ProgressBar(width2)`).
    let status = add_line(tree, window, lay.form.row(PAD, y, lay.list), bottom);
    let x = PAD + lay.list + GAP;
    let progress = tree.add_anchored(
        window,
        // The quantity boxes' height and place.
        FrameSpec::new(
            lay.form.edit(lay.form.row(x, y, PICKER_QTY_W)),
            Box::<ProgressBar>::default(),
        ),
        at,
    );
    tree.set_mouse_enabled(progress, false);
    let x = x + PICKER_QTY_W + GAP;
    let mut cancel_button = button(EdenText::MaterialsCancel);
    cancel_button.set_tip(Some(StringKey::Eden {
        text: EdenText::MaterialsCancelTip,
        num: None,
    }));
    let cancel = tree.add_anchored(
        window,
        FrameSpec::new(lay.form.row(x, y, lay.cancel), cancel_button),
        at,
    );
    y += lay.form.pitch();
    let [gold, stock] = checks;
    let gold = add_check(
        tree,
        window,
        lay.form.row(PAD, y, inner),
        (
            EdenText::OptionsMaterialsManageGold,
            EdenText::HintMaterialsManageGold,
        ),
        gold,
    );
    y += lay.form.pitch();
    let stock = add_check(
        tree,
        window,
        lay.form.row(PAD, y, inner),
        (
            EdenText::OptionsMaterialsUseStock,
            EdenText::HintMaterialsUseStock,
        ),
        stock,
    );
    // Last, over everything; no clicks.
    let tip = tree.add(
        window,
        FrameSpec::new(Rect::default(), Box::<BundleTip>::default()),
    );
    tree.set_mouse_enabled(tip, false);
    tree.set_visible(tip, false);
    // Its saved place and size, after the children (they anchor against
    // the size they are laid for).
    super::toolbox::place(tree, window, super::toolbox::key::MATERIALS);
    // The first rows' price texts take the pointer (their conset tooltip).
    for p in parts.iter().take(CONSET_ROWS) {
        tree.set_mouse_enabled(p.price, true);
    }
    MaterialsFrames {
        window,
        rows: parts,
        status,
        progress,
        cancel,
        pickers,
        checks: [gold, stock],
        tip,
    }
}

/// A check box at `rect` in `window`, kept at its bottom: `label`, its
/// `help` as the tooltip, ticked when `on`.
fn add_check(
    tree: &mut Tree,
    window: FrameId,
    rect: Rect,
    (label, help): (EdenText, EdenText),
    on: bool,
) -> FrameId {
    let mut cb = CheckBox::new(LabelText::eden(label), TextSource::Runtime, on);
    cb.set_tip(vec![StringKey::Eden {
        text: help,
        num: None,
    }]);
    tree.add_anchored(
        window,
        FrameSpec::new(rect, Box::new(cb)),
        frame_flags::LEFT | frame_flags::RIGHT | frame_flags::BOTTOM,
    )
}

/// Ticks check box `id` as `on` (a change made in the options).
pub fn set_check(tree: &mut Tree, id: FrameId, on: bool) {
    if let Some(c) = tree.control_mut::<CheckBox>(id)
        && c.checked() != on
    {
        c.set_checked(on);
    }
}

/// Sets the progress bar `id` to `fraction` (0..=1).
pub fn set_progress(tree: &mut Tree, id: FrameId, fraction: f32) {
    if let Some(p) = tree.control_mut::<ProgressBar>(id)
        && (p.fraction - fraction).abs() > f32::EPSILON
    {
        p.fraction = fraction;
        p.generation = p.generation.wrapping_add(1);
    }
}

/// `ImGui::ProgressBar(fraction)`: the frame, the fill from the left, and
/// the default overlay, the percentage (`"%.0f%%"`), centred.
#[derive(Debug, Default)]
struct ProgressBar {
    fraction: f32,
    /// Moves on with each new fraction (the text cache's key).
    generation: u32,
}

impl Control for ProgressBar {
    fn kind(&self) -> &'static str {
        "materials_progress"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::text::{LayoutFlags, TextRequest};
        let r = view.rect;
        super::skin::solid(out, r, view.scale, BAR_FRAME);
        let f = self.fraction.clamp(0.0, 1.0);
        if f > 0.0 {
            super::skin::solid(out, Rect { w: r.w * f, ..r }, view.scale, BAR_FILL);
        }
        let percent = format!("{:.0}%", f.mul_add(100.0, 0.01));
        let rich = RichText::from_text(&percent);
        let req = TextRequest {
            text: &rich,
            rect: r,
            style: super::text::DEFAULT_STYLE,
            extra_effects: 0,
            colour: Some(TEXT),
            flags: LayoutFlags(
                LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE | LayoutFlags::H_CENTRE,
            ),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: self.generation,
        };
        let clip = super::text::client_clip(view).intersect(view.scale.to_device(r));
        if clip.w <= 0.0 || clip.h <= 0.0 {
            return;
        }
        out.with_clip(clip, |l| {
            let _ = super::text::text(l, res, &req, view.scale);
        });
    }
}

/// The tip of the bundle image under the pointer, or of the first
/// [`CONSET_ROWS`] price texts (`conset`, `FullConsPriceTooltip`)
/// (GWToolbox's `IsItemHovered` / `SetTooltip`), else none: `tip` over
/// `window`'s client area, `icons` the rows' images, `prices` their price
/// texts.
pub fn update_tip(
    tree: &mut Tree,
    tip: FrameId,
    window: FrameId,
    (icons, prices): (&[FrameId], &[FrameId]),
    conset: &str,
) {
    let hovered = tree.hovered();
    let image = icons
        .iter()
        .zip(&BUNDLES)
        .find(|&(&id, _)| Some(id) == hovered)
        .map(|(&id, b)| (id, Some(b)));
    let price = || {
        prices
            .iter()
            .take(CONSET_ROWS)
            .find(|&&id| Some(id) == hovered)
            .map(|&id| (id, None))
    };
    let shown = image
        .or_else(price)
        .and_then(|(id, bundle)| Some((id, tree.abs_rect(id)?, bundle)));
    let (Some((id, owner, bundle)), Some(win)) = (shown, tree.rect(window)) else {
        tree.set_visible(tip, false);
        return;
    };
    if let Some(t) = tree.control_mut::<BundleTip>(tip) {
        let text = if bundle.is_none() { conset } else { "" };
        // The lines only when they change (they hold their landed text).
        if t.of.as_ref().is_none_or(|(i, s)| *i != id || s != text) {
            t.lines = bundle.map_or_else(
                || vec![LabelText::Authored(RichText::from_text(conset))],
                |b| bundle_tip_lines(b).into(),
            );
            t.of = Some((id, text.to_owned()));
        }
        t.owner = Some(owner);
        t.below = bundle.is_none();
    }
    let [left, top, right, bottom] = tree.content_inset(window);
    let area = Rect::new(left, top, win.w - left - right, win.h - top - bottom);
    tree.set_rect(tip, area);
    tree.set_visible(tip, true);
}

/// The captioned, closable window sized by its
/// grips, as tall as its content up to the screen less [`SCREEN_MARGIN`]
/// above and below (the rows' view gives way); [`open`] puts it at its saved
/// place.
fn open_window(tree: &mut Tree, lay: &Layout) -> FrameId {
    use super::widgets::window_frame::{self, Window, client_border};
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    let content = PAD + lay.rows_h() + lay.below_h() + PAD;
    let fit = tree.scale().screen[1] - 2.0 * SCREEN_MARGIN - top - bottom;
    let least = PAD + lay.row + lay.below_h() + PAD;
    let h = content.min(fit).max(least);
    // Sized by its grips as GWToolbox's `ImGui` window
    // is; its content's width and a row at least.
    window_frame::add_toolbox_window(
        tree,
        Rect::new(
            20.0,
            SCREEN_MARGIN,
            left + lay.width + right,
            top + h + bottom,
        ),
        Box::new(Window::new(
            LabelText::eden(EdenText::OptionsMaterialsWindow),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )),
        [left + lay.width + right, top + least + bottom],
        FRAME_NAME,
    )
}

/// Bundle row `b` at `y` in the rows' view `rows`
/// (`width` wide; `Draw` 494-535): its image two lines tall at the left;
/// on the first line its price `text` and "Price Check" at the right; on
/// the second the quantity box from the text's left to "Buy" at the right.
fn bundle_row(
    tree: &mut Tree,
    rows: FrameId,
    lay: &Layout,
    [width, y]: [Unit; 2],
    b: &Bundle,
    text: &str,
) -> BundleParts {
    let right = frame_flags::RIGHT | frame_flags::TOP;
    let image = ItemImage {
        item: SlotItem::model_image(b.icon_file),
    };
    let image = tree.add_anchored(
        rows,
        FrameSpec::new(Rect::new(PAD, y, lay.row, lay.row), Box::new(image)),
        frame_flags::LEFT | frame_flags::TOP,
    );
    let button_x = width - PAD - lay.button;
    let text_w = button_x - GAP - lay.text_x;
    let price = add_line(tree, rows, lay.form.row(lay.text_x, y, text_w), WIDE);
    set_line(tree, price, text);
    let check = tree.add_anchored(
        rows,
        FrameSpec::new(
            lay.form.row(button_x, y, lay.button),
            button(EdenText::MaterialsPriceCheck),
        ),
        right,
    );
    let y2 = y + lay.form.pitch();
    let qty = tree.add_anchored(
        rows,
        FrameSpec::new(
            lay.form.edit(lay.form.row(lay.text_x, y2, text_w)),
            qty_box(),
        ),
        WIDE,
    );
    let buy = tree.add_anchored(
        rows,
        FrameSpec::new(
            lay.form.row(button_x, y2, lay.button),
            button(EdenText::MaterialsBuy),
        ),
        right,
    );
    BundleParts {
        image,
        price,
        check,
        qty,
        buy,
    }
}

/// `ImGui::Separator`: a line across its rect.
#[derive(Debug)]
struct Separator;

impl Control for Separator {
    fn kind(&self) -> &'static str {
        "materials_separator"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _res: &mut Resources) {
        // At least a device pixel at every scale.
        let rect = Rect {
            h: view
                .rect
                .h
                .max(1.0 / view.scale.px_per_unit.max(f32::EPSILON)),
            ..view.rect
        };
        super::skin::solid(out, rect, view.scale, SEPARATOR_COLOUR);
    }
}

/// A separator at `rect` in `parent`; no clicks.
pub(super) fn add_separator(tree: &mut Tree, parent: FrameId, rect: Rect, anchors: u32) -> FrameId {
    let id = tree.add_anchored(parent, FrameSpec::new(rect, Box::new(Separator)), anchors);
    tree.set_mouse_enabled(id, false);
    id
}

/// `ImGui::Text`: one line of literal text, vertically centred in its
/// rect.
#[derive(Debug, Default)]
struct LineText {
    text: String,
    /// Moves on with each new text (the text cache's key).
    generation: u32,
}

impl Control for LineText {
    fn kind(&self) -> &'static str {
        "materials_line"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let rich = RichText::from_text(&self.text);
        super::text::cell_text(out, res, view, &rich, &[], view.rect, TEXT, self.generation);
    }
}

/// An empty line at `rect` in `parent`; no clicks.
fn add_line(tree: &mut Tree, parent: FrameId, rect: Rect, anchors: u32) -> FrameId {
    let id = tree.add_anchored(
        parent,
        FrameSpec::new(rect, Box::<LineText>::default()),
        anchors,
    );
    tree.set_mouse_enabled(id, false);
    id
}

/// Line `id`'s text.
pub fn set_line(tree: &mut Tree, id: FrameId, text: &str) {
    if let Some(l) = tree.control_mut::<LineText>(id)
        && l.text != text
    {
        text.clone_into(&mut l.text);
        l.generation = l.generation.wrapping_add(1);
    }
}

/// A standard button labelled `text`.
fn button(text: EdenText) -> Box<Button> {
    Box::new(Button::new(
        LabelText::eden(text),
        TextSource::Runtime,
        ButtonSkin::Standard,
    ))
}

/// A quantity box ("1", digits only).
fn qty_box() -> Box<EditBox> {
    let mut edit = EditBox::new();
    edit.set_style(EditStyle::from_bits(EDIT_DIGITS));
    edit.set_max_char_count(PICKER_QTY_CHARS + 1);
    edit.set_number(1);
    Box::new(edit)
}

/// An item's image (`draw_slot` without the slot's
/// background, as a Pcons window cell); clicks pass through.
#[derive(Debug)]
pub struct ItemImage {
    /// The item drawn.
    pub item: SlotItem,
}

/// GWToolbox's tip lines for `bundle`
/// (`"%s\n%s and %s"`: its name, its two materials), in the game's words.
#[must_use]
pub fn bundle_tip_lines(bundle: &Bundle) -> [LabelText; 2] {
    let [a, b] = bundle
        .parts
        .map(|(m, _)| eden_client::qol::trader_quotes::material_string(m).unwrap_or(0));
    let literal = |s: &str| LabelText::Authored(RichText::from_text(s));
    [
        bundle
            .name_id
            .map_or_else(|| literal(bundle.name), LabelText::client),
        StringKey::nested(NAME_AND_NAME, &[a, b])
            .map_or_else(|| literal("?"), |k| LabelText::Client(TextSlot::new(k))),
    ]
}

/// The hovered image's tip, the Armory's hover tip
/// pattern: a frame over the window's client area (no clicks) that draws
/// the lines right of `owner`, kept inside the area
/// (`tooltip::draw_label_tip_in`), so the rows' clip does not cut it.
#[derive(Debug, Default)]
pub struct BundleTip {
    /// The tip's lines.
    pub lines: Vec<LabelText>,
    /// What they are of: the hovered frame and the conset's text.
    of: Option<(FrameId, String)>,
    /// The hovered image (absolute).
    pub owner: Option<Rect>,
    /// Drawn under the owner (a price text), not at its right.
    pub below: bool,
}

impl Control for BundleTip {
    fn kind(&self) -> &'static str {
        "materials_tip"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::widgets::tooltip::{TipPlacement, draw_label_tip_in, side};
        let Some(owner) = self.owner else {
            return;
        };
        // An image's tip at its right; a price text's (as wide as its
        // column) under it.
        let anchor = if self.below {
            side::LEFT | side::BOTTOM
        } else {
            side::RIGHT | side::TOP
        };
        let placement = TipPlacement {
            anchor,
            pivot: side::LEFT | side::TOP,
            offset: [0.0, 0.0],
        };
        draw_label_tip_in(
            out,
            res,
            view.scale,
            owner,
            &placement,
            view.rect,
            &self.lines,
        );
    }
}

impl Control for ItemImage {
    fn kind(&self) -> &'static str {
        "item_image"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::inventory::{draw_slot, style};
        draw_slot(
            Some(&self.item),
            None,
            style::NO_BACKGROUND,
            view.rect,
            out,
            res,
            view.scale,
        );
    }
}

/// Picker line `line` (0 common, 1 rare) in the window `parent`,
/// the first line's top at `top`, kept at the window's bottom: the drop
/// list of its materials' names, the quantity box ("1"), "Buy" and "Sell".
/// A form row each, `lay`'s widths.
fn picker_line(
    tree: &mut Tree,
    parent: FrameId,
    line: usize,
    lay: &Layout,
    top: Unit,
) -> PickerLine {
    let at = frame_flags::RIGHT | frame_flags::BOTTOM;
    #[allow(clippy::cast_precision_loss, reason = "line 0 or 1")]
    let y = (line as f32).mul_add(lay.form.pitch(), top);
    let names: Vec<LabelText> = line_slots(line).iter().map(|&s| material(s)).collect();
    let list = tree.add_anchored(
        parent,
        FrameSpec::new(
            lay.form.row(PAD, y, lay.list),
            Box::new(DropList::new(names, TextSource::Runtime, 0)),
        ),
        frame_flags::LEFT | at,
    );
    let x = PAD + lay.list + GAP;
    let qty = tree.add_anchored(
        parent,
        FrameSpec::new(lay.form.edit(lay.form.row(x, y, PICKER_QTY_W)), qty_box()),
        at,
    );
    let x = x + PICKER_QTY_W + GAP;
    let buy = tree.add_anchored(
        parent,
        FrameSpec::new(lay.form.row(x, y, lay.buy), button(EdenText::MaterialsBuy)),
        at,
    );
    let x = x + lay.buy + GAP;
    let sell = tree.add_anchored(
        parent,
        FrameSpec::new(
            lay.form.row(x, y, lay.sell),
            button(EdenText::MaterialsSell),
        ),
        at,
    );
    PickerLine {
        list,
        qty,
        buy,
        sell,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::*;

    /// Dragged wider, the drop lists and the status text take the width and
    /// the rest of their rows keeps its size at the right edge; reopened at
    /// that saved size every part is where it was; dragged back, where it
    /// opened. Catches a list that keeps its width, or the parts laid at the
    /// opening width in a wider saved window.
    #[test]
    fn the_picker_and_status_lines_follow_a_dragged_and_a_saved_width() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let labels = Labels {
            price_check: 70.0,
            cancel: 40.0,
            buy: 30.0,
            sell: 30.0,
            price: 120.0,
            status: 80.0,
            material: 120.0,
            check: 180.0,
        };
        let lay = Layout::new(t.scale(), &labels);
        let prices = vec![String::new(); BUNDLES.len()];
        let open = |t: &mut Tree| open(t, &lay, &prices, [false; 2]);
        let parts = |f: &MaterialsFrames, t: &Tree| -> Vec<Rect> {
            let p = &f.pickers[1];
            let row = &f.rows[0];
            [
                p.list, f.status, row.price, row.qty, p.qty, p.buy, p.sell, f.progress, f.cancel,
                row.buy,
            ]
            .map(|id| t.rect(id).unwrap())
            .to_vec()
        };
        let f = open(&mut t);
        let first = parts(&f, &t);
        crate::game::toolbox::drag_grip(&mut t, f.window, [140.0, 0.0]);
        let wide = parts(&f, &t);
        for (i, (a, b)) in first.iter().zip(&wide).enumerate() {
            // The first four stretch, the others move.
            let x = if i < 4 { 0.0 } else { 140.0 };
            assert!((b.x - a.x - x).abs() < 0.01, "{i}: {a:?} {b:?}");
            assert!((b.right() - a.right() - 140.0).abs() < 0.01, "{i}: {a:?}");
        }
        let near = |a: &[Rect], b: &[Rect]| {
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                let same = (a.x - b.x).abs() < 0.01 && (a.w - b.w).abs() < 0.01;
                assert!(same && (a.y - b.y).abs() < 0.01, "{i}: {a:?} {b:?}");
            }
        };
        t.remove(f.window);
        let f = open(&mut t);
        near(&wide, &parts(&f, &t));
        crate::game::toolbox::drag_grip(&mut t, f.window, [-140.0, 0.0]);
        near(&first, &parts(&f, &t));
    }
}
