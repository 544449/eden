//! The Hero window's stats pane and its pages' contents (the game's
//! attributes).
//!
//! - [`StatBar`]: a progress bar with a skin and a text.
//! - [`StatLine`]: one character stat (`< 15`): its label (`0xffffeab8`; stat
//!   9 → `0x300`, stat `0xd` → `0x304`) and its value in a box.
//! - [`STATS_PANE`]: the XP bar (skin 4, with a tip) across the pane's bottom,
//!   stats 9 and `0xd` in one row just above it, no gap.
//! - The XP bar's values: the level's experience span as the max and the
//!   experience into it (`1, 1` at the top), text `0x308` with the experience.
//! - [`FactionEntry`]: the 32 × 32 icon, the faction's name (`0xffffeab8`) and
//!   the bar (skin 6). Bar stats: Kurzick `1`, Luxon `3`, Balthazar `0xb`,
//!   Imperial `5`, each over its available maximum, text `0x7a1e`.
//! - [`shown_factions`]: Balthazar always, first; the other three shown in a
//!   campaign-2 mission or once stat 2, 4 or 6 is non-zero.
//!
//! The value sits in a box ([`value_box`]): [`BOX_ART`] less 2 at the bottom
//! ([`VALUE_BORDER`]), the text `0xfff0f0f0`; a stat line is as tall as
//! [`line_h`]. Eden's divergences, recorded: the tips are not drawn. A bar is
//! as tall as [`bar_h`]; a faction row is as tall as [`entry_h`] (the gap
//! above, the icon, the name and bar, and a line at opacity 0.5 under every row
//! but the last).

use eden_client::ui_strings::StringKey;

use super::super::measure::{Measure, label_size};
use super::super::party::bar::{FILL_ART, FRAME_ART, fill_quads, fill_source};
use super::super::skills_window::parts::{BOX_ART, BOX_BORDER, GAP_ART, GAP_LINE, GAP_MARGINS};
use super::super::skin::{self, image_uv};
use super::super::strings::{TextSlot, shown};
use super::super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::super::{Blend, Control, DrawList, FrameView, Rect, Resources, UiScale, Unit};

/// Character stat id count.
pub const STATS: usize = eden_client::player_stats::STATS;
/// Character stat id `0`: experience.
pub const STAT_EXPERIENCE: usize = 0;
/// The stats pane's two stats, left then right.
pub const STATS_PANE: [usize; 2] = [9, 0xd];
/// Their labels.
const STAT_LABELS: [(usize, u32); 2] = [(9, 0x300), (0xd, 0x304)];
/// The label for any other stat.
const STAT_LABEL_OTHER: u32 = 3;
/// The string for a non-negative value.
const VALUE_POSITIVE: u32 = 4;
/// The string for a negative value.
const VALUE_NEGATIVE: u32 = 5;
/// The XP bar's text.
pub const XP_TEXT: u32 = 0x308;
/// A faction bar's text.
pub const FACTION_TEXT: u32 = 0x7a1e;
/// The XP bar's skin.
pub const XP_SKIN: u8 = 4;
/// A faction bar's skin.
pub const FACTION_SKIN: u8 = 6;
/// The stat label's colour, `0xffffeab8`.
pub const LABEL_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The value's colour (centred, one line; at least 23 wide).
const VALUE_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The progress text's colour (the loading bar's).
const BAR_TEXT_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The value box's client border, top-down `[left, top, right, bottom]`: the
/// box's [`BOX_BORDER`] `{6, 4, 6, 4}` less 2 at the bottom.
pub const VALUE_BORDER: [Unit; 4] = [
    BOX_BORDER[0],
    BOX_BORDER[1],
    BOX_BORDER[2],
    BOX_BORDER[3] - 2.0,
];
/// The value text's least width, inside [`VALUE_BORDER`].
pub const VALUE_MIN_W: Unit = 23.0;

/// The value box's size for a value text `text_w` wide: the text (at least
/// [`VALUE_MIN_W`], one default line tall) inside [`VALUE_BORDER`].
#[must_use]
pub fn value_box(text_w: Unit, scale: &UiScale) -> [Unit; 2] {
    let [l, t, r, b] = VALUE_BORDER;
    let th = super::super::screens::char_select::text_height(u32::MAX, scale);
    [text_w.max(VALUE_MIN_W) + l + r, th + t + b]
}

