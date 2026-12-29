//! The item tooltip: an item
//! image's hover tip, the item's name over its description, inside the
//! shared tip skin; and its two-item form, a weapon set's
//! lead item over its off-hand item.
//!
//! ```text
//! ItemTip                      ItemTipDual
//! ├── name                     ├── lead name
//! └── description              ├── lead description
//!                              ├── off-hand name
//!                              └── off-hand description
//! ```
//!
//! Every name is in default style 7 (Header1), every
//! description in the frame default.
//!
//! - **Registration**: an image with [`STYLE_NO_TIP`] has no tip; the placement is
//!   `(10, 5)` with [`STYLE_TIP_BESIDE`], else `(0xc, 3)` ([`placement`]). A
//!   weapon slot with both items has the two-item tip.
//! - **Size** ([`ItemTipLayer::layout`]): width `W = min(400, avail)`; the name's
//!   native size at `W`, the description's at `W` and what is left; width
//!   `min(max(name, desc), W)`; height `desc + (desc == 0 ? name : name + 5)`.
//!   Two items: the wider, height `h1 + h2 + default_text_height · 0.5`.
//! - **Placement** ([`ItemTipLayer::paint`]): the name from the top at native
//!   size, trimmed 5, the description below; then
//!   `default_text_height · 0.5`, and the off-hand item the same way.
//!
//! The two-item placement's trims are unconditional while its size leaves the 5
//! out for an empty description, so with an empty lead description the
//! off-hand item sits 5 lower than the box allows; Eden keeps that.
//!
//! The host composes the names and the descriptions
//! (`eden_client::inventory::naming`), and passes them as [`LabelText`]s;
//! `None` description = an empty one.
//!
//! GWToolbox's salvage section (`ItemTooltipModule.cpp`
//! `AppendSalvageInfo` 165–174, `eden_client::qol::salvage_info`) is
//! appended to the description as GWToolbox appends it to the coded one:
//! a `<brx>`, then each [`SalvageLine`] (its label, the names joined by
//! [`SALVAGE_SEPARATOR`]) on its own line, in [`SALVAGE_COLOUR`]. It
//! hides with the description and waits until every one of its strings has
//! landed. A name may carry its trader value
//! ([`SalvageValue`], GWToolbox's `show_trader_value_for_mats`).
//!
//! GWToolbox's trader price section (`AppendPriceInfo` 258–282,
//! `PrintPrice` 250–256) follows: a new paragraph, then each [`PriceLine`]
//! ("Rune of Vitae: " or "Trader Value: ", the price in the client's money
//! string, coloured [`HIGH_PRICE_COLOUR`] above the threshold) on its own
//! line, the whole in [`PRICE_COLOUR`]. It hides with the description.
//!
//! GWToolbox's Nicholas line (`AppendNicholasInfo`,
//! `eden_client::qol::nicholas_tip`) follows the prices: a new paragraph in
//! [`NICHOLAS_COLOUR`] (`nicholas_color`). It hides with the description.
//!
//! GWToolbox's account-inventory recap (`AppendAccountInventoryInfo`,
//! `eden_client::qol::account_recap`) follows the prices: a new paragraph,
//! then each [`AccountLine`] on its own line, the first in the price colour,
//! a character's in [`ACCOUNT_GREY`]. It hides with the description.
//!
//! The section colours are the client's item colours
//! (`the_section_colours_are_the_client_s`).
//! Source: GWCA names, as labels only.

use eden_client::ui_strings::StringKey;

use super::tooltip::{self, TipPlacement, side};
use crate::game::screens::char_select::text_height;
use crate::game::skin;
use crate::game::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest};
use crate::game::tree::FrameId;
use crate::game::ui_art::{Break, RichText, RunContent};
use crate::game::{Blend, DrawList, Rect, Resources, UiScale, Unit};

