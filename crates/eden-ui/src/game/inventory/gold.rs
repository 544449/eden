//! Gold: the gold readout and the gold split prompt.
//!
//! The readout has two texts (platinum and gold: colour [`TEXT_COLOUR`],
//! effects `0x10`) and two coin images from the [`ICONS`] list; it shows the
//! thousands and the rest, hiding the platinum pair under 1000, laid right to
//! left: gold image (`min(height, 32)` square), gold text one unit down,
//! [`ICON_GAP`], the platinum image, its text. The storage window wraps it in a
//! box ([`BOX_ART`], border [`BOX_BORDER`]).
//!
//! The split prompt has a text, the gold edit (focused), Max, OK (disabled) and
//! Cancel ([`CANCEL_TEXT`]), placed by the `GmGoldSplit` form: Max fills the
//! edit with the maximum and enables OK, OK reports the amount and closes,
//! Cancel closes, an edit change enables OK on a non-zero amount.
//!
//! Eden's divergences: the gold edit (form `GmGoldEdit`) is two digit
//! [`EditBox`]es, the two images and the two spins ([`spin_step`], drawn as
//! the scroll's two vertical arrows over the spin's rect); the clamp: on every
//! edit change the typed amount is kept when it is within the range, else the
//! edits are rewritten with the last accepted amount, and OK reports that
//! amount; the readout's tooltips (`0x2fe` / `0x2fd`) are not done yet; a
//! button's native height is `screens::logout::BUTTON_H`.

use std::cell::Cell;

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::super::forms::{SafeZone, place_form};
use super::super::measure::{Measure, label_size};
use super::super::screens::logout::{BUTTON_H, DIALOG_STYLE};
use super::super::skin::{self, ImageCell};
use super::super::strings::TextSlot;
use super::super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::super::ui_art::RichText;
use super::super::vendor::craft::SHORT;
use super::super::widgets::button::{Button, ButtonSkin};
use super::super::widgets::edit_box::{EditBox, EditStyle};
use super::super::widgets::label::Label;
use super::super::widgets::window_frame;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// The coin images: two 32×32 cells in 64×32 (path units `0xe131 0x0101`).
pub const ICONS: u32 = 122_674;
/// The image list's cell and sheet, texels.
const ICON_CELL: [u32; 2] = [32, 32];
const ICON_SHEET: [u32; 2] = [64, 32];
/// The cells.
pub mod cell {
    /// The platinum bar.
    pub const PLATINUM: u32 = 0;
    /// The gold coin.
    pub const GOLD: u32 = 1;
}
/// The texts' colour (`0xffffeab8`).
pub const TEXT_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The largest image side (the image list's 32² cell, the gold's size).
pub const ICON_MAX: Unit = 32.0;
/// Between the gold text and the platinum image.
pub const ICON_GAP: Unit = 4.0;
/// The texts sit one unit lower than the images.
const TEXT_DROP: Unit = 1.0;
/// The string for a number.
pub const NUMBER: u32 = 4;
/// Gold to a platinum.
pub const PER_PLATINUM: u32 = 1000;
/// The box's template (path units `0x1129 0x0102`).
pub const BOX_ART: u32 = 134_698;
/// The box's border, `[left, top, right, bottom]`.
pub const BOX_BORDER: [Unit; 4] = [6.0, 4.0, 6.0, 4.0];

/// The prompt's form.
pub const FORM: &str = "GmGoldSplit";
/// The gold edit's form.
pub const EDIT_FORM: &str = "GmGoldEdit";
/// `BtnMax`'s label, `%str1%` the coded maximum.
pub const MAX_TEXT: u32 = 0x3c3;
/// `BtnCancel`'s label.
pub const CANCEL_TEXT: u32 = 0x18;
/// `GmGoldEdit`'s height (its `DefSize` `146, 20`): the edits' native height.
const EDIT_H: Unit = 20.0;
/// `IconPlat` / `IconGold` (`[GmGoldEdit]` `62,3,14,14` / `132,3,14,14`).
const EDIT_ICON: Unit = 14.0;
/// The digits an edit takes, plus the terminator: platinum to 1000, gold to
/// 999.
const PLAT_CHARS: u32 = 5;
const GOLD_CHARS: u32 = 4;
/// `BtnMax`'s style word.
const MAX_STYLE: u32 = 0x4_0000;
/// `BtnOk`'s style word: the default button.
const OK_STYLE: u32 = 0x4_4000;
/// `BtnCancel`'s style word: the cancel button.
const CANCEL_STYLE: u32 = 0x4_2000;
/// A button's stand-in width until the form sizes it (`[GmGoldSplit]`
/// `BtnOk` / `BtnCancel` are 120 wide).
const BUTTON_W: Unit = 120.0;