/// A stat line's height: the taller of the label and the value box, inside
/// [`STAT_BORDER`].
#[must_use]
pub fn line_h(scale: &UiScale) -> Unit {
    let th = super::super::screens::char_select::text_height(u32::MAX, scale);
    th.max(value_box(0.0, scale)[1]) + 2.0 * STAT_BORDER
}
/// 6 above an entry that is not first…
pub const ENTRY_TOP_GAP: Unit = 6.0;
/// …the icon column (the 32² icon, then 4)…
const ENTRY_TEXT_X: Unit = ICON + 4.0;
/// …and, under an entry that is not last, 6 then a line: its 1 px plus
/// margins 3 and 4 (`skills_window::parts`' [`GAP_LINE`] / [`GAP_MARGINS`]).
pub const ENTRY_BOTTOM_GAP: Unit = 6.0;

/// The gap line's tint: half opacity.
const GAP_TINT: [u8; 4] = [0xff, 0xff, 0xff, 0x80];

/// The stat progress bar's native height: the default text height plus 2,
/// plus its [`BAR_BORDER`] on each side (18 at Normal).
#[must_use]
pub fn bar_h(scale: &super::super::UiScale) -> Unit {
    super::super::screens::char_select::text_height(u32::MAX, scale) + 2.0 + 2.0 * BAR_BORDER
}

/// A faction entry's height: the gap above unless `first`,
/// `max(32, name + bar)`, and the gap line below unless `last`.
#[must_use]
pub fn entry_h(scale: &super::super::UiScale, first: bool, last: bool) -> Unit {
    let name = super::super::screens::char_select::text_height(u32::MAX, scale);
    let core = (name + bar_h(scale)).max(ICON);
    let top = if first { 0.0 } else { ENTRY_TOP_GAP };
    let bottom = if last {
        0.0
    } else {
        ENTRY_BOTTOM_GAP + GAP_MARGINS[0] + GAP_LINE + GAP_MARGINS[1]
    };
    top + core + bottom
}
/// A faction icon's side.
const ICON: Unit = 32.0;
/// The bar's client border (as the party bars').
const BAR_BORDER: Unit = 2.0;
/// A fill texture's side, texels.
const FILL_TEXELS: Unit = 16.0;
/// Untinted.
const WHITE: [u8; 4] = [0xff; 4];

/// The four faction ids, in enum order.
pub const FACTIONS: usize = 4;
/// Faction id `2`: Balthazar, always shown and moved first.
pub const FACTION_BALTHAZAR: usize = 2;
/// The faction names: Kurzick, Luxon, Balthazar, Imperial.
pub const FACTION_NAMES: [u32; FACTIONS] = [0x6c3d, 0x6c3e, 0x6c3f, 0x1_7392];
/// Each faction's icon file id, by faction id (Kurzick, Luxon, Balthazar, Imperial).
pub const FACTION_ICONS: [u32; FACTIONS] = [191_406, 191_408, 191_412, 369_945];
/// Each faction's available-points stat.
pub const FACTION_STATS: [usize; FACTIONS] = [1, 3, 0xb, 5];
/// The stats that show the three non-Balthazar rows.
const FACTION_EARNED_STATS: [usize; 3] = [2, 4, 6];
/// The mission campaign that shows every faction.
pub const FACTIONS_CAMPAIGN: u32 = 2;

/// The factions shown, in list order (Balthazar first, then the shown
/// others in enum order).
#[must_use]
pub fn shown_factions(stats: &[i32; STATS], campaign: Option<u32>) -> Vec<usize> {
    let earned = FACTION_EARNED_STATS
        .iter()
        .any(|&s| stats.get(s).is_some_and(|&v| v != 0));
    let others = campaign == Some(FACTIONS_CAMPAIGN) || earned;
    std::iter::once(FACTION_BALTHAZAR)
        .chain((0..FACTIONS).filter(|&f| f != FACTION_BALTHAZAR && others))
        .collect()
}