/// The tip's widest content.
pub const MAX_WIDTH: Unit = 400.0;
/// The description sits this far below the name.
pub const NAME_GAP: Unit = 5.0;
/// The name's default text style.
pub const NAME_STYLE: u32 = 7;
/// The image style bit that moves the tip ([`placement`]).
pub const STYLE_TIP_BESIDE: u32 = 0x100;
/// The image style bits of an image with no tip.
pub const STYLE_NO_TIP: u32 = 0x408;
/// The most items one tip shows (the tip item dual's two).
pub const MAX_ITEMS: usize = 2;
/// Between the dual tip's items, in default text lines.
pub const DUAL_GAP_LINES: Unit = 0.5;
/// The anchor and pivot of the tip beside its image.
const BESIDE: (u32, u32) = (side::TOP | side::LEFT, side::RIGHT | side::BOTTOM);
/// The skin's tint: none.
const UNTINTED: [u8; 4] = [0xFF; 4];
/// Band-cache frames per item, `(name, description)`, apart from the other
/// tips'.
const FRAMES: [(FrameId, FrameId); MAX_ITEMS] = [
    (
        FrameId::synthetic(u32::MAX - 0x20),
        FrameId::synthetic(u32::MAX - 0x21),
    ),
    (
        FrameId::synthetic(u32::MAX - 0x22),
        FrameId::synthetic(u32::MAX - 0x23),
    ),
];

/// The salvage section's colour: GWToolbox's `salvage_color_default`,
/// GWCA's `ColorItemBasic` `0xFFFFFFFF` (RGBA here).
pub const SALVAGE_COLOUR: [u8; 4] = [0xFF; 4];
/// Between two material names (`AppendSalvageInfo`'s `encoded_sep`).
pub const SALVAGE_SEPARATOR: &str = ", ";

/// What the tip shows of one item.
#[derive(Debug)]
pub struct ItemTip {
    /// The coded name.
    pub name: LabelText,
    /// The description; `None`: empty.
    pub description: Option<LabelText>,
    /// The salvage section's lines; empty: none.
    pub salvage: Vec<SalvageLine>,
    /// The trader price section's lines; empty: none.
    pub prices: Vec<PriceLine>,
    /// The Nicholas line (an `EncodedLiteral`); `None`: none.
    pub nicholas: Option<String>,
    /// The account-inventory recap's lines; empty: none.
    pub account: Vec<AccountLine>,
}

/// One line of the account-inventory recap
/// (`AppendAccountInventoryInfo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountLine {
    /// The text (an `EncodedLiteral`).
    pub text: String,
    /// A character's line: [`ACCOUNT_GREY`]; else the price colour.
    pub grey: bool,
}

/// GWToolbox's `Colors::Grey`, `RGB(158, 158, 158)` (RGBA here).
pub const ACCOUNT_GREY: [u8; 4] = [158, 158, 158, 0xFF];

/// One line of the trader price section (`PrintPrice`).
#[derive(Debug)]
pub struct PriceLine {
    /// The mod's English name, else "Trader Value" (an `EncodedLiteral`).
    pub subject: String,
    /// `EncodedCurrencyString(price, false, …)`: the client's money string.
    pub currency: LabelText,
    /// `price > high_price_threshold`: the currency in [`HIGH_PRICE_COLOUR`].
    pub high: bool,
}

/// The price section's colour, `price_color_default`, GWCA's
/// `ColorItemBasic` (RGBA here).
pub const PRICE_COLOUR: [u8; 4] = [0xFF; 4];

/// The Nicholas line's colour, `nicholas_color_default`, GWCA's
/// `ColorItemUnique` `0xFF00FF00` (RGBA here).
pub const NICHOLAS_COLOUR: [u8; 4] = [0x00, 0xFF, 0x00, 0xFF];
/// `PrintPrice`'s `EncodedLiteral(L": ")`.
pub const PRICE_SEPARATOR: &str = ": ";

/// One line of the salvage section: "Common Materials: " or "Rare
/// Materials: " and the materials' names.
#[derive(Debug)]
pub struct SalvageLine {
    /// The label.
    pub label: LabelText,
    /// The names, in the formula's order.
    pub names: Vec<LabelText>,
    /// Each name's trader value, by index (a missing
    /// one: none shown).
    pub values: Vec<Option<SalvageValue>>,
}

/// GWToolbox's `show_trader_value_for_mats` suffix
/// (`AppendSalvageInfo` 153–157): `" ("`, the abbreviated price, `")"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SalvageValue {
    /// `EncodedCurrencyString(price, true, …)`'s text (`"1.2k"`, `"999g"`).
    pub text: String,
    /// `price > high_price_threshold`: the price in [`HIGH_PRICE_COLOUR`].
    pub high: bool,
}