/// The prompt's child codes and form names.
mod code {
    pub(super) const PROMPT: (u32, &str) = (0, "TxtPrompt");
    pub(super) const EDIT: (u32, &str) = (1, "GoldEdit");
    pub(super) const MAX: (u32, &str) = (2, "BtnMax");
    pub(super) const OK: (u32, &str) = (3, "BtnOk");
    pub(super) const CANCEL: (u32, &str) = (4, "BtnCancel");
    pub(super) const EDIT_PLAT: &str = "EditPlat";
    pub(super) const ICON_PLAT: &str = "IconPlat";
    pub(super) const EDIT_GOLD: &str = "EditGold";
    pub(super) const ICON_GOLD: &str = "IconGold";
    pub(super) const SPIN_GOLD: &str = "SpinGold";
    pub(super) const SPIN_PLAT: &str = "SpinPlat";
}

/// A spin's width before the form places it: the arrows' 16-unit metric.
const SPIN_W: Unit = 16.0;

/// A number as a label.
fn number(n: u32) -> LabelText {
    LabelText::Client(TextSlot::new(number_key(n)))
}

/// The key of a number.
fn number_key(n: u32) -> StringKey {
    StringKey::numbered(NUMBER, &[n]).unwrap_or(StringKey::Id(NUMBER))
}

/// One coin image.
fn draw_icon(out: &mut DrawList, res: &mut Resources, view: &FrameView<'_>, rect: Rect, cell: u32) {
    let cell = ImageCell {
        index: cell,
        cell: ICON_CELL,
        sheet: ICON_SHEET,
    };
    let colour = [0xff, 0xff, 0xff, 0xff];
    skin::image(
        out,
        res,
        ICONS,
        Some(cell),
        rect,
        view.scale,
        colour,
        Blend::Alpha,
    );
}

/// The readout's text request.
fn text_request(text: &RichText, generation: u32, rect: Rect, frame: FrameId) -> TextRequest<'_> {
    TextRequest {
        text,
        rect,
        style: u32::MAX,
        extra_effects: effect::SHADOW,
        colour: Some(TEXT_COLOUR),
        flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &[],
        frame,
        generation,
    }
}

/// A readout's label: "(Gold)", right of the coin.
pub const GOLD_LABEL: u32 = 0x7bc5;

/// The readout: in its box centred in the frame (the storage window's), or
/// bare at the frame's right edge with an optional label after the coin; either
/// from the frame's left edge with [`Self::from_left`] (the equipment's box).
#[derive(Debug)]
pub struct GoldDisplay {
    amount: u32,
    platinum: LabelText,
    gold: LabelText,
    boxed: bool,
    /// It starts at the frame's left edge ([`Self::from_left`]).
    from_left: bool,
    /// The gold a price is held against ([`Self::set_purse`]).
    purse: Option<u32>,
    label: Option<LabelText>,
    /// A press's start and latest point (absolute), while held.
    press: Option<([Unit; 2], [Unit; 2])>,
    /// Where a drag of the gold was released (absolute), until taken.
    drop: Option<[Unit; 2]>,
}

impl GoldDisplay {
    /// A boxed readout of `amount`, centred.
    #[must_use]
    #[allow(clippy::integer_division, reason = "whole platinum")]
    pub fn new(amount: u32) -> Self {
        Self {
            amount,
            platinum: number(amount / PER_PLATINUM),
            gold: number(amount % PER_PLATINUM),
            boxed: true,
            from_left: false,
            purse: None,
            label: None,
            press: None,
            drop: None,
        }
    }