/// The label for `stat`.
#[must_use]
pub fn stat_label(stat: usize) -> u32 {
    STAT_LABELS
        .iter()
        .find_map(|&(s, id)| (s == stat).then_some(id))
        .unwrap_or(STAT_LABEL_OTHER)
}

/// An int as its value string.
#[must_use]
pub fn stat_value(value: i32) -> Option<StringKey> {
    if value >= 0 {
        StringKey::numbered(VALUE_POSITIVE, &[value.unsigned_abs()])
    } else {
        StringKey::numbered(VALUE_NEGATIVE, &[value.unsigned_abs()])
    }
}

/// One text line in `rect` (shadowed, no wrap).
fn line(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    slot: &TextSlot,
    rect: Rect,
    colour: [u8; 4],
    flags: u32,
) {
    line_fx(out, res, view, slot, (rect, colour, flags), effect::SHADOW);
}

/// A slot's text width on one default line, as [`line`] draws it.
fn text_width(res: &mut Resources, scale: &UiScale, slot: &TextSlot) -> Option<Unit> {
    let m = Measure::line(u32::MAX).effects(effect::SHADOW);
    label_size(
        res,
        scale,
        &LabelText::Client(TextSlot::new(slot.key())),
        &[],
        m,
    )
    .map(|s| s[0])
}

/// [`line`] with the text's own `effects`.
fn line_fx(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    slot: &TextSlot,
    (rect, colour, flags): (Rect, [u8; 4], u32),
    effects: u32,
) {
    let Some((text, generation)) = shown(slot, res.strings()) else {
        return;
    };
    // A coded string's own runs (a numeric parameter's digits) are slots,
    // filled from the shown text as the quest lines' are.
    let slots = text.slots();
    let req = TextRequest {
        text: text.rich(),
        rect,
        style: u32::MAX,
        extra_effects: effects,
        colour: Some(colour),
        flags: LayoutFlags(flags | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &slots,
        frame: view.id,
        generation,
    };
    let _ = text::frame_text(out, res, &req, view);
}

/// A progress bar in `r`: the fill at `max`/`curr`, the frame, the text
/// centred.
fn draw_bar(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    r: Rect,
    (skin_id, max, curr): (u8, u32, u32),
    text: Option<&TextSlot>,
) {
    let client = Rect::new(
        r.x + BAR_BORDER,
        r.y + BAR_BORDER,
        (r.w - 2.0 * BAR_BORDER).max(0.0),
        (r.h - 2.0 * BAR_BORDER).max(0.0),
    );
    #[allow(clippy::cast_precision_loss, reason = "a fill fraction")]
    let fraction = if max == 0 {
        0.0
    } else {
        (curr as f32 / max as f32).clamp(0.0, 1.0)
    };
    let art = fill_source(skin_id).and_then(|s| FILL_ART.get(s).copied());
    if let Some((tex, size)) = art.and_then(|a| res.image(a)) {
        let [s0, t0, s1, t1] = image_uv([0, 0], size, size);
        let span = s1 - s0;
        for (quad, u0, u1) in fill_quads(client, fraction) {
            let uv = [
                s0 + span * (u0 / FILL_TEXELS),
                t0,
                s0 + span * (u1 / FILL_TEXELS),
                t1,
            ];
            out.push_quad(view.scale.to_device(quad), uv, tex, WHITE, Blend::Alpha);
        }
    }
    skin::nine_slice(out, res, FRAME_ART, r, view.scale, WHITE, Blend::Alpha);
    if let Some(slot) = text {
        line(
            out,
            res,
            view,
            slot,
            client,
            BAR_TEXT_COLOUR,
            LayoutFlags::H_CENTRE | LayoutFlags::CAP_BAND,
        );
    }
}

/// An entry's gap line at opacity 0.5, docked at the top of `r` (its margin
/// above, then the 1-unit line across `r.w`).
pub(super) fn gap_line(out: &mut DrawList, res: &mut Resources, view: &FrameView<'_>, r: Rect) {
    let cell = skin::ImageCell {
        index: 0,
        cell: [32, 1],
        sheet: [32, 4],
    };
    skin::image(
        out,
        res,
        GAP_ART,
        Some(cell),
        Rect::new(r.x, r.y + GAP_MARGINS[0], r.w, GAP_LINE),
        view.scale,
        GAP_TINT,
        Blend::Alpha,
    );
}

/// A progress bar with a text: the XP bar.
#[derive(Debug)]
pub struct StatBar {
    skin: u8,
    max: u32,
    curr: u32,
    text: Option<TextSlot>,
}

impl StatBar {
    /// An empty bar of `skin`.
    #[must_use]
    pub const fn new(skin: u8) -> Self {
        Self {
            skin,
            max: 0,
            curr: 0,
            text: None,
        }
    }

    /// Sets the max, the value and the text.
    pub fn set(&mut self, max: u32, curr: u32, text: Option<StringKey>) {
        (self.max, self.curr) = (max, curr);
        match (&mut self.text, text) {
            (Some(slot), Some(key)) => slot.set_key(key),
            (slot, key) => *slot = key.map(TextSlot::new),
        }
    }
}

impl Control for StatBar {
    fn kind(&self) -> &'static str {
        "stat_bar"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_bar(
            out,
            res,
            view,
            view.rect,
            (self.skin, self.max, self.curr),
            self.text.as_ref(),
        );
    }
}