/// `high_price_color`, GWCA's `ColorItemRare` `0xFFFFD24F` (RGBA here).
pub const HIGH_PRICE_COLOUR: [u8; 4] = [0xFF, 0xD2, 0x4F, 0xFF];
/// Around a trader value (`EncodedLiteral(L" (")`, `L")"`).
pub const VALUE_OPEN: &str = " (";
/// See [`VALUE_OPEN`].
pub const VALUE_CLOSE: &str = ")";

/// The image style's tip placement, `None` when the image
/// has no tip.
#[must_use]
pub fn placement(image_style: u32) -> Option<TipPlacement> {
    if image_style & STYLE_NO_TIP != 0 {
        return None;
    }
    Some(if image_style & STYLE_TIP_BESIDE == 0 {
        TipPlacement::default()
    } else {
        TipPlacement {
            anchor: BESIDE.0,
            pivot: BESIDE.1,
            offset: [0.0, 0.0],
        }
    })
}

/// One item's place in the tip, frame units from the content's top.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemTipBlock {
    /// The name's top.
    pub top: Unit,
    /// The name's height.
    pub name_h: Unit,
    /// The description's height; 0: empty.
    pub desc_h: Unit,
}

/// The laid-out tip, frame units, relative to the content's top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemTipLayout {
    /// Content size (inside the skin border).
    pub content: [Unit; 2],
    /// The items, lead first; `None` past the last.
    pub blocks: [Option<ItemTipBlock>; MAX_ITEMS],
}

/// The item tip's state: the band generation.
#[derive(Clone, Debug, Default)]
pub struct ItemTipLayer {
    generation: u32,
    /// The content's width in a panel ([`ItemTipLayer::for_panel`]); `None`:
    /// a tip, at most [`MAX_WIDTH`] wide.
    panel: Option<Unit>,
    /// Per item, the name's and the description's string states.
    last: [[Option<(StringKey, u32)>; 2]; MAX_ITEMS],
    /// GWToolbox's hidden item descriptions
    /// (`ItemTooltipModule::OnGetItemDescription` returns no description):
    /// every description is empty.
    hide_description: bool,
    /// `show_salvage_info` off.
    hide_salvage: bool,
    /// Per item, the salvage section's string states.
    last_salvage: [Vec<Option<(StringKey, u32)>>; MAX_ITEMS],
    /// Per item, the salvage lines' trader values.
    last_values: [Vec<Vec<Option<SalvageValue>>>; MAX_ITEMS],
    /// `salvage_color`; `None`: [`SALVAGE_COLOUR`].
    salvage_colour: Option<[u8; 4]>,
    /// `price_color`; `None`: [`PRICE_COLOUR`].
    price_colour: Option<[u8; 4]>,
    /// Per item, the account recap's lines (authored text: a
    /// change rebuilds the band).
    last_account: [Vec<AccountLine>; MAX_ITEMS],
    /// `nicholas_color`; `None`: [`NICHOLAS_COLOUR`].
    nicholas_colour: Option<[u8; 4]>,
    /// Per item, the Nicholas line (a change rebuilds the band).
    last_nicholas: [Option<String>; MAX_ITEMS],
}

fn label_state(label: &LabelText, res: &mut Resources) -> Option<(StringKey, u32)> {
    match label {
        LabelText::Client(slot) => Some((slot.key(), res.strings().version(slot.key()))),
        LabelText::Authored(_) | LabelText::Piece(_) => None,
    }
}

/// A resolved text and what fills its parameter slots
/// (`strings::slot_values`: a coded string's numbers and names, e.g. a
/// description's "Value: %d gold").
#[derive(Clone, Debug, Default, PartialEq)]
struct Filled {
    text: RichText,
    slots: Vec<String>,
}

impl Filled {
    fn plain(s: &'static str) -> Self {
        Self {
            text: RichText::plain(s),
            slots: Vec::new(),
        }
    }
}

fn rich(label: &LabelText, res: &mut Resources) -> Option<Filled> {
    label.resolve(res).map(|(l, _)| Filled {
        text: l.rich().clone(),
        slots: l.slots().iter().map(|s| s.literal().to_owned()).collect(),
    })
}

/// `from`'s runs after `to`'s, its anchors and slots renumbered after
/// `to`'s.
fn append(to: &mut Filled, from: Filled) {
    let base = u16::try_from(to.text.anchors.len()).unwrap_or(u16::MAX);
    let slot_base = u8::try_from(to.slots.len()).unwrap_or(u8::MAX);
    to.text
        .runs
        .extend(from.text.runs.into_iter().map(|mut run| {
            run.style.anchor = run.style.anchor.map(|a| a.saturating_add(base));
            if let RunContent::Slot(n) = &mut run.content {
                *n = n.saturating_add(slot_base);
            }
            run
        }));
    to.text.anchors.extend(from.text.anchors);
    to.slots.extend(from.slots);
}