    /// Where the gold was dragged to and released (absolute units), once. The
    /// drag starts on the press, no threshold, for the left button when the
    /// amount is non-zero.
    pub fn take_drop(&mut self) -> Option<[Unit; 2]> {
        self.drop.take()
    }

    /// A bare readout at the right edge, `label` after it (such as
    /// [`GOLD_LABEL`]).
    #[must_use]
    pub fn bare(amount: u32, label: Option<u32>) -> Self {
        Self {
            boxed: false,
            label: label.map(LabelText::client),
            ..Self::new(amount)
        }
    }

    /// The readout starts at its frame's left edge instead.
    #[must_use]
    pub const fn from_left(mut self) -> Self {
        self.from_left = true;
        self
    }

    /// The readout is a price, `gold` what the character carries: its numbers
    /// are [`SHORT`] while `gold` does not cover it.
    pub const fn set_purse(&mut self, gold: u32) {
        self.purse = Some(gold);
    }

    /// The numbers' colour.
    pub(crate) fn colour(&self) -> [u8; 4] {
        if self.purse.is_some_and(|gold| gold < self.amount) {
            SHORT
        } else {
            TEXT_COLOUR
        }
    }

    /// Where a readout `w` wide starts in `r`.
    pub(super) fn start_x(&self, r: Rect, w: Unit) -> Unit {
        if self.from_left {
            r.x
        } else if self.boxed {
            (r.x + (r.w - w) * 0.5).trunc()
        } else {
            r.x + r.w - w
        }
    }

    /// Sets the amount.
    #[allow(clippy::integer_division, reason = "whole platinum")]
    pub fn set_amount(&mut self, amount: u32) {
        if amount != self.amount {
            self.amount = amount;
            // The kept slots hold the old digits until the new ones land (the
            // `strings` module doc's hold): a fresh label would blank them.
            self.platinum.set_client(number_key(amount / PER_PLATINUM));
            self.gold.set_client(number_key(amount % PER_PLATINUM));
        }
    }
}

impl Control for GoldDisplay {
    fn kind(&self) -> &'static str {
        "gold"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let [left, top, right, bottom] = if self.boxed { BOX_BORDER } else { [0.0; 4] };
        let side = (r.h - top - bottom).clamp(0.0, ICON_MAX);
        let show_platinum = self.amount >= PER_PLATINUM;
        let width = |label: &LabelText, res: &mut Resources| {
            let (now, generation) = label.resolve(res)?;
            let req = text_request(now.rich(), generation, Rect::default(), view.id);
            Some(text::measure(res, &req, view.scale)[0])
        };
        let Some(gold_w) = width(&self.gold, res) else {
            return;
        };
        let label_w = match &self.label {
            Some(label) => {
                let Some(w) = width(label, res) else {
                    return;
                };
                w + ICON_GAP
            }
            None => 0.0,
        };
        let plat_w = if show_platinum {
            let Some(w) = width(&self.platinum, res) else {
                return;
            };
            w + side + ICON_GAP
        } else {
            0.0
        };
        let content = plat_w + gold_w + side + label_w;
        let w = content + left + right;
        let boxed = Rect::new(self.start_x(r, w), r.y, w, r.h);
        if self.boxed {
            skin::nine_slice(
                out,
                res,
                BOX_ART,
                boxed,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        let y = boxed.y + top;
        let mut x = boxed.x + boxed.w - right - label_w;
        let mut pieces = Vec::new();
        if let Some(label) = &self.label {
            pieces.push((label, Rect::new(x + ICON_GAP, y + TEXT_DROP, label_w, side)));
        }
        x -= side;
        draw_icon(out, res, view, Rect::new(x, y, side, side), cell::GOLD);
        x -= gold_w;
        pieces.push((&self.gold, Rect::new(x, y + TEXT_DROP, gold_w, side)));
        if show_platinum {
            x -= side + ICON_GAP;
            draw_icon(out, res, view, Rect::new(x, y, side, side), cell::PLATINUM);
            let plat_text = plat_w - side - ICON_GAP;
            x -= plat_text;
            pieces.push((&self.platinum, Rect::new(x, y + TEXT_DROP, plat_text, side)));
        }
        for (label, rect) in pieces {
            if let Some((now, generation)) = label.resolve(res) {
                let req = TextRequest {
                    colour: Some(self.colour()),
                    ..text_request(now.rich(), generation, rect, view.id)
                };
                text::frame_text(out, res, &req, view);
            }
        }
    }

    /// A press on a non-zero amount is a drag; at the release the drop
    /// point is kept ([`Self::take_drop`]) and the frame notifies.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(local) if self.amount != 0 => {
                let abs = [view.rect.x + local[0], view.rect.y + local[1]];
                self.press = Some((abs, abs));
                None
            }
            FrameEvent::Drag(abs) => {
                if let Some(p) = self.press.as_mut() {
                    p.1 = abs;
                }
                None
            }
            FrameEvent::Release { .. } => {
                let (_, to) = self.press.take()?;
                self.drop = Some(to);
                Some(Notify::Activated(view.id))
            }
            FrameEvent::Press(_) | FrameEvent::Enter | FrameEvent::Leave => None,
        }
    }
}