/// The stat line's client border, 2 on every side…
pub const STAT_BORDER: Unit = 2.0;
/// …and the gap between the value and the label.
pub const STAT_VALUE_GAP: Unit = 5.0;

/// A character stat: a label and its value.
#[derive(Debug)]
pub struct StatLine {
    label: TextSlot,
    value: Option<TextSlot>,
}

impl StatLine {
    /// The line for character stat id `stat`, no value yet.
    #[must_use]
    pub fn new(stat: usize) -> Self {
        Self {
            label: TextSlot::new(StringKey::Id(stat_label(stat))),
            value: None,
        }
    }

    /// A stat line under the client string `label` (the account ladder's,
    /// `super::account`).
    #[must_use]
    pub fn with_label(label: u32) -> Self {
        Self {
            label: TextSlot::new(StringKey::Id(label)),
            value: None,
        }
    }

    /// The line's native width: the label's, [`STAT_VALUE_GAP`] and the value
    /// box's ([`value_box`], when it has a value), plus [`STAT_BORDER`] each side.
    /// `None` while a text has not landed.
    pub fn native_width(&self, res: &mut Resources, scale: &UiScale) -> Option<Unit> {
        let label = text_width(res, scale, &self.label)?;
        let value = match &self.value {
            Some(v) => value_box(text_width(res, scale, v)?, scale)[0] + STAT_VALUE_GAP,
            None => 0.0,
        };
        Some(label + value + 2.0 * STAT_BORDER)
    }

    /// Sets the value.
    pub fn set_value(&mut self, value: i32) {
        match (&mut self.value, stat_value(value)) {
            (Some(slot), Some(key)) => slot.set_key(key),
            (slot, key) => *slot = key.map(TextSlot::new),
        }
    }
}

impl Control for StatLine {
    fn kind(&self) -> &'static str {
        "char_stat"
    }

    /// Inside the client border ([`STAT_BORDER`]): the label at the left, the
    /// value box at the right, both centred down; the value centred in the box's
    /// client area.
    #[expect(
        clippy::many_single_char_names,
        reason = "layout maths in the usual x, y, w, h, l, t, r, b names"
    )]
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let v = view.rect;
        let b = STAT_BORDER;
        let r = Rect::new(
            v.x + b,
            v.y + b,
            (v.w - 2.0 * b).max(0.0),
            (v.h - 2.0 * b).max(0.0),
        );
        line(out, res, view, &self.label, r, LABEL_COLOUR, 0);
        let Some(value) = &self.value else {
            return;
        };
        let Some(text_w) = text_width(res, view.scale, value) else {
            return;
        };
        let [w, h] = value_box(text_w, view.scale);
        let (w, h) = (w.min(r.w), h.min(r.h));
        let boxed = Rect::new(r.x + r.w - w, r.y + (r.h - h) * 0.5, w, h);
        skin::nine_slice(out, res, BOX_ART, boxed, view.scale, WHITE, Blend::Alpha);
        let [l, t, rr, bb] = VALUE_BORDER;
        let inner = Rect::new(
            boxed.x + l,
            boxed.y + t,
            (boxed.w - l - rr).max(0.0),
            (boxed.h - t - bb).max(0.0),
        );
        let flags = LayoutFlags::H_CENTRE;
        line_fx(
            out,
            res,
            view,
            value,
            (inner, VALUE_COLOUR, flags),
            effect::SOFT_SHADOW,
        );
    }
}