/// `AppendSalvageInfo` 165–174: each line after a break (the first a
/// `<brx>`, then `EncodedNewLine`), the names joined by
/// [`SALVAGE_SEPARATOR`], the whole in [`SALVAGE_COLOUR`] (an inner colour
/// wins, as the innermost `<c>` does). `None` without lines or while one of
/// its strings is pending.
fn salvage_text(lines: &[SalvageLine], colour: [u8; 4], res: &mut Resources) -> Option<Filled> {
    let mut out = Filled::default();
    for (i, line) in lines.iter().enumerate() {
        let start = out.text.runs.len();
        append(&mut out, rich(&line.label, res)?);
        for (j, name) in line.names.iter().enumerate() {
            if j > 0 {
                append(&mut out, Filled::plain(SALVAGE_SEPARATOR));
            }
            append(&mut out, rich(name, res)?);
            // The trader value, its price coloured.
            if let Some(Some(v)) = line.values.get(j) {
                append(&mut out, Filled::plain(VALUE_OPEN));
                let mut price = crate::game::alcohol::plain(&v.text);
                if v.high {
                    for run in &mut price.runs {
                        run.style.colour = Some(HIGH_PRICE_COLOUR);
                    }
                }
                append(
                    &mut out,
                    Filled {
                        text: price,
                        slots: Vec::new(),
                    },
                );
                append(&mut out, Filled::plain(VALUE_CLOSE));
            }
        }
        if let Some(first) = out.text.runs.get_mut(start) {
            first.break_before = if i == 0 {
                Break::LineAndHalf
            } else {
                Break::Line
            };
        }
    }
    for run in &mut out.text.runs {
        run.style.colour.get_or_insert(colour);
    }
    (!out.text.runs.is_empty()).then_some(out)
}

/// `AppendPriceInfo` 268–281: each line after a break (the first a
/// new paragraph, then `EncodedNewLine`), `subject`, [`PRICE_SEPARATOR`] and
/// the currency (high: [`HIGH_PRICE_COLOUR`]), the whole in `colour` (an inner
/// colour wins). `None` without lines or while a currency is pending.
fn price_text(lines: &[PriceLine], colour: [u8; 4], res: &mut Resources) -> Option<Filled> {
    let mut out = Filled::default();
    for (i, line) in lines.iter().enumerate() {
        let start = out.text.runs.len();
        append(
            &mut out,
            Filled {
                text: crate::game::alcohol::plain(&line.subject),
                slots: Vec::new(),
            },
        );
        append(&mut out, Filled::plain(PRICE_SEPARATOR));
        let mut currency = rich(&line.currency, res)?;
        if line.high {
            for run in &mut currency.text.runs {
                run.style.colour = Some(HIGH_PRICE_COLOUR);
            }
        }
        append(&mut out, currency);
        if let Some(first) = out.text.runs.get_mut(start) {
            // `EncodedNewParagraph` (assumed: the `<brx>` the salvage section's
            // first line takes), then `EncodedNewLine`.
            first.break_before = if i == 0 {
                Break::LineAndHalf
            } else {
                Break::Line
            };
        }
    }
    for run in &mut out.text.runs {
        run.style.colour.get_or_insert(colour);
    }
    (!out.text.runs.is_empty()).then_some(out)
}

/// `AppendAccountInventoryInfo`: the first line after a new
/// paragraph, each next after `EncodedNewLine`; a character's line in
/// [`ACCOUNT_GREY`], the rest in `colour`. `None` without lines.
fn account_text(lines: &[AccountLine], colour: [u8; 4]) -> Option<Filled> {
    let mut out = Filled::default();
    for (i, line) in lines.iter().enumerate() {
        let start = out.text.runs.len();
        let mut text = crate::game::alcohol::plain(&line.text);
        for run in &mut text.runs {
            run.style.colour = Some(if line.grey { ACCOUNT_GREY } else { colour });
        }
        append(
            &mut out,
            Filled {
                text,
                slots: Vec::new(),
            },
        );
        if let Some(first) = out.text.runs.get_mut(start) {
            first.break_before = if i == 0 {
                Break::LineAndHalf
            } else {
                Break::Line
            };
        }
    }
    (!out.text.runs.is_empty()).then_some(out)
}