/// One coin image as a frame.
#[derive(Debug)]
pub struct GoldIcon(pub u32);

impl Control for GoldIcon {
    fn kind(&self) -> &'static str {
        "gold_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_icon(out, res, view, view.rect, self.0);
    }
}

/// The gold edit's frame: its children draw.
#[derive(Debug)]
struct EditGroup;

impl Control for EditGroup {
    fn kind(&self) -> &'static str {
        "gold_edit"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// The gold edit's spins (`SpinGold` and `SpinPlat`), placed by
/// [`EDIT_FORM`]: the top arrow raises and the bottom one lowers, by
/// [`spin_step`]. The arrows are the scroll bar's vertical list.
pub const SPIN_ARROWS: u32 = 134_723;
/// The arrow list's cells: up, down, up pressed, down pressed.
const SPIN_CELLS: [u32; 4] = [0, 1, 2, 3];
/// A held arrow repeats after this long…
const SPIN_REPEAT_FIRST: f32 = 0.5;
/// … then this often.
const SPIN_REPEAT: f32 = 0.1;
/// The spin's notifies: line down (the bottom arrow) and line up.
pub mod spin {
    /// The bottom arrow: less.
    pub const DOWN: u32 = 7;
    /// The top arrow: more.
    pub const UP: u32 = 8;
}

/// The spin's step: `value` moved one `step` (1 for the gold spin, 1000 for
/// the platinum one) up or down and clamped to `[min, max]`; `None` when it
/// does not change (a step below 0 is refused outright).
#[must_use]
pub fn spin_step(value: u32, step: u32, up: bool, [min, max]: [u32; 2]) -> Option<u32> {
    let next = if up {
        value.checked_add(step).map_or(max, |v| v.min(max))
    } else {
        value.checked_sub(step)?.min(max)
    }
    .max(min);
    (next != value).then_some(next)
}

/// One spin: two arrows over its rect, the top one up (the mercenary
/// roster's `SpinnerChatter` is the same scroll).
#[derive(Debug, Default)]
pub(crate) struct SpinArrows {
    /// The arrow held (`true`: up) and its repeat clock.
    held: Option<(bool, f32)>,
}

impl SpinArrows {
    fn notify(id: FrameId, up: bool) -> Notify {
        Notify::Selected {
            id,
            index: if up { spin::UP } else { spin::DOWN },
        }
    }
}

impl Control for SpinArrows {
    fn kind(&self) -> &'static str {
        "gold_spin"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let half = r.h * 0.5;
        for (up, y) in [(true, r.y), (false, r.y + half)] {
            let pressed = self.held.is_some_and(|(u, _)| u == up) && view.pressed;
            let i = usize::from(!up) | if pressed { 2 } else { 0 };
            let cell = ImageCell {
                index: SPIN_CELLS.get(i).copied().unwrap_or(0),
                cell: [16, 16],
                sheet: [64, 16],
            };
            skin::image(
                out,
                res,
                SPIN_ARROWS,
                Some(cell),
                Rect::new(r.x, y, r.w, half),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(p) if view.enabled => {
                let up = p[1] < view.rect.h * 0.5;
                self.held = Some((up, 0.0));
                Some(Self::notify(view.id, up))
            }
            FrameEvent::Release { .. } => {
                self.held = None;
                None
            }
            _ => None,
        }
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let (up, t) = self.held?;
        if !view.pressed {
            return None;
        }
        let now = t + dt;
        self.held = Some((up, now));
        // The first repeat at 0.5 s, then every 0.1 s.
        let fired = |s: f32| {
            if s < SPIN_REPEAT_FIRST {
                0.0
            } else {
                ((s - SPIN_REPEAT_FIRST) / SPIN_REPEAT).floor() + 1.0
            }
        };
        (fired(now) > fired(t)).then(|| Self::notify(view.id, up))
    }