/// A faction's row: the icon, the name, the bar.
#[derive(Debug)]
pub struct FactionEntry {
    faction: usize,
    name: TextSlot,
    max: u32,
    curr: u32,
    text: Option<TextSlot>,
    /// Whether it is the first and the last shown row.
    first: bool,
    last: bool,
}

impl FactionEntry {
    /// The row for faction id `faction` (`< 4`).
    #[must_use]
    pub fn new(faction: usize) -> Self {
        let name = FACTION_NAMES
            .get(faction)
            .copied()
            .unwrap_or(STAT_LABEL_OTHER);
        Self {
            faction,
            name: TextSlot::new(StringKey::Id(name)),
            max: 0,
            curr: 0,
            text: None,
            first: true,
            last: true,
        }
    }

    /// Where the row stands among the shown ones.
    pub fn set_list_flags(&mut self, first: bool, last: bool) {
        self.first = first;
        self.last = last;
    }

    /// Sets `curr` of `max` points.
    pub fn set(&mut self, curr: u32, max: u32) {
        (self.max, self.curr) = (max, curr);
        let key = StringKey::numbered(FACTION_TEXT, &[curr, max]);
        match (&mut self.text, key) {
            (Some(slot), Some(key)) => slot.set_key(key),
            (slot, key) => *slot = key.map(TextSlot::new),
        }
    }
}

impl Control for FactionEntry {
    fn kind(&self) -> &'static str {
        "faction_entry"
    }

    /// The gap above unless first; the icon at the top-left; the name, then the
    /// bar, docked top right of it; under them (at least the icon's 32), 6 and
    /// the gap line unless last.
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let y = r.y + if self.first { 0.0 } else { ENTRY_TOP_GAP };
        let icon = Rect::new(r.x, y, ICON, ICON);
        if let Some(&file) = FACTION_ICONS.get(self.faction) {
            skin::image(out, res, file, None, icon, view.scale, WHITE, Blend::Alpha);
        }
        let x = r.x + ENTRY_TEXT_X;
        let w = (r.x + r.w - x).max(0.0);
        let name_h = super::super::screens::char_select::text_height(u32::MAX, view.scale);
        let bh = bar_h(view.scale);
        line(
            out,
            res,
            view,
            &self.name,
            Rect::new(x, y, w, name_h),
            LABEL_COLOUR,
            0,
        );
        draw_bar(
            out,
            res,
            view,
            Rect::new(x, y + name_h, w, bh),
            (FACTION_SKIN, self.max, self.curr),
            self.text.as_ref(),
        );
        if !self.last {
            let line_y = y + (name_h + bh).max(ICON) + ENTRY_BOTTOM_GAP;
            gap_line(out, res, view, Rect::new(r.x, line_y, r.w, 0.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BAR_BORDER, bar_h, line_h};
    use crate::game::screens::char_select::text_height;

    /// The XP bar's native height is the default text height plus 2 inside
    /// its 2-unit client border: 12 + 2 + 4 = 18 at Normal. Fails if the border
    /// is left out (14, the old thin bar) or a bigger face stands in for the
    /// default.
    #[test]
    fn the_xp_bar_is_the_default_text_plus_its_border() {
        let tree = crate::game::test_support::tree([1280, 800]);
        let s = tree.scale();
        let unit = s.font_unit;
        let th = text_height(u32::MAX, s);
        assert_eq!(th, 12.0 * unit, "face 0 at Normal");
        assert_eq!(bar_h(s), th + 2.0 + 2.0 * BAR_BORDER);
        assert_eq!(bar_h(s) - 2.0 * BAR_BORDER, th + 2.0, "the client area");
        assert!(line_h(s) > bar_h(s), "the value box line stays taller");
    }
}