/// `AppendNicholasInfo`'s line after a new paragraph, in `colour`.
fn nicholas_text(line: Option<&str>, colour: [u8; 4]) -> Option<Filled> {
    let mut text = crate::game::alcohol::plain(line?);
    for run in &mut text.runs {
        run.style.colour = Some(colour);
    }
    if let Some(first) = text.runs.first_mut() {
        first.break_before = Break::LineAndHalf;
    }
    Some(Filled {
        text,
        slots: Vec::new(),
    })
}

/// An item's texts laid out at a panel's width.
#[derive(Debug)]
pub struct ItemTipText {
    tips: Vec<ItemTip>,
    layer: ItemTipLayer,
    layout: ItemTipLayout,
}

impl ItemTipText {
    /// The texts' height, without the skin's border.
    pub const fn height(&self) -> Unit {
        self.layout.content[1]
    }

    /// Draws the texts from `at`'s top-left.
    pub fn draw(&self, at: Rect, out: &mut DrawList, res: &mut Resources, scale: &UiScale) {
        let [w, h] = self.layout.content;
        let content = Rect::new(at.x, at.y, w, h);
        self.layer
            .texts(&self.tips, &self.layout, content, out, res, scale);
    }
}

impl ItemTipLayer {
    /// `tips`' texts at a panel's `width` in place of a tip's; `None` while
    /// one of them has not landed.
    pub fn for_panel(
        &mut self,
        tips: Vec<ItemTip>,
        width: Unit,
        res: &mut Resources,
        scale: &UiScale,
    ) -> Option<ItemTipText> {
        self.set_panel(Some(width));
        let layout = self.layout(&tips, res, scale)?;
        Some(ItemTipText {
            tips,
            layer: self.clone(),
            layout,
        })
    }