    fn next_tick(&self) -> Option<f32> {
        self.held.map(|_| 0.0)
    }
}

/// What a notify did to the prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitNotify {
    /// Not the prompt's.
    Pass(Notify),
    /// Handled; the prompt stays.
    Consumed,
    /// OK with this amount (at most the maximum, never 0).
    Ok(u32),
    /// Cancel or Escape.
    Cancel,
}

/// The gold edit: a platinum and a gold digit edit with their coin images,
/// placed by form [`EDIT_FORM`].
#[derive(Debug)]
pub struct GoldEdit {
    /// The group frame.
    pub group: FrameId,
    /// The platinum and the gold edits.
    pub edits: [FrameId; 2],
    /// The platinum and the gold spins.
    pub spins: [FrameId; 2],
}

impl GoldEdit {
    /// Adds the group (`at`: child code and name) `width` wide under
    /// `parent`; [`Self::place`] places its children once it is placed.
    pub fn add(
        tree: &mut Tree,
        parent: FrameId,
        (c, name): (u32, &'static str),
        width: Unit,
    ) -> Self {
        let group = tree.add(
            parent,
            FrameSpec::new(Rect::new(0.0, 0.0, width, EDIT_H), Box::new(EditGroup)),
        );
        tree.set_identity(group, Some(c), Some(name));
        let edit = |chars: u32| {
            let mut e = EditBox::new();
            e.set_style(EditStyle {
                digits: true,
                ..EditStyle::default()
            });
            e.set_max_char_count(chars);
            Box::new(e)
        };
        let mut named = |name: &'static str, size: [Unit; 2], control: Box<dyn Control>| {
            let id = tree.add(
                group,
                FrameSpec::new(Rect::new(0.0, 0.0, size[0], size[1]), control),
            );
            tree.set_identity(id, None, Some(name));
            id
        };
        let plat = named(code::EDIT_PLAT, [0.0, EDIT_H], edit(PLAT_CHARS));
        named(
            code::ICON_PLAT,
            [EDIT_ICON; 2],
            Box::new(GoldIcon(cell::PLATINUM)),
        );
        let gold = named(code::EDIT_GOLD, [0.0, EDIT_H], edit(GOLD_CHARS));
        named(
            code::ICON_GOLD,
            [EDIT_ICON; 2],
            Box::new(GoldIcon(cell::GOLD)),
        );
        // Placed by the form like the rest (`SpinPlat`,
        // `SpinGold`); until then a 16-wide strip.
        let spin_plat = named(
            code::SPIN_PLAT,
            [SPIN_W, EDIT_H],
            Box::<SpinArrows>::default(),
        );
        let spin_gold = named(
            code::SPIN_GOLD,
            [SPIN_W, EDIT_H],
            Box::<SpinArrows>::default(),
        );
        Self {
            group,
            edits: [plat, gold],
            spins: [spin_plat, spin_gold],
        }
    }