    fn set_panel(&mut self, panel: Option<Unit>) {
        if self.panel != panel {
            self.panel = panel;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// The Nicholas line's colour, RGBA (read every frame; a change
    /// re-draws the tip).
    pub fn set_nicholas_colour(&mut self, colour: [u8; 4]) {
        if self.nicholas_colour != Some(colour) {
            self.nicholas_colour = Some(colour);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// The price section's colour, RGBA (read every frame; a
    /// change re-draws the tip).
    pub fn set_price_colour(&mut self, colour: [u8; 4]) {
        if self.price_colour != Some(colour) {
            self.price_colour = Some(colour);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Drop every description while `hide`
    /// (`eden_client::qol::QolPrefs::hides_item_description`).
    pub fn set_hide_description(&mut self, hide: bool) {
        if self.hide_description != hide {
            self.hide_description = hide;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// The salvage section's colour, RGBA (read every
    /// frame; a change re-draws the tip).
    pub fn set_salvage_colour(&mut self, colour: [u8; 4]) {
        if self.salvage_colour != Some(colour) {
            self.salvage_colour = Some(colour);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// The salvage section while `show`
    /// (`eden_client::qol::QolPrefs::show_salvage_info`).
    pub fn set_show_salvage(&mut self, show: bool) {
        if self.hide_salvage == show {
            self.hide_salvage = !show;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// `tip`'s description as shown: none while hidden or pending, else
    /// the description and then the salvage section.
    fn description(&self, tip: &ItemTip, res: &mut Resources) -> Option<Filled> {
        if self.hide_description {
            return None;
        }
        let desc = match &tip.description {
            Some(d) => Some(rich(d, res)?),
            None => None,
        };
        let salvage = if self.hide_salvage {
            None
        } else {
            salvage_text(
                &tip.salvage,
                self.salvage_colour.unwrap_or(SALVAGE_COLOUR),
                res,
            )
        };
        let prices = price_text(&tip.prices, self.price_colour.unwrap_or(PRICE_COLOUR), res);
        let nicholas = nicholas_text(
            tip.nicholas.as_deref(),
            self.nicholas_colour.unwrap_or(NICHOLAS_COLOUR),
        );
        let account = account_text(&tip.account, self.price_colour.unwrap_or(PRICE_COLOUR));
        [salvage, prices, nicholas, account]
            .into_iter()
            .flatten()
            .fold(desc, |shown, section| match shown {
                Some(mut d) => {
                    append(&mut d, section);
                    Some(d)
                }
                None => Some(section),
            })
    }

    /// Asks for every text `tip` shows (the name, the shown description and
    /// salvage section) at once; `true` once all have landed.
    fn landed(&self, tip: &ItemTip, res: &mut Resources) -> bool {
        let mut all = rich(&tip.name, res).is_some();
        if !self.hide_description {
            if let Some(d) = &tip.description {
                all &= rich(d, res).is_some();
            }
            if !self.hide_salvage {
                for l in tip
                    .salvage
                    .iter()
                    .flat_map(|l| std::iter::once(&l.label).chain(&l.names))
                {
                    all &= rich(l, res).is_some();
                }
            }
            for p in &tip.prices {
                all &= rich(&p.currency, res).is_some();
            }
        }
        all
    }

    /// The salvage section's string states, empty while it is not shown.
    fn salvage_states(&self, tip: &ItemTip, res: &mut Resources) -> Vec<Option<(StringKey, u32)>> {
        if self.hide_description {
            return Vec::new();
        }
        let salvage = tip
            .salvage
            .iter()
            .filter(|_| !self.hide_salvage)
            .flat_map(|l| std::iter::once(&l.label).chain(&l.names));
        // The price section's currencies too (a new price is a new
        // string).
        salvage
            .chain(tip.prices.iter().map(|p| &p.currency))
            .map(|l| label_state(l, res))
            .collect()
    }

    /// The size of the tip with one item or two (more
    /// are ignored): the content size and the items' places, or `None`
    /// without items or while one of their texts has not landed.
    pub fn layout(
        &mut self,
        tips: &[ItemTip],
        res: &mut Resources,
        scale: &UiScale,
    ) -> Option<ItemTipLayout> {
        let tips = tips.get(..tips.len().min(MAX_ITEMS))?;
        if tips.is_empty() {
            return None;
        }
        let mut labels = [[None; 2]; MAX_ITEMS];
        let mut salvage: [Vec<_>; MAX_ITEMS] = Default::default();
        for ((pair, states), tip) in labels.iter_mut().zip(&mut salvage).zip(tips) {
            *pair = [
                label_state(&tip.name, res),
                tip.description
                    .as_ref()
                    .filter(|_| !self.hide_description)
                    .and_then(|d| label_state(d, res)),
            ];
            *states = self.salvage_states(tip, res);
        }
        // A value that lands rebuilds the band.
        let mut values: [Vec<_>; MAX_ITEMS] = Default::default();
        for (v, tip) in values.iter_mut().zip(tips) {
            *v = tip.salvage.iter().map(|l| l.values.clone()).collect();
        }
        // As does a new account recap.
        let mut account: [Vec<AccountLine>; MAX_ITEMS] = Default::default();
        let mut nicholas: [Option<String>; MAX_ITEMS] = Default::default();
        for ((a, n), tip) in account.iter_mut().zip(&mut nicholas).zip(tips) {
            a.clone_from(&tip.account);
            n.clone_from(&tip.nicholas);
        }
        if labels != self.last
            || salvage != self.last_salvage
            || values != self.last_values
            || account != self.last_account
            || nicholas != self.last_nicholas
        {
            self.last = labels;
            self.last_salvage = salvage;
            self.last_values = values;
            self.last_account = account;
            self.last_nicholas = nicholas;
            self.generation = self.generation.wrapping_add(1);
        }
        // No tip until every text has landed. The client fills the tip with cached
        // strings on its first frame; Eden's worker answers frames later, so the tip
        // waits rather than showing the name alone first.
        let mut landed = true;
        for tip in tips {
            landed &= self.landed(tip, res);
        }
        if !landed {
            return None;
        }
        let gap = text_height(u32::MAX, scale) * DUAL_GAP_LINES;
        let mut blocks = [None; MAX_ITEMS];
        let (mut width, mut height, mut top) = (0.0_f32, 0.0_f32, 0.0_f32);
        for (i, ((tip, &(name_frame, desc_frame)), block)) in
            tips.iter().zip(&FRAMES).zip(&mut blocks).enumerate()
        {
            let name = rich(&tip.name, res)?;
            let desc = self.description(tip, res);
            let name_size = self.measure(&name, NAME_STYLE, name_frame, res, scale);
            let desc_size = desc.as_ref().map_or([0.0, 0.0], |d| {
                self.measure(d, u32::MAX, desc_frame, res, scale)
            });
            let widest = self.panel.unwrap_or(MAX_WIDTH);
            width = width.max(name_size[0].max(desc_size[0]).clamp(0.0, widest));
            if i > 0 {
                height += gap;
                top += gap;
            }
            height += if desc_size[1] == 0.0 {
                name_size[1]
            } else {
                desc_size[1] + name_size[1] + NAME_GAP
            };
            *block = Some(ItemTipBlock {
                top,
                name_h: name_size[1],
                desc_h: desc_size[1],
            });
            // The placement trims the 5 whether or not a description follows.
            top += name_size[1] + NAME_GAP + desc_size[1];
        }
        Some(ItemTipLayout {
            content: [width, height],
            blocks,
        })
    }

    fn measure(
        &self,
        text: &Filled,
        style: u32,
        frame: FrameId,
        res: &mut Resources,
        scale: &UiScale,
    ) -> [Unit; 2] {
        let slots = slot_values(text);
        let req = self.request(
            &text.text,
            &slots,
            Rect::new(0.0, 0.0, self.panel.unwrap_or(MAX_WIDTH), 0.0),
            style,
            frame,
        );
        text::measure(res, &req, scale)
    }

    /// The tip's frame rect for an owner at `owner`.
    pub fn tip_rect(
        &mut self,
        tips: &[ItemTip],
        owner: Rect,
        placement: &TipPlacement,
        res: &mut Resources,
        scale: &UiScale,
    ) -> Option<Rect> {
        let l = self.layout(tips, res, scale)?;
        Some(tooltip::place_on_screen(
            owner,
            tooltip::frame_size(l.content),
            placement,
            scale,
        ))
    }

    /// Draws the tip for `owner` over what is there (after the tree's
    /// popups): the skin, then per item the name and the description.
    pub fn paint(
        &mut self,
        tips: &[ItemTip],
        owner: Rect,
        placement: &TipPlacement,
        out: &mut DrawList,
        res: &mut Resources,
        scale: &UiScale,
    ) {
        self.set_panel(None);
        let Some(l) = self.layout(tips, res, scale) else {
            return;
        };
        let rect =
            tooltip::place_on_screen(owner, tooltip::frame_size(l.content), placement, scale);
        // Above every frame, as the client's tip frame is.
        out.on_top(|out| {
            skin::nine_slice(out, res, tooltip::SKIN, rect, scale, UNTINTED, Blend::Alpha);
            let [bl, bt, _, _] = tooltip::BORDER;
            let c = Rect::new(rect.x + bl, rect.y + bt, l.content[0], l.content[1]);
            self.texts(tips, &l, c, out, res, scale);
        });
    }

    /// Per item the name and the description of `l`, in the content rect `c`.
    fn texts(
        &self,
        tips: &[ItemTip],
        l: &ItemTipLayout,
        c: Rect,
        out: &mut DrawList,
        res: &mut Resources,
        scale: &UiScale,
    ) {
        for ((tip, &(name_frame, desc_frame)), block) in tips.iter().zip(&FRAMES).zip(l.blocks) {
            let Some(b) = block else {
                break;
            };
            if let Some(name) = rich(&tip.name, res) {
                let at = Rect::new(c.x, c.y + b.top, c.w, b.name_h);
                let slots = slot_values(&name);
                let req = self.request(&name.text, &slots, at, NAME_STYLE, name_frame);
                text::text(out, res, &req, scale);
            }
            if let Some(desc) = self.description(tip, res) {
                let at = Rect::new(c.x, c.y + b.top + b.name_h + NAME_GAP, c.w, b.desc_h);
                let slots = slot_values(&desc);
                let req = self.request(&desc.text, &slots, at, u32::MAX, desc_frame);
                text::text(out, res, &req, scale);
            }
        }
    }

    fn request<'a>(
        &self,
        text: &'a RichText,
        slots: &'a [SlotValue<'a>],
        rect: Rect,
        style: u32,
        frame: FrameId,
    ) -> TextRequest<'a> {
        TextRequest {
            text,
            rect,
            style,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            // A coded string's parameters (the description's numbers): the
            // slots its runs name, as every other label draws them.
            slots,
            frame,
            generation: self.generation,
        }
    }
}

/// `text`'s slot values for a request.
fn slot_values(text: &Filled) -> Vec<SlotValue<'_>> {
    text.slots.iter().map(|s| SlotValue::Glyphs(s)).collect()
}

#[cfg(test)]
mod tests;