    /// A spin's arrow (`Notify::Selected` from one of [`Self::spins`]) moves the
    /// amount one step within `[min, max]` and writes the edits; the new amount
    /// when it changed. `None` for any other notify, or no change.
    pub fn spin(&self, tree: &mut Tree, n: Notify, range: [u32; 2]) -> Option<u32> {
        let Notify::Selected { id, index } = n else {
            return None;
        };
        let [plat, gold] = self.spins;
        let step = if id == gold {
            1
        } else if id == plat {
            PER_PLATINUM
        } else {
            return None;
        };
        let value = self.amount(tree);
        let next = spin_step(value, step, index == spin::UP, range)?;
        self.set_amount(tree, next);
        Some(next)
    }

    /// Whether `n` came from one of its spins.
    #[must_use]
    pub fn owns_spin(&self, n: Notify) -> bool {
        matches!(n, Notify::Selected { id, .. } if self.spins.contains(&id))
    }

    /// Places its children by the `GmGoldEdit` form.
    pub fn place(&self, tree: &mut Tree, forms: &UiForms) {
        let _ = place_form(tree, self.group, forms, EDIT_FORM, SafeZone::NONE);
    }

    /// Whether `id` is one of its edits.
    #[must_use]
    pub fn owns(&self, id: FrameId) -> bool {
        self.edits.contains(&id)
    }

    /// The typed amount, platinum and gold.
    pub fn amount(&self, tree: &mut Tree) -> u32 {
        let mut value = |id: FrameId| {
            tree.control_mut::<EditBox>(id).map_or(0, |e| {
                e.typed_units().iter().fold(0u32, |n, &u| {
                    let digit = u32::from(u).wrapping_sub(u32::from(b'0'));
                    if digit < 10 {
                        n.saturating_mul(10).saturating_add(digit)
                    } else {
                        n
                    }
                })
            })
        };
        let [plat, gold] = self.edits;
        value(plat)
            .saturating_mul(PER_PLATINUM)
            .saturating_add(value(gold))
    }

    /// Writes `amount` into the edits.
    #[allow(clippy::integer_division, reason = "whole platinum")]
    pub fn set_amount(&self, tree: &mut Tree, amount: u32) {
        let [plat, gold] = self.edits;
        for (id, n) in [(plat, amount / PER_PLATINUM), (gold, amount % PER_PLATINUM)] {
            let units: Vec<u16> = n.to_string().encode_utf16().collect();
            if let Some(e) = tree.control_mut::<EditBox>(id) {
                e.set_text(&units);
            }
        }
    }

    /// Enables or disables both edits.
    pub fn set_enabled(&self, tree: &mut Tree, enabled: bool) {
        for &id in &self.edits {
            tree.set_enabled(id, enabled);
        }
    }
}

/// The open prompt.
#[derive(Debug)]
pub struct GoldSplit {
    window: FrameId,
    edit: GoldEdit,
    max_button: FrameId,
    ok: FrameId,
    cancel: FrameId,
    max: u32,
    /// The edit's accepted amount.
    value: Cell<u32>,
}

impl GoldSplit {
    /// Opens the prompt, centred and modal: `prompt` above the edit, `ok`
    /// on the OK button, Max filling in `max`. `None` without the forms.
    #[allow(clippy::too_many_lines, reason = "one prompt build, child by child")]
    pub fn open(tree: &mut Tree, forms: &UiForms, prompt: u32, ok: u32, max: u32) -> Option<Self> {
        let form = forms.form(FORM)?;
        forms.form(EDIT_FORM)?;
        let [dw, dh] = form.def_size.map(Unit::from);
        let [left, top, right, below] = window_frame::client_border(0);
        let window = window_frame::add_prompt(tree, [dw, dh], DIALOG_STYLE, FORM);
        tree.set_content_inset(window, [left, top, right, below]);
        let child = |tree: &mut Tree,
                     parent: FrameId,
                     (c, name): (u32, &'static str),
                     size: [Unit; 2],
                     control: Box<dyn Control>| {
            let id = tree.add(
                parent,
                FrameSpec::new(Rect::new(0.0, 0.0, size[0], size[1]), control),
            );
            tree.set_identity(id, Some(c), Some(name));
            id
        };
        let label = Label::new(
            LabelText::client(prompt),
            TextSource::Authored(prompt),
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
        );
        let text = child(tree, window, code::PROMPT, [dw, dh], Box::new(label));
        tree.set_mouse_enabled(text, false);
        let edit = GoldEdit::add(tree, window, code::EDIT, dw);
        // `BtnMax` `0x40000`, `BtnOk` `0x44000` (the default) and `BtnCancel`
        // `0x42000` (the cancel), registered on create.
        let button = |tree: &mut Tree,
                      at: (u32, &'static str),
                      label: LabelText,
                      source: TextSource,
                      style: u32| {
            child(
                tree,
                window,
                at,
                [BUTTON_W, BUTTON_H],
                Box::new(Button::new(label, source, ButtonSkin::Standard).with_style(style)),
            )
        };
        let max_key = StringKey::Gold {
            outer: Some(MAX_TEXT),
            amount: max,
            platinum: true,
        };
        let max_button = button(
            tree,
            code::MAX,
            LabelText::Client(TextSlot::new(max_key)),
            TextSource::Authored(MAX_TEXT),
            MAX_STYLE,
        );
        let ok_button = button(
            tree,
            code::OK,
            LabelText::client(ok),
            TextSource::Authored(ok),
            OK_STYLE,
        );
        tree.set_enabled(ok_button, false);
        let cancel = button(
            tree,
            code::CANCEL,
            LabelText::client(CANCEL_TEXT),
            TextSource::Authored(CANCEL_TEXT),
            CANCEL_STYLE,
        );
        let _ = place_form(tree, window, forms, FORM, SafeZone::NONE);
        edit.place(tree, forms);
        tree.raise_top_level(window);
        tree.set_key_focus(Some(edit.edits[0]));
        Some(Self {
            window,
            edit,
            max_button,
            ok: ok_button,
            cancel,
            max,
            value: Cell::new(0),
        })
    }

    /// A notify: Max, OK, Cancel, Escape, or an edit change.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> SplitNotify {
        match n {
            Notify::Activated(f) if f == self.max_button => {
                self.edit.set_amount(tree, self.max);
                self.value.set(self.max);
                tree.set_enabled(self.ok, self.max != 0);
                SplitNotify::Consumed
            }
            Notify::Activated(f) if f == self.ok => match self.value.get() {
                0 => SplitNotify::Consumed,
                amount => SplitNotify::Ok(amount),
            },
            Notify::Activated(f) if f == self.cancel => SplitNotify::Cancel,
            Notify::EscapeClosed(f) if f == self.window => SplitNotify::Cancel,
            // A spin within `[0, max]`.
            n if self.edit.owns_spin(n) => {
                if let Some(v) = self.edit.spin(tree, n, [0, self.max]) {
                    self.value.set(v);
                }
                tree.set_enabled(self.ok, self.value.get() != 0);
                SplitNotify::Consumed
            }
            Notify::EditChanged(f) if self.edit.owns(f) => {
                // A typed amount past the maximum is refused, the edits
                // rewritten to the last one.
                let typed = self.edit.amount(tree);
                if typed <= self.max {
                    self.value.set(typed);
                } else {
                    self.value.set(self.value.get().min(self.max));
                    self.edit.set_amount(tree, self.value.get());
                }
                tree.set_enabled(self.ok, self.value.get() != 0);
                SplitNotify::Consumed
            }
            _ => SplitNotify::Pass(n),
        }
    }

    /// `BtnMax`'s native width once its label has landed (`[GmGoldSplit]
    /// BtnMax = 120,80,0,0`: a zero size is the button's native size, its label
    /// measured on one line plus the border, `button::native_size`), at least its
    /// placed width, kept on its centre and inside the prompt. A long label
    /// (Small: "Max (… Gold)") no longer wraps out of the button.
    pub fn measure(&self, tree: &mut Tree, res: &mut super::super::Resources) {
        let scale = *tree.scale();
        // Measured through the button's own label.
        let Some(label) = tree
            .control_mut::<Button>(self.max_button)
            .and_then(|b| label_size(res, &scale, b.label(), &[], Measure::line(u32::MAX)))
        else {
            return;
        };
        let Some(placed) = tree.rect(self.max_button) else {
            return;
        };
        let win = tree.content_size(self.window);
        // Both sides: a taller label sets the height too.
        let [native_w, native_h] = super::super::widgets::button::native_size(label, 0, 0.0);
        let width = native_w.max(placed.w).min(win[0]);
        let height = native_h.max(placed.h);
        if (width - placed.w).abs() < 0.5 && (height - placed.h).abs() < 0.5 {
            return;
        }
        let x = (placed.x + (placed.w - width) * 0.5).clamp(0.0, (win[0] - width).max(0.0));
        let y = placed.y.min((win[1] - height).max(0.0));
        // The form placed it anchored: a plain `set_rect` would be put back by
        // the next layout, so it takes a new anchored placement.
        let at = Rect::new(x, y, width, height);
        tree.set_position(
            self.max_button,
            super::super::layout::FramePosition::from_rect(
                at,
                win,
                super::super::layout::frame_flags::LEFT | super::super::layout::frame_flags::TOP,
            ),
        );
    }

    /// Closes the prompt.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod spin_tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::*;

    /// The gold spin steps 1, the platinum one 1000, up to the maximum, never
    /// below 0 (a step under 0 is refused); a press on a spin's top arrow raises
    /// the edits, its bottom arrow lowers them. Fails when the edit's `spin`
    /// answers nothing.
    #[test]
    fn the_gold_spins_step_one_and_a_thousand_within_the_range() {
        assert_eq!(spin_step(5, 1, true, [0, 10]), Some(6));
        assert_eq!(spin_step(10, 1, true, [0, 10]), None, "at the maximum");
        assert_eq!(spin_step(500, 1000, true, [0, 1200]), Some(1200));
        assert_eq!(spin_step(500, 1000, false, [0, 1200]), None, "under 0");
        assert_eq!(spin_step(1500, 1000, false, [0, 1200]), Some(500));
        let mut t = crate::game::test_support::tree([1024, 768]);
        let root = t.root();
        let edit = GoldEdit::add(&mut t, root, code::EDIT, 146.0);
        t.set_rect(edit.group, Rect::new(100.0, 100.0, 146.0, EDIT_H));
        let [plat, gold] = edit.spins;
        t.set_rect(plat, Rect::new(46.0, 0.0, SPIN_W, EDIT_H));
        t.set_rect(gold, Rect::new(116.0, 0.0, SPIN_W, EDIT_H));
        edit.set_amount(&mut t, 2_005);
        let press =
            |t: &mut Tree, at: [f32; 2]| -> Vec<Notify> { crate::game::test_support::click(t, at) };
        // The gold spin's top arrow: +1.
        for n in press(&mut t, [224.0, 104.0]) {
            let _ = edit.spin(&mut t, n, [0, 3_000]);
        }
        assert_eq!(edit.amount(&mut t), 2_006);
        // The platinum spin's bottom arrow: −1000.
        for n in press(&mut t, [154.0, 116.0]) {
            let _ = edit.spin(&mut t, n, [0, 3_000]);
        }
        assert_eq!(edit.amount(&mut t), 1_006);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bare readout ends at its frame's right edge, a boxed one stands in the
    /// middle, one asked to start from the left at its left edge, whatever its
    /// width. Catches a cost far from the field it belongs to.
    #[test]
    fn a_readout_keeps_to_its_side() {
        let frame = Rect::new(140.0, 2.0, 60.0, 20.0);
        let right = GoldDisplay::bare(100, None);
        assert_eq!(right.start_x(frame, 45.0), 155.0);
        assert_eq!(right.from_left().start_x(frame, 45.0), 140.0);
        let boxed = GoldDisplay::new(100);
        assert_eq!(boxed.start_x(frame, 40.0), 150.0);
        assert_eq!(boxed.from_left().start_x(frame, 40.0), 140.0);
    }
}
